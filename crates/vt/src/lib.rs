//! The terminal thread: owns libghostty-vt's `Terminal` (which is `!Send`) and turns its state into plain-data
//! [`Frame`]s for the UI thread.

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use kurrilo_config::Config;
use libghostty_vt::fmt::Formatter;
use libghostty_vt::kitty::graphics::ImageFormat;
use libghostty_vt::paste::{Options, Source};
use libghostty_vt::render::{
    CellIterator, CursorVisualStyle, Dirty, ImageIterator, ImageLayer, ImageProtocol, RenderState, RowIterator,
    Snapshot,
};
use libghostty_vt::screen::{CellContentTag, CellSemanticContent, CellWide, GridRef, Screen as Buffer, TrackedGridRef};
use libghostty_vt::search::{MatchBuffer, Search};
use libghostty_vt::selection::{SelectLineOptions, SelectWordOptions, Selection};
use libghostty_vt::style::{RgbColor, StyleColor, Underline};
use libghostty_vt::terminal::{
    ClipboardMime, ClipboardWriteError, Mode, Point, PointCoordinate, PointSpace, ProgramStatusKind,
    ProgramStatusState, ProgressState, PromptKind, SemanticPrompt, SemanticPromptKind, UnknownSequence,
};
use libghostty_vt::{Terminal, key, mouse};

mod grep;

pub use libghostty_vt::Error as VtError;
pub use libghostty_vt::terminal::ScrollViewport;
pub use libghostty_vt::unicode::codepoint_width;

pub type Rgb = [u8; 3];

/// Whether `text` can be pasted without asking: no line break (`\r`, `\n`, NEL, LS, PS), no C0/C1 control
/// characters other than `\t`, and no bracketed-paste escape (GHSA-4hwh-wx3w-3fqg).
pub fn paste_is_safe(text: &str) -> bool {
    libghostty_vt::paste::is_safe(text)
        && !text
            .chars()
            .any(|c| (c.is_control() && c != '\t') || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// One visible cell: its text (empty when blank or a wide character's spacer) and resolved colours.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub text: String,
    pub fg: Rgb,
    pub bg: Rgb,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    /// The text spans this cell and the next.
    pub wide: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CursorStyle {
    Block,
    Bar,
    Underline,
    Hollow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub style: CursorStyle,
    pub blinking: bool,
    /// Set by the program (OSC 12); otherwise draw in the cell's foreground.
    pub color: Option<Rgb>,
}

/// The visible screen. Unchanged rows are shared with the previous frame, so a renderer can skip them.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub cols: u16,
    pub rows: u16,
    pub lines: Vec<Arc<[Cell]>>,
    pub cursor: Option<Cursor>,
    pub background: Rgb,
    /// Set by the program (OSC 0 or 2).
    pub title: String,
    /// The folder the shell last reported (OSC 7's `file://host/path`, or a bare path), as it sent it but for bytes
    /// that aren't UTF-8 and anything past 2048 bytes.
    pub pwd: String,
    /// While searching, what it found.
    pub search: Option<Found>,
    /// How many times the bell has rung: a rise means it rang since the last frame seen.
    pub bells: u64,
    pub progress: Option<Progress>,
    /// How many notices the program has posted (OSC 9 or 777), counted like the bells, and the newest.
    pub notices: u64,
    pub notice: Option<Arc<Notice>>,
    /// The rows the selection covers, and on one row its cells.
    pub selected: Option<(u32, u16)>,
    /// Whether the program has asked for the mouse.
    pub mouse: bool,
    /// Whether the alternate screen buffer is active (e.g. fullscreen TUIs such as herdr, vim).
    pub alt: bool,
    /// The scrollback's rows, the view's first row among them, and the view's rows.
    pub scroll: (u64, u64, u64),
    /// Each prompt the shell marked (OSC 133), oldest first.
    pub marks: Vec<Prompt>,
    /// The finished commands whose prompt rows are in view: the row, and how each went.
    pub finished: Vec<(u16, Arc<Finished>)>,
    /// The first row is the prompt row of a command that started above the view (sticky header).
    pub header: Option<Header>,
    /// Find in Output: the command currently being searched.
    pub within: Option<String>,
    /// The newest finished command.
    pub last: Option<Arc<Finished>>,
    /// The folder the shell had reported when it drew its newest prompt (OSC 7 before OSC 133's prompt start), as
    /// sent, which a command's output can't change after; empty without shell integration.
    pub folder: String,
    /// The newest proven prompt's folder and its command's line, when the pane's secret proved that too.
    pub ran: Option<(String, String)>,
    /// How many copies were asked for, counted like the bells, the newest one's text, and whether kurrilo should show
    /// its own "Copied to clipboard" notice (false for an alternate-screen program's OSC 52, such as herdr, which
    /// draws its own).
    pub copies: u64,
    pub copied: Option<Arc<str>>,
    pub copy_notice: bool,
    /// What the program says it is doing (OSC 7501), and how many reports it has sent, counted like the bells.
    /// `root_status` / `root_reports` track unnamed (root) reports separately from named `statuses`.
    pub status: Option<Status>,
    pub reports: u64,
    pub root_status: Option<Status>,
    pub root_reports: u64,
    pub statuses: Arc<[Record]>,
    /// The Kitty graphics images on screen, in drawing order.
    pub images: Arc<[Image]>,
    /// What dragging the selection would carry.
    pub dragged: Option<Arc<Dragged>>,
    /// The ssh keys its shell reported at this prompt; `None` since a command started or ended.
    pub keys: Option<Arc<Keys>>,
}

/// The selection's text and, on one row, what decides whether it names a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dragged {
    pub text: String,
    /// Its first and last cells, column then row in the scrollback, in reading order.
    pub cells: [u32; 4],
    /// The folder the prompt just above reported, as sent; empty with none.
    pub report: String,
    /// That report came with the pane's secret.
    pub proven: bool,
    /// That prompt's command is the newest, it has finished, it only lists this computer's files, and the shell is back
    /// at a proven prompt with nothing running: only then are the rows below it this computer's.
    pub finished: bool,
    /// The OSC 8 link every selected cell carries.
    pub link: Option<String>,
    /// On one row of the screen `herdr` draws, run from the newest prompt and still running: every cell of the screen
    /// (a wide character's spacer empty), as it was when the selection's cells and text were last new, for finding
    /// herdr's pane at the drop.
    pub herdr: Option<Arc<Vec<Vec<String>>>>,
    /// The proven local command line that produced this remote prompt or command.
    pub via: Option<Arc<str>>,
}

/// A Kitty graphics image to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    /// Its pixels as 8-bit RGBA, shared while they don't change.
    pub pixels: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    /// Its top-left cell in the view, which may be outside it, and its offset in pixels inside that cell.
    pub cell: (i32, i32),
    pub offset: (u32, u32),
    /// Its size on screen in pixels, and the part of the image shown: x, y, width and height.
    pub size: (u32, u32),
    pub source: [u32; 4],
    pub layer: Layer,
}

/// Where an image goes among the cells' backgrounds and text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    BelowBackground,
    BelowText,
    AboveText,
}

/// The images a pane draws at most, the topmost kept: many tiny images would otherwise cost the window's thread a
/// texture each.
const MAX_IMAGES: usize = 256;

/// Kitty graphics storage per screen; Ghostty's is 320 MB, but panes multiply it and each has two screens.
pub const IMAGE_STORAGE: u64 = 64_000_000;

/// A notice a program posted, made safe to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

impl Notice {
    /// The longest title or body shown, in characters.
    const MAX: usize = 200;

    pub fn new(title: &[u8], body: &[u8]) -> Self {
        Self {
            title: plain(&String::from_utf8_lossy(title), Self::MAX),
            body: plain(&String::from_utf8_lossy(body), Self::MAX),
        }
    }
}

/// Text with its `%XX`s decoded; a `%` without two hex digits after it stays.
pub fn decoded(path: &str) -> Vec<u8> {
    let (bytes, mut decoded, mut i) = (path.as_bytes(), Vec::new(), 0);
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .filter(|h| h.iter().all(u8::is_ascii_hexdigit))
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                decoded.push(b);
                i += 3;
            }
            (b, _) => {
                decoded.push(b);
                i += 1;
            }
        }
    }
    decoded
}

/// The ssh keys a shell reported at its prompt: how many the agent holds, and at most 8 of their names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub count: u32,
    pub names: Vec<String>,
}

/// `OSC 6974 ; count ; names`, the names comma-separated and %-encoded, from whatever the pane printed: so each is
/// made plain, and those that come to nothing are dropped.
fn keys_report(content: &[u8]) -> Option<Keys> {
    let rest = std::str::from_utf8(content.strip_prefix(b"6974;")?).ok()?;
    let (count, names) = rest.split_once(';')?;
    let names: Vec<String> = names
        .split(',')
        .map(|n| plain(&String::from_utf8_lossy(&decoded(n)), 64))
        .filter(|n| !n.is_empty())
        .take(8)
        .collect();
    let count = count.parse::<u32>().ok()?.max(names.len() as u32);
    Some(Keys { count, names })
}

/// Text from a program made fit for the window's own text, at most `max` characters on one line: anything not
/// [`shown`] and every run of spaces of any kind becomes one space, so the text can't break the line or hide or
/// reorder what follows it. At most 4 of the common combining marks stack in a row; other scripts' marks aren't
/// counted, and the window clips its text to its box for those.
pub fn plain(text: &str, max: usize) -> String {
    let (mut out, mut count, mut marks, mut space) = (String::new(), 0, 0, false);
    for c in text.chars() {
        if c.is_whitespace() || !shown(c) {
            space = !out.is_empty();
            continue;
        }
        marks = if combining(c) {
            marks + 1
        } else if c.is_alphanumeric() || c.is_ascii_punctuation() {
            0
        } else {
            marks
        };
        if marks > 4 {
            continue;
        }
        if count + usize::from(space) + 1 > max {
            break;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
            count += 1;
        }
        out.push(c);
        count += 1;
    }
    out
}

/// Whether a character can go into the window's own text: not a control, an invisible format character (Unicode's
/// Cf: direction marks, zero-width joiners, tags and the like), an invisible Hangul filler or another invisible
/// character Unicode says to ignore (variation selectors and the like), which could make two names look the same.
pub fn shown(c: char) -> bool {
    !c.is_control()
        && !matches!(c,
            '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}' | '\u{0890}'..='\u{0891}'
            | '\u{08E2}' | '\u{115F}'..='\u{1160}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}' | '\u{110BD}' | '\u{110CD}' | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}' | '\u{034F}' | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}' | '\u{FE00}'..='\u{FE0F}' | '\u{2065}' | '\u{E0000}'..='\u{E0FFF}')
}

/// The common combining marks.
fn combining(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{0591}'..='\u{05C7}' | '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}' | '\u{FE20}'..='\u{FE2F}')
}

/// What a program says it is doing (OSC 7501): its record that most needs you.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub doing: Doing,
    /// Made plain; empty when it didn't say.
    pub message: String,
}

/// In the order of how much it needs you.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doing {
    /// It can't go on without you.
    Blocked(Need),
    /// From 0 to 100 when it says.
    Working(Option<u8>),
    Error,
    Done,
}

/// What a blocked program needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    Permission,
    Question,
    SignIn,
    Unsaid,
}

/// A named OSC 7501 status record (`id` non-empty after [`plain`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Made plain and capped at 24 characters (with `…` if truncated).
    pub id: String,
    pub doing: Doing,
    /// Made plain; empty when it didn't say.
    pub message: String,
    /// Monotonic per-pane report number when this record was last updated.
    pub seq: u64,
}

fn plain_id(raw: &[u8]) -> String {
    let s = plain(&String::from_utf8_lossy(raw), 25);
    if s.chars().count() > 24 {
        let mut out: String = s.chars().take(24).collect();
        out.push('…');
        out
    } else {
        s
    }
}

/// A program's status records (OSC 7501), one per id, the least recently reported first. Idle records aren't kept:
/// they show nothing.
struct Records {
    entries: Vec<(Vec<u8>, Status, u64)>,
    named: Arc<[Record]>,
}

impl Default for Records {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            named: Arc::from([]),
        }
    }
}

impl Records {
    /// The spec's limit, at least 64.
    const MAX: usize = 256;

    /// A report replaces its record; `None` removes it. A clear removes the record and every one beneath it.
    fn report(&mut self, id: &[u8], status: Option<Status>, clear: bool, seq: u64) {
        self.entries.retain(|(key, _, _)| {
            let beneath = clear
                && key
                    .strip_prefix(id)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/"));
            key != id && !(clear && (id.is_empty() || beneath))
        });
        if let Some(status) = status {
            if self.entries.len() == Self::MAX {
                self.entries.remove(0);
            }
            self.entries.push((id.to_vec(), status, seq));
        }
        self.rebuild_named();
    }

    /// A new prompt: the program has gone, but what it finished or failed waits to be seen.
    fn prompt(&mut self) {
        let before = self.entries.len();
        self.entries
            .retain(|(_, s, _)| matches!(s.doing, Doing::Error | Doing::Done));
        if self.entries.len() != before {
            self.rebuild_named();
        }
    }

    /// The record that most needs you, the newest of equals.
    fn status(&self) -> Option<Status> {
        self.entries
            .iter()
            .rev()
            .min_by_key(|(_, s, _)| s.doing)
            .map(|(_, s, _)| s.clone())
    }

    /// The unnamed root record (`id == ""`), if any.
    fn root_status(&self) -> Option<Status> {
        self.entries
            .iter()
            .rev()
            .find(|(key, _, _)| key.is_empty())
            .map(|(_, s, _)| s.clone())
    }

    /// Active named records (`!id.is_empty()`), ordered most urgent first then newest.
    fn named(&self) -> Arc<[Record]> {
        Arc::clone(&self.named)
    }

    fn rebuild_named(&mut self) {
        let mut out: Vec<Record> = self
            .entries
            .iter()
            .filter_map(|(key, status, seq)| {
                let id = plain_id(key);
                (!id.is_empty()).then(|| Record {
                    id,
                    doing: status.doing,
                    message: status.message.clone(),
                    seq: *seq,
                })
            })
            .collect();
        out.sort_by_key(|r| (r.doing, std::cmp::Reverse(r.seq)));
        self.named = Arc::from(out);
    }
}

/// What the program last said of its progress (OSC 9;4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// From 0 to 100; `None` when the program can't say.
    pub percent: Option<u8>,
    pub error: bool,
}

