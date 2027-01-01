//! Where the quick terminal goes: `quick-terminal-position` and `quick-terminal-size`, as in Ghostty.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    Top,
    Bottom,
    Left,
    Right,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Percent(f32),
    /// In DIPs.
    Px(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quick {
    pub position: Position,
    /// Along its edge's axis (a centred one's width), then the other way; with no second, an edge's is the whole
    /// side and a centred one's is the first's share.
    pub size: (Size, Option<Size>),
    /// Hides when another window takes the keyboard.
    pub autohide: bool,
}

impl Default for Quick {
    fn default() -> Self {
        Self {
            position: Position::Top,
            size: (Size::Percent(40.0), None),
            autohide: true,
        }
    }
}

pub(crate) fn position(value: &str) -> Result<Position, &'static str> {
    Ok(match value {
        "top" => Position::Top,
        "bottom" => Position::Bottom,
        "left" => Position::Left,
        "right" => Position::Right,
        "center" => Position::Center,
        _ => return Err("expected `top`, `bottom`, `left`, `right` or `center`"),
    })
}

pub(crate) fn size(value: &str) -> Result<(Size, Option<Size>), &'static str> {
    let one = |s: &str| {
        let s = s.trim();
        match (s.strip_suffix('%'), s.strip_suffix("px")) {
            (Some(n), _) => n.parse().ok().filter(|n| (1.0..=100.0).contains(n)).map(Size::Percent),
            (_, Some(n)) => n.parse().ok().filter(|n| (1.0..=100_000.0).contains(n)).map(Size::Px),
            _ => None,
        }
        .ok_or("expected a size such as `40%` or `600px`, or two, such as `40%,60%`")
    };
    match value.split_once(',') {
        Some((a, b)) => Ok((one(a)?, Some(one(b)?))),
        None => Ok((one(value)?, None)),
    }
}

impl Quick {
    /// Its rectangle, `[left, top, right, bottom]`, in the work area `area`, with `scale` pixels to the DIP.
    pub fn rect(&self, area: [i32; 4], scale: f32) -> [i32; 4] {
        let (w, h) = (area[2] - area[0], area[3] - area[1]);
        let len = |s: Size, of: i32| {
            let n = match s {
                Size::Percent(p) => of as f32 * p / 100.0,
                Size::Px(n) => n * scale,
            };
            (n.round() as i32).clamp(1, of.max(1))
        };
        let (along, across) = match self.position {
            Position::Top | Position::Bottom => (h, w),
            _ => (w, h),
        };
        let first = len(self.size.0, along);
        let second = match (self.size.1, self.position) {
            (Some(s), _) => len(s, across),
            (None, Position::Center) => len(self.size.0, across),
            (None, _) => across,
        };
        let (x, y) = (area[0] + (w - second) / 2, area[1] + (h - second) / 2);
        match self.position {
            Position::Top => [x, area[1], x + second, area[1] + first],
            Position::Bottom => [x, area[3] - first, x + second, area[3]],
            Position::Left => [area[0], y, area[0] + first, y + second],
            Position::Right => [area[2] - first, y, area[2], y + second],
            Position::Center => {
                let (x, y) = (area[0] + (w - first) / 2, y);
                [x, y, x + first, y + second]
            }
        }
    }

    /// Where `rect` slides from and back to: just past its edge. A centred one doesn't move.
    pub fn away(&self, rect: [i32; 4]) -> [i32; 4] {
        let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
        let (dx, dy) = match self.position {
            Position::Top => (0, -h),
            Position::Bottom => (0, h),
            Position::Left => (-w, 0),
            Position::Right => (w, 0),
            Position::Center => (0, 0),
        };
        [rect[0] + dx, rect[1] + dy, rect[2] + dx, rect[3] + dy]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: [i32; 4] = [0, 0, 1920, 1040];

    #[test]
    fn the_default_is_the_top_40_percent() {
        let q = Quick::default();
        assert_eq!(q.rect(AREA, 1.0), [0, 0, 1920, 416]);
        assert_eq!(q.away(q.rect(AREA, 1.0)), [0, -416, 1920, 0]);
    }

    #[test]
    fn sizes_and_positions() {
        let q = |p, s| Quick {
            position: position(p).unwrap(),
            size: size(s).unwrap(),
            autohide: true,
        };
        assert_eq!(q("bottom", "300px").rect(AREA, 1.5), [0, 590, 1920, 1040]);
        assert_eq!(q("left", "25%,50%").rect(AREA, 1.0), [0, 260, 480, 780]);
        assert_eq!(
            q("right", "10%").rect([1920, 0, 3840, 1040], 1.0),
            [3648, 0, 3840, 1040]
        );
        assert_eq!(q("center", "50%").rect(AREA, 1.0), [480, 260, 1440, 780]);
        assert_eq!(q("center", "50%").away([1, 2, 3, 4]), [1, 2, 3, 4]);
        // Never larger than the screen.
        assert_eq!(q("top", "5000px").rect(AREA, 1.0), [0, 0, 1920, 1040]);
        assert!(size("0%").is_err() && size("40").is_err() && size("40%,").is_err() && position("up").is_err());
    }
}
