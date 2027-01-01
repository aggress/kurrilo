//! A text value being typed in the settings window: the text, a caret moved by keys and clicks, and the value
//! wrapped into lines to fit the field. Widths come from the caller's `measure`, so this knows nothing of fonts.

use std::ops::Range;

/// The text, caret, and optional selection anchor (byte offsets, always on char boundaries).
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    pub anchor: Option<usize>,
}

impl Field {
    /// `text` with the caret at its end and no selection.
    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            caret: text.len(),
            anchor: None,
        }
    }

    /// Selected byte range (`start..end`), or `None` when no text is selected.
    pub fn selection(&self) -> Option<Range<usize>> {
        let a = self.anchor?;
        (a != self.caret).then(|| a.min(self.caret)..a.max(self.caret))
    }

    /// The selected slice, if any.
    pub fn selected_text(&self) -> Option<&str> {
        Some(&self.text[self.selection()?])
    }

    /// Selects the entire field (Ctrl+A / triple-click).
    pub fn select_all(&mut self) {
        if self.text.is_empty() {
            self.anchor = None;
            self.caret = 0;
        } else {
            self.anchor = Some(0);
            self.caret = self.text.len();
        }
    }

    /// Selects the word (or run of non-word chars) around `pos` (double-click).
    pub fn select_word(&mut self, pos: usize) {
        let len = self.text.len();
        if len == 0 {
            self.anchor = None;
            self.caret = 0;
            return;
        }
        let p = pos.min(len);
        let at = if p == len { prev_boundary(&self.text, len) } else { p };
        let word = is_word_char(next_char(&self.text, at));
        let mut start = at;
        while start > 0 && is_word_char(prev_char(&self.text, start)) == word {
            start = prev_boundary(&self.text, start);
        }
        let mut end = next_boundary(&self.text, at, len);
        while end < len && is_word_char(next_char(&self.text, end)) == word {
            end = next_boundary(&self.text, end, len);
        }
        self.anchor = Some(start);
        self.caret = end;
    }

    /// Moves the caret to `pos` (clamped to text length); extends the selection when `extend` is true.
    pub fn set_caret(&mut self, pos: usize, extend: bool) {
        let pos = pos.min(self.text.len());
        if extend {
            self.anchor.get_or_insert(self.caret);
            self.caret = pos;
            if self.anchor == Some(self.caret) {
                self.anchor = None;
            }
        } else {
            self.caret = pos;
            self.anchor = None;
        }
    }

    /// Deletes the active selection and places the caret at its start; returns `true` if text was deleted.
    pub fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.text.replace_range(range.clone(), "");
        self.caret = range.start;
        self.anchor = None;
        true
    }

    /// Replaces any active selection with `s` (or inserts at the caret) and moves the caret past it.
    pub fn insert(&mut self, s: &str) {
        self.delete_selection();
        self.text.insert_str(self.caret, s);
        self.caret += s.len();
    }

    /// Deletes the active selection, else the char before the caret; nothing at the start.
    pub fn backspace(&mut self) {
        if self.delete_selection() || self.caret == 0 {
            return;
        }
        let b = prev_boundary(&self.text, self.caret);
        self.text.replace_range(b..self.caret, "");
        self.caret = b;
    }

    /// Deletes the active selection, else the char after the caret; nothing at the end.
    pub fn delete(&mut self) {
        if self.delete_selection() {
            return;
        }
        let end = self.text.len();
        if self.caret == end {
            return;
        }
        let b = next_boundary(&self.text, self.caret, end);
        self.text.replace_range(self.caret..b, "");
    }

    /// Deletes the active selection, else from the caret back to where `left(true, false)` would go (Ctrl+Backspace).
    pub fn backspace_word(&mut self) {
        if self.delete_selection() {
            return;
        }
        let b = word_left(&self.text, self.caret);
        self.text.replace_range(b..self.caret, "");
        self.caret = b;
    }

    /// One char left, or with `word` (Ctrl+Left) to the start of the word before the caret: back over any chars that
    /// aren't word chars, then over the word chars. A word char is alphanumeric or `_`. Stops at the start.
    /// With `extend` (Shift), extends the selection; without `extend` and `!word`, collapses an active selection to its
    /// start.
    pub fn left(&mut self, word: bool, extend: bool) {
        if !extend
            && !word
            && let Some(range) = self.selection()
        {
            self.caret = range.start;
            self.anchor = None;
            return;
        }
        let next = if word {
            word_left(&self.text, self.caret)
        } else if self.caret == 0 {
            0
        } else {
            prev_boundary(&self.text, self.caret)
        };
        self.set_caret(next, extend);
    }

    /// One char right, or with `word` (Ctrl+Right) to the start of the next word, as Windows does: on over the word
    /// chars, then over the chars that aren't. Stops at the end.
    /// With `extend` (Shift), extends the selection; without `extend` and `!word`, collapses an active selection to its
    /// end.
    pub fn right(&mut self, word: bool, extend: bool) {
        if !extend
            && !word
            && let Some(range) = self.selection()
        {
            self.caret = range.end;
            self.anchor = None;
            return;
        }
        let end = self.text.len();
        let next = if word {
            let mut b = self.caret;
            while b < end && is_word_char(next_char(&self.text, b)) {
                b = next_boundary(&self.text, b, end);
            }
            while b < end && !is_word_char(next_char(&self.text, b)) {
                b = next_boundary(&self.text, b, end);
            }
            b
        } else if self.caret == end {
            end
        } else {
            next_boundary(&self.text, self.caret, end)
        };
        self.set_caret(next, extend);
    }

    /// The caret to the start (Home).
    pub fn home(&mut self, extend: bool) {
        self.set_caret(0, extend);
    }

    /// The caret to the end (End).
    pub fn end(&mut self, extend: bool) {
        self.set_caret(self.text.len(), extend);
    }

    /// Moves the caret up (`delta < 0`) or down (`delta > 0`) by one wrapped line, keeping its horizontal position.
    /// Returns `false` if already on the first or last line.
    pub fn move_line(
        &mut self,
        lines: &[Range<usize>],
        delta: isize,
        extend: bool,
        measure: impl Fn(&str) -> f32,
    ) -> bool {
        if lines.is_empty() || delta == 0 {
            return false;
        }
        let (line, x) = caret_at(&self.text, lines, self.caret, &measure);
        let next = if delta < 0 {
            let Some(n) = line.checked_sub(1) else {
                if !extend {
                    self.anchor = None;
                }
                return false;
            };
            n
        } else if line + 1 < lines.len() {
            line + 1
        } else {
            if !extend {
                self.anchor = None;
            }
            return false;
        };
        let pos = hit(&self.text, lines, next, x, &measure);
        self.set_caret(pos, extend);
        true
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The char `text` holds at byte `b`, `b < text.len()`.
fn next_char(text: &str, b: usize) -> char {
    text[b..].chars().next().unwrap_or('\0')
}

/// The char boundary before `b`, `b > 0`, the char ending at `b`'s start.
fn prev_boundary(text: &str, b: usize) -> usize {
    let mut p = b - 1;
    while p > 0 && !text.is_char_boundary(p) {
        p -= 1;
    }
    p
}

/// The char boundary after `b`, `b < end`.
fn next_boundary(text: &str, b: usize, end: usize) -> usize {
    let mut p = b + 1;
    while p < end && !text.is_char_boundary(p) {
        p += 1;
    }
    p
}

/// Where [`Field::left`] with `word` would put a caret at `b`.
fn word_left(text: &str, b: usize) -> usize {
    let mut p = b;
    while p > 0 && !is_word_char(prev_char(text, p)) {
        p = prev_boundary(text, p);
    }
    while p > 0 && is_word_char(prev_char(text, p)) {
        p = prev_boundary(text, p);
    }
    p
}

/// The char `text` holds before byte `b`, `b > 0`.
fn prev_char(text: &str, b: usize) -> char {
    text[..b].chars().next_back().unwrap_or('\0')
}

/// `text` in lines no wider than `width`, as byte ranges that together cover it in order, with no gaps.
/// - Each line is as long as fits. It breaks after the last space, `\` or `/` that fits, which stays on the line it
///   ends; with none that fits, after the last char that fits.
/// - A line holds at least one char, even one wider than `width`.
/// - Empty text is one empty line, `[0..0]`.
pub fn wrap(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    while start < text.len() && measure(&text[start..]) > width {
        // The last char that fits; at least one, so a too-wide char gets its own line.
        let rest = &text[start..];
        let mut fits = start;
        for (i, c) in rest.char_indices() {
            let e = start + i + c.len_utf8();
            if fits == start || measure(&text[start..e]) <= width {
                // `fits == start` keeps the line's first char on the line, even one wider than `width`.
                fits = e;
            } else {
                break;
            }
        }
        // The last space, `\` or `/` that fits, keeping it on the line; else the last char.
        let mut break_at = fits;
        for (i, c) in rest[..fits - start].char_indices() {
            if matches!(c, ' ' | '\\' | '/') {
                break_at = start + i + c.len_utf8();
            }
        }
        lines.push(start..break_at);
        start = break_at;
    }
    // The remainder fits; no line when it is empty, but empty text is one empty line.
    if start < text.len() || lines.is_empty() {
        lines.push(start..text.len());
    }
    lines
}

/// Where the caret at byte `caret` is drawn: its line in `lines` (from [`wrap`]) and its x from the line's start.
/// A caret where one line ends and the next starts is at the next line's start; at the end of the text, at the end of
/// the last line.
pub fn caret_at(text: &str, lines: &[Range<usize>], caret: usize, measure: impl Fn(&str) -> f32) -> (usize, f32) {
    let mut i = 0usize;
    while i + 1 < lines.len() && caret >= lines[i].end {
        i += 1;
    }
    (i, measure(&text[lines[i].start..caret]))
}

/// The caret offset for a click at `x` (from the line's start) on line `line` of `lines`: the char boundary nearest
/// `x`, a click on a char's right half going after it. Left of the line, its start. Past the end of the last line, the
/// end of the text; past the end of any other line, the start of that line's last char, so the caret stays on the
/// line clicked. A `line` past the last is the last.
pub fn hit(text: &str, lines: &[Range<usize>], line: usize, x: f32, measure: impl Fn(&str) -> f32) -> usize {
    let line = line.min(lines.len() - 1);
    let r = &lines[line];
    let line_end = if line + 1 == lines.len() {
        r.end
    } else {
        // Past a non-last line's end, the caret goes before its last char.
        r.end - last_char_len(&text[r.clone()])
    };
    let mut b = r.start;
    let mut before = 0.0_f32;
    for c in text[r.clone()].chars() {
        let len = c.len_utf8();
        let w = measure(&text[b..b + len]);
        if x < before + w / 2.0 {
            return b;
        }
        b += len;
        before += w;
        if b >= line_end {
            return line_end;
        }
    }
    b
}

fn last_char_len(s: &str) -> usize {
    s.chars().next_back().map_or(0, |c| c.len_utf8())
}

#[cfg(test)]
// The tests compare with one-line wraps such as `[0..3]`, which this lint takes for a mistaken range.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    /// Every char 10 wide, as a monospace font would be.
    fn mono(s: &str) -> f32 {
        s.chars().count() as f32 * 10.0
    }

    fn at(text: &str, caret: usize) -> Field {
        Field {
            text: text.into(),
            caret,
            anchor: None,
        }
    }

    fn lines<'a>(text: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
        ranges.iter().map(|r| &text[r.clone()]).collect()
    }

    #[test]
    fn new_puts_the_caret_at_the_end() {
        assert_eq!(Field::new("abc"), at("abc", 3));
        assert_eq!(Field::new(""), at("", 0));
        assert_eq!(Field::new("é"), at("é", 2));
    }

    #[test]
    fn insert_goes_in_at_the_caret() {
        let mut f = at("ad", 1);
        f.insert("bc");
        assert_eq!(f, at("abcd", 3));
        let mut f = at("ab", 0);
        f.insert("é");
        assert_eq!(f, at("éab", 2));
        let mut f = at("ab", 2);
        f.insert("");
        assert_eq!(f, at("ab", 2));
    }

    #[test]
    fn backspace_and_delete_take_one_char() {
        let mut f = at("aéb", 3);
        f.backspace();
        assert_eq!(f, at("ab", 1));
        f.backspace();
        assert_eq!(f, at("b", 0));
        f.backspace();
        assert_eq!(f, at("b", 0));
        let mut f = at("aéb", 1);
        f.delete();
        assert_eq!(f, at("ab", 1));
        let mut f = at("ab", 2);
        f.delete();
        assert_eq!(f, at("ab", 2));
    }

    #[test]
    fn left_and_right_move_by_char_and_stop_at_the_ends() {
        let mut f = at("aé", 3);
        f.left(false, false);
        assert_eq!(f.caret, 1);
        f.left(false, false);
        assert_eq!(f.caret, 0);
        f.left(false, false);
        assert_eq!(f.caret, 0);
        f.right(false, false);
        assert_eq!(f.caret, 1);
        f.right(false, false);
        assert_eq!(f.caret, 3);
        f.right(false, false);
        assert_eq!(f.caret, 3);
    }

    #[test]
    fn ctrl_left_goes_to_the_start_of_the_word_before() {
        let text = r"C:\Windows\System32\cmd.exe /k";
        let mut f = Field::new(text);
        let mut stops = vec![];
        for _ in 0..8 {
            f.left(true, false);
            stops.push(f.caret);
        }
        // k, exe, cmd, System32, Windows, C, then the start.
        assert_eq!(stops, [29, 24, 20, 11, 3, 0, 0, 0]);
    }

    #[test]
    fn ctrl_right_goes_to_the_start_of_the_next_word() {
        let text = r"C:\Windows\System32\cmd.exe /k";
        let mut f = at(text, 0);
        let mut stops = vec![];
        for _ in 0..8 {
            f.right(true, false);
            stops.push(f.caret);
        }
        // Windows, System32, cmd, exe, k, then the end.
        assert_eq!(stops, [3, 11, 20, 24, 29, 30, 30, 30]);
        let mut f = at("a__b c", 0);
        f.right(true, false);
        assert_eq!(f.caret, 5, "`_` is a word char");
    }

    #[test]
    fn ctrl_backspace_deletes_back_to_the_word_start() {
        let mut f = Field::new("echo hello  ");
        f.backspace_word();
        assert_eq!(f, at("echo ", 5));
        f.backspace_word();
        assert_eq!(f, at("", 0));
        f.backspace_word();
        assert_eq!(f, at("", 0));
        let mut f = at("one two three", 7);
        f.backspace_word();
        assert_eq!(f, at("one  three", 4));
    }

    #[test]
    fn home_and_end() {
        let mut f = at("abc", 1);
        f.home(false);
        assert_eq!(f.caret, 0);
        f.end(false);
        assert_eq!(f.caret, 3);
    }

    #[test]
    fn wrap_keeps_a_short_value_on_one_line() {
        assert_eq!(wrap("abc", 100.0, mono), [0..3]);
        assert_eq!(wrap("abcdefghij", 100.0, mono), [0..10], "exactly the width fits");
        assert_eq!(wrap("", 100.0, mono), [0..0]);
    }

    #[test]
    fn wrap_breaks_after_a_space_or_a_slash() {
        let text = "one two three four";
        assert_eq!(lines(text, &wrap(text, 90.0, mono)), ["one two ", "three ", "four"]);
        assert_eq!(
            lines(text, &wrap(text, 100.0, mono)),
            ["one two ", "three four"],
            "exactly the width fits"
        );
        let text = r"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe ./llama-start.ps1";
        assert_eq!(
            lines(text, &wrap(text, 250.0, mono)),
            [
                r"%SystemRoot%\System32\",
                r"WindowsPowerShell\v1.0\",
                "powershell.exe ./",
                "llama-start.ps1"
            ]
        );
    }

    #[test]
    fn wrap_breaks_a_word_too_long_for_a_line() {
        let text = "abcdefghijklmnopqrstuvwxy";
        assert_eq!(
            lines(text, &wrap(text, 100.0, mono)),
            ["abcdefghij", "klmnopqrst", "uvwxy"]
        );
        let text = "ab abcdefghijklm";
        assert_eq!(lines(text, &wrap(text, 100.0, mono)), ["ab ", "abcdefghij", "klm"]);
    }

    #[test]
    fn wrap_puts_at_least_one_char_on_a_line() {
        assert_eq!(wrap("éa", 5.0, mono), [0..2, 2..3]);
    }

    #[test]
    fn wrap_covers_the_text_whatever_the_measure() {
        // A proportional measure: `i` narrow, `m` wide.
        let measure = |s: &str| s.chars().map(|c| if c == 'i' { 4.0 } else { 14.0 }).sum::<f32>();
        let text = "mim iii mmmm i/m im";
        let ranges = wrap(text, 40.0, measure);
        assert_eq!(ranges.first().unwrap().start, 0);
        assert_eq!(ranges.last().unwrap().end, text.len());
        for pair in ranges.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
        for r in &ranges {
            assert!(!r.is_empty());
            assert!(measure(&text[r.clone()]) <= 40.0 || text[r.clone()].chars().count() == 1);
        }
    }

    #[test]
    fn caret_at_finds_line_and_x() {
        let text = "one two three four";
        let ranges = wrap(text, 90.0, mono);
        assert_eq!(caret_at(text, &ranges, 0, mono), (0, 0.0));
        assert_eq!(caret_at(text, &ranges, 5, mono), (0, 50.0));
        assert_eq!(
            caret_at(text, &ranges, 8, mono),
            (1, 0.0),
            "a line's end is the next one's start"
        );
        assert_eq!(caret_at(text, &ranges, 10, mono), (1, 20.0));
        assert_eq!(caret_at(text, &ranges, 18, mono), (2, 40.0), "the text's end");
        assert_eq!(caret_at("", &[0..0], 0, mono), (0, 0.0));
    }

    #[test]
    fn hit_finds_the_nearest_boundary() {
        let text = "one two three four";
        let ranges = wrap(text, 90.0, mono);
        assert_eq!(hit(text, &ranges, 0, 0.0, mono), 0);
        assert_eq!(hit(text, &ranges, 0, 14.0, mono), 1);
        assert_eq!(
            hit(text, &ranges, 0, 16.0, mono),
            2,
            "a char's right half goes after it"
        );
        assert_eq!(hit(text, &ranges, 1, 22.0, mono), 10);
        assert_eq!(hit(text, &ranges, 0, -5.0, mono), 0);
    }

    #[test]
    fn hit_past_a_line_end_stays_on_that_line() {
        let text = "one two three four";
        let ranges = wrap(text, 90.0, mono);
        assert_eq!(
            hit(text, &ranges, 0, 500.0, mono),
            7,
            "before the space that ends line 0"
        );
        assert_eq!(hit(text, &ranges, 2, 500.0, mono), 18, "the text's end");
        assert_eq!(hit(text, &ranges, 9, 0.0, mono), 14, "a line past the last is the last");
        assert_eq!(hit("aé", &[0..3], 0, 500.0, mono), 3);
        let ranges = wrap("ab", 10.0, mono);
        assert_eq!(
            hit("ab", &ranges, 0, 500.0, mono),
            0,
            "a one-char line keeps the caret on it"
        );
    }

    #[test]
    fn move_line_steps_between_wrapped_lines() {
        let text = "one two three four";
        let ranges = wrap(text, 90.0, mono);
        // Lines: "one two " (0..8), "three " (8..14), "four" (14..18)
        let mut f = at(text, 2);
        assert!(!f.move_line(&ranges, -1, false, mono));
        assert_eq!(f.caret, 2);
        assert!(f.move_line(&ranges, 1, false, mono));
        assert_eq!(f.caret, 10);
        assert!(f.move_line(&ranges, 1, false, mono));
        assert_eq!(f.caret, 16);
        assert!(!f.move_line(&ranges, 1, false, mono));
        assert_eq!(f.caret, 16);
        assert!(f.move_line(&ranges, -1, false, mono));
        assert_eq!(f.caret, 10);
        // Unshifted Up/Down at the first/last line still clears an active selection.
        f.select_all();
        assert!(!f.move_line(&ranges, 1, false, mono));
        assert_eq!(f.selection(), None);
    }

    #[test]
    fn selection_select_all_word_shift_nav_and_replace() {
        let mut f = Field::new("pwsh.exe -File test.ps1");
        f.select_all();
        assert_eq!(f.selected_text(), Some("pwsh.exe -File test.ps1"));
        // Unshifted left collapses to selection start; right collapses to end.
        f.left(false, false);
        assert_eq!((f.caret, f.selection()), (0, None));
        f.select_all();
        f.right(false, false);
        assert_eq!((f.caret, f.selection()), (23, None));
        // Shift+Ctrl+Left selects backwards word by word; typing replaces selection.
        f.left(true, true);
        assert_eq!(f.selected_text(), Some("ps1"));
        f.insert("cmd");
        assert_eq!(f, at("pwsh.exe -File test.cmd", 23));
        // Double-click word selection and backspace removes only the selection.
        f.select_word(11);
        assert_eq!(f.selected_text(), Some("File"));
        f.backspace();
        assert_eq!(f, at("pwsh.exe - test.cmd", 10));
        // Shift+Home / Shift+End and Delete.
        f.home(true);
        assert_eq!(f.selected_text(), Some("pwsh.exe -"));
        f.delete();
        assert_eq!(f, at(" test.cmd", 0));
        // Select all on empty field stays empty with no selection.
        let mut empty = Field::new("");
        empty.select_all();
        assert_eq!((empty.caret, empty.selection()), (0, None));
    }
}
