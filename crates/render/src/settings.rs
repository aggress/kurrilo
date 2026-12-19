//! The settings window: the files and their
//! pages down the side under a search field, and the chosen page as the lines of its file. Lines the file holds are
//! bright, with a mark at their left; the defaults it doesn't hold are dim and commented out; comments say what each
//! is. Only a line's value can be clicked: it opens an editor for its kind beside it, whose footer says how to keep
//! or put back the change and, for a line the file holds, offers to remove it. Shared by the renderer, which draws
//! it, and the window, which hit-tests it.

use std::ops::Range;

use kurrilo_config::line::Item as Part;
use kurrilo_config::settings::{Change, Control, Group, Nav, Page, Row};

use crate::chrome::Chrome;
use crate::field;

/// In DIPs.
const NAV: f32 = 264.0;
const FIELD_SIDE: f32 = 12.0;
const FIELD_TOP: f32 = 12.0;
const FIELD: f32 = 44.0;
const HEADING: f32 = 28.0;
const ENTRY: f32 = 44.0;
/// The side list's pinned 1-line foot: compact legend and kurrilo's version.
const FOOTER: f32 = 40.0;
const PAD_X: f32 = 28.0;
const PAD_Y: f32 = 18.0;
/// The page's name.
const HEADER: f32 = 38.0;
const LINE: f32 = 24.0;
/// A held line's mark and the space after it.
const GUTTER: f32 = 14.0;
/// The scrollbar: its track's width and inset, and its thumb's width at rest and under the mouse.
const BAR: f32 = 16.0;
const THUMB: f32 = 6.0;
const THUMB_WIDE: f32 = 10.0;
/// An editor: its padding, its field, wrapped line height, error band, an option, a feature and its footer.
const POP_PAD: f32 = 14.0;
const POP_FIELD: f32 = 44.0;
const FIELD_LINE: f32 = 22.0;
const FIELD_PAD: f32 = 10.0;
/// Most wrapped lines shown in the text field before it scrolls vertically.
pub const MAX_FIELD_LINES: usize = 5;
const FIELD_ERROR: f32 = 28.0;
const ITEM: f32 = 28.0;
const THEME_ITEM: f32 = 44.0;
/// Most theme rows shown at once in the theme picker before scrolling.
pub const MAX_THEME_ROWS: usize = 6;
const FEATURE: f32 = 42.0;
const POP_FOOTER: f32 = 44.0;
/// The line's builder: the space between its parts, the label over each, a part's box and its chips.
const PARTS_GAP: f32 = 10.0;
const PART_LABEL: f32 = 19.0;
const BOX_PAD: f32 = 6.0;
const CHIP: f32 = 26.0;

/// What the sidebar delete/reset action on a user profile's page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileAction {
    Delete,
    ResetWsl,
}

/// The two buttons in the delete/reset profile modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteButton {
    Cancel,
    Confirm,
}

/// Live status / error feedback for a profile's `command` setting (shown inline directly under `command`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandStatus {
    Testing,
    Ok(String),
    Error { headline: String, detail: String },
}

/// What the delete/reset profile modal shows.
#[derive(Clone, Copy)]
pub struct DeleteConfirm<'a> {
    pub name: &'a str,
    /// Relative path shown in the inset monospace box, e.g. `profiles\plum`.
    pub file: &'a str,
    pub action: ProfileAction,
    /// True when deleting the active `default-profile`.
    pub is_default: bool,
    pub focused: DeleteButton,
}

impl DeleteConfirm<'_> {
    pub fn title(&self) -> String {
        match self.action {
            ProfileAction::Delete => format!("Delete profile “{}”?", self.name),
            ProfileAction::ResetWsl => format!("Reset “{}” to WSL defaults?", self.name),
        }
    }

    pub fn body(&self) -> String {
        match self.action {
            ProfileAction::Delete => format!(
                "Permanently deletes this file — Ctrl+Z cannot undo this. Open tabs using {} keep running.",
                self.name
            ),
            ProfileAction::ResetWsl => format!(
                "Deletes this file and returns {} to its auto-detected WSL defaults. Open tabs keep running.",
                self.name
            ),
        }
    }

    pub fn warning(&self) -> Option<String> {
        self.is_default.then(|| match self.action {
            ProfileAction::Delete => format!(
                "{} is your default profile. Deleting it resets new tabs to Defaults.",
                self.name
            ),
            ProfileAction::ResetWsl => format!(
                "{} is your default profile. Resetting it resets new tabs to Defaults.",
                self.name
            ),
        })
    }

    pub fn confirm_label(&self) -> &'static str {
        match self.action {
            ProfileAction::Delete => "Delete profile",
            ProfileAction::ResetWsl => "Reset defaults",
        }
    }
}

/// Measured rects for the delete/reset profile modal, shared by drawing and hit-testing.
#[derive(Clone, Debug, PartialEq)]
pub struct DeleteModal {
    pub rect: [f32; 4],
    pub title: [f32; 4],
    pub body: [f32; 4],
    pub path_box: [f32; 4],
    pub warn: Option<[f32; 4]>,
    pub cancel: [f32; 4],
    pub confirm: [f32; 4],
    pub title_lines: Vec<Range<usize>>,
    pub body_lines: Vec<Range<usize>>,
    pub path_lines: Vec<Range<usize>>,
    pub warn_lines: Vec<Range<usize>>,
}

impl DeleteModal {
    pub fn at(&self, x: f32, y: f32) -> Spot {
        let hit = |[l, t, r, b]: [f32; 4]| (l..r).contains(&x) && (t..b).contains(&y);
        if hit(self.cancel) {
            Spot::ModalCancel
        } else if hit(self.confirm) {
            Spot::ModalConfirm
        } else if hit(self.rect) {
            Spot::Inside
        } else {
            Spot::Scrim
        }
    }
}

/// What the window shows.
pub struct View<'a> {
    pub chrome: Chrome,
    pub nav: &'a [Nav],
    /// `None` while showing search results.
    pub chosen: Option<Page>,
    pub query: &'a str,
    /// The search field has the keyboard.
    pub searching: bool,
    /// The file the page writes, and the page's name.
    pub file: &'a str,
    pub title: &'a str,
    pub groups: &'a [Group],
    pub scroll: f32,
    /// Vertical scroll offset of the left-hand navigation list.
    pub nav_scroll: f32,
    /// The line whose value has the keyboard.
    pub focus: Option<(usize, usize)>,
    /// Keyboard focus is on the sidebar `− Delete profile` / `− Reset to WSL defaults` row.
    pub action_focused: bool,
    pub open: Option<Open<'a>>,
    /// Delete/reset profile confirmation dialog.
    pub confirm: Option<DeleteConfirm<'a>>,
    /// Why the last change wasn't written.
    pub problem: Option<&'a str>,
    /// Inline command test / failure feedback directly beneath the `command` row.
    pub command_status: Option<&'a CommandStatus>,
    /// Whether the current page shows the `Test` button beside the `command` row.
    pub can_test_command: bool,
    pub hovered: Option<Spot>,
}

/// The editor open on a line's value.
#[derive(Clone, Copy)]
pub struct Open<'a> {
    pub at: (usize, usize),
    /// What is typed in a field, its caret byte offset, and optional `(start, end)` selection.
    pub typed: &'a str,
    pub caret: usize,
    pub selection: Option<(usize, usize)>,
    /// First visible wrapped line in a scrolling text field.
    pub field_scroll: usize,
    /// Keyboard focus is on the footer's Remove link (`Tab`).
    pub remove_focused: bool,
    /// The option or feature with the keyboard.
    pub lit: usize,
    /// First visible row index in a scrollable theme picker list.
    pub list_scroll: usize,
    /// Currently saved theme name before previewing in the theme picker.
    pub saved_theme: Option<&'a str>,
    /// What removing the line goes back to, while the file holds it.
    pub default: Option<&'a str>,
    pub builder: Option<Builder<'a>>,
}

/// The activity line's builder: its three parts side by side, then what isn't on the line, to add.
#[derive(Clone, Copy)]
pub struct Builder<'a> {
    pub parts: &'a [Vec<Part>; 3],
    pub tray: &'a [Part],
    /// The chip with the keyboard: a part's, by part and place, or the tray's, as part 3.
    pub focus: Option<(usize, usize)>,
    pub drag: Option<Drag>,
    /// The words being typed for the focused text item.
    pub typing: Option<&'a str>,
}

/// A chip being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    /// A part's chip, or the tray's as part 3.
    pub from: (usize, usize),
    /// The chip's corner, following the mouse.
    pub at: (f32, f32),
    /// Where it would go: a part and a place in it; `None` takes it off the line.
    pub to: Option<(usize, usize)>,
}

/// Where the builder's pieces are.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub parts: [[f32; 4]; 3],
    /// Each part's chips, then the tray's.
    pub chips: [Vec<[f32; 4]>; 4],
    /// "Not in the line", over the tray.
    pub shelf: f32,
    /// The line as it will read.
    pub preview: [f32; 4],
}

