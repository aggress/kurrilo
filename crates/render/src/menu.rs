//! kurrilo's drop-down menus, shared by the renderer, which draws them, and the window, which hit-tests them: the
//! profile menu, opened by the ˅ after the tab strip's +, and a
//! command's menu, opened by a right-click on it.

/// In DIPs.
const WIDTH: f32 = 240.0;
const ROW: f32 = 32.0;
/// Above and below the rows, and each side of a separator's line.
const PAD: f32 = 4.0;
/// Text inset from the panel's sides.
const INSET: f32 = 14.0;
const BELOW_TITLEBAR: f32 = 2.0;

/// What a menu shows.
pub struct View<'a> {
    pub names: Vec<&'a str>,
    /// Shortcuts shown beside rows.
    pub shortcuts: Vec<(usize, String)>,
    pub selected: usize,
    pub layout: Layout,
}

/// A menu's place in pixels at one DPI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub row: f32,
    pub pad: f32,
    pub inset: f32,
    /// A separator before this row.
    pub gap: Option<usize>,
}

impl Layout {
    /// Under the titlebar at `left`, kept inside a window `window` wide.
    pub fn new(dpi: u32, left: f32, titlebar: f32, window: f32) -> Self {
        let px = |dips: f32| (dips * dpi as f32 / 96.0).round();
        let width = px(WIDTH).min(window);
        Self {
            left: left.min(window - width),
            top: titlebar + px(BELOW_TITLEBAR),
            width,
            row: px(ROW),
            pad: px(PAD),
            inset: px(INSET),
            gap: None,
        }
    }

    /// At the pointer (`x`, `y`) with `rows` rows, opening up or left where it would leave the window `window` big.
    pub fn at(dpi: u32, [x, y]: [f32; 2], window: [f32; 2], rows: usize, gap: Option<usize>) -> Self {
        let mut menu = Self {
            gap,
            ..Self::new(dpi, x, 0.0, window[0])
        };
        menu.top = y;
        let height = menu.rect(rows)[3] - y;
        if y + height > window[1] {
            menu.top = (y - height).max(0.0);
        }
        menu
    }

    /// The panel with `rows` rows: left, top, right, bottom.
    pub fn rect(&self, rows: usize) -> [f32; 4] {
        [
            self.left,
            self.top,
            self.left + self.width,
            self.row_top(rows) + self.pad,
        ]
    }

    pub fn row_top(&self, i: usize) -> f32 {
        let gap = if self.gap.is_some_and(|g| i >= g) {
            2.0 * self.pad
        } else {
            0.0
        };
        self.top + self.pad + i as f32 * self.row + gap
    }

    /// The row of `rows` under (`x`, `y`).
    pub fn row_at(&self, x: f32, y: f32, rows: usize) -> Option<usize> {
        let inside = (self.left..self.left + self.width).contains(&x);
        (0..rows).find(|&i| inside && (self.row_top(i)..self.row_top(i) + self.row).contains(&y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_sits_under_the_plus_and_inside_the_window() {
        let menu = Layout::new(96, 400.0, 32.0, 960.0);
        assert_eq!(menu.rect(3), [400.0, 34.0, 640.0, 138.0]);
        assert_eq!(Layout::new(96, 800.0, 32.0, 960.0).left, 720.0);
        assert_eq!(
            Layout::new(192, 400.0, 64.0, 1920.0).rect(1),
            [400.0, 68.0, 880.0, 148.0]
        );
    }

    #[test]
    fn rows_are_found_under_the_mouse() {
        let menu = Layout::new(96, 400.0, 32.0, 960.0);
        // Rows start at 34 + 4.
        assert_eq!(menu.row_at(450.0, 38.0, 3), Some(0));
        assert_eq!(menu.row_at(450.0, 70.0, 3), Some(1));
        assert_eq!(menu.row_at(450.0, 36.0, 3), None);
        assert_eq!(menu.row_at(450.0, 134.0, 3), None);
        assert_eq!(menu.row_at(399.0, 38.0, 3), None);
    }

    #[test]
    fn a_menu_at_the_pointer_has_its_separator_and_stays_inside() {
        let menu = Layout::at(96, [100.0, 50.0], [960.0, 600.0], 3, Some(2));
        // Rows at 54, 86, then 8 for the separator: 126.
        assert_eq!(menu.rect(3), [100.0, 50.0, 340.0, 162.0]);
        assert_eq!(menu.row_at(150.0, 120.0, 3), None);
        assert_eq!(menu.row_at(150.0, 130.0, 3), Some(2));
        let low = Layout::at(96, [900.0, 580.0], [960.0, 600.0], 3, Some(2));
        assert_eq!((low.left, low.top), (720.0, 468.0));
    }
}
