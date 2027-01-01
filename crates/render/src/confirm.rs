//! The confirmation box opened by a drop on another computer's pane: the files, where they go, Cancel
//! and Copy. Its layout is shared by the renderer, which draws it, and the window, which hit-tests it.

/// In DIPs.
const WIDTH: f32 = 480.0;
const BELOW_TITLEBAR: f32 = 40.0;
const PAD: f32 = 20.0;
const TITLE: f32 = 24.0;
const ROW: f32 = 20.0;
const GAP: f32 = 10.0;
const LABEL: f32 = 18.0;
const INSET: f32 = 8.0;
const BUTTON: (f32, f32) = (96.0, 44.0);
/// The most files listed; the rest are counted.
pub const FILES: usize = 5;

/// Where the drop destination came from, shown as the one-line note under "To".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Shell,
    Home,
    Herdr,
    Tmux,
    HerdrFallback { home: bool },
    TmuxFallback { home: bool },
}

impl Source {
    pub fn note(self) -> &'static str {
        match self {
            Self::Shell => "The shell reported this folder. A file of the same name there is replaced.",
            Self::Home => "Home folder, as the shell didn't say. A file of the same name is replaced.",
            Self::Herdr => "herdr reported this pane's folder. A file of the same name is replaced.",
            Self::Tmux => "tmux reported this pane's folder. A file of the same name is replaced.",
            Self::HerdrFallback { home: true } => {
                "Home folder (herdr pane not found). A file of the same name is replaced."
            }
            Self::HerdrFallback { home: false } => {
                "Outer folder (herdr pane not found). A file of the same name is replaced."
            }
            Self::TmuxFallback { home: true } => {
                "Home folder (tmux pane not found). A file of the same name is replaced."
            }
            Self::TmuxFallback { home: false } => {
                "Outer folder (tmux pane not found). A file of the same name is replaced."
            }
        }
    }
}

/// What the box shows: the destination as sftp gets it, and each file's name and size.
pub struct View<'a> {
    pub host: &'a str,
    pub destination: &'a str,
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
    pub error: Option<&'a str>,
    pub files: &'a [(String, String)],
    pub source: Source,
}

/// Keeps both the prefix and domain suffix of a long host visible so an attacker can't hide the real domain past the
/// dialog's right edge.
pub fn shown_host(host: &str, max_chars: usize) -> String {
    let chars: Vec<char> = host.chars().collect();
    if chars.len() <= max_chars || max_chars < 5 {
        return host.to_string();
    }
    let tail = (max_chars - 1) * 2 / 3;
    let head = max_chars - 1 - tail;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

impl View<'_> {
    pub fn title(&self) -> String {
        let host = shown_host(self.host, 36);
        match self.files.len() {
            1 => {
                let file = kurrilo_vt::plain(&self.files[0].0, 24);
                format!("Copy {file} to {host}?")
            }
            n => format!("Copy {n} files to {host}?"),
        }
    }

    /// The listed files, then "and N more" when there are others.
    pub fn rows(&self) -> usize {
        self.files.len().min(FILES) + usize::from(self.files.len() > FILES)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Field,
    Cancel,
    Copy,
}

/// The box's place in pixels at one DPI, window size and terminal cell size, with the destination broken into lines
/// by `wrap`, given the width they have.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub pad: f32,
    pub title: f32,
    pub row: f32,
    pub gap: f32,
    pub label: f32,
    pub inset: f32,
    pub button: (f32, f32),
    pub cell: (f32, f32),
    rows: usize,
    /// The destination's lines, broken by character where the renderer measured, so a space at a break stays in
    /// view; never cut short.
    pub destination: Vec<String>,
    /// The whole box is in the window: only then can it copy.
    pub visible: bool,
}

impl Layout {
    pub fn new(
        dpi: u32,
        (window, height): (f32, f32),
        titlebar: f32,
        cell: (f32, f32),
        view: &View,
        wrap: impl FnOnce(&str, f32) -> Vec<String>,
    ) -> Self {
        let scale = dpi as f32 / 96.0;
        let px = |dips: f32| (dips * scale).round();
        let (pad, inset) = (px(PAD), px(INSET));
        let width = px(WIDTH).min(window - 2.0 * px(16.0)).max(0.0);
        let mut layout = Self {
            left: ((window - width) / 2.0).round(),
            top: titlebar + px(BELOW_TITLEBAR),
            width,
            pad,
            title: px(TITLE),
            row: px(ROW),
            gap: px(GAP),
            label: px(LABEL),
            inset,
            button: (px(BUTTON.0), px(BUTTON.1)),
            cell,
            rows: view.rows(),
            destination: wrap(view.destination, (width - 2.0 * pad - 2.0 * inset).max(1.0)),
            visible: false,
        };
        layout.visible = layout.bottom() <= height;
        layout
    }

