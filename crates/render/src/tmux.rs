//! tmux: which of its panes holds a selection or drop, and that pane's folder. tmux draws its panes inside kurrilo's
//! terminal, so kurrilo asks tmux on the host for its active window layouts and each pane's visible text, and finds
//! the panes on its own screen by their text. All of it comes from programs kurrilo doesn't control, so anything
//! unexpected is a refusal.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::copy::{destination, folder_ok};
use crate::drag::has_ssh_segment;
use crate::herdr::{is_non_blank, wrapped};

/// Why [`folder`] didn't match a `tmux` pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderError {
    /// Output was not a valid tmux listing.
    NotTmux(&'static str),
    /// `tmux` answered, but the dropped cell didn't match a valid pane or folder.
    NotMatched(&'static str),
}

const NOT_FOUND: &str = "tmux's pane not found";
/// The most windows and panes kurrilo inspects, and the time budget for screen matching.
const WINDOWS: usize = 8;
const PANES: usize = 64;
const BUDGET: Duration = Duration::from_secs(2);

/// The command run on the host to query `tmux` alone: active clients' windows (falling back to the current window),
/// each window's pane geometry and working directory, then, after a blank line and `{nonce} %<id>`, each visible
/// pane's captured screen. Nothing in it comes from the screen.
pub fn command(nonce: &str) -> String {
    format!("sh -c '{}'", shell_body(nonce, false))
}

/// Combined POSIX `sh -c` command that queries both `herdr` and `tmux` in a single SSH round-trip, framing each
/// available multiplexer's output under `{nonce} HERDR` and `{nonce} TMUX`. Exits 0 if either answered, else 1.
pub fn mux_command(nonce: &str) -> String {
    assert!(
        !nonce.is_empty() && nonce.bytes().all(|b| b.is_ascii_alphanumeric()),
        "nonce must be ASCII alphanumeric"
    );
    format!(
        r#"sh -c 'ok=0; h=$(command -v herdr 2>/dev/null) || h=$HOME/.local/bin/herdr; if [ -x "$h" ] && s=$("$h" api snapshot 2>/dev/null); then ok=1; printf "%s HERDR\n%s\n" {nonce} "$s"; w=$(printf "%s" "$s" | grep -o "\"focused_workspace_id\":\"w[0-9A-Za-z]*\"" | cut -d\" -f4); for p in $(printf "%s" "$s" | grep -o "\"pane_id\":\"$w:p[0-9A-Za-z]*\"" | cut -d\" -f4 | sort -u); do printf "\n%s %s\n" {nonce} "$p"; "$h" pane read "$p" --source visible --format text 2>/dev/null || true; done; fi; if ({tmux_body}) 2>/dev/null; then ok=1; fi; [ "$ok" -eq 1 ]'"#,
        nonce = nonce,
        tmux_body = shell_body(nonce, true),
    )
}

/// Inner POSIX shell snippet that emits tmux pane metadata and captures on stdout, exiting 1 if tmux isn't running.
fn shell_body(nonce: &str, with_header: bool) -> String {
    assert!(
        !nonce.is_empty() && nonce.bytes().all(|b| b.is_ascii_alphanumeric()),
        "nonce must be ASCII alphanumeric"
    );
    let hdr = if with_header {
        format!(r#"[ "${{ok:-0}}" -eq 1 ] && printf "\n"; printf "%s TMUX\n" {nonce}; "#)
    } else {
        String::new()
    };
    format!(
        r##"t=$(command -v tmux 2>/dev/null) || exit 1; tab=$(printf "\t"); nl=$(printf "\nx"); nl=${{nl%x}}; ws=$("$t" list-clients -F "#{{client_activity}} #{{window_id}}" 2>/dev/null | sort -rn | cut -d" " -f2); [ -n "$ws" ] || ws=$("$t" display-message -p "#{{window_id}}" 2>/dev/null); [ -n "$ws" ] || exit 1; seen=" "; n=0; meta=""; for w in $ws; do case $w in @*[!0-9]*|@|"") continue;; @*) ;; *) continue;; esac; case $seen in *" $w "*) continue;; esac; seen="$seen$w "; n=$((n + 1)); [ "$n" -le {WINDOWS} ] || break; chunk=$("$t" list-panes -t "$w" -F "#{{window_id}}${{tab}}#{{window_width}}${{tab}}#{{window_height}}${{tab}}#{{window_zoomed_flag}}${{tab}}#{{pane_id}}${{tab}}#{{pane_left}}${{tab}}#{{pane_top}}${{tab}}#{{pane_width}}${{tab}}#{{pane_height}}${{tab}}#{{pane_active}}${{tab}}#{{pane_current_path}}" 2>/dev/null) || continue; [ -n "$chunk" ] && meta="${{meta}}${{chunk}}${{nl}}"; done; [ -n "$meta" ] || exit 1; {hdr}printf "%s" "$meta"; pseen=" "; pn=0; printf "%s" "$meta" | while IFS="$tab" read -r _ _ _ zm pid _ _ _ _ act _; do [ "$zm" = "1" ] && [ "$act" != "1" ] && continue; case $pid in %*[!0-9]*|%|"") continue;; %*) ;; *) continue;; esac; case $pseen in *" $pid "*) continue;; esac; pseen="$pseen$pid "; pn=$((pn + 1)); [ "$pn" -le {PANES} ] || break; printf "\n%s %s\n" {nonce} "$pid"; "$t" capture-pane -p -t "$pid" 2>/dev/null || true; done"##
    )
}

/// Splits the output of [`mux_command`] into `(herdr_section, tmux_section)`, each preserving its trailing newline.
/// Returns `(None, None)` if framing is malformed or a section header appears more than once.
pub fn split_mux<'a>(answer: &'a str, nonce: &str) -> (Option<&'a str>, Option<&'a str>) {
    let h_hdr = format!("{nonce} HERDR");
    let t_hdr = format!("{nonce} TMUX");
    let mut herdr_range: Option<(usize, usize)> = None;
    let mut tmux_range: Option<(usize, usize)> = None;
    let mut active: Option<(&str, usize)> = None;
    let mut offset = 0usize;
    for raw in answer.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let next = offset + raw.len();
        if line == h_hdr || line == t_hdr {
            if let Some((kind, start)) = active.take() {
                if kind == "H" {
                    herdr_range = Some((start, offset));
                } else {
                    tmux_range = Some((start, offset));
                }
            }
            let kind = if line == h_hdr { "H" } else { "T" };
            if (kind == "H" && (herdr_range.is_some() || tmux_range.is_some())) || (kind == "T" && tmux_range.is_some())
            {
                return (None, None);
            }
            active = Some((kind, next));
        }
        offset = next;
    }
    if let Some((kind, start)) = active {
        if kind == "H" {
            herdr_range = Some((start, answer.len()));
        } else {
            tmux_range = Some((start, answer.len()));
        }
    }
    let slice = |r: Option<(usize, usize)>| r.and_then(|(s, e)| (s < e).then_some(&answer[s..e]));
    (slice(herdr_range), slice(tmux_range))
}

