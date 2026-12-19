//! A tab's panes: a tree of splits, each sharing its room between two panes or splits,
//! side by side or one above the other, with a divider between. Shared by the window, which keeps the tree and
//! hit-tests the dividers, and the renderer, which draws them.

use kurrilo_config::keybind::{Goto, Side};

/// Left, top, right and bottom, in pixels.
pub type Rect = [f32; 4];

/// The least share of its room either side of a dragged divider keeps.
const MIN_RATIO: f32 = 0.1;

#[derive(Clone, Debug, PartialEq)]
pub enum Tree {
    /// A pane, by its id.
    Pane(usize),
    Split {
        /// Side by side, else one above the other.
        across: bool,
        /// The first's share of the room.
        ratio: f32,
        first: Box<Tree>,
        second: Box<Tree>,
    },
}

/// A split's divider: its line, and the room the split shares out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Divider {
    pub line: Rect,
    pub room: Rect,
    pub across: bool,
}

/// The divider's width and its grab area's, in pixels at `dpi`: 1 and 6 DIPs.
pub fn widths(dpi: u32) -> (f32, f32) {
    let scale = dpi as f32 / 96.0;
    (scale.round().max(1.0), (6.0 * scale).round())
}

impl Tree {
    /// The panes' ids and places, in order: left before right, top before bottom.
    pub fn panes(&self, room: Rect, line: f32) -> Vec<(usize, Rect)> {
        let mut out = Vec::new();
        self.walk(room, line, &mut |tree, room| {
            if let Tree::Pane(id) = tree {
                out.push((*id, room));
            }
        });
        out
    }

    /// The dividers, each split's before those inside it.
    pub fn dividers(&self, room: Rect, line: f32) -> Vec<Divider> {
        let mut out = Vec::new();
        self.walk(room, line, &mut |tree, room| {
            if let Tree::Split { across, ratio, .. } = *tree {
                out.push(Divider {
                    line: halves(room, across, ratio, line).2,
                    room,
                    across,
                });
            }
        });
        out
    }

    fn walk(&self, room: Rect, line: f32, f: &mut impl FnMut(&Tree, Rect)) {
        f(self, room);
        if let Tree::Split {
            across,
            ratio,
            first,
            second,
        } = self
        {
            let (a, b, _) = halves(room, *across, *ratio, line);
            first.walk(a, line, f);
            second.walk(b, line, f);
        }
    }

    /// Splits pane `id` in two, with pane `new` on its `side`.
    pub fn split(&mut self, id: usize, side: Side, new: usize) {
        match self {
            Tree::Pane(p) if *p == id => {
                let (old, new) = (Box::new(Tree::Pane(id)), Box::new(Tree::Pane(new)));
                let (first, second) = match side {
                    Side::Left | Side::Up => (new, old),
                    Side::Right | Side::Down => (old, new),
                };
                *self = Tree::Split {
                    across: matches!(side, Side::Left | Side::Right),
                    ratio: 0.5,
                    first,
                    second,
                };
            }
            Tree::Pane(_) => {}
            Tree::Split { first, second, .. } => {
                first.split(id, side, new);
                second.split(id, side, new);
            }
        }
    }

    /// Takes pane `id` out; the other side of its split takes the split's place. The last pane can't be taken out.
    pub fn remove(&mut self, id: usize) {
        if let Tree::Split { first, second, .. } = self {
            let rest = if **first == Tree::Pane(id) {
                std::mem::replace(&mut **second, Tree::Pane(id))
            } else if **second == Tree::Pane(id) {
                std::mem::replace(&mut **first, Tree::Pane(id))
            } else {
                first.remove(id);
                second.remove(id);
                return;
            };
            *self = rest;
        }
    }

    /// Replaces pane `old` with `new` in place, keeping the split layout intact.
    pub fn replace(&mut self, old: usize, new: usize) {
        match self {
            Tree::Pane(p) if *p == old => *p = new,
            Tree::Pane(_) => {}
            Tree::Split { first, second, .. } => {
                first.replace(old, new);
                second.replace(old, new);
            }
        }
    }

    /// Moves divider `n`, counted as `dividers` lists them, to `at` across its room.
    pub fn drag(&mut self, n: usize, room: Rect, line: f32, at: f32) {
        let Some(d) = self.dividers(room, line).get(n).copied() else {
            return;
        };
        let (start, end) = if d.across {
            (d.room[0], d.room[2])
        } else {
            (d.room[1], d.room[3])
        };
        self.set_ratio(
            n,
            &mut 0,
            ((at - start) / (end - start - line)).clamp(MIN_RATIO, 1.0 - MIN_RATIO),
        );
    }

