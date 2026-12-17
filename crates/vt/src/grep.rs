//! Regex search. The text searched is built from the cells, one way, so a match maps back to its cells exactly
//! and a row is drawn lit only while it still holds the text the match was found in. Nothing here can end the pane:
//! a cell that can't be read ends the pass or leaves a row unlit.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use libghostty_vt::Terminal;
use libghostty_vt::screen::{CellWide, Screen as Buffer};
use libghostty_vt::terminal::{Point, PointCoordinate, ScrollViewport};
use regex::bytes::{Regex, RegexBuilder};

use crate::{CHOSEN, Found, Frame, MATCH, paint};

/// A line is searched in pieces of at most this many bytes, cut at a cell: one find is O(pattern × text), all of a
/// piece's up to O(pattern × text²).
const PIECE: usize = 4096;
/// A pass stops past this, checked before every find and every row read.
const BUDGET: Duration = Duration::from_millis(50);
const MOST: usize = 10_000;
/// While the screen changes, at most one pass this often.
const EVERY: Duration = Duration::from_millis(250);
const LIMIT: usize = 1 << 20;

/// A row's text, and each cell's first byte in it with its column (a wide character's spacer has none).
#[derive(Default, PartialEq)]
struct Row {
    text: Vec<u8>,
    cells: Vec<(usize, u16)>,
}

/// Row `y` of the screen in use, and whether it wraps into the next; `None` if a cell can't be read.
fn row(terminal: &Terminal<'_, '_>, y: u32, cols: u16) -> Option<(Row, bool)> {
    let (mut row, mut wrapped, mut chars) = (Row::default(), false, ['\0'; 16]);
    for x in 0..cols {
        let at = terminal.grid_ref(Point::Screen(PointCoordinate { x, y })).ok()?;
        if x == 0 {
            wrapped = at.row().ok()?.is_wrapped().ok()?;
        }
        if matches!(
            at.cell().ok()?.wide().ok()?,
            CellWide::SpacerTail | CellWide::SpacerHead
        ) {
            continue;
        }
        row.cells.push((row.text.len(), x));
        // A cluster of more than 16 codepoints reads as a space.
        match at.graphemes(&mut chars).unwrap_or(0) {
            0 => row.text.push(b' '),
            n => chars[..n]
                .iter()
                .for_each(|c| row.text.extend(c.encode_utf8(&mut [0; 4]).as_bytes())),
        }
    }
    if !wrapped {
        let end = row.text.iter().rposition(|&b| b != b' ').map_or(0, |i| i + 1);
        row.text.truncate(end);
        row.cells.retain(|&(at, _)| at < end);
    }
    Some((row, wrapped))
}

fn wraps(terminal: &Terminal<'_, '_>, y: u32) -> bool {
    let at = terminal.grid_ref(Point::Screen(PointCoordinate { x: 0, y }));
    at.and_then(|at| at.row()?.is_wrapped()).unwrap_or(false)
}

/// A match: its first and last cells, (row, column).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Match {
    start: (u32, u16),
    end: (u32, u16),
}

pub(crate) struct Grep {
    /// `None`: the pattern doesn't compile.
    regex: Option<Regex>,
    /// Newest first.
    matches: Vec<Match>,
    /// The text of each row a match is on, as it was found.
    rows: HashMap<u32, Vec<u8>>,
    more: bool,
    /// The chosen match's first cell.
    chosen: Option<(u32, u16)>,
    /// The screen has changed since `last`, the last pass; `None` before the first.
    changed: bool,
    last: Option<(Instant, Buffer)>,
    /// Find in Output: only these rows, first and past the last.
    scope: Option<(u32, u32)>,
}

impl Grep {
    pub(crate) fn new(pattern: &str) -> Self {
        let regex = RegexBuilder::new(pattern)
            .case_insensitive(true)
            .size_limit(LIMIT)
            .dfa_size_limit(LIMIT)
            .build()
            .ok();
        Self {
            regex,
            matches: Vec::new(),
            rows: HashMap::new(),
            more: false,
            chosen: None,
            changed: true,
            last: None,
            scope: None,
        }
    }

    /// The screen's text changed; a resize searches again at once.
    pub(crate) fn changed(&mut self, at_once: bool) {
        self.changed = true;
        if at_once {
            self.last = None;
        }
    }

    /// When the next pass is due, for the terminal thread's wait.
    pub(crate) fn due(&self) -> Option<Instant> {
        match self.last {
            Some((at, _)) if self.changed => Some(at + EVERY),
            Some(_) => None,
            None => Some(Instant::now()),
        }
    }

