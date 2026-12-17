//! herdr: which of its panes holds a selection, and that pane's folder. herdr draws its panes inside kurrilo's
//! one, so kurrilo asks herdr on the host for its layout and each pane's text, and finds the panes on its own screen
//! by their text. All of it comes from programs kurrilo doesn't control, so anything unexpected is a refusal.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use kurrilo_vt::codepoint_width;

use crate::copy::{destination, folder_ok};
use serde_json::Value;

/// Why [`folder`] didn't match a `herdr` pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderError {
    /// Snapshot was not JSON or protocol did not match 22.
    NotHerdr(&'static str),
    /// Protocol 22 `herdr` answered, but the dropped cell didn't match a valid pane or folder.
    NotMatched(&'static str),
}

/// The herdr protocol the parsing was written for (herdr 0.9.5).
const PROTOCOL: u64 = 22;
/// herdr's scrollbar, in the column after a pane's text: blank, or a glyph 0.9.5 draws.
const SCROLLBAR: [&str; 3] = [" ", "▕", "▐"];
const NOT_FOUND: &str = "herdr's pane not found";
/// The most panes in one tab kurrilo matches, and the time it gives the match: a crafted answer can make each pane's
/// search slow.
const PANES: usize = 64;
const BUDGET: Duration = Duration::from_secs(2);

/// The command run on the host, given to its login shell: herdr's snapshot, then, after a line of `nonce` and the pane's
/// id, each pane of the focused workspace present in the snapshot as drawn (base-36 `[0-9A-Za-z]+` ids).
/// Nothing in it comes from the screen.
pub fn command(nonce: &str) -> String {
    format!(
        r#"sh -c 'h=$(command -v herdr) || h=$HOME/.local/bin/herdr; s=$("$h" api snapshot) || exit 1; printf "%s\n" "$s"; w=$(printf "%s" "$s" | grep -o "\"focused_workspace_id\":\"w[0-9A-Za-z]*\"" | cut -d\" -f4); for p in $(printf "%s" "$s" | grep -o "\"pane_id\":\"$w:p[0-9A-Za-z]*\"" | cut -d\" -f4 | sort -u); do printf "\n%s %s\n" {nonce} "$p"; "$h" pane read "$p" --source visible --format text || true; done'"#
    )
}

/// The path of `name` in the folder of the herdr pane that holds `cells` (first and last, column then row, on one row)
/// of `screen`, from `answer`, what [`command`] printed.
pub fn path(
    answer: &str,
    nonce: &str,
    screen: &[Vec<String>],
    cells: [u32; 4],
    name: &str,
) -> Result<String, &'static str> {
    let mut lines = answer.strip_suffix('\n').ok_or(NOT_FOUND)?.split('\n');
    let snapshot: Value = serde_json::from_str(lines.next().ok_or(NOT_FOUND)?).map_err(|_| NOT_FOUND)?;
    let snapshot = &snapshot["result"]["snapshot"];
    if snapshot["protocol"].as_u64() != Some(PROTOCOL) {
        return Err("herdr isn't a version kurrilo knows");
    }
    let texts = segments(lines, nonce).ok_or("herdr's pane not found (segments)")?;
    let Layout {
        panes,
        size: (width, height),
        ..
    } = layout(snapshot).ok_or("herdr's pane not found (layout)")?;
    let [x, y, last_x, last_y] = cells.map(|c| c as i64);
    if y != last_y {
        return Err(NOT_FOUND);
    }
    let (mut origin, mut found, deadline) = (None, Vec::new(), Instant::now() + BUDGET);
    let mut wrapped_rows = Vec::with_capacity(panes.len());
    for (idx, pane) in panes.iter().enumerate() {
        let text = texts.get(pane.id.as_str()).ok_or("herdr's pane not found (text)")?;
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
            return Err("herdr's pane not found (origin)");
        }
        found.push(idx);
    }
    let (left, top) = origin.ok_or("herdr's pane not found (no match)")?;
    let columns = screen.iter().map(Vec::len).min().unwrap_or(0) as i64;
    if left < 0 || top < 0 || left + width > columns || top + height > screen.len() as i64 {
        return Err("herdr's pane not found (bounds)");
    }
    let idx = panes
        .iter()
        .position(|p| {
            let (pl, pt) = (left + p.x, top + p.y);
            let cols = pl..pl + p.width as i64;
            cols.contains(&x) && cols.contains(&last_x) && (pt..pt + p.height as i64).contains(&y)
        })
        .ok_or("herdr's pane not found (outside)")?;
    let pane = &panes[idx];
    if !found.contains(&idx) {
        let (pl, pt) = (left + pane.x, top + pane.y);
        let cols_u = columns as usize;
        let visible = &wrapped_rows[idx][..wrapped_rows[idx].len().min(pane.height)];
        if pl < 0
            || pt < 0
            || (pt as usize) + pane.height > screen.len()
            || (pl as usize) + pane.width >= cols_u
            || !fits(visible, pane, screen, pt as usize, pl as usize)
        {
            return Err("herdr's pane not found (drift)");
        }
    }
    let path = format!(
        "{}/{name}",
        pane.folder
            .as_deref()
            .ok_or("herdr's pane not found (no folder)")?
            .trim_end_matches('/')
    );
    folder_ok(&path)
        .then_some(path)
        .ok_or("The pane's folder can't be copied from")
}