    fn set_ratio(&mut self, n: usize, seen: &mut usize, to: f32) {
        if let Tree::Split {
            ratio, first, second, ..
        } = self
        {
            if *seen == n {
                *ratio = to;
            }
            *seen += 1;
            first.set_ratio(n, seen, to);
            second.set_ratio(n, seen, to);
        }
    }

    /// Moves the nearest divider around pane `id` that runs across `side`'s way, by `pixels` toward `side`, as Ghostty
    /// does. False if there is none.
    pub fn resize(&mut self, id: usize, side: Side, pixels: f32, room: Rect, line: f32) -> bool {
        let Some(&(_, pane)) = self.panes(room, line).iter().find(|(p, _)| *p == id) else {
            return false;
        };
        let across = matches!(side, Side::Left | Side::Right);
        let around = |r: Rect| r[0] <= pane[0] && r[1] <= pane[1] && pane[2] <= r[2] && pane[3] <= r[3];
        // Splits come before those inside them, so the last around the pane is the nearest.
        let Some((n, d)) = self
            .dividers(room, line)
            .into_iter()
            .enumerate()
            .rfind(|(_, d)| d.across == across && around(d.room))
        else {
            return false;
        };
        let step = match side {
            Side::Left | Side::Up => -pixels,
            Side::Right | Side::Down => pixels,
        };
        self.drag(n, room, line, if across { d.line[0] } else { d.line[1] } + step);
        true
    }

    /// Shares each split's room out by the panes on each side, as Ghostty does, so panes in a row are the same size.
    pub fn equalize(&mut self) {
        if let Tree::Split {
            across,
            ratio,
            first,
            second,
        } = self
        {
            first.equalize();
            second.equalize();
            let (a, b) = (first.weight(*across), second.weight(*across));
            *ratio = a / (a + b);
        }
    }

    /// How many panes are in a row this way.
    fn weight(&self, way: bool) -> f32 {
        match self {
            Tree::Pane(_) => 1.0,
            Tree::Split {
                across, first, second, ..
            } if *across == way => first.weight(way) + second.weight(way),
            Tree::Split { first, second, .. } => first.weight(way).max(second.weight(way)),
        }
    }
}

/// A split's two sides and the divider between them.
fn halves([l, t, r, b]: Rect, across: bool, ratio: f32, line: f32) -> (Rect, Rect, Rect) {
    if across {
        let x = (l + (r - l - line) * ratio).round();
        ([l, t, x, b], [x + line, t, r, b], [x, t, x + line, b])
    } else {
        let y = (t + (b - t - line) * ratio).round();
        ([l, t, r, y], [l, y + line, r, b], [l, y, r, y + line])
    }
}

