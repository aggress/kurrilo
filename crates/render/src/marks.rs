//! Shell integration's marks: the overlay scrollbar with a mark
//! at each prompt, and how a finished command is said. Shared by the renderer, which draws them, and the window,
//! which hit-tests the scrollbar.

use std::time::Duration;

use kurrilo_vt::{Finished, Prompt};

/// In DIPs: the scrollbar's width, its inset from the pane's right and ends, and a mark's height; how near a click
/// must be to a mark to go to it, and how wide the hover strip is.
const WIDTH: f32 = 6.0;
const INSET: f32 = 3.0;
const MARK: f32 = 2.0;
const NEAR: f32 = 4.0;
const HOVER: f32 = 14.0;

/// Red for a failed command, as the mock has it.
pub const FAILED: [u8; 3] = [0xFF, 0x99, 0xA4];
/// A bookmarked command's mark, the find bar's accent.
pub const BOOKMARK: [u8; 3] = [0x4C, 0xC2, 0xFF];

/// `12.4s`, `41s`, `3m 05s`, `1h 02m`.
pub fn took(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..20 => format!("{:.1}s", d.as_secs_f32()),
        20..60 => format!("{s}s"),
        60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

/// How a command ended: `exit N` for a failure, then how long it took.
pub fn ended(finished: &Finished) -> (Option<String>, String) {
    let exit = finished.exit.filter(|&e| e != 0).map(|e| format!("exit {e}"));
    (exit, took(finished.took))
}

/// The scrollbar's parts in pixels for a pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// Left, top, right, bottom.
    pub track: [f32; 4],
    pub mark: f32,
    near: f32,
    /// Where the mouse shows it, from this x on.
    pub hover: f32,
}

impl Bar {
    pub fn new(dpi: u32, [_, top, right, bottom]: [f32; 4]) -> Self {
        let px = |dips: f32| (dips * dpi as f32 / 96.0).round();
        let edge = right - px(INSET);
        Self {
            track: [edge - px(WIDTH), top + px(INSET), edge, bottom - px(INSET)],
            mark: px(MARK),
            near: px(NEAR),
            hover: right - px(HOVER),
        }
    }

    /// Where scrollback row `row` is on the track, of `(total, top, rows)`.
    pub fn y(&self, (total, ..): (u64, u64, u64), row: u64) -> f32 {
        let [_, top, _, bottom] = self.track;
        top + (bottom - top) * row as f32 / total.max(1) as f32
    }

    /// The thumb's top and bottom.
    pub fn thumb(&self, scroll: (u64, u64, u64)) -> [f32; 2] {
        [self.y(scroll, scroll.1), self.y(scroll, scroll.1 + scroll.2)]
    }

    /// The view's top row for a click at `y`: a mark near it, else the rows around it.
    pub fn row_at(&self, scroll: (u64, u64, u64), marks: &[Prompt], y: f32) -> u64 {
        let near = marks
            .iter()
            .map(|m| (m.row, (self.y(scroll, m.row) - y).abs()))
            .filter(|&(_, d)| d <= self.near)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match near {
            Some((row, _)) => row,
            None => {
                let [_, top, _, bottom] = self.track;
                let at = ((y - top) / (bottom - top)).clamp(0.0, 1.0) * scroll.0 as f32;
                (at as u64).saturating_sub(scroll.2 / 2)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_says_how_it_ended() {
        let ms = Duration::from_millis;
        assert_eq!(took(ms(12_380)), "12.4s");
        assert_eq!(took(ms(41_200)), "41s");
        assert_eq!(took(ms(185_000)), "3m 05s");
        assert_eq!(took(ms(3_720_000)), "1h 02m");
        let finished = |exit| Finished {
            command: "cargo test".into(),
            took: ms(100),
            exit,
        };
        assert_eq!(ended(&finished(Some(101))), (Some("exit 101".into()), "0.1s".into()));
        assert_eq!(ended(&finished(Some(0))), (None, "0.1s".into()));
        assert_eq!(ended(&finished(None)), (None, "0.1s".into()));
    }

    #[test]
    fn the_scrollbar_goes_to_a_mark_or_the_rows_clicked() {
        // 200 rows, 100 pixels of track from y 3.
        let bar = Bar::new(96, [0.0, 0.0, 500.0, 106.0]);
        assert_eq!(bar.track, [491.0, 3.0, 497.0, 103.0]);
        let scroll = (200, 150, 50);
        assert_eq!(bar.thumb(scroll), [78.0, 103.0]);
        let at = |row| Prompt {
            id: row,
            row,
            failed: false,
            bookmarked: false,
            ran: false,
            line: false,
            rerun: false,
        };
        let marks = [at(20), at(90)];
        // 90 is at y 48: a click within 4 goes there.
        assert_eq!(bar.row_at(scroll, &marks, 51.0), 90);
        // Elsewhere, the rows around it: y 63 is row 120, so the view starts 25 before.
        assert_eq!(bar.row_at(scroll, &marks, 63.0), 95);
        assert_eq!(bar.row_at(scroll, &marks, 0.0), 0);
    }
}