/// The normalized destination folder (ending in `/`) of the `herdr` pane at screen `cell` (`Some((col, row))` for a
/// mouse drop) or the focused `herdr` pane (`None` for a keyboard paste), from `answer`, what [`command`]
/// printed. Allows a sparse (`< 3` non-blank lines) target pane when at least one sibling pane anchors `origin`
/// and the target pane's cells and scrollbar match `screen`.
pub fn folder(
    answer: &str,
    nonce: &str,
    screen: &[Vec<String>],
    cell: Option<(u32, u32)>,
) -> Result<String, FolderError> {
    let mut lines = answer
        .strip_suffix('\n')
        .ok_or(FolderError::NotHerdr(NOT_FOUND))?
        .split('\n');
    let snapshot: Value = serde_json::from_str(lines.next().ok_or(FolderError::NotHerdr(NOT_FOUND))?)
        .map_err(|_| FolderError::NotHerdr(NOT_FOUND))?;
    let snapshot = &snapshot["result"]["snapshot"];
    if snapshot["protocol"].as_u64() != Some(PROTOCOL) {
        return Err(FolderError::NotHerdr("herdr isn't a version kurrilo knows"));
    }
    let texts = segments(lines, nonce).ok_or(FolderError::NotMatched(NOT_FOUND))?;
    let Layout {
        panes,
        size: (width, height),
        focused,
    } = layout(snapshot).ok_or(FolderError::NotMatched(NOT_FOUND))?;
    let (mut origin, mut found, deadline) = (None, Vec::new(), Instant::now() + BUDGET);
    let mut wrapped_rows = Vec::with_capacity(panes.len());
    for (idx, pane) in panes.iter().enumerate() {
        let text = texts.get(pane.id.as_str()).ok_or(FolderError::NotMatched(NOT_FOUND))?;
        let mut rows = wrapped(text, pane.width);
        while rows.len() > pane.height && rows.last().is_some_and(|r| !is_non_blank(r)) {
            rows.pop();
        }
        let visible = &rows[..rows.len().min(pane.height)];
        let at = once(visible, pane, screen, deadline).map_err(FolderError::NotMatched)?;
        wrapped_rows.push(rows);
        let Some(at) = at else {
            continue;
        };
        let area = (at.0 - pane.x, at.1 - pane.y);
        if *origin.get_or_insert(area) != area {
            return Err(FolderError::NotMatched(NOT_FOUND));
        }
        found.push(idx);
    }
    let (left, top) = origin.ok_or(FolderError::NotMatched(NOT_FOUND))?;
    let columns = screen.iter().map(Vec::len).min().unwrap_or(0) as i64;
    if left < 0 || top < 0 || left + width > columns || top + height > screen.len() as i64 {
        return Err(FolderError::NotMatched(NOT_FOUND));
    }
    let idx = match cell {
        Some((col, row)) => {
            let (cx, cy) = (i64::from(col), i64::from(row));
            let mut matched = None;
            for (idx, pane) in panes.iter().enumerate() {
                let (pl, pt) = (left + pane.x, top + pane.y);
                if (pl..pl + pane.width as i64).contains(&cx)
                    && (pt..pt + pane.height as i64).contains(&cy)
                    && matched.replace(idx).is_some()
                {
                    return Err(FolderError::NotMatched(NOT_FOUND));
                }
            }
            matched.ok_or(FolderError::NotMatched(NOT_FOUND))?
        }
        None => {
            let id = focused.as_deref().ok_or(FolderError::NotMatched(NOT_FOUND))?;
            panes
                .iter()
                .position(|p| p.id == id)
                .ok_or(FolderError::NotMatched(NOT_FOUND))?
        }
    };
    let pane = &panes[idx];
    if !found.contains(&idx) {
        let (pl, pt) = (left + pane.x, top + pane.y);
        let cols_u = columns as usize;
        let visible = &wrapped_rows[idx][..wrapped_rows[idx].len().min(pane.height)];
        if pl < 0
            || pt < 0
            || (pt as usize) + pane.height > screen.len()
            || (pl as usize) + pane.width >= cols_u
            || !fits(visible, pane, screen, pt as usize, pl as usize)
        {
            return Err(FolderError::NotMatched(NOT_FOUND));
        }
    }
    let raw = pane.folder.as_deref().ok_or(FolderError::NotMatched(NOT_FOUND))?;
    folder_ok(raw)
        .then(|| destination(raw))
        .ok_or(FolderError::NotMatched("The pane's folder can't be copied to"))
}