    /// Searches again if it is due, or now with `now` (before a step) if the screen changed.
    pub(crate) fn refresh(&mut self, terminal: &Terminal<'_, '_>, now: bool, scope: Option<(u32, u32)>) {
        let screen = terminal.active_screen().ok();
        let due = match self.last {
            // A new command; the newest one's end grows with its output, so that waits as output does.
            _ if scope.map(|s| s.0) != self.scope.map(|s| s.0) => true,
            None => true,
            Some((_, was)) if Some(was) != screen => true,
            Some((at, _)) => (self.changed || scope != self.scope) && (now || at.elapsed() >= EVERY),
        };
        if due && let Some(screen) = screen {
            self.scope = scope;
            self.pass(terminal);
            (self.changed, self.last) = (false, Some((Instant::now(), screen)));
        }
    }

    fn pass(&mut self, terminal: &Terminal) {
        // The chosen match stays chosen only while its row holds the same text (pruning shifts rows).
        let was = self.chosen.and_then(|c| self.rows.remove(&c.0));
        (self.more, self.rows) = (false, HashMap::new());
        self.matches.clear();
        let (Some(regex), Ok(bar), Ok(cols)) = (&self.regex, terminal.scrollbar(), terminal.cols()) else {
            return;
        };
        // An empty field finds nothing, as the literal search.
        if regex.as_str().is_empty() {
            return;
        }
        let deadline = Instant::now() + BUDGET;
        let (first, total) = self
            .scope
            .map_or((0, bar.total as u32), |(a, b)| (a, b.min(bar.total as u32)));
        let mut bottom = ((bar.offset + bar.len) as u32).clamp(first, total.max(first));
        // Up from the bottom of the view, then down, so what is in view is searched first; a line running on past
        // the bottom is read with it, as far as a piece.
        let walk = bottom + (PIECE / usize::from(cols.max(1))) as u32 + 1;
        while bottom > 0 && bottom < total.min(walk) && wraps(terminal, bottom - 1) {
            bottom += 1;
        }
        let (mut matches, mut rows, mut more) = (Vec::new(), HashMap::new(), false);
        // A line is searched when it ends or reaches a piece's bytes, at a row's end.
        let (mut line, mut bytes) = (VecDeque::new(), 0);
        let mut flush = |line: &mut VecDeque<(u32, Row)>, bytes: &mut usize, matches: &mut Vec<Match>| {
            *bytes = 0;
            search(
                regex,
                std::mem::take(line).make_contiguous(),
                deadline,
                matches,
                &mut rows,
            )
        };
        let ups = (first..bottom).rev().map(|y| (y, true));
        let downs = (bottom..total).map(|y| (y, false));
        for (y, up) in ups.chain(downs) {
            if y == bottom && !line.is_empty() {
                more |= flush(&mut line, &mut bytes, &mut matches);
            }
            if Instant::now() >= deadline || matches.len() >= MOST {
                more = true;
                break;
            }
            let Some((read, wrapped)) = row(terminal, y, cols) else {
                more = true;
                break;
            };
            let len = read.text.len();
            // Going up, a row that doesn't wrap ends an older line; going down, it ends this one.
            if up {
                if (!wrapped || bytes >= PIECE) && !line.is_empty() {
                    more |= flush(&mut line, &mut bytes, &mut matches);
                }
                line.push_front((y, read));
                bytes += len;
            } else {
                line.push_back((y, read));
                bytes += len;
                if !wrapped || bytes >= PIECE {
                    more |= flush(&mut line, &mut bytes, &mut matches);
                }
            }
        }
        if !more && !line.is_empty() {
            more |= flush(&mut line, &mut bytes, &mut matches);
        }
        // Newest first; one match a cell, so a step always moves.
        matches.sort_by_key(|m: &Match| std::cmp::Reverse(m.start));
        matches.dedup_by_key(|m| m.start);
        (self.matches, self.rows, self.more) = (matches, rows, more);
        self.chosen = self
            .chosen
            .filter(|c| self.matches.iter().any(|m| m.start == *c) && self.rows.get(&c.0) == was.as_ref());
    }

    pub(crate) fn found(&self) -> Found {
        match self.regex {
            Some(_) => Found::Matches(self.chosen_index().map(|i| i + 1), self.matches.len(), self.more),
            None => Found::BadPattern,
        }
    }

    fn chosen_index(&self) -> Option<usize> {
        self.matches.iter().position(|m| Some(m.start) == self.chosen)
    }