impl Built {
    pub fn at(&self, x: f32, y: f32) -> Option<Spot> {
        let hit = |[l, t, r, b]: [f32; 4]| (l..r).contains(&x) && (t..b).contains(&y);
        self.chips.iter().enumerate().find_map(|(part, chips)| {
            let i = chips.iter().position(|&c| hit(c))?;
            Some(Spot::Chip(part, i))
        })
    }

    /// The part and place a chip dropped at `(x, y)` goes to: before the first chip it is left of or above.
    pub fn drop(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let part = self
            .parts
            .iter()
            .position(|&[l, t, r, b]| (l..r).contains(&x) && (t..b).contains(&y))?;
        let before = self.chips[part]
            .iter()
            .filter(|c| c[3] <= y || c[1] <= y && (c[0] + c[2]) / 2.0 < x)
            .count();
        Some((part, before))
    }
}

/// An editor's parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Popover {
    pub rect: [f32; 4],
    /// Its field; or each option's or feature's; or the prompt and the keys; or the builder's area.
    pub items: Vec<[f32; 4]>,
    /// Inline validation error directly below a text/font field.
    pub error: Option<[f32; 4]>,
    pub footer: [f32; 4],
    /// "Remove the line", while the file holds it.
    pub remove: Option<[f32; 4]>,
    pub built: Option<Built>,
    /// Wrapped byte ranges for a text or font field's text.
    pub field_lines: Vec<Range<usize>>,
    /// Theme picker scrollbar track when the list overflows `MAX_THEME_ROWS`.
    pub theme_track: Option<[f32; 4]>,
}

impl Popover {
    /// Theme picker scrollbar thumb for `total` themes scrolled by `scroll`.
    pub fn theme_thumb(&self, total: usize, scroll: usize, dip: f32) -> Option<[f32; 4]> {
        if total <= MAX_THEME_ROWS {
            return None;
        }
        let tr = self.theme_track?;
        let th = tr[3] - tr[1];
        let thumb_h = ((MAX_THEME_ROWS as f32 / total as f32) * th).max(24.0 * dip);
        let max_s = (total - MAX_THEME_ROWS) as f32;
        let ty = tr[1] + (th - thumb_h) * (scroll as f32 / max_s).clamp(0.0, 1.0);
        Some([tr[0], ty, tr[2], ty + thumb_h])
    }

    /// Theme list scroll offset that puts the thumb's top at `y`.
    pub fn theme_scroll_to(&self, total: usize, y: f32, dip: f32) -> usize {
        let (Some(track), Some(thumb)) = (self.theme_track, self.theme_thumb(total, 0, dip)) else {
            return 0;
        };
        let room = (track[3] - track[1]) - (thumb[3] - thumb[1]);
        if room <= 0.0 {
            return 0;
        }
        let max_s = total - MAX_THEME_ROWS;
        (((y - track[1]) / room).clamp(0.0, 1.0) * max_s as f32).round() as usize
    }

    /// Hit test for the theme picker's scrollbar thumb or track.
    pub fn theme_scrollbar_at(&self, x: f32, y: f32, total: usize, scroll: usize, dip: f32) -> Option<Spot> {
        let track = self.theme_track?;
        let thumb = self.theme_thumb(total, scroll, dip)?;
        let pad = 4.0 * dip;
        if (track[0] - pad..=track[2] + pad).contains(&x) && (track[1]..=track[3]).contains(&y) {
            Some(if (thumb[1]..=thumb[3]).contains(&y) {
                Spot::ThemeThumb
            } else {
                Spot::ThemeTrack
            })
        } else {
            None
        }
    }

    /// What is under the mouse, if the editor is.
    pub fn at(&self, x: f32, y: f32, control: &Control) -> Option<Spot> {
        let hit = |[l, t, r, b]: [f32; 4]| (l..r).contains(&x) && (t..b).contains(&y);
        if !hit(self.rect) {
            return None;
        }
        if matches!(control, Control::Text(_) | Control::Font(_) | Control::Theme(_))
            && self.items.first().is_some_and(|&r| hit(r))
        {
            return Some(Spot::Field);
        }
        let item = match control {
            Control::Toggle(_) | Control::Choice(..) | Control::Features(_) => self.items.iter().position(|&i| hit(i)),
            // Its field first.
            Control::Font(_) | Control::Theme(_) => self.items.iter().skip(1).position(|&i| hit(i)),
            _ => None,
        };
        Some(match () {
            _ if self.remove.is_some_and(hit) => Spot::Remove,
            _ if item.is_some() => Spot::Item(item.unwrap()),
            _ => self.built.as_ref().and_then(|b| b.at(x, y)).unwrap_or(Spot::Inside),
        })
    }
}

/// What the mouse is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Search,
    Nav(usize),
    OpenFile,
    /// The kurrilo logo and version link in the side list's footer (opens GitHub).
    Logo,
    /// The scrollbar's thumb, and its track above or below it.
    Thumb,
    Track,
    /// The theme picker's scrollbar thumb and track.
    ThemeThumb,
    ThemeTrack,
    /// A line's value, by group and row.
    Value(usize, usize),
    /// The `Test` button beside a profile's `command` row.
    TestCommand,
    /// An open text or font editor's text field.
    Field,
    /// An open editor's option or feature.
    Item(usize),
    Remove,
    /// A chip in the line's builder: a part's, or the tray's as part 3.
    Chip(usize, usize),
    /// Elsewhere in the open editor or modal.
    Inside,
    /// The delete/reset profile modal's Cancel button, Confirm button, or backdrop scrim.
    ModalCancel,
    ModalConfirm,
    Scrim,
}

/// A line of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Blank,
    /// A group's title or what a row is, as a comment `cols` wide at most; one that wraps goes on under its `# `.
    Comment(String),
    Key(usize, usize),
    /// Continuation line `k` (1..) of a wrapped value on row `(g, r)`.
    Cont(usize, usize, usize),
    /// Reserved line slot `0..3` for the inline command status/error band directly under `command`.
    CommandStatus(usize),
}

/// How `row`'s value wraps on a page `cols` characters wide: the continuation indent (in characters from the line's
/// start) and the byte ranges of the value in `row.line` for each line. Fits on one line when it fits in `cols` or
/// isn't a text/font value.
pub fn row_wraps(row: &Row, cols: usize) -> (usize, Vec<Range<usize>>) {
    // Leave room on the right of `command` for the 76 DIP `Test` button so wrapped text never sits underneath it.
    let cols = if row.change == Change::Key("command") {
        cols.saturating_sub(12).max(24)
    } else {
        cols
    };
    let (start_chars, end_chars) = value(row);
    let lead = if row.set { 0 } else { 2 };
    let byte_at = |chars: usize| row.line.char_indices().nth(chars).map_or(row.line.len(), |(i, _)| i);
    let (start_b, end_b) = (byte_at(start_chars), byte_at(end_chars));
    let prefix = lead + start_chars;
    let total = lead + row.line.chars().count();
    if total <= cols
        || !matches!(row.control, Control::Text(_) | Control::Font(_) | Control::Theme(_))
        || start_b >= end_b
    {
        return (prefix, std::iter::once(start_b..end_b).collect());
    }
    let avail = cols.saturating_sub(prefix);
    let val = &row.line[start_b..end_b];
    if avail >= 20 {
        let wrapped = field::wrap(val, avail as f32, |s| s.chars().count() as f32)
            .into_iter()
            .map(|r| (start_b + r.start)..(start_b + r.end))
            .collect();
        return (prefix, wrapped);
    }
    let cont_w = cols.saturating_sub(4).max(16) as f32;
    let (first, rest) = if avail > 0 {
        let first = field::wrap(val, avail as f32, |s| s.chars().count() as f32)
            .into_iter()
            .next()
            .unwrap_or(0..0);
        let tail = &val[first.end..];
        (first, tail)
    } else {
        (0..0, val)
    };
    let mut wrapped = Vec::new();
    wrapped.push((start_b + first.start)..(start_b + first.end));
    if !rest.is_empty() {
        let off = start_b + first.end;
        wrapped.extend(
            field::wrap(rest, cont_w, |s| s.chars().count() as f32)
                .into_iter()
                .map(|r| (off + r.start)..(off + r.end)),
        );
    }
    (4, wrapped)
}

/// The page's lines, `cols` characters wide: each group's title, then each row's comment and line (with wrapped value
/// continuations), a blank line between groups.
pub fn lines(groups: &[Group], cols: usize) -> Vec<Line> {
    lines_with_status(groups, cols, false)
}