/// Each pane's lines, by id: a line of `nonce` and an id starts one, and each but the last ends with the empty line
/// the command prints before the next. `None` for anything else, or an id twice.
fn segments<'a>(mut lines: impl Iterator<Item = &'a str>, nonce: &str) -> Option<HashMap<&'a str, Vec<&'a str>>> {
    let header = |line: &'a str| line.strip_prefix(nonce)?.strip_prefix(' ');
    if !lines.next()?.is_empty() {
        return None;
    }
    let mut out: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut id = header(lines.next()?).filter(|id| pane_id(id))?;
    let mut text = Vec::new();
    for line in lines {
        match header(line) {
            Some(next) => {
                (pane_id(next) && text.pop() == Some("")).then_some(())?;
                out.insert(id, std::mem::take(&mut text)).is_none().then_some(())?;
                id = next;
            }
            None => text.push(line),
        }
    }
    out.insert(id, text).is_none().then_some(out)
}

/// `w<alnum>:p<alnum>`, as herdr names a pane (base-36 ids such as `w12:pC`, `w1H:p1`, `wZ:p1`).
fn pane_id(id: &str) -> bool {
    let part = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric());
    id.strip_prefix('w')
        .and_then(|id| id.split_once(":p"))
        .is_some_and(|(w, p)| part(w) && part(p))
}

/// A pane of the focused workspace's active tab: its text's place in herdr's area, its size in cells, and the folder
/// of its program, else of its shell.
struct Pane {
    id: String,
    x: i64,
    y: i64,
    width: usize,
    height: usize,
    folder: Option<String>,
}

struct Layout {
    panes: Vec<Pane>,
    size: (i64, i64),
    focused: Option<String>,
}