    /// The top of the files' rows.
    pub fn files_top(&self) -> f32 {
        self.top + self.pad + self.title + self.gap
    }

    /// The "To" label's top, then the destination's box.
    pub fn label_top(&self) -> f32 {
        self.files_top() + self.rows as f32 * self.row + self.gap
    }

    pub fn destination_rect(&self) -> [f32; 4] {
        let top = self.label_top() + self.label;
        let height = self.destination.len().max(1) as f32 * self.cell.1 + 2.0 * self.inset;
        [
            self.left + self.pad,
            top,
            self.left + self.width - self.pad,
            top + height,
        ]
    }

    /// Byte ranges of each wrapped destination line in `view.destination`.
    pub fn dest_ranges(&self) -> Vec<std::ops::Range<usize>> {
        let mut at = 0;
        let mut out: Vec<std::ops::Range<usize>> = self
            .destination
            .iter()
            .map(|line| {
                let start = at;
                at += line.len();
                start..at
            })
            .collect();
        if out.is_empty() {
            out.push(0..0);
        }
        out
    }

    /// The note under the destination.
    pub fn note_top(&self) -> f32 {
        self.destination_rect()[3] + self.gap
    }

    pub fn button(&self, part: Part) -> [f32; 4] {
        let (w, h) = self.button;
        let right = self.left + self.width - self.pad - if part == Part::Cancel { w + self.gap } else { 0.0 };
        let top = self.note_top() + 2.0 * self.label;
        [right - w, top, right, top + h]
    }

    pub fn bottom(&self) -> f32 {
        self.button(Part::Copy)[3] + self.pad
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.left..self.left + self.width).contains(&x) && (self.top..self.bottom()).contains(&y)
    }

    pub fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        let [fl, ft, fr, fb] = self.destination_rect();
        if (fl..fr).contains(&x) && (ft..fb).contains(&y) {
            return Some(Part::Field);
        }
        [Part::Cancel, Part::Copy].into_iter().find(|&part| {
            let [l, t, r, b] = self.button(part);
            (l..r).contains(&x) && (t..b).contains(&y)
        })
    }
}

/// Buttons on the remote folder drag-out `.zip` preflight dialog (Windows 11 order: primary left, Cancel right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderZipButton {
    Zip,
    Unpacked,
    Cancel,
}

impl FolderZipButton {
    pub const ALL: [Self; 3] = [Self::Zip, Self::Unpacked, Self::Cancel];

    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "Download as .zip",
            Self::Unpacked => "Download unpacked",
            Self::Cancel => "Cancel",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Zip => Self::Unpacked,
            Self::Unpacked => Self::Cancel,
            Self::Cancel => Self::Zip,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Zip => Self::Cancel,
            Self::Unpacked => Self::Zip,
            Self::Cancel => Self::Unpacked,
        }
    }
}

/// What the custom remote folder `.zip` preflight dialog shows.
#[derive(Clone, Copy, Debug)]
pub struct FolderZipView<'a> {
    pub host: &'a str,
    pub folder: &'a str,
    pub size: &'a str,
    pub files: usize,
    pub focused: FolderZipButton,
    pub hovered: Option<FolderZipButton>,
}

impl FolderZipView<'_> {
    pub fn title(&self) -> String {
        format!("Copy folder from {}?", shown_host(self.host, 36))
    }

    pub fn folder_display(&self) -> String {
        shown_host(&kurrilo_vt::plain(self.folder, 128), 48)
    }

    pub fn stats(&self) -> String {
        let noun = if self.files == 1 { "file" } else { "files" };
        format!("{} · {} {noun}", self.size, self.files)
    }
}

/// Geometry of the custom remote folder `.zip` dialog in pixels at one DPI and window size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FolderZipLayout {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub pad: f32,
    pub dip: f32,
    pub title_h: f32,
    pub folder_h: f32,
    pub stats_h: f32,
    pub note_h: f32,
    pub gap: f32,
    pub btn_h: f32,
}