/// Like [`lines`], reserving 3 line slots directly beneath a `command` row when `has_command_status` is true.
pub fn lines_with_status(groups: &[Group], cols: usize, has_command_status: bool) -> Vec<Line> {
    let mut out = Vec::new();
    for (g, group) in groups.iter().enumerate() {
        if g > 0 {
            out.push(Line::Blank);
        }
        comment(&mut out, &group.title, cols);
        for (r, row) in group.rows.iter().enumerate() {
            if !row.about.is_empty() {
                comment(&mut out, &format!("{}: {}", row.label, row.about), cols);
            }
            out.push(Line::Key(g, r));
            let wraps = row_wraps(row, cols).1.len();
            for k in 1..wraps {
                out.push(Line::Cont(g, r, k));
            }
            if has_command_status && row.change == Change::Key("command") {
                for slot in 0..3 {
                    out.push(Line::CommandStatus(slot));
                }
            }
        }
    }
    out
}

/// `s` as comment lines, broken between words.
fn comment(out: &mut Vec<Line>, s: &str, cols: usize) {
    let mut line = String::from("#");
    for word in s.split(' ') {
        if line.len() > 2 && line.chars().count() + 1 + word.chars().count() > cols {
            out.push(Line::Comment(std::mem::replace(&mut line, " ".into())));
        }
        line.push(' ');
        line.push_str(word);
    }
    out.push(Line::Comment(line));
}

/// Where the value is in a row's line, in characters: after `key = `, and a keybind's before its `=action`.
pub fn value(row: &Row) -> (usize, usize) {
    let line = &row.line;
    let start = line.find(" = ").map_or(0, |i| i + 3);
    let end = match row.change {
        Change::Keybind(_) => line.rfind('=').filter(|&e| e >= start).unwrap_or(line.len()),
        _ => line.len(),
    };
    (line[..start].chars().count(), line[..end].chars().count())
}

/// A choice's options and the chosen one; a switch's are `true` and `false`.
pub fn options(control: &Control) -> (Vec<String>, usize) {
    match control {
        Control::Toggle(on) => (vec!["true".into(), "false".into()], usize::from(!on)),
        Control::Choice(options, chosen) => (options.clone(), *chosen),
        _ => (Vec::new(), 0),
    }
}

/// The window's parts in pixels at one DPI and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub nav: f32,
    pub field_side: f32,
    pub field_top: f32,
    pub field: f32,
    pub heading: f32,
    pub entry: f32,
    pub footer: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub header: f32,
    pub line: f32,
    pub gutter: f32,
    pub bar: f32,
    pub thumb: f32,
    pub thumb_wide: f32,
    /// A character's width in the lines' font.
    pub cell: f32,
    pub pop_pad: f32,
    pub pop_field: f32,
    pub field_line: f32,
    pub field_pad: f32,
    pub field_error: f32,
    pub item: f32,
    pub theme_item: f32,
    pub feature: f32,
    pub pop_footer: f32,
    pub parts_gap: f32,
    pub part_label: f32,
    pub box_pad: f32,
    pub chip: f32,
    pub dip: f32,
}

impl Layout {
    /// Under a titlebar `top` high in a window `width` by `height`, with the lines' characters `cell` wide.
    pub fn new(dpi: u32, width: f32, height: f32, top: f32, cell: f32) -> Self {
        let px = |dips: f32| (dips * dpi as f32 / 96.0).round();
        Self {
            top,
            width,
            height,
            nav: px(NAV),
            field_side: px(FIELD_SIDE),
            field_top: px(FIELD_TOP),
            field: px(FIELD),
            heading: px(HEADING),
            entry: px(ENTRY),
            footer: px(FOOTER),
            pad_x: px(PAD_X),
            pad_y: px(PAD_Y),
            header: px(HEADER),
            line: px(LINE),
            gutter: px(GUTTER),
            bar: px(BAR),
            thumb: px(THUMB),
            thumb_wide: px(THUMB_WIDE),
            cell,
            pop_pad: px(POP_PAD),
            pop_field: px(POP_FIELD),
            field_line: px(FIELD_LINE),
            field_pad: px(FIELD_PAD),
            field_error: px(FIELD_ERROR),
            item: px(ITEM),
            theme_item: px(THEME_ITEM),
            feature: px(FEATURE),
            pop_footer: px(POP_FOOTER),
            parts_gap: px(PARTS_GAP),
            part_label: px(PART_LABEL),
            box_pad: px(BOX_PAD),
            chip: px(CHIP),
            dip: dpi as f32 / 96.0,
        }
    }

    pub fn search(&self) -> [f32; 4] {
        let top = self.top + self.field_top;
        [self.field_side, top, self.nav - self.field_side, top + self.field]
    }

    /// The scrollable clip region between the search field and the pinned footer (shrinking above an error banner).
    pub fn nav_clip(&self, has_problem: bool) -> [f32; 4] {
        let reserve = if has_problem { 56.0 * self.dip } else { 0.0 };
        let top = self.search()[3] + self.field_top;
        [0.0, top, self.nav, (self.footer()[1] - reserve).max(top)]
    }

    /// Inclusive index range `(start, end)` of the expanded profile card in `nav`.
    pub fn active_card_range(nav: &[Nav], chosen: Option<Page>) -> Option<(usize, usize)> {
        let target = match chosen {
            Some(Page::Profile(target, _)) => Some(target),
            None => nav.iter().enumerate().find_map(|(i, n)| match n {
                Nav::Page {
                    page: Page::Profile(p, _),
                    indent,
                    ..
                } if ((*p).is_none() && *indent == 1) || ((*p).is_some() && *indent == 0) => matches!(
                    nav.get(i + 1),
                    Some(Nav::Page { page: Page::Profile(p2, _), indent: i2, .. }) if p2 == p && i2 > indent
                )
                .then_some(*p),
                _ => None,
            }),
            _ => None,
        }?;
        let start = nav.iter().position(|n| match n {
            Nav::Page {
                page: Page::Profile(p, _),
                indent,
                ..
            } => *p == target && ((target.is_none() && *indent == 1) || (target.is_some() && *indent == 0)),
            _ => false,
        })?;
        let header_indent = match nav[start] {
            Nav::Page { indent, .. } => indent,
            _ => return None,
        };
        let mut end = start;
        while let Some(next) = nav.get(end + 1) {
            match next {
                Nav::Page {
                    page: Page::Profile(p, _),
                    indent,
                    ..
                } if *p == target && *indent > header_indent => end += 1,
                Nav::DeleteProfile { .. } => end += 1,
                _ => break,
            }
        }
        (end > start).then_some((start, end))
    }

    /// Each side entry's rect, headings included, in order, scrolled by `nav_scroll`.
    pub fn entries(&self, nav: &[Nav], chosen: Option<Page>, nav_scroll: f32) -> Vec<[f32; 4]> {
        let d = self.dip;
        let card = Self::active_card_range(nav, chosen);
        let pad = 6.0 * d;
        let left = self.field_side;
        let right = self.nav - self.field_side - 8.0 * d;
        let mut y = self.search()[3] + self.field_top - nav_scroll;
        nav.iter()
            .enumerate()
            .map(|(i, n)| {
                if i > 0 && matches!(n, Nav::Heading(_)) {
                    y += 8.0 * d;
                }
                if card.is_some_and(|(s, _)| i == s) {
                    y += pad + 4.0 * d;
                }
                if matches!(n, Nav::DeleteProfile { .. }) {
                    y += 9.0 * d;
                }
                let h = match n {
                    Nav::Heading(_) => self.heading,
                    _ => self.entry,
                };
                let in_card = card.is_some_and(|(s, e)| (s..=e).contains(&i));
                let (l, r) = if in_card {
                    (left + pad, right - pad)
                } else {
                    (left, right)
                };
                let rect = [l, y, r, y + h];
                y += h + 2.0 * d;
                if card.is_some_and(|(_, e)| i == e) {
                    y += pad + 4.0 * d;
                }
                rect
            })
            .collect()
    }

    /// Bounding rect of the framed active-profile card when a profile is expanded.
    pub fn active_card(&self, nav: &[Nav], chosen: Option<Page>, nav_scroll: f32) -> Option<[f32; 4]> {
        let (s, e) = Self::active_card_range(nav, chosen)?;
        let entries = self.entries(nav, chosen, nav_scroll);
        let pad = 6.0 * self.dip;
        Some([
            self.field_side,
            entries[s][1] - pad,
            self.nav - self.field_side - 8.0 * self.dip,
            entries[e][3] + pad,
        ])
    }

    /// The side list's pinned 1-line foot.
    pub fn footer(&self) -> [f32; 4] {
        let side = self.field_side;
        [side, self.height - self.footer, self.nav - side, self.height]
    }

    /// The clickable kurrilo logo + version target on the right of the side list's footer.
    pub fn logo_rect(&self) -> [f32; 4] {
        let [_, top, right, bottom] = self.footer();
        let w = (88.0 * self.dip).round();
        [(right - w).max(0.0), top, right, bottom]
    }

