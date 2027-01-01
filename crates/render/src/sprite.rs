//! Box-drawing lines and block elements drawn as rectangles instead of font glyphs, so they fill the cell exactly and
//! join their neighbours. Rounded corners, diagonals and double lines are still the font's.

/// A filled part of a cell: x, y, width, height in pixels from the cell's top-left, and its coverage (1 is solid).
pub type Rect = ([f32; 4], f32);

/// The arms of U+2500–U+2503, U+250C–U+254B and U+2574–U+257F, four digits each for up, right, down and left:
/// 0 none, 1 light, 2 heavy.
const LINES: &str = "0101020210102020\
    0110021001200220001100120021002211001200210022001001100220012002\
    1110121021101120212022101220222010111012201110212021201210222022\
    0111011202110212012101220221022211011102120112022101210222012202\
    1111111212111212211111212121211222111122122122121222212222212222\
    000110000100001000022000020000200201102001022010";

/// The rectangles for `text` in a `width` × `height` cell with light lines `thickness` thick, or `None` if the font
/// should draw it.
pub fn rects(text: &str, (width, height): (f32, f32), thickness: f32) -> Option<Vec<Rect>> {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let c = c as u32;
    let stroke = |weight: u8| thickness * weight as f32;
    let rect = |x: f32, y: f32, w: f32, h: f32| ([x, y, w, h], 1.0);
    let line = match c {
        0x2500..=0x2503 => Some(c - 0x2500),
        0x250C..=0x254B => Some(c - 0x250C + 4),
        0x2574..=0x257F => Some(c - 0x2574 + 68),
        _ => None,
    };
    if let Some(i) = line {
        let arm = |k: usize| LINES.as_bytes()[4 * i as usize + k] - b'0';
        let (up, right, down, left) = (arm(0), arm(1), arm(2), arm(3));
        // Each stroke is centred on whole pixels; an arm reaches across the crossing stroke so corners close.
        let x_at = |s: f32| ((width - s) / 2.0).floor();
        let y_at = |s: f32| ((height - s) / 2.0).floor();
        let across = |a: u8, b: u8, own: u8| stroke(if a.max(b) > 0 { a.max(b) } else { own });
        let mut out = Vec::new();
        for (arm, first) in [(up, true), (down, false)] {
            if arm > 0 {
                let (s, h) = (stroke(arm), across(left, right, arm));
                let (top, bottom) = if first { (0.0, y_at(h) + h) } else { (y_at(h), height) };
                out.push(rect(x_at(s), top, s, bottom - top));
            }
        }
        for (arm, first) in [(left, true), (right, false)] {
            if arm > 0 {
                let (s, v) = (stroke(arm), across(up, down, arm));
                let (start, end) = if first { (0.0, x_at(v) + v) } else { (x_at(v), width) };
                out.push(rect(start, y_at(s), end - start, s));
            }
        }
        return Some(out);
    }
    let dashes = |count: f32, weight: u8, vertical: bool| {
        let s = stroke(weight);
        let length = if vertical { height } else { width };
        let segment = length / count;
        // A gap at each end too, so dashes stay evenly spaced from cell to cell.
        let gap = (segment / 3.0).round().max(1.0);
        (0..count as u32)
            .map(|i| {
                let start = (i as f32 * segment + gap / 2.0).round();
                let end = ((i + 1) as f32 * segment - gap / 2.0).round();
                if vertical {
                    rect(((width - s) / 2.0).floor(), start, s, end - start)
                } else {
                    rect(start, ((height - s) / 2.0).floor(), end - start, s)
                }
            })
            .collect()
    };
    let (half_w, half_h) = ((width / 2.0).round(), (height / 2.0).round());
    let eighths = |n: u32, of: f32| (of * n as f32 / 8.0).round();
    Some(match c {
        0x2504..=0x250B => {
            let i = c - 0x2504;
            dashes(if i < 4 { 3.0 } else { 4.0 }, 1 + (i % 2) as u8, i % 4 >= 2)
        }
        0x254C..=0x254F => {
            let i = c - 0x254C;
            dashes(2.0, 1 + (i % 2) as u8, i >= 2)
        }
        0x2580 => vec![rect(0.0, 0.0, width, half_h)],
        0x2581..=0x2588 => {
            // The rest of the cell after the matching upper part, so ▀ and ▄ tile exactly.
            let h = height - eighths(0x2588 - c, height);
            vec![rect(0.0, height - h, width, h)]
        }
        0x2589..=0x258F => vec![rect(0.0, 0.0, eighths(0x2590 - c, width), height)],
        0x2590 => vec![rect(half_w, 0.0, width - half_w, height)],
        0x2591..=0x2593 => vec![([0.0, 0.0, width, height], (c - 0x2590) as f32 / 4.0)],
        0x2594 => vec![rect(0.0, 0.0, width, eighths(1, height))],
        0x2595 => {
            let w = eighths(1, width);
            vec![rect(width - w, 0.0, w, height)]
        }
        0x2596..=0x259F => {
            // Upper left, upper right, lower left, lower right.
            const QUADRANTS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            let bits = QUADRANTS[(c - 0x2596) as usize];
            [
                (0.0, 0.0, half_w, half_h),
                (half_w, 0.0, width - half_w, half_h),
                (0.0, half_h, half_w, height - half_h),
                (half_w, half_h, width - half_w, height - half_h),
            ]
            .into_iter()
            .enumerate()
            .filter(|(i, _)| bits & 1 << i != 0)
            .map(|(_, (x, y, w, h))| rect(x, y, w, h))
            .collect()
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: (f32, f32) = (8.0, 17.0);

    fn draw(c: char) -> Vec<[f32; 4]> {
        let mut rects: Vec<_> = rects(&c.to_string(), CELL, 1.0)
            .unwrap()
            .into_iter()
            .map(|r| r.0)
            .collect();
        rects.sort_by(|a, b| a.partial_cmp(b).unwrap());
        rects.dedup();
        rects
    }

    #[test]
    fn table_covers_every_line_character() {
        assert_eq!(LINES.len(), 4 * 80);
        assert!(LINES.bytes().all(|d| (b'0'..=b'2').contains(&d)));
    }

    #[test]
    fn lines_span_the_cell_and_cross_at_the_centre() {
        assert_eq!(draw('─'), [[0.0, 8.0, 4.0, 1.0], [3.0, 8.0, 5.0, 1.0]]);
        assert_eq!(draw('│'), [[3.0, 0.0, 1.0, 9.0], [3.0, 8.0, 1.0, 9.0]]);
        assert_eq!(draw('┃'), [[3.0, 0.0, 2.0, 9.0], [3.0, 7.0, 2.0, 10.0]]);
        // A corner's arms overlap in the stroke where they meet.
        assert_eq!(draw('┌'), [[3.0, 8.0, 1.0, 9.0], [3.0, 8.0, 5.0, 1.0]]);
        assert_eq!(draw('┘'), [[0.0, 8.0, 4.0, 1.0], [3.0, 0.0, 1.0, 9.0]]);
    }

    #[test]
    fn arms_reach_across_a_heavier_crossing_stroke() {
        // Light down, heavy right: the light arm starts at the heavy stroke's top, row 7.
        assert_eq!(draw('┍'), [[3.0, 7.0, 1.0, 10.0], [3.0, 7.0, 5.0, 2.0]]);
        assert_eq!(draw('╴'), [[0.0, 8.0, 4.0, 1.0]]);
        assert_eq!(draw('╻'), [[3.0, 7.0, 2.0, 10.0]]);
    }

    #[test]
    fn dashes_are_evenly_spaced() {
        assert_eq!(draw('╌'), [[1.0, 8.0, 3.0, 1.0], [5.0, 8.0, 3.0, 1.0]]);
        assert_eq!(draw('┊').len(), 4);
        assert_eq!(draw('┅')[0][3], 2.0);
    }

    #[test]
    fn blocks_fill_their_part_of_the_cell() {
        assert_eq!(draw('█'), [[0.0, 0.0, 8.0, 17.0]]);
        assert_eq!(draw('▄'), [[0.0, 9.0, 8.0, 8.0]]);
        assert_eq!(draw('▀'), [[0.0, 0.0, 8.0, 9.0]]);
        assert_eq!(draw('▏'), [[0.0, 0.0, 1.0, 17.0]]);
        assert_eq!(draw('▐'), [[4.0, 0.0, 4.0, 17.0]]);
        assert_eq!(draw('▚'), [[0.0, 0.0, 4.0, 9.0], [4.0, 9.0, 4.0, 8.0]]);
        assert_eq!(rects("▒", CELL, 1.0), Some(vec![([0.0, 0.0, 8.0, 17.0], 0.5)]));
    }

    #[test]
    fn the_font_draws_everything_else() {
        for text in ["a", "╭", "═", "╱", "", "──"] {
            assert_eq!(rects(text, CELL, 1.0), None, "{text}");
        }
    }
}
