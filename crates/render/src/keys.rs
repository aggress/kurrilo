//! The keyboard shortcuts panel's layout: shared
//! by the renderer, which draws it, and the window, which hit-tests it.

use kurrilo_config::keybind::Shortcut;

/// In DIPs.
const WIDTH: f32 = 740.0;
const BELOW_TITLEBAR: f32 = 16.0;
/// The title, the filter and the ×.
const HEADER: f32 = 60.0;
const FIELD: f32 = 44.0;
const TITLE: f32 = 166.0;
const CLOSE: f32 = 44.0;
const FOOT: f32 = 40.0;
/// Text inset from the panel's sides, and the space between the columns.
const SIDE: f32 = 20.0;
const GAP: f32 = 40.0;
const BODY_TOP: f32 = 16.0;
const HEADING: f32 = 22.0;
const ROW: f32 = 24.0;
const AFTER_GROUP: f32 = 12.0;
/// "Change them in Settings", at the foot's right.
const LINK: f32 = 150.0;
/// Below the panel when the window is short.
const MARGIN: f32 = 16.0;

/// What the panel shows.
pub struct View<'a> {
    pub query: &'a str,
    pub rows: &'a [Shortcut],
    /// How far the groups are scrolled, in pixels.
    pub scroll: f32,
    pub hovered: Option<Spot>,
}

/// A part of the panel the mouse can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Close,
    Settings,
}

/// What is drawn where: a group's heading or a row (an index into the rows), unscrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Heading(usize, [f32; 4]),
    Row(usize, [f32; 4]),
}

/// The panel's place in pixels at one DPI and window size, for these rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub panel: [f32; 4],
    pub title: [f32; 4],
    pub field: [f32; 4],
    pub close: [f32; 4],
    /// Between the header and the foot; the groups scroll in it.
    pub body: [f32; 4],
    pub foot: [f32; 4],
    pub items: Vec<Item>,
    /// How far the groups can scroll.
    pub most: f32,
    pub dip: f32,
}

impl Layout {
    pub fn new(dpi: u32, [width, height]: [f32; 2], titlebar: f32, rows: &[Shortcut]) -> Self {
        let px = |dips: f32| (dips * dpi as f32 / 96.0).round();
        // Narrow windows keep a margin either side.
        let panel_width = px(WIDTH).min(width - 2.0 * px(MARGIN)).max(0.0);
        let (left, top) = (((width - panel_width) / 2.0).round(), titlebar + px(BELOW_TITLEBAR));
        let right = left + panel_width;
        let column = ((panel_width - 2.0 * px(SIDE) - px(GAP)) / 2.0).floor();
        // Each group's height; the left column takes groups in order while their middles fall in the first half.
        let groups: Vec<(usize, usize)> = rows
            .chunk_by(|a, b| a.group == b.group)
            .map(|g| (g[0].group, g.len()))
            .collect();
        let tall = |n: usize| px(HEADING) + n as f32 * px(ROW) + px(AFTER_GROUP);
        let total: f32 = groups.iter().map(|&(_, n)| tall(n)).sum();
        let body_top = top + px(HEADER);
        let (mut items, mut y, mut first, mut before, mut second) = (Vec::new(), [0.0; 2], 0, 0.0, false);
        for (group, n) in groups {
            second |= before + tall(n) / 2.0 > total / 2.0;
            let c = usize::from(second);
            before += tall(n);
            let x = left + px(SIDE) + c as f32 * (column + px(GAP));
            let at = body_top + px(BODY_TOP) + y[c];
            items.push(Item::Heading(group, [x, at, x + column, at + px(HEADING)]));
            for i in 0..n {
                let row = at + px(HEADING) + i as f32 * px(ROW);
                items.push(Item::Row(first + i, [x, row, x + column, row + px(ROW)]));
            }
            (y[c], first) = (y[c] + tall(n), first + n);
        }
        // With nothing to show, room for saying so.
        let content = px(BODY_TOP) + y[0].max(y[1]).max(px(ROW));
        let room = (height - px(MARGIN) - body_top - px(FOOT)).max(0.0);
        let body = [left, body_top, right, body_top + content.min(room)];
        let field_left = left + px(SIDE) + px(TITLE);
        let (header_mid, close) = (top + px(HEADER) / 2.0, right - px(8.0) - px(CLOSE));
        Self {
            panel: [left, top, right, body[3] + px(FOOT)],
            title: [left + px(SIDE), top, field_left, body_top],
            field: [
                field_left,
                header_mid - px(FIELD) / 2.0,
                close - px(8.0),
                header_mid + px(FIELD) / 2.0,
            ],
            close: [
                close,
                header_mid - px(CLOSE) / 2.0,
                close + px(CLOSE),
                header_mid + px(CLOSE) / 2.0,
            ],
            body,
            foot: [left + px(SIDE), body[3], right - px(SIDE), body[3] + px(FOOT)],
            items,
            most: (content - room).max(0.0),
            dip: dpi as f32 / 96.0,
        }
    }

    /// "Change them in Settings", at the foot's right.
    pub fn link(&self) -> [f32; 4] {
        let [_, top, right, bottom] = self.foot;
        [right - (LINK * self.dip).round(), top, right, bottom]
    }

    /// The part of the panel at (`x`, `y`).
    pub fn spot(&self, x: f32, y: f32) -> Option<Spot> {
        [(self.close, Spot::Close), (self.link(), Spot::Settings)]
            .into_iter()
            .find_map(|(rect, spot)| inside(rect, x, y).then_some(spot))
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        inside(self.panel, x, y)
    }
}

pub fn inside([l, t, r, b]: [f32; 4], x: f32, y: f32) -> bool {
    (l..r).contains(&x) && (t..b).contains(&y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurrilo_config::keybind::{defaults, sheet};

    #[test]
    fn the_groups_fill_two_columns_and_scroll_when_short() {
        let rows = sheet("", &defaults(), None);
        let tall = Layout::new(96, [1200.0, 900.0], 32.0, &rows);
        assert_eq!(tall.panel[..3], [230.0, 48.0, 970.0]);
        // It fits the default 120 × 30 window at 100%: 556 px of client.
        assert_eq!(Layout::new(96, [970.0, 556.0], 32.0, &rows).most, 0.0);
        assert_eq!(tall.most, 0.0);
        let columns: Vec<f32> = tall
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Heading(_, r) => Some(r[0]),
                Item::Row(..) => None,
            })
            .collect();
        // Tabs and Splits on the left, the rest on the right.
        assert_eq!(columns, [250.0, 250.0, 620.0, 620.0, 620.0]);
        assert_eq!(
            tall.items.iter().filter(|i| matches!(i, Item::Row(..))).count(),
            rows.len()
        );
        let short = Layout::new(96, [1200.0, 400.0], 32.0, &rows);
        assert_eq!(short.panel[3], 400.0 - 16.0);
        assert!(short.most > 0.0);
        // A narrow window keeps 16 DIPs either side.
        assert_eq!(Layout::new(96, [500.0, 900.0], 32.0, &rows).panel[2], 484.0);
    }
}