    /// "Open config file", the side list's last entry, scrolled with the nav list.
    pub fn open_file(&self, nav: &[Nav], chosen: Option<Page>, nav_scroll: f32) -> [f32; 4] {
        let d = self.dip;
        let entries = self.entries(nav, chosen, nav_scroll);
        let card_end = Self::active_card_range(nav, chosen).map(|(_, e)| e);
        let top = entries
            .last()
            .map_or(self.search()[3] + self.field_top - nav_scroll, |e| {
                let extra = if card_end == Some(entries.len() - 1) {
                    12.0 * d
                } else {
                    2.0 * d
                };
                e[3] + extra
            });
        [
            self.field_side,
            top,
            self.nav - self.field_side - 8.0 * d,
            top + self.entry,
        ]
    }

    /// Maximum scroll offset of the left-hand nav list.
    pub fn most_nav_scroll(&self, nav: &[Nav], chosen: Option<Page>, has_open_file: bool, has_problem: bool) -> f32 {
        let clip = self.nav_clip(has_problem);
        let bottom = if has_open_file {
            self.open_file(nav, chosen, 0.0)[3]
        } else {
            let entries = self.entries(nav, chosen, 0.0);
            let card_end = Self::active_card_range(nav, chosen).map(|(_, e)| e);
            entries.last().map_or(clip[1], |e| {
                e[3] + if card_end == Some(entries.len() - 1) {
                    10.0 * self.dip
                } else {
                    0.0
                }
            })
        };
        (bottom + 8.0 * self.dip - clip[3]).max(0.0)
    }

    /// Slim scrollbar track and thumb for the left-hand nav list when it overflows `nav_clip`.
    pub fn nav_scrollbar(
        &self,
        nav: &[Nav],
        chosen: Option<Page>,
        has_open_file: bool,
        has_problem: bool,
        nav_scroll: f32,
    ) -> Option<([f32; 4], [f32; 4])> {
        let most = self.most_nav_scroll(nav, chosen, has_open_file, has_problem);
        if most <= 0.0 {
            return None;
        }
        let clip = self.nav_clip(has_problem);
        let d = self.dip;
        let track = [
            self.nav - 10.0 * d,
            clip[1] + 2.0 * d,
            self.nav - 4.0 * d,
            clip[3] - 4.0 * d,
        ];
        let h = (track[3] - track[1]).max(1.0);
        let thumb_h = (h * h / (h + most)).max(24.0 * d).min(h);
        let y = track[1] + (h - thumb_h) * (nav_scroll / most).clamp(0.0, 1.0);
        Some((track, [track[0], y, track[2], y + thumb_h]))
    }

    /// The page, right of the side list.
    pub fn page(&self) -> [f32; 4] {
        [self.nav, self.top, self.width, self.height]
    }

    /// How many characters a line holds within its padding, which clears the scrollbar.
    pub fn cols(&self) -> usize {
        ((self.width - self.pad_x - self.words()) / self.cell).max(20.0) as usize
    }

    /// The scrollbar's track and thumb with `lines` scrolled by `scroll`, when they don't all fit.
    pub fn scrollbar(&self, lines: usize, scroll: f32) -> Option<([f32; 4], [f32; 4])> {
        let most = self.most_scroll(lines);
        if most <= 0.0 {
            return None;
        }
        let [_, top, right, bottom] = self.page();
        let inset = 4.0 * self.dip;
        let track = [right - self.bar, top + inset, right - inset, bottom - inset];
        let height = track[3] - track[1];
        let thumb = (height * height / (height + most)).max(24.0 * self.dip);
        let y = track[1] + (height - thumb) * scroll / most;
        Some((track, [track[0], y, track[2], y + thumb]))
    }

    /// The scroll that puts the thumb's top `y` down, as dragged.
    pub fn scroll_to(&self, lines: usize, y: f32) -> f32 {
        let most = self.most_scroll(lines);
        match self.scrollbar(lines, 0.0) {
            Some((track, thumb)) => {
                let room = (track[3] - track[1]) - (thumb[3] - thumb[1]);
                if room <= 0.0 {
                    return 0.0;
                }
                ((y - track[1]) / room * most).clamp(0.0, most)
            }
            None => 0.0,
        }
    }

    /// The `i`th line, as scrolled.
    pub fn line(&self, i: usize, scroll: f32) -> [f32; 4] {
        let top = self.top + self.pad_y + self.header + i as f32 * self.line - scroll;
        [self.nav + self.pad_x, top, self.width - self.pad_x, top + self.line]
    }

    /// Where a line's words start, right of the mark.
    pub fn words(&self) -> f32 {
        self.nav + self.pad_x + self.gutter
    }

    /// How far the page scrolls at most with `lines` on it.
    pub fn most_scroll(&self, lines: usize) -> f32 {
        (self.line(lines, 0.0)[1] + self.pad_y - self.page()[3]).max(0.0)
    }

    /// Height of a text field holding `lines` wrapped lines (min `pop_field`, capped at `MAX_FIELD_LINES`).
    pub fn field_height(&self, lines: usize) -> f32 {
        (lines.clamp(1, MAX_FIELD_LINES) as f32 * self.field_line + 2.0 * self.field_pad).max(self.pop_field)
    }

    /// Inner text width of the 480 DIP delete/reset modal dialog.
    pub fn delete_modal_inner(&self) -> f32 {
        let d = self.dip;
        let width = (480.0 * d).min(self.width - 32.0 * d).max(260.0 * d);
        (width - 40.0 * d).max(160.0 * d)
    }

    /// Layout of the 480 DIP delete/reset profile confirmation dialog.
    pub fn delete_modal(
        &self,
        title_lines: Vec<Range<usize>>,
        body_lines: Vec<Range<usize>>,
        path_lines: Vec<Range<usize>>,
        warn_lines: Vec<Range<usize>>,
        confirm_w: f32,
    ) -> DeleteModal {
        let d = self.dip;
        let width = (480.0 * d).min(self.width - 32.0 * d).max(260.0 * d);
        let pad = 20.0 * d;
        let gap = 12.0 * d;
        let title_h = title_lines.len().max(1) as f32 * 24.0 * d;
        let body_h = body_lines.len().max(1) as f32 * 20.0 * d;
        let path_h = path_lines.len().max(1) as f32 * 20.0 * d + 16.0 * d;
        let warn_h = if warn_lines.is_empty() {
            0.0
        } else {
            warn_lines.len() as f32 * 19.0 * d + 20.0 * d
        };
        let btn_h = 44.0 * d;
        let height = pad
            + title_h
            + 10.0 * d
            + body_h
            + gap
            + path_h
            + if warn_h > 0.0 { gap + warn_h } else { 0.0 }
            + 18.0 * d
            + btn_h
            + pad;
        let left = ((self.width - width) / 2.0).round();
        let top = (self.top + 80.0 * d)
            .min(self.height - height - 16.0 * d)
            .max(self.top + 12.0 * d);
        let rect = [left, top, left + width, top + height];
        let (il, ir) = (left + pad, left + width - pad);
        let title = [il, top + pad, ir, top + pad + title_h];
        let body_top = title[3] + 10.0 * d;
        let body = [il, body_top, ir, body_top + body_h];
        let path_top = body[3] + gap;
        let path_box = [il, path_top, ir, path_top + path_h];
        let warn = (warn_h > 0.0).then(|| [il, path_box[3] + gap, ir, path_box[3] + gap + warn_h]);
        let btn_top = warn.map_or(path_box[3], |w| w[3]) + 18.0 * d;
        let cw = confirm_w.max(124.0 * d);
        let cancel_w = 96.0 * d;
        let confirm = [ir - cw, btn_top, ir, btn_top + btn_h];
        let cancel = [
            confirm[0] - 10.0 * d - cancel_w,
            btn_top,
            confirm[0] - 10.0 * d,
            btn_top + btn_h,
        ];
        DeleteModal {
            rect,
            title,
            body,
            path_box,
            warn,
            cancel,
            confirm,
            title_lines,
            body_lines,
            path_lines,
            warn_lines,
        }
    }

    /// The value's rect in `row`'s line at `line`: a line the file doesn't hold reads `# ` first. An empty value
    /// keeps three characters to click.
    pub fn value(&self, line: [f32; 4], row: &Row) -> [f32; 4] {
        self.value_part(line, row, 0)
    }

    /// The value's rect for wrapped piece `part` (0 for the first line, 1.. for continuation lines).
    pub fn value_part(&self, line: [f32; 4], row: &Row, part: usize) -> [f32; 4] {
        let (indent, wraps) = row_wraps(row, self.cols());
        let (start, end) = value(row);
        let lead = if row.set { 0 } else { 2 };
        let col = if part == 0 { lead + start } else { indent };
        let chars = wraps
            .get(part)
            .map_or(end.saturating_sub(start), |r| row.line[r.clone()].chars().count());
        let left = self.words() + col as f32 * self.cell;
        let right = left + chars.max(if part == 0 { 3 } else { 1 }) as f32 * self.cell;
        [left.min(line[2]), line[1], right.min(line[2]), line[3]]
    }

