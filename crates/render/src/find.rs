//! The search bar's layout: shared by the renderer, which draws it, and the window,
//! which hit-tests it.

use kurrilo_vt::Found;

/// In DIPs.
const BELOW_TOP: f32 = 8.0;
const RIGHT: f32 = 16.0;
const PAD: f32 = 6.0;
const FIELD: f32 = 280.0;
/// The field's and each button's height, and a button's width.
const SIZE: f32 = 26.0;
const GAP: f32 = 4.0;
/// Text inset from the field's sides.
const INSET: f32 = 8.0;
/// The `.*` button at the field's right end (the board "Regex search").
const REGEX: [f32; 2] = [24.0, 20.0];
/// Find in Output's chip at the field's left end, "in: cargo test ×" (the board "Command blocks: sticky
/// header"); its text is cut to fit.
const CHIP: [f32; 2] = [120.0, 20.0];

/// What the bar shows.
pub struct Bar<'a> {
    pub query: &'a str,
    /// What it found; `None` before anything is typed.
    pub count: Option<Found>,
    /// Typing goes to the field.
    pub focused: bool,
    /// The field is a regular expression.
    pub regex: bool,
    /// Find in Output: the command searched, as the chip names it.
    pub within: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Field,
    /// Find in Output's chip: a click searches everything again.
    Chip,
    /// The `.*` button in the field, as Alt+R.
    Regex,
    /// The up arrow: the next match toward older output, as Enter.
    Next,
    /// The down arrow, as Shift+Enter.
    Previous,
    Close,
}

/// The order of the buttons after the field.
pub const BUTTONS: [Part; 3] = [Part::Next, Part::Previous, Part::Close];

/// The bar's place in pixels at one DPI, in from the top right of a pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub left: f32,
    pub top: f32,
    pub pad: f32,
    pub field: f32,
    pub size: f32,
    pub gap: f32,
    pub inset: f32,
    pub regex: [f32; 2],
    pub chip: [f32; 2],
}

impl Layout {
    pub fn new(dpi: u32, right: f32, top: f32) -> Self {
        let px = |dips: f32| (dips * dpi as f32 / 96.0).round();
        let (pad, field, size, gap) = (px(PAD), px(FIELD), px(SIZE), px(GAP));
        Self {
            left: right - px(RIGHT) - (2.0 * pad + field + 3.0 * (gap + size)),
            top: top + px(BELOW_TOP),
            pad,
            field,
            size,
            gap,
            inset: px(INSET),
            regex: REGEX.map(px),
            chip: CHIP.map(px),
        }
    }

    /// The panel's right and bottom edges.
    pub fn right(&self) -> f32 {
        self.left + 2.0 * self.pad + self.field + 3.0 * (self.gap + self.size)
    }

    pub fn bottom(&self) -> f32 {
        self.top + 2.0 * self.pad + self.size
    }

    /// A part's left, top, right and bottom.
    pub fn rect(&self, part: Part) -> [f32; 4] {
        let (top, field_left) = (self.top + self.pad, self.left + self.pad);
        let field_right = field_left + self.field;
        let left = match BUTTONS.iter().position(|&b| b == part) {
            None if part == Part::Regex => {
                let ([w, h], right) = (self.regex, field_right - self.inset);
                let top = top + ((self.size - h) / 2.0).round();
                return [right - w, top, right, top + h];
            }
            None if part == Part::Chip => {
                let ([w, h], left) = (self.chip, field_left + self.gap);
                let top = top + ((self.size - h) / 2.0).round();
                return [left, top, left + w, top + h];
            }
            None => return [field_left, top, field_right, top + self.size],
            Some(i) => field_left + self.field + self.gap + i as f32 * (self.size + self.gap),
        };
        [left, top, left + self.size, top + self.size]
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.left..self.right()).contains(&x) && (self.top..self.bottom()).contains(&y)
    }

    pub fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        [
            Part::Regex,
            Part::Chip,
            Part::Field,
            Part::Next,
            Part::Previous,
            Part::Close,
        ]
        .into_iter()
        .find(|&part| {
            let [l, t, r, b] = self.rect(part);
            (l..r).contains(&x) && (t..b).contains(&y)
        })
    }
}

/// The count as the mocks show it: `2/5`, `-/5` before a match is chosen, `2/10000+` past the most counted, or
/// "Bad pattern".
pub fn count(found: Found) -> String {
    match found {
        Found::Matches(chosen, total, more) => {
            let chosen = chosen.map_or("-".into(), |n| n.to_string());
            format!("{chosen}/{total}{}", if more { "+" } else { "" })
        }
        Found::BadPattern => "Bad pattern".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_follows_the_mock() {
        let at96 = Layout::new(96, 960.0, 32.0);
        // 16 from the right, 40 from the top, 6 + 280 + 3 × (4 + 26) + 6 wide, 26 + 12 tall.
        assert_eq!((at96.right(), at96.top, at96.bottom()), (944.0, 40.0, 78.0));
        assert_eq!(at96.left, 944.0 - 382.0);
        // The `.*` button 8 in from the field's right end (848), centred in it.
        assert_eq!(at96.rect(Part::Regex), [816.0, 49.0, 840.0, 69.0]);
        // The chip 4 in from the field's left end (568).
        assert_eq!(at96.rect(Part::Chip), [572.0, 49.0, 692.0, 69.0]);
        assert_eq!(at96.rect(Part::Close), [912.0, 46.0, 938.0, 72.0]);
        // Twice the DPI on a window twice as wide: everything doubles.
        assert_eq!(
            Layout::new(192, 1920.0, 64.0).rect(Part::Field),
            at96.rect(Part::Field).map(|v| v * 2.0)
        );
    }

    #[test]
    fn parts_are_found_under_the_mouse() {
        let layout = Layout::new(96, 960.0, 32.0);
        assert_eq!(layout.part_at(700.0, 60.0), Some(Part::Field));
        assert_eq!(layout.part_at(830.0, 60.0), Some(Part::Regex));
        assert_eq!(layout.part_at(855.0, 60.0), Some(Part::Next));
        assert_eq!(layout.part_at(885.0, 60.0), Some(Part::Previous));
        assert_eq!(layout.part_at(920.0, 60.0), Some(Part::Close));
        // The gaps and padding are the panel's, not a part's.
        assert_eq!(layout.part_at(850.0, 60.0), None);
        assert!(layout.contains(850.0, 60.0));
        assert!(!layout.contains(500.0, 60.0));
    }

    #[test]
    fn the_count_reads_as_on_the_mock() {
        let counts = [(Some(2), 5, false), (None, 55, false), (Some(1), 10000, true)]
            .map(|(c, n, more)| count(Found::Matches(c, n, more)));
        assert_eq!(counts, ["2/5", "-/55", "1/10000+"]);
    }
}