/// The path of `name` in the folder of the tmux pane that holds `cells` (first and last, column then row, on one row)
/// of `screen`, from `answer`, what [`command`] printed.
pub fn path(
    answer: &str,
    nonce: &str,
    screen: &[Vec<String>],
    cells: [u32; 4],
    name: &str,
) -> Result<String, &'static str> {
    let (windows, texts) = parse(answer, nonce).map_err(|e| match e {
        FolderError::NotTmux(m) | FolderError::NotMatched(m) => m,
    })?;
    let [x, y, last_x, last_y] = cells.map(|c| c as i64);
    if y != last_y {
        return Err(NOT_FOUND);
    }
    let matched = match_window(&windows, &texts, screen)?;
    let idx = matched
        .window
        .panes
        .iter()
        .position(|p| {
            let (pl, pt) = (matched.left + p.x, matched.top + p.y);
            let cols = pl..pl + p.width as i64;
            cols.contains(&x) && cols.contains(&last_x) && (pt..pt + p.height as i64).contains(&y)
        })
        .ok_or("tmux's pane not found (outside)")?;
    verify_target(&matched, idx, screen).ok_or("tmux's pane not found (drift)")?;
    let pane = &matched.window.panes[idx];
    let folder = pane
        .folder
        .as_deref()
        .ok_or("tmux's pane not found (no folder)")?
        .trim_end_matches('/');
    let path = format!("{folder}/{name}");
    (folder_ok(&path) && !has_ssh_segment(&path))
        .then_some(path)
        .ok_or("The pane's folder can't be copied from")
}