    /// The editor for `control` under the value at `anchor`, or over it if there isn't room; `body` gives the
    /// measured body height (text field or line builder), `remove` the link's width while the file holds the line,
    /// and `has_error` reserves an inline error band below a text/font field.
    pub fn popover(
        &self,
        anchor: [f32; 4],
        control: &Control,
        body: f32,
        remove: Option<f32>,
        has_error: bool,
    ) -> Popover {
        self.popover_sized(anchor, control, body, remove, None, has_error)
    }

    /// Like [`popover`], using `measured_inner` (DirectWrite-measured inner pixel width of the popover's content and
    /// footer) when provided so every popover fits its exact rendered text at any DPI without guessing.
    pub fn popover_sized(
        &self,
        anchor: [f32; 4],
        control: &Control,
        body: f32,
        remove: Option<f32>,
        measured_inner: Option<f32>,
        has_error: bool,
    ) -> Popover {
        let d = self.dip;
        let [page_left, page_top, page_right, page_bottom] = self.page();
        let max_w = match control {
            Control::Features(_) => 660.0 * d,
            Control::Parts => 640.0 * d,
            Control::Font(_) => 620.0 * d,
            _ => 520.0 * d,
        };
        let width = match measured_inner {
            Some(inner) => (inner + 2.0 * self.pop_pad).clamp(200.0 * d, max_w),
            None => {
                let pad = 2.0 * self.pop_pad / d;
                // `pop.remove` reserves `w + 16*d` and `d3d.rs` leaves `12*d` gap before it (28 DIP total).
                let remove_w = remove.map_or(0.0, |w| w / d + 28.0);
                let wide = match control {
                    Control::Toggle(_) | Control::Choice(..) => {
                        // Size to the longest option or the footer hint (~205 DIP + optional Remove link).
                        let (opts, _) = options(control);
                        let longest = opts.iter().map(|o| o.chars().count()).max().unwrap_or(0) as f32;
                        let opts_w = 28.0 + longest * (self.cell / d) + 8.0 + pad;
                        let hint_w = 205.0 + remove_w + pad;
                        opts_w.max(hint_w).clamp(240.0, 520.0)
                    }
                    Control::Shortcut(keys) => {
                        // Fit "Press the keys for <action>" (~260 DIP) or "Esc puts back <keys>" + optional Remove link.
                        let footer_w = 115.0 + keys.chars().count() as f32 * 7.0 + remove_w + pad;
                        footer_w.max(265.0 + pad).clamp(290.0, 520.0)
                    }
                    Control::Text(val) => {
                        // Compact for numbers/colours/short strings, expanding up to 520 DIP for long paths/commands.
                        // Reserve the wider numeric-step hint whenever `remove` is shown so live edits to a number can't overlap.
                        let is_num = val.trim().parse::<f64>().ok().is_some_and(f64::is_finite);
                        let hint_w = (if is_num || remove.is_some() { 235.0 } else { 170.0 }) + remove_w + pad;
                        let val_w =
                            val.chars().count() as f32 * (self.cell / d) + 2.0 * self.field_pad / d + 48.0 + pad;
                        val_w.max(hint_w).clamp(280.0, 520.0)
                    }
                    Control::Font(fonts) => {
                        // Account for the 170 DIP right-aligned sample ("0Oo 1lI {} => !=") and the 63-char footer hint.
                        let longest = fonts.iter().map(|f| f.chars().count()).max().unwrap_or(0) as f32;
                        let list_w = 8.0 + longest * 7.0 + 12.0 + 170.0 + pad;
                        let hint_w = 345.0 + remove_w + pad;
                        list_w.max(hint_w).clamp(380.0, 620.0)
                    }
                    Control::Theme(themes) => {
                        let list_w = themes
                            .iter()
                            .map(|t| 160.0 + t.name.chars().count() as f32 * 8.0 + if t.custom { 64.0 } else { 0.0 })
                            .fold(0.0_f32, f32::max)
                            + 18.0
                            + pad;
                        let hint_w = 260.0 + remove_w + pad;
                        list_w.max(hint_w).clamp(360.0, 520.0)
                    }
                    Control::Features(features) => {
                        let longest = features
                            .iter()
                            .map(|(n, a, _)| n.chars().count().max(a.chars().count()))
                            .max()
                            .unwrap_or(0) as f32;
                        let list_w = 30.0 + longest * 7.2 + 16.0 + pad;
                        let hint_w = 330.0 + remove_w + pad;
                        list_w.max(hint_w).clamp(380.0, 660.0)
                    }
                    Control::Parts => 640.0,
                };
                wide * d
            }
        }
        .min(page_right - page_left - 2.0 * self.pop_pad);
        let rows = |n: usize, h: f32| (0..n).map(|i| (i as f32 * h, h)).collect::<Vec<_>>();
        let field_h = if body > 0.0 { body } else { self.pop_field };
        let err_h = if has_error && matches!(control, Control::Text(_) | Control::Font(_) | Control::Theme(_)) {
            self.field_error
        } else {
            0.0
        };
        let theme_scroll = matches!(control, Control::Theme(t) if t.len() > MAX_THEME_ROWS);
        let body = match control {
            Control::Text(_) => vec![(0.0, field_h)],
            Control::Font(fonts) => {
                let mut body = vec![(0.0, field_h)];
                let list_top = field_h + err_h + 6.0 * d;
                body.extend((0..fonts.len()).map(|i| (list_top + i as f32 * self.item, self.item)));
                body
            }
            Control::Theme(themes) => {
                let mut body = vec![(0.0, field_h)];
                let list_top = field_h + err_h + 8.0 * d;
                let visible = themes.len().clamp(1, MAX_THEME_ROWS);
                body.extend((0..visible).map(|i| (list_top + i as f32 * self.theme_item, self.theme_item)));
                body
            }
            Control::Toggle(_) => rows(2, self.item),
            Control::Choice(options, _) => rows(options.len(), self.item),
            Control::Features(features) => rows(features.len(), self.feature),
            Control::Shortcut(_) => vec![(0.0, self.item), (self.item, self.pop_field)],
            Control::Parts => vec![(0.0, body)],
        };
        let inside = body
            .last()
            .map_or(0.0, |(y, h)| y + h)
            .max(if err_h > 0.0 { field_h + err_h } else { 0.0 });
        let height = 2.0 * self.pop_pad + inside + self.pop_footer;
        let left = (anchor[0] - self.pop_pad)
            .min(page_right - self.pop_pad - width)
            .max(page_left + self.pop_pad);
        let below = anchor[3] + 4.0 * d;
        let above = anchor[1] - 4.0 * d - height;
        let top = match () {
            _ if below + height <= page_bottom => below,
            _ if above >= page_top => above,
            _ => (page_bottom - height).max(page_top),
        };
        let rect = [left, top, left + width, top + height];
        let (l, r) = (left + self.pop_pad, rect[2] - self.pop_pad);
        let items: Vec<[f32; 4]> = body
            .iter()
            .enumerate()
            .map(|(idx, (y, h))| {
                let right = if theme_scroll && idx > 0 { r - 18.0 * d } else { r };
                [l, top + self.pop_pad + y, right, top + self.pop_pad + y + h]
            })
            .collect();
        let error = (err_h > 0.0).then(|| [l, items[0][3], r, items[0][3] + err_h]);
        let footer = [l, rect[3] - self.pop_footer, r, rect[3]];
        let theme_track = if theme_scroll
            && let (Some(frect), Some(first), Some(last)) = (items.first(), items.get(1), items.last())
        {
            Some([frect[2] - 10.0 * d, first[1], frect[2], last[3]])
        } else {
            None
        };
        Popover {
            rect,
            items,
            error,
            footer,
            remove: remove.map(|w| [r - w - 16.0 * d, footer[1], r, footer[3]]),
            built: None,
            field_lines: Vec::new(),
            theme_track,
        }
    }

    /// Chips of these widths flowing from `[left, top]` within `right`, `box_pad` apart: their rects and the bottom
    /// of the last row.
    fn flow(&self, [left, top, right]: [f32; 3], widths: &[f32]) -> (Vec<[f32; 4]>, f32) {
        let (mut x, mut y) = (left, top);
        let rects = widths
            .iter()
            .map(|&w| {
                if x > left && x + w > right {
                    (x, y) = (left, y + self.chip + self.box_pad);
                }
                let rect = [x, y, (x + w).min(right), y + self.chip];
                x += w + self.box_pad;
                rect
            })
            .collect();
        (rects, if widths.is_empty() { top } else { y + self.chip })
    }