/// The panes of the focused workspace's active tab, the size of herdr's area, and the focused pane id.
fn layout(snapshot: &Value) -> Option<Layout> {
    let workspace = snapshot["focused_workspace_id"].as_str()?;
    let workspaces = snapshot["workspaces"].as_array()?;
    let tab = workspaces.iter().find(|w| w["workspace_id"] == workspace)?["active_tab_id"].as_str()?;
    let layout = snapshot["layouts"].as_array()?.iter().find(|l| l["tab_id"] == tab)?;
    let focused = layout["focused_pane_id"].as_str().map(str::to_string);
    let rects: Vec<(&str, &Value)> = match layout["zoomed"].as_bool()? {
        true => vec![(layout["focused_pane_id"].as_str()?, &layout["area"])],
        false => layout["panes"]
            .as_array()?
            .iter()
            .map(|p| Some((p["pane_id"].as_str()?, &p["rect"])))
            .collect::<Option<_>>()?,
    };
    let mut ids = HashSet::new();
    if rects.len() > PANES || !rects.iter().all(|(id, _)| ids.insert(*id)) {
        return None;
    }
    let panes = snapshot["panes"].as_array()?;
    // Bounded, so no sum of them overflows.
    let number = |v: &Value| v.as_u64().filter(|&n| n <= u16::MAX.into()).map(|n| n as i64);
    let area = &layout["area"];
    let size = (number(&area["width"])?, number(&area["height"])?);
    let mut raw_rects: Vec<[i64; 4]> = Vec::with_capacity(rects.len());
    let panes = rects
        .into_iter()
        .map(|(id, rect)| {
            let state = panes.iter().find(|p| p["pane_id"] == id)?;
            let rows = number(&state["scroll"]["viewport_rows"])?;
            let [x, y, width, height] = ["x", "y", "width", "height"].map(|k| number(&rect[k]));
            let (x, y, width, height) = (x?, y?, width?, height?);
            // Every pane rect must sit inside `area` and not overlap another pane.
            if width <= 0 || height <= 0 || x + width > size.0 || y + height > size.1 {
                return None;
            }
            let r = [x, y, x + width, y + height];
            if raw_rects
                .iter()
                .any(|o| r[0] < o[2] && o[0] < r[2] && r[1] < o[3] && o[1] < r[3])
            {
                return None;
            }
            raw_rects.push(r);
            // Borders drawn, or none; anything else is a look kurrilo doesn't know.
            let inset = match height - rows {
                2 => 1,
                0 => 0,
                _ => return None,
            };
            Some(Pane {
                id: id.to_string(),
                x: x + inset,
                y: y + inset,
                // The last column is the scrollbar's.
                width: usize::try_from(width - 2 * inset - 1).ok().filter(|&w| w > 0)?,
                height: usize::try_from(rows).ok().filter(|&h| h > 0)?,
                folder: [&state["foreground_cwd"], &state["cwd"]]
                    .into_iter()
                    .find_map(|f| f.as_str().filter(|f| !f.is_empty()))
                    .map(str::to_string),
            })
        })
        .collect::<Option<_>>()?;
    Some(Layout { panes, size, focused })
}

/// The lines as rows of `width` cells, as the pane's terminal draws them: a longer line goes on in the next row, and a
/// wide character that doesn't fit leaves a blank. Leading zero-width characters on a row are ignored.
pub(crate) fn wrapped(lines: &[&str], width: usize) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for line in lines {
        let mut row: Vec<String> = Vec::new();
        for c in line.chars() {
            match codepoint_width(c) {
                0 => {
                    if let Some(prev) = row.last_mut() {
                        prev.push(c);
                    }
                }
                w => {
                    let w = usize::from(w);
                    if row.len() + w > width {
                        row.resize(width, " ".into());
                        rows.push(std::mem::take(&mut row));
                    }
                    row.push(c.to_string());
                    row.resize(row.len() + w - 1, String::new());
                }
            }
        }
        rows.push(row);
    }
    rows
}

pub(crate) fn is_non_blank(row: &[String]) -> bool {
    row.iter().any(|c| c != " ")
}