/// The normalized destination folder (ending in `/`) of the `tmux` pane at screen `cell` (`Some((col, row))` for a
/// mouse drop) or the active `tmux` pane (`None` for a keyboard paste), from `answer`, what [`command`] printed.
pub fn folder(
    answer: &str,
    nonce: &str,
    screen: &[Vec<String>],
    cell: Option<(u32, u32)>,
) -> Result<String, FolderError> {
    let (windows, texts) = parse(answer, nonce)?;
    let matched = match_window(&windows, &texts, screen).map_err(FolderError::NotMatched)?;
    let idx = match cell {
        Some((col, row)) => {
            let (cx, cy) = (i64::from(col), i64::from(row));
            let mut hit = None;
            for (idx, pane) in matched.window.panes.iter().enumerate() {
                let (pl, pt) = (matched.left + pane.x, matched.top + pane.y);
                if (pl..pl + pane.width as i64).contains(&cx)
                    && (pt..pt + pane.height as i64).contains(&cy)
                    && hit.replace(idx).is_some()
                {
                    return Err(FolderError::NotMatched(NOT_FOUND));
                }
            }
            hit.ok_or(FolderError::NotMatched(NOT_FOUND))?
        }
        None => matched
            .window
            .panes
            .iter()
            .position(|p| p.active)
            .ok_or(FolderError::NotMatched(NOT_FOUND))?,
    };
    verify_target(&matched, idx, screen).ok_or(FolderError::NotMatched(NOT_FOUND))?;
    let raw = matched.window.panes[idx]
        .folder
        .as_deref()
        .ok_or(FolderError::NotMatched(NOT_FOUND))?;
    folder_ok(raw)
        .then(|| destination(raw))
        .ok_or(FolderError::NotMatched("The pane's folder can't be copied to"))
}

struct Pane {
    id: String,
    x: i64,
    y: i64,
    width: usize,
    height: usize,
    active: bool,
    folder: Option<String>,
}

struct Window {
    size: (i64, i64),
    zoomed: bool,
    panes: Vec<Pane>,
}

struct MatchedWindow<'a> {
    window: &'a Window,
    left: i64,
    top: i64,
    found: Vec<usize>,
    wrapped_rows: Vec<Vec<Vec<String>>>,
}

