//! Background image placement (`background-image-fit` and `background-image-position`).

use kurrilo_config::{BackgroundImageFit, BackgroundImagePosition};

use crate::split::Rect;

/// Normalised `(x, y)` anchor in `0.0..=1.0` for `position`.
fn anchor(position: BackgroundImagePosition) -> (f64, f64) {
    match position {
        BackgroundImagePosition::TopLeft => (0.0, 0.0),
        BackgroundImagePosition::TopCenter => (0.5, 0.0),
        BackgroundImagePosition::TopRight => (1.0, 0.0),
        BackgroundImagePosition::CenterLeft => (0.0, 0.5),
        BackgroundImagePosition::Center => (0.5, 0.5),
        BackgroundImagePosition::CenterRight => (1.0, 0.5),
        BackgroundImagePosition::BottomLeft => (0.0, 1.0),
        BackgroundImagePosition::BottomCenter => (0.5, 1.0),
        BackgroundImagePosition::BottomRight => (1.0, 1.0),
    }
}

/// Computes the clipped destination rectangle (`[x, y, width, height]`) and source UV rectangle
/// (`[u0, v0, u1, v1]`) for an image of `image` pixels placed inside `pane` (`[left, top, right, bottom]`).
/// Returns `None` if either the image or the pane has zero area.
pub fn placement(
    image: (u32, u32),
    pane: Rect,
    fit: BackgroundImageFit,
    position: BackgroundImagePosition,
) -> Option<([f32; 4], [f32; 4])> {
    let (iw, ih) = (f64::from(image.0), f64::from(image.1));
    let [l, t, r, b] = pane.map(f64::from);
    let (pw, ph) = (r - l, b - t);
    if iw <= 0.0 || ih <= 0.0 || pw <= 0.0 || ph <= 0.0 {
        return None;
    }
    let (dw, dh) = match fit {
        BackgroundImageFit::Stretch => (pw, ph),
        BackgroundImageFit::Contain => {
            let s = (pw / iw).min(ph / ih);
            (iw * s, ih * s)
        }
        BackgroundImageFit::Cover => {
            let s = (pw / iw).max(ph / ih);
            (iw * s, ih * s)
        }
        BackgroundImageFit::None => (iw, ih),
    };
    let (ax, ay) = anchor(position);
    let x0 = l + (pw - dw) * ax;
    let y0 = t + (ph - dh) * ay;
    let (cx0, cy0, cx1, cy1) = (x0.max(l), y0.max(t), (x0 + dw).min(r), (y0 + dh).min(b));
    if cx0 >= cx1 || cy0 >= cy1 {
        return None;
    }
    let u = |x: f64| ((x - x0) / dw).clamp(0.0, 1.0) as f32;
    let v = |y: f64| ((y - y0) / dh).clamp(0.0, 1.0) as f32;
    Some((
        [cx0 as f32, cy0 as f32, (cx1 - cx0) as f32, (cy1 - cy0) as f32],
        [u(cx0), v(cy0), u(cx1), v(cy1)],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: [f32; 4], b: [f32; 4]) {
        for (x, y) in a.into_iter().zip(b) {
            assert!((x - y).abs() < 1e-4, "expected {b:?}, got {a:?}");
        }
    }

    #[test]
    fn stretch_fills_pane() {
        let (dst, uv) = placement(
            (400, 200),
            [10.0, 20.0, 310.0, 420.0],
            BackgroundImageFit::Stretch,
            BackgroundImagePosition::Center,
        )
        .unwrap();
        approx(dst, [10.0, 20.0, 300.0, 400.0]);
        approx(uv, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn contain_letterboxes_and_anchors() {
        // 200x100 image inside 100x100 pane -> scaled to 100x50.
        let (dst, uv) = placement(
            (200, 100),
            [0.0, 0.0, 100.0, 100.0],
            BackgroundImageFit::Contain,
            BackgroundImagePosition::Center,
        )
        .unwrap();
        approx(dst, [0.0, 25.0, 100.0, 50.0]);
        approx(uv, [0.0, 0.0, 1.0, 1.0]);

        let (dst, _) = placement(
            (200, 100),
            [0.0, 0.0, 100.0, 100.0],
            BackgroundImageFit::Contain,
            BackgroundImagePosition::BottomRight,
        )
        .unwrap();
        approx(dst, [0.0, 50.0, 100.0, 50.0]);

        let (dst, _) = placement(
            (100, 200),
            [10.0, 20.0, 110.0, 120.0],
            BackgroundImageFit::Contain,
            BackgroundImagePosition::TopLeft,
        )
        .unwrap();
        approx(dst, [10.0, 20.0, 50.0, 100.0]);
    }

    #[test]
    fn cover_crops_and_anchors() {
        // 200x100 image inside 100x100 pane -> scaled to 200x100, cropped horizontally.
        let (dst, uv) = placement(
            (200, 100),
            [0.0, 0.0, 100.0, 100.0],
            BackgroundImageFit::Cover,
            BackgroundImagePosition::Center,
        )
        .unwrap();
        approx(dst, [0.0, 0.0, 100.0, 100.0]);
        approx(uv, [0.25, 0.0, 0.75, 1.0]);

        let (dst, uv) = placement(
            (200, 100),
            [0.0, 0.0, 100.0, 100.0],
            BackgroundImageFit::Cover,
            BackgroundImagePosition::CenterLeft,
        )
        .unwrap();
        approx(dst, [0.0, 0.0, 100.0, 100.0]);
        approx(uv, [0.0, 0.0, 0.5, 1.0]);

        let (dst, uv) = placement(
            (200, 100),
            [0.0, 0.0, 100.0, 100.0],
            BackgroundImageFit::Cover,
            BackgroundImagePosition::CenterRight,
        )
        .unwrap();
        approx(dst, [0.0, 0.0, 100.0, 100.0]);
        approx(uv, [0.5, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn none_uses_native_size_and_clips_large_images() {
        // Smaller than pane: centered at native 40x20.
        let (dst, uv) = placement(
            (40, 20),
            [0.0, 0.0, 100.0, 100.0],
            BackgroundImageFit::None,
            BackgroundImagePosition::Center,
        )
        .unwrap();
        approx(dst, [30.0, 40.0, 40.0, 20.0]);
        approx(uv, [0.0, 0.0, 1.0, 1.0]);

        // Larger than pane: anchored top-left, clipped to 100x100.
        let (dst, uv) = placement(
            (200, 400),
            [0.0, 0.0, 100.0, 100.0],
            BackgroundImageFit::None,
            BackgroundImagePosition::TopLeft,
        )
        .unwrap();
        approx(dst, [0.0, 0.0, 100.0, 100.0]);
        approx(uv, [0.0, 0.0, 0.5, 0.25]);
    }

    #[test]
    fn zero_dimensions_return_none() {
        assert!(
            placement(
                (0, 100),
                [0.0, 0.0, 100.0, 100.0],
                BackgroundImageFit::Cover,
                BackgroundImagePosition::Center
            )
            .is_none()
        );
        assert!(
            placement(
                (100, 100),
                [10.0, 10.0, 10.0, 50.0],
                BackgroundImageFit::Cover,
                BackgroundImagePosition::Center
            )
            .is_none()
        );
    }
}