/// Counts `(matched_rows, matched_non_blank_rows)` of `rows` against `screen` at `(left, top)` when the scrollbar
/// column matches on every row; `None` if any scrollbar cell doesn't match.
fn match_counts(
    rows: &[Vec<String>],
    pane: &Pane,
    screen: &[Vec<String>],
    top: usize,
    left: usize,
) -> Option<(usize, usize)> {
    let cell = |r: usize, c: usize| rows.get(r).and_then(|r| r.get(c)).map_or(" ", String::as_str);
    let (mut matched, mut matched_non_blank) = (0usize, 0usize);
    for r in 0..pane.height {
        let line = &screen[top + r];
        if !SCROLLBAR.contains(&line[left + pane.width].as_str()) {
            return None;
        }
        if (0..pane.width).all(|c| line[left + c] == cell(r, c)) {
            matched += 1;
            if rows.get(r).is_some_and(|row| is_non_blank(row)) {
                matched_non_blank += 1;
            }
        }
    }
    Some((matched, matched_non_blank))
}

/// Whether `rows` and the scrollbar column match `screen` at `(left, top)`, allowing up to 25% of rows to differ
/// (e.g. a ticking spinner or status line during the SSH round-trip) when the pane has at least 3 non-blank rows,
/// or requiring an exact match for sparser panes.
fn fits(rows: &[Vec<String>], pane: &Pane, screen: &[Vec<String>], top: usize, left: usize) -> bool {
    let Some((matched, matched_non_blank)) = match_counts(rows, pane, screen, top, left) else {
        return false;
    };
    if matched == pane.height {
        return true;
    }
    let non_blank = rows.iter().take(pane.height).filter(|r| is_non_blank(r)).count();
    non_blank >= 3 && matched * 4 >= pane.height * 3 && matched_non_blank * 4 >= non_blank * 3 && matched_non_blank >= 3
}

