//! What the paste warning shows (board PasteWarn): its title, the first lines of the text made safe to draw,
//! and its in-window layout shared by the renderer and hit-testing.

/// The most lines shown; the rest are counted.
pub const LINES: usize = 5;
/// The most chars kept of a shown line; the renderer clips what still doesn't fit with an ellipsis.
pub const CHARS: usize = 200;

/// In DIPs.
const WIDTH: f32 = 480.0;
const BELOW_TITLEBAR: f32 = 40.0;
const PAD: f32 = 20.0;
const TITLE: f32 = 24.0;
const GAP: f32 = 10.0;
const LABEL: f32 = 18.0;
const LINE: f32 = 20.0;
const INSET: f32 = 8.0;
const BUTTON: (f32, f32) = (96.0, 44.0);

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// "Paste 7 lines?", or "Paste 1 line?".
    pub title: String,
    /// At most [`LINES`], each as drawn.
    pub lines: Vec<String>,
    /// "and 2 more lines", "and 1 more line", or empty when every line is shown.
    pub more: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Cancel,
    Paste,
}

/// What the paste box draws: the prepared preview and which button has keyboard focus.
pub struct View<'a> {
    pub preview: &'a Preview,
    pub focused: Part,
}

/// The paste box's place in pixels at one DPI and window size.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub pad: f32,
    pub title: f32,
    pub gap: f32,
    pub label: f32,
    pub line: f32,
    pub inset: f32,
    pub button: (f32, f32),
    lines: usize,
    has_more: bool,
}

impl Layout {
    pub fn new(dpi: u32, (window, height): (f32, f32), titlebar: f32, preview: &Preview) -> Self {
        let scale = dpi as f32 / 96.0;
        let px = |dips: f32| (dips * scale).round();
        let width = px(WIDTH).min(window - 2.0 * px(16.0)).max(0.0);
        let mut layout = Self {
            left: ((window - width) / 2.0).round(),
            top: titlebar + px(BELOW_TITLEBAR),
            width,
            pad: px(PAD),
            title: px(TITLE),
            gap: px(GAP),
            label: px(LABEL),
            line: px(LINE),
            inset: px(INSET),
            button: (px(BUTTON.0), px(BUTTON.1)),
            lines: preview.lines.len().max(1),
            has_more: !preview.more.is_empty(),
        };
        if layout.bottom() > height {
            let box_height = layout.bottom() - layout.top;
            let margin = px(8.0);
            layout.top = (height - box_height - margin).max(titlebar + margin);
        }
        layout
    }

    pub fn note_top(&self) -> f32 {
        self.top + self.pad + self.title + self.gap
    }

    pub fn preview_rect(&self) -> [f32; 4] {
        let top = self.note_top() + self.label + self.gap;
        let height = self.lines as f32 * self.line + 2.0 * self.inset;
        [
            self.left + self.pad,
            top,
            self.left + self.width - self.pad,
            top + height,
        ]
    }

    pub fn more_top(&self) -> f32 {
        self.preview_rect()[3] + self.gap
    }

    pub fn button(&self, part: Part) -> [f32; 4] {
        let (w, h) = self.button;
        let right = self.left + self.width - self.pad - if part == Part::Cancel { w + self.gap } else { 0.0 };
        let top = if self.has_more {
            self.more_top() + self.label + self.gap
        } else {
            self.preview_rect()[3] + 2.0 * self.gap
        };
        [right - w, top, right, top + h]
    }

    pub fn bottom(&self) -> f32 {
        self.button(Part::Paste)[3] + self.pad
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.left..self.left + self.width).contains(&x) && (self.top..self.bottom()).contains(&y)
    }

    pub fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        [Part::Cancel, Part::Paste].into_iter().find(|&part| {
            let [l, t, r, b] = self.button(part);
            (l..r).contains(&x) && (t..b).contains(&y)
        })
    }
}

/// The preview of pasted `text`.
/// - Lines end at `\r\n`, `\r` or `\n`, each one break. A break at the very end starts no further line, so
///   "a\nb\n" is 2 lines; "" is 1 empty line.
/// - In a shown line, a tab is spaces to the next multiple of 8 chars from the line's start, and any other char that
///   `kurrilo_vt::shown` refuses is drawn as `␛` for ESC, the Control Pictures char (U+2400 + c) for another C0 char,
///   `␡` for DEL, and `\u{FFFD}` for anything else; each counts as one char.
/// - A shown line keeps its first [`CHARS`] chars, counted after its tabs are spaces.
/// - Counts are plain digits, no separators.
pub fn preview(text: &str) -> Preview {
    let mut total = 0usize;
    let mut lines: Vec<String> = Vec::with_capacity(LINES);
    let mut current = String::new();
    let mut pending_cr = false;
    let mut ended_with_break = false;
    for c in text.chars() {
        match c {
            '\r' => {
                total += 1;
                if lines.len() < LINES {
                    lines.push(shown_line(&current));
                }
                current.clear();
                pending_cr = true;
                ended_with_break = true;
            }
            '\n' => {
                if !pending_cr {
                    total += 1;
                    if lines.len() < LINES {
                        lines.push(shown_line(&current));
                    }
                    current.clear();
                }
                pending_cr = false;
                ended_with_break = true;
            }
            c => {
                current.push(c);
                pending_cr = false;
                ended_with_break = false;
            }
        }
    }
    if !ended_with_break {
        total += 1;
        if lines.len() < LINES {
            lines.push(shown_line(&current));
        }
    }
    let more = total - lines.len();
    Preview {
        title: format!("Paste {} {}?", total, if total == 1 { "line" } else { "lines" }),
        lines,
        more: if more == 0 {
            String::new()
        } else {
            format!("and {} more {}", more, if more == 1 { "line" } else { "lines" })
        },
    }
}

