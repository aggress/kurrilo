//! The footer bar held open at the bottom of a pane when a profile's custom command fails to start or exits
//! non-zero immediately. Shared by the renderer (which draws it) and the window (which hit-tests it).

use crate::split::Rect;

/// In DIPs: minimum interactive button height (44 DIP), padding, and gaps.
const PAD_X: f32 = 16.0;
const PAD_Y: f32 = 10.0;
const BTN_H: f32 = 44.0;
const GAP: f32 = 10.0;
const STATUS_H: f32 = 24.0;
const EDIT_W: f32 = 168.0;
const RETRY_W: f32 = 114.0;
const CLOSE_W: f32 = 102.0;
/// Minimum status text width on a single-row bar before wrapping actions onto a second row.
const MIN_STATUS_W: f32 = 180.0;

/// Interactive buttons on the held-pane footer bar, in Tab order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Edit,
    Retry,
    Close,
}

impl Button {
    pub fn next(self) -> Self {
        match self {
            Self::Edit => Self::Retry,
            Self::Retry => Self::Close,
            Self::Close => Self::Edit,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Edit => Self::Close,
            Self::Retry => Self::Edit,
            Self::Close => Self::Retry,
        }
    }
}

/// What the held-pane footer draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View<'a> {
    /// Plain-text status, e.g. `"Exited with code 255"` or `"Failed to start"`.
    pub status: &'a str,
    pub focused: Button,
}

/// Measured rectangles in pixels for the held-pane footer bar and its three buttons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub bar: [f32; 4],
    pub status: [f32; 4],
    pub edit: [f32; 4],
    pub retry: [f32; 4],
    pub close: [f32; 4],
}

impl Layout {
    /// Computes the footer bar at the bottom of `pane` at `dpi`. Wraps cleanly onto two rows on narrow split panes
    /// while keeping every button at least 44 DIP tall.
    pub fn new(pane: Rect, dpi: u32) -> Self {
        let [pl, pt, pr, pb] = pane;
        let width = (pr - pl).max(0.0);
        let scale = dpi as f32 / 96.0;
        let px = |d: f32| (d * scale).round();
        let (pad_x, pad_y, btn_h, gap) = (px(PAD_X), px(PAD_Y), px(BTN_H), px(GAP));
        let (mut edit_w, mut retry_w, mut close_w) = (px(EDIT_W), px(RETRY_W), px(CLOSE_W));
        let mut actions_w = edit_w + retry_w + close_w + 2.0 * gap;
        let inner_w = (width - 2.0 * pad_x).max(0.0);
        let one_row = inner_w >= actions_w + px(MIN_STATUS_W) + gap;
        let btn_gap = if actions_w > inner_w {
            let g = (gap * 0.5).round().max(4.0);
            let avail = (inner_w - 2.0 * g).max(0.0);
            let sum = (edit_w + retry_w + close_w).max(1.0);
            let k = avail / sum;
            edit_w = (edit_w * k).floor();
            retry_w = (retry_w * k).floor();
            close_w = (avail - edit_w - retry_w).max(0.0);
            actions_w = edit_w + retry_w + close_w + 2.0 * g;
            g
        } else {
            gap
        };
        let _ = actions_w;

        let bar_h = if one_row {
            btn_h + 2.0 * pad_y
        } else {
            px(STATUS_H) + gap + btn_h + 2.0 * pad_y
        };
        let top = (pb - bar_h).max(pt);
        let bar = [pl, top, pr, pb];

        let btn_y = if one_row {
            top + pad_y
        } else {
            top + pad_y + px(STATUS_H) + gap
        };
        let right = pr - pad_x;
        let close = [right - close_w, btn_y, right, btn_y + btn_h];
        let retry = [close[0] - btn_gap - retry_w, btn_y, close[0] - btn_gap, btn_y + btn_h];
        let edit = [
            (retry[0] - btn_gap - edit_w).max(pl + pad_x),
            btn_y,
            retry[0] - btn_gap,
            btn_y + btn_h,
        ];

        let status = if one_row {
            [
                pl + pad_x,
                top + pad_y,
                (edit[0] - gap).max(pl + pad_x),
                top + pad_y + btn_h,
            ]
        } else {
            [pl + pad_x, top + pad_y, right, top + pad_y + px(STATUS_H)]
        };

        Self {
            bar,
            status,
            edit,
            retry,
            close,
        }
    }

