//! The command palette's layout: shared by the renderer, which draws it, and the
//! window, which hit-tests it.

use kurrilo_config::keybind::Command;

/// In DIPs.
const WIDTH: f32 = 500.0;
const BELOW_TITLEBAR: f32 = 40.0;
const FIELD: f32 = 48.0;
const ROW: f32 = 32.0;
/// Above and below the rows.
const PAD: f32 = 4.0;
/// Text inset from the panel's sides.
pub const INSET: f32 = 16.0;
/// The most rows shown at once; the list scrolls to keep the selected one in view.
pub const ROWS: usize = 8;

/// What the palette shows.
pub struct View<'a> {
    pub query: &'a str,
    pub commands: &'a [Command],
    pub selected: usize,
}

impl View<'_> {
    /// The first command shown, and how many are.
    pub fn shown(&self) -> (usize, usize) {
        (self.selected.saturating_sub(ROWS - 1), self.commands.len().min(ROWS))
    }
}

/// The palette's place in pixels at one DPI and window width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub field: f32,
    pub row: f32,
    pub pad: f32,
    pub inset: f32,
}

impl Layout {
    pub fn new(dpi: u32, width: f32, titlebar: f32) -> Self {
        let scale = dpi as f32 / 96.0;
        // Narrow windows keep a margin either side.
        let panel = (WIDTH * scale).min(width - 2.0 * INSET * scale).max(0.0).round();
        Self {
            left: ((width - panel) / 2.0).round(),
            top: titlebar + (BELOW_TITLEBAR * scale).round(),
            width: panel,
            field: (FIELD * scale).round(),
            row: (ROW * scale).round(),
            pad: (PAD * scale).round(),
            inset: (INSET * scale).round(),
        }
    }

    /// The panel's height showing `rows` rows.
    pub fn height(&self, rows: usize) -> f32 {
        self.field
            + if rows == 0 {
                0.0
            } else {
                2.0 * self.pad + rows as f32 * self.row
            }
    }

    /// The top of shown row `i`.
    pub fn row_top(&self, i: usize) -> f32 {
        self.top + self.field + self.pad + i as f32 * self.row
    }

    pub fn contains(&self, x: f32, y: f32, rows: usize) -> bool {
        (self.left..self.left + self.width).contains(&x) && (self.top..self.top + self.height(rows)).contains(&y)
    }

    /// The shown row under (`x`, `y`), counted from the first shown.
    pub fn row_at(&self, x: f32, y: f32, rows: usize) -> Option<usize> {
        let i = ((y - self.row_top(0)) / self.row).floor();
        (self.contains(x, y, rows) && i >= 0.0 && (i as usize) < rows).then_some(i as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_follows_the_mock_and_scales() {
        let at96 = Layout::new(96, 960.0, 32.0);
        assert_eq!(
            (at96.left, at96.top, at96.width, at96.height(5)),
            (230.0, 72.0, 500.0, 216.0)
        );
        let at144 = Layout::new(144, 960.0, 48.0);
        assert_eq!((at144.width, at144.field, at144.row), (750.0, 72.0, 48.0));
        // A narrow window keeps 16 DIPs either side.
        assert_eq!(Layout::new(96, 300.0, 32.0).width, 268.0);
    }

    #[test]
    fn rows_are_found_under_the_mouse() {
        let layout = Layout::new(96, 960.0, 32.0);
        // Rows start below the field and the padding: 72 + 48 + 4.
        assert_eq!(layout.row_at(300.0, 124.0, 5), Some(0));
        assert_eq!(layout.row_at(300.0, 156.0, 5), Some(1));
        assert_eq!(layout.row_at(300.0, 100.0, 5), None);
        assert_eq!(layout.row_at(300.0, 284.0, 5), None);
        assert_eq!(layout.row_at(100.0, 124.0, 5), None);
    }

    #[test]
    fn the_list_scrolls_to_the_selection() {
        let commands = vec![
            Command {
                action: kurrilo_config::keybind::Action::ReloadConfig,
                title: String::new(),
                shortcut: String::new()
            };
            12
        ];
        let view = |selected| {
            View {
                query: "",
                commands: &commands,
                selected,
            }
            .shown()
        };
        assert_eq!(view(3), (0, ROWS));
        assert_eq!(view(10), (3, ROWS));
    }
}
