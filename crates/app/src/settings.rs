//! The settings window: its own top-level window, owned by the terminal's, drawn by
//! its own renderer. Every change is written to the config or a profile's file at once; the terminal's window then
//! reloads them, as it does for any edit, and this window shows what they now say.

use std::collections::HashMap;
use std::io::Read as _;
use std::os::windows::fs::MetadataExt as _;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use kurrilo_config::Config;
use kurrilo_config::edit;
use kurrilo_config::keybind::{self, Key, Trigger};
use kurrilo_config::line::Item as Part;
use kurrilo_config::settings::{self as model, Control, Files, Group, Nav, Page, Row, Section, Value};
use kurrilo_render::Renderer;
use kurrilo_render::chrome::Chrome;
use kurrilo_render::field::{self, Field};
use kurrilo_render::settings::{
    self as layout, Builder, CommandStatus, DeleteButton, DeleteConfirm, Drag, Layout, Line, Open, Popover,
    ProfileAction, Spot, View,
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
    ScreenToClient,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VIRTUAL_KEY, VK_A, VK_BACK, VK_C, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F4, VK_HOME, VK_LEFT,
    VK_LWIN, VK_MENU, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP, VK_V, VK_X, VK_Z,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetMessageTime, HTCLIENT, IDC_ARROW, IDC_HAND, IDC_IBEAM, IsZoomed, LoadCursorW, PostMessageW,
    RegisterClassW, SM_CXICON, SW_SHOW, SW_SHOWNORMAL, SetCursor, SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE,
    WM_APP, WM_CAPTURECHANGED, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_SYSKEYDOWN, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::w;

use crate::win::{self, Result};

/// From WinUser.h; the windows crate has it only in its Controls feature.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Background profile `command` test finished.
const WM_TEST_DONE: u32 = WM_APP + 20;
/// The window's default size in DIPs, if the work area has room.
const SIZE: (i32, i32) = (1200, 800);
/// How far a notch of the wheel scrolls, in DIPs.
const NOTCH: f32 = 48.0;

/// A chip pressed: which, where the mouse went down, and where in the chip.
type Press = ((usize, usize), (f32, f32), (f32, f32));

/// The editor open on a line's value.
struct Opened {
    at: (usize, usize),
    /// What is typed in a field, and its caret.
    field: Field,
    /// First visible wrapped line when a text field exceeds `MAX_FIELD_LINES`.
    field_scroll: usize,
    /// Keyboard focus is on the footer's Remove link (`Tab`).
    remove_focused: bool,
    /// The option or feature with the keyboard.
    lit: usize,
    /// First visible row index in a scrollable theme picker list.
    list_scroll: usize,
    /// Currently saved theme name before previewing in the theme picker.
    saved_theme: Option<String>,
    /// What removing the line goes back to, while the file holds it.
    default: Option<String>,
    /// How many changes there were to undo when it opened: Escape undoes those since.
    mark: usize,
}

/// The delete/reset profile confirmation modal's state.
struct DeleteState {
    name: String,
    file_path: PathBuf,
    file_label: String,
    action: ProfileAction,
    /// Generated WSL profile name that reappears after deleting an override file, if any.
    restores_as: Option<String>,
    is_default: bool,
    focused: DeleteButton,
}

pub struct Settings {
    pub hwnd: HWND,
    renderer: Renderer,
    dpi: u32,
    chrome: Chrome,
    config_path: PathBuf,
    /// The config's text and each profile's, as last read; `None` for a file that couldn't be, which isn't written.
    config_text: Option<String>,
    profile_texts: Vec<Option<String>>,
    page: Page,
    query: String,
    searching: bool,
    nav: Vec<Nav>,
    /// The file the page writes, and the page's name.
    heading: (String, String),
    groups: Vec<Group>,
    /// Each group's page.
    pages: Vec<Page>,
    scroll: f32,
    nav_scroll: f32,
    focus: Option<(usize, usize)>,
    /// Header delete/reset action available on the current profile page.
    profile_action: Option<ProfileAction>,
    /// Keyboard focus is on the header profile action button.
    action_focused: bool,
    /// The last focus came from the keyboard, so it is ringed.
    keyboard: bool,
    open: Option<Opened>,
    /// Open delete/reset profile confirmation dialog.
    confirm: Option<DeleteState>,
    problem: Option<String>,
    hovered: Option<Spot>,
    high_surrogate: Option<u16>,
    /// A new profile to show once it has loaded.
    new_profile: Option<String>,
    /// Where to navigate after deleting/resetting a profile reloads the config.
    after_delete: Option<Option<String>>,
    /// Each change written: its file, what it held before and after. Ctrl+Z puts back the last.
    undo: Vec<(PathBuf, String, String)>,
    /// The activity line's parts and what isn't on it; the chip with the keyboard, by part, or 3 for the tray's;
    /// the chip pressed, where, and where in it; the one dragged; and the words typed for a text item.
    line: [Vec<Part>; 3],
    tray: Vec<Part>,
    chip: Option<(usize, usize)>,
    press: Option<Press>,
    drag: Option<Drag>,
    /// Drag-selecting inside the open text field, and last click (time, pos, count) for double/triple click.
    field_drag: bool,
    field_click: (u32, (f32, f32), u8),
    typing: Option<String>,
    /// The Space that began typing, whose character is still to come.
    began: bool,
    /// A file was written; the terminal's window reloads.
    pub wrote: bool,
    /// For the terminal's window to show.
    pub warnings: Vec<String>,
    /// The installed fixed-width fonts, read when the font picker first opens.
    /// Cached installed fixed-width font names for the terminal font picker.
    fonts: Option<Vec<String>>,
    /// Cached installed font names for the tab-bar and activity-line font pickers.
    ui_fonts: Option<Vec<String>>,
    /// Built-in and user `themes\` entries loaded when the theme picker opens.
    themes: Vec<kurrilo_config::themes::ThemeSwatch>,
    /// The scrollbar's thumb is dragged, held this far below its top.
    grab: Option<f32>,
    /// The theme picker's scrollbar thumb is dragged, held this far below its top.
    theme_grab: Option<f32>,
    /// Profile name of the currently shown `Page::Profile` (`None` = Defaults).
    current_profile: Option<String>,
    /// Per-profile inline command status/error shown directly beneath `command`.
    command_statuses: HashMap<Option<String>, CommandStatus>,
    /// Monotonic counter so stale background command test results are ignored.
    test_seq: u64,
    /// Latest expected sequence number per profile (`None` = Defaults).
    test_seqs: HashMap<Option<String>, u64>,
    /// Channel carrying completed background command test results `(seq, profile_key, status)`.
    test_tx: mpsc::Sender<TestResult>,
    test_rx: mpsc::Receiver<TestResult>,
}

type TestResult = (u64, Option<String>, CommandStatus);

/// The font picker's first choice: none in the file.
const DEFAULT_FONT: &str = "Default (JetBrains Mono)";
/// The most fonts the picker lists; typing narrows them.
const FONTS: usize = 8;

/// The value in a row's line.
fn value_of(row: &Row) -> String {
    let (start, end) = layout::value(row);
    row.line.chars().skip(start).take(end - start).collect()
}

impl Settings {
    pub fn open(owner: HWND, config_path: PathBuf, config: &Config) -> Result<Self> {
        // SAFETY: plain Win32 calls with valid arguments; `settings_proc` matches WNDPROC. Registering again fails,
        // which is harmless: the class is there.
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None)?;
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(win::settings_proc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: win::logo(SM_CXICON),
                lpszClassName: w!("kurrilo settings"),
                ..Default::default()
            });
            let scale = |dips: i32| dips * GetDpiForWindow(owner) as i32 / 96;
            let (width, height) = (scale(SIZE.0), scale(SIZE.1));
            // In the middle of the work area of the terminal's monitor, and no larger.
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut monitor);
            let area = monitor.rcWork;
            let (width, height) = (width.min(area.right - area.left), height.min(area.bottom - area.top));
            let middle = |start: i32, end: i32, size: i32| start.max((start + end - size) / 2);
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("kurrilo settings"),
                w!("kurrilo settings"),
                WS_OVERLAPPEDWINDOW,
                middle(area.left, area.right, width),
                middle(area.top, area.bottom, height),
                width,
                height,
                Some(owner),
                None,
                Some(instance.into()),
                None,
            )?
        };
        win::square(hwnd);
        // SAFETY: hwnd is this window.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let (width, height) = win::client_size(hwnd)?;
        let (renderer, _) = Renderer::new(hwnd, dpi, width, height, config, false, false)?;
        let (test_tx, test_rx) = mpsc::channel();
        let mut settings = Self {
            hwnd,
            renderer,
            dpi,
            chrome: Chrome::default(),
            config_path,
            config_text: None,
            profile_texts: Vec::new(),
            page: Page::Profile(None, Section::Appearance),
            query: String::new(),
            searching: false,
            nav: Vec::new(),
            heading: Default::default(),
            groups: Vec::new(),
            pages: Vec::new(),
            scroll: 0.0,
            nav_scroll: 0.0,
            focus: None,
            profile_action: None,
            action_focused: false,
            keyboard: false,
            open: None,
            confirm: None,
            problem: None,
            hovered: None,
            fonts: None,
            ui_fonts: None,
            themes: Vec::new(),
            grab: None,
            theme_grab: None,
            high_surrogate: None,
            new_profile: None,
            after_delete: None,
            undo: Vec::new(),
            line: Default::default(),
            tray: Vec::new(),
            chip: None,
            press: None,
            drag: None,
            field_drag: false,
            field_click: (0, (0.0, 0.0), 0),
            typing: None,
            began: false,
            wrote: false,
            warnings: Vec::new(),
            current_profile: None,
            command_statuses: HashMap::new(),
            test_seq: 0,
            test_seqs: HashMap::new(),
            test_tx,
            test_rx,
        };
        settings.reload(config)?;
        // SAFETY: hwnd is this window. Its first paint comes as a message, once App is free.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        Ok(settings)
    }

    /// Reads the files again and shows what they now say.
    pub fn reload(&mut self, config: &Config) -> Result<()> {
        let read = |path: &std::path::Path| match crate::win::read_config_file(path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
            Err(_) => None,
        };
        self.config_text = read(&self.config_path);
        // A generated profile reads as its lines until its file is made by its first change.
        self.profile_texts = config
            .profiles
            .iter()
            .map(|p| p.generated.clone().or_else(|| read(&p.file)))
            .collect();
        if let Some(target) = self.after_delete.take() {
            let next = target
                .and_then(|name| config.profiles.iter().position(|p| p.name == name))
                .map_or(Page::Profile(None, Section::Appearance), |i| {
                    Page::Profile(Some(i), Section::Appearance)
                });
            self.choose(next);
        }
        if let Some(name) = self.new_profile.take() {
            match config.profiles.iter().position(|p| p.name == name) {
                Some(i) => self.choose(Page::Profile(Some(i), Section::Command)),
                None => self.new_profile = Some(name),
            }
        }
        if let Page::Profile(Some(i), section) = self.page
            && i >= config.profiles.len()
        {
            self.page = Page::Profile(None, section);
        }
        self.refresh(config);
        self.ensure_chosen_visible();
        self.draw()
    }

    /// Builds what is shown from the files and the config.
    fn refresh(&mut self, config: &Config) {
        let files = Files {
            config: self.config_text.as_deref().unwrap_or(""),
            profiles: self.profile_texts.iter().map(|t| t.as_deref().unwrap_or("")).collect(),
        };
        self.nav = model::nav(config, &files, self.page);
        if self.query.is_empty() {
            let (file, title) = model::heading(self.page, config);
            self.heading = (file, title.into());
            self.groups = model::groups(self.page, config, &files);
            self.pages = vec![self.page; self.groups.len()];
        } else {
            let found = model::search(&self.query, config, &files);
            let title = match found.len() {
                0 => format!("Nothing matches “{}”", self.query),
                _ => format!("Lines with “{}” in them", self.query),
            };
            self.heading = (String::new(), title);
            (self.pages, self.groups) = found.into_iter().unzip();
        }
        self.current_profile = match self.page {
            Page::Profile(Some(i), _) => config.profiles.get(i).map(|p| p.name.clone()),
            _ => None,
        };
        self.profile_action = match self.page {
            Page::Profile(Some(i), _) => config.profiles.get(i).and_then(|p| {
                p.generated.is_none().then_some(if p.overrides_generated.is_some() {
                    ProfileAction::ResetWsl
                } else {
                    ProfileAction::Delete
                })
            }),
            _ => None,
        };
        if self.profile_action.is_none() {
            self.action_focused = false;
        }
        if let Some(c) = &mut self.confirm {
            match config
                .profiles
                .iter()
                .find(|p| p.file == c.file_path && p.generated.is_none())
            {
                Some(p) => {
                    c.name.clone_from(&p.name);
                    c.action = if p.overrides_generated.is_some() {
                        ProfileAction::ResetWsl
                    } else {
                        ProfileAction::Delete
                    };
                    c.restores_as.clone_from(&p.overrides_generated);
                    c.is_default = config.default_profile.as_deref() == Some(&p.name)
                        && p.overrides_generated.as_deref() != Some(p.name.as_str());
                }
                None => self.confirm = None,
            }
        }
        let row = |(g, r): (usize, usize)| self.groups.get(g).and_then(|group| group.rows.get(r));
        self.focus = self.focus.filter(|&f| row(f).is_some());
        match self.open.as_ref().map(|o| o.at) {
            Some(at) if row(at).is_none() => self.close_open(),
            Some((g, r)) => {
                let row = &self.groups[g].rows[r];
                let unset = || model::unset(self.pages[g], &row.change, config, &files);
                let default = row.set.then(unset).flatten().map(|row| value_of(&row));
                let open = self.open.as_mut().unwrap();
                if default.is_none() {
                    open.remove_focused = false;
                }
                open.default = default;
            }
            None => {}
        }
        // A line changed elsewhere ends a drag or typing begun on the old one.
        if self.line != config.activity_line {
            (self.press, self.drag, self.typing) = (None, None, None);
        }
        self.line.clone_from(&config.activity_line);
        self.tray = Part::all()
            .into_iter()
            .filter(|p| matches!(p, Part::Text(_)) || !self.line.iter().flatten().any(|q| q == p))
            .collect();
        self.chip = self.chip.filter(|&(part, i)| i < self.chips(part));
        self.fill_fonts();
        self.fill_themes();
        self.scroll = self.scroll.min(self.most());
        self.nav_scroll = self.nav_scroll.min(self.most_nav());
    }

    fn has_problem(&self) -> bool {
        self.problem.is_some() && self.open.is_none()
    }

    fn most_nav(&self) -> f32 {
        let chosen = self.query.is_empty().then_some(self.page);
        self.layout()
            .most_nav_scroll(&self.nav, chosen, chosen.is_some(), self.has_problem())
    }

    /// Scrolls the left-hand nav list so `rect` (in current scrolled coordinates) sits inside `nav_clip`.
    fn ensure_nav_visible(&mut self, rect: [f32; 4]) {
        let clip = self.layout().nav_clip(self.has_problem());
        let pad = 8.0 * self.layout().dip;
        let next = if rect[1] < clip[1] + pad {
            self.nav_scroll - (clip[1] + pad - rect[1])
        } else if rect[3] > clip[3] - pad {
            self.nav_scroll + (rect[3] - (clip[3] - pad))
        } else {
            return;
        };
        self.nav_scroll = next.clamp(0.0, self.most_nav());
    }

    fn ensure_action_visible(&mut self) {
        let chosen = self.query.is_empty().then_some(self.page);
        if let Some(i) = self.nav.iter().position(|n| matches!(n, Nav::DeleteProfile { .. })) {
            let rect = self.layout().entries(&self.nav, chosen, self.nav_scroll)[i];
            self.ensure_nav_visible(rect);
        }
    }

    fn ensure_chosen_visible(&mut self) {
        let chosen = self.query.is_empty().then_some(self.page);
        let l = self.layout();
        if let Some(card) = l.active_card(&self.nav, chosen, self.nav_scroll) {
            let clip = l.nav_clip(self.has_problem());
            if card[3] - card[1] <= clip[3] - clip[1] {
                self.ensure_nav_visible(card);
                return;
            }
        }
        if let Some(page) = chosen
            && let Some(i) = self.nav.iter().position(|n| match n {
                Nav::Page { page: p, indent, .. } => {
                    let header = matches!(
                        (p, indent),
                        (Page::Profile(None, _), 1) | (Page::Profile(Some(_), _), 0)
                    );
                    !header && *p == page
                }
                _ => false,
            })
        {
            let rect = l.entries(&self.nav, chosen, self.nav_scroll)[i];
            self.ensure_nav_visible(rect);
        }
    }

    /// How many chips a part of the line has, or the tray as part 3.
    fn chips(&self, part: usize) -> usize {
        match part {
            3 => self.tray.len(),
            _ => self.line[part].len(),
        }
    }

    fn layout(&self) -> Layout {
        self.renderer.settings_layout()
    }

    fn popover(&self) -> Option<Popover> {
        self.renderer.settings_popover(&self.view())
    }

    fn most(&self) -> f32 {
        self.layout().most_scroll(self.lines())
    }

    /// Records a command launch/exit error for `profile` (`None` = Defaults) and redraws if visible.
    pub fn set_command_error(&mut self, profile: Option<String>, headline: String, detail: String) {
        self.command_statuses
            .insert(profile, CommandStatus::Error { headline, detail });
        let _ = self.draw();
    }

    /// Clears any recorded command status/error for `profile` (e.g. after a successful launch) and redraws.
    pub fn clear_command_error(&mut self, profile: &Option<String>) {
        if self.command_statuses.remove(profile).is_some() {
            let _ = self.draw();
        }
    }

    /// Navigates directly to `profile`'s `Command` section, focuses `command`, and brings Settings to the front.
    pub fn open_profile_command(&mut self, config: &Config, profile: Option<&str>) {
        let idx = profile.and_then(|name| config.profiles.iter().position(|p| p.name == name));
        self.query.clear();
        self.searching = false;
        self.choose(Page::Profile(idx, Section::Command));
        self.refresh(config);
        self.ensure_chosen_visible();
        self.focus = self.groups.iter().enumerate().find_map(|(g, grp)| {
            grp.rows
                .iter()
                .position(|r| r.change == model::Change::Key("command"))
                .map(|r| (g, r))
        });
        self.keyboard = true;
        // SAFETY: `self.hwnd` is this live settings window.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
        let _ = self.draw();
    }

    fn can_test_command(&self) -> bool {
        self.query.is_empty() && matches!(self.page, Page::Profile(_, Section::Command))
    }

    fn current_command_status(&self) -> Option<&CommandStatus> {
        self.can_test_command()
            .then(|| self.command_statuses.get(&self.current_profile))
            .flatten()
    }

    /// Runs the current profile's `command` in a kill-on-close background Job Object for up to 2.5 s and posts
    /// `WM_TEST_DONE` with the result so the UI thread stays free.
    fn test_command(&mut self, config: &Config) {
        let fresh;
        let active_config = if self.wrote {
            fresh = win::load_config(Some(&self.config_path)).0;
            &fresh
        } else {
            config
        };
        let (profile_key, shown) = match self.page {
            Page::Profile(Some(i), Section::Command) => match active_config.profiles.get(i) {
                Some(p) => (Some(p.name.clone()), p.config.clone()),
                None => return,
            },
            Page::Profile(None, Section::Command) => (None, active_config.clone()),
            _ => return,
        };
        let Some(raw) = shown.command.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            self.command_statuses
                .insert(profile_key, CommandStatus::Ok("Uses default PowerShell".into()));
            return;
        };
        let expanded = kurrilo_pty::expand(raw);
        let folder = match shown.working_directory.as_deref() {
            Some("home") => std::env::var_os("USERPROFILE").map(PathBuf::from),
            other => other.map(PathBuf::from),
        }
        .filter(|p| p.is_dir());

        self.test_seq += 1;
        let seq = self.test_seq;
        self.test_seqs.insert(profile_key.clone(), seq);
        self.command_statuses
            .insert(profile_key.clone(), CommandStatus::Testing);
        let tx = self.test_tx.clone();
        let raw_hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let status = match kurrilo_pty::spawn_in_job(&expanded, 100, 24, folder.as_deref()) {
                Err(e) => {
                    let msg = e.to_string();
                    let detail = msg.split(" (os error").next().unwrap_or(&msg).trim().to_string();
                    CommandStatus::Error {
                        headline: "Couldn't start command".into(),
                        detail,
                    }
                }
                Ok(spawned) => {
                    let output = spawned.output;
                    let (out_tx, out_rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        let mut buf = Vec::new();
                        let _ = output.take(16 * 1024).read_to_end(&mut buf);
                        let _ = out_tx.send(buf);
                    });
                    let child = spawned.child;
                    let (wait_tx, wait_rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = wait_tx.send(child.wait());
                    });
                    match wait_rx.recv_timeout(Duration::from_millis(2500)) {
                        Ok(Ok(0)) => CommandStatus::Ok("Command exited with code 0".into()),
                        Ok(Ok(code)) => {
                            drop(spawned.pty);
                            drop(spawned.job);
                            let bytes = out_rx.recv_timeout(Duration::from_millis(200)).unwrap_or_default();
                            let detail = kurrilo_render::held::first_error_line(&String::from_utf8_lossy(&bytes), 180);
                            CommandStatus::Error {
                                headline: format!("Command exited with code {code}"),
                                detail,
                            }
                        }
                        Ok(Err(e)) => CommandStatus::Error {
                            headline: "Command failed".into(),
                            detail: e.to_string(),
                        },
                        Err(_) => {
                            // Still running after 2.5 s: kill-on-close job ends the test child cleanly.
                            drop(spawned.pty);
                            drop(spawned.job);
                            CommandStatus::Ok("Command started cleanly".into())
                        }
                    }
                }
            };
            let _ = tx.send((seq, profile_key, status));
            // SAFETY: posting to a settings window that may already be closed only fails, which is harmless.
            let _ = unsafe { PostMessageW(Some(HWND(raw_hwnd as _)), WM_TEST_DONE, WPARAM(0), LPARAM(0)) };
        });
    }

    /// How many lines the page has, as wrapped.
    fn lines(&self) -> usize {
        layout::lines_with_status(
            &self.groups,
            self.layout().cols(),
            self.current_command_status().is_some(),
        )
        .len()
    }

    /// The font picker's fonts: the default, then the installed ones with what is typed in their names.
    fn fill_fonts(&mut self) {
        let Some(open) = &self.open else { return };
        let (g, r) = open.at;
        if !matches!(self.groups[g].rows[r].control, Control::Font(_)) {
            return;
        }
        let typed = open.field.text.to_lowercase();
        let ui = matches!(
            self.groups[g].rows[r].change,
            kurrilo_config::settings::Change::Key("tab-bar-font-family" | "activity-line-font-family")
        );
        let (default_label, skip_name, fonts) = if ui {
            (
                "Default (Segoe UI)",
                "Segoe UI",
                self.ui_fonts.get_or_insert_with(|| self.renderer.installed_fonts()),
            )
        } else {
            (
                DEFAULT_FONT,
                "JetBrains Mono",
                self.fonts.get_or_insert_with(|| self.renderer.fixed_width_fonts()),
            )
        };
        let shown = std::iter::once(default_label.to_string())
            .chain(
                fonts
                    .iter()
                    .filter(|f| !f.eq_ignore_ascii_case(skip_name) && f.to_lowercase().contains(&typed))
                    .cloned(),
            )
            .take(FONTS)
            .collect();
        self.groups[g].rows[r].control = Control::Font(shown);
    }

    /// The theme picker's themes: built-ins plus user `themes\` files narrowed by what is typed.
    fn fill_themes(&mut self) {
        let Some(open) = &mut self.open else { return };
        let (g, r) = open.at;
        if !matches!(self.groups[g].rows[r].control, Control::Theme(_)) {
            return;
        }
        let typed = open.field.text.trim().to_lowercase();
        let shown: Vec<_> = if typed.is_empty() {
            self.themes.clone()
        } else {
            self.themes
                .iter()
                .filter(|t| t.name.to_lowercase().contains(&typed))
                .cloned()
                .collect()
        };
        let len = shown.len();
        if len == 0 {
            open.lit = 0;
            open.list_scroll = 0;
        } else {
            open.lit = open.lit.min(len - 1);
            let max_s = len.saturating_sub(layout::MAX_THEME_ROWS);
            open.list_scroll = open.list_scroll.min(max_s);
        }
        self.groups[g].rows[r].control = Control::Theme(shown);
    }

    fn view(&self) -> View<'_> {
        View {
            chrome: self.chrome,
            nav: &self.nav,
            chosen: self.query.is_empty().then_some(self.page),
            query: &self.query,
            searching: self.searching,
            file: &self.heading.0,
            title: &self.heading.1,
            groups: &self.groups,
            scroll: self.scroll,
            nav_scroll: self.nav_scroll,
            focus: self.focus.filter(|_| self.keyboard),
            action_focused: self.action_focused && self.keyboard,
            open: self.open.as_ref().map(|o| Open {
                at: o.at,
                typed: &o.field.text,
                caret: o.field.caret,
                selection: o.field.selection().map(|r| (r.start, r.end)),
                field_scroll: o.field_scroll,
                remove_focused: o.remove_focused,
                lit: o.lit,
                list_scroll: o.list_scroll,
                saved_theme: o.saved_theme.as_deref(),
                default: o.default.as_deref(),
                builder: (*self.control(o.at) == Control::Parts).then(|| Builder {
                    parts: &self.line,
                    tray: &self.tray,
                    focus: self.chip.filter(|_| self.keyboard || self.typing.is_some()),
                    drag: self.drag,
                    typing: self.typing.as_deref(),
                }),
            }),
            confirm: self.confirm.as_ref().map(|c| DeleteConfirm {
                name: &c.name,
                file: &c.file_label,
                action: c.action,
                is_default: c.is_default,
                focused: c.focused,
            }),
            problem: self.problem.as_deref(),
            command_status: self.current_command_status(),
            can_test_command: self.can_test_command(),
            hovered: self.hovered,
        }
    }

    fn draw(&mut self) -> Result<()> {
        Ok(self.renderer.draw_settings(&self.view())?)
    }

    /// The open editor waits for a shortcut's keys.
    fn recording(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|o| matches!(self.control(o.at), Control::Shortcut(_)))
    }

    /// Returns whether the message was handled.
    pub fn handle(&mut self, config: &Config, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Result<bool> {
        let before = self.chrome;
        if let Some(handled) = win::buttons(self.hwnd, &mut self.chrome, msg, wparam)? {
            if self.chrome != before {
                self.draw()?;
            }
            return Ok(handled);
        }
        match msg {
            WM_SIZE => {
                let (width, height) = win::client_size(self.hwnd)?;
                if width == 0 || height == 0 {
                    return Ok(true);
                }
                // SAFETY: hwnd is this window.
                let dpi = unsafe { GetDpiForWindow(self.hwnd) };
                if dpi != self.dpi {
                    self.dpi = dpi;
                    self.renderer.set_dpi(dpi)?;
                }
                // SAFETY: as above.
                self.chrome.maximised = unsafe { IsZoomed(self.hwnd) }.as_bool();
                self.renderer.resize(width, height)?;
                self.refresh(config);
                self.ensure_caret_visible();
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                // SAFETY: paired BeginPaint/EndPaint on this window, which validates it.
                unsafe {
                    BeginPaint(self.hwnd, &mut ps);
                    let _ = EndPaint(self.hwnd, &ps);
                }
            }
            WM_MOUSEMOVE if self.grab.is_some() => {
                let y = win::point(lparam).1 - self.grab.unwrap();
                self.scroll = self.layout().scroll_to(self.lines(), y);
            }
            WM_LBUTTONUP if self.grab.is_some() => {
                self.grab = None;
                // SAFETY: plain call; it fails only when nothing has the capture.
                let _ = unsafe { ReleaseCapture() };
            }
            WM_MOUSEMOVE if self.theme_grab.is_some() => {
                let y = win::point(lparam).1 - self.theme_grab.unwrap();
                let dip = self.layout().dip;
                if let (Some(pop), Some(open)) = (self.popover(), &self.open)
                    && let Control::Theme(themes) = self.control(open.at)
                    && themes.len() > layout::MAX_THEME_ROWS
                {
                    let next = pop.theme_scroll_to(themes.len(), y, dip);
                    if let Some(open) = &mut self.open {
                        open.list_scroll = next;
                    }
                }
            }
            WM_LBUTTONUP if self.theme_grab.is_some() => {
                self.theme_grab = None;
                // SAFETY: plain call; it fails only when nothing has the capture.
                let _ = unsafe { ReleaseCapture() };
            }
            WM_MOUSEMOVE if self.field_drag => {
                let (x, y) = win::point(lparam);
                self.place_caret(x, y, true);
            }
            WM_LBUTTONUP if self.field_drag => {
                self.field_drag = false;
                // SAFETY: plain call; it fails only when nothing has the capture.
                let _ = unsafe { ReleaseCapture() };
            }
            WM_MOUSEMOVE if self.press.is_some() => {
                let (x, y) = win::point(lparam);
                let (from, down, grip) = self.press.unwrap();
                let far = 4.0 * self.layout().dip;
                if self.drag.is_some() || (x - down.0).abs() > far || (y - down.1).abs() > far {
                    self.drag = Some(Drag {
                        from,
                        at: (x - grip.0, y - grip.1),
                        to: self.popover().and_then(|p| p.built?.drop(x, y)),
                    });
                }
            }
            WM_LBUTTONUP => {
                // SAFETY: plain call; it fails only when nothing has the capture.
                let _ = unsafe { ReleaseCapture() };
                let (Some((from, ..)), drag) = (self.press.take(), self.drag.take()) else {
                    return Ok(false);
                };
                match drag {
                    Some(drag) => {
                        self.typing = None;
                        self.moved(config, from, drag.to);
                    }
                    None => self.chip_clicked(config, from),
                }
            }
            WM_CAPTURECHANGED => {
                (self.press, self.drag, self.grab, self.theme_grab, self.field_drag) = (None, None, None, None, false)
            }
            WM_SETCURSOR
                if (lparam.0 & 0xFFFF) as u32 == HTCLIENT && matches!(self.hovered, Some(Spot::Field | Spot::Logo)) =>
            {
                let cursor = if self.hovered == Some(Spot::Logo) {
                    IDC_HAND
                } else {
                    IDC_IBEAM
                };
                // SAFETY: system cursor.
                unsafe { SetCursor(Some(LoadCursorW(None, cursor)?)) };
                return Ok(true);
            }
            WM_MOUSEMOVE => {
                let (x, y) = win::point(lparam);
                let hovered = self.at(x, y);
                if hovered == self.hovered {
                    return Ok(true);
                }
                if self.hovered.is_none() {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: a valid TRACKMOUSEEVENT for this window.
                    unsafe { TrackMouseEvent(&mut track)? };
                }
                let cursor_kind = |s| match s {
                    Some(Spot::Field) => IDC_IBEAM,
                    Some(Spot::Logo) => IDC_HAND,
                    _ => IDC_ARROW,
                };
                if cursor_kind(self.hovered) != cursor_kind(hovered) {
                    // SAFETY: system cursors; set now because WM_SETCURSOR arrived before this move.
                    unsafe { SetCursor(Some(LoadCursorW(None, cursor_kind(hovered))?)) };
                }
                self.hovered = hovered;
                if let (Some(Spot::Item(i)), Some(open)) = (hovered, &mut self.open) {
                    open.lit = i;
                }
            }
            WM_TEST_DONE => {
                while let Ok((seq, key, status)) = self.test_rx.try_recv() {
                    if self.test_seqs.get(&key).copied() == Some(seq) {
                        self.command_statuses.insert(key, status);
                    }
                }
            }
            WM_MOUSELEAVE => self.hovered = None,
            WM_LBUTTONDOWN => {
                let (x, y) = win::point(lparam);
                let spot = self.at(x, y);
                if self.typing.is_some() && !matches!(spot, Some(Spot::Chip(p, i)) if Some((p, i)) == self.chip) {
                    self.typed_words(config, '\r');
                }
                let bar = self.layout().scrollbar(self.lines(), self.scroll);
                match spot {
                    Some(Spot::Thumb) => {
                        self.grab = bar.map(|(_, thumb)| y - thumb[1]);
                        // SAFETY: hwnd is this window; the capture keeps the drag's moves and its release here.
                        unsafe { SetCapture(self.hwnd) };
                    }
                    // A page toward the click.
                    Some(Spot::Track) => {
                        let [_, top, _, bottom] = self.layout().page();
                        let page = if bar.is_some_and(|(_, thumb)| y < thumb[1]) {
                            top - bottom
                        } else {
                            bottom - top
                        };
                        self.scroll = (self.scroll + page).clamp(0.0, self.most());
                    }
                    Some(Spot::ThemeThumb) => {
                        let dip = self.layout().dip;
                        if let (Some(pop), Some(open)) = (self.popover(), &self.open)
                            && let Control::Theme(themes) = self.control(open.at)
                            && let Some(thumb) = pop.theme_thumb(themes.len(), open.list_scroll, dip)
                        {
                            self.theme_grab = Some(y - thumb[1]);
                            // SAFETY: hwnd is this window; capture keeps drag moves/release here.
                            unsafe { SetCapture(self.hwnd) };
                        }
                    }
                    Some(Spot::ThemeTrack) => {
                        let dip = self.layout().dip;
                        if let (Some(pop), Some(open)) = (self.popover(), &self.open)
                            && let Control::Theme(themes) = self.control(open.at)
                            && let Some(thumb) = pop.theme_thumb(themes.len(), open.list_scroll, dip)
                        {
                            let max_scroll = themes.len().saturating_sub(layout::MAX_THEME_ROWS);
                            let next = if y < thumb[1] {
                                open.list_scroll.saturating_sub(layout::MAX_THEME_ROWS)
                            } else {
                                (open.list_scroll + layout::MAX_THEME_ROWS).min(max_scroll)
                            };
                            if let Some(open) = &mut self.open {
                                open.list_scroll = next;
                            }
                        }
                    }
                    Some(Spot::Chip(part, i)) => {
                        let Some(chip) = self.popover().and_then(|p| Some(p.built?.chips[part][i])) else {
                            return Ok(true);
                        };
                        self.keyboard = false;
                        self.press = Some(((part, i), (x, y), (x - chip[0], y - chip[1])));
                        // SAFETY: hwnd is this window; the capture keeps the drag's moves and its release here.
                        unsafe { SetCapture(self.hwnd) };
                    }
                    Some(Spot::Field) => {
                        // SAFETY: plain Win32 queries.
                        let (now, gap, shift) = unsafe {
                            (
                                GetMessageTime() as u32,
                                GetDoubleClickTime(),
                                GetKeyState(VK_SHIFT.0 as i32) < 0,
                            )
                        };
                        let (prev_t, (px, py), prev_n) = self.field_click;
                        let near = (x - px).abs() <= 4.0 && (y - py).abs() <= 4.0;
                        let clicks = if !shift && near && now.wrapping_sub(prev_t) <= gap {
                            prev_n % 3 + 1
                        } else {
                            1
                        };
                        self.field_click = (now, (x, y), clicks);
                        match clicks {
                            3 => {
                                if let Some(open) = &mut self.open {
                                    open.remove_focused = false;
                                    open.field.select_all();
                                }
                                self.ensure_caret_visible();
                            }
                            2 => {
                                if let Some(pos) = self.field_hit(x, y)
                                    && let Some(open) = &mut self.open
                                {
                                    open.remove_focused = false;
                                    open.field.select_word(pos);
                                }
                                self.ensure_caret_visible();
                            }
                            _ => {
                                self.place_caret(x, y, shift);
                                self.field_drag = true;
                                // SAFETY: hwnd is this window; capture keeps drag moves/release here.
                                unsafe { SetCapture(self.hwnd) };
                            }
                        }
                    }
                    spot => {
                        self.chip = None;
                        self.click(config, spot);
                    }
                }
            }
            WM_MOUSEWHEEL => {
                if self.confirm.is_some() {
                    return Ok(true);
                }
                let notches = f32::from((wparam.0 >> 16) as u16 as i16) / 120.0;
                let theme_len = self.open.as_ref().and_then(|o| match self.control(o.at) {
                    Control::Theme(t) if t.len() > layout::MAX_THEME_ROWS => Some(t.len()),
                    _ => None,
                });
                if let Some(len) = theme_len
                    && matches!(
                        self.hovered,
                        Some(
                            Spot::Field
                                | Spot::Item(_)
                                | Spot::Inside
                                | Spot::Remove
                                | Spot::ThemeThumb
                                | Spot::ThemeTrack
                        )
                    )
                    && let Some(open) = &mut self.open
                {
                    let max_scroll = len - layout::MAX_THEME_ROWS;
                    let delta = if notches > 0.0 { -1isize } else { 1isize };
                    open.list_scroll = (open.list_scroll as isize + delta).clamp(0, max_scroll as isize) as usize;
                } else if self.hovered == Some(Spot::Field)
                    && let Some(pop) = self.popover()
                    && pop.field_lines.len() > layout::MAX_FIELD_LINES
                    && let Some(open) = &mut self.open
                {
                    let max_scroll = pop.field_lines.len() - layout::MAX_FIELD_LINES;
                    let delta = if notches > 0.0 { -1isize } else { 1isize };
                    open.field_scroll = (open.field_scroll as isize + delta).clamp(0, max_scroll as isize) as usize;
                } else {
                    let mut pt = POINT {
                        x: i32::from(lparam.0 as u16 as i16),
                        y: i32::from((lparam.0 >> 16) as u16 as i16),
                    };
                    // SAFETY: valid window handle and mutable POINT.
                    let in_nav = unsafe { ScreenToClient(self.hwnd, &mut pt).as_bool() }
                        && (0.0..self.layout().nav).contains(&(pt.x as f32));
                    let delta = notches * NOTCH * self.dpi as f32 / 96.0;
                    if in_nav {
                        let most = self.most_nav();
                        self.nav_scroll = (self.nav_scroll - delta).clamp(0.0, most);
                    } else {
                        let most = self.most();
                        self.scroll = (self.scroll - delta).clamp(0.0, most);
                    }
                }
            }
            // Alt+F4 still closes the window; a held key's repeats aren't recorded.
            WM_KEYDOWN | WM_SYSKEYDOWN if self.recording() && !(msg == WM_SYSKEYDOWN && wparam.0 as u16 == VK_F4.0) => {
                if lparam.0 & 1 << 30 == 0 {
                    self.record(config, wparam.0 as u16);
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !self.key(config, VIRTUAL_KEY(wparam.0 as u16), msg == WM_SYSKEYDOWN) {
                    return Ok(false);
                }
            }
            WM_CHAR => self.typed(config, wparam.0 as u16),
            _ => return Ok(false),
        }
        self.draw()?;
        Ok(true)
    }

    /// What is under the mouse: the open delete modal first, then an open editor, then the page and sidebar.
    fn at(&self, x: f32, y: f32) -> Option<Spot> {
        let view = self.view();
        if let Some(modal) = self.renderer.settings_modal(&view) {
            return Some(modal.at(x, y));
        }
        let open = self.open.as_ref().zip(self.popover());
        if let Some((o, pop)) = open {
            let control = self.control(o.at);
            if let Control::Theme(themes) = control
                && let Some(spot) = pop.theme_scrollbar_at(x, y, themes.len(), o.list_scroll, self.layout().dip)
            {
                return Some(spot);
            }
            if let Some(spot) = pop.at(x, y, control) {
                return Some(spot);
            }
        }
        self.layout().at(x, y, &view)
    }

    /// A chip clicked without dragging: the tray's goes on the end of the line's right, a part's takes the keyboard,
    /// and a text item with it already is typed in.
    fn chip_clicked(&mut self, config: &Config, (part, i): (usize, usize)) {
        match part {
            3 => self.moved(config, (3, i), Some((2, self.line[2].len()))),
            _ if self.chip == Some((part, i)) => {
                if let Part::Text(words) = &self.line[part][i] {
                    self.typing = Some(words.clone());
                }
            }
            _ => self.chip = Some((part, i)),
        }
    }

    /// Moves a part's chip, or adds the tray's, to a part and place in it; or takes a part's off the line.
    fn moved(&mut self, config: &Config, (part, i): (usize, usize), to: Option<(usize, usize)>) {
        let mut line = self.line.clone();
        let item = match part {
            3 => self.tray[i].clone(),
            _ => line[part].remove(i),
        };
        match to {
            Some((to, place)) => {
                // Its own place is gone from a part it moves along.
                let place = if to == part && place > i { place - 1 } else { place };
                let place = place.min(line[to].len());
                line[to].insert(place, item.clone());
                self.chip = Some((to, place));
                self.set_line(config, line);
                // A new text item's words are typed straight away.
                if part == 3 && item == Part::Text(String::new()) {
                    self.typing = Some(String::new());
                }
            }
            None if part < 3 => {
                self.chip = (!line[part].is_empty()).then(|| (part, i.min(line[part].len() - 1)));
                self.set_line(config, line);
            }
            None => {}
        }
    }

    fn set_line(&mut self, config: &Config, line: [Vec<Part>; 3]) {
        self.line.clone_from(&line);
        self.write(config, Page::ActivityLine, |text| Ok(model::set_line(text, &line)));
    }

    /// A character for the text item being typed: a comma would end it, and Escape leaves it as it was.
    fn typed_words(&mut self, config: &Config, c: char) {
        let (Some(words), Some((part, i))) = (self.typing.as_mut(), self.chip) else {
            return;
        };
        match c {
            '\u{8}' => drop(words.pop()),
            '\r' | '\u{1b}' => {
                let typed = self.typing.take().unwrap();
                let mut line = self.line.clone();
                let words = match c {
                    '\r' => typed.trim().to_string(),
                    _ => match &line[part][i] {
                        Part::Text(words) => words.clone(),
                        _ => return,
                    },
                };
                if words.is_empty() {
                    line[part].remove(i);
                    self.chip = None;
                } else {
                    line[part][i] = Part::Text(words);
                }
                if line != self.line {
                    self.set_line(config, line);
                }
            }
            c if !c.is_control() && c != ',' && words.chars().count() < 100 => words.push(c),
            _ => {}
        }
    }

    fn control(&self, (g, r): (usize, usize)) -> &Control {
        &self.groups[g].rows[r].control
    }

    /// Releases mouse capture if a text-field or theme-scrollbar drag is active.
    fn end_field_drag(&mut self) {
        let had_field = std::mem::take(&mut self.field_drag);
        let had_theme = self.theme_grab.take().is_some();
        if had_field || had_theme {
            // SAFETY: plain call; it fails only when nothing has the capture.
            let _ = unsafe { ReleaseCapture() };
        }
    }

    fn close_open(&mut self) {
        self.open = None;
        self.end_field_drag();
    }

    fn choose(&mut self, page: Page) {
        self.page = page;
        (self.query, self.searching, self.scroll, self.focus, self.action_focused) =
            (String::new(), false, 0.0, None, false);
        (self.open, self.confirm, self.problem, self.chip, self.typing) = (None, None, None, None, None);
        self.end_field_drag();
    }

    /// Opens the delete/reset confirmation modal for the currently shown user profile.
    fn open_confirm(&mut self, config: &Config) {
        let Some(action) = self.profile_action else { return };
        let Page::Profile(Some(i), _) = self.page else { return };
        let Some(profile) = config.profiles.get(i) else { return };
        if profile.generated.is_some() {
            return;
        }
        if !self.keep(config) {
            return;
        }
        let file_label = profile
            .file
            .file_name()
            .map_or_else(String::new, |n| format!("profiles\\{}", n.to_string_lossy()));
        let is_default = config.default_profile.as_deref() == Some(&profile.name)
            && profile.overrides_generated.as_deref() != Some(profile.name.as_str());
        self.confirm = Some(DeleteState {
            name: profile.name.clone(),
            file_path: profile.file.clone(),
            file_label,
            action,
            restores_as: profile.overrides_generated.clone(),
            is_default,
            focused: DeleteButton::Cancel,
        });
    }

    /// Permanently deletes (or resets to WSL defaults) the profile in `self.confirm`.
    fn execute_delete(&mut self, config: &Config) {
        let Some(state) = self.confirm.take() else { return };
        let next_target = match state.action {
            ProfileAction::ResetWsl => state.restores_as.clone(),
            ProfileAction::Delete => {
                let idx = config.profiles.iter().position(|p| p.file == state.file_path);
                idx.and_then(|i| {
                    config
                        .profiles
                        .get(i + 1)
                        .or_else(|| i.checked_sub(1).and_then(|j| config.profiles.get(j)))
                        .map(|p| p.name.clone())
                })
            }
        };
        let mut prev_config: Option<String> = None;
        if state.is_default {
            let Some(text) = self.config_text.as_deref() else {
                self.problem = Some(format!(
                    "{} couldn't be read, so {} wasn't deleted",
                    self.config_path.display(),
                    state.name
                ));
                return;
            };
            let updated = edit::set(text, "default-profile", None);
            if updated != text {
                if let Err(e) = edit::write(&self.config_path, &updated) {
                    self.problem = Some(format!("{}: {e}", self.config_path.display()));
                    return;
                }
                prev_config = Some(text.to_string());
            }
        }
        match std::fs::remove_file(&state.file_path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                if let Some(prev) = prev_config
                    && edit::write(&self.config_path, &prev).is_err()
                {
                    self.wrote = true;
                }
                self.problem = Some(format!("{}: {e}", state.file_path.display()));
                return;
            }
        }
        // Prune undo entries for the deleted file, and any config undo that would restore a removed profile name.
        let name_removed = state.restores_as.as_deref() != Some(state.name.as_str());
        self.undo.retain(|(path, before, _)| {
            *path != state.file_path
                && !(name_removed
                    && *path == self.config_path
                    && edit::get(before, "default-profile").as_deref() == Some(state.name.as_str()))
        });
        self.action_focused = false;
        self.problem = None;
        self.after_delete = Some(next_target);
        self.wrote = true;
    }

    fn click(&mut self, config: &Config, spot: Option<Spot>) {
        self.keyboard = false;
        if self.confirm.is_some() {
            match spot {
                Some(Spot::ModalConfirm) => self.execute_delete(config),
                Some(Spot::ModalCancel | Spot::Scrim) => {
                    self.confirm = None;
                    self.action_focused = false;
                }
                _ => {}
            }
            return;
        }
        let inside = matches!(
            spot,
            Some(Spot::Field | Spot::Item(_) | Spot::Remove | Spot::Chip(..) | Spot::Inside)
        );
        // A click on the open value closes it, as one elsewhere does.
        let again = matches!((spot, &self.open), (Some(Spot::Value(g, r)), Some(o)) if o.at == (g, r));
        if !inside && !self.keep(config) {
            return;
        }
        self.searching = spot == Some(Spot::Search);
        self.action_focused = false;
        match spot {
            Some(Spot::Nav(i)) => match &self.nav[i] {
                Nav::Page { page, .. } => {
                    self.choose(*page);
                    self.refresh(config);
                    self.ensure_chosen_visible();
                }
                Nav::DeleteProfile { .. } => self.open_confirm(config),
                Nav::NewProfile => self.add_profile(config),
                Nav::Heading(_) => {}
            },
            Some(Spot::OpenFile) => self.open_file(config),
            Some(Spot::Logo) => {
                // Fixed repository URL compiled into the binary (never from config).
                // SAFETY: valid HWND and static UTF-16 literals for ShellExecuteW.
                unsafe {
                    ShellExecuteW(
                        Some(self.hwnd),
                        w!("open"),
                        w!("https://github.com/aggress/kurrilo"),
                        None,
                        None,
                        SW_SHOWNORMAL,
                    );
                }
            }
            Some(Spot::TestCommand) => self.test_command(config),
            Some(Spot::Value(g, r)) if !again => self.edit(config, (g, r)),
            Some(Spot::Item(i)) => {
                if let Some(open) = &self.open
                    && let Control::Theme(themes) = self.control(open.at)
                {
                    if themes.is_empty() {
                        let name = open.field.text.trim().to_string();
                        if !name.is_empty() {
                            let at = open.at;
                            self.change(config, at, Value::Text(name));
                            if self.problem.is_none() {
                                self.close_open();
                            }
                        }
                    } else {
                        self.item(config, open.list_scroll + i, true);
                    }
                } else {
                    self.item(config, i, true);
                }
            }
            Some(Spot::Remove) => {
                let at = self.open.as_ref().unwrap().at;
                self.change(config, at, Value::Reset);
                if self.problem.is_none() {
                    self.close_open();
                }
            }
            Some(
                Spot::Value(..)
                | Spot::Field
                | Spot::Inside
                | Spot::Chip(..)
                | Spot::Thumb
                | Spot::Track
                | Spot::ThemeThumb
                | Spot::ThemeTrack
                | Spot::ModalCancel
                | Spot::ModalConfirm
                | Spot::Scrim,
            ) => {}
            Some(Spot::Search) | None => self.focus = None,
        }
    }

    /// Opens the editor on the value at `at`.
    fn edit(&mut self, config: &Config, at: (usize, usize)) {
        let control = self.control(at);
        let typed = match control {
            Control::Text(value) => value.clone(),
            _ => String::new(),
        };
        let mut lit = layout::options(control).1;
        let mut list_scroll = 0;
        let mut saved_theme = None;
        if matches!(control, Control::Theme(_)) {
            let themes_dir = self
                .config_path
                .parent()
                .unwrap_or(std::path::Path::new(""))
                .join("themes");
            let read = crate::win::read_config_file;
            let list_dir = |p: &std::path::Path| {
                std::fs::read_dir(p).map(|entries| {
                    entries
                        .filter_map(|e| e.ok())
                        .filter(|e| {
                            e.path().symlink_metadata().is_ok_and(|m| {
                                m.is_file()
                                    && !m.file_type().is_symlink()
                                    && m.file_attributes()
                                        & windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN.0
                                        == 0
                            })
                        })
                        .map(|e| e.path())
                        .collect()
                })
            };
            self.themes = kurrilo_config::themes::list(&themes_dir, &read, &list_dir);
            let row = &self.groups[at.0].rows[at.1];
            let current = row
                .line
                .split_once('=')
                .map(|(_, v)| v.trim())
                .filter(|v| !v.is_empty() && (row.set || *v != kurrilo_config::themes::DEFAULT_THEME))
                .map(str::to_string);
            lit = match &current {
                Some(name) => self
                    .themes
                    .iter()
                    .position(|t| t.name.eq_ignore_ascii_case(name))
                    .unwrap_or(0),
                None => 0,
            };
            if lit >= layout::MAX_THEME_ROWS {
                list_scroll =
                    (lit + 1 - layout::MAX_THEME_ROWS).min(self.themes.len().saturating_sub(layout::MAX_THEME_ROWS));
            }
            saved_theme = current;
        }
        let mark = self.undo.len();
        (self.focus, self.problem, self.chip) = (Some(at), None, None);
        self.end_field_drag();
        self.field_click = (0, (0.0, 0.0), 0);
        self.open = Some(Opened {
            at,
            field: Field::new(&typed),
            field_scroll: 0,
            remove_focused: false,
            lit,
            list_scroll,
            saved_theme,
            default: None,
            mark,
        });
        self.refresh(config);
        self.ensure_caret_visible();
    }

    /// Byte offset in the open text field nearest `(x, y)`.
    fn field_hit(&self, x: f32, y: f32) -> Option<usize> {
        let pop = self.popover()?;
        let rect = pop.items.first().copied()?;
        let l = self.layout();
        let open = self.open.as_ref()?;
        let local_x = x - (rect[0] + l.field_pad);
        let pos = if matches!(self.groups[open.at.0].rows[open.at.1].control, Control::Text(_))
            && !pop.field_lines.is_empty()
        {
            let row = (((y - (rect[1] + l.field_pad)) / l.field_line).floor().max(0.0) as usize)
                .min(layout::MAX_FIELD_LINES - 1);
            let line = open.field_scroll + row;
            field::hit(&open.field.text, &pop.field_lines, line, local_x, |s| {
                self.renderer.measure_field(s)
            })
        } else {
            let whole = 0..open.field.text.len();
            field::hit(&open.field.text, std::slice::from_ref(&whole), 0, local_x, |s| {
                self.renderer.measure_field(s)
            })
        };
        Some(pos)
    }

    /// Places the text field's caret at the character boundary nearest `(x, y)`, extending selection when `extend`.
    fn place_caret(&mut self, x: f32, y: f32, extend: bool) {
        let Some(pos) = self.field_hit(x, y) else { return };
        let Some(open) = &mut self.open else { return };
        open.remove_focused = false;
        open.field.set_caret(pos, extend);
        self.ensure_caret_visible();
    }

    /// Keeps the caret's wrapped line inside the 5-line text field viewport.
    fn ensure_caret_visible(&mut self) {
        let Some(pop) = self.popover() else { return };
        let Some(open) = &mut self.open else { return };
        let total = pop.field_lines.len();
        if total <= layout::MAX_FIELD_LINES {
            open.field_scroll = 0;
            return;
        }
        let max_scroll = total - layout::MAX_FIELD_LINES;
        open.field_scroll = open.field_scroll.min(max_scroll);
        let (line, _) = field::caret_at(&open.field.text, &pop.field_lines, open.field.caret, |s| {
            self.renderer.measure_field(s)
        });
        if line < open.field_scroll {
            open.field_scroll = line;
        } else if line >= open.field_scroll + layout::MAX_FIELD_LINES {
            open.field_scroll = line + 1 - layout::MAX_FIELD_LINES;
        }
    }

    /// Closes the editor keeping its changes, writing what is typed in a field; whether it closed, which a field
    /// whose words can't be written doesn't.
    fn keep(&mut self, config: &Config) -> bool {
        let Some(open) = &self.open else { return true };
        let (at, typed) = (open.at, open.field.text.clone());
        if self.typing.is_some() {
            self.typed_words(config, '\r');
        }
        // Leaving a field as it was doesn't put an inherited value in the file.
        if let Control::Text(value) = self.control(at)
            && *value != typed
        {
            self.change(config, at, Value::Text(typed));
            if self.problem.is_some() {
                return false;
            }
        }
        (self.open, self.chip) = (None, None);
        self.end_field_drag();
        true
    }

    /// Closes the editor, undoing what it changed.
    fn put_back(&mut self) {
        let mark = self.open.take().map_or(self.undo.len(), |o| o.mark);
        self.end_field_drag();
        (self.problem, self.chip, self.typing) = (None, None, None);
        while self.undo.len() > mark && self.problem.is_none() {
            self.undo();
        }
    }

    /// An option or feature chosen: an option is written, and kept if `close`; a feature turned on or off.
    fn item(&mut self, config: &Config, i: usize, close: bool) {
        let Some(at) = self.open.as_ref().map(|o| o.at) else {
            return;
        };
        let value = match self.control(at) {
            Control::Toggle(_) => Value::Toggle(i == 0),
            Control::Choice(..) => Value::Choice(i),
            // The default removes the line.
            Control::Font(fonts) => match fonts.get(i) {
                Some(name) if i > 0 => Value::Text(name.clone()),
                Some(_) => Value::Text(String::new()),
                None => return,
            },
            Control::Theme(themes) => match themes.get(i) {
                Some(t) if !t.custom && t.name == kurrilo_config::themes::DEFAULT_THEME => Value::Text(String::new()),
                Some(t) => Value::Text(t.name.clone()),
                None => return,
            },
            Control::Features(features) => match features.get(i) {
                Some(&(name, _, on)) => Value::Feature(name, !on),
                None => return,
            },
            _ => return,
        };
        let feature = matches!(value, Value::Feature(..));
        self.change(config, at, value);
        if let Some(open) = &mut self.open {
            open.lit = i;
        }
        if close && !feature && self.problem.is_none() {
            self.close_open();
        }
    }

    /// Writes `value` for the row at `(g, r)` to its page's file, or shows why it can't be.
    fn change(&mut self, config: &Config, (g, r): (usize, usize), value: Value) {
        let change = self.groups[g].rows[r].change.clone();
        if change == model::Change::Key("command") {
            let key = match self.pages[g] {
                Page::Profile(Some(i), _) => config.profiles.get(i).map(|p| p.name.clone()),
                _ => None,
            };
            self.command_statuses.remove(&key);
            self.test_seq += 1;
        }
        self.write(config, self.pages[g], |text| model::apply(text, &change, &value));
    }

    /// Writes what `edit` makes of the file `page` writes, so it can be undone, or shows why it can't be.
    fn write(&mut self, config: &Config, page: Page, edit: impl FnOnce(&str) -> std::result::Result<String, String>) {
        let (file, text) = match page {
            Page::Profile(Some(i), _) => (config.profiles[i].file.clone(), self.profile_texts[i].clone()),
            _ => (self.config_path.clone(), self.config_text.clone()),
        };
        let Some(text) = text else {
            self.problem = Some(format!("{} couldn't be read, so it isn't changed here", file.display()));
            return;
        };
        self.problem = match edit(&text) {
            Ok(new) if new == text => None,
            Ok(new) => match edit::write(&file, &new) {
                Ok(()) => {
                    self.wrote = true;
                    self.undo.push((file, text, new));
                    None
                }
                Err(e) => Some(format!("{}: {e}", file.display())),
            },
            Err(problem) => Some(problem),
        };
    }

    /// Puts back what the last change replaced, unless its file has changed since.
    fn undo(&mut self) {
        let Some((file, before, after)) = self.undo.pop() else {
            return;
        };
        self.problem = match crate::win::read_config_file(&file) {
            Ok(now) if now == after => match edit::write(&file, &before) {
                Ok(()) => {
                    self.wrote = true;
                    None
                }
                Err(e) => Some(format!("{}: {e}", file.display())),
            },
            _ => Some(format!("{} has changed since, so it isn't undone", file.display())),
        };
    }

    /// A file in `profiles\` named for a new profile, which is then shown.
    fn add_profile(&mut self, config: &Config) {
        let folder = self.config_path.with_file_name("profiles");
        let name = (1..)
            .map(|n| match n {
                1 => "New profile".to_string(),
                n => format!("New profile {n}"),
            })
            .find(|name| !folder.join(name).exists() && config.profiles.iter().all(|p| p.name != *name))
            .unwrap();
        match edit::write(&folder.join(&name), &format!("name = {name}\n")) {
            Ok(()) => (self.new_profile, self.wrote) = (Some(name), true),
            Err(e) => self.warnings.push(format!("{}: {e}", folder.display())),
        }
    }

    /// Opens the page's file in Notepad, creating it if there is none: it has no extension for Windows to go by.
    fn open_file(&mut self, config: &Config) {
        let (path, text) = match self.page {
            Page::Profile(Some(i), _) => (config.profiles[i].file.clone(), self.profile_texts[i].clone()),
            _ => (self.config_path.clone(), self.config_text.clone()),
        };
        // A generated profile's file is made from its lines.
        let opened = match path.exists() {
            true => Ok(()),
            false => edit::write(&path, text.as_deref().unwrap_or("")),
        }
        .and_then(|()| {
            let notepad = crate::copy::system("notepad.exe")
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "notepad.exe not found"))?;
            std::process::Command::new(notepad).arg(&path).spawn().map(drop)
        });
        if let Err(e) = opened {
            self.warnings.push(format!("{}: {e}", path.display()));
        }
    }

    /// A key for the open shortcut: modifiers wait for the key, Escape puts back.
    fn record(&mut self, config: &Config, vk: u16) {
        if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].contains(&VIRTUAL_KEY(vk)) {
            return;
        }
        if VIRTUAL_KEY(vk) == VK_ESCAPE {
            return self.put_back();
        }
        let key = match (win::key_name(vk), win::typed(vk)) {
            (Some(name), _) => Key::Named(name),
            (None, Some(c)) => Key::Char(c),
            (None, None) => return,
        };
        let trigger = keybind::text(&Trigger { mods: win::mods(), key });
        let at = self.open.as_ref().unwrap().at;
        self.change(config, at, Value::Shortcut(trigger));
        if self.problem.is_none() {
            self.open = None;
        }
    }

    /// A key while the delete/reset confirmation modal is open; traps all input except Alt+F4.
    fn modal_key(&mut self, config: &Config, vk: VIRTUAL_KEY, alt: bool) -> bool {
        if alt && vk == VK_F4 {
            return false;
        }
        if alt {
            return true;
        }
        self.keyboard = true;
        match vk {
            VK_ESCAPE => {
                self.confirm = None;
                self.action_focused = self.profile_action.is_some();
            }
            VK_TAB | VK_LEFT | VK_RIGHT => {
                if let Some(c) = &mut self.confirm {
                    c.focused = match c.focused {
                        DeleteButton::Cancel => DeleteButton::Confirm,
                        DeleteButton::Confirm => DeleteButton::Cancel,
                    };
                }
            }
            VK_RETURN | VK_SPACE => {
                self.began = vk == VK_SPACE;
                match self.confirm.as_ref().map(|c| c.focused) {
                    Some(DeleteButton::Confirm) => self.execute_delete(config),
                    Some(DeleteButton::Cancel) | None => {
                        self.confirm = None;
                        self.action_focused = self.profile_action.is_some();
                    }
                }
            }
            _ => {}
        }
        true
    }

    /// A key, `alt` held for a system key; whether it was taken.
    fn key(&mut self, config: &Config, vk: VIRTUAL_KEY, alt: bool) -> bool {
        if self.confirm.is_some() {
            return self.modal_key(config, vk, alt);
        }
        if self.typing.is_some() {
            // The words go through WM_CHAR.
            return false;
        }
        let mods = win::mods();
        if vk == VK_Z && mods & keybind::CTRL != 0 && mods & keybind::ALT == 0 {
            self.undo();
            // Escape then puts back no further than this.
            if let Some(open) = &mut self.open {
                open.mark = open.mark.min(self.undo.len());
            }
            return true;
        }
        let Some(open) = &self.open else {
            return !alt && self.page_key(config, vk, mods & keybind::SHIFT != 0);
        };
        let (at, lit) = (open.at, open.lit);
        let control = self.control(at).clone();
        if control == Control::Parts {
            return self.chip_key(config, vk, alt);
        }
        if alt {
            return false;
        }
        let (up, down) = (vk == VK_UP, vk == VK_DOWN);
        // Exclude AltGr (CTRL+ALT on Windows) so international layouts can type characters like AltGr+A/C/X/V.
        let (ctrl, shift) = (
            mods & keybind::CTRL != 0 && mods & keybind::ALT == 0,
            mods & keybind::SHIFT != 0,
        );
        let remove_focused = open.remove_focused;
        let has_remove = open.default.is_some();
        match control {
            _ if vk == VK_ESCAPE => self.put_back(),
            Control::Text(_) | Control::Font(_) | Control::Theme(_) if vk == VK_TAB && has_remove => {
                self.open.as_mut().unwrap().remove_focused = !remove_focused;
            }
            Control::Text(_) | Control::Font(_) | Control::Theme(_)
                if remove_focused && matches!(vk, VK_RETURN | VK_SPACE) =>
            {
                self.began = vk == VK_SPACE;
                self.change(config, at, Value::Reset);
                if self.problem.is_none() {
                    self.close_open();
                }
            }
            // A name the list doesn't show, such as a font that doesn't say it is fixed-width, is written as typed.
            Control::Font(fonts) if vk == VK_RETURN && fonts.len() == 1 && !open.field.text.trim().is_empty() => {
                let name = open.field.text.trim().to_string();
                self.change(config, at, Value::Text(name));
                if self.problem.is_none() {
                    self.close_open();
                }
            }
            Control::Theme(themes) if vk == VK_RETURN && themes.is_empty() && !open.field.text.trim().is_empty() => {
                let name = open.field.text.trim().to_string();
                self.change(config, at, Value::Text(name));
                if self.problem.is_none() {
                    self.close_open();
                }
            }
            Control::Font(_) | Control::Theme(_) if vk == VK_RETURN => self.item(config, lit, true),
            _ if vk == VK_RETURN => drop(self.keep(config)),
            Control::Text(_) | Control::Font(_) | Control::Theme(_)
                if matches!(vk, VK_LEFT | VK_RIGHT | VK_HOME | VK_END) =>
            {
                let open = self.open.as_mut().unwrap();
                open.remove_focused = false;
                match vk {
                    VK_LEFT => open.field.left(ctrl, shift),
                    VK_RIGHT => open.field.right(ctrl, shift),
                    VK_HOME => open.field.home(shift),
                    VK_END => open.field.end(shift),
                    _ => {}
                }
                self.ensure_caret_visible();
            }
            Control::Text(_) | Control::Font(_) | Control::Theme(_) if vk == VK_A && ctrl => {
                let open = self.open.as_mut().unwrap();
                open.remove_focused = false;
                open.field.select_all();
                self.ensure_caret_visible();
            }
            Control::Text(_) | Control::Font(_) | Control::Theme(_) if vk == VK_C && ctrl => {
                if let Some(selected) = self.open.as_ref().and_then(|o| o.field.selected_text()) {
                    win::set_clipboard(self.hwnd, selected);
                }
            }
            Control::Text(_) | Control::Font(_) | Control::Theme(_) if vk == VK_X && ctrl => {
                if let Some(selected) = self.open.as_ref().and_then(|o| o.field.selected_text()) {
                    win::set_clipboard(self.hwnd, selected);
                    let open = self.open.as_mut().unwrap();
                    open.remove_focused = false;
                    open.field.delete_selection();
                    open.lit = 0;
                    open.list_scroll = 0;
                    self.problem = None;
                    self.fill_fonts();
                    self.fill_themes();
                    self.ensure_caret_visible();
                }
            }
            Control::Text(_) | Control::Font(_) | Control::Theme(_) if vk == VK_DELETE || (vk == VK_BACK && ctrl) => {
                let open = self.open.as_mut().unwrap();
                open.remove_focused = false;
                if vk == VK_DELETE {
                    open.field.delete();
                } else {
                    open.field.backspace_word();
                }
                open.lit = 0;
                open.list_scroll = 0;
                self.problem = None;
                self.fill_fonts();
                self.fill_themes();
                self.ensure_caret_visible();
            }
            Control::Text(_) | Control::Font(_) | Control::Theme(_) if vk == VK_V && ctrl => {
                if let Some(raw) = win::clipboard_text(self.hwnd) {
                    let line: String = raw
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .chars()
                        .filter(|c| !c.is_control())
                        .collect();
                    if !line.is_empty() {
                        let open = self.open.as_mut().unwrap();
                        open.remove_focused = false;
                        open.field.insert(&line);
                        open.lit = 0;
                        open.list_scroll = 0;
                        self.problem = None;
                        self.fill_fonts();
                        self.fill_themes();
                        self.ensure_caret_visible();
                    }
                }
            }
            Control::Font(fonts) if up || down => {
                let last = fonts.len().saturating_sub(1);
                let open = self.open.as_mut().unwrap();
                open.remove_focused = false;
                open.lit = if up { lit.saturating_sub(1) } else { (lit + 1).min(last) };
            }
            Control::Theme(themes) if up || down => {
                let len = themes.len();
                if len > 0 {
                    let next = if up {
                        lit.saturating_sub(1)
                    } else {
                        (lit + 1).min(len - 1)
                    };
                    let open = self.open.as_mut().unwrap();
                    open.remove_focused = false;
                    open.lit = next;
                    if next < open.list_scroll {
                        open.list_scroll = next;
                    } else if next >= open.list_scroll + layout::MAX_THEME_ROWS {
                        open.list_scroll = next + 1 - layout::MAX_THEME_ROWS;
                    }
                    self.item(config, next, false);
                }
            }
            // Its words go through WM_CHAR.
            Control::Font(_) | Control::Theme(_) => return false,
            Control::Text(_) if up || down => {
                let pop = self.popover();
                let multi = pop.as_ref().is_some_and(|p| p.field_lines.len() > 1);
                if multi {
                    let lines = pop.unwrap().field_lines;
                    let open = self.open.as_mut().unwrap();
                    open.remove_focused = false;
                    open.field.move_line(&lines, if up { -1 } else { 1 }, shift, |s| {
                        self.renderer.measure_field(s)
                    });
                    self.ensure_caret_visible();
                } else if !shift && !ctrl {
                    let open = self.open.as_mut().unwrap();
                    let typed = open.field.text.trim();
                    let Some(n) = typed.parse::<f64>().ok().filter(|n| n.is_finite()) else {
                        return true;
                    };
                    // As many decimals as were typed, so 1.2 steps to 0.2, not 0.19999999999999996.
                    let decimals = typed.split_once('.').map_or(0, |(_, d)| d.len());
                    open.remove_focused = false;
                    open.field = Field::new(&format!("{:.*}", decimals, if up { n + 1.0 } else { n - 1.0 }));
                    let typed = open.field.text.clone();
                    self.change(config, at, Value::Text(typed));
                }
            }
            // Its words go through WM_CHAR.
            Control::Text(_) => return false,
            Control::Toggle(_) | Control::Choice(..) if up || down => {
                let last = layout::options(&control).0.len().saturating_sub(1);
                self.item(
                    config,
                    if up { lit.saturating_sub(1) } else { (lit + 1).min(last) },
                    false,
                );
            }
            Control::Features(features) if up || down => {
                let last = features.len().saturating_sub(1);
                self.open.as_mut().unwrap().lit = if up { lit.saturating_sub(1) } else { (lit + 1).min(last) };
            }
            Control::Features(_) if vk == VK_SPACE => self.item(config, lit, false),
            _ => {}
        }
        true
    }

    /// A key on the page, with no editor open; whether it was taken.
    fn page_key(&mut self, config: &Config, vk: VIRTUAL_KEY, shift: bool) -> bool {
        if self.searching && !matches!(vk, VK_DOWN | VK_TAB | VK_ESCAPE | VK_RETURN) {
            // Typing goes through WM_CHAR.
            return false;
        }
        self.keyboard = true;
        let focused = self.focus.map(|at| (at, self.control(at)));
        match vk {
            VK_TAB => self.tab_page(!shift),
            VK_DOWN => {
                self.action_focused = false;
                self.step(true);
            }
            VK_UP => {
                self.action_focused = false;
                self.step(false);
            }
            VK_RETURN | VK_SPACE if self.action_focused => {
                self.began = vk == VK_SPACE;
                self.open_confirm(config);
            }
            VK_RETURN if self.focus.is_none() => self.step(true),
            // Space would be typed into a field.
            VK_RETURN | VK_SPACE if focused.is_some_and(|(_, c)| vk == VK_RETURN || !matches!(c, Control::Text(_))) => {
                self.began = vk == VK_SPACE;
                self.edit(config, self.focus.unwrap());
            }
            VK_DELETE | VK_BACK => match self.focus.filter(|&(g, r)| self.groups[g].rows[r].set) {
                Some(at) => self.change(config, at, Value::Reset),
                None => return false,
            },
            VK_ESCAPE if !self.query.is_empty() => {
                (self.query, self.searching, self.scroll, self.focus, self.action_focused) =
                    (String::new(), false, 0.0, None, false);
                self.refresh(config);
            }
            VK_ESCAPE => (self.focus, self.action_focused) = (None, false),
            _ => return false,
        }
        true
    }

    /// `Tab` / `Shift+Tab` on the page: cycles config rows, placing the sidebar profile action at the end.
    fn tab_page(&mut self, forward: bool) {
        if self.profile_action.is_none() {
            self.action_focused = false;
            self.step(forward);
            return;
        }
        let keys: Vec<(usize, usize)> = layout::lines(&self.groups, self.layout().cols())
            .into_iter()
            .filter_map(|line| match line {
                Line::Key(g, r) => Some((g, r)),
                _ => None,
            })
            .collect();
        let focus_action = |s: &mut Self| {
            s.searching = false;
            s.focus = None;
            s.action_focused = true;
            s.ensure_action_visible();
        };
        if self.action_focused {
            self.action_focused = false;
            self.focus = None;
            self.step(forward);
        } else if forward {
            if self.focus.is_some() && self.focus == keys.last().copied() || keys.is_empty() {
                focus_action(self);
            } else {
                self.step(true);
            }
        } else if self.focus.is_none() || self.focus == keys.first().copied() {
            focus_action(self);
        } else {
            self.step(false);
        }
    }

    /// A key in the line's builder: arrows move along the chips, Alt with them moves the chip; whether it was taken.
    fn chip_key(&mut self, config: &Config, vk: VIRTUAL_KEY, alt: bool) -> bool {
        self.keyboard = true;
        let all: Vec<(usize, usize)> = (0..4).flat_map(|p| (0..self.chips(p)).map(move |i| (p, i))).collect();
        if vk == VK_ESCAPE && !alt {
            self.put_back();
            return true;
        }
        if vk == VK_RETURN && !alt {
            self.keep(config);
            return true;
        }
        let Some((part, i)) = self.chip else {
            if alt || !matches!(vk, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_TAB) {
                return false;
            }
            self.chip = all.first().copied();
            return true;
        };
        let at = all.iter().position(|&c| c == (part, i)).unwrap_or(0);
        let back = vk == VK_UP || vk == VK_LEFT || vk == VK_TAB && win::mods() & keybind::SHIFT != 0;
        match vk {
            // Along the line, from part to part.
            VK_LEFT | VK_RIGHT if alt && part < 3 => {
                let last = self.line[part].len() - 1;
                let to = match vk {
                    VK_LEFT if i > 0 => Some((part, i - 1)),
                    VK_LEFT if part > 0 => Some((part - 1, self.line[part - 1].len())),
                    VK_RIGHT if i < last => Some((part, i + 2)),
                    VK_RIGHT if part < 2 => Some((part + 1, 0)),
                    _ => None,
                };
                if to.is_some() {
                    self.moved(config, (part, i), to);
                }
            }
            _ if alt => return false,
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_TAB if back => self.chip = Some(all[at.saturating_sub(1)]),
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_TAB => self.chip = Some(all[(at + 1).min(all.len() - 1)]),
            VK_DELETE | VK_BACK if part < 3 => self.moved(config, (part, i), None),
            VK_SPACE => {
                self.chip_clicked(config, (part, i));
                self.began = self.typing.is_some();
            }
            _ => return false,
        }
        true
    }

    /// Moves the focus to the next or previous line's value, scrolling it into view.
    fn step(&mut self, down: bool) {
        self.searching = false;
        let keys: Vec<(usize, (usize, usize))> = layout::lines_with_status(
            &self.groups,
            self.layout().cols(),
            self.current_command_status().is_some(),
        )
        .into_iter()
        .enumerate()
        .filter_map(|(i, line)| match line {
            Line::Key(g, r) => Some((i, (g, r))),
            _ => None,
        })
        .collect();
        let Some(&last) = keys.last() else { return };
        let now = self.focus.and_then(|f| keys.iter().position(|k| k.1 == f));
        let (i, at) = match (now, down) {
            (None, true) => keys[0],
            (None, false) => last,
            (Some(n), true) => keys[(n + 1).min(keys.len() - 1)],
            (Some(n), false) => keys[n.saturating_sub(1)],
        };
        self.focus = Some(at);
        let l = self.layout();
        let wraps = layout::row_wraps(&self.groups[at.0].rows[at.1], l.cols())
            .1
            .len()
            .max(1);
        let top = l.line(i, self.scroll)[1];
        let bottom = l.line(i + wraps - 1, self.scroll)[3];
        let [_, page_top, _, page_bottom] = l.page();
        // Its comment comes into view with it.
        if top - l.line < page_top {
            self.scroll -= page_top - top + l.line;
        } else if bottom > page_bottom {
            self.scroll += bottom - page_bottom + l.pad_y;
        }
        self.scroll = self.scroll.clamp(0.0, self.most());
    }

    /// A character for the open field, the text item being typed or the search. One with none of them open starts a
    /// search.
    fn typed(&mut self, config: &Config, unit: u16) {
        if (0xD800..0xDC00).contains(&unit) {
            self.high_surrogate = Some(unit);
            return;
        }
        let units = self.high_surrogate.take().into_iter().chain([unit]);
        let Some(Ok(c)) = char::decode_utf16(units).next() else {
            return;
        };
        if std::mem::take(&mut self.began) && c == ' ' {
            return;
        }
        if self.confirm.is_some() {
            return;
        }
        if self.typing.is_some() {
            return self.typed_words(config, c);
        }
        if let Some(open) = &self.open {
            // Enter, Escape, arrows, Home/End, Delete, Ctrl+Backspace and Ctrl+V come as keys.
            if matches!(
                self.control(open.at),
                Control::Text(_) | Control::Font(_) | Control::Theme(_)
            ) {
                let open = self.open.as_mut().unwrap();
                match c {
                    '\u{8}' => {
                        if open.remove_focused {
                            return;
                        }
                        open.field.backspace();
                    }
                    // Ctrl+Backspace sends 0x7F as WM_CHAR; handled in key().
                    '\u{7f}' => return,
                    c if !c.is_control() => {
                        if open.remove_focused && c == ' ' {
                            return;
                        }
                        open.remove_focused = false;
                        open.field.insert(&c.to_string());
                    }
                    _ => return,
                }
                open.lit = 0;
                open.list_scroll = 0;
                self.problem = None;
                self.fill_fonts();
                self.fill_themes();
                self.ensure_caret_visible();
            }
            return;
        }
        if (self.focus.is_some() || self.action_focused) && !self.searching {
            return;
        }
        let before = self.query.clone();
        match c {
            '\u{8}' => drop(self.query.pop()),
            c if !c.is_control() => {
                self.query.push(c);
                self.searching = true;
            }
            _ => {}
        }
        if self.query != before {
            (self.scroll, self.focus) = (0.0, None);
            self.refresh(config);
        }
    }
}
