//! The tabs in the titlebar: with two or more, they take the title's place, left of the
//! window buttons, with a + after the last, and after it a ˅ for the menu of profiles, Settings and the shortcuts. Shared
//! by the renderer, which draws them, and the window, which hit-tests them.

use crate::chrome::Titlebar;

/// In DIPs.
const MAX_WIDTH: f32 = 200.0;
const PLUS: f32 = 32.0;
/// Close button hit target width in DIPs.
const MENU: f32 = 32.0;
/// Kept free between the + and the window buttons, so the window can still be dragged.
const DRAG: f32 = 46.0;
const CLOSE: f32 = 16.0;
const CLOSE_LEFT: f32 = 8.0;
/// The title's inset from a tab's sides, and from a hovered tab's sides, clear of its ×.
const PAD: f32 = 10.0;
const HOVERED_PAD: f32 = 28.0;

/// What a tab shows.
pub struct Tab<'a> {
    pub title: &'a str,
    /// What waits for you there, shown with its icon on the activity line.
    pub state: Option<crate::activity::State>,
    pub progress: Option<kurrilo_vt::Progress>,
    /// The shell's own title, shown on hover, when the tab has a name given it.
    pub shell: Option<&'a str>,
}

/// A tab's name being typed: the field takes its place in the strip, or the title's with one tab.
pub struct Rename<'a> {
    pub tab: usize,
    pub text: &'a str,
    /// All of it selected, as it starts: typing replaces it.
    pub fresh: bool,
}

/// A tab being dragged along the strip to reorder it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub tab: usize,
    /// Its drawn left edge in client pixels, clamped to the strip's tab area.
    pub left: f32,
}

/// Maps a tab index `idx` across moving the tab at `from` to `to` (`remove(from)` then `insert(to)`).
pub fn remap_index(idx: usize, from: usize, to: usize) -> usize {
    if idx == from {
        to
    } else if from < to && idx > from && idx <= to {
        idx - 1
    } else if to < from && idx >= to && idx < from {
        idx + 1
    } else {
        idx
    }
}

/// What the mouse is over in the tab strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Tab(usize),
    /// A tab's ×, shown while the mouse is over the tab.
    Close(usize),
    New,
    Profiles,
}

/// The strip's place in pixels at one DPI, window width and number of tabs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub count: usize,
    pub width: f32,
    pub height: f32,
    pub plus: f32,
    pub menu: f32,
    pub close: f32,
    pub close_left: f32,
    pub pad: f32,
    pub hovered_pad: f32,
}

impl Layout {
    pub fn new(dpi: u32, window: f32, titlebar: Titlebar, count: usize) -> Self {
        let px = |dips: f32| (dips * dpi as f32 / 96.0).round();
        let menu = px(MENU);
        let room = window - 3.0 * titlebar.button_width - px(PLUS) - menu - px(DRAG);
        Self {
            count,
            width: px(MAX_WIDTH).min(room / count.max(1) as f32).floor().max(0.0),
            height: titlebar.height,
            plus: px(PLUS),
            menu,
            close: px(CLOSE),
            close_left: px(CLOSE_LEFT),
            pad: px(PAD),
            hovered_pad: px(HOVERED_PAD),
        }
    }

    /// Tabs show only when there are two or more.
    pub fn shown(&self) -> bool {
        self.count >= 2
    }

    /// Where the strip, + and ˅ included, ends; 0 when the tabs aren't shown.
    pub fn right(&self) -> f32 {
        if self.shown() {
            self.count as f32 * self.width + self.plus + self.menu
        } else {
            0.0
        }
    }

    pub fn close_rect(&self, i: usize) -> [f32; 4] {
        let (left, top) = (
            i as f32 * self.width + self.close_left,
            ((self.height - self.close) / 2.0).round(),
        );
        [left, top, left + self.close, top + self.close]
    }

    pub fn at(&self, x: f32, y: f32) -> Option<Spot> {
        if !(0.0..self.height).contains(&y) || !(0.0..self.right()).contains(&x) {
            return None;
        }
        let i = (x / self.width) as usize;
        if i >= self.count {
            let plus = self.count as f32 * self.width + self.plus;
            return Some(if x < plus { Spot::New } else { Spot::Profiles });
        }
        let [l, t, r, b] = self.close_rect(i);
        Some(if (l..r).contains(&x) && (t..b).contains(&y) {
            Spot::Close(i)
        } else {
            Spot::Tab(i)
        })
    }

    /// The dragged tab's left edge in client pixels, clamped to the strip's tab area.
    pub fn drag_left(&self, x: f32, grab_x: f32) -> f32 {
        let max_left = self.count.saturating_sub(1) as f32 * self.width;
        (x - grab_x).clamp(0.0, max_left)
    }