    pub fn rect(&self, button: Button) -> [f32; 4] {
        match button {
            Button::Edit => self.edit,
            Button::Retry => self.retry,
            Button::Close => self.close,
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.bar[0]..self.bar[2]).contains(&x) && (self.bar[1]..self.bar[3]).contains(&y)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Button> {
        [Button::Edit, Button::Retry, Button::Close].into_iter().find(|&b| {
            let r = self.rect(b);
            (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y)
        })
    }
}

/// Strips ANSI CSI/OSC escape sequences and returns the first non-empty plain-text line (capped at `max_chars`),
/// suitable for surfacing a concise command failure message from raw PTY output.
pub fn first_error_line(raw: &str, max_chars: usize) -> String {
    let mut plain = String::with_capacity(raw.len().min(512));
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for ch in chars.by_ref() {
                        if ('@'..='~').contains(&ch) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(ch) = chars.next() {
                        if ch == '\x07' || (ch == '\x1b' && chars.peek() == Some(&'\\')) {
                            if ch == '\x1b' {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
        } else {
            plain.push(c);
        }
    }
    plain
        .lines()
        .map(|l| kurrilo_vt::plain(l.trim(), max_chars))
        .find(|l| !l.is_empty())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_keeps_44px_buttons_and_hit_tests() {
        let pane = [0.0, 44.0, 960.0, 544.0];
        let l = Layout::new(pane, 96);
        assert_eq!(l.bar[3], 544.0);
        for b in [Button::Edit, Button::Retry, Button::Close] {
            let r = l.rect(b);
            assert!(r[3] - r[1] >= 44.0, "{b:?} height < 44");
            assert_eq!(l.hit(r[0] + 4.0, r[1] + 4.0), Some(b));
        }
        assert!(l.edit[2] < l.retry[0] && l.retry[2] < l.close[0]);
        assert!(l.status[2] < l.edit[0]);
    }

    #[test]
    fn narrow_split_wraps_status_above_buttons() {
        let pane = [0.0, 0.0, 440.0, 400.0];
        let l = Layout::new(pane, 96);
        assert!(l.status[3] < l.edit[1], "status should sit above wrapped buttons");
        assert!(l.retry[3] - l.retry[1] >= 44.0);
        // Even a very narrow split stays strictly inside its pane rect.
        let tiny = Layout::new([200.0, 0.0, 500.0, 400.0], 96);
        assert!(tiny.edit[0] >= 200.0);
        assert!(tiny.close[2] <= 500.0);
        assert_eq!(tiny.hit(190.0, tiny.edit[1] + 10.0), None);
    }

    #[test]
    fn button_tab_order_cycles_both_ways() {
        assert_eq!(Button::Edit.next(), Button::Retry);
        assert_eq!(Button::Retry.next(), Button::Close);
        assert_eq!(Button::Close.next(), Button::Edit);
        assert_eq!(Button::Edit.prev(), Button::Close);
        assert_eq!(Button::Close.prev(), Button::Retry);
        assert_eq!(Button::Retry.prev(), Button::Edit);
    }

    #[test]
    fn first_error_line_strips_ansi_and_finds_first_non_blank() {
        let raw = "\x1b[2J\x1b]0;ssh\x07\r\n   \r\n\x1b[31mssh: Could not resolve hostname web1.example\x1b[0m\r\nsecond line";
        assert_eq!(
            first_error_line(raw, 160),
            "ssh: Could not resolve hostname web1.example"
        );
    }
}