fn window_id_ok(id: &str) -> bool {
    id.strip_prefix('@')
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn pane_id_ok(id: &str) -> bool {
    id.strip_prefix('%')
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn parse_u16(s: &str) -> Option<i64> {
    s.parse::<u16>().ok().map(i64::from)
}

type PaneTexts<'a> = HashMap<&'a str, Vec<&'a str>>;

/// Parses tmux metadata lines (before the first empty line) and nonce-delimited pane captures (after it).
fn parse<'a>(answer: &'a str, nonce: &str) -> Result<(Vec<Window>, PaneTexts<'a>), FolderError> {
    let mut lines = answer
        .strip_suffix('\n')
        .ok_or(FolderError::NotTmux(NOT_FOUND))?
        .split('\n');
    let mut windows: Vec<Window> = Vec::new();
    let mut win_idx: HashMap<String, usize> = HashMap::new();
    let mut total_panes = 0usize;
    let mut saw_blank = false;

    for line in lines.by_ref() {
        if line.is_empty() {
            saw_blank = true;
            break;
        }
        let mut cols = line.splitn(11, '\t');
        let wid = cols.next().ok_or(FolderError::NotTmux(NOT_FOUND))?;
        let ww = cols.next().and_then(parse_u16).ok_or(FolderError::NotTmux(NOT_FOUND))?;
        let wh = cols.next().and_then(parse_u16).ok_or(FolderError::NotTmux(NOT_FOUND))?;
        let zm = match cols.next() {
            Some("0") => false,
            Some("1") => true,
            _ => return Err(FolderError::NotTmux(NOT_FOUND)),
        };
        let pid = cols.next().ok_or(FolderError::NotTmux(NOT_FOUND))?;
        let px = cols.next().and_then(parse_u16).ok_or(FolderError::NotTmux(NOT_FOUND))?;
        let py = cols.next().and_then(parse_u16).ok_or(FolderError::NotTmux(NOT_FOUND))?;
        let pw = cols.next().and_then(parse_u16).ok_or(FolderError::NotTmux(NOT_FOUND))?;
        let ph = cols.next().and_then(parse_u16).ok_or(FolderError::NotTmux(NOT_FOUND))?;
        let active = match cols.next() {
            Some("0") => false,
            Some("1") => true,
            _ => return Err(FolderError::NotTmux(NOT_FOUND)),
        };
        let cwd = cols.next().ok_or(FolderError::NotTmux(NOT_FOUND))?;
        if !window_id_ok(wid) || !pane_id_ok(pid) || ww <= 0 || wh <= 0 || pw <= 0 || ph <= 0 {
            return Err(FolderError::NotTmux(NOT_FOUND));
        }
        let idx = match win_idx.get(wid) {
            Some(&i) => {
                if windows[i].size != (ww, wh) || windows[i].zoomed != zm {
                    return Err(FolderError::NotMatched(NOT_FOUND));
                }
                i
            }
            None => {
                if windows.len() >= WINDOWS {
                    return Err(FolderError::NotMatched(NOT_FOUND));
                }
                let i = windows.len();
                win_idx.insert(wid.to_string(), i);
                windows.push(Window {
                    size: (ww, wh),
                    zoomed: zm,
                    panes: Vec::new(),
                });
                i
            }
        };
        if zm && !active {
            continue;
        }
        total_panes += 1;
        if total_panes > PANES {
            return Err(FolderError::NotMatched(NOT_FOUND));
        }
        let win = &mut windows[idx];
        if px + pw > ww || py + ph > wh {
            return Err(FolderError::NotMatched(NOT_FOUND));
        }
        if win.panes.iter().any(|p| p.id == pid) || (active && win.panes.iter().any(|p| p.active)) {
            return Err(FolderError::NotMatched(NOT_FOUND));
        }
        let r = [px, py, px + pw, py + ph];
        if win.panes.iter().any(|p| {
            let o = [p.x, p.y, p.x + p.width as i64, p.y + p.height as i64];
            r[0] < o[2] && o[0] < r[2] && r[1] < o[3] && o[1] < r[3]
        }) {
            return Err(FolderError::NotMatched(NOT_FOUND));
        }
        win.panes.push(Pane {
            id: pid.to_string(),
            x: px,
            y: py,
            width: pw as usize,
            height: ph as usize,
            active,
            folder: (!cwd.is_empty()).then(|| cwd.to_string()),
        });
    }

    if !saw_blank || windows.is_empty() || windows.iter().any(|w| w.panes.is_empty()) {
        return Err(FolderError::NotTmux(NOT_FOUND));
    }
    let texts = segments(lines, nonce).ok_or(FolderError::NotMatched("tmux's pane not found (segments)"))?;
    Ok((windows, texts))
}

/// Each pane's captured lines, by id: a line of `{nonce} %<id>` starts one, and each but the last ends with the empty
/// line the command prints before the next.
fn segments<'a>(mut lines: impl Iterator<Item = &'a str>, nonce: &str) -> Option<HashMap<&'a str, Vec<&'a str>>> {
    let header = |line: &'a str| line.strip_prefix(nonce)?.strip_prefix(' ');
    let mut out: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut id = header(lines.next()?).filter(|id| pane_id_ok(id))?;
    let mut text = Vec::new();
    for line in lines {
        match header(line) {
            Some(next) => {
                (pane_id_ok(next) && text.pop() == Some("")).then_some(())?;
                out.insert(id, std::mem::take(&mut text)).is_none().then_some(())?;
                id = next;
            }
            None => text.push(line),
        }
    }
    out.insert(id, text).is_none().then_some(out)
}