/// The pane to go to from pane `from`, among `panes` as `Tree::panes` lists them. Previous and next go round; a side
/// finds the nearest pane that way that lies alongside `from`.
pub fn goto(panes: &[(usize, Rect)], from: usize, to: Goto) -> Option<usize> {
    let i = panes.iter().position(|(id, _)| *id == from)?;
    let n = panes.len();
    let side = match to {
        _ if n < 2 => return None,
        Goto::Previous => return Some(panes[(i + n - 1) % n].0),
        Goto::Next => return Some(panes[(i + 1) % n].0),
        Goto::Side(side) => side,
    };
    let f = panes[i].1;
    panes
        .iter()
        .filter_map(|&(id, r)| {
            let beside = r[1] < f[3] && f[1] < r[3];
            let above_below = r[0] < f[2] && f[0] < r[2];
            let (gap, alongside, offset) = match side {
                Side::Left => (f[0] - r[2], beside, (r[1] - f[1]).abs()),
                Side::Right => (r[0] - f[2], beside, (r[1] - f[1]).abs()),
                Side::Up => (f[1] - r[3], above_below, (r[0] - f[0]).abs()),
                Side::Down => (r[1] - f[3], above_below, (r[0] - f[0]).abs()),
            };
            (gap >= 0.0 && alongside).then_some((gap, offset, id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(.., id)| id)
}

/// The divider whose grab area, `grab` pixels wide around its line, holds (`x`, `y`); the innermost if two cross.
pub fn divider_at(dividers: &[Divider], x: f32, y: f32, grab: f32) -> Option<usize> {
    dividers.iter().rposition(|d| {
        let [l, t, r, b] = d.line;
        if d.across {
            (x - (l + r) / 2.0).abs() <= grab / 2.0 && (t..b).contains(&y)
        } else {
            (y - (t + b) / 2.0).abs() <= grab / 2.0 && (l..r).contains(&x)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Rect = [0.0, 32.0, 801.0, 633.0];

    /// Pane 0 on the left; 1 above 2 on the right.
    fn three() -> Tree {
        let mut tree = Tree::Pane(0);
        tree.split(0, Side::Right, 1);
        tree.split(1, Side::Down, 2);
        tree
    }

    #[test]
    fn splits_share_the_room_with_a_line_between() {
        assert_eq!(
            three().panes(ROOM, 1.0),
            [
                (0, [0.0, 32.0, 400.0, 633.0]),
                (1, [401.0, 32.0, 801.0, 332.0]),
                (2, [401.0, 333.0, 801.0, 633.0]),
            ]
        );
        let lines: Vec<Rect> = three().dividers(ROOM, 1.0).iter().map(|d| d.line).collect();
        assert_eq!(lines, [[400.0, 32.0, 401.0, 633.0], [401.0, 332.0, 801.0, 333.0]]);
        // A new pane on the left or above goes first.
        let mut tree = Tree::Pane(0);
        tree.split(0, Side::Up, 1);
        assert_eq!(tree.panes(ROOM, 1.0)[0].0, 1);
    }

    #[test]
    fn a_removed_pane_gives_its_room_to_the_other_side() {
        let mut tree = three();
        tree.remove(1);
        let mut two = Tree::Pane(0);
        two.split(0, Side::Right, 2);
        assert_eq!(tree, two);
        tree.remove(0);
        assert_eq!(tree, Tree::Pane(2));
    }

    #[test]
    fn dividers_drag_resize_and_equalize() {
        let mut tree = three();
        tree.drag(0, ROOM, 1.0, 200.0);
        assert_eq!(tree.panes(ROOM, 1.0)[0].1[2], 200.0);
        // Never past a tenth of the room.
        tree.drag(0, ROOM, 1.0, 5.0);
        assert_eq!(tree.panes(ROOM, 1.0)[0].1[2], 80.0);
        // From pane 2, right moves the vertical divider, up the one above it.
        assert!(tree.resize(2, Side::Right, 10.0, ROOM, 1.0));
        assert_eq!(tree.panes(ROOM, 1.0)[0].1[2], 90.0);
        assert!(tree.resize(2, Side::Up, 32.0, ROOM, 1.0));
        assert_eq!(tree.panes(ROOM, 1.0)[1].1[3], 300.0);
        // Pane 0 has nothing above or below it.
        assert!(!tree.resize(0, Side::Up, 10.0, ROOM, 1.0));
        // Three side by side end up a third each.
        let mut row = Tree::Pane(0);
        row.split(0, Side::Right, 1);
        row.split(1, Side::Right, 2);
        row.equalize();
        let widths: Vec<f32> = row
            .panes([0.0, 0.0, 302.0, 10.0], 1.0)
            .iter()
            .map(|(_, r)| r[2] - r[0])
            .collect();
        assert_eq!(widths, [100.0, 100.0, 100.0]);
    }

    #[test]
    fn focus_moves_to_the_pane_alongside() {
        let panes = three().panes(ROOM, 1.0);
        let go = |from, to| goto(&panes, from, to);
        assert_eq!(go(0, Goto::Side(Side::Right)), Some(1));
        assert_eq!(go(2, Goto::Side(Side::Left)), Some(0));
        assert_eq!(go(1, Goto::Side(Side::Down)), Some(2));
        assert_eq!(go(0, Goto::Side(Side::Left)), None);
        assert_eq!(go(0, Goto::Previous), Some(2));
        assert_eq!(go(2, Goto::Next), Some(0));
        assert_eq!(goto(&[(0, ROOM)], 0, Goto::Next), None);
    }

    #[test]
    fn dividers_are_grabbed_near_their_line() {
        let dividers = three().dividers(ROOM, 1.0);
        assert_eq!(divider_at(&dividers, 403.0, 100.0, 6.0), Some(0));
        assert_eq!(divider_at(&dividers, 405.0, 100.0, 6.0), None);
        assert_eq!(divider_at(&dividers, 600.0, 330.0, 6.0), Some(1));
        assert_eq!(widths(144), (2.0, 9.0));
    }

    #[test]
    fn replace_keeps_split_layout() {
        let mut tree = three();
        let before = tree.panes(ROOM, 1.0);
        tree.replace(1, 9);
        let after = tree.panes(ROOM, 1.0);
        assert_eq!(after.len(), before.len());
        assert_eq!(after[0], before[0]);
        assert_eq!(after[1], (9, before[1].1));
        assert_eq!(after[2], before[2]);
    }
}