/// A shown line as drawn: tabs are spaces, refused chars are marks, capped at [`CHARS`].
fn shown_line(line: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for c in line.chars() {
        if count == CHARS {
            break;
        }
        match c {
            '\t' => {
                let spaces = (8 - count % 8).min(CHARS - count);
                out.push_str(&" ".repeat(spaces));
                count += spaces;
            }
            c if !kurrilo_vt::shown(c) => {
                out.push(mark(c));
                count += 1;
            }
            c => {
                out.push(c);
                count += 1;
            }
        }
    }
    out
}

/// The mark a char `kurrilo_vt::shown` refuses is drawn as.
fn mark(c: char) -> char {
    match c {
        '\x1b' => '\u{241B}',
        c if (c as u32) < 0x20 => char::from_u32(0x2400 + c as u32).unwrap_or('\u{FFFD}'),
        '\x7f' => '\u{2421}',
        _ => '\u{FFFD}',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_lines_and_says_how_many_more() {
        let p = preview("1\n2\n3\n4\n5\n6\n7");
        assert_eq!(p.title, "Paste 7 lines?");
        assert_eq!(p.lines, ["1", "2", "3", "4", "5"]);
        assert_eq!(p.more, "and 2 more lines");
        let p = preview("1\n2\n3\n4\n5\n6");
        assert_eq!(p.more, "and 1 more line");
    }

    #[test]
    fn shows_every_line_when_few() {
        let p = preview("ls\npwd");
        assert_eq!(p.title, "Paste 2 lines?");
        assert_eq!(p.lines, ["ls", "pwd"]);
        assert_eq!(p.more, "");
        assert_eq!(preview("1\n2\n3\n4\n5").more, "");
    }

    #[test]
    fn a_final_break_starts_no_line() {
        let p = preview("echo hi\n");
        assert_eq!(p.title, "Paste 1 line?");
        assert_eq!(p.lines, ["echo hi"]);
        assert_eq!(preview("a\r\nb\r\n").lines, ["a", "b"]);
        assert_eq!(preview("a\n\n").lines, ["a", ""], "only the last break is dropped");
        assert_eq!(preview("").lines, [""]);
        assert_eq!(preview("").title, "Paste 1 line?");
    }

    #[test]
    fn each_kind_of_break_is_one() {
        assert_eq!(preview("a\r\nb\rc\nd").lines, ["a", "b", "c", "d"]);
        assert_eq!(preview("a\n\r\nb").lines, ["a", "", "b"]);
        assert_eq!(preview("a\r\rb").lines, ["a", "", "b"]);
    }

    #[test]
    fn tabs_go_to_the_next_stop_of_eight() {
        assert_eq!(preview("\tx").lines, ["        x"]);
        assert_eq!(preview("abc\tx").lines, ["abc     x"]);
        assert_eq!(preview("abcdefgh\tx").lines, ["abcdefgh        x"]);
        assert_eq!(preview("a\x1b\tx").lines, ["a␛      x"], "a mark counts as one char");
    }

    #[test]
    fn controls_are_drawn_as_marks() {
        assert_eq!(preview("a\x1b[31mb").lines, ["a␛[31mb"]);
        assert_eq!(preview("\x00\x07\x7f").lines, ["␀␇␡"]);
        assert_eq!(
            preview("a\u{202E}b\u{200B}c\u{0085}").lines,
            ["a\u{FFFD}b\u{FFFD}c\u{FFFD}"]
        );
        assert_eq!(preview("é → ✓").lines, ["é → ✓"]);
    }

    #[test]
    fn a_long_line_keeps_its_first_chars() {
        let long = "é".repeat(CHARS + 50);
        let p = preview(&long);
        assert_eq!(p.lines[0], "é".repeat(CHARS));
        let tabs = "\t".repeat(CHARS);
        assert_eq!(preview(&tabs).lines[0], " ".repeat(CHARS), "tabs expand within the cap");
    }

    #[test]
    fn a_huge_paste_is_counted() {
        let text = "x\n".repeat(100_000);
        let p = preview(&text);
        assert_eq!(p.title, "Paste 100000 lines?");
        assert_eq!(p.lines.len(), LINES);
        assert_eq!(p.more, "and 99995 more lines");
    }

    #[test]
    fn the_buttons_are_44_dips_and_hit_test() {
        let p = preview("1\n2\n3\n4\n5\n6\n7");
        let layout = Layout::new(96, (1000.0, 600.0), 32.0, &p);
        let [l, t, r, b] = layout.button(Part::Paste);
        assert_eq!((r, b - t, r - l), (740.0 - 20.0, 44.0, 96.0));
        assert_eq!(layout.part_at(l + 1.0, t + 1.0), Some(Part::Paste));
        let [cl, ct, ..] = layout.button(Part::Cancel);
        assert_eq!(layout.part_at(cl + 1.0, ct + 1.0), Some(Part::Cancel));
        assert_eq!(layout.part_at(l - 2.0, t + 1.0), None);
        assert!(layout.contains(r - 1.0, b + 19.0) && !layout.contains(r - 1.0, b + 21.0));
    }

    #[test]
    fn a_short_window_raises_the_box() {
        let p = preview("1\n2\n3\n4\n5\n6");
        let tall = Layout::new(96, (1000.0, 600.0), 32.0, &p);
        let short = Layout::new(96, (1000.0, tall.bottom() - 20.0), 32.0, &p);
        assert!(short.top < tall.top);
        assert!(short.top >= 32.0 + 8.0);
    }
}