/// Finds the unique tmux window whose captured panes match `screen`.
fn match_window<'a>(
    windows: &'a [Window],
    texts: &HashMap<&str, Vec<&str>>,
    screen: &[Vec<String>],
) -> Result<MatchedWindow<'a>, &'static str> {
    let columns = screen.iter().map(Vec::len).min().unwrap_or(0) as i64;
    let deadline = Instant::now() + BUDGET;
    let mut best: Option<MatchedWindow<'a>> = None;

    for window in windows {
        let mut origin: Option<(i64, i64)> = None;
        let mut found = Vec::new();
        let mut wrapped_rows = Vec::with_capacity(window.panes.len());
        let mut consistent = true;

        for (idx, pane) in window.panes.iter().enumerate() {
            let Some(text) = texts.get(pane.id.as_str()) else {
                consistent = false;
                break;
            };
            let mut rows = wrapped(text, pane.width);
            while rows.len() > pane.height && rows.last().is_some_and(|r| !is_non_blank(r)) {
                rows.pop();
            }
            let visible = &rows[..rows.len().min(pane.height)];
            let at = once(visible, pane, screen, deadline)?;
            wrapped_rows.push(rows);
            let Some(at) = at else {
                continue;
            };
            let area = (at.0 - pane.x, at.1 - pane.y);
            if *origin.get_or_insert(area) != area {
                consistent = false;
                break;
            }
            found.push(idx);
        }

        if !consistent {
            continue;
        }
        let Some((left, top)) = origin else {
            continue;
        };
        if left < 0 || top < 0 || left + window.size.0 > columns || top + window.size.1 > screen.len() as i64 {
            continue;
        }
        if best.is_some() {
            return Err("tmux's pane not found (ambiguous)");
        }
        best = Some(MatchedWindow {
            window,
            left,
            top,
            found,
            wrapped_rows,
        });
    }
    best.ok_or("tmux's pane not found (no match)")
}

/// Verifies a sparse target pane (one that did not anchor `origin` itself) still matches `screen` at its computed
/// window offset.
fn verify_target(matched: &MatchedWindow<'_>, idx: usize, screen: &[Vec<String>]) -> Option<()> {
    if matched.found.contains(&idx) {
        return Some(());
    }
    let pane = &matched.window.panes[idx];
    let (pl, pt) = (matched.left + pane.x, matched.top + pane.y);
    let cols_u = screen.iter().map(Vec::len).min().unwrap_or(0);
    let visible = &matched.wrapped_rows[idx][..matched.wrapped_rows[idx].len().min(pane.height)];
    if pl < 0
        || pt < 0
        || (pt as usize) + pane.height > screen.len()
        || (pl as usize) + pane.width > cols_u
        || !fits(visible, pane, screen, pt as usize, pl as usize)
    {
        return None;
    }
    Some(())
}

/// Counts `(matched_rows, matched_non_blank_rows)` of `rows` against `screen` at `(left, top)`.
fn match_counts(rows: &[Vec<String>], pane: &Pane, screen: &[Vec<String>], top: usize, left: usize) -> (usize, usize) {
    let cell = |r: usize, c: usize| rows.get(r).and_then(|r| r.get(c)).map_or(" ", String::as_str);
    let (mut matched, mut matched_non_blank) = (0usize, 0usize);
    for r in 0..pane.height {
        let line = &screen[top + r];
        if (0..pane.width).all(|c| line[left + c] == cell(r, c)) {
            matched += 1;
            if rows.get(r).is_some_and(|row| is_non_blank(row)) {
                matched_non_blank += 1;
            }
        }
    }
    (matched, matched_non_blank)
}

/// Whether `rows` matches `screen` at `(left, top)`, allowing up to 25% of rows to differ (e.g. a ticking status
/// line or spinner during the SSH round-trip) when the pane has at least 3 non-blank rows, or requiring an exact
/// match for sparser panes.
fn fits(rows: &[Vec<String>], pane: &Pane, screen: &[Vec<String>], top: usize, left: usize) -> bool {
    let (matched, matched_non_blank) = match_counts(rows, pane, screen, top, left);
    if matched == pane.height {
        return true;
    }
    let non_blank = rows.iter().take(pane.height).filter(|r| is_non_blank(r)).count();
    non_blank >= 3 && matched * 4 >= pane.height * 3 && matched_non_blank * 4 >= non_blank * 3 && matched_non_blank >= 3
}