impl FolderZipLayout {
    pub fn new(dpi: u32, window: (f32, f32), titlebar: f32) -> Self {
        let dip = dpi as f32 / 96.0;
        let pad = (20.0 * dip).round();
        let gap = (12.0 * dip).round();
        let title_h = (26.0 * dip).round();
        let folder_h = (22.0 * dip).round();
        let stats_h = (20.0 * dip).round();
        let note_h = (22.0 * dip).round();
        let btn_h = (44.0 * dip).round();
        let width = (500.0 * dip).min((window.0 - 32.0 * dip).max(320.0 * dip)).round();
        // pad + title + 12 + folder + 2 + stats + 16 + note + 20 + btn_h + pad
        let height = (pad
            + title_h
            + gap
            + folder_h
            + (2.0 * dip).round()
            + stats_h
            + (16.0 * dip).round()
            + note_h
            + (20.0 * dip).round()
            + btn_h
            + pad)
            .round();
        let left = ((window.0 - width) / 2.0).max(0.0).round();
        let avail_top = titlebar;
        let top = (avail_top + ((window.1 - avail_top - height) / 2.0).max(16.0 * dip)).round();
        Self {
            left,
            top,
            width,
            height,
            pad,
            dip,
            title_h,
            folder_h,
            stats_h,
            note_h,
            gap,
            btn_h,
        }
    }

    /// Card-sized layout anchored at `(0, 0)` for a standalone popup window.
    pub fn popup(dpi: u32) -> Self {
        let dip = dpi as f32 / 96.0;
        let mut l = Self::new(dpi, (540.0 * dip, 400.0 * dip), 0.0);
        l.left = 0.0;
        l.top = 0.0;
        l
    }

    pub fn card(&self) -> [f32; 4] {
        [self.left, self.top, self.left + self.width, self.top + self.height]
    }

    pub fn title_rect(&self) -> [f32; 4] {
        let t = self.top + self.pad;
        [
            self.left + self.pad,
            t,
            self.left + self.width - self.pad,
            t + self.title_h,
        ]
    }

    pub fn folder_rect(&self) -> [f32; 4] {
        let t = self.title_rect()[3] + self.gap;
        [
            self.left + self.pad,
            t,
            self.left + self.width - self.pad,
            t + self.folder_h,
        ]
    }

    pub fn stats_rect(&self) -> [f32; 4] {
        let t = self.folder_rect()[3] + (2.0 * self.dip).round();
        [
            self.left + self.pad,
            t,
            self.left + self.width - self.pad,
            t + self.stats_h,
        ]
    }

    pub fn note_rect(&self) -> [f32; 4] {
        let t = self.stats_rect()[3] + (16.0 * self.dip).round();
        [
            self.left + self.pad,
            t,
            self.left + self.width - self.pad,
            t + self.note_h,
        ]
    }

    pub fn button(&self, which: FolderZipButton) -> [f32; 4] {
        let inner = self.width - 2.0 * self.pad;
        let gap = self.gap;
        let usable = (inner - 2.0 * gap).max(132.0 * self.dip);
        // Proportions: Zip 37%, Unpacked 40%, Cancel 23% (all >= 88 DIP at 500 DIP card width).
        let w_zip = (usable * 0.37).round();
        let w_unpacked = (usable * 0.40).round();
        let w_cancel = (usable - w_zip - w_unpacked).max((44.0 * self.dip).round());
        let b = self.top + self.height - self.pad;
        let t = b - self.btn_h;
        let x0 = self.left + self.pad;
        match which {
            FolderZipButton::Zip => [x0, t, x0 + w_zip, b],
            FolderZipButton::Unpacked => [x0 + w_zip + gap, t, x0 + w_zip + gap + w_unpacked, b],
            FolderZipButton::Cancel => {
                let l = x0 + w_zip + gap + w_unpacked + gap;
                [l, t, l + w_cancel, b]
            }
        }
    }