    /// Which slot a dragged tab at `left` belongs in, by its centre.
    pub fn drag_slot(&self, left: f32) -> usize {
        if self.count <= 1 || self.width <= 0.0 {
            return 0;
        }
        ((left + self.width / 2.0) / self.width)
            .floor()
            .clamp(0.0, (self.count - 1) as f32) as usize
    }
}

/// Returns true when `bg` is light enough that dark ink (`#1F2328`) gives better contrast than white on the active tab.
pub fn dark_ink_on(bg: [u8; 3]) -> bool {
    let lin = |c: u8| {
        let s = f32::from(c) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let lum = 0.2126 * lin(bg[0]) + 0.7152 * lin(bg[1]) + 0.0722 * lin(bg[2]);
    // Midpoint in WCAG contrast ratio between white (L=1) and black (L=0): sqrt(1.05 * 0.05) - 0.05 ≈ 0.179.
    lum > 0.179
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_are_200_dips_until_they_must_shrink() {
        let bar = Titlebar::new(96);
        assert_eq!(Layout::new(96, 1200.0, bar, 3).width, 200.0);
        // 960 − 3 × 46 for the buttons, − 32 for the +, − 46 to drag by, shared by 5; − 20 more for the ˅.
        assert_eq!(Layout::new(96, 960.0, bar, 5).width, 142.0);
        assert_eq!(Layout::new(192, 2400.0, Titlebar::new(192), 3).width, 400.0);
    }

    #[test]
    fn the_strip_is_found_under_the_mouse() {
        let tabs = Layout::new(96, 1200.0, Titlebar::new(96), 3);
        assert_eq!(tabs.at(100.0, 16.0), Some(Spot::Tab(0)));
        assert_eq!(tabs.at(215.0, 16.0), Some(Spot::Close(1)));
        assert_eq!(tabs.at(207.0, 16.0), Some(Spot::Tab(1)));
        assert_eq!(tabs.at(610.0, 16.0), Some(Spot::New));
        assert_eq!(tabs.at(100.0, 32.0), None);
        // One tab is the plain titlebar.
        let one = Layout::new(96, 1200.0, Titlebar::new(96), 1);
        assert_eq!((one.at(100.0, 16.0), one.right()), (None, 0.0));
        // The ˅ follows the +.
        assert_eq!(tabs.at(631.0, 16.0), Some(Spot::New));
        assert_eq!(tabs.at(632.0, 16.0), Some(Spot::Profiles));
        assert_eq!((tabs.at(664.0, 16.0), tabs.right()), (None, 664.0));
    }

    #[test]
    fn tab_drag_clamps_and_picks_slot_by_centre() {
        let tabs = Layout::new(96, 1200.0, Titlebar::new(96), 3);
        assert_eq!(tabs.width, 200.0);
        // Grabbed at 50 px inside tab 0; clamped to [0, 400].
        assert_eq!(tabs.drag_left(-20.0, 50.0), 0.0);
        assert_eq!(tabs.drag_left(900.0, 50.0), 400.0);
        // Centre crosses 200.0 at left = 100.0 -> slot 1; crosses 400.0 at left = 300.0 -> slot 2.
        assert_eq!(tabs.drag_slot(99.0), 0);
        assert_eq!(tabs.drag_slot(100.0), 1);
        assert_eq!(tabs.drag_slot(299.0), 1);
        assert_eq!(tabs.drag_slot(300.0), 2);
        assert_eq!(tabs.drag_slot(400.0), 2);
        // Single tab always returns slot 0.
        let one = Layout::new(96, 1200.0, Titlebar::new(96), 1);
        assert_eq!(one.drag_slot(50.0), 0);
    }

    #[test]
    fn remap_index_tracks_moves_both_ways() {
        // [A, B, C, D]: move 0 -> 2 => [B, C, A, D]
        assert_eq!(
            (0..4).map(|i| remap_index(i, 0, 2)).collect::<Vec<_>>(),
            vec![2, 0, 1, 3]
        );
        // [A, B, C, D]: move 3 -> 1 => [A, D, B, C]
        assert_eq!(
            (0..4).map(|i| remap_index(i, 3, 1)).collect::<Vec<_>>(),
            vec![0, 2, 3, 1]
        );
        // No-op move
        assert_eq!(
            (0..4).map(|i| remap_index(i, 1, 1)).collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
    }

    #[test]
    fn dark_ink_switches_for_light_theme_backgrounds() {
        // Dark themes -> white ink
        assert!(!dark_ink_on([0x28, 0x2C, 0x34])); // One Dark
        assert!(!dark_ink_on([0x1A, 0x1B, 0x26])); // Tokyo Night
        assert!(!dark_ink_on([0x0C, 0x0C, 0x0C])); // Campbell
        // Light themes -> dark ink
        assert!(dark_ink_on([0xFF, 0xFF, 0xFF])); // GitHub Light
        assert!(dark_ink_on([0xEF, 0xF1, 0xF5])); // Catppuccin Latte
        assert!(dark_ink_on([0xFD, 0xF6, 0xE3])); // Solarized Light
    }
}