/// Where the pane's block is on `screen` when it is uniquely best: exact match (requiring >= 2 non-blank rows) or
/// fuzzy match (>= 75% of all rows and >= 75% / at least 3 non-blank rows identical); an error past `deadline`.
fn once(
    rows: &[Vec<String>],
    pane: &Pane,
    screen: &[Vec<String>],
    deadline: Instant,
) -> Result<Option<(i64, i64)>, &'static str> {
    let non_blank = rows.iter().take(pane.height).filter(|r| is_non_blank(r)).count();
    if non_blank < 2 {
        return Ok(None);
    }
    let columns = screen.iter().map(Vec::len).min().unwrap_or(0);
    let mut best_score = 0usize;
    let mut best_place = None;
    let mut tied = false;
    for top in 0..(screen.len() + 1).saturating_sub(pane.height) {
        if Instant::now() > deadline {
            return Err("tmux's answer took too long to match");
        }
        for left in 0..(columns + 1).saturating_sub(pane.width) {
            let (matched, matched_non_blank) = match_counts(rows, pane, screen, top, left);
            let ok = if matched == pane.height {
                true
            } else {
                non_blank >= 3
                    && matched * 4 >= pane.height * 3
                    && matched_non_blank * 4 >= non_blank * 3
                    && matched_non_blank >= 3
            };
            if !ok || matched < best_score {
                continue;
            }
            if matched > best_score {
                best_score = matched;
                best_place = Some((left as i64, top as i64));
                tied = false;
            } else {
                tied = true;
            }
        }
    }
    Ok(if tied { None } else { best_place })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: &str = "0123456789abcdef";

    fn paint(screen: &mut [Vec<String>], left: usize, top: usize, lines: &[&str]) {
        for (r, line) in lines.iter().enumerate() {
            for (c, ch) in line.chars().enumerate() {
                screen[top + r][left + c] = ch.to_string();
            }
        }
    }

    fn two_pane_screen(top_offset: usize) -> (Vec<Vec<String>>, String) {
        // 41x11 screen: two 20x10 panes side by side with a 1-column tmux border at col 20, plus 1 status row.
        let mut screen = vec![vec![" ".to_string(); 41]; 11];
        let left_lines = ["$ ls", "alpha.txt", "beta.txt", "$ "];
        let right_lines = ["$ ls", "gamma.txt", "delta.txt", "$ "];
        paint(&mut screen, 0, top_offset, &left_lines);
        paint(&mut screen, 21, top_offset, &right_lines);
        for r in 0..10 {
            screen[top_offset + r][20] = "│".into();
        }
        let status_row = if top_offset == 0 { 10 } else { 0 };
        paint(&mut screen, 0, status_row, &["[0] 0:bash*"]);

        let answer = format!(
            "@0\t41\t10\t0\t%0\t0\t0\t20\t10\t0\t/home/alice/left\n\
             @0\t41\t10\t0\t%1\t21\t0\t20\t10\t1\t/home/alice/right\n\
             \n\
             {NONCE} %0\n\
             $ ls\nalpha.txt\nbeta.txt\n$ \n\n\n\n\n\n\n\
             \n\
             {NONCE} %1\n\
             $ ls\ngamma.txt\ndelta.txt\n$ \n\n\n\n\n\n\n"
        );
        (screen, answer)
    }

    #[test]
    fn resolves_drag_out_and_drag_in_for_both_panes_and_status_positions() {
        for top_offset in [0usize, 1] {
            let (screen, answer) = two_pane_screen(top_offset);
            let row = (top_offset + 1) as u32;
            assert_eq!(
                path(&answer, NONCE, &screen, [0, row, 8, row], "alpha.txt"),
                Ok("/home/alice/left/alpha.txt".into())
            );
            assert_eq!(
                path(&answer, NONCE, &screen, [21, row, 29, row], "gamma.txt"),
                Ok("/home/alice/right/gamma.txt".into())
            );
            // Selection on the border column fails.
            assert!(path(&answer, NONCE, &screen, [20, row, 20, row], "x").is_err());

            // Drag-in by mouse cell and keyboard paste (active pane = %1).
            assert_eq!(
                folder(&answer, NONCE, &screen, Some((5, row))),
                Ok("/home/alice/left/".into())
            );
            assert_eq!(
                folder(&answer, NONCE, &screen, Some((25, row))),
                Ok("/home/alice/right/".into())
            );
            assert_eq!(folder(&answer, NONCE, &screen, None), Ok("/home/alice/right/".into()));
            // Drop on the border or status line fails as NotMatched.
            assert!(matches!(
                folder(&answer, NONCE, &screen, Some((20, row))),
                Err(FolderError::NotMatched(_))
            ));
        }
    }

    #[test]
    fn zoomed_window_ignores_inactive_panes_and_matches_active_pane() {
        let mut screen = vec![vec![" ".to_string(); 40]; 11];
        paint(&mut screen, 0, 0, &["$ ls", "zoomed.txt", "more.txt", "$ "]);
        let answer = format!(
            "@0\t40\t10\t1\t%0\t0\t0\t20\t10\t0\t/home/alice/hidden\n\
             @0\t40\t10\t1\t%1\t0\t0\t40\t10\t1\t/home/alice/zoomed\n\
             \n\
             {NONCE} %1\n\
             $ ls\nzoomed.txt\nmore.txt\n$ \n\n\n\n\n\n\n"
        );
        assert_eq!(
            path(&answer, NONCE, &screen, [0, 1, 9, 1], "zoomed.txt"),
            Ok("/home/alice/zoomed/zoomed.txt".into())
        );
        assert_eq!(
            folder(&answer, NONCE, &screen, Some((30, 5))),
            Ok("/home/alice/zoomed/".into())
        );
    }

    #[test]
    fn sparse_sibling_pane_is_verified_from_anchor() {
        let mut screen = vec![vec![" ".to_string(); 41]; 11];
        paint(&mut screen, 0, 0, &["$ ls", "alpha.txt", "beta.txt", "$ "]);
        paint(&mut screen, 21, 0, &["$ "]);
        let answer = format!(
            "@0\t41\t10\t0\t%0\t0\t0\t20\t10\t0\t/home/alice/left\n\
             @0\t41\t10\t0\t%1\t21\t0\t20\t10\t1\t/home/alice/empty\n\
             \n\
             {NONCE} %0\n\
             $ ls\nalpha.txt\nbeta.txt\n$ \n\n\n\n\n\n\n\
             \n\
             {NONCE} %1\n\
             $ \n\n\n\n\n\n\n\n\n\n"
        );
        assert_eq!(
            folder(&answer, NONCE, &screen, Some((25, 0))),
            Ok("/home/alice/empty/".into())
        );
        // If the sparse pane drifted on screen, refuse it.
        screen[0][21] = "X".into();
        assert!(matches!(
            folder(&answer, NONCE, &screen, Some((25, 0))),
            Err(FolderError::NotMatched(_))
        ));
    }

    #[test]
    fn refuses_ssh_folder_and_overlapping_rects_and_bad_ids() {
        let (screen, answer) = two_pane_screen(0);
        let ssh_dir = answer.replace("/home/alice/left", "/home/alice/.ssh");
        assert!(path(&ssh_dir, NONCE, &screen, [0, 1, 8, 1], "id_ed25519").is_err());

        // Bad pane id
        let bad_id = answer.replace("%0", "0");
        assert!(matches!(
            folder(&bad_id, NONCE, &screen, Some((1, 1))),
            Err(FolderError::NotTmux(_))
        ));

        // Overlapping panes in unzoomed window
        let overlap = answer.replace("%1\t21\t0\t20\t10", "%1\t10\t0\t20\t10");
        assert!(matches!(
            folder(&overlap, NONCE, &screen, Some((1, 1))),
            Err(FolderError::NotMatched(_))
        ));

        // Multiple active panes in one window
        let two_active = answer.replace("%0\t0\t0\t20\t10\t0\t", "%0\t0\t0\t20\t10\t1\t");
        assert!(matches!(
            folder(&two_active, NONCE, &screen, None),
            Err(FolderError::NotMatched(_))
        ));
    }

    #[test]
    fn split_mux_extracts_either_or_both_sections() {
        let both = format!("{NONCE} HERDR\n{{\"ok\":1}}\n{NONCE} TMUX\n@0\t80\t24\n");
        assert_eq!(split_mux(&both, NONCE), (Some("{\"ok\":1}\n"), Some("@0\t80\t24\n")));
        let tmux_only = format!("{NONCE} TMUX\n@0\t80\t24\n");
        assert_eq!(split_mux(&tmux_only, NONCE), (None, Some("@0\t80\t24\n")));
        let dup = format!("{NONCE} TMUX\na\n{NONCE} TMUX\nb\n");
        assert_eq!(split_mux(&dup, NONCE), (None, None));
        let reversed = format!("{NONCE} TMUX\na\n{NONCE} HERDR\nb\n");
        assert_eq!(split_mux(&reversed, NONCE), (None, None));
    }

    #[cfg(unix)]
    #[test]
    fn live_tmux_server_round_trip() {
        use std::process::Command;

        if Command::new("tmux").arg("-V").output().is_err() {
            return;
        }
        let sock = format!("kurrilo-test-{}", std::process::id());
        let cleanup = || {
            let _ = Command::new("tmux")
                .env_remove("TMUX")
                .args(["-L", &sock, "kill-server"])
                .status();
        };
        let started = Command::new("tmux")
            .env_remove("TMUX")
            .args([
                "-L",
                &sock,
                "-f",
                "/dev/null",
                "new-session",
                "-d",
                "-x",
                "41",
                "-y",
                "10",
                "-c",
                "/tmp",
                "printf 'left-one\\nleft-two\\nleft-three\\n'; sleep 5",
            ])
            .status()
            .is_ok_and(|s| s.success());
        if !started {
            cleanup();
            return;
        }
        let split_ok = Command::new("tmux")
            .env_remove("TMUX")
            .args([
                "-L",
                &sock,
                "split-window",
                "-h",
                "-c",
                "/var/tmp",
                "printf 'right-one\\nright-two\\nright-three\\n'; sleep 5",
            ])
            .status()
            .is_ok_and(|s| s.success());
        if !split_ok {
            cleanup();
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
        let alive = Command::new("tmux")
            .env_remove("TMUX")
            .args(["-L", &sock, "list-panes"])
            .output()
            .is_ok_and(|o| o.status.success());
        if !alive {
            cleanup();
            return;
        }

        // Run the exact shell command with a dedicated socket via `-L <sock>`.
        let script = shell_body(NONCE, false).replace(r#""$t" "#, &format!(r#""$t" -L {sock} "#));
        let out = Command::new("sh")
            .env_remove("TMUX")
            .args(["-c", &script])
            .output()
            .expect("sh failed");
        cleanup();
        assert!(
            out.status.success(),
            "tmux query failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let answer = String::from_utf8(out.stdout).expect("utf8");

        let mut screen = vec![vec![" ".to_string(); 41]; 11];
        paint(&mut screen, 0, 0, &["left-one", "left-two", "left-three"]);
        paint(&mut screen, 21, 0, &["right-one", "right-two", "right-three"]);
        for row in screen.iter_mut().take(10) {
            row[20] = "│".into();
        }
        assert_eq!(
            path(&answer, NONCE, &screen, [0, 0, 7, 0], "left-one"),
            Ok("/tmp/left-one".into())
        );
        assert_eq!(
            path(&answer, NONCE, &screen, [21, 0, 29, 0], "right-one"),
            Ok("/var/tmp/right-one".into())
        );
        assert_eq!(folder(&answer, NONCE, &screen, Some((2, 2))), Ok("/tmp/".into()));
        assert_eq!(folder(&answer, NONCE, &screen, Some((25, 2))), Ok("/var/tmp/".into()));
    }
}