    pub fn button_at(&self, x: f32, y: f32) -> Option<FolderZipButton> {
        FolderZipButton::ALL.into_iter().find(|&b| {
            let [l, t, r, bot] = self.button(b);
            (l..r).contains(&x) && (t..bot).contains(&y)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(n: usize) -> Vec<(String, String)> {
        (0..n).map(|i| (format!("f{i}"), "1 KB".into())).collect()
    }

    #[test]
    fn the_title_names_one_file_or_counts_them() {
        let one = files(1);
        let view = View {
            host: "remote",
            destination: "/n/",
            caret: None,
            selection: None,
            error: None,
            files: &one,
            source: Source::Shell,
        };
        assert_eq!(view.title(), "Copy f0 to remote?");
        let seven = files(7);
        let view = View { files: &seven, ..view };
        assert_eq!(
            (view.title().as_str(), view.rows()),
            ("Copy 7 files to remote?", FILES + 1)
        );
    }

    /// Lines as a monospace renderer at 8 px a cell would break them.
    fn by_cells(text: &str, width: f32) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        chars
            .chunks((width / 8.0) as usize)
            .map(|c| c.iter().collect())
            .collect()
    }

    #[test]
    fn the_destination_is_shown_whole_and_copy_needs_it_all_in_view() {
        let two = files(2);
        let view = View {
            host: "h",
            destination: &format!("/{}/", "x".repeat(200)),
            caret: None,
            selection: None,
            error: None,
            files: &two,
            source: Source::Shell,
        };
        let layout = Layout::new(96, (1000.0, 800.0), 32.0, (8.0, 17.0), &view, by_cells);
        assert_eq!(layout.destination.concat(), view.destination);
        assert_eq!(layout.destination.len(), 4, "424 px for the text: 53 a line");
        assert!(layout.visible);
        let short = Layout::new(96, (1000.0, layout.bottom() - 1.0), 32.0, (8.0, 17.0), &view, by_cells);
        assert!(!short.visible);
    }

    #[test]
    fn the_buttons_sit_bottom_right_and_hit_test() {
        let two = files(2);
        let view = View {
            host: "h",
            destination: "/n/",
            caret: None,
            selection: None,
            error: None,
            files: &two,
            source: Source::Shell,
        };
        let layout = Layout::new(96, (1000.0, 800.0), 32.0, (8.0, 17.0), &view, by_cells);
        let [fl, ft, ..] = layout.destination_rect();
        assert_eq!(layout.part_at(fl + 4.0, ft + 4.0), Some(Part::Field));
        let [l, t, r, b] = layout.button(Part::Copy);
        assert_eq!((r, b - t, r - l), (740.0 - 20.0, 44.0, 96.0));
        assert_eq!(layout.part_at(l + 1.0, t + 1.0), Some(Part::Copy));
        let [cl, ct, ..] = layout.button(Part::Cancel);
        assert_eq!(layout.part_at(cl + 1.0, ct + 1.0), Some(Part::Cancel));
        assert_eq!(layout.part_at(l - 2.0, t + 1.0), None);
        assert!(layout.contains(r - 1.0, b + 19.0) && !layout.contains(r - 1.0, b + 21.0));
    }

    #[test]
    fn source_notes_fit_the_box() {
        for source in [
            Source::Shell,
            Source::Home,
            Source::Herdr,
            Source::Tmux,
            Source::HerdrFallback { home: true },
            Source::HerdrFallback { home: false },
            Source::TmuxFallback { home: true },
            Source::TmuxFallback { home: false },
        ] {
            let note = source.note();
            assert!(!note.is_empty() && note.len() <= 74, "{source:?}: {} chars", note.len());
        }
    }

    #[test]
    fn shown_host_keeps_domain_suffix_visible() {
        let host = "prod-db-primary-eu-west-very-long-prefix-01.attacker.example";
        let shown = shown_host(host, 36);
        assert!(shown.chars().count() <= 36);
        assert!(shown.ends_with(".attacker.example"), "got {shown}");
        assert_eq!(shown_host("server", 36), "server");
    }

    #[test]
    fn folder_zip_layout_buttons_are_44px_ordered_and_hit_test() {
        let layout = FolderZipLayout::new(96, (1000.0, 700.0), 32.0);
        let zip = layout.button(FolderZipButton::Zip);
        let unp = layout.button(FolderZipButton::Unpacked);
        let can = layout.button(FolderZipButton::Cancel);
        let card = layout.card();

        for (name, r) in [("zip", zip), ("unpacked", unp), ("cancel", can)] {
            assert!(r[3] - r[1] >= 44.0, "{name} height < 44px: {}", r[3] - r[1]);
            assert!(r[2] - r[0] >= 44.0, "{name} width < 44px: {}", r[2] - r[0]);
            assert!(r[0] >= card[0] && r[2] <= card[2], "{name} outside card horizontally");
            assert!(r[1] >= card[1] && r[3] <= card[3], "{name} outside card vertically");
        }
        // Native Windows 11 order: primary left, secondary middle, Cancel right, non-overlapping.
        assert!(zip[2] < unp[0], "Zip must be left of Unpacked");
        assert!(unp[2] < can[0], "Unpacked must be left of Cancel");
        assert_eq!(layout.button_at(zip[0] + 5.0, zip[1] + 5.0), Some(FolderZipButton::Zip));
        assert_eq!(
            layout.button_at(unp[0] + 5.0, unp[1] + 5.0),
            Some(FolderZipButton::Unpacked)
        );
        assert_eq!(
            layout.button_at(can[0] + 5.0, can[1] + 5.0),
            Some(FolderZipButton::Cancel)
        );
        assert_eq!(layout.button_at(card[0] + 2.0, card[1] + 2.0), None);
    }
}