    /// The line's builder within `[left, top, right]`, its chips these widths: each part's, then the tray's.
    pub fn builder(&self, [left, top, right]: [f32; 3], widths: &[Vec<f32>; 4]) -> Built {
        let column = ((right - left - 2.0 * self.parts_gap) / 3.0).floor();
        let boxes = top + self.part_label;
        let pad = self.box_pad;
        let mut chips: [Vec<[f32; 4]>; 4] = Default::default();
        let mut bottom = boxes + 2.0 * pad + self.chip;
        for (part, chips) in chips.iter_mut().take(3).enumerate() {
            let l = left + part as f32 * (column + self.parts_gap);
            let (placed, end) = self.flow([l + pad, boxes + pad, l + column - pad], &widths[part]);
            *chips = placed;
            bottom = bottom.max(end + pad);
        }
        let parts = [0, 1, 2].map(|part| {
            let l = left + part as f32 * (column + self.parts_gap);
            [l, boxes, l + column, bottom]
        });
        let shelf = bottom + 12.0 * self.dip;
        let (tray, end) = self.flow([left, shelf + self.part_label, right], &widths[3]);
        chips[3] = tray;
        let preview = end.max(shelf + self.part_label) + 12.0 * self.dip;
        Built {
            parts,
            chips,
            shelf,
            preview: [left, preview, right, preview + self.chip],
        }
    }

    /// The `Test` button (`76×44 DIP`) aligned to the right of the `command` row when present.
    pub fn test_command_rect(&self, lines: &[Line], groups: &[Group], scroll: f32) -> Option<[f32; 4]> {
        let idx = lines.iter().position(|l| match *l {
            Line::Key(g, r) => groups
                .get(g)
                .and_then(|grp| grp.rows.get(r))
                .is_some_and(|row| row.change == Change::Key("command")),
            _ => false,
        })?;
        let line_rect = self.line(idx, scroll);
        let h = (44.0 * self.dip).round();
        let w = (76.0 * self.dip).round();
        let right = (self.width - self.pad_x - self.bar).max(self.words() + w);
        let top = (line_rect[3] - h + 2.0 * self.dip).round();
        Some([right - w, top, right, top + h])
    }

    /// Bounding rectangle of the 3-line inline command status/error band when `Line::CommandStatus(0..=2)` is present.
    pub fn command_status_rect(&self, lines: &[Line], scroll: f32) -> Option<[f32; 4]> {
        let first = lines.iter().position(|l| *l == Line::CommandStatus(0))?;
        let top_line = self.line(first, scroll);
        let bot_line = self.line(first + 2, scroll);
        let right = (self.width - self.pad_x - self.bar).max(self.words() + 120.0 * self.dip);
        Some([
            self.words(),
            top_line[1] + 4.0 * self.dip,
            right,
            bot_line[3] - 4.0 * self.dip,
        ])
    }

    /// The side list's spot, or a line's value, under the mouse; an open editor is asked first.
    pub fn at(&self, x: f32, y: f32, view: &View) -> Option<Spot> {
        let hit = |[l, t, r, b]: [f32; 4]| (l..r).contains(&x) && (t..b).contains(&y);
        if hit(self.search()) {
            return Some(Spot::Search);
        }
        if x < self.nav {
            if hit(self.logo_rect()) {
                return Some(Spot::Logo);
            }
            let has_problem = view.problem.is_some() && view.open.is_none();
            if !hit(self.nav_clip(has_problem)) {
                return None;
            }
            if view.chosen.is_some() && hit(self.open_file(view.nav, view.chosen, view.nav_scroll)) {
                return Some(Spot::OpenFile);
            }
            return self
                .entries(view.nav, view.chosen, view.nav_scroll)
                .into_iter()
                .zip(view.nav)
                .position(|(rect, n)| hit(rect) && !matches!(n, Nav::Heading(_)))
                .map(Spot::Nav);
        }
        if y < self.top || y >= self.page()[3] {
            return None;
        }
        let lines = lines_with_status(view.groups, self.cols(), view.command_status.is_some());
        if let Some((track, thumb)) = self.scrollbar(lines.len(), view.scroll)
            && hit([track[0], track[1], self.width, track[3]])
        {
            return Some(if (thumb[1]..thumb[3]).contains(&y) {
                Spot::Thumb
            } else {
                Spot::Track
            });
        }
        if view.can_test_command
            && let Some(btn) = self.test_command_rect(&lines, view.groups, view.scroll)
            && hit(btn)
        {
            return Some(Spot::TestCommand);
        }
        let first = self.line(0, view.scroll)[1];
        let i = ((y - first) / self.line).floor();
        let (g, r, part) = match *lines.get(usize::try_from(i as i64).ok()?)? {
            Line::Key(g, r) => (g, r, 0),
            Line::Cont(g, r, k) => (g, r, k),
            Line::Blank | Line::Comment(_) | Line::CommandStatus(_) => return None,
        };
        // A short value keeps at least a 44 DIP horizontal hit target.
        let [l, t, r_, b] = self.value_part(self.line(i as usize, view.scroll), &view.groups[g].rows[r], part);
        let pad = ((44.0 * self.dip - (r_ - l)) / 2.0).max(0.0);
        hit([l - pad, t, r_ + pad, b]).then_some(Spot::Value(g, r))
    }
}

#[cfg(test)]
mod tests {
    use kurrilo_config::keybind::Action;

    use super::*;

    fn row(line: &str, control: Control, set: bool) -> Row {
        Row {
            label: String::new(),
            about: "What it is".into(),
            line: line.into(),
            control,
            set,
            change: Change::Key("x"),
        }
    }

    fn view<'a>(nav: &'a [Nav], groups: &'a [Group]) -> View<'a> {
        View {
            chrome: Chrome::default(),
            nav,
            chosen: Some(Page::Startup),
            query: "",
            searching: false,
            file: "config",
            title: "Startup",
            groups,
            scroll: 0.0,
            nav_scroll: 0.0,
            focus: None,
            action_focused: false,
            open: None,
            confirm: None,
            problem: None,
            command_status: None,
            can_test_command: false,
            hovered: None,
        }
    }

    #[test]
    fn the_page_is_its_files_lines() {
        let layout = Layout::new(96, 960.0, 640.0, 32.0, 8.0);
        let groups = [
            Group {
                title: "Font".into(),
                rows: vec![row("font-size = 14", Control::Text("14".into()), true)],
            },
            Group {
                title: "Padding".into(),
                rows: vec![row("window-padding-x = 2", Control::Text("2".into()), false)],
            },
        ];
        let comment = |s: &str| Line::Comment(s.into());
        assert_eq!(
            lines(&groups, 80),
            [
                comment("# Font"),
                comment("# : What it is"),
                Line::Key(0, 0),
                Line::Blank,
                comment("# Padding"),
                comment("# : What it is"),
                Line::Key(1, 0)
            ]
        );
        // A long comment goes on under its `#`, a word that won't fit on its own line.
        assert_eq!(
            lines(&groups[..1], 9)[..4],
            [
                comment("# Font"),
                comment("# : What"),
                comment("  it is"),
                Line::Key(0, 0)
            ]
        );
        // 32 + 18 + 38 = 88 for the first line, 24 a line; NAV=264 + PAD_X=28 = 292.
        assert_eq!(layout.line(2, 0.0), [292.0, 136.0, 932.0, 160.0]);
        // `font-size = ` is 12 characters of 8 from 292 + 14; the dim line's `# ` moves it 2 more.
        assert_eq!(
            layout.value(layout.line(2, 0.0), &groups[0].rows[0]),
            [402.0, 136.0, 426.0, 160.0]
        );
        assert_eq!(
            layout.value(layout.line(6, 0.0), &groups[1].rows[0])[0],
            306.0 + 21.0 * 8.0
        );
        let v = view(&[], &groups);
        assert_eq!(layout.at(404.0, 150.0, &v), Some(Spot::Value(0, 0)));
        assert_eq!(layout.at(300.0, 150.0, &v), None);
        assert_eq!(layout.at(404.0, 130.0, &v), None);
        // "Open config file" is the side list's last entry, here its only one.
        let entry = layout.open_file(&[], Some(Page::Startup), 0.0);
        assert_eq!(entry[3] - entry[1], layout.entry);
        assert_eq!(layout.at(50.0, entry[1] + 4.0, &v), Some(Spot::OpenFile));
        // Seven lines end at 256, and the page at 640.
        assert_eq!(layout.most_scroll(7), 0.0);
        assert_eq!(layout.scrollbar(7, 0.0), None);
        assert_eq!(layout.most_scroll(30), 88.0 + 720.0 + 18.0 - 640.0);
        // The track runs 36 to 636 at the right; the thumb is the page's share of it, at the top, then the bottom.
        let (track, thumb) = layout.scrollbar(30, 0.0).unwrap();
        assert_eq!(track, [944.0, 36.0, 956.0, 636.0]);
        let size = 600.0 * 600.0 / (600.0 + 186.0);
        assert_eq!(thumb, [944.0, 36.0, 956.0, 36.0 + size]);
        assert_eq!(layout.scrollbar(30, 186.0).unwrap().1[3], 636.0);
        assert_eq!(layout.scroll_to(30, 636.0 - size), 186.0);
    }

