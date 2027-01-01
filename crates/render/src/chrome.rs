//! The titlebar: a bar in the terminal's background with Windows' minimise, maximise and close buttons on the
//! right. Its layout is shared by the renderer, which draws it, and the window, which hit-tests it.

/// Windows' own caption sizes, in DIPs.
const HEIGHT: f32 = 32.0;
const BUTTON_WIDTH: f32 = 46.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimise,
    Maximise,
    Close,
}

pub const BUTTONS: [Button; 3] = [Button::Minimise, Button::Maximise, Button::Close];

/// What lies under a point in the client area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Client,
    Caption,
    Top,
    TopLeft,
    TopRight,
    Button(Button),
}

/// The titlebar's state as the window last saw it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chrome {
    pub hovered: Option<Button>,
    pub pressed: Option<Button>,
    pub maximised: bool,
    /// The tab under the mouse, the tab whose entry on the activity line is, and the one shown.
    pub tab: Option<usize>,
    pub lit: Option<usize>,
    /// The profile menu is open.
    pub menu: bool,
    pub active: usize,
}

/// The titlebar's size in pixels at one DPI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Titlebar {
    pub height: f32,
    pub button_width: f32,
}

impl Titlebar {
    pub fn new(dpi: u32) -> Self {
        let scale = dpi as f32 / 96.0;
        Self {
            height: (HEIGHT * scale).round(),
            button_width: (BUTTON_WIDTH * scale).round(),
        }
    }

    /// The left edge of `button` in a client area `width` pixels wide.
    pub fn button_left(&self, width: f32, button: Button) -> f32 {
        width - self.button_width * (3 - button as u8) as f32
    }

    /// What is under client point (`x`, `y`). The top `resize` pixels resize the window, as on Windows' own frame,
    /// with the corners `resize` wide; pass 0 when it is maximised. Over the buttons only the top pixel row resizes,
    /// so the whole of each button can be clicked. The tab strip, up to `tabs`, is the window's to handle.
    pub fn hit(&self, x: f32, y: f32, width: f32, resize: f32, tabs: f32) -> Part {
        let button = BUTTONS
            .into_iter()
            .rev()
            .find(|&b| x >= self.button_left(width, b))
            .filter(|_| y < self.height);
        if y < resize && (button.is_none() || y < 1.0) {
            return if x < resize {
                Part::TopLeft
            } else if x >= width - resize {
                Part::TopRight
            } else {
                Part::Top
            };
        }
        if y >= self.height || x < tabs {
            return Part::Client;
        }
        button.map_or(Part::Caption, Part::Button)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_scales_with_dpi() {
        assert_eq!(
            Titlebar::new(96),
            Titlebar {
                height: 32.0,
                button_width: 46.0
            }
        );
        assert_eq!(
            Titlebar::new(144),
            Titlebar {
                height: 48.0,
                button_width: 69.0
            }
        );
    }

    #[test]
    fn hit_finds_buttons_caption_and_edges() {
        let bar = Titlebar::new(96);
        // 8 pixels is Windows' frame at 96 DPI.
        let hit = |x, y| bar.hit(x, y, 800.0, 8.0, 0.0);
        assert_eq!(hit(799.0, 16.0), Part::Button(Button::Close));
        assert_eq!(hit(800.0 - 46.0, 16.0), Part::Button(Button::Close));
        assert_eq!(hit(800.0 - 47.0, 16.0), Part::Button(Button::Maximise));
        assert_eq!(hit(800.0 - 93.0, 16.0), Part::Button(Button::Minimise));
        assert_eq!(hit(800.0 - 139.0, 16.0), Part::Caption);
        assert_eq!(hit(400.0, 31.0), Part::Caption);
        assert_eq!(hit(400.0, 32.0), Part::Client);
        assert_eq!(hit(400.0, 2.0), Part::Top);
        assert_eq!(hit(2.0, 2.0), Part::TopLeft);
        assert_eq!(hit(797.0, 0.0), Part::TopRight);
        assert_eq!(hit(797.0, 2.0), Part::Button(Button::Close));
        assert_eq!(hit(800.0 - 93.0, 1.0), Part::Button(Button::Minimise));
        // Tabs are the window's, below the resize band.
        assert_eq!(bar.hit(100.0, 16.0, 800.0, 8.0, 432.0), Part::Client);
        assert_eq!(bar.hit(100.0, 2.0, 800.0, 8.0, 432.0), Part::Top);
        assert_eq!(bar.hit(500.0, 16.0, 800.0, 8.0, 432.0), Part::Caption);
    }

    #[test]
    fn maximised_has_no_resize_band() {
        let bar = Titlebar::new(96);
        assert_eq!(bar.hit(799.0, 0.0, 800.0, 0.0, 0.0), Part::Button(Button::Close));
        assert_eq!(bar.hit(400.0, 0.0, 800.0, 0.0, 0.0), Part::Caption);
    }
}