impl Frame {
    /// The screen as text, one line per row, trailing blanks trimmed.
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|row| {
                let line: String = row
                    .iter()
                    .map(|c| if c.text.is_empty() { " " } else { &c.text })
                    .collect();
                line.trim_end().to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub enum Event {
    /// Bytes the child wrote to the pty.
    Output(Vec<u8>),
    /// Bytes to send to the child (typed input).
    Input(Vec<u8>),
    Key(KeyPress),
    Mouse(MouseInput),
    /// Copy the selection; the text comes back on a frame.
    Copy,
    /// Select what the newest command in view printed.
    SelectOutput,
    /// Clipboard text the user has already agreed to paste, even if not [`paste_is_safe`].
    Paste(String),
    Resize {
        cols: u16,
        rows: u16,
        cell_width: u32,
        cell_height: u32,
    },
    /// The config was reloaded: apply its colours.
    Config(Box<Config>),
    /// The mouse wheel turned this many rows; up is negative.
    Wheel(isize),
    /// Move the view through the scrollback.
    Scroll(ScrollViewport),
    Find(Find),
    /// A script's request through the Control API.
    Control(Asked),
    /// Something done with one command: the one whose mark has this id, or with none the newest whose prompt
    /// is in view.
    Block(Option<u64>, Block),
}

/// A request from a script, answered on `reply` unless its client has given up by `deadline`.
#[derive(Debug)]
pub struct Asked {
    pub ask: Ask,
    pub deadline: Instant,
    pub reply: Sender<Result<String, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// At most the last `lines` lines.
    Read { what: Read, lines: usize },
    /// Pasted as a script's text, then a carriage return with `enter`.
    Send { text: String, enter: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// The rows in view.
    Screen,
    Scrollback,
    /// What the newest finished command printed.
    LastOutput,
}

/// The most a read gives: lines, and bytes.
pub const READ_LINES: usize = 10_000;
const READ_BYTES: usize = 4 << 20;

/// A key pressed, held or let go, for libghostty's key encoder, which knows the modes the program has asked for
///.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPress {
    /// Windows' scan code, `0xE0xx` for an extended key.
    pub scan: u16,
    pub action: KeyAction,
    /// [`kurrilo_config::keybind`]'s `SHIFT`, `CTRL`, `ALT` and `SUPER` held, and those the text used up.
    pub mods: u8,
    pub consumed: u8,
    pub caps_lock: bool,
    pub num_lock: bool,
    /// What the key types for the layout, before Ctrl changes it; never a control character.
    pub text: Option<String>,
    /// What it types without Shift.
    pub unshifted: Option<char>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    Press,
    Repeat,
    Release,
}

/// A command the shell ran, as it reported it (OSC 133): the line, how long it took and its exit code. The shell, or
/// any program, sends these, so they are only shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub command: String,
    pub took: Duration,
    pub exit: Option<i32>,
}

/// What a search found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// The chosen match, counting from 1 at the newest; how many; and whether there are more than were counted.
    Matches(Option<usize>, usize, bool),
    /// The regular expression doesn't compile.
    BadPattern,
}

/// The command whose prompt row is pinned over the first row in view.
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    /// The prompt's row in the scrollback.
    pub row: u64,
    pub finished: Option<Arc<Finished>>,
    /// Running since, until it finishes.
    pub since: Option<Instant>,
}

/// A prompt the shell marked, for the scrollbar and the command's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// Never reused in the pane, so an action names this mark and no other.
    pub id: u64,
    /// Its row in the scrollback.
    pub row: u64,
    pub failed: bool,
    pub bookmarked: bool,
    /// A command ran from it, so it may have output.
    pub ran: bool,
    /// The shell reported its whole line.
    pub line: bool,
    /// And that line can go back on the prompt: [`can_rerun`].
    pub rerun: bool,
}

/// What can be done with one command, named by its mark's id, or, with none, the newest command whose prompt
/// is in view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    CopyCommand,
    CopyOutput,
    Rerun,
    Bookmark,
}

/// The longest command line kept for Copy Command and Rerun: a longer one is cut, so it is neither.
const LINE: usize = 4096;

/// Whether a command line the shell reported can go back on the prompt: it shows as itself, every character
/// [`shown`] and the only space a plain one, so no line break, control or invisible character can hide in it.
/// At most 4 combining marks stack, as in [`plain`].
pub fn rerun_safe(line: &str) -> bool {
    let mut marks = 0;
    !line.is_empty()
        && line.chars().all(|c| {
            marks = if combining(c) { marks + 1 } else { 0 };
            marks <= 4 && (c == ' ' || shown(c) && !c.is_whitespace())
        })
}

/// Whether a line this many cells wide can go back on the prompt: short enough to be read whole above the prompt's
/// row, not scrolled off the top.
fn can_rerun(terminal: &Terminal, width: usize) -> Result<bool, VtError> {
    Ok(width <= usize::from(terminal.cols()?) * usize::from(terminal.rows()?.saturating_sub(1)))
}

/// A primary prompt, followed through scrollback pruning and reflow, and its command once it runs.
struct Mark {
    id: u64,
    at: TrackedGridRef,
    folder: String,
    command: Option<(String, Instant)>,
    /// The command's whole line as the shell sent it, and its width in cells, only when it is [`rerun_safe`] and no
    /// longer than [`LINE`]: what Copy Command and Rerun use. Measured once, as marks are drawn every frame.
    line: Option<(String, usize)>,
    finished: Option<Arc<Finished>>,
    bookmarked: bool,
    /// Its folder came with the pane's secret.
    proven: bool,
    /// Its command's line as the shell sent it, when the pane's secret came just before it.
    ran: Option<String>,
    /// The proven local command line running when this unproven prompt arrived.
    via: Option<Arc<str>>,
    /// Its command only lists this computer's files ([`lists_here`]), judged on the whole line.
    local: bool,
}

/// The newest prompts kept.
const MARKS: usize = 1000;

/// What the shell said about a prompt or command; `proof` is the folder URL the shell sent with the pane's secret since
/// the last prompt.
fn mark(
    marks: &mut VecDeque<Mark>,
    proven_via: &mut Option<Arc<str>>,
    terminal: &Terminal,
    event: SemanticPrompt,
    proof: Option<Vec<u8>>,
) -> Result<(), VtError> {
    match event.kind()? {
        SemanticPromptKind::PromptStart if matches!(event.prompt_kind(), Ok(PromptKind::Primary)) => {
            // Any non-"C" secret proof comes from the local shell drawing a new prompt (even if a theme overwrote
            // OSC 7), so clear the prior proven command before recording the new mark.
            if proof.as_deref().is_some_and(|p| p != b"C") {
                *proven_via = None;
            }
            let id = marks.back().map_or(0, |m| m.id + 1);
            let y = u32::from(terminal.cursor_y()?);
            let at = terminal.track_grid_ref(Point::Active(PointCoordinate { x: 0, y }))?;
            // A prompt that marks itself as well as the integration does is one mark.
            let row = |at: &TrackedGridRef| match at.snapshot(terminal)? {
                Some(r) => Ok::<_, VtError>(terminal.point_from_grid_ref(&r, PointSpace::Screen)?.map(|p| p.y)),
                None => Ok(None),
            };
            if let Some(last) = marks.back()
                && last.command.is_none()
                && row(&last.at)? == row(&at)?
            {
                marks.pop_back();
            }
            let pwd = terminal.pwd()?;
            let proven = proof.is_some_and(|url| url == pwd);
            marks.push_back(Mark {
                id,
                at,
                folder: String::from_utf8_lossy(&pwd[..pwd.len().min(2048)]).into_owned(),
                command: None,
                line: None,
                finished: None,
                bookmarked: false,
                proven,
                ran: None,
                via: (!proven).then(|| proven_via.clone()).flatten(),
                local: false,
            });
            if marks.len() > MARKS {
                marks.pop_front();
            }
        }
        // The first command line a prompt gets is its own: a later one is printed output's, which can't rewrite it.
        SemanticPromptKind::OutputStart => {
            let line = event.command();
            let proven_c = proof.as_deref() == Some(b"C");
            if proven_c {
                // Unconditionally update (or clear on empty/hidden commands) so a stale proven command never leaks
                // across an unproven local prompt.
                *proven_via = std::str::from_utf8(line).ok().filter(|s| !s.is_empty()).map(Arc::from);
            }
            if let Some(mark) = marks.back_mut().filter(|m| m.command.is_none()) {
                if proven_c {
                    mark.ran = String::from_utf8(line.to_vec()).ok();
                    if !mark.proven {
                        mark.via = proven_via.clone();
                    }
                }
                mark.command = Some((plain(&String::from_utf8_lossy(line), 200), Instant::now()));
                // Not UTF-8 is not the line it says. A line that doesn't show as itself isn't copied either: it could
                // run something unseen where it is pasted.
                mark.line = std::str::from_utf8(line)
                    .ok()
                    .filter(|l| l.len() <= LINE && rerun_safe(l))
                    .map(|l| {
                        (
                            l.into(),
                            l.chars().map(|c| usize::from(codepoint_width(c).max(1))).sum(),
                        )
                    });
                mark.local = std::str::from_utf8(line).is_ok_and(lists_here);
                mark.finished = None;
            }
        }
        // An end with no command since the prompt, as for an empty line, is no command.
        SemanticPromptKind::CommandEnd => {
            if let Some(mark) = marks.back_mut()
                && mark.finished.is_none()
                && let Some((command, started)) = &mark.command
            {
                mark.finished = Some(Arc::new(Finished {
                    command: command.clone(),
                    took: started.elapsed(),
                    exit: event.exit_code(),
                }));
            }
        }
        _ => {}
    }
    Ok(())
}

/// Copies the shell's newest folder and newest proven command onto `frame` (shared by normal and held frames).
fn mark_place(frame: &mut Frame, marks: &VecDeque<Mark>) {
    frame.folder = marks.back().map_or(String::new(), |m| m.folder.clone());
    frame.ran = marks
        .iter()
        .rev()
        .find(|m| m.proven)
        .and_then(|m| Some((m.folder.clone(), m.ran.clone()?)));
}

/// The marks' rows for the scrollbar, the finished commands in view, and the newest.
fn place_marks(frame: &mut Frame, terminal: &Terminal, marks: &VecDeque<Mark>) -> Result<(), VtError> {
    mark_place(frame, marks);
    // The marks are on the main screen.
    if terminal.active_screen()? == Buffer::Alternate {
        return Ok(());
    }
    let (total, top, rows) = frame.scroll;
    for mark in marks {
        let Some(at) = mark.at.snapshot(terminal)? else {
            continue;
        };
        let Some(at) = terminal.point_from_grid_ref(&at, PointSpace::Screen)? else {
            continue;
        };
        let y = u64::from(at.y);
        frame.marks.push(Prompt {
            id: mark.id,
            row: y,
            failed: mark.finished.as_ref().is_some_and(|f| f.exit.is_some_and(|e| e != 0)),
            bookmarked: mark.bookmarked,
            ran: mark.command.is_some(),
            line: mark.line.is_some(),
            rerun: match mark.line {
                Some((_, width)) => can_rerun(terminal, width)?,
                None => false,
            },
        });
        if let Some(finished) = &mark.finished
            && (top..top + rows).contains(&y)
            && typed_or_prompt(terminal, at.y, total)?
        {
            frame.finished.push(((y - top) as u16, finished.clone()));
        }
    }
    frame.last = marks.iter().rev().find_map(|m| m.finished.clone());
    Ok(())
}