    /// Returns the chosen match's `(start, end)` screen `(y, x)` coordinates, selecting the newest match first if none
    /// is chosen yet.
    pub(crate) fn current(
        &mut self,
        terminal: &mut Terminal<'_, '_>,
        scope: Option<(u32, u32)>,
    ) -> Option<((u32, u16), (u32, u16))> {
        self.refresh(terminal, true, scope);
        let i = self
            .chosen_index()
            .or_else(|| (!self.matches.is_empty()).then_some(0))?;
        let m = self.matches.get(i)?;
        self.chosen = Some(m.start);
        Some((m.start, m.end))
    }

    /// Chooses the next match toward older output, or newer, and scrolls it into view below the bar's `covered`
    /// rows.
    pub(crate) fn step(
        &mut self,
        terminal: &mut Terminal<'_, '_>,
        older: bool,
        covered: u16,
        scope: Option<(u32, u32)>,
    ) {
        self.refresh(terminal, true, scope);
        let last = self.matches.len().checked_sub(1);
        let i = match (self.chosen_index(), older) {
            (None, _) => last.map(|_| 0),
            (Some(i), true) => Some((i + 1).min(last.unwrap_or(0))),
            (Some(i), false) => Some(i.saturating_sub(1)),
        };
        let Some(m) = i.and_then(|i| self.matches.get(i)) else {
            return;
        };
        self.chosen = Some(m.start);
        let Ok(bar) = terminal.scrollbar() else {
            return;
        };
        let (y, covered) = (u64::from(m.start.0), u64::from(covered));
        if y < bar.offset + covered || y >= bar.offset + bar.len {
            terminal.scroll_viewport(ScrollViewport::Row(y.saturating_sub(covered) as usize));
        }
    }

    /// Lights the matches in view whose rows still hold the text they were found in.
    pub(crate) fn paint(&self, frame: &mut Frame, terminal: &Terminal) {
        let (_, top, len) = frame.scroll;
        let (top, bottom) = (top as u32, (top + len) as u32);
        let (cols, mut same, changed) = (frame.cols, HashMap::new(), self.changed);
        // Only output and a resize change text; until one comes, the rows are as found.
        let mut unchanged = |y: u32| {
            !changed
                || *same.entry(y).or_insert_with(|| {
                    let now = row(terminal, y, cols).map(|(r, _)| r.text);
                    now.is_some() && now.as_ref() == self.rows.get(&y)
                })
        };
        for m in self.matches.iter().filter(|m| m.end.0 >= top && m.start.0 < bottom) {
            if !(m.start.0..=m.end.0).all(&mut unchanged) {
                continue;
            }
            let colour = if Some(m.start) == self.chosen { CHOSEN } else { MATCH };
            let from = if m.start.0 < top {
                (0, 0)
            } else {
                (m.start.1, (m.start.0 - top) as u16)
            };
            let to = if m.end.0 >= bottom {
                (frame.cols - 1, frame.rows - 1)
            } else {
                (m.end.1, (m.end.0 - top) as u16)
            };
            paint(frame, from, to, colour);
        }
    }
}

/// Searches a line in pieces, adding each match and the text of each row it is on; true if the budget ran out.
fn search(
    regex: &Regex,
    line: &[(u32, Row)],
    deadline: Instant,
    found: &mut Vec<Match>,
    rows: &mut HashMap<u32, Vec<u8>>,
) -> bool {
    // Every cell of the line: its first byte in the line's text, and where it is.
    let mut text = Vec::new();
    let mut cells = Vec::new();
    for (y, row) in line {
        cells.extend(row.cells.iter().map(|&(at, x)| (text.len() + at, (*y, x))));
        text.extend(&row.text);
    }
    let cell = |at: usize| cells[cells.partition_point(|c| c.0 <= at).saturating_sub(1)].1;
    let mut from = 0;
    while from < cells.len() {
        // As many whole cells as fit a piece, at least one. The text before the piece is its context (`^`, `\b`).
        let start = cells[from].0;
        let to = cells[from..].partition_point(|c| c.0 - start < PIECE).max(1) + from;
        let end = cells.get(to).map_or(text.len(), |c| c.0);
        let mut at = start;
        while at <= end {
            if Instant::now() >= deadline || found.len() >= MOST {
                return true;
            }
            let Some(m) = regex.find_at(&text[..end], at) else {
                break;
            };
            if m.is_empty() {
                at = m.end() + 1;
                continue;
            }
            at = m.end();
            let (first, last) = (cell(m.start()), cell(m.end() - 1));
            for (y, row) in line.iter().filter(|(y, _)| (first.0..=last.0).contains(y)) {
                rows.entry(*y).or_insert_with(|| row.text.clone());
            }
            found.push(Match {
                start: first,
                end: last,
            });
        }
        from = to;
    }
    false
}