    #[test]
    fn a_keybinds_value_is_its_keys() {
        let mut keys = row("keybind = ctrl+shift+t=new_tab", Control::Shortcut(String::new()), true);
        keys.change = Change::Keybind(Action::NewTab);
        assert_eq!(value(&keys), (10, 22));
        keys.line = "keybind = =new_tab".into();
        assert_eq!(value(&keys), (10, 10));
        assert_eq!(value(&row("bell-features = title", Control::Parts, true)), (16, 21));
    }

    #[test]
    fn an_editor_opens_under_its_value_or_over_it() {
        let layout = Layout::new(96, 960.0, 640.0, 32.0, 8.0);
        let choice = Control::Choice(vec!["a".into(), "b".into(), "c".into()], 0);
        let pop = layout.popover([300.0, 156.0, 340.0, 180.0], &choice, 0.0, Some(120.0), false);
        // 14 + 3 × 28 + 14 + 44 = 156 high, 381 wide (205 hint + 120+28 Remove + 28 pad) from 14 left of the value.
        assert_eq!(pop.rect, [286.0, 184.0, 667.0, 340.0]);
        assert_eq!(pop.items[1], [300.0, 226.0, 653.0, 254.0]);
        assert_eq!(pop.remove, Some([517.0, 296.0, 653.0, 340.0]));
        assert_eq!(pop.at(400.0, 230.0, &choice), Some(Spot::Item(1)));
        assert_eq!(pop.at(560.0, 310.0, &choice), Some(Spot::Remove));
        assert_eq!(pop.at(400.0, 310.0, &choice), Some(Spot::Inside));
        assert_eq!(pop.at(400.0, 350.0, &choice), None);
        // Low on the page it opens above; near the right it keeps inside (240 wide with no Remove link).
        let low = layout.popover([800.0, 500.0, 840.0, 524.0], &choice, 0.0, None, false);
        assert_eq!(low.rect, [706.0, 340.0, 946.0, 496.0]);
    }

    #[test]
    fn long_text_values_wrap_on_the_page_and_grow_the_field_with_error_band() {
        let layout = Layout::new(96, 960.0, 640.0, 32.0, 8.0);
        let long = r"command = %SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe ./llama-start.ps1";
        let r = row(long, Control::Text(long[10..].into()), true);
        let groups = [Group {
            title: "Command".into(),
            rows: vec![r],
        }];
        let (indent, wraps) = row_wraps(&groups[0].rows[0], 50);
        assert_eq!(indent, 10, "indents under `command = `");
        assert!(wraps.len() >= 2);
        // Narrow page with < 20 cols after prefix wraps line 0 to avail and continuations to indent 4.
        let wd = r"working-directory = C:\Users\example\projects\kurrilo";
        let narrow = row(wd, Control::Text(wd[20..].into()), false);
        let (n_indent, n_wraps) = row_wraps(&narrow, 36);
        assert_eq!(n_indent, 4);
        assert!(n_wraps.len() >= 2);
        assert!(narrow.line[n_wraps[0].clone()].chars().count() <= 36 - 22);
        let page_lines = lines(&groups, 50);
        assert!(page_lines.contains(&Line::Cont(0, 0, 1)));
        // Text field: 1 line = 44, 3 lines = 86, 8 lines capped at 5 = 130; error adds 28 below field.
        assert_eq!(layout.field_height(1), 44.0);
        assert_eq!(layout.field_height(3), 86.0);
        assert_eq!(layout.field_height(8), 130.0);
        let text = Control::Text("14px".into());
        let pop = layout.popover(
            [300.0, 156.0, 340.0, 180.0],
            &text,
            layout.field_height(1),
            Some(80.0),
            true,
        );
        assert_eq!(pop.at(350.0, pop.items[0][1] + 10.0, &text), Some(Spot::Field));
        let err = pop.error.expect("error band below field");
        assert_eq!(err[1], pop.items[0][3]);
        assert_eq!(err[3] - err[1], 28.0);
        assert_eq!(pop.footer[3] - pop.footer[1], 44.0);
    }

    #[test]
    fn the_line_builder_flows_its_chips() {
        let layout = Layout::new(96, 960.0, 640.0, 32.0, 8.0);
        // Columns of (612 - 20) / 3 = 197 from 300; boxes from 100 + 19, chips 6 inside.
        let built = layout.builder(
            [300.0, 100.0, 912.0],
            &[vec![120.0, 100.0], vec![], vec![50.0], vec![80.0; 9]],
        );
        assert_eq!(built.parts[0], [300.0, 119.0, 497.0, 189.0]);
        // The second doesn't fit beside the first in 197 - 12, so it wraps.
        assert_eq!(
            built.chips[0],
            [[306.0, 125.0, 426.0, 151.0], [306.0, 157.0, 406.0, 183.0]]
        );
        assert_eq!(built.chips[2], [[720.0, 125.0, 770.0, 151.0]]);
        assert_eq!(built.shelf, 201.0);
        // Seven of the tray's 80s fit in 612 at 86 apart.
        assert_eq!(built.chips[3][6], [816.0, 220.0, 896.0, 246.0]);
        assert_eq!(built.chips[3][7][1], 252.0);
        assert_eq!(built.preview, [300.0, 290.0, 912.0, 316.0]);
        assert_eq!(built.at(310.0, 160.0), Some(Spot::Chip(0, 1)));
        // Before the wrapped chip, after it, and in the empty middle.
        assert_eq!(built.drop(310.0, 160.0), Some((0, 1)));
        assert_eq!(built.drop(450.0, 160.0), Some((0, 2)));
        assert_eq!(built.drop(550.0, 150.0), Some((1, 0)));
        assert_eq!(built.drop(550.0, 250.0), None);
    }

    #[test]
    fn delete_profile_sidebar_row_and_modal_are_44_dips_and_hit_test() {
        let layout = Layout::new(96, 1200.0, 800.0, 32.0, 8.0);
        let nav = vec![
            Nav::Heading("profiles\\"),
            Nav::Page {
                label: "Plum".into(),
                page: Page::Profile(Some(0), kurrilo_config::settings::Section::Appearance),
                indent: 0,
                lines: 1,
            },
            Nav::DeleteProfile { reset_wsl: false },
            Nav::NewProfile,
        ];
        let chosen = Some(Page::Profile(Some(0), kurrilo_config::settings::Section::Appearance));
        let entries = layout.entries(&nav, chosen, 0.0);
        let del = entries[2];
        assert_eq!(layout.search()[3] - layout.search()[1], 44.0);
        assert_eq!(del[3] - del[1], 44.0);
        assert!(layout.active_card(&nav, chosen, 0.0).is_some());
        let mut view = view(&nav, &[]);
        view.chosen = chosen;
        assert_eq!(layout.at(del[0] + 40.0, del[1] + 22.0, &view), Some(Spot::Nav(2)));
        // Points inside the pinned footer never hit scrolled-under nav entries.
        assert_eq!(layout.at(40.0, layout.footer()[1] + 10.0, &view), None);

        let one = |n| std::iter::once(0..n).collect();
        let modal = layout.delete_modal(one(20), vec![0..50, 50..90], one(13), vec![], 124.0);
        assert_eq!(modal.rect[2] - modal.rect[0], 480.0);
        assert_eq!(modal.cancel[3] - modal.cancel[1], 44.0);
        assert_eq!(modal.confirm[3] - modal.confirm[1], 44.0);
        assert_eq!(
            modal.at(modal.cancel[0] + 10.0, modal.cancel[1] + 10.0),
            Spot::ModalCancel
        );
        assert_eq!(
            modal.at(modal.confirm[0] + 10.0, modal.confirm[1] + 10.0),
            Spot::ModalConfirm
        );
        assert_eq!(modal.at(modal.rect[0] + 10.0, modal.rect[1] + 10.0), Spot::Inside);
        assert_eq!(modal.at(10.0, 100.0), Spot::Scrim);

        let with_warn = layout.delete_modal(one(20), one(50), one(13), vec![0..40, 40..70], 124.0);
        assert!(with_warn.warn.is_some());
        assert!(with_warn.rect[3] - with_warn.rect[1] > modal.rect[3] - modal.rect[1]);
    }