/// Whether the prompt's row, or the next for a prompt that starts with a new line, still holds prompt or typed text: a
/// program that cleared or wrote over it (a `clear`, a redraw) took its command's badge with it.
fn typed_or_prompt(terminal: &Terminal, y: u32, total: u64) -> Result<bool, VtError> {
    for y in (y..y + 2).filter(|&y| u64::from(y) < total) {
        for x in 0..terminal.cols()? {
            let cell = terminal.grid_ref(Point::Screen(PointCoordinate { x, y }))?.cell()?;
            if cell.semantic_content()? != CellSemanticContent::Output {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Scrolled back, when the first row in view is a command's output and its prompt is above the view, puts the prompt row there, its
/// default background a step lighter. `pinned` keeps the last such row, so an unchanged one is not drawn again.
fn pin(
    frame: &mut Frame,
    terminal: &Terminal,
    marks: &VecDeque<Mark>,
    pinned: &mut Option<Arc<[Cell]>>,
) -> Result<(), VtError> {
    let (total, top, rows) = frame.scroll;
    // Only scrolled back: at the bottom the first row is live, a pager's first line or a question being asked.
    if top + rows >= total {
        return Ok(());
    }
    let Some(i) = frame.marks.iter().rposition(|m| m.row < top) else {
        return Ok(());
    };
    let (prompt, next) = (frame.marks[i], frame.marks.get(i + 1));
    let Some(mark) = marks
        .iter()
        .find(|m| m.id == prompt.id)
        .filter(|_| prompt.ran && next.is_none_or(|n| n.row > top))
    else {
        return Ok(());
    };
    let palette = terminal.color_palette()?;
    let (fg0, bg0) = (terminal.fg_color()?.map_or([255; 3], rgb), frame.background);
    let lifted = bg0.map(|c| {
        if bg0.iter().map(|&c| u32::from(c)).sum::<u32>() < 383 {
            c.saturating_add(8)
        } else {
            c.saturating_sub(8)
        }
    });
    let colour = |c, or| match c {
        StyleColor::None => or,
        StyleColor::Palette(i) => rgb(palette.get(i)),
        StyleColor::Rgb(c) => rgb(c),
    };
    let mut chars = ['\0'; 16];
    let mut line = Vec::with_capacity(usize::from(frame.cols));
    for x in 0..frame.cols {
        let at = terminal.grid_ref(Point::Screen(PointCoordinate {
            x,
            y: prompt.row as u32,
        }))?;
        let (cell, style) = (at.cell()?, at.style()?);
        let mut bg = match cell.content_tag()? {
            CellContentTag::BgColorPalette => rgb(palette.get(cell.bg_color_palette()?)),
            CellContentTag::BgColorRgb => rgb(cell.bg_color_rgb()?),
            _ => colour(style.bg_color, bg0),
        };
        let mut fg = colour(style.fg_color, fg0);
        if style.inverse {
            std::mem::swap(&mut fg, &mut bg);
        }
        if bg == bg0 {
            bg = lifted;
        }
        // A cluster of more than 16 codepoints is left blank.
        let n = if style.invisible {
            0
        } else {
            at.graphemes(&mut chars).unwrap_or(0)
        };
        line.push(Cell {
            text: chars[..n].iter().collect(),
            fg: if style.faint { mix(fg, bg) } else { fg },
            bg,
            bold: style.bold,
            italic: style.italic,
            underline: style.underline != Underline::None,
            strikethrough: style.strikethrough,
            wide: cell.wide()? == CellWide::Wide,
        });
    }
    let line: Arc<[Cell]> = line.into();
    let line = pinned.take().filter(|old| *old == line).unwrap_or(line);
    *pinned = Some(line.clone());
    frame.lines[0] = line;
    frame.header = Some(Header {
        row: prompt.row,
        finished: mark.finished.clone(),
        since: mark.command.as_ref().filter(|_| mark.finished.is_none()).map(|c| c.1),
    });
    Ok(())
}

/// A command line that only lists or reads this computer's files: a known command, one of it, nothing the shell
/// would expand. Anything else may print another computer's names (`ssh`, `Enter-PSSession`, a wrapper).
fn lists_here(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    let known = [
        "ls",
        "dir",
        "gci",
        "get-childitem",
        "tree",
        "find",
        "fd",
        "git",
        "rg",
        "grep",
        "findstr",
        "sls",
        "select-string",
        "cat",
        "type",
        "gc",
        "get-content",
        "head",
        "tail",
        "du",
        "stat",
        "wc",
    ];
    known.contains(&first.as_str())
        && !line.contains(['\n', '\r', ';', '&', '|', '$', '`', '(', ')', '{', '}', '<', '>'])
}

/// Equal, taking as long whatever the bytes, so a program can't learn the secret a byte at a time.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// The selection's text, kept in `last` while a selection over several rows stays put, and on one row the prompt
/// above it and its link.
fn dragged(
    terminal: &Terminal,
    marks: &VecDeque<Mark>,
    proven_via: Option<&Arc<str>>,
    last: &mut Option<([u32; 4], Arc<Dragged>)>,
) -> Result<Option<Arc<Dragged>>, VtError> {
    let Some(selection) = terminal.selection()? else {
        *last = None;
        return Ok(None);
    };
    let at = |r| terminal.point_from_grid_ref(r, PointSpace::Screen);
    let (Some(a), Some(b)) = (at(&selection.start())?, at(&selection.end())?) else {
        return Ok(None);
    };
    let (a, b) = if (a.y, a.x) <= (b.y, b.x) { (a, b) } else { (b, a) };
    let key = [a.x.into(), a.y, b.x.into(), b.y];
    if a.y != b.y
        && let Some((k, d)) = last
        && *k == key
    {
        return Ok(Some(d.clone()));
    }
    let Some(mut formatter) = Formatter::new_selection(terminal)? else {
        return Ok(None);
    };
    let mut dragged = Dragged {
        text: String::from_utf8_lossy(&formatter.set_unwrap(true)?.format_alloc(None)?).into_owned(),
        cells: key,
        ..Dragged::default()
    };
    let mark_via = |m: &Mark| match &m.ran {
        Some(r) => (!r.is_empty()).then(|| Arc::from(r.as_str())),
        None => m.via.clone(),
    };
    // Prompts are on the main screen.
    if a.y == b.y && terminal.active_screen()? == Buffer::Primary {
        for (i, mark) in marks.iter().enumerate().rev() {
            let Some(at) = mark.at.snapshot(terminal)? else {
                continue;
            };
            if terminal
                .point_from_grid_ref(&at, PointSpace::Screen)?
                .is_some_and(|p| p.y <= a.y)
            {
                (dragged.report, dragged.proven, dragged.via) = (mark.folder.clone(), mark.proven, mark_via(mark));
                // Any program can send 133;D, but only the shell proves its next prompt.
                let back = marks.back().is_some_and(|m| m.proven && m.command.is_none());
                dragged.finished = i + 2 == marks.len() && back && mark.local && mark.finished.is_some();
                break;
            }
        }
        let mut links = (a.x..=b.x).map(|x| {
            let mut buf = [0; 2048];
            let cell = terminal.grid_ref(Point::Screen(PointCoordinate { x, y: a.y }))?;
            match cell.hyperlink_uri(&mut buf) {
                Ok(n) => Ok::<_, VtError>(String::from_utf8(buf[..n].to_vec()).ok().filter(|l| !l.is_empty())),
                Err(VtError::OutOfSpace { .. }) => Ok(None),
                Err(e) => Err(e),
            }
        });
        let first = links.next().transpose()?.flatten();
        // A link too long for the buffer is no link.
        if links.try_fold(true, |same, l| l.map(|l| same && l == first))? {
            dragged.link = first;
        }
    } else if a.y == b.y {
        // Alternate screen (e.g. herdr over SSH): capture the screen and prompt/SSH provenance without
        // requiring `cmdline_url=herdr` (which is absent under HISTCONTROL=ignoreboth, `ssh -t`, or profile commands).
        // Always use `proven_via` directly so a cleared local proof never resurrects a stale `marks.back().ran`.
        if let Some(mark) = marks.back() {
            (dragged.report, dragged.proven) = (mark.folder.clone(), mark.proven);
        }
        dragged.via = proven_via.cloned();
        // Copied once for each selection, not each frame: the screen as it was when this was selected, kept while its
        // cells and text are unchanged.
        dragged.herdr = match last {
            Some((k, d)) if *k == key && d.text == dragged.text && d.herdr.is_some() => d.herdr.clone(),
            _ => Some(Arc::new(cells(terminal)?)),
        };
    }
    let dragged = Arc::new(dragged);
    *last = Some((key, dragged.clone()));
    Ok(Some(dragged))
}

/// Every cell of the screen in use, row by row: its text, a space when empty, and nothing for a wide character's
/// spacer after it.
fn cells(terminal: &Terminal) -> Result<Vec<Vec<String>>, VtError> {
    let (cols, rows, mut chars) = (terminal.cols()?, terminal.rows()?, ['\0'; 16]);
    (0..u32::from(rows))
        .map(|y| {
            (0..cols)
                .map(|x| {
                    let at = terminal.grid_ref(Point::Screen(PointCoordinate { x, y }))?;
                    Ok(match (at.cell()?.wide()?, at.graphemes(&mut chars).unwrap_or(0)) {
                        (CellWide::SpacerTail, _) => String::new(),
                        (_, 0) => " ".into(),
                        (_, n) => chars[..n].iter().collect(),
                    })
                })
                .collect()
        })
        .collect()
}

/// The mark with this id, or with none the newest command whose prompt is in view.
fn block(terminal: &Terminal, marks: &VecDeque<Mark>, id: Option<u64>) -> Result<Option<usize>, VtError> {
    let bar = terminal.scrollbar()?;
    for (i, mark) in marks.iter().enumerate().rev() {
        let Some(at) = mark.at.snapshot(terminal)? else {
            continue;
        };
        let Some(at) = terminal.point_from_grid_ref(&at, PointSpace::Screen)? else {
            continue;
        };
        let y = u64::from(at.y);
        if id.map_or(mark.command.is_some() && y < bar.offset + bar.len, |id| id == mark.id) {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

/// Selects what the newest command in view printed.
fn select_output(terminal: &Terminal, marks: &VecDeque<Mark>) -> Result<(), VtError> {
    let bar = terminal.scrollbar()?;
    let in_view = |m: &Mark, y: u32| m.command.is_some() && u64::from(y) < bar.offset + bar.len;
    let running = marks
        .iter()
        .rev()
        .find(|m| m.command.is_some())
        .filter(|m| m.finished.is_none());
    let chosen = match running.map(|m| typed_output(terminal, m)).transpose()?.flatten() {
        Some(chosen) => chosen,
        None => output(terminal, marks, in_view)?,
    };
    if let Some(output) = chosen {
        terminal.set_selection(Some(&output))?;
    }
    Ok(())
}

/// Under a command still running that gives prompts of its own (ssh), the shell's marks know nothing of what is typed
/// there; so when the cursor sits after such a prompt (ending `$ `, `# `, `> `, `% ` or `❯ `), the output is the rows
/// between the nearest row above that starts with the same name (`alice@server` of `alice@server:~$`) and the
/// cursor's, or nothing when there is none: never the whole session. `None` when the cursor isn't after a prompt, as
/// while a build prints.
fn typed_output<'t>(terminal: &'t Terminal, running: &Mark) -> Result<Option<Option<Selection<'t>>>, VtError> {
    let screen = |at: &GridRef| Ok::<_, VtError>(terminal.point_from_grid_ref(at, PointSpace::Screen)?.map(|p| p.y));
    // The first row below the running command's, or the oldest kept when it has scrolled away.
    let top = match running.at.snapshot(terminal)? {
        Some(at) => screen(&at)?.map(|y| y + 1),
        None => Some(0),
    };
    let (x, y) = (terminal.cursor_x()?, u32::from(terminal.cursor_y()?));
    let (Some(top), Some(mut cursor)) = (
        top,
        screen(&terminal.grid_ref(Point::Active(PointCoordinate { x: 0, y }))?)?,
    ) else {
        return Ok(None);
    };
    let at = |x, y| terminal.grid_ref(Point::Screen(PointCoordinate { x, y }));
    let mut chars = ['\0'; 16];
    let mut text = |y, to| -> Result<String, VtError> {
        let mut line = String::new();
        for x in 0..to {
            let n = at(x, y)?.graphemes(&mut chars).unwrap_or(0);
            line.extend(if n == 0 { &[' '][..] } else { &chars[..n] });
        }
        Ok(line)
    };
    let typed = text(cursor, x)?;
    if !["$ ", "# ", "> ", "% ", "❯ "].iter().any(|end| typed.ends_with(end)) {
        return Ok(None);
    }
    let wrapped = |y| -> Result<bool, VtError> { at(0, y)?.row()?.is_wrap_continuation() };
    // The prompt's first row, as a narrow pane wraps it.
    while cursor > top && wrapped(cursor)? {
        cursor -= 1;
    }
    let cols = terminal.cols()?;
    let prompt = text(cursor, cols)?;
    let name = prompt
        .split([' ', ':', '~', '/', '$', '#', '>', '%'])
        .next()
        .unwrap_or("");
    let width = name.chars().count();
    if width < 2 {
        return Ok(None);
    }
    for y in (top..cursor).rev() {
        if !wrapped(y)? && text(y, width as u16)?.starts_with(name) {
            let mut from = y + 1;
            while from < cursor && wrapped(from)? {
                from += 1;
            }
            return Ok(Some(match from < cursor {
                true => Some(Selection::new(at(0, from)?, at(cols - 1, cursor - 1)?, false)),
                false => None,
            }));
        }
    }
    Ok(Some(None))
}

/// On an alternate-screen multiplexer (`herdr`, `tmux`, `zellij`), copies the last command's visible output
/// inside the focused pane bounded by box-drawing borders and scrollbars around the cursor, using prompt
/// matching. Returns `None` if the cursor is not at a shell prompt or no previous matching prompt is in view.
fn alt_pane_output(terminal: &Terminal) -> Result<Option<String>, VtError> {
    let (cols, rows) = (terminal.cols()?, terminal.rows()?);
    let (cx, cy) = (terminal.cursor_x()?, terminal.cursor_y()?);
    if cols == 0 || rows == 0 || cy >= rows {
        return Ok(None);
    }
    let cx = cx.min(cols);
    let mut chars = ['\0'; 16];
    let mut cell_char = |x: u16, y: u16| -> Result<Option<char>, VtError> {
        let r = terminal.grid_ref(Point::Active(PointCoordinate { x, y: u32::from(y) }))?;
        let n = r.graphemes(&mut chars).unwrap_or(0);
        Ok((n == 1).then_some(chars[0]))
    };
    let is_vborder = |c: Option<char>| {
        matches!(
            c,
            Some(
                '│' | '┃'
                    | '║'
                    | '├'
                    | '┤'
                    | '┣'
                    | '┫'
                    | '╠'
                    | '╣'
                    | '╟'
                    | '╢'
                    | '╞'
                    | '╡'
                    | '┼'
                    | '╋'
                    | '╬'
            )
        )
    };
    let is_hborder = |c: Option<char>| {
        matches!(
            c,
            Some(
                '─' | '━'
                    | '═'
                    | '┌'
                    | '┐'
                    | '╭'
                    | '╮'
                    | '╔'
                    | '╗'
                    | '┏'
                    | '┓'
                    | '└'
                    | '┘'
                    | '╰'
                    | '╯'
                    | '╚'
                    | '╝'
                    | '┗'
                    | '┛'
                    | '┬'
                    | '┳'
                    | '╦'
                    | '┴'
                    | '┻'
                    | '╩'
                    | '├'
                    | '┤'
                    | '┣'
                    | '┫'
                    | '╠'
                    | '╣'
                    | '┼'
                    | '╋'
                    | '╬'
            )
        )
    };
    let mut left = 0u16;
    for x in (0..cx).rev() {
        if is_vborder(cell_char(x, cy)?) {
            left = x + 1;
            break;
        }
    }
    let mut right = cols;
    for x in cx..cols {
        if is_vborder(cell_char(x, cy)?) {
            right = x;
            break;
        }
    }
    if left >= right || cx < left {
        return Ok(None);
    }
    let mut top = 0u16;
    for y in (0..cy).rev() {
        let corner = left > 0
            && matches!(
                cell_char(left - 1, y)?,
                Some('┌' | '╭' | '╔' | '┏' | '┬' | '┳' | '╦' | '├' | '┣' | '╠' | '┼' | '╋' | '╬')
            );
        let titled = is_hborder(cell_char(left, y)?) && is_hborder(cell_char(right - 1, y)?);
        if (corner && (left..right).any(|x| is_hborder(cell_char(x, y).ok().flatten())))
            || titled
            || (left..right).all(|x| is_hborder(cell_char(x, y).ok().flatten()))
        {
            top = y + 1;
            break;
        }
    }
    let mut row_text = |y: u16, from_x: u16, to_x: u16, strip_scrollbar: bool| -> Result<String, VtError> {
        let mut s = String::new();
        for x in from_x..to_x {
            let r = terminal.grid_ref(Point::Active(PointCoordinate { x, y: u32::from(y) }))?;
            if r.cell()?.wide()? == CellWide::SpacerTail {
                continue;
            }
            let n = r.graphemes(&mut chars).unwrap_or(0);
            if strip_scrollbar && x + 1 == to_x && n == 1 && matches!(chars[0], '▕' | '▐') {
                continue;
            }
            if n == 0 {
                s.push(' ');
            } else {
                s.extend(&chars[..n]);
            }
        }
        Ok(s)
    };
    let typed = row_text(cy, left, cx, false)?;
    if !["$ ", "# ", "> ", "% ", "❯ "].iter().any(|end| typed.ends_with(end)) {
        return Ok(None);
    }
    let prompt = row_text(cy, left, right, true)?;
    let name = prompt
        .split([' ', ':', '~', '/', '$', '#', '>', '%'])
        .next()
        .unwrap_or("");
    if name.chars().count() < 2 {
        return Ok(None);
    }
    for y in (top..cy).rev() {
        let line = row_text(y, left, right, true)?;
        if line.starts_with(name) {
            let from = y + 1;
            if from >= cy {
                return Ok(None);
            }
            let mut out = Vec::with_capacity(usize::from(cy - from));
            for ry in from..cy {
                out.push(row_text(ry, left, right, true)?.trim_end_matches(' ').to_string());
            }
            return Ok(Some(out.join("\n")));
        }
    }
    Ok(None)
}

/// What the newest command that `fits` (its mark, and its prompt's row) printed: the output under the first row
/// after its prompt that has some.
fn output<'t>(
    terminal: &'t Terminal,
    marks: &VecDeque<Mark>,
    fits: impl Fn(&Mark, u32) -> bool,
) -> Result<Option<Selection<'t>>, VtError> {
    let total = terminal.scrollbar()?.total as u32;
    for mark in marks.iter().rev() {
        let Some(at) = mark.at.snapshot(terminal)? else {
            continue;
        };
        let Some(at) = terminal.point_from_grid_ref(&at, PointSpace::Screen)? else {
            continue;
        };
        if !fits(mark, at.y) {
            continue;
        }
        for y in at.y + 1..(at.y + 6).min(total) {
            let row = terminal.grid_ref(Point::Screen(PointCoordinate { x: 0, y }))?;
            if let Some(output) = terminal.select_output(row)? {
                return Ok(Some(output));
            }
        }
        return Ok(None);
    }
    Ok(None)
}

/// The plain text a script asked to read, its lines unwrapped, without changing the user's selection.
fn read(terminal: &Terminal, marks: &VecDeque<Mark>, what: Read, lines: usize) -> Result<String, VtError> {
    let bar = terminal.scrollbar()?;
    let (right, total) = (terminal.cols()?.saturating_sub(1), bar.total as u32);
    let at = |x, y| terminal.grid_ref(Point::Screen(PointCoordinate { x, y }));
    let lines = lines.clamp(1, READ_LINES);
    let rows =
        |top: u64, bottom: u64| Ok::<_, VtError>(Selection::new(at(0, top as u32)?, at(right, bottom as u32)?, false));
    let chosen = match what {
        Read::Screen => Some(rows(bar.offset, bar.offset + bar.len - 1)?),
        Read::Scrollback => Some(rows(
            u64::from(total).saturating_sub(lines as u64),
            u64::from(total) - 1,
        )?),
        Read::LastOutput => output(terminal, marks, |m, _| m.finished.is_some())?,
    };
    let Some(chosen) = chosen else {
        return Ok(String::new());
    };
    let shown = terminal.selection()?;
    terminal.set_selection(Some(&chosen))?;
    let text = Formatter::new_selection(terminal).and_then(|f| match f {
        Some(mut f) => Ok(f.set_unwrap(true)?.format_alloc(None)?.to_vec()),
        None => Ok(Vec::new()),
    });
    terminal.set_selection(shown.as_ref())?;
    let text = String::from_utf8_lossy(&text?).into_owned();
    // The last lines, then the last bytes, cut between characters.
    let from = text.rmatch_indices('\n').nth(lines - 1).map_or(0, |(i, _)| i + 1);
    let mut from = from.max(text.len().saturating_sub(READ_BYTES));
    while !text.is_char_boundary(from) {
        from += 1;
    }
    Ok(text[from..].to_owned())
}

/// A mouse button or movement over a pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MouseInput {
    pub action: MouseAction,
    /// The button pressed or let go, or for a movement the one held.
    pub button: Option<MouseButton>,
    pub mods: u8,
    /// Pixels from the grid's top left, and the cell size.
    pub at: [f32; 2],
    pub cell: (u32, u32),
    /// 2 or 3 for a double or triple click.
    pub clicks: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Release,
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// What `input` sends a program that has asked for the mouse; `wheel` turns it into a wheel notch, up if true.
static MOUSE_LOG: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();

/// Directs VT-side mouse diagnostics to `path` for this process without mutating `KURRILO_MOUSE_LOG` in the
/// environment (so child shells and `--quick` do not inherit it). Must be called before the first mouse event.
pub fn init_mouse_log(path: &std::path::Path) {
    let _ = MOUSE_LOG.set(
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()
            .map(std::sync::Mutex::new),
    );
}

/// Opt-in click diagnostic log when `--diagnostics` or `KURRILO_MOUSE_LOG` is active (off by default).
fn log_mouse(line: impl FnOnce() -> String) {
    let log = MOUSE_LOG.get_or_init(|| {
        std::env::var_os("KURRILO_MOUSE_LOG")
            .and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok())
            .map(std::sync::Mutex::new)
    });
    if let Some(m) = log
        && let Ok(mut f) = m.lock()
    {
        let dur = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let secs = dur.as_secs() % 86_400;
        let msg = format!(
            "{:02}:{:02}:{:02}.{:03}Z {}\n",
            secs / 3600,
            (secs % 3600) / 60,
            secs % 60,
            dur.subsec_millis(),
            line()
        );
        let _ = f.write_all(msg.as_bytes());
    }
}

fn report(
    encoder: &mut mouse::Encoder,
    event: &mut mouse::Event,
    terminal: &Terminal,
    input: &MouseInput,
    wheel: Option<bool>,
) -> Result<Vec<u8>, VtError> {
    let (w, h) = input.cell;
    encoder.set_options_from_terminal(terminal);
    // Match Windows Terminal: ignore SGR-Pixel (?1016h) and keep 1-based SGR cell coordinates so multiplexers
    // that leak a child's ?1016h while parsing SGR as cells never receive pixel coordinates as row/col.
    if terminal.mode(Mode::SGR_PIXELS_MOUSE)? {
        encoder.set_format(mouse::Format::Sgr);
    }
    encoder
        .set_size(mouse::EncoderSize {
            screen_width: u32::from(terminal.cols()?) * w,
            screen_height: u32::from(terminal.rows()?) * h,
            cell_width: w,
            cell_height: h,
            padding_top: 0,
            padding_bottom: 0,
            padding_right: 0,
            padding_left: 0,
        })?
        .set_any_button_pressed(input.button.is_some() && input.action != MouseAction::Release);
    let button = match wheel {
        Some(true) => Some(mouse::Button::Four),
        Some(false) => Some(mouse::Button::Five),
        None => input.button.map(|b| match b {
            MouseButton::Left => mouse::Button::Left,
            MouseButton::Middle => mouse::Button::Middle,
            MouseButton::Right => mouse::Button::Right,
        }),
    };
    event
        .set_action(match (wheel, input.action) {
            (Some(_), _) | (_, MouseAction::Press) => mouse::Action::Press,
            (_, MouseAction::Release) => mouse::Action::Release,
            (_, MouseAction::Motion) => mouse::Action::Motion,
        })
        .set_button(button)
        .set_mods(mods(input.mods))
        .set_position(mouse::Position {
            x: input.at[0],
            y: input.at[1],
        });
    let mut out = Vec::new();
    encoder.encode_to_vec(event, &mut out)?;
    Ok(out)
}

/// The left button selects: a drag from where it went down, a word on a double click, a line on a triple; `anchor`
/// holds where a drag began, on which screen, tracked so it follows its cell as the view scrolls and old lines go.
/// A single click let go where it went down, selecting nothing, gives where it was, as an active-area point.
fn select(
    terminal: &Terminal,
    input: &MouseInput,
    anchor: &mut Option<(Buffer, TrackedGridRef)>,
) -> Result<Option<PointCoordinate>, VtError> {
    let (cols, rows) = (terminal.cols()?, terminal.rows()?);
    let here = Point::Viewport(PointCoordinate {
        x: ((input.at[0] / input.cell.0 as f32).max(0.0) as u16).min(cols - 1),
        y: ((input.at[1] / input.cell.1 as f32).max(0.0) as u32).min(u32::from(rows) - 1),
    });
    let (pressed, buffer) = (here, terminal.active_screen()?);
    let here = terminal.grid_ref(here)?;
    let at = terminal.point_from_grid_ref(&here, PointSpace::Screen)?;
    if input.action == MouseAction::Press {
        *anchor = None;
    }
    let chosen = match (input.action, input.clicks) {
        (MouseAction::Press, 2) => terminal.select_word(SelectWordOptions::new(here))?,
        (MouseAction::Press, 3..) => terminal.select_line(SelectLineOptions::new(here))?,
        (MouseAction::Press, _) => {
            *anchor = Some((buffer, terminal.track_grid_ref(pressed)?));
            None
        }
        // A drag starts once it leaves the cell it began in. The program may have cleared the scrollback or changed
        // screens since, and then the drag ends.
        (MouseAction::Motion, _) if let Some((on, from)) = anchor.as_ref() => {
            if at.is_some() && at == from.point(PointSpace::Screen)? {
                return Ok(None);
            }
            match from.snapshot(terminal)? {
                Some(from) if *on == buffer => Some(Selection::new(from, here, false)),
                _ => {
                    *anchor = None;
                    return Ok(None);
                }
            }
        }
        _ => {
            let pressed = anchor.take().is_some() && input.button == Some(MouseButton::Left);
            if pressed && input.action == MouseAction::Release && terminal.selection()?.is_none() {
                return terminal.point_from_grid_ref(&here, PointSpace::Active);
            }
            return Ok(None);
        }
    };
    terminal.set_selection(chosen.as_ref())?;
    Ok(None)
}

/// Selects and extracts the full logical line containing `at`.
///
/// On `Buffer::Primary`, starts from `terminal.select_line` (which follows VT `row.wrap` soft-wraps); if that only
/// covers one visual row (e.g. a TUI or ConPTY positioned wrapped rows without `row.wrap`), scans adjacent wrapped
/// rows. On `Buffer::Alternate` (`herdr`, `tmux`, `claude`), clips horizontally to vertical box-drawing borders and
/// scrollbars, walks hard- or word-wrapped continuation rows within the pane, uses a rectangular selection when
/// spanning multiple rows so neighbouring panes aren't highlighted, and returns the unwrapped text.
fn logical_line_at<'t>(terminal: &'t Terminal, at: GridRef<'t>) -> Result<Option<(Selection<'t>, Arc<str>)>, VtError> {
    let cols = terminal.cols()?;
    let total = terminal.scrollbar()?.total as u32;
    if cols == 0 || total == 0 {
        return Ok(None);
    }
    let alt = terminal.active_screen()? == Buffer::Alternate;
    let Some(pt) = terminal.point_from_grid_ref(&at, PointSpace::Screen)? else {
        return Ok(None);
    };
    if !alt && let Some(sel) = terminal.select_line(SelectLineOptions::new(at))? {
        let a = terminal.point_from_grid_ref(&sel.start(), PointSpace::Screen)?;
        let b = terminal.point_from_grid_ref(&sel.end(), PointSpace::Screen)?;
        if let (Some(a), Some(b)) = (a, b)
            && a.y != b.y
        {
            terminal.set_selection(Some(&sel))?;
            if let Some(text) = selection_text(terminal)? {
                return Ok(Some((sel, text)));
            }
        }
        // Single-row primary selection: check for non-soft-wrapped continuation rows before falling back.
        if let Some((multi, text)) = scan_wrapped_rows(terminal, pt.y, 0, cols - 1, total, false)? {
            return Ok(Some((multi, text)));
        }
        terminal.set_selection(Some(&sel))?;
        return Ok(selection_text(terminal)?.map(|text| (sel, text)));
    }
    let mut chars = ['\0'; 16];
    let mut cell_char = |x: u16, y: u32| -> Result<Option<char>, VtError> {
        let r = terminal.grid_ref(Point::Screen(PointCoordinate { x, y }))?;
        let n = r.graphemes(&mut chars).unwrap_or(0);
        Ok((n == 1).then_some(chars[0]))
    };
    let mut left = pt.x;
    while left > 0 && !is_vstop(cell_char(left - 1, pt.y)?) {
        left -= 1;
    }
    let mut right = pt.x;
    while right + 1 < cols && !is_vstop(cell_char(right + 1, pt.y)?) {
        right += 1;
    }
    if let Some(found) = scan_wrapped_rows(terminal, pt.y, left, right, total, alt)? {
        return Ok(Some(found));
    }
    let start = terminal.grid_ref(Point::Screen(PointCoordinate { x: left, y: pt.y }))?;
    let end = terminal.grid_ref(Point::Screen(PointCoordinate { x: right, y: pt.y }))?;
    let sel = Selection::new(start, end, false);
    terminal.set_selection(Some(&sel))?;
    Ok(selection_text(terminal)?.map(|text| (sel, Arc::from(text.trim()))))
}

fn is_vstop(c: Option<char>) -> bool {
    matches!(
        c,
        Some(
            '│' | '┃'
                | '║'
                | '├'
                | '┤'
                | '┣'
                | '┫'
                | '╠'
                | '╣'
                | '╟'
                | '╢'
                | '╞'
                | '╡'
                | '┼'
                | '╋'
                | '╬'
                | '▕'
                | '▐'
        )
    )
}

fn is_hborder_char(c: char) -> bool {
    matches!(
        c,
        '─' | '━'
            | '═'
            | '┌'
            | '┐'
            | '╭'
            | '╮'
            | '╔'
            | '╗'
            | '┏'
            | '┓'
            | '└'
            | '┘'
            | '╰'
            | '╯'
            | '╚'
            | '╝'
            | '┗'
            | '┛'
            | '├'
            | '┤'
            | '┬'
            | '┴'
            | '┼'
            | '╋'
            | '╬'
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WrapJoin {
    Hard,
    HardWithSpace,
    Word,
}

struct PaneRow {
    raw: String,
    end_col: usize,
    indent: usize,
    first_word_w: usize,
    first_char: Option<char>,
    has_wide_start: bool,
    is_hborder: bool,
    same_pane: bool,
}

impl PaneRow {
    fn read(
        terminal: &Terminal,
        y: u32,
        left: u16,
        right: u16,
        cols: u16,
        check_borders: bool,
    ) -> Result<Self, VtError> {
        let pane_w = usize::from(right - left + 1);
        let mut chars = ['\0'; 16];
        let mut cell_char = |x: u16| -> Result<Option<char>, VtError> {
            let r = terminal.grid_ref(Point::Screen(PointCoordinate { x, y }))?;
            let n = r.graphemes(&mut chars).unwrap_or(0);
            Ok((n == 1).then_some(chars[0]))
        };
        let mut same_pane = true;
        if check_borders {
            if left > 0 && !is_vstop(cell_char(left - 1)?) {
                same_pane = false;
            }
            if right + 1 < cols && !is_vstop(cell_char(right + 1)?) {
                same_pane = false;
            }
        }
        let mut raw = String::with_capacity(pane_w);
        let mut end_col = 0usize;
        let mut indent = None;
        let mut first_char = None;
        let mut first_word_w = 0usize;
        let mut in_first_word = false;
        let mut has_wide_start = false;
        let mut hborder_count = 0usize;
        let mut non_space_count = 0usize;
        for x in left..=right {
            let r = terminal.grid_ref(Point::Screen(PointCoordinate { x, y }))?;
            let wide = r.cell()?.wide()?;
            if wide == CellWide::SpacerTail {
                continue;
            }
            let width = if wide == CellWide::Wide { 2 } else { 1 };
            let col = usize::from(x - left);
            if x == left && wide == CellWide::Wide {
                has_wide_start = true;
            }
            let n = r.graphemes(&mut chars).unwrap_or(0);
            let is_space = n == 0 || (n == 1 && chars[0] == ' ');
            if is_space {
                raw.push(' ');
                if in_first_word {
                    in_first_word = false;
                }
            } else {
                let c0 = chars[0];
                if check_borders && n == 1 && is_vstop(Some(c0)) {
                    same_pane = false;
                }
                for &c in &chars[..n] {
                    raw.push(c);
                }
                non_space_count += 1;
                if n == 1 && is_hborder_char(c0) {
                    hborder_count += 1;
                }
                end_col = col + width;
                if indent.is_none() {
                    indent = Some(col);
                    first_char = Some(c0);
                    in_first_word = true;
                }
                if in_first_word {
                    first_word_w += width;
                }
            }
        }
        let is_hborder = non_space_count >= 3 && hborder_count * 2 >= non_space_count;
        Ok(Self {
            raw,
            end_col,
            indent: indent.unwrap_or(pane_w),
            first_word_w,
            first_char,
            has_wide_start,
            is_hborder,
            same_pane,
        })
    }

    fn looks_like_new_item(&self) -> bool {
        if matches!(self.first_char, Some('•' | '⏺' | '❯' | '▸' | '›')) {
            return true;
        }
        let trimmed = self.raw.trim_start_matches(' ');
        if trimmed.starts_with("- ")
            || trimmed.starts_with("* ")
            || trimmed.starts_with("$ ")
            || trimmed.starts_with("# ")
            || trimmed.starts_with("> ")
            || trimmed.starts_with("PS ")
        {
            return true;
        }
        let first_word = trimmed.split_whitespace().next().unwrap_or("");
        first_word.ends_with('$')
            || first_word.ends_with('#')
            || first_word.ends_with('%')
            || first_word.ends_with('❯')
            || (first_word.contains(':') && first_word.ends_with('>'))
    }
}

fn wraps_into(a: &PaneRow, b: &PaneRow, pane_w: usize) -> Option<WrapJoin> {
    if a.end_col == 0 || b.end_col == 0 || a.is_hborder || b.is_hborder || !a.same_pane || !b.same_pane {
        return None;
    }
    if a.end_col == pane_w && (a.indent == 0 || b.indent == 0) {
        return Some(WrapJoin::Hard);
    }
    if a.end_col + 1 == pane_w {
        if b.has_wide_start {
            return Some(WrapJoin::Hard);
        }
        if b.indent == 0 && !b.looks_like_new_item() {
            return Some(WrapJoin::HardWithSpace);
        }
    }
    if a.end_col > a.indent && !b.looks_like_new_item() {
        let same_indent = b.indent == a.indent
            || (b.indent == a.indent + 2 && matches!(a.first_char, Some('•' | '-' | '*' | '⏺' | '❯' | '▸' | '›')));
        let wrap_col = pane_w.saturating_sub(a.indent.min(4));
        if same_indent && a.end_col + 1 + b.first_word_w > wrap_col {
            return Some(WrapJoin::Word);
        }
    }
    None
}

/// Scans hard- or word-wrapped continuation rows around `y` within `[left..=right]`.
/// Returns `Ok(None)` if only a single row was found on primary (so caller falls back to `select_line`),
/// or `Ok(Some((selection, unwrapped_text)))`.
fn scan_wrapped_rows<'t>(
    terminal: &'t Terminal,
    y: u32,
    left: u16,
    right: u16,
    total: u32,
    alt: bool,
) -> Result<Option<(Selection<'t>, Arc<str>)>, VtError> {
    const MAX_WALK: u32 = 32;
    let cols = terminal.cols()?;
    let pane_w = usize::from(right - left + 1);
    let center = PaneRow::read(terminal, y, left, right, cols, alt)?;
    let mut above = Vec::new();
    let mut joins_above = Vec::new();
    let mut cur_y = y;
    let mut cur = center;
    while cur_y > 0 && y - cur_y < MAX_WALK {
        let prev = PaneRow::read(terminal, cur_y - 1, left, right, cols, alt)?;
        if let Some(j) = wraps_into(&prev, &cur, pane_w) {
            joins_above.push(j);
            above.push(cur);
            cur = prev;
            cur_y -= 1;
        } else {
            break;
        }
    }
    let start_y = cur_y;
    let mut rows = Vec::with_capacity(above.len() + 1);
    let mut joins = Vec::with_capacity(above.len());
    rows.push(cur);
    for (r, j) in above.into_iter().rev().zip(joins_above.into_iter().rev()) {
        joins.push(j);
        rows.push(r);
    }
    let mut end_y = y;
    while end_y + 1 < total && end_y - y < MAX_WALK {
        let next = PaneRow::read(terminal, end_y + 1, left, right, cols, alt)?;
        if let Some(j) = wraps_into(rows.last().unwrap(), &next, pane_w) {
            joins.push(j);
            rows.push(next);
            end_y += 1;
        } else {
            break;
        }
    }
    if start_y == end_y && !alt {
        return Ok(None);
    }
    let mut out = String::new();
    for (i, row) in rows.iter().enumerate() {
        let piece = if i == 0 {
            row.raw.trim_end_matches(' ')
        } else {
            match joins[i - 1] {
                WrapJoin::Hard => row.raw.trim_end_matches(' '),
                WrapJoin::HardWithSpace => {
                    out.push(' ');
                    row.raw.trim_end_matches(' ')
                }
                WrapJoin::Word => {
                    out.push(' ');
                    row.raw.trim_matches(' ')
                }
            }
        };
        out.push_str(piece);
    }
    let start = terminal.grid_ref(Point::Screen(PointCoordinate { x: left, y: start_y }))?;
    let end = terminal.grid_ref(Point::Screen(PointCoordinate { x: right, y: end_y }))?;
    let sel = Selection::new(start, end, alt && start_y != end_y);
    Ok(Some((sel, Arc::from(out.trim()))))
}

/// The selection's text, its wrapped lines joined.
fn selection_text(terminal: &Terminal) -> Result<Option<Arc<str>>, VtError> {
    let Some(mut formatter) = Formatter::new_selection(terminal)? else {
        return Ok(None);
    };
    let text = formatter.set_unwrap(true)?.format_alloc(None)?;
    Ok(Some(Arc::from(String::from_utf8_lossy(&text))))
}

/// The arrow keys that move a prompt's cursor to `at`, a click on its row, one per character, as Ghostty's
/// `cursor-click-to-move`; nothing unless the cursor is at a prompt. The shell keeps the cursor within its line, but
/// PSReadLine takes Right at the line's end as taking its suggestion, drawn faint after the text, so a move right
/// stops at the end of the plain text.
fn prompt_click(terminal: &Terminal, at: PointCoordinate) -> Result<Vec<u8>, VtError> {
    let (x, y) = (terminal.cursor_x()?, terminal.cursor_y()?);
    if !terminal.is_cursor_at_prompt()? || at.y != u32::from(y) {
        return Ok(Vec::new());
    }
    let cell = |x| terminal.grid_ref(Point::Active(PointCoordinate { x, y: at.y }));
    let mut to = at.x;
    if to > x {
        let mut end = x;
        for column in x..terminal.cols()? {
            let here = cell(column)?;
            if here.style()?.faint {
                break;
            }
            if here.cell()?.has_text()? {
                end = column + 1;
            }
        }
        to = to.min(end);
    }
    let mut chars = 0;
    for column in to.min(x)..to.max(x) {
        chars += usize::from(cell(column)?.cell()?.wide()? != CellWide::SpacerTail);
    }
    let arrow: &[u8] = match (to > x, terminal.mode(Mode::DECCKM)?) {
        (true, true) => b"\x1bOC",
        (true, false) => b"\x1b[C",
        (false, true) => b"\x1bOD",
        (false, false) => b"\x1b[D",
    };
    Ok(arrow.repeat(chars))
}

/// The rows the selection covers, and on one row its cells.
fn selected(terminal: &Terminal) -> Result<Option<(u32, u16)>, VtError> {
    let Some(selection) = terminal.selection()? else {
        return Ok(None);
    };
    let at = |r| terminal.point_from_grid_ref(r, PointSpace::Screen);
    Ok(match (at(&selection.start())?, at(&selection.end())?) {
        (Some(a), Some(b)) => Some((a.y.abs_diff(b.y) + 1, a.x.abs_diff(b.x) + 1)),
        _ => None,
    })
}

/// The physical key at Windows' scan code `scan` (set 1), as the encoder names it.
fn physical(scan: u16) -> key::Key {
    use key::Key::*;
    const PLAIN: [key::Key; 0x5A] = [
        Unidentified,
        Escape,
        Digit1,
        Digit2,
        Digit3,
        Digit4,
        Digit5,
        Digit6,
        Digit7,
        Digit8,
        Digit9,
        Digit0,
        Minus,
        Equal,
        Backspace,
        Tab,
        Q,
        W,
        E,
        R,
        T,
        Y,
        U,
        I,
        O,
        P,
        BracketLeft,
        BracketRight,
        Enter,
        ControlLeft,
        A,
        S,
        D,
        F,
        G,
        H,
        J,
        K,
        L,
        Semicolon,
        Quote,
        Backquote,
        ShiftLeft,
        Backslash,
        Z,
        X,
        C,
        V,
        B,
        N,
        M,
        Comma,
        Period,
        Slash,
        ShiftRight,
        NumpadMultiply,
        AltLeft,
        Space,
        CapsLock,
        F1,
        F2,
        F3,
        F4,
        F5,
        F6,
        F7,
        F8,
        F9,
        F10,
        Pause,
        ScrollLock,
        Numpad7,
        Numpad8,
        Numpad9,
        NumpadSubtract,
        Numpad4,
        Numpad5,
        Numpad6,
        NumpadAdd,
        Numpad1,
        Numpad2,
        Numpad3,
        Numpad0,
        NumpadDecimal,
        Unidentified,
        Unidentified,
        IntlBackslash,
        F11,
        F12,
        NumpadEqual,
    ];
    match scan {
        0..0x5A => PLAIN[usize::from(scan)],
        0x64..=0x6E => key::Key::try_from(i32::from(scan - 0x64) + F13 as i32).unwrap_or(Unidentified),
        0x70 => KanaMode,
        0x73 => IntlRo,
        0x76 => F24,
        0x79 => Convert,
        0x7B => NonConvert,
        0x7D => IntlYen,
        0x7E => NumpadComma,
        0xE01C => NumpadEnter,
        0xE01D => ControlRight,
        0xE035 => NumpadDivide,
        0xE037 => PrintScreen,
        0xE038 => AltRight,
        0xE045 => NumLock,
        0xE046 => Pause,
        0xE047 => Home,
        0xE04C => NumpadBegin,
        0xE048 => ArrowUp,
        0xE049 => PageUp,
        0xE04B => ArrowLeft,
        0xE04D => ArrowRight,
        0xE04F => End,
        0xE050 => ArrowDown,
        0xE051 => PageDown,
        0xE052 => Insert,
        0xE053 => Delete,
        0xE05B => MetaLeft,
        0xE05C => MetaRight,
        0xE05D => ContextMenu,
        _ => Unidentified,
    }
}

/// libghostty's modifier bits for kurrilo's.
fn mods(bits: u8) -> key::Mods {
    use kurrilo_config::keybind::{ALT, CTRL, SHIFT, SUPER};
    [
        (SHIFT, key::Mods::SHIFT),
        (CTRL, key::Mods::CTRL),
        (ALT, key::Mods::ALT),
        (SUPER, key::Mods::SUPER),
    ]
    .into_iter()
    .filter(|(bit, _)| bits & bit != 0)
    .fold(key::Mods::empty(), |all, (_, m)| all | m)
}

/// What `press` sends to the program, as its modes ask.
fn encode(
    encoder: &mut key::Encoder,
    event: &mut key::Event,
    terminal: &Terminal,
    press: KeyPress,
) -> Result<Vec<u8>, VtError> {
    let mut held = mods(press.mods);
    held.set(key::Mods::CAPS_LOCK, press.caps_lock);
    held.set(key::Mods::NUM_LOCK, press.num_lock);
    event
        .set_action(match press.action {
            KeyAction::Press => key::Action::Press,
            KeyAction::Repeat => key::Action::Repeat,
            KeyAction::Release => key::Action::Release,
        })
        .set_key(physical(press.scan))
        .set_mods(held)
        .set_consumed_mods(mods(press.consumed))
        .set_utf8(press.text)
        .set_unshifted_codepoint(press.unshifted.unwrap_or('\0'));
    let mut out = Vec::new();
    encoder
        .set_options_from_terminal(terminal)
        .encode_to_vec(event, &mut out)?;
    // Ghostty writes Ctrl+Shift+letter as `CSI code;mods u` even to a program that never asked for that form, and
    // ConPTY hands it to the shell as text (PowerShell printed `[115;6u`): unasked, such a key sends nothing.
    if out.starts_with(b"\x1b[") && out.ends_with(b"u") && terminal.kitty_keyboard_flags()?.is_empty() {
        out.clear();
    }
    Ok(out)
}

/// Searching the screen and scrollback. The search bar covers the top `covered` rows, and a chosen match is scrolled
/// out from under it.
pub enum Find {
    /// Matches show as it is typed; empty finds nothing. True: it is a regular expression.
    Needle(String, bool),
    /// The next match up, toward older output.
    Next {
        covered: u16,
    },
    /// The next match down.
    Previous {
        covered: u16,
    },
    /// Find in Output: only the rows of the command whose mark has this id; `None`, everywhere again.
    Within(Option<u64>),
    /// Select and copy the current match (`line: false`, Ctrl+Enter) or its full line (`line: true`, Alt+Enter).
    Copy {
        line: bool,
    },
    End,
}

/// Ghostty's match colours, under text in the terminal's background colour.
const MATCH: Rgb = [0xFF, 0xE0, 0x82];
const CHOSEN: Rgb = [0xF2, 0xA5, 0x7E];

#[derive(Debug)]
pub enum Error {
    Vt(VtError),
    Io(io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Vt(e) => write!(f, "libghostty-vt: {e}"),
            Error::Io(e) => write!(f, "pty write: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<VtError> for Error {
    fn from(e: VtError) -> Self {
        Error::Vt(e)
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// Runs the terminal until every sender of `events` is gone, calling `on_frame` after each batch of events.
/// Query replies from the terminal and [`Event::Input`] both go to `pty_in`. `secret` is the pane's, which only
/// kurrilo's shell integration has, sent with each prompt's folder to prove it.
pub fn run(
    cols: u16,
    rows: u16,
    config: &Config,
    secret: Option<&str>,
    pty_in: impl Write,
    events: Receiver<Event>,
    mut on_frame: impl FnMut(Frame),
) -> Result<(), Error> {
    let pty_in = RefCell::new(pty_in);
    let callback_error = RefCell::new(None::<Error>);
    // A program holding the screen (synchronized output) gets this long before we draw anyway.
    const HOLD_LIMIT: Duration = Duration::from_secs(1);
    let held_since = std::cell::Cell::new(None);
    // The screen as it stood when the current hold began, drawn during the hold: a program that ends one hold and
    // starts the next in the same batch would otherwise never be drawn.
    let held_frame = RefCell::new(None);
    let bells = std::cell::Cell::new(0);
    let (copies, copied, copy_notice) = (std::cell::Cell::new(0), RefCell::new(None), std::cell::Cell::new(true));
    let programs_copy = std::cell::Cell::new(config.clipboard_write);
    let notices = std::cell::Cell::new(0);
    let notice = RefCell::new(None);
    let keys = RefCell::new(None);
    let progress = std::cell::Cell::new(None);
    // A bar not updated for this long is dropped, as Ghostty does, so a program that dies mid-task doesn't leave one.
    const PROGRESS_LIMIT: Duration = Duration::from_secs(15);
    let progress_at = std::cell::Cell::new(Instant::now());
    let records = RefCell::new(Records::default());
    let marks = RefCell::new(VecDeque::new());
    let proven_via = RefCell::new(None::<Arc<str>>);
    let (proof, mut last_drag) = (RefCell::new(None), None);
    let (reports, root_reports) = (std::cell::Cell::new(0u64), std::cell::Cell::new(0u64));
    let reply_budget = std::cell::Cell::new(64usize << 10);
    let screen = RefCell::new(Screen::new()?);
    screen.borrow_mut().selection = (config.selection_foreground, config.selection_background);
    let mut terminal = Terminal::new(cols, rows)?;
    // Grapheme clusters as one character (mode 2027), as Ghostty by default and as kurrilo's ConPTY is asked to.
    terminal.set_default_mode(Mode::GRAPHEME_CLUSTER, true)?;
    // Images only as data in the output: no program, perhaps on another host, may have kurrilo read a file or shared
    // memory (libghostty's defaults too, set here to say so).
    terminal
        .set_kitty_image_storage_limit(IMAGE_STORAGE)?
        .set_apc_max_bytes_kitty(Some(16 << 20))?
        .set_kitty_image_from_file_allowed(false)?
        .set_kitty_image_temp_file_dir(None)?
        .set_kitty_image_from_shared_mem_allowed(false)?
        // OSC 52 stops near 6 MiB; Kitty's copies may reach 64 MiB, a few times that once on the clipboard.
        .set_clipboard_write_max_bytes(Some(8 << 20))?;
    configure(&mut terminal, config)?;
    // Literal, libghostty's, or regex, kurrilo's.
    let mut search = None::<Search>;
    let mut grep = None::<grep::Grep>;
    // The field and whether it is a regex, and Find in Output's mark.
    let (mut needle, mut within) = ((String::new(), false), None::<u64>);
    let mut matches = MatchBuffer::new();
    let mut pinned = None;
    let (mut encoder, mut key_event) = (key::Encoder::new()?, key::Event::new()?);
    let (mut mouse_encoder, mut mouse_event) = (mouse::Encoder::new()?, mouse::Event::new()?);
    // Where a drag began, the mouse's last place for the wheel, and the last motion packet sent to avoid flooding
    // SSH/ConPTY with duplicate sub-cell motion reports.
    let (mut anchor, mut last_mouse, mut last_motion) = (None, None::<MouseInput>, Vec::<u8>::new());
    let mut click_to_move = config.cursor_click_to_move;
    let mut copy_on_select = config.copy_on_select;
    // A program's copy (herdr's, tmux's, vim's): Windows has one clipboard, so every location is it. Reads are never
    // answered.
    terminal.on_clipboard_write(|terminal, write| {
        let text = write
            .contents()
            .find(|c| matches!(c.mime, b"text/plain" | b"text/plain;charset=utf-8"))
            .map(|c| String::from_utf8_lossy(c.data).replace("\r\n", "\n"));
        match text.filter(|_| programs_copy.get()) {
            Some(text) => {
                *copied.borrow_mut() = Some(Arc::from(text));
                copy_notice.set(terminal.active_screen().ok() != Some(Buffer::Alternate));
                copies.set(copies.get() + 1);
                write.reply(Ok(()), false);
            }
            None => write.reply(Err(ClipboardWriteError::Denied), false),
        }
    })?;
    terminal.on_pty_write(|_, data| {
        // Bound automated query replies per output batch so a flood can't stall stdin or starve keystrokes.
        let left = reply_budget.get();
        if data.len() > left {
            return;
        }
        reply_budget.set(left - data.len());
        if let Err(e) = pty_in.borrow_mut().write_all(data) {
            callback_error.borrow_mut().get_or_insert(e.into());
        }
    })?;
    terminal.on_bell(|_| bells.set(bells.get() + 1))?;
    terminal.on_desktop_notification(|_, posted| {
        notices.set(notices.get() + 1);
        *notice.borrow_mut() = Some(Arc::new(Notice::new(posted.title(), posted.body())));
    })?;
    terminal.on_progress_report(|_, report| {
        // A state this build doesn't know is left out.
        if let Ok(state) = report.state() {
            progress_at.set(Instant::now());
            let percent = report.progress();
            progress.set(match state {
                ProgressState::Remove => None,
                ProgressState::Indeterminate => Some(Progress {
                    percent: None,
                    error: false,
                }),
                ProgressState::Error => Some(Progress { percent, error: true }),
                // As Ghostty: a set state with no number is 0%.
                ProgressState::Set => Some(Progress {
                    percent: Some(percent.unwrap_or(0)),
                    error: false,
                }),
                // Paused shows where it stopped.
                _ => Some(Progress { percent, error: false }),
            });
        }
    })?;
    // Setting it also answers a program asking whether we speak OSC 7501.
    terminal.on_program_status(|_, report| {
        // A state this build doesn't know is left out.
        let Ok(state) = report.state() else { return };
        let seq = reports.get() + 1;
        reports.set(seq);
        if report.id().is_empty() {
            root_reports.set(root_reports.get() + 1);
        }
        let doing = match state {
            ProgramStatusState::Blocked => Some(Doing::Blocked(match report.kind() {
                Ok(ProgramStatusKind::Permission) => Need::Permission,
                Ok(ProgramStatusKind::Question) => Need::Question,
                Ok(ProgramStatusKind::Auth) => Need::SignIn,
                _ => Need::Unsaid,
            })),
            ProgramStatusState::Working => Some(Doing::Working(report.progress())),
            ProgramStatusState::Error => Some(Doing::Error),
            ProgramStatusState::Done => Some(Doing::Done),
            _ => None,
        };
        let status = doing.map(|doing| Status {
            doing,
            message: plain(&String::from_utf8_lossy(report.message()), 200),
        });
        records
            .borrow_mut()
            .report(report.id(), status, state == ProgramStatusState::Clear, seq);
    })?;
    terminal.on_semantic_prompt(|terminal, event| {
        match event.kind() {
            Ok(SemanticPromptKind::PromptStart) => records.borrow_mut().prompt(),
            // The script reports keys after its 133;D, so what a command or a shell left behind goes.
            Ok(SemanticPromptKind::OutputStart | SemanticPromptKind::CommandEnd) => *keys.borrow_mut() = None,
            _ => {}
        }
        // Used up by any mark, so it proves only the folder sent just before the prompt it starts, or the command
        // line just after it.
        let proof = proof.take();
        if let Err(e) = mark(
            &mut marks.borrow_mut(),
            &mut proven_via.borrow_mut(),
            terminal,
            event,
            proof,
        ) {
            callback_error.borrow_mut().get_or_insert(e.into());
        }
    })?;
    // `OSC 6973 ; secret ; folder URL`, only on a pane with a secret, and `OSC 6974`, the keys: anything longer than
    // the limit is cut short, and refused.
    terminal.set_unknown_max_bytes(2048)?;
    terminal.on_unknown_sequence(|_, sequence| {
        let UnknownSequence::Osc { content, truncated, .. } = sequence else {
            return;
        };
        if let Some(secret) = &secret
            && let Some(rest) = content.strip_prefix(b"6973;")
            && let Some(i) = rest.iter().position(|&b| b == b';')
            && same(&rest[..i], secret.as_bytes())
        {
            let payload = &rest[i + 1..];
            // Any local non-"C" prompt proof (even if truncated or followed by a theme's 133;D before 133;A) clears
            // any prior SSH session's proven command immediately.
            if truncated || payload != b"C" {
                *proven_via.borrow_mut() = None;
            }
            if !truncated {
                *proof.borrow_mut() = Some(payload.to_vec());
            }
        } else if !truncated
            && let Some(report) = keys_report(content)
            && keys.borrow().as_deref() != Some(&report)
        {
            *keys.borrow_mut() = Some(Arc::new(report));
        }
    })?;
    terminal.on_render_hold(|terminal, held| {
        if !held {
            held_since.set(None);
        } else if held_since.get().is_none() {
            held_since.set(Some(Instant::now()));
            match screen.borrow_mut().frame(terminal) {
                Ok(frame) => *held_frame.borrow_mut() = Some(frame),
                Err(e) => {
                    callback_error.borrow_mut().get_or_insert(e.into());
                }
            }
        }
    })?;

    // What the program has said beside the screen.
    let stamp = |frame: &mut Frame| {
        (frame.bells, frame.progress, frame.notices) = (bells.get(), progress.get(), notices.get());
        frame.notice.clone_from(&notice.borrow());
        (frame.copies, frame.copied, frame.copy_notice) = (copies.get(), copied.borrow().clone(), copy_notice.get());
        let recs = records.borrow();
        (frame.status, frame.reports) = (recs.status(), reports.get());
        (frame.root_status, frame.root_reports, frame.statuses) =
            (recs.root_status(), root_reports.get(), recs.named());
        frame.keys.clone_from(&keys.borrow());
    };
    loop {
        let held_until = held_since.get().map(|since| since + HOLD_LIMIT);
        let shown_until = progress.get().map(|_| progress_at.get() + PROGRESS_LIMIT);
        let grep_due = grep
            .as_ref()
            .filter(|_| held_since.get().is_none())
            .and_then(|g| g.due());
        let first = match held_until.into_iter().chain(shown_until).chain(grep_due).min() {
            Some(until) => events.recv_timeout(until.saturating_duration_since(Instant::now())),
            None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let first = match first {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let batch: Vec<Event> = first.into_iter().chain(events.try_iter()).collect();
        // Dragging a border sends a resize per cell crossed; reflowing for all but the last is wasted.
        let last_resize = batch.iter().rposition(|e| matches!(e, Event::Resize { .. }));
        for (i, event) in batch.into_iter().enumerate() {
            match event {
                Event::Output(bytes) => {
                    reply_budget.set(64 << 10);
                    terminal.vt_write(&bytes);
                    if let Some(grep) = &mut grep {
                        grep.changed(false);
                    }
                }
                // Typing or pasting brings the view back to the prompt, as Ghostty does by default.
                Event::Input(bytes) => {
                    terminal.scroll_viewport(ScrollViewport::Bottom);
                    pty_in.borrow_mut().write_all(&bytes)?
                }
                Event::Key(press) => {
                    // Modifiers alone, which the Kitty protocol may report, don't count as typing.
                    use key::Key::*;
                    let typed = press.action != KeyAction::Release
                        && !matches!(
                            physical(press.scan),
                            ShiftLeft
                                | ShiftRight
                                | ControlLeft
                                | ControlRight
                                | AltLeft
                                | AltRight
                                | MetaLeft
                                | MetaRight
                        );
                    let bytes = encode(&mut encoder, &mut key_event, &terminal, press)?;
                    if !bytes.is_empty() {
                        // Typing clears the selection, as Ghostty's does by default.
                        if typed {
                            terminal.scroll_viewport(ScrollViewport::Bottom);
                            if terminal.selection()?.is_some() {
                                terminal.set_selection(None)?;
                                screen.borrow_mut().redraw = true;
                            }
                        }
                        pty_in.borrow_mut().write_all(&bytes)?;
                    }
                }
                // Shift takes the mouse back from a program that has it, as in Ghostty.
                Event::Mouse(input)
                    if terminal.is_mouse_tracking()? && input.mods & kurrilo_config::keybind::SHIFT == 0 =>
                {
                    last_mouse = Some(input);
                    let bytes = report(&mut mouse_encoder, &mut mouse_event, &terminal, &input, None)?;
                    if input.action == MouseAction::Motion {
                        if bytes.is_empty() || bytes == last_motion {
                            continue;
                        }
                        last_motion.clone_from(&bytes);
                    } else {
                        last_motion.clear();
                        let (cols, rows) = (terminal.cols().unwrap_or(0), terminal.rows().unwrap_or(0));
                        log_mouse(|| {
                            format!(
                                "vt report action={:?} btn={:?} cols={cols} rows={rows} at=({:.1},{:.1}) cell={}x{} bytes={:?}",
                                input.action,
                                input.button,
                                input.at[0],
                                input.at[1],
                                input.cell.0,
                                input.cell.1,
                                String::from_utf8_lossy(&bytes)
                            )
                        });
                    }
                    if !bytes.is_empty() {
                        pty_in.borrow_mut().write_all(&bytes)?;
                    }
                }
                Event::Mouse(input) => {
                    last_mouse = Some(input);
                    last_motion.clear();
                    if input.action != MouseAction::Motion {
                        let (cols, rows) = (terminal.cols().unwrap_or(0), terminal.rows().unwrap_or(0));
                        log_mouse(|| {
                            format!(
                                "vt select action={:?} btn={:?} cols={cols} rows={rows} at=({:.1},{:.1}) cell={}x{}",
                                input.action, input.button, input.at[0], input.at[1], input.cell.0, input.cell.1
                            )
                        });
                    }
                    if input.button == Some(MouseButton::Left) || input.action == MouseAction::Release {
                        let clicked = select(&terminal, &input, &mut anchor)?;
                        if let Some(at) = clicked.filter(|_| click_to_move && input.mods == 0) {
                            pty_in.borrow_mut().write_all(&prompt_click(&terminal, at)?)?;
                        }
                        if copy_on_select
                            && input.action == MouseAction::Release
                            && input.button == Some(MouseButton::Left)
                            && let Some(text) = selection_text(&terminal)?
                        {
                            *copied.borrow_mut() = Some(text);
                            copy_notice.set(true);
                            copies.set(copies.get() + 1);
                        }
                        screen.borrow_mut().redraw = true;
                    }
                }
                Event::SelectOutput => {
                    select_output(&terminal, &marks.borrow())?;
                    screen.borrow_mut().redraw = true;
                }
                Event::Block(id, act) => {
                    let mut marks = marks.borrow_mut();
                    // CopyCommandOutput (id == None) also works on alternate-screen multiplexers (herdr/tmux) and
                    // plain SSH sessions without remote shell integration.
                    if id.is_none() && matches!(act, Block::CopyOutput) {
                        if terminal.active_screen()? == Buffer::Alternate {
                            if let Some(text) = alt_pane_output(&terminal)? {
                                *copied.borrow_mut() = Some(Arc::from(text));
                                copy_notice.set(true);
                                copies.set(copies.get() + 1);
                                screen.borrow_mut().redraw = true;
                            }
                            continue;
                        }
                        let running = marks
                            .iter()
                            .rev()
                            .find(|m| m.command.is_some())
                            .filter(|m| m.finished.is_none());
                        if let Some(chosen) = running.map(|m| typed_output(&terminal, m)).transpose()?.flatten() {
                            if let Some(output) = chosen {
                                terminal.set_selection(Some(&output))?;
                                if let Some(mut formatter) = Formatter::new_selection(&terminal)? {
                                    let text = formatter.set_unwrap(true)?.format_alloc(None)?;
                                    *copied.borrow_mut() = Some(Arc::from(String::from_utf8_lossy(&text)));
                                    copy_notice.set(true);
                                    copies.set(copies.get() + 1);
                                }
                                screen.borrow_mut().redraw = true;
                            }
                            continue;
                        }
                    }
                    let Some(i) = block(&terminal, &marks, id)? else {
                        continue;
                    };
                    let line = marks[i].line.clone();
                    match act {
                        Block::CopyCommand => {
                            if let Some((line, _)) = line {
                                *copied.borrow_mut() = Some(Arc::from(line));
                                copy_notice.set(true);
                                copies.set(copies.get() + 1);
                            }
                        }
                        Block::CopyOutput => {
                            let at = marks[i].at.snapshot(&terminal)?;
                            let at = at.and_then(|a| terminal.point_from_grid_ref(&a, PointSpace::Screen).ok()?);
                            let fits = |_: &Mark, y: u32| Some(y) == at.map(|a| a.y);
                            if let Some(output) = output(&terminal, &marks, fits)? {
                                terminal.set_selection(Some(&output))?;
                                if let Some(mut formatter) = Formatter::new_selection(&terminal)? {
                                    let text = formatter.set_unwrap(true)?.format_alloc(None)?;
                                    *copied.borrow_mut() = Some(Arc::from(String::from_utf8_lossy(&text)));
                                    copy_notice.set(true);
                                    copies.set(copies.get() + 1);
                                }
                                screen.borrow_mut().redraw = true;
                            }
                        }
                        // Only a line that shows as itself, only at a prompt, and never with Enter.
                        Block::Rerun => {
                            drop(marks);
                            if let Some((line, width)) = line
                                && can_rerun(&terminal, width)?
                                && terminal.is_cursor_at_prompt()?
                            {
                                terminal.scroll_viewport(ScrollViewport::Bottom);
                                let mimes = [ClipboardMime::new(b"text/plain")];
                                let read = |_: &[u8], out: &mut dyn Write| out.write_all(line.as_bytes());
                                terminal.paste(Options::new().with_source(Source::Text), &mimes, read)?;
                            }
                        }
                        Block::Bookmark => {
                            marks[i].bookmarked ^= true;
                            screen.borrow_mut().redraw = true;
                        }
                    }
                }
                Event::Copy => {
                    if let Some(text) = selection_text(&terminal)? {
                        *copied.borrow_mut() = Some(text);
                        copy_notice.set(true);
                        copies.set(copies.get() + 1);
                    }
                }
                Event::Control(Asked { ask, deadline, reply }) if Instant::now() < deadline => {
                    let answer = match ask {
                        Ask::Read { what, lines } => {
                            read(&terminal, &marks.borrow(), what, lines).map_err(|e| e.to_string())
                        }
                        // One line, never empty: bracketed paste is a mode any printed bytes can turn on, so it
                        // can't vouch that a line break won't run; other control characters become spaces.
                        Ask::Send { text, .. } if text.is_empty() || text.contains(['\r', '\n']) => {
                            Err("refused: send one line of text at a time".into())
                        }
                        Ask::Send { text, enter } => {
                            let text: String = text
                                .chars()
                                .map(|c| if c.is_control() && c != '\t' { ' ' } else { c })
                                .collect();
                            terminal.scroll_viewport(ScrollViewport::Bottom);
                            let mimes = [ClipboardMime::new(b"text/plain")];
                            let read = |_: &[u8], out: &mut dyn Write| out.write_all(text.as_bytes());
                            match terminal.paste(Options::new().with_source(Source::Text), &mimes, read) {
                                Ok(_) if enter => (pty_in.borrow_mut().write_all(b"\r").map(|_| String::new()))
                                    .map_err(|e| e.to_string()),
                                Ok(_) => Ok(String::new()),
                                Err(e) => Err(e.to_string()),
                            }
                        }
                    };
                    let _ = reply.send(answer);
                    screen.borrow_mut().redraw = true;
                }
                // Its client has given up.
                Event::Control(_) => {}
                Event::Paste(text) => {
                    // Strip C0/C1 controls (other than \t, \r, \n) and Unicode line separators.
                    let text: String = text
                        .chars()
                        .map(|c| {
                            if (c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
                                || matches!(c, '\u{2028}' | '\u{2029}')
                            {
                                ' '
                            } else {
                                c
                            }
                        })
                        .collect();
                    terminal.scroll_viewport(ScrollViewport::Bottom);
                    let mimes = [ClipboardMime::new(b"text/plain")];
                    let read = |_: &[u8], out: &mut dyn Write| out.write_all(text.as_bytes());
                    terminal.paste(Options::new().with_allow_unsafe(true), &mimes, read)?;
                }
                Event::Resize { .. } if Some(i) != last_resize => {}
                Event::Resize {
                    cols,
                    rows,
                    cell_width,
                    cell_height,
                } => {
                    terminal.resize(cols, rows, cell_width, cell_height)?;
                    if let Some(grep) = &mut grep {
                        grep.changed(true);
                    }
                }
                Event::Config(config) => {
                    configure(&mut terminal, &config)?;
                    click_to_move = config.cursor_click_to_move;
                    copy_on_select = config.copy_on_select;
                    programs_copy.set(config.clipboard_write);
                    let mut screen = screen.borrow_mut();
                    (screen.selection, screen.redraw) =
                        ((config.selection_foreground, config.selection_background), true);
                }
                Event::Scroll(to) => terminal.scroll_viewport(to),
                Event::Find(Find::Needle(text, regex)) => {
                    needle = (text, regex);
                    find(&mut terminal, &mut search, &mut grep, &needle, within.is_some())?;
                }
                Event::Find(Find::Within(id)) => {
                    within = id;
                    find(&mut terminal, &mut search, &mut grep, &needle, within.is_some())?;
                }
                Event::Find(Find::End) => (search, grep, within) = (None, None, None),
                Event::Find(Find::Next { covered }) if let Some(grep) = &mut grep => {
                    let scope = scope(&terminal, &marks.borrow(), within).0;
                    grep.step(&mut terminal, true, covered, scope)
                }
                Event::Find(Find::Previous { covered }) if let Some(grep) = &mut grep => {
                    let scope = scope(&terminal, &marks.borrow(), within).0;
                    grep.step(&mut terminal, false, covered, scope)
                }
                Event::Find(Find::Next { covered }) => {
                    if let Some(search) = &mut search
                        && search.select_next(&mut terminal)?
                    {
                        out_from_under(search, &mut terminal, covered)?;
                    }
                }
                Event::Find(Find::Previous { covered }) => {
                    if let Some(search) = &mut search
                        && search.select_prev(&mut terminal)?
                    {
                        out_from_under(search, &mut terminal, covered)?;
                    }
                }
                Event::Find(Find::Copy { line }) => {
                    let coords = if let Some(grep) = &mut grep {
                        let scope = scope(&terminal, &marks.borrow(), within).0;
                        grep.current(&mut terminal, scope).map(|((y0, x0), (y1, x1))| {
                            (PointCoordinate { x: x0, y: y0 }, PointCoordinate { x: x1, y: y1 })
                        })
                    } else if let Some(search) = &mut search {
                        search.run(&mut terminal)?;
                        let has = search.snapshot(&mut terminal)?.selected_match()?.is_some();
                        if !has {
                            let _ = search.select_next(&mut terminal)?;
                        }
                        let snap = search.snapshot(&mut terminal)?;
                        let t = snap.terminal();
                        match snap.selected_match()? {
                            Some(m) => {
                                let a = t.point_from_grid_ref(&m.start(), PointSpace::Screen)?;
                                let b = t.point_from_grid_ref(&m.end(), PointSpace::Screen)?;
                                a.zip(b)
                            }
                            None => None,
                        }
                    } else {
                        None
                    };
                    if let Some((a, b)) = coords {
                        let start = terminal.grid_ref(Point::Screen(a))?;
                        let picked = if line {
                            logical_line_at(&terminal, start)?
                        } else {
                            let end = terminal.grid_ref(Point::Screen(b))?;
                            let sel = Selection::new(start, end, false);
                            terminal.set_selection(Some(&sel))?;
                            selection_text(&terminal)?.map(|text| (sel, text))
                        };
                        if let Some((sel, text)) = picked {
                            terminal.set_selection(Some(&sel))?;
                            *copied.borrow_mut() = Some(text);
                            copy_notice.set(true);
                            copies.set(copies.get() + 1);
                            screen.borrow_mut().redraw = true;
                        }
                    }
                }
                // As Ghostty: a program that has asked for the mouse gets the wheel; a full-screen one that hasn't gets
                // arrow keys (mode 1007, on by default); otherwise the view scrolls.
                Event::Wheel(rows) => {
                    if terminal.is_mouse_tracking()?
                        && let Some(input) = last_mouse
                    {
                        let notch = report(&mut mouse_encoder, &mut mouse_event, &terminal, &input, Some(rows < 0))?;
                        pty_in.borrow_mut().write_all(&notch.repeat(rows.unsigned_abs()))?;
                    } else if terminal.active_screen()? == Buffer::Alternate
                        && terminal.mode(Mode::ALT_SCROLL)?
                        && !terminal.is_mouse_tracking()?
                    {
                        let key: &[u8] = match (terminal.mode(Mode::DECCKM)?, rows < 0) {
                            (true, true) => b"\x1bOA",
                            (true, false) => b"\x1bOB",
                            (false, true) => b"\x1b[A",
                            (false, false) => b"\x1b[B",
                        };
                        pty_in.borrow_mut().write_all(&key.repeat(rows.unsigned_abs()))?;
                    } else {
                        terminal.scroll_viewport(ScrollViewport::Delta(rows));
                    }
                }
            }
            if let Some(e) = callback_error.borrow_mut().take() {
                return Err(e);
            }
        }
        if progress.get().is_some() && progress_at.get().elapsed() >= PROGRESS_LIMIT {
            progress.set(None);
        }
        if held_since.get().is_some_and(|since| since.elapsed() >= HOLD_LIMIT) {
            terminal.set_mode(Mode::SYNC_OUTPUT, false)?;
            held_since.set(None);
        }
        match held_since.get() {
            Some(_) => {
                if let Some(mut frame) = held_frame.borrow_mut().take() {
                    // The count, but not the highlights: matches are found in the screen as it is now, part way
                    // through the program's update, not as it was when the hold began.
                    if let Some(search) = &search {
                        frame.search = Some(count(search)?);
                    }
                    frame.search = grep.as_ref().map(grep::Grep::found).or(frame.search);
                    mark_place(&mut frame, &marks.borrow());
                    stamp(&mut frame);
                    on_frame(frame);
                }
            }
            None => {
                let mut frame = screen.borrow_mut().frame(&terminal)?;
                place_marks(&mut frame, &terminal, &marks.borrow())?;
                frame.dragged = dragged(&terminal, &marks.borrow(), proven_via.borrow().as_ref(), &mut last_drag)?;
                match (&mut search, &mut grep) {
                    (Some(search), _) => highlight(&mut frame, search, &mut terminal, &mut matches)?,
                    (_, Some(grep)) => {
                        let (scope, label) = scope(&terminal, &marks.borrow(), within);
                        frame.within = label;
                        grep.refresh(&terminal, false, scope);
                        grep.paint(&mut frame, &terminal);
                        frame.search = Some(grep.found());
                    }
                    _ => pin(&mut frame, &terminal, &marks.borrow(), &mut pinned)?,
                }
                stamp(&mut frame);
                on_frame(frame)
            }
        }
    }
    Ok(())
}

/// Starts the search the field asks for: libghostty's for plain text everywhere, kurrilo's for a regex or within one
/// command, with plain text escaped.
fn find<'t>(
    terminal: &mut Terminal<'t, '_>,
    search: &mut Option<Search<'t, 't>>,
    grep: &mut Option<grep::Grep>,
    (needle, regex): &(String, bool),
    within: bool,
) -> Result<(), VtError> {
    if *regex || within {
        *search = None;
        *grep = Some(grep::Grep::new(&if *regex {
            needle.clone()
        } else {
            regex::escape(needle)
        }));
    } else {
        *grep = None;
        let search = match search {
            Some(search) => search,
            None => search.insert(Search::new(terminal)?),
        };
        search.set_needle(terminal, needle.as_bytes())?;
    }
    Ok(())
}

/// Find in Output's rows, from the command's prompt to the row before the next (no rows if its mark has gone), and
/// the command as the chip names it.
fn scope(terminal: &Terminal, marks: &VecDeque<Mark>, within: Option<u64>) -> (Option<(u32, u32)>, Option<String>) {
    let Some(id) = within else {
        return (None, None);
    };
    let row = |m: &Mark| {
        let at = m.at.snapshot(terminal).ok()??;
        Some(terminal.point_from_grid_ref(&at, PointSpace::Screen).ok()??.y)
    };
    let Some(i) = marks.iter().position(|m| m.id == id) else {
        return (Some((0, 0)), Some("a command".into()));
    };
    let total = terminal.scrollbar().map_or(0, |b| b.total as u32);
    let end = marks.iter().skip(i + 1).find_map(row).unwrap_or(total);
    let label = marks[i].command.as_ref().map_or("a command".into(), |(c, _)| c.clone());
    (Some(row(&marks[i]).map_or((0, 0), |start| (start, end))), Some(label))
}

/// Scrolls up so the chosen match sits just below the search bar, if it is under it.
fn out_from_under(search: &mut Search, terminal: &mut Terminal<'_, '_>, covered: u16) -> Result<(), VtError> {
    let snapshot = search.snapshot(terminal)?;
    let row = match snapshot.selected_match()? {
        Some(chosen) => snapshot
            .terminal()
            .point_from_grid_ref(&chosen.start(), PointSpace::Viewport)?,
        None => None,
    };
    if let Some(at) = row.filter(|at| at.y < covered.into()) {
        terminal.scroll_viewport(ScrollViewport::Delta(at.y as isize - covered as isize));
    }
    Ok(())
}

/// The chosen match, counting from 1 at the newest, and how many there are, as of the last feed.
fn count(search: &Search) -> Result<Found, VtError> {
    Ok(Found::Matches(
        search.selected_index()?.map(|i| i + 1),
        search.total_matches()?,
        false,
    ))
}

/// Colours the matches on screen, the chosen one apart, and sets the count.
fn highlight(
    frame: &mut Frame,
    search: &mut Search,
    terminal: &mut Terminal<'_, '_>,
    matches: &mut MatchBuffer,
) -> Result<(), VtError> {
    search.run(terminal)?;
    frame.search = Some(count(search)?);
    let snapshot = search.snapshot(terminal)?;
    let terminal = snapshot.terminal();
    let (last_col, last_row) = (frame.cols - 1, u32::from(frame.rows) - 1);
    // The cells a match covers on screen, start and end inclusive; a match running off the top or bottom is cut.
    let span = |m: &Selection| -> Result<Option<_>, VtError> {
        let start = terminal.point_from_grid_ref(&m.start(), PointSpace::Viewport)?;
        let end = terminal.point_from_grid_ref(&m.end(), PointSpace::Viewport)?;
        Ok(match (start, end) {
            (None, None) => None,
            (start, end) => Some((
                start.map_or((0, 0), |p| (p.x, p.y)),
                end.map_or((last_col, last_row), |p| (p.x, p.y)),
            )),
        })
    };
    let chosen = snapshot.selected_match()?.map(|m| span(&m)).transpose()?.flatten();
    // Clone each matched row at most once per frame instead of once per match.
    let mut dirty_rows: Vec<Option<Vec<Cell>>> = vec![None; frame.lines.len()];
    for m in snapshot.viewport_matches(matches)? {
        let Some(((x0, y0), (x1, y1))) = span(&m)? else {
            continue;
        };
        let colour = if chosen == Some(((x0, y0), (x1, y1))) {
            CHOSEN
        } else {
            MATCH
        };
        let (y0, y1) = (y0 as u16, (y1 as u16).min(frame.rows - 1));
        for y in y0..=y1 {
            let row = dirty_rows[y as usize].get_or_insert_with(|| frame.lines[y as usize].to_vec());
            let from = if y == y0 { x0 } else { 0 };
            let mut to = if y == y1 { x1.min(last_col) } else { last_col };
            if row[to as usize].wide && to < last_col {
                to += 1;
            }
            for cell in row.iter_mut().take(to as usize + 1).skip(from as usize) {
                (cell.fg, cell.bg) = (frame.background, colour);
            }
        }
    }
    for (y, row) in dirty_rows.into_iter().enumerate() {
        if let Some(row) = row {
            frame.lines[y] = row.into();
        }
    }
    Ok(())
}

/// Colours the cells from `from` to `to`, (column, row) in reading order and inclusive, clamped to the frame; both
/// halves of a wide character.
fn paint(frame: &mut Frame, (x0, y0): (u16, u16), (x1, y1): (u16, u16), colour: Rgb) {
    let (last_col, last_row) = (frame.cols - 1, frame.rows - 1);
    for y in y0..=y1.min(last_row) {
        let mut row = frame.lines[y as usize].to_vec();
        let from = if y == y0 { x0 } else { 0 };
        let mut to = if y == y1 { x1.min(last_col) } else { last_col };
        if row[to as usize].wide && to < last_col {
            to += 1;
        }
        for cell in row.iter_mut().take(to as usize + 1).skip(from as usize) {
            (cell.fg, cell.bg) = (frame.background, colour);
        }
        frame.lines[y as usize] = row.into();
    }
}

/// The config's colours over libghostty's palette, and 10,000 lines of scrollback.
pub fn configure(terminal: &mut Terminal<'_, '_>, config: &Config) -> Result<(), VtError> {
    let rgb = |[r, g, b]: [u8; 3]| RgbColor { r, g, b };
    // Back to libghostty's palette first, so entries a reloaded config no longer sets go back too.
    terminal.set_default_color_palette(None)?;
    if !config.palette.is_empty() {
        let mut palette = terminal.default_color_palette()?;
        for &(index, colour) in &config.palette {
            palette.0[index as usize] = rgb(colour);
        }
        terminal.set_default_color_palette(Some(palette))?;
    }
    terminal
        .set_default_fg_color(Some(rgb(config.foreground)))?
        .set_default_bg_color(Some(rgb(config.background)))?
        .set_default_cursor_color(config.cursor_color.map(rgb))?
        // The byte limit defaults to 10,000 bytes, about one page, and the first limit reached wins; `None` is that
        // default, so no byte limit is `usize::MAX`.
        .set_scrollback_max_bytes(Some(usize::MAX))?
        .set_scrollback_max_lines(Some(10_000))?;
    Ok(())
}

/// Reusable libghostty render objects, and the last frame's rows for reuse.
pub struct Screen<'alloc> {
    state: RenderState<'alloc>,
    rows: RowIterator<'alloc>,
    cells: CellIterator<'alloc>,
    lines: Vec<Arc<[Cell]>>,
    image_list: ImageIterator<'alloc>,
    /// The image list's generation when last read, the list, and each image's generation, size and pixels by id.
    placements: Option<u64>,
    images: Arc<[Image]>,
    pixels: HashMap<u32, Pixels>,
    /// The config's selection foreground and background.
    pub selection: (Option<Rgb>, Option<Rgb>),
    /// Re-read every row next time, as when the selection changes.
    pub redraw: bool,
}

impl<'alloc> Screen<'alloc> {
    pub fn new() -> Result<Self, VtError> {
        Ok(Self {
            state: RenderState::new()?,
            rows: RowIterator::new()?,
            cells: CellIterator::new()?,
            lines: Vec::new(),
            image_list: ImageIterator::new()?,
            placements: None,
            images: Arc::new([]),
            pixels: HashMap::new(),
            selection: (None, None),
            redraw: false,
        })
    }

    /// The current screen, re-reading only the rows that changed since the last call.
    pub fn frame(&mut self, terminal: &Terminal<'alloc, '_>) -> Result<Frame, VtError> {
        let snapshot = self.state.update(terminal)?;
        let colors = snapshot.colors()?;
        let (cols, rows) = (snapshot.cols()?, snapshot.rows()?);
        if self.lines.len() != rows as usize || self.lines.first().is_some_and(|l| l.len() != cols as usize) {
            self.lines = vec![Arc::from(vec![Cell::default(); cols as usize]); rows as usize];
            snapshot.set_dirty(Dirty::Full)?;
        }
        let cursor = snapshot.cursor()?;
        let cursor = cursor.viewport.filter(|_| cursor.visible).map(|at| Cursor {
            x: at.x,
            y: at.y,
            style: match cursor.visual_style {
                CursorVisualStyle::Bar => CursorStyle::Bar,
                CursorVisualStyle::Underline => CursorStyle::Underline,
                CursorVisualStyle::BlockHollow => CursorStyle::Hollow,
                _ => CursorStyle::Block,
            },
            blinking: cursor.blinking,
            color: colors.cursor.map(rgb),
        });
        if std::mem::take(&mut self.redraw) {
            snapshot.set_dirty(Dirty::Full)?;
        }
        let placements = snapshot.image_placements_generation()?;
        if self.placements != Some(placements) {
            self.placements = Some(placements);
            self.images = images(&mut self.image_list, &snapshot, terminal, &mut self.pixels)?.into();
        }
        let default_fg = rgb(colors.foreground);
        let default_bg = rgb(colors.background);
        let mut row_it = self.rows.update(&snapshot)?;
        while let Some((y, row)) = row_it.next_dirty() {
            let mut line = Vec::with_capacity(cols as usize);
            let chosen = row.selection()?.map(|s| s.start_x..=s.end_x);
            let mut cell_it = self.cells.update(row)?;
            let mut x = 0;
            while let Some(cell) = cell_it.next() {
                // Skip style() and fg_color() FFI calls on unstyled cells, while still checking bg_color() for
                // background-only / BCE cells.
                let (mut fg, mut bg, faint, bold, italic, underline, strikethrough, invisible) =
                    if cell.has_styling()? {
                        let style = cell.style()?;
                        let mut fg = cell.fg_color()?.unwrap_or(colors.foreground);
                        let mut bg = cell.bg_color()?.unwrap_or(colors.background);
                        if style.inverse {
                            std::mem::swap(&mut fg, &mut bg);
                        }
                        (
                            rgb(fg),
                            rgb(bg),
                            style.faint,
                            style.bold,
                            style.italic,
                            style.underline != Underline::None,
                            style.strikethrough,
                            style.invisible,
                        )
                    } else {
                        let bg = cell.bg_color()?.map(rgb).unwrap_or(default_bg);
                        (default_fg, bg, false, false, false, false, false, false)
                    };
                // Selected cells take the config's colours, or swap theirs, as in Ghostty.
                if chosen.as_ref().is_some_and(|c| c.contains(&x)) {
                    (fg, bg) = (self.selection.0.unwrap_or(bg), self.selection.1.unwrap_or(fg));
                }
                x += 1;
                let mut text = String::new();
                if !invisible {
                    cell.graphemes_utf8(&mut text)?;
                }
                line.push(Cell {
                    text,
                    fg: if faint { mix(fg, bg) } else { fg },
                    bg,
                    bold,
                    italic,
                    underline,
                    strikethrough,
                    wide: cell.raw_cell()?.wide()? == CellWide::Wide,
                });
            }
            self.lines[y as usize] = line.into();
        }
        snapshot.clean()?;
        Ok(Frame {
            cols,
            rows,
            lines: self.lines.clone(),
            cursor,
            background: rgb(colors.background),
            // A program sets it, and it shows on the tab, the titlebar and the taskbar.
            title: plain(&String::from_utf8_lossy(terminal.title()?), 200),
            pwd: {
                let pwd = terminal.pwd()?;
                String::from_utf8_lossy(&pwd[..pwd.len().min(2048)]).into_owned()
            },
            search: None,
            bells: 0,
            progress: None,
            notices: 0,
            notice: None,
            selected: selected(terminal)?,
            mouse: terminal.is_mouse_tracking()?,
            alt: terminal.active_screen()? == Buffer::Alternate,
            scroll: {
                let bar = terminal.scrollbar()?;
                (bar.total, bar.offset, bar.len)
            },
            marks: Vec::new(),
            finished: Vec::new(),
            header: None,
            within: None,
            last: None,
            folder: String::new(),
            ran: None,
            copies: 0,
            copied: None,
            copy_notice: true,
            status: None,
            reports: 0,
            root_status: None,
            root_reports: 0,
            statuses: Arc::from([]),
            images: self.images.clone(),
            dragged: None,
            keys: None,
        })
    }
}

/// An image's generation, width, height and pixels as 8-bit RGBA.
type Pixels = (u64, u32, u32, Arc<[u8]>);

/// The Kitty images on screen in drawing order, at most [`MAX_IMAGES`] of the topmost, with their pixels from
/// `pixels`, which then keeps only theirs. A placement or image that can't be read is left out.
fn images<'alloc>(
    list: &mut ImageIterator<'alloc>,
    snapshot: &Snapshot<'alloc, '_>,
    terminal: &Terminal<'alloc, '_>,
    pixels: &mut HashMap<u32, Pixels>,
) -> Result<Vec<Image>, VtError> {
    let mut placed = Vec::new();
    let mut it = list.update(snapshot)?;
    while let Some(p) = it.next() {
        let read = || -> Result<_, VtError> {
            let layer = match p.layer()? {
                ImageLayer::BelowBackground => Layer::BelowBackground,
                ImageLayer::BelowText => Layer::BelowText,
                _ => Layer::AboveText,
            };
            let image = Image {
                pixels: Arc::new([]),
                width: 0,
                height: 0,
                cell: (p.viewport_col()?, p.viewport_row()?),
                offset: (p.cell_offset_x()?, p.cell_offset_y()?),
                size: (p.pixel_width()?, p.pixel_height()?),
                source: [p.source_x()?, p.source_y()?, p.source_width()?, p.source_height()?],
                layer,
            };
            let kitty = p.protocol()? == ImageProtocol::Kitty;
            Ok(kitty.then_some(((layer, p.z()?), p.image_id()?, p.image_generation()?, image)))
        };
        placed.extend(read().ok().flatten());
    }
    placed.sort_by_key(|(order, ..)| *order);
    placed.drain(..placed.len().saturating_sub(MAX_IMAGES));
    let Some(graphics) = terminal.kitty_graphics()? else {
        return Ok(Vec::new());
    };
    let mut kept = HashMap::new();
    let images = placed
        .into_iter()
        .filter_map(|(_, id, generation, image)| {
            let cached = kept.get(&id).or(pixels.get(&id)).filter(|c| c.0 == generation).cloned();
            let (_, width, height, rgba) = match cached {
                Some(entry) => entry,
                None => {
                    let source = graphics.image(id)?;
                    let (width, height) = (source.width().ok()?, source.height().ok()?);
                    let count = (width as usize).checked_mul(height as usize)?;
                    let rgba = to_rgba(source.format().ok()?, source.data().ok()??, count)?;
                    (generation, width, height, rgba.into())
                }
            };
            kept.insert(id, (generation, width, height, rgba.clone()));
            Some(Image {
                pixels: rgba,
                width,
                height,
                ..image
            })
        })
        .collect();
    *pixels = kept;
    Ok(images)
}

/// `count` pixels of `data` in `format` as 8-bit RGBA; `None` for PNG, which is decoded on arrival, or a wrong length.
fn to_rgba(format: ImageFormat, data: &[u8], count: usize) -> Option<Vec<u8>> {
    // Reject RGBA expansion that would exceed IMAGE_STORAGE.
    let out_len = count.checked_mul(4)?;
    if (out_len as u64) > IMAGE_STORAGE {
        return None;
    }
    if format == ImageFormat::Rgba {
        return (data.len() == out_len).then(|| data.to_vec());
    }
    let size = match format {
        ImageFormat::Rgb => 3,
        ImageFormat::GrayAlpha => 2,
        ImageFormat::Gray => 1,
        _ => return None,
    };
    if data.len() != count.checked_mul(size)? {
        return None;
    }
    let mut out = Vec::with_capacity(out_len);
    match size {
        3 => {
            for &[r, g, b] in data.as_chunks::<3>().0 {
                out.extend_from_slice(&[r, g, b, 255]);
            }
        }
        2 => {
            for &[v, a] in data.as_chunks::<2>().0 {
                out.extend_from_slice(&[v, v, v, a]);
            }
        }
        _ => {
            for &v in data {
                out.extend_from_slice(&[v, v, v, 255]);
            }
        }
    }
    Some(out)
}

/// Halfway between `a` and `b`, for faint text.
fn mix(a: Rgb, b: Rgb) -> Rgb {
    std::array::from_fn(|i| ((a[i] as u16 + b[i] as u16) / 2) as u8)
}

fn rgb(c: RgbColor) -> Rgb {
    [c.r, c.g, c.b]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_line_that_can_be_read_whole_above_the_prompt_can_be_rerun() {
        let terminal = Terminal::new(10, 3).unwrap();
        assert!(can_rerun(&terminal, 20).unwrap());
        assert!(!can_rerun(&terminal, 21).unwrap());
    }

    #[test]
    fn only_a_line_that_shows_as_itself_can_be_rerun() {
        assert!(rerun_safe("cargo test --workspace"));
        assert!(rerun_safe("git log --format='%h %s' | head"));
        assert!(rerun_safe("écho 中文 ✓"));
        for bad in [
            "",
            "ls\rrm -rf ~",
            "ls\nrm -rf ~",
            "ls\trm",
            "ls\u{1b}[2K",
            "ls\u{85}",
            "ls\u{7f}",
            "echo \u{202E}fdp.exe",
            "echo a\u{200B}b",
            "ls\u{2028}rm",
            "ls\u{a0}rm",
            "ls\u{3000}rm",
            "e\u{301}\u{301}\u{301}\u{301}\u{301}",
        ] {
            assert!(!rerun_safe(bad), "{bad:?}");
        }
    }

    #[test]
    fn program_text_is_made_plain() {
        // Controls, direction and format characters, and every kind of space and line break, become one space.
        let tricky = "\u{202E}evil\u{FE0F}\u{200B}\u{2028}\u{2029}\t\u{0085}a\u{FEFF}b\u{E0041}\u{3164}\u{00AD}c\u{7}";
        assert_eq!(plain(tricky, 200), "evil a b c");
        assert_eq!(plain("  \u{2066}  ", 200), "");
        // At most 4 marks on a letter.
        assert_eq!(
            plain(&format!("e{}x", "\u{0301}".repeat(50)), 200),
            format!("e{}x", "\u{0301}".repeat(4))
        );
        // Cut by characters, never inside one.
        assert_eq!(plain("ééééé", 3), "ééé");
        assert_eq!(plain("ab cd", 3), "ab");
        assert_eq!(
            Notice::new(b"\xed\xa0\x80T", b"ok\x00").title,
            "\u{FFFD}\u{FFFD}\u{FFFD}T"
        );
    }

    #[test]
    fn records_follow_the_spec() {
        let status = |doing| {
            Some(Status {
                doing,
                message: String::new(),
            })
        };
        let mut records = Records::default();
        records.report(b"build", status(Doing::Working(None)), false, 1);
        records.report(b"build/test", status(Doing::Done), false, 2);
        records.report(b"buildx", status(Doing::Error), false, 3);
        assert_eq!(records.status(), status(Doing::Working(None)));
        assert_eq!(records.root_status(), None);
        assert_eq!(
            records
                .named()
                .iter()
                .map(|r| (r.id.as_str(), r.seq))
                .collect::<Vec<_>>(),
            vec![("build", 1), ("buildx", 3), ("build/test", 2)]
        );
        // Clearing "build" takes "build/test" but not "buildx".
        records.report(b"build", None, true, 4);
        assert_eq!(records.entries.len(), 1);
        records.report(b"", status(Doing::Blocked(Need::Question)), false, 5);
        records.report(b"", status(Doing::Working(Some(5))), false, 6);
        assert_eq!(records.entries.len(), 2);
        assert_eq!(records.status(), status(Doing::Working(Some(5))));
        assert_eq!(records.root_status(), status(Doing::Working(Some(5))));
        assert_eq!(records.named().len(), 1);
        records.prompt();
        assert_eq!(records.status(), status(Doing::Error));
        assert_eq!(records.root_status(), None);
        records.report(b"", None, true, 7);
        assert_eq!(records.status(), None);
        assert!(records.named().is_empty());
        // The longest unreported goes first.
        (0..=Records::MAX)
            .for_each(|i| records.report(i.to_string().as_bytes(), status(Doing::Done), false, 10 + i as u64));
        assert_eq!(
            (records.entries.len(), records.entries[0].0.as_slice()),
            (Records::MAX, &b"1"[..])
        );
        // Long ids truncate to 24 chars with an ellipsis.
        assert_eq!(plain_id(b"123456789012345678901234"), "123456789012345678901234");
        assert_eq!(plain_id(b"1234567890123456789012345"), "123456789012345678901234…");
    }

    #[test]
    fn paste_is_safe_rejects_c0_c1_and_unicode_line_breaks() {
        assert!(paste_is_safe("hello\tworld"));
        assert!(!paste_is_safe("hello\u{009B}201~world"));
        assert!(!paste_is_safe("hello\u{0085}world"));
        assert!(!paste_is_safe("hello\u{2028}world"));
        assert!(!paste_is_safe("hello\u{2029}world"));
        assert!(!paste_is_safe("hello\x10world"));
        assert!(!paste_is_safe("hello\x07world"));
    }
}