/// Where the pane's block, its rows then blanks to its height and the scrollbar beside them, is on `screen`, when it
/// is uniquely best (exact match preferred, else >= 75% of all rows and >= 75% / at least 3 non-blank rows identical);
/// an error past `deadline`.
fn once(
    rows: &[Vec<String>],
    pane: &Pane,
    screen: &[Vec<String>],
    deadline: Instant,
) -> Result<Option<(i64, i64)>, &'static str> {
    let non_blank = rows.iter().take(pane.height).filter(|r| is_non_blank(r)).count();
    if non_blank < 3 {
        return Ok(None);
    }
    let columns = screen.iter().map(Vec::len).min().unwrap_or(0);
    let mut best_score = 0usize;
    let mut best_place = None;
    let mut tied = false;
    for top in 0..(screen.len() + 1).saturating_sub(pane.height) {
        if Instant::now() > deadline {
            return Err("herdr's answer took too long to match");
        }
        for left in 0..columns.saturating_sub(pane.width) {
            let Some((matched, matched_non_blank)) = match_counts(rows, pane, screen, top, left) else {
                continue;
            };
            if matched < best_score
                || matched * 4 < pane.height * 3
                || matched_non_blank * 4 < non_blank * 3
                || matched_non_blank < 3
            {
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

    const N: &str = "0123456789abcdef";

    /// A screen of 60 by 14 with herdr's 40 by 12 area at (`left`, `top`): two bordered panes side by side, each 20
    /// wide, holding `a` and `b`.
    fn drawn(left: usize, top: usize, a: &[&str], b: &[&str]) -> Vec<Vec<String>> {
        let mut screen = vec![vec![" ".to_string(); 60]; 14];
        for (pane, lines) in [(0, a), (1, b)] {
            let x = left + pane * 20 + 1;
            for (r, line) in lines.iter().enumerate() {
                for (c, ch) in line.chars().enumerate() {
                    screen[top + 1 + r][x + c] = ch.to_string();
                }
            }
            for r in 0..12 {
                screen[top + r][left + pane * 20] = "│".into();
                screen[top + r][left + pane * 20 + 19] = "│".into();
            }
        }
        screen
    }

    fn answer(a: &[&str], b: &[&str], zoomed: bool) -> String {
        let pane =
            |id: &str, x: u32| format!(r#"{{"pane_id":"{id}","rect":{{"height":12,"width":20,"x":{x},"y":0}}}}"#);
        let state = |id: &str, cwd: &str, fg: &str| {
            format!(r#"{{"pane_id":"{id}","cwd":"{cwd}","foreground_cwd":"{fg}","scroll":{{"viewport_rows":10}}}}"#)
        };
        let snapshot = format!(
            r#"{{"result":{{"snapshot":{{"protocol":22,"focused_workspace_id":"w1","workspaces":[{{"workspace_id":"w1","active_tab_id":"w1:t1"}}],"layouts":[{{"tab_id":"w1:t1","zoomed":{zoomed},"focused_pane_id":"w1:p1","area":{{"x":0,"y":0,"width":40,"height":12}},"panes":[{},{}]}}],"panes":[{},{}]}}}}}}"#,
            pane("w1:p1", 0),
            pane("w1:p2", 20),
            state("w1:p1", "/home/a", ""),
            state("w1:p2", "/home/b", "/srv/b")
        );
        format!(
            "{snapshot}\n\n{N} w1:p1\n{}\n\n{N} w1:p2\n{}\n",
            a.join("\n"),
            b.join("\n")
        )
    }

    const A: [&str; 3] = ["$ ls", "notes.txt  a.md", "$"];
    const B: [&str; 4] = ["$ ls /srv/b", "report.pdf", "data.csv", "$"];

    #[test]
    fn the_selected_pane_gives_its_folder() {
        let screen = drawn(5, 2, &A, &B);
        // "report.pdf" is in the right pane, its text from column 5 + 20 + 1, row 2 + 1 + 1.
        let at = [26, 4, 35, 4];
        assert_eq!(
            path(&answer(&A, &B, false), N, &screen, at, "report.pdf"),
            Ok("/srv/b/report.pdf".into())
        );
        // The left pane has no program's folder, so its own.
        assert_eq!(
            path(&answer(&A, &B, false), N, &screen, [6, 4, 14, 4], "a"),
            Ok("/home/a/a".into())
        );
    }

    #[test]
    fn anything_unexpected_is_refused() {
        let screen = drawn(5, 2, &A, &B);
        let at = [26, 4, 35, 4];
        let good = answer(&A, &B, false);
        // Another nonce, another protocol, a pane missing, an id twice or malformed, no final line end.
        assert!(path(&good, "fedcba9876543210", &screen, at, "a").is_err());
        assert!(
            path(
                &good.replace(r#""protocol":22"#, r#""protocol":23"#),
                N,
                &screen,
                at,
                "a"
            )
            .is_err()
        );
        let cut = &good[..good.find(&format!("\n\n{N} w1:p2")).unwrap() + 1];
        assert!(path(cut, N, &screen, at, "a").is_err());
        assert!(
            path(
                &good.replace(&format!("{N} w1:p2"), &format!("{N} w1:p1")),
                N,
                &screen,
                at,
                "a"
            )
            .is_err()
        );
        assert!(
            path(
                &good.replace(&format!("{N} w1:p2"), &format!("{N} w1:p2 ")),
                N,
                &screen,
                at,
                "a"
            )
            .is_err()
        );
        assert!(path(good.trim_end(), N, &screen, at, "a").is_err());
        // A selection over two rows, or on a border.
        assert!(path(&good, N, &screen, [26, 4, 35, 5], "a").is_err());
        assert!(path(&good, N, &screen, [25, 4, 26, 4], "a").is_err());
    }

    #[test]
    fn too_many_panes_an_id_twice_or_huge_numbers_are_refused() {
        let screen = drawn(5, 2, &A, &B);
        let good = answer(&A, &B, false);
        let at = [26, 4, 35, 4];
        let twice = good.replace(
            r#""x":20,"y":0}}]"#,
            r#""x":20,"y":0}},{"pane_id":"w1:p2","rect":{"height":12,"width":20,"x":20,"y":0}}]"#,
        );
        assert_ne!(twice, good);
        assert!(path(&twice, N, &screen, at, "a").is_err());
        let many: Vec<String> = (1..=65)
            .map(|i| format!(r#"{{"pane_id":"w1:p{i}","rect":{{"height":12,"width":20,"x":0,"y":0}}}}"#))
            .collect();
        let many = good.replacen(r#""panes":["#, &format!(r#""panes":[{},"#, many.join(",")), 1);
        assert!(path(&many, N, &screen, at, "a").is_err());
        let huge = good.replace(r#""width":40"#, &format!(r#""width":{}"#, i64::MAX));
        assert!(path(&huge, N, &screen, at, "a").is_err());
    }

    #[test]
    fn a_pane_whose_text_isnt_on_screen_doesnt_count() {
        // The right pane switched to completely different content: the left is still found, the right isn't.
        let screen = drawn(5, 2, &A, &B);
        let changed = ["$ cd /other", "other.txt", "more.txt", "$ clear"];
        assert!(path(&answer(&A, &changed, false), N, &screen, [26, 4, 35, 4], "a").is_err());
        assert_eq!(
            path(&answer(&A, &changed, false), N, &screen, [6, 4, 14, 4], "a"),
            Ok("/home/a/a".into())
        );
    }

    #[test]
    fn a_pane_copying_anothers_text_is_refused() {
        // The left pane prints the right one's lines: its block is then on screen twice, so it doesn't count, and
        // where the copy is found puts herdr's area elsewhere.
        let screen = drawn(5, 2, &B, &B);
        assert!(path(&answer(&B, &B, false), N, &screen, [26, 4, 35, 4], "a").is_err());
        let screen = drawn(5, 2, &A, &B);
        assert!(path(&answer(&B, &B, false), N, &screen, [26, 4, 35, 4], "a").is_err());
    }

    #[test]
    fn long_lines_wrap_and_wide_characters_take_two_cells() {
        assert_eq!(
            wrapped(&["abcdef", "世界x"], 4),
            [
                vec!["a", "b", "c", "d"],
                vec!["e", "f"],
                vec!["世", "", "界", ""],
                vec!["x"]
            ]
        );
        // A wide character with one cell left goes to the next row.
        assert_eq!(wrapped(&["abc世"], 4), [vec!["a", "b", "c", " "], vec!["世", ""]]);
        // A stray leading zero-width character is ignored instead of aborting matching.
        assert_eq!(wrapped(&["\u{301}a"], 4), [vec!["a"]]);
    }

    #[test]
    fn ids_are_only_herdrs_form() {
        assert!(pane_id("w1:p2") && pane_id("w12:p345") && pane_id("w12:pC") && pane_id("w1H:p1") && pane_id("wZ:p1"));
        assert!(
            !pane_id("w1:p")
                && !pane_id("w:p1")
                && !pane_id("w1:p2 ")
                && !pane_id("x1:p2")
                && !pane_id("w1:p2:p3")
                && !pane_id("w1:p-2")
        );
        // End-to-end path with base-36 workspace and pane IDs.
        let screen = drawn(5, 2, &A, &B);
        let b36 = answer(&A, &B, false)
            .replace("w1:p1", "w1H:pB")
            .replace("w1:p2", "w1H:pC")
            .replace("w1:t1", "w1H:t7")
            .replace(r#""w1""#, r#""w1H""#);
        assert_eq!(
            path(&b36, N, &screen, [26, 4, 35, 4], "report.pdf"),
            Ok("/srv/b/report.pdf".into())
        );
    }

    #[test]
    fn the_command_is_fixed_but_for_the_nonce() {
        let c = command(N);
        assert!(c.starts_with("sh -c '") && c.ends_with("done'"));
        assert_eq!(c.matches('\'').count(), 2);
        assert!(c.contains(&format!("printf \"\\n%s %s\\n\" {N} \"$p\"")));
    }

    #[test]
    fn drop_folder_matches_busy_and_sparse_panes_and_refuses_bad_layouts() {
        let screen = drawn(5, 2, &A, &B);
        let good = answer(&A, &B, false);
        assert_eq!(folder(&good, N, &screen, Some((26, 4))), Ok("/srv/b/".into()));
        assert_eq!(folder(&good, N, &screen, Some((6, 4))), Ok("/home/a/".into()));
        // None selects layout.focused_pane_id (w1:p1 -> /home/a/) for keyboard image paste.
        assert_eq!(folder(&good, N, &screen, None), Ok("/home/a/".into()));
        // Drop on the border or outside herdr's area fails as NotMatched.
        assert!(matches!(
            folder(&good, N, &screen, Some((25, 4))),
            Err(FolderError::NotMatched(_))
        ));
        assert!(matches!(
            folder(&good, N, &screen, Some((0, 0))),
            Err(FolderError::NotMatched(_))
        ));
        // Wrong protocol or non-JSON fails as NotHerdr.
        assert!(matches!(
            folder(
                &good.replace(r#""protocol":22"#, r#""protocol":23"#),
                N,
                &screen,
                Some((26, 4))
            ),
            Err(FolderError::NotHerdr(_))
        ));
        assert!(matches!(
            folder("not json\n", N, &screen, Some((26, 4))),
            Err(FolderError::NotHerdr(_))
        ));
        // Sparse (< 3 lines) right pane anchored by busy left pane succeeds only when its cells & scrollbar match.
        let sparse = ["$"];
        let mut sparse_screen = drawn(5, 2, &A, &sparse);
        assert_eq!(
            folder(&answer(&A, &sparse, false), N, &sparse_screen, Some((26, 4))),
            Ok("/srv/b/".into())
        );
        assert_eq!(
            folder(
                &answer(&A, &sparse, false).replace(r#""focused_pane_id":"w1:p1""#, r#""focused_pane_id":"w1:p2""#),
                N,
                &sparse_screen,
                None
            ),
            Ok("/srv/b/".into())
        );
        // Changed text or non-scrollbar glyph in the sparse pane refuses.
        sparse_screen[3][26] = "X".into();
        assert!(matches!(
            folder(&answer(&A, &sparse, false), N, &sparse_screen, Some((26, 4))),
            Err(FolderError::NotMatched(_))
        ));
        let mut bad_scroll = drawn(5, 2, &A, &sparse);
        bad_scroll[3][5 + 20 + 1 + 17] = "X".into();
        assert!(matches!(
            folder(&answer(&A, &sparse, false), N, &bad_scroll, Some((26, 4))),
            Err(FolderError::NotMatched(_))
        ));
        // Overlapping panes or pane outside area are refused in layout().
        let overlap = good.replace(r#""x":20,"y":0"#, r#""x":10,"y":0"#);
        assert!(matches!(
            folder(&overlap, N, &screen, Some((26, 4))),
            Err(FolderError::NotMatched(_))
        ));
        let outside = good.replace(r#""x":20,"y":0"#, r#""x":25,"y":0"#);
        assert!(matches!(
            folder(&outside, N, &screen, Some((26, 4))),
            Err(FolderError::NotMatched(_))
        ));
        // Unsafe folder path is refused.
        let unsafe_cwd = good.replace(r#""/srv/b""#, r#""relative/path""#);
        assert!(matches!(
            folder(&unsafe_cwd, N, &screen, Some((26, 4))),
            Err(FolderError::NotMatched(_))
        ));
    }

    #[test]
    fn live_row_drift_still_matches_uniquely() {
        let mut screen = drawn(5, 2, &A, &B);
        // Simulate a ticking spinner changing the bottom non-blank row of pane B between capture and ssh read.
        screen[6][26] = "◐".into();
        let ans = answer(&A, &B, false);
        assert_eq!(folder(&ans, N, &screen, Some((26, 4))), Ok("/srv/b/".into()));
        assert_eq!(
            path(&ans, N, &screen, [26, 4, 35, 4], "report.pdf"),
            Ok("/srv/b/report.pdf".into())
        );
        // Sparse (< 3 lines) right pane also works for drag-out when left pane anchors origin.
        let sparse = ["$ ls", "report.pdf"];
        let sparse_screen = drawn(5, 2, &A, &sparse);
        assert_eq!(
            path(
                &answer(&A, &sparse, false),
                N,
                &sparse_screen,
                [26, 4, 35, 4],
                "report.pdf"
            ),
            Ok("/srv/b/report.pdf".into())
        );
    }
}