    #[test]
    fn theme_picker_popover_uses_44_dip_rows_and_caps_at_six_visible() {
        let layout = Layout::new(96, 1200.0, 800.0, 32.0, 8.0);
        let swatch = |name: &str| kurrilo_config::themes::ThemeSwatch {
            name: name.into(),
            background: [0x1A, 0x1B, 0x26],
            foreground: [0xC0, 0xCA, 0xF5],
            accents: [
                [0xF7, 0x76, 0x8E],
                [0x9E, 0xCE, 0x6A],
                [0xE0, 0xAF, 0x68],
                [0x7A, 0xA2, 0xF7],
            ],
            custom: false,
        };
        let many = Control::Theme((0..10).map(|i| swatch(&format!("Theme {i}"))).collect());
        let anchor = layout.line(2, 0.0);
        let pop = layout.popover(anchor, &many, 0.0, Some(90.0), false);
        // 1 filter box + 6 visible theme rows.
        assert_eq!(pop.items.len(), 1 + MAX_THEME_ROWS);
        assert_eq!(pop.items[0][3] - pop.items[0][1], 44.0);
        assert_eq!(pop.items[1][3] - pop.items[1][1], 44.0);
        assert_eq!(pop.footer[3] - pop.footer[1], 44.0);
        // Scrollbar reserves 18 DIPs to the right of the theme rows, not the filter box.
        assert_eq!(pop.items[0][2] - pop.items[1][2], 18.0);
        assert_eq!(
            pop.at(pop.items[0][0] + 10.0, pop.items[0][1] + 10.0, &many),
            Some(Spot::Field)
        );
        assert_eq!(
            pop.at(pop.items[2][0] + 10.0, pop.items[2][1] + 10.0, &many),
            Some(Spot::Item(1))
        );
        // Scrollbar thumb and track hit-testing and drag-to-scroll.
        let track = pop.theme_track.unwrap();
        let thumb = pop.theme_thumb(10, 0, layout.dip).unwrap();
        assert_eq!(
            pop.theme_scrollbar_at(track[0] + 5.0, thumb[1] + 5.0, 10, 0, layout.dip),
            Some(Spot::ThemeThumb)
        );
        assert_eq!(
            pop.theme_scrollbar_at(track[0] + 5.0, track[3] - 5.0, 10, 0, layout.dip),
            Some(Spot::ThemeTrack)
        );
        assert_eq!(pop.theme_scroll_to(10, track[1], layout.dip), 0);
        assert_eq!(pop.theme_scroll_to(10, track[3], layout.dip), 4);
        // 0-match custom value still keeps 1 selectable 44-DIP row and no scrollbar.
        let empty = Control::Theme(Vec::new());
        let pop_empty = layout.popover(anchor, &empty, 0.0, None, false);
        assert_eq!(pop_empty.items.len(), 2);
        assert_eq!(pop_empty.items[1][3] - pop_empty.items[1][1], 44.0);
        assert_eq!(pop_empty.items[0][2], pop_empty.items[1][2]);
        assert!(pop_empty.theme_track.is_none());
    }

    #[test]
    fn toggle_and_choice_popovers_fit_content_without_excess_width() {
        let layout = Layout::new(96, 1000.0, 720.0, 32.0, 8.0);
        let anchor = layout.line(2, 0.0);
        let pop_default = layout.popover(anchor, &Control::Toggle(true), 0.0, None, false);
        let w_default = pop_default.rect[2] - pop_default.rect[0];
        assert!(w_default <= 260.0, "expected compact toggle popover, got {w_default}");
        assert!(w_default >= 230.0, "footer hint must fit, got {w_default}");

        let pop_remove = layout.popover(anchor, &Control::Toggle(false), 0.0, Some(140.0), false);
        let w_remove = pop_remove.rect[2] - pop_remove.rect[0];
        assert!(w_remove > w_default + 100.0 && w_remove <= 520.0);

        let long_choice = Control::Choice(
            vec!["short".into(), "a-very-long-option-name-that-needs-more-room".into()],
            0,
        );
        let pop_long = layout.popover(anchor, &long_choice, 0.0, None, false);
        let w_long = pop_long.rect[2] - pop_long.rect[0];
        assert!(w_long > w_default && w_long <= 520.0);

        let pop_shortcut = layout.popover(anchor, &Control::Shortcut("ctrl+,".into()), 0.0, None, false);
        let w_shortcut = pop_shortcut.rect[2] - pop_shortcut.rect[0];
        assert!(
            (290.0..=310.0).contains(&w_shortcut),
            "expected compact shortcut popover, got {w_shortcut}"
        );
        let pop_shortcut_rm = layout.popover(
            anchor,
            &Control::Shortcut("ctrl+shift+right".into()),
            0.0,
            Some(130.0),
            false,
        );
        let w_shortcut_rm = pop_shortcut_rm.rect[2] - pop_shortcut_rm.rect[0];
        assert!(w_shortcut_rm > w_shortcut && w_shortcut_rm <= 520.0);

        // Short text values (numbers/colours) stay compact; long commands expand up to 520 DIP.
        let pop_short_text = layout.popover(anchor, &Control::Text("#282C34".into()), 0.0, None, false);
        let w_short_text = pop_short_text.rect[2] - pop_short_text.rect[0];
        assert!(
            (280.0..=300.0).contains(&w_short_text),
            "expected compact short-text popover, got {w_short_text}"
        );
        let pop_long_text = layout.popover(
            anchor,
            &Control::Text(r"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoLogo".into()),
            0.0,
            None,
            false,
        );
        assert_eq!(pop_long_text.rect[2] - pop_long_text.rect[0], 520.0);

        // Font and Features popovers also stay compact when labels are short (leaving room for sample/footer).
        let pop_font = layout.popover(anchor, &Control::Font(vec!["Consolas".into()]), 0.0, None, false);
        assert!((370.0..=400.0).contains(&(pop_font.rect[2] - pop_font.rect[0])));
        let pop_feat = layout.popover(
            anchor,
            &Control::Features(vec![("title", "Show a dot on the tab", true)]),
            0.0,
            None,
            false,
        );
        assert!((pop_feat.rect[2] - pop_feat.rect[0]) <= 400.0);

        // Fractional DPI (125% and 150%) scales popovers smoothly and preserves footer hint room.
        for dpi in [120u32, 144] {
            let scale = dpi as f32 / 96.0;
            let scaled = Layout::new(dpi, 1200.0 * scale, 800.0 * scale, 32.0 * scale, 8.0 * scale);
            let a = scaled.line(2, 0.0);
            let p = scaled.popover(a, &Control::Toggle(true), 0.0, None, false);
            let inner = p.footer[2] - p.footer[0];
            assert!(inner >= 205.0 * scale - 1.0, "dpi {dpi}: inner {inner}");
            assert!((p.rect[2] - p.rect[0]) <= 260.0 * scale + 1.0);
            let pr = scaled.popover(a, &Control::Toggle(false), 0.0, Some(120.0 * scale), false);
            let hint_room = pr.remove.unwrap()[0] - pr.footer[0];
            assert!(hint_room >= 205.0 * scale - 1.0, "dpi {dpi}: hint_room {hint_room}");
        }
    }

    #[test]
    fn command_test_button_and_inline_status_band_layout_and_hit_test() {
        let layout = Layout::new(96, 1200.0, 800.0, 32.0, 8.0);
        let groups = vec![Group {
            title: "Shell".into(),
            rows: vec![
                Row {
                    label: "Command".into(),
                    about: "The shell's command line".into(),
                    line: "command = ssh badhost".into(),
                    control: Control::Text("ssh badhost".into()),
                    set: true,
                    change: Change::Key("command"),
                },
                Row {
                    label: "Folder".into(),
                    about: "Starting folder".into(),
                    line: "working-directory = ~".into(),
                    control: Control::Text("~".into()),
                    set: true,
                    change: Change::Key("working-directory"),
                },
            ],
        }];
        let status = CommandStatus::Error {
            headline: "Command exited with code 255".into(),
            detail: "ssh: Could not resolve hostname badhost".into(),
        };
        let page_lines = lines_with_status(&groups, layout.cols(), true);
        let btn = layout.test_command_rect(&page_lines, &groups, 0.0).unwrap();
        assert!(btn[3] - btn[1] >= 44.0, "Test button height < 44px");
        let band = layout.command_status_rect(&page_lines, 0.0).unwrap();
        let folder_idx = page_lines.iter().position(|l| *l == Line::Key(0, 1)).unwrap();
        let folder_y = layout.line(folder_idx, 0.0)[1];
        assert!(band[3] <= folder_y, "error band must not overlap Folder row below it");

        let mut v = view(&[], &groups);
        v.can_test_command = true;
        v.command_status = Some(&status);
        assert_eq!(layout.at(btn[0] + 4.0, btn[1] + 4.0, &v), Some(Spot::TestCommand));
    }

    #[test]
    fn settings_logo_hit_test() {
        let layout = Layout::new(96, 960.0, 640.0, 40.0, 9.0);
        let logo = layout.logo_rect();
        assert!(logo[2] - logo[0] >= 44.0, "logo target width < 44px");
        let v = view(&[], &[]);
        assert_eq!(
            layout.at((logo[0] + logo[2]) / 2.0, (logo[1] + logo[3]) / 2.0, &v),
            Some(Spot::Logo)
        );
        // Left side of the footer (the legend) is not the logo link.
        assert_eq!(layout.at(20.0, (logo[1] + logo[3]) / 2.0, &v), None);
    }
}
