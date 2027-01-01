//! The window and its message loop. Frames from the terminal thread are drawn by kurrilo-render when the swap chain
//! can take one.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::io::{Read, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::OwnedHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use kurrilo_config::keybind::{self, ALT, Action, CTRL, Command, KEYS, Key, SHIFT, SUPER};
use kurrilo_config::{Config, Profile};
use kurrilo_render::activity::{self, Front, Item, Line, State};
use kurrilo_render::chrome::{Button, Chrome, Part, Titlebar};
use kurrilo_render::find::{self, Bar};
use kurrilo_render::held;
use kurrilo_render::keys;
use kurrilo_render::marks;
use kurrilo_render::menu;
use kurrilo_render::palette::View;
use kurrilo_render::split::{self, Rect, Tree};
use kurrilo_render::tabs::{self, Spot};
use kurrilo_render::{PaneView, Renderer, Scene};

use crate::control::{Request, Server, WM_CONTROL, What};
use crate::copy::{self, Copy, WM_COPY};
use crate::quick::{self, WM_TRAY};
use crate::settings::Settings;
use kurrilo_render::confirm;
use kurrilo_render::copy::{self as place, Place};
use kurrilo_render::drag::{self, Shell};
use kurrilo_render::field;
use kurrilo_render::paste;
use kurrilo_vt::{
    Block, Doing, Event, Find, Finished, Frame, KeyAction, KeyPress, MouseAction, MouseButton, MouseInput, Need,
    Notice, Progress, ScrollViewport, Status,
};
use windows::Win32::Foundation::{
    COLORREF, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, GlobalFree, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT,
    WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT, ScreenToClient};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, GetDriveTypeW,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_UNICODETEXT, OleInitialize, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::Ime::{
    CFS_POINT, COMPOSITIONFORM, ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetKeyState, MAPVK_VK_TO_CHAR, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, ReleaseCapture, SetCapture,
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_A, VK_BACK, VK_C, VK_CAPITAL,
    VK_CONTROL, VK_DECIMAL, VK_DELETE, VK_DOWN, VK_E, VK_END, VK_ESCAPE, VK_F4, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN,
    VK_MENU, VK_NUMLOCK, VK_NUMPAD0, VK_NUMPAD9, VK_PACKET, VK_PROCESSKEY, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP, VK_V, VK_X,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FLASHW_TIMERNOFG, FLASHW_TRAY,
    FLASHWINFO, FlashWindowEx, GetCaretBlinkTime, GetClientRect, GetMessageTime, GetSystemMetrics, GetWindowRect,
    HICON, HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_TOPMOST,
    IDC_ARROW, IDC_IBEAM, IDC_SIZENS, IDC_SIZEWE, IDYES, IMAGE_ICON, IsZoomed, KillTimer, LR_SHARED, LoadCursorW,
    LoadImageW, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO, MSG, MWMO_INPUTAVAILABLE, MessageBoxW,
    MsgWaitForMultipleObjectsEx, NCCALCSIZE_PARAMS, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage,
    QS_ALLINPUT, RegisterClassW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SM_CXDOUBLECLK, SM_CXDRAG, SM_CXICON,
    SM_CXPADDEDBORDER, SM_CYDRAG, SM_CYSIZEFRAME, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_SHOWDEFAULT,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SYSTEM_METRICS_INDEX,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, SetWindowTextW,
    ShowWindow, SystemParametersInfoW, TranslateMessage, WA_INACTIVE, WINDOW_EX_STYLE, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_CONTEXTMENU, WM_DEADCHAR, WM_DESTROY, WM_DPICHANGED, WM_ENTERSIZEMOVE,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_HOTKEY, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE,
    WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
    WM_NCRBUTTONDOWN, WM_NCRBUTTONUP, WM_PAINT, WM_PASTE, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE,
    WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSW,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

pub(crate) type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// A pane's command that wouldn't start: told, not fatal, as the profile's command is the user's to fix.
#[derive(Debug)]
struct Unstarted(String);

impl std::fmt::Display for Unstarted {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for Unstarted {}

/// First non-blank plain-text line from a rendered terminal frame, bounded to 180 characters.
fn first_frame_line(frame: &Frame) -> String {
    frame
        .lines
        .iter()
        .map(|r| {
            r.iter()
                .map(|c| if c.text.is_empty() { " " } else { c.text.as_str() })
                .collect::<String>()
        })
        .map(|s| kurrilo_vt::plain(s.trim(), 180))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// Ends kurrilo on `e`, unless it is a command that wouldn't start, which it shows.
fn failed(hwnd: HWND, e: &(dyn Error + 'static)) {
    match e.downcast_ref::<Unstarted>() {
        Some(Unstarted(text)) => {
            let text: String = text.chars().filter(|&c| kurrilo_vt::shown(c)).take(500).collect();
            // SAFETY: a modal message box owned by this window, with valid strings.
            unsafe { MessageBoxW(Some(hwnd), &HSTRING::from(text), w!("kurrilo"), MB_ICONWARNING | MB_OK) };
        }
        None => fatal(&e.to_string()),
    }
}

const WM_FRAME: u32 = WM_APP;
/// Something in the config's folder changed.
const WM_CONFIG: u32 = WM_APP + 1;
/// `App::warnings` has warnings to show.
const WM_WARN: u32 = WM_APP + 2;
/// A pane's shell has ended.
const WM_EXITED: u32 = WM_APP + 3;
/// Asks before closing the tab running copy wparam, outside the APP borrow.
const WM_ASK: u32 = WM_APP + 5;
/// Ends the quick terminal's resident, outside the APP borrow.
const WM_QUIT_QUICK: u32 = WM_APP + 8;
/// Drag the focused pane's selection out.
const WM_DRAG_OUT: u32 = WM_APP + 9;
/// A background herdr folder lookup for a drop has finished. wparam is its id.
const WM_DROP_PLAN: u32 = WM_APP + 11;
/// Enter and clicks on Copy wait this long after the drop box opens, so typing can't confirm it.
const CONFIRM_WAIT: Duration = Duration::from_millis(500);
/// From WinUser.h; the windows crate has it only in its Controls feature.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The cursor blinks on timer 1.
const RELOAD_TIMER: usize = 2;
/// Moves "Copied to clipboard" on; 1 is the caret's and 3 the quick terminal's slide.
const COPIED_TIMER: usize = 4;
/// Debounces hiding the `when-needed` activity line so rapid OSC 7501 cycling can't cause resize storms.
const ACTIVITY_HIDE_TIMER: usize = 5;
const ACTIVITY_HIDE_DELAY_MS: u32 = 500;
/// Auto-clears the activity-line confirmation of a successful file copy after 5 s.
const COPY_DONE_TIMER: usize = 6;
const COPY_DONE_MS: u32 = 5000;
const COPY_FAILED_MS: u32 = 10_000;
/// Cap on rows shown in the activity line's "+N more" menu before an "and M more" note.
const MORE_MENU_CAP: usize = 16;
/// How long "Copied to clipboard" shows, and how long it fades in and out, as on the mock.
const COPIED: (Duration, Duration) = (Duration::from_secs(2), Duration::from_millis(150));
/// The window's edge, #54565C, as 0x00BBGGRR.
const EDGE: COLORREF = COLORREF(0x5C_56_54);

/// Set once the window is gone, so the background threads' expected errors don't raise a fatal box.
static CLOSING: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_closing() -> bool {
    CLOSING.load(Ordering::Relaxed)
}
/// How many tabs there are, for hit-testing outside App.
static TABS: AtomicUsize = AtomicUsize::new(1);
/// This is the quick terminal's resident: no caption to drag, and closing hides.
static QUICK: AtomicBool = AtomicBool::new(false);

/// The quick terminal's state.
pub(crate) struct Quick {
    /// Shown, or on its way in.
    shown: bool,
    /// When the slide started, and where it runs from and to.
    slide: Option<(Instant, [i32; 4], [i32; 4])>,
    /// When autohide last hid it: the tray click that took the focus away then mustn't show it again.
    autohid: Option<Instant>,
    /// When its shell started, and whether that shell has ended: one that ends within a second gets its successor on
    /// the next show, not at once, so a command that can't start doesn't spin.
    spawned: Instant,
    ended: bool,
}

thread_local! {
    pub(crate) static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// The ˅ menu's rows after the profiles.
const EXTRAS: [(&str, Action); 2] = [
    ("Settings", Action::OpenConfig),
    ("Keyboard shortcuts", Action::ToggleKeybinds),
];

/// The open command palette: what has been typed, the commands it matches, and the chosen one.
/// An entry waiting for attention on the activity line: a tab, a named OSC 7501 record, or a copy-done notice.
struct Waiting {
    tab: usize,
    spot: activity::Spot,
    actionable: bool,
    name: String,
    state: State,
    says: String,
    order: u64,
}

/// Ephemeral confirmation (or failure notice) on the activity line for a file copy.
struct CopyDone {
    tab: usize,
    name: String,
    says: String,
    failed: bool,
    order: u64,
}

/// Fixed kurrilo phrase for an OSC 7501 `Doing` state (never untrusted `record.message`).
fn doing_says(doing: Option<Doing>) -> &'static str {
    match doing {
        Some(Doing::Blocked(Need::Permission)) => "needs your permission",
        Some(Doing::Blocked(Need::Question)) => "asks a question",
        Some(Doing::Blocked(Need::SignIn)) => "needs you to sign in",
        Some(Doing::Blocked(_)) => "needs you",
        Some(Doing::Error) => "failed",
        Some(Doing::Done) => "finished",
        _ => "needs you",
    }
}

/// A row of a command's menu, or of the activity line's "+N more".
#[derive(Clone, Copy)]
enum Choice {
    Block(Block),
    /// Find in Output: the find bar on this command only.
    FindIn,
    Copy,
    Paste,
    Tab(usize),
    /// A named OSC 7501 entry: `(tab, pane_id, seq)`.
    Record(usize, usize, u64),
    /// Dismisses the ephemeral file-copy success confirmation.
    CopyDone,
    /// Tab right-click context menu actions.
    RenameTab(usize),
    DuplicateTab(usize),
    CloseTab(usize),
    /// A row that only says something: a key's name or overflow count.
    Note,
}

/// A command's menu, or the tabs behind the activity line's "+N more" or its keys, open while
/// `menu` is.
struct Opened {
    /// Its pane's and its mark's ids: a mark's is unique only in its pane.
    pane: usize,
    id: u64,
    items: Vec<(Choice, String)>,
    shortcuts: Vec<(usize, String)>,
    layout: menu::Layout,
    /// The faint bar down the command's left edge.
    bar: Option<Rect>,
}

/// A tab's name being typed: Enter keeps it, Esc cancels, empty gives back the shell's title.
struct Naming {
    tab: usize,
    text: String,
    /// All of it selected, as it starts: typing replaces it.
    fresh: bool,
}

struct Palette {
    query: String,
    commands: Vec<Command>,
    selected: usize,
}

/// The open shortcuts panel: what has been typed, the rows it matches, how far they are scrolled, and the part
/// under the mouse.
struct Keys {
    query: String,
    rows: Vec<keybind::Shortcut>,
    scroll: f32,
    hovered: Option<keys::Spot>,
}

/// The open search bar: what has been typed, and whether typing goes to it rather than the terminal.
struct Search {
    query: String,
    focused: bool,
    /// Limited to one command: Find in Output's chip shows.
    within: bool,
}

/// The most characters the find bar's field keeps, typed or pasted.
const FIELD: usize = 1000;

/// Local temporary PNG created for a clipboard image paste. Removes the file on drop unless disarmed via
/// [`TempPaste::keep`] (for local/WSL pastes where the shell reads the local path directly).
struct TempPaste(Option<PathBuf>);

impl TempPaste {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempPaste {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(&path);
            if let Some(dir) = path.parent() {
                let _ = std::fs::remove_dir(dir);
            }
        }
    }
}

/// The open drop box: the pane dropped on and what was taken at the drop.
struct Confirm {
    pane: usize,
    sftp: PathBuf,
    host: String,
    /// As sftp gets it, ending in `/` (or `.` for home).
    folder: String,
    files: Vec<copy::File>,
    /// Each file's name and size, as shown.
    rows: Vec<(String, String)>,
    /// Editable destination folder field.
    field: field::Field,
    editing: bool,
    drag: bool,
    over_field: bool,
    click: (u32, (f32, f32), u8),
    error: Option<String>,
    /// Where the destination folder came from.
    source: confirm::Source,
    /// Present for a clipboard image paste: pastes the uploaded remote path on success and deletes the temp PNG.
    temp_paste: Option<TempPaste>,
    opened: Instant,
}

/// Completed background `herdr` folder lookup for a file drop.
struct DropPlan {
    pane: usize,
    sftp: PathBuf,
    host: String,
    fallback_folder: String,
    fallback_home: bool,
    files: Vec<copy::File>,
    lookup: crate::herdr::Lookup,
    temp_paste: Option<TempPaste>,
}

/// An in-flight `herdr` folder lookup for a file drop. Dropping it kills the worker's `ssh.exe` job.
struct PendingDrop {
    id: usize,
    pane: usize,
    stop: Arc<(AtomicBool, Mutex<Option<OwnedHandle>>)>,
    result: Arc<Mutex<Option<DropPlan>>>,
}

impl Drop for PendingDrop {
    fn drop(&mut self) {
        let mut job = self.stop.1.lock().unwrap_or_else(PoisonError::into_inner);
        self.stop.0.store(true, Ordering::Release);
        job.take();
    }
}

/// What `App::plan` decided to do with dropped files.
enum DropAction {
    Type(String, Option<TempPaste>),
    Confirm(Confirm),
    Lookup {
        pane: usize,
        sftp: PathBuf,
        host: String,
        fallback_folder: String,
        fallback_home: bool,
        files: Vec<copy::File>,
        screen: Vec<Vec<String>>,
        cell: Option<(u32, u32)>,
        temp_paste: Option<TempPaste>,
    },
}

/// The open paste warning box: the pane that asked to paste, the text, its preview, and the focused button.
struct PasteConfirm {
    pane: usize,
    text: String,
    preview: paste::Preview,
    focused: paste::Part,
}

pub(crate) struct App {
    hwnd: HWND,
    renderer: Renderer,
    composition: bool,
    dpi: u32,
    /// A frame or blink phase not yet drawn, and whether the swap chain can take one.
    dirty: bool,
    ready: bool,
    /// A border is being dragged: Windows runs its own message loop, so frames are drawn as they arrive.
    sizing: bool,
    /// Typing latency for plan §4's numbers, when KURRILO_LATENCY names a file: `typed` is the
    /// oldest key not yet echoed, moved to `echoed` by the next frame from any pane, and the present that draws it
    /// writes its age in µs. A key with no output (Shift alone) is closed by the next unrelated frame.
    latency: Option<std::fs::File>,
    /// Opt-in mouse click / diagnostics log when `--diagnostics` or `KURRILO_MOUSE_LOG` names a file (off by default).
    mouse_log: Option<std::fs::File>,
    /// True when started with `--diagnostics` / `/diagnostics` (adds startup, slow-draw, and input-RTT logging).
    diag_enabled: bool,
    typed: Option<Instant>,
    echoed: Option<Instant>,
    mouse_pending: Option<Instant>,
    mouse_echoed: Option<Instant>,
    cursor_on: bool,
    /// The key a shortcut took, whose release the program never hears.
    taken: Option<u16>,
    /// The last press of the left button in a pane: when, where, and how many clicks it made.
    click: (u32, (f32, f32), u8),
    /// A press on the selection, where it was, until it moves far enough to drag the selection out.
    held: Option<(f32, f32, u8)>,
    /// The mouse is near the focused pane's scrollbar, which shows it.
    bar: bool,
    tabs: Vec<Tab>,
    active: usize,
    /// For the next pane, so a frame or exit posted by a closed one is never taken for another's.
    next_id: usize,
    /// The title last given to Windows, for the taskbar and Alt+Tab.
    title: String,
    naming: Option<Naming>,
    /// The last press on a tab: when, and which, to see a double-click.
    tab_click: (u32, usize),
    /// A press or active drag on a tab in the strip.
    tab_drag: Option<TabDrag>,
    /// A middle-button press started on the tab strip, so its release doesn't reach the terminal.
    middle_strip: bool,
    /// A right-button press started on the tab strip, so its release doesn't reach the terminal.
    right_strip: bool,
    chrome: Chrome,
    /// The hovered activity-line spot.
    activity_lit: Option<activity::Spot>,
    /// True while ACTIVITY_HIDE_TIMER is armed to hide the `when-needed` bar after a debounce.
    activity_hide_pending: bool,
    /// Ephemeral confirmation of a successful file copy on the activity line.
    copy_done: Option<CopyDone>,
    /// The divider under the mouse, and the one being dragged, in the shown tab.
    handle: Option<usize>,
    drag: Option<usize>,
    high_surrogate: Option<u16>,
    /// The find bar's field is a regular expression, in every pane until the window closes.
    regex: bool,
    /// Wheel movement not yet a whole row, in 120ths of a row.
    wheel: i32,
    config_path: Option<PathBuf>,
    /// The config as last loaded, with its warnings, so a change that leaves it the same does nothing.
    config: (Config, Vec<String>),
    /// Warnings not yet shown.
    warnings: Vec<String>,
    /// The Control API's pipe while it is up, and its requests.
    control: Option<(Server, mpsc::Receiver<Request>)>,
    /// Set in the quick terminal's resident.
    quick: Option<Quick>,
    palette: Option<Palette>,
    keys: Option<Keys>,
    /// When the last copy showed "Copied to clipboard", and whether it fades (Windows' animation effects).
    copied: Option<(Instant, bool)>,
    /// The open menu's chosen row: the profile menu's, or with `block` a command's.
    menu: Option<usize>,
    /// Client X override for the profile menu when opened by right-clicking the 1-tab titlebar.
    menu_left: Option<f32>,
    block: Option<Opened>,
    /// The window is the one in use: news from the tab in front isn't news then.
    foreground: bool,
    /// The taskbar button is flashing for news; it stops when the window is used.
    flashing: bool,
    /// One beep a second at most, whichever tabs ring.
    beeped: Option<Instant>,
    /// Numbers news as it arrives, to put the newest first on the line.
    posted: u64,
    /// The open settings window.
    settings: Option<Settings>,
    /// Last command start/exit error per profile (`None` = Defaults), forwarded to Settings.
    command_errors: HashMap<Option<String>, (String, String)>,
    /// The time the activity line's clock shows, `HH:MM`, and the user's folders, here and on a Unix host, which its
    /// folder shows as `~`.
    clock: String,
    homes: [String; 2],
    confirm: Option<Confirm>,
    pending_drop: Option<PendingDrop>,
    paste: Option<PasteConfirm>,
    /// The pane files are dragged over.
    dropping: Option<Rect>,
}

/// A press or drag on a tab to reorder it along the strip.
#[derive(Clone, Copy)]
struct TabDrag {
    tab: usize,
    start_x: f32,
    grab_x: f32,
    x: f32,
    active: bool,
}

/// A tab: its panes, how they share its room, and the one with the keyboard.
struct Tab {
    panes: Vec<Pane>,
    tree: Tree,
    /// A pane's id.
    focused: usize,
    /// The focused pane fills the tab.
    zoomed: bool,
    /// News while it was out of sight, cleared when it is shown: bells, notices and the newest notice; and when the
    /// newest news came, numbered.
    bells: u32,
    notices: u32,
    notice: Option<Arc<Notice>>,
    at: u64,
    /// Its progress, what its program said (OSC 7501) and how many reports it had sent at the last frame, to see a
    /// job end.
    was: Option<Progress>,
    said: Option<Doing>,
    heard: u64,
    /// The reports counted when its "needs you" was cleared from the line: it shows again on a new one, so a program
    /// gone without a word, or one that only pretends, can't hold the line.
    hushed: u64,
    /// A job or command that ended out of sight: done or failed, and what the line says of it; cleared when the tab is
    /// shown.
    finished: Option<(State, String)>,
    /// Its profile's name; `None`, or a profile gone since, is the Defaults.
    profile: Option<String>,
    /// Files dropped on it being copied, or copied until the tab is seen.
    copy: Option<Copy>,
    /// Clipboard image paste awaiting upload completion: `(pane_id, remote_path, temp_file)`.
    paste_after: Option<(usize, String, TempPaste)>,
    /// A name given it, shown over the shell's title for the tab's life.
    name: Option<String>,
}

impl Tab {
    fn new(pane: Pane, profile: Option<String>) -> Self {
        Self {
            tree: Tree::Pane(pane.id),
            focused: pane.id,
            panes: vec![pane],
            zoomed: false,
            bells: 0,
            notices: 0,
            notice: None,
            at: 0,
            was: None,
            said: None,
            heard: 0,
            hushed: 0,
            finished: None,
            profile,
            copy: None,
            paste_after: None,
            name: None,
        }
    }

    /// Its given name, else its focused pane's title.
    fn title(&self) -> &str {
        self.name
            .as_deref()
            .unwrap_or_else(|| self.pane().shown.as_ref().map_or("", |f| &f.title))
    }

    fn pane(&self) -> &Pane {
        self.panes.iter().find(|p| p.id == self.focused).unwrap()
    }

    fn pane_mut(&mut self) -> &mut Pane {
        self.panes.iter_mut().find(|p| p.id == self.focused).unwrap()
    }

    /// Its copy's progress, else the focused pane's, else any pane's: what it said of it (OSC 9;4), else whether its
    /// program says it is working (OSC 7501).
    fn progress(&self) -> Option<Progress> {
        if let Some((progress, _)) = self.copy.as_ref().and_then(Copy::progress) {
            return Some(progress);
        }
        [self.pane()].into_iter().chain(&self.panes).find_map(|p| {
            let frame = p.shown.as_ref()?;
            frame.progress.or(match frame.status {
                Some(Status {
                    doing: Doing::Working(percent),
                    ..
                }) => Some(Progress { percent, error: false }),
                _ => None,
            })
        })
    }

    /// Unnamed (root) progress for tab-level `job()`/`state()`: copy progress, OSC 9;4, or unnamed OSC 7501 Working
    /// (named OSC 7501 records are handled independently in `waiting` so they don't wipe `tab.finished`).
    fn root_progress(&self) -> Option<Progress> {
        if let Some((progress, _)) = self.copy.as_ref().and_then(Copy::progress) {
            return Some(progress);
        }
        [self.pane()].into_iter().chain(&self.panes).find_map(|p| {
            let frame = p.shown.as_ref()?;
            frame.progress.or(match frame.root_status {
                Some(Status {
                    doing: Doing::Working(percent),
                    ..
                }) => Some(Progress { percent, error: false }),
                _ => None,
            })
        })
    }

    /// Its copy, while it runs.
    fn copying(&self) -> Option<&Copy> {
        self.copy.as_ref().filter(|c| c.progress().is_some())
    }

    /// How many unnamed (root) OSC 7501 reports its panes have sent.
    fn root_reports(&self) -> u64 {
        self.panes
            .iter()
            .filter_map(|p| Some(p.shown.as_ref()?.root_reports))
            .sum()
    }

    /// Unnamed (root) OSC 7501 status across its panes: the one that most needs you.
    fn root_status(&self) -> Option<&Status> {
        self.panes
            .iter()
            .filter_map(|p| p.shown.as_ref()?.root_status.as_ref())
            .min_by_key(|s| s.doing)
    }

    /// Active named OSC 7501 `Working` record IDs on this tab, in order, deduplicated.
    fn named_working(&self) -> Vec<String> {
        let mut out = Vec::new();
        for p in &self.panes {
            let Some(frame) = &p.shown else { continue };
            for r in frame.statuses.iter() {
                if matches!(r.doing, Doing::Working(_)) && !out.contains(&r.id) {
                    out.push(r.id.clone());
                }
            }
        }
        out
    }

    /// The shown panes' ids and places in `room`: only the focused one's when zoomed.
    fn layout(&self, room: Rect, line: f32) -> Vec<(usize, Rect)> {
        if self.zoomed {
            vec![(self.focused, room)]
        } else {
            self.tree.panes(room, line)
        }
    }
}

/// One terminal: its shell, the threads running it, and what it last drew.
struct Pane {
    id: usize,
    grid: (u16, u16),
    /// The bells, notices and copies counted by the last frame taken.
    bells: u64,
    notices: u64,
    copies: u64,
    /// Named OSC 7501 watermark (advanced only by explicit ×), highest report seq already checked for taskbar flash,
    /// and individually dismissed active-tab record seqs (pruned every frame against `frame.statuses`).
    hushed: u64,
    flashed: u64,
    dismissed: HashSet<u64>,
    latest: Arc<Mutex<Option<Frame>>>,
    /// Coalesces `WM_FRAME` posts so burst PTY output doesn't flood the UI message queue.
    frame_pending: Arc<AtomicBool>,
    shown: Option<Frame>,
    search: Option<Search>,
    /// Set when the pane is closed, so its threads' expected errors don't raise a fatal box.
    closed: Arc<AtomicBool>,
    events: mpsc::Sender<Event>,
    /// The shell kurrilo started, for a drag's paths.
    shell: Shell,
    /// Expanded spawn-time launch command, if the profile set `command`.
    launch: Option<String>,
    /// When this pane's child process was spawned (used to detect fast non-zero exits).
    started: Instant,
    /// Exit code reported by `child.wait()` before posting `WM_EXITED`.
    exit_code: Arc<Mutex<Option<u32>>>,
    /// Its profile's `command` failed to start or exited non-zero immediately, holding the pane open.
    held: Option<HeldPane>,
    // Last: closing the console ends the output thread, whose sender is the terminal thread's last.
    pty: Option<kurrilo_pty::Pty>,
}

/// Footer state for a held pane whose custom profile command failed fast.
struct HeldPane {
    status: String,
    focused: held::Button,
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Pane {
    /// Starts a shell and the threads that feed its output to a terminal and post its frames, as `WM_FRAME`, and its
    /// end, as `WM_EXITED`, with `id` in wparam. It starts in `folder`, else the config's; `control` is the Control
    /// API's pipe, for scripts in it.
    #[expect(clippy::too_many_arguments, reason = "each is the pane's own")]
    fn spawn(
        hwnd: HWND,
        id: usize,
        grid: (u16, u16),
        cell: (u32, u32),
        config: &Config,
        (command, shell): (Option<&str>, Shell),
        folder: Option<PathBuf>,
        control: Option<&str>,
    ) -> Result<Self> {
        let folder = folder.or_else(|| match config.working_directory.as_deref() {
            Some("home") => std::env::var_os("USERPROFILE").map(PathBuf::from),
            other => other.map(PathBuf::from),
        });
        // One that isn't a folder was warned of at load.
        // The Control API's pipe and this pane, for scripts in it, and the pane's secret for the shell integration of
        // a shell kurrilo knows; WSL's too. Not while recording, which would keep it.
        let pane = id.to_string();
        let secret = (shell != Shell::Other && std::env::var_os("KURRILO_RECORD").is_none())
            .then(secret)
            .flatten();
        let mut env: Vec<(&str, &str)> = control
            .map(|pipe| [("KURRILO_CONTROL", pipe), ("KURRILO_PANE", pane.as_str())])
            .into_iter()
            .flatten()
            .chain(secret.as_deref().map(|s| ("KURRILO_PANE_SECRET", s)))
            .collect();
        let names: Vec<&str> = env.iter().map(|(name, _)| *name).collect();
        let wslenv = std::env::var("WSLENV").unwrap_or_default();
        let wslenv = [wslenv.as_str()].into_iter().chain(names).collect::<Vec<_>>().join(":");
        if !env.is_empty() {
            env.push(("WSLENV", wslenv.trim_start_matches(':')));
        }
        let launch = command.map(kurrilo_pty::expand);
        let spawned = spawn_shell(
            grid,
            command.zip(launch.as_deref()),
            folder.as_deref().filter(|f| f.is_dir()),
            &env,
        )?;
        let latest = Arc::new(Mutex::new(None));
        let frame_pending = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let (events, receiver) = mpsc::channel();
        // The cell's pixels, for images' sizes.
        let resize = Event::Resize {
            cols: grid.0,
            rows: grid.1,
            cell_width: cell.0,
            cell_height: cell.1,
        };
        events.send(resize)?;
        // HWND isn't Send; its value is valid to post to from any thread.
        let raw = hwnd.0 as isize;
        let post = move |msg| {
            // SAFETY: posting to a window that may already be gone only fails, which is harmless.
            let _ = unsafe { PostMessageW(Some(HWND(raw as _)), msg, WPARAM(id), LPARAM(0)) };
        };

        /// Non-blocking writer so slow/stalled ConPTY stdin never deadlocks the pane's VT thread, while never dropping
        /// user keystrokes or large bracketed pastes.
        struct AsyncPtyWriter(mpsc::Sender<Vec<u8>>);
        impl std::io::Write for AsyncPtyWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0
                    .send(buf.to_vec())
                    .map(|()| buf.len())
                    .map_err(|_| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "pty writer closed"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (mut pty_file, frame_slot, pending, vt_config, ended) = (
            spawned.input,
            latest.clone(),
            frame_pending.clone(),
            config.clone(),
            closed.clone(),
        );
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            use std::io::Write as _;
            while let Ok(chunk) = rx.recv() {
                if pty_file.write_all(&chunk).is_err() {
                    break;
                }
            }
        });
        let input = AsyncPtyWriter(tx);
        thread::spawn(move || {
            // COM for the PNG decoder; without it PNG images are refused.
            // SAFETY: once, first on this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let result = kurrilo_vt::run(
                grid.0,
                grid.1,
                &vt_config,
                secret.as_deref(),
                input,
                receiver,
                |frame| {
                    *frame_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame);
                    if !pending.swap(true, Ordering::AcqRel) {
                        post(WM_FRAME);
                    }
                },
            );
            // A single pane's VT error closes that pane instead of killing the entire app.
            if result.is_err() && !CLOSING.load(Ordering::Relaxed) && !ended.load(Ordering::Relaxed) {
                post(WM_EXITED);
            }
        });

        let (mut output, output_events) = (spawned.output, events.clone());
        thread::spawn(move || {
            let mut buf = vec![0; 1 << 16];
            // For a bug report: what ConPTY sent, appended to the file KURRILO_RECORD names, for a
            // replay test (tests/fixtures); one pane's, as each pane appends.
            let mut record = std::env::var_os("KURRILO_RECORD")
                .and_then(|path| std::fs::OpenOptions::new().create(true).append(true).open(path).ok());
            // A pipe reports its end as ERROR_BROKEN_PIPE, so any read error ends the stream like EOF does.
            while let Ok(n @ 1..) = output.read(&mut buf) {
                if let Some(file) = &mut record {
                    let _ = file.write_all(&buf[..n]);
                }
                if output_events.send(Event::Output(buf[..n].to_vec())).is_err() {
                    break;
                }
            }
        });

        let child = spawned.child;
        let exit_code = Arc::new(Mutex::new(None));
        let exit_slot = exit_code.clone();
        thread::spawn(move || {
            let code = child.wait().ok();
            *exit_slot.lock().unwrap_or_else(PoisonError::into_inner) = code;
            post(WM_EXITED);
        });
        Ok(Self {
            id,
            grid,
            bells: 0,
            notices: 0,
            copies: 0,
            hushed: 0,
            flashed: 0,
            dismissed: HashSet::new(),
            latest,
            frame_pending,
            shown: None,
            search: None,
            closed,
            events,
            shell,
            launch,
            started: Instant::now(),
            exit_code,
            held: None,
            pty: Some(spawned.pty),
        })
    }

    /// Creates a held pane without a live PTY when a custom profile `command` fails `CreateProcessW`, rendering the
    /// command and error inside a selectable VT frame with the held-pane footer bar.
    #[expect(clippy::too_many_arguments, reason = "each is the pane's own")]
    fn spawn_failed(
        hwnd: HWND,
        id: usize,
        grid: (u16, u16),
        cell: (u32, u32),
        config: &Config,
        raw_command: &str,
        error: &str,
        shell: Shell,
    ) -> Result<Self> {
        let latest = Arc::new(Mutex::new(None));
        let frame_pending = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let (events, receiver) = mpsc::channel();
        events.send(Event::Resize {
            cols: grid.0,
            rows: grid.1,
            cell_width: cell.0,
            cell_height: cell.1,
        })?;
        let text = format!("> {raw_command}\r\n\x1b[31m{error}\x1b[0m\r\n");
        events.send(Event::Output(text.into_bytes()))?;
        let raw = hwnd.0 as isize;
        let post = move |msg| {
            // SAFETY: posting to a window that may already be gone only fails, which is harmless.
            let _ = unsafe { PostMessageW(Some(HWND(raw as _)), msg, WPARAM(id), LPARAM(0)) };
        };
        let (frame_slot, pending, vt_config) = (latest.clone(), frame_pending.clone(), config.clone());
        thread::spawn(move || {
            // SAFETY: once, first on this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let _ = kurrilo_vt::run(grid.0, grid.1, &vt_config, None, std::io::sink(), receiver, |frame| {
                *frame_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame);
                if !pending.swap(true, Ordering::AcqRel) {
                    post(WM_FRAME);
                }
            });
        });
        Ok(Self {
            id,
            grid,
            bells: 0,
            notices: 0,
            copies: 0,
            hushed: 0,
            flashed: 0,
            dismissed: HashSet::new(),
            latest,
            frame_pending,
            shown: None,
            search: None,
            closed,
            events,
            shell,
            launch: Some(kurrilo_pty::expand(raw_command)),
            started: Instant::now(),
            exit_code: Arc::new(Mutex::new(None)),
            held: Some(HeldPane {
                status: "Failed to start".into(),
                focused: held::Button::Retry,
            }),
            pty: None,
        })
    }
}

/// Whether the config (defaults or any profile) uses transparency, requiring a DirectComposition swap chain.
fn uses_transparency(config: &Config) -> bool {
    config.background_opacity < 1.0 || config.profiles.iter().any(|p| p.config.background_opacity < 1.0)
}

/// Runs a kurrilo window, or with `quick` the quick terminal's resident.
pub fn run(quick: bool, diag_path: Option<PathBuf>, args: Vec<String>) -> Result<()> {
    QUICK.store(quick, Ordering::Relaxed);
    let config_path = config_path();
    let loaded = load_config(config_path.as_ref());
    let (config, mut warnings) = loaded.clone();
    // Started by hand with no global key: nothing could show it or end it.
    if quick && config.quick_key.is_none() {
        return Ok(());
    }
    let composition = quick || uses_transparency(&config);
    // SAFETY: plain Win32 calls with valid arguments; `wndproc` matches WNDPROC. OLE, for drops, on this thread only.
    let hwnd = unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        OleInitialize(None)?;
        // Before any terminal thread: the decoder is process-wide.
        libghostty_vt::kitty::graphics::set_png_decoder(Some(Box::new(crate::png::Wic)))?;
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_IBEAM)?,
            hIcon: logo(SM_CXICON),
            lpszClassName: w!("kurrilo"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread().into());
        }
        // Only enable DirectComposition (WS_EX_NOREDIRECTIONBITMAP) when quick or transparency is configured,
        // keeping opaque windows on the fastest HWND Independent Flip path.
        let (ex, style) = match (quick, composition) {
            (true, _) => (WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP),
            (false, true) => (WS_EX_NOREDIRECTIONBITMAP, WS_OVERLAPPEDWINDOW),
            (false, false) => (WINDOW_EX_STYLE::default(), WS_OVERLAPPEDWINDOW),
        };
        CreateWindowExW(
            ex,
            w!("kurrilo"),
            w!("kurrilo"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    square(hwnd);
    // SAFETY: hwnd is this window, on the thread OLE was started on.
    unsafe { RegisterDragDrop(hwnd, &copy::Target::of(hwnd))? };

    // SAFETY: hwnd is this window.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let (width, height) = client_size(hwnd)?;
    if quick {
        // Its size from the start, so its first pane's grid is right.
        let (rect, _) = quick::place(&config);
        // SAFETY: hwnd is this window; App doesn't exist yet to miss the WM_SIZE.
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                rect[0],
                rect[1],
                rect[2] - rect[0],
                rect[3] - rect[1],
                SWP_NOZORDER | SWP_NOACTIVATE,
            )?
        };
    }
    let (width, height) = if quick { client_size(hwnd)? } else { (width, height) };
    let (mut renderer, font_warnings) = Renderer::new(hwnd, dpi, width, height, &config, quick, composition)?;
    if composition {
        let initial_profile = config.profile(config.default_profile.as_deref());
        quick::backdrop(
            hwnd,
            initial_profile.background,
            initial_profile.background_opacity,
            initial_profile.background_blur,
            quick,
        );
    }
    if !quick {
        // At most 120 × 30 cells, as Windows Terminal opens, rather than Windows' three quarters of the screen.
        let profile = config.default_profile.as_deref();
        let (cols, rows) = renderer.grid(renderer.content(), profile);
        let (cw, ch) = renderer.cell_size(profile);
        let less = |have: u16, want: u16, cell: u32| (u32::from(have.saturating_sub(want)) * cell) as i32;
        let mut outer = RECT::default();
        // SAFETY: hwnd is this window; App doesn't exist yet to miss the WM_SIZE, and the window is still hidden.
        unsafe {
            GetWindowRect(hwnd, &mut outer)?;
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                outer.right - outer.left - less(cols, 120, cw),
                outer.bottom - outer.top - less(rows, 30, ch),
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE,
            )?;
            let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);
        }
        let (width, height) = client_size(hwnd)?;
        renderer.resize(width, height)?;
    }
    warnings.extend(font_warnings);
    let grid = renderer.grid(renderer.content(), config.default_profile.as_deref());
    // The command line is for the first pane only, as Ghostty's `initial-command`; later ones run the config's.
    let first = (!args.is_empty() && !quick).then(|| {
        args.iter()
            .map(|a| {
                if !a.is_empty() && !a.contains([' ', '\t', '"']) {
                    return a.clone();
                }
                // Windows CommandLineToArgvW / MSVCRT quoting: double backslashes before `"` and before closing `"`.
                let mut out = String::with_capacity(a.len() + 2);
                out.push('"');
                let mut slashes = 0usize;
                for c in a.chars() {
                    match c {
                        '\\' => slashes += 1,
                        '"' => {
                            out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                            out.push('"');
                            slashes = 0;
                        }
                        _ => {
                            out.extend(std::iter::repeat_n('\\', slashes));
                            out.push(c);
                            slashes = 0;
                        }
                    }
                }
                out.extend(std::iter::repeat_n('\\', slashes * 2));
                out.push('"');
                out
            })
            .collect::<Vec<_>>()
            .join(" ")
    });
    let profile = config.profile(config.default_profile.as_deref());
    // The Control API doesn't reach the quick terminal.
    let control = (config.control_api && !quick)
        .then(|| {
            Server::start(hwnd, config.control_allow)
                .map_err(|w| warnings.push(w))
                .ok()
        })
        .flatten();
    let mut initial_command_errors = HashMap::new();
    let default_shell = match first.as_deref() {
        Some(first) => (Some(first), Shell::Other),
        None => (
            profile.command.as_deref(),
            shell(
                &config.profiles,
                config.default_profile.as_deref(),
                profile.command.as_deref(),
            ),
        ),
    };
    let pane = match Pane::spawn(
        hwnd,
        0,
        grid,
        renderer.cell_size(config.default_profile.as_deref()),
        profile,
        (default_shell.0, default_shell.1.clone()),
        None,
        control.as_ref().map(|(s, _)| s.name.as_str()),
    ) {
        Ok(p) => p,
        Err(e) if e.downcast_ref::<Unstarted>().is_some() && default_shell.0.is_some() => {
            let msg = e.to_string();
            let p = Pane::spawn_failed(
                hwnd,
                0,
                grid,
                renderer.cell_size(config.default_profile.as_deref()),
                profile,
                default_shell.0.unwrap_or(""),
                &msg,
                default_shell.1,
            )?;
            initial_command_errors.insert(config.default_profile.clone(), ("Couldn't start command".into(), msg));
            p
        }
        Err(e) => return Err(e),
    };
    // HWND isn't Send; its value is valid to post to from any thread.
    let raw = hwnd.0 as isize;
    let post = move |msg| {
        // SAFETY: posting to a window that may already be gone only fails, which is harmless.
        let _ = unsafe { PostMessageW(Some(HWND(raw as _)), msg, WPARAM(0), LPARAM(0)) };
    };

    // Watches the config's folder (themes and profiles included), waiting on its nearest existing ancestor if the
    // folder doesn't exist yet.
    if let Some(dir) = config_path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf) {
        thread::spawn(move || watch_config(dir, post));
    }

    // SAFETY: hwnd is this window; a timer without a callback posts WM_TIMER.
    unsafe { SetTimer(Some(hwnd), 1, GetCaretBlinkTime(), None) };
    if quick {
        warnings.extend(quick::register(hwnd, &config));
        quick::tray(hwnd, true);
    } else {
        quick::ensure(&config);
    }
    let mouse_log = match &diag_path {
        Some(path) => match std::fs::OpenOptions::new().create(true).append(true).open(path) {
            Ok(f) => Some(f),
            Err(e) => {
                warnings.push(format!("diagnostics log {}: {e}", path.display()));
                None
            }
        },
        None => std::env::var_os("KURRILO_MOUSE_LOG")
            .and_then(|path| std::fs::OpenOptions::new().create(true).append(true).open(path).ok()),
    };
    let diag_enabled = diag_path.is_some() && mouse_log.is_some();
    if let (true, Some(mut file)) = (diag_enabled, mouse_log.as_ref()) {
        let ts = crate::cli::utc_hms_ms();
        let transparent_profiles = config
            .profiles
            .iter()
            .filter(|p| p.config.background_opacity < 1.0)
            .count();
        let (cw, ch) = renderer.cell_size(config.default_profile.as_deref());
        let (cols, rows) = pane.grid;
        let mut header = format!(
            "{ts} startup version={} pid={} quick={quick} log={}\n\
             {ts} swapchain mode={} uses_transparency={} background_opacity={:.2} background_blur={:?} transparent_profiles={transparent_profiles}\n\
             {ts} window dpi={dpi} size={width}x{height} cell={cw}x{ch} grid={cols}x{rows}\n\
             {ts} config path={} warnings={}\n",
            env!("CARGO_PKG_VERSION"),
            std::process::id(),
            diag_path
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            if composition { "composition" } else { "hwnd" },
            uses_transparency(&config),
            config.background_opacity,
            config.background_blur,
            config_path
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "<none>".to_string()),
            warnings.len()
        );
        for w in &warnings {
            let _ = std::fmt::Write::write_fmt(&mut header, format_args!("{ts} config warning: {w}\n"));
        }
        let _ = file.write_all(header.as_bytes());
    }
    let app = App {
        hwnd,
        renderer,
        composition,
        dpi,
        dirty: false,
        ready: false,
        sizing: false,
        latency: std::env::var_os("KURRILO_LATENCY").and_then(|path| std::fs::File::create(path).ok()),
        mouse_log,
        diag_enabled,
        typed: None,
        echoed: None,
        mouse_pending: None,
        mouse_echoed: None,
        cursor_on: true,
        taken: None,
        click: (0, (0.0, 0.0), 0),
        held: None,
        bar: false,
        tabs: vec![Tab::new(pane, config.default_profile.clone())],
        active: 0,
        next_id: 1,
        title: String::new(),
        naming: None,
        tab_click: (0, usize::MAX),
        tab_drag: None,
        middle_strip: false,
        right_strip: false,
        chrome: Chrome::default(),
        activity_lit: None,
        activity_hide_pending: false,
        copy_done: None,
        handle: None,
        drag: None,
        high_surrogate: None,
        regex: false,
        wheel: 0,
        palette: None,
        keys: None,
        copied: None,
        menu: None,
        menu_left: None,
        block: None,
        foreground: true,
        flashing: false,
        beeped: None,
        posted: 0,
        settings: None,
        command_errors: initial_command_errors,
        clock: clock(),
        homes: [
            std::env::var("USERPROFILE").unwrap_or_default(),
            std::env::var("USERNAME").map_or(String::new(), |u| format!("/home/{u}")),
        ],
        confirm: None,
        pending_drop: None,
        paste: None,
        dropping: None,
        config_path,
        config: loaded,
        warnings,
        control,
        quick: quick.then_some(Quick {
            shown: false,
            slide: None,
            autohid: None,
            spawned: Instant::now(),
            ended: false,
        }),
    };
    APP.set(Some(app));
    // SAFETY: hwnd is this window.
    unsafe { PostMessageW(Some(hwnd), WM_WARN, WPARAM(0), LPARAM(0))? };

    let mut msg = MSG::default();
    loop {
        let waitable = APP.with_borrow_mut(|app| {
            let app = app.as_mut()?;
            if app.ready
                && app.dirty
                && let Err(e) = app.draw()
            {
                fatal(&format!("drawing: {e}"));
            }
            (!app.ready).then(|| app.renderer.waitable())
        });
        // Wake for input, or for the swap chain when it is not yet ready for a frame.
        // SAFETY: the handle stays open while App lives; App is only dropped by WM_DESTROY, inside this loop.
        let woke = unsafe {
            MsgWaitForMultipleObjectsEx(waitable.as_slice().into(), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if waitable.is_some() && woke == WAIT_OBJECT_0 {
            APP.with_borrow_mut(|app| app.as_mut().map(|app| app.ready = true));
        }
        // SAFETY: the standard message pump.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                // A shortcut is taken before TranslateMessage, so it never also types a character.
                if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
                    let taken = APP.with(|app| {
                        let mut app = app.try_borrow_mut().ok()?;
                        let app = app.as_mut().filter(|app| app.hwnd == msg.hwnd)?;
                        let taken = app.shortcut(msg.wParam.0 as u16);
                        if (app.latency.is_some() || app.diag_enabled) && matches!(taken, Ok(false)) {
                            app.typed.get_or_insert_with(Instant::now);
                        }
                        Some(taken)
                    });
                    // A key taken goes no further, not even to the program; letting go of Alt goes to the program too,
                    // so it doesn't open the system menu.
                    match taken {
                        Some(Ok(true)) => continue,
                        Some(Err(e)) => {
                            failed(msg.hwnd, &*e);
                            continue;
                        }
                        _ => {}
                    }
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

/// Watches `dir` (and its subtrees: themes, profiles) for config changes, posting `WM_CONFIG`. If `dir` doesn't exist
/// yet, watches its nearest existing ancestor for directory changes until `dir` appears, then posts `WM_CONFIG` and
/// switches to watching `dir`.
fn watch_config(dir: PathBuf, post: impl Fn(u32)) {
    let mut waited = false;
    loop {
        // SAFETY: valid path; handle is owned and closed by this thread.
        match unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(dir.as_os_str()),
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
            )
        } {
            Ok(change) => {
                if waited {
                    post(WM_CONFIG);
                }
                // SAFETY: handle is open until closed below.
                while unsafe { WaitForSingleObject(change, INFINITE) } == WAIT_OBJECT_0 {
                    post(WM_CONFIG);
                    if unsafe { FindNextChangeNotification(change) }.is_err() {
                        break;
                    }
                }
                // SAFETY: handle was returned by FindFirstChangeNotificationW above.
                let _ = unsafe { FindCloseChangeNotification(change) };
                if dir.is_dir() {
                    break;
                }
                waited = true;
                continue;
            }
            Err(e)
                if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() || e.code() == ERROR_PATH_NOT_FOUND.to_hresult() =>
            {
                if dir.is_dir() {
                    waited = true;
                    continue;
                }
            }
            Err(_) if dir.is_dir() => break,
            Err(_) => {}
        }
        let Some((parent, child)) = dir
            .ancestors()
            .zip(dir.ancestors().skip(1))
            .find(|(_, ancestor)| ancestor.is_dir())
            .map(|(child, ancestor)| (ancestor.to_path_buf(), child.to_path_buf()))
        else {
            break;
        };
        // SAFETY: valid existing directory; handle is owned and closed by this thread.
        let Ok(change) = (unsafe {
            FindFirstChangeNotificationW(&HSTRING::from(parent.as_os_str()), false, FILE_NOTIFY_CHANGE_DIR_NAME)
        }) else {
            break;
        };
        waited = true;
        // Re-check after arming the watch so a directory created in the gap isn't missed.
        while !child.is_dir() {
            // SAFETY: handle is open until closed below.
            if unsafe { WaitForSingleObject(change, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            if child.is_dir() {
                break;
            }
            // SAFETY: as above.
            if unsafe { FindNextChangeNotification(change) }.is_err() {
                break;
            }
        }
        // SAFETY: handle was returned by FindFirstChangeNotificationW above.
        let _ = unsafe { FindCloseChangeNotification(change) };
        if !child.is_dir() && parent.is_dir() {
            break;
        }
    }
}

/// `%XDG_CONFIG_HOME%\kurrilo\config` if that variable is set, as Ghostty looks there first, else
/// `%LOCALAPPDATA%\kurrilo\config`.
fn config_path() -> Option<PathBuf> {
    // A relative value (empty, or `~/.config` from a Unix dotfile) would read a config from the current folder.
    let absolute = |name| std::env::var_os(name).filter(|v| Path::new(v).is_absolute());
    let base = absolute("XDG_CONFIG_HOME").or_else(|| absolute("LOCALAPPDATA"))?;
    Some(PathBuf::from(base).join("kurrilo").join("config"))
}

/// Reads a regular, non-symlink config/theme file up to 1 MiB.
pub(crate) fn read_config_file(file: &Path) -> std::io::Result<String> {
    const LIMIT: u64 = 1 << 20;
    let meta = std::fs::symlink_metadata(file)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut text = String::new();
    std::fs::File::open(file)?.take(LIMIT + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "larger than 1 MB"));
    }
    Ok(text)
}

pub(crate) fn load_config(path: Option<&PathBuf>) -> (Config, Vec<String>) {
    match path {
        Some(path) => {
            let (config, mut warnings) = kurrilo_config::load(
                path,
                &read_config_file,
                &|folder| {
                    Ok(std::fs::read_dir(folder)?
                        .filter_map(|e| e.ok())
                        // Not Windows' own hidden files, such as desktop.ini and Thumbs.db, and not symlinks.
                        .filter(|e| {
                            e.path().symlink_metadata().is_ok_and(|m| {
                                m.is_file()
                                    && !m.file_type().is_symlink()
                                    && m.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 == 0
                            }) && !e.file_name().to_string_lossy().starts_with('.')
                        })
                        .map(|e| e.path())
                        .collect())
                },
                &wsl_profiles(),
            );
            // The config can't see the disk; a profile repeats the Defaults' folder, so each is named once.
            let mut folders: Vec<&str> = std::iter::once(&config)
                .chain(config.profiles.iter().map(|p| &p.config))
                .filter_map(|c| c.working_directory.as_deref())
                .filter(|&f| f != "home" && !Path::new(f).is_dir())
                .collect();
            folders.sort_unstable();
            folders.dedup();
            warnings.extend(
                folders
                    .iter()
                    .map(|f| format!("working-directory `{f}` isn't a folder; the shell starts in kurrilo's")),
            );
            (config, warnings)
        }
        None => (Config::default(), Vec::new()),
    }
}

/// A profile for each WSL distribution, as Windows Terminal makes them, from WSL's own list (Docker Desktop's left
/// out). Any program of the user's can write that list, so only a name WSL itself allows is taken.
fn wsl_profiles() -> Vec<(String, String)> {
    let Some(wsl) = crate::copy::system("wsl.exe") else {
        return Vec::new();
    };
    let mut key = HKEY::default();
    // SAFETY: registry calls with buffers of the sizes given; the key is closed at the end.
    unsafe {
        let lxss = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss");
        if RegOpenKeyExW(HKEY_CURRENT_USER, lxss, None, KEY_READ, &mut key).is_err() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for i in 0..64 {
            let (mut id, mut len) = ([0u16; 64], 64);
            if RegEnumKeyExW(key, i, Some(PWSTR(id.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            let (mut name, mut bytes) = ([0u16; 128], 256);
            let read = RegGetValueW(
                key,
                PCWSTR(id.as_ptr()),
                w!("DistributionName"),
                RRF_RT_REG_SZ,
                None,
                Some(name.as_mut_ptr().cast()),
                Some(&mut bytes),
            );
            // Too long for the buffer fails, with `bytes` the size it would need.
            if read.is_err() {
                continue;
            }
            let name = String::from_utf16_lossy(&name[..(bytes as usize / 2).saturating_sub(1).min(name.len())]);
            let allowed =
                (1..=64).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
            if allowed && !name.starts_with("docker-desktop") {
                let command = format!("command = \"{}\" -d {name} --cd ~\n", wsl.display());
                found.push((format!("{name} (WSL)"), command));
            }
        }
        let _ = RegCloseKey(key);
        found
    }
}

/// Starts `command` (raw for errors, expanded for spawning), else PowerShell 7, else Windows PowerShell.
fn spawn_shell(
    (cols, rows): (u16, u16),
    command: Option<(&str, &str)>,
    folder: Option<&Path>,
    env: &[(&str, &str)],
) -> Result<kurrilo_pty::Spawned> {
    if let Some((raw, expanded)) = command {
        return kurrilo_pty::spawn(expanded, cols, rows, folder, env).map_err(|e| {
            // Windows' own words, without its "(os error …)" number.
            let e = e.to_string();
            let e = e.split(" (os error").next().unwrap_or(&e);
            Unstarted(format!("kurrilo couldn't start {raw}: {e}")).into()
        });
    }
    // By its whole path: CreateProcess looks for a bare name in kurrilo's own current folder before System32.
    // Cached once per process to avoid scanning PATH and re-encoding kurrilo.ps1 on every tab/split.
    static SHELL: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    static ENCODED_PS1: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let shell = SHELL.get_or_init(|| {
        std::env::var_os("PATH")
            .iter()
            .flat_map(std::env::split_paths)
            .map(|dir| dir.join("pwsh.exe"))
            .find(|p| p.is_absolute() && p.is_file())
            .unwrap_or_else(|| {
                crate::copy::system("WindowsPowerShell\\v1.0\\powershell.exe")
                    .unwrap_or_else(|| PathBuf::from("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"))
            })
    });
    // Shell integration, run after the profile.
    let encoded = ENCODED_PS1.get_or_init(|| {
        let script: Vec<u8> = include_str!("../../../shell-integration/kurrilo.ps1")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        base64(&script)
    });
    let line = format!("\"{}\" -NoExit -EncodedCommand {encoded}", shell.display());
    Ok(kurrilo_pty::spawn(&line, cols, rows, folder, env)?)
}

/// The shell a pane of `profile` starts: kurrilo's PowerShell without a command, a WSL distribution's from a
/// profile kurrilo made, else whatever the command is.
fn shell(profiles: &[Profile], profile: Option<&str>, command: Option<&str>) -> Shell {
    let generated = profiles
        .iter()
        .any(|p| Some(p.name.as_str()) == profile && p.generated.is_some());
    match command {
        None => Shell::Windows,
        Some(c) if generated => c
            .strip_prefix("wsl -d ")
            .map_or(Shell::Other, |d| Shell::Wsl { distro: d.into() }),
        Some(_) => Shell::Other,
    }
}

/// 128 bits from the system's generator, as hex.
pub(crate) fn secret() -> Option<String> {
    let mut bytes = [0u8; 16];
    // SAFETY: a buffer of our own; the system-preferred generator needs no algorithm handle.
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                ABC[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// A drive that can't reach the network or be pulled out (GetDriveTypeW's DRIVE_FIXED).
fn fixed(folder: &str) -> bool {
    // SAFETY: a NUL-terminated root path.
    folder
        .get(..3)
        .is_some_and(|root| unsafe { GetDriveTypeW(&HSTRING::from(root)) } == 3)
}

/// The client area takes the caption; Windows keeps the side and bottom borders. A maximised window overhangs the
/// screen by its frame, so its top is inset by as much.
pub(crate) fn calc_size(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if lparam.0 == 0 {
        return LRESULT(0);
    }
    // SAFETY: with wparam TRUE, lparam points to NCCALCSIZE_PARAMS; hwnd is this window.
    unsafe {
        let rect = &raw mut (*(lparam.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
        let top = (*rect).top;
        let result = DefWindowProcW(hwnd, msg, wparam, lparam);
        (*rect).top = top
            + if IsZoomed(hwnd).as_bool() {
                frame_thickness(hwnd)
            } else {
                0
            };
        result
    }
}

/// Lets the window go to the background unchanged: an lparam of -1 stops Windows repainting its frame as inactive,
/// which would dim the caption we draw ourselves.
fn no_dimming(hwnd: HWND, msg: u32, wparam: WPARAM) -> LRESULT {
    // SAFETY: default handling for this window's WM_NCACTIVATE.
    unsafe { DefWindowProcW(hwnd, msg, wparam, LPARAM(-1)) }
}

/// Takes the size Windows suggests for the new DPI, outside the APP borrow: SetWindowPos sends WM_SIZE synchronously.
pub(crate) fn dpi_changed(hwnd: HWND, lparam: LPARAM) -> LRESULT {
    if lparam.0 == 0 {
        return LRESULT(0);
    }
    // SAFETY: for WM_DPICHANGED, lparam points to the suggested window rectangle; hwnd is this window.
    unsafe {
        let r = &*(lparam.0 as *const RECT);
        let _ = SetWindowPos(
            hwnd,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    LRESULT(0)
}

/// Square corners and a grey edge. Windows 10 has neither attribute and keeps its own, so failures are ignored.
/// Also drops Windows' caption: CreateWindowExW's WM_NCCALCSIZE has wparam FALSE, so `calc_size` first runs here.
pub(crate) fn square(hwnd: HWND) {
    // SAFETY: hwnd is a live window; each value is the attribute's documented type and size.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&DWMWCP_DONOTROUND).cast(),
            4,
        );
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, std::ptr::from_ref(&EDGE).cast(), 4);
    }
}

/// The window buttons' messages, which are ours: Windows' default handling would paint its classic buttons over
/// them. `Some(whether handled)` for one of them, with `chrome` updated.
pub(crate) fn buttons(hwnd: HWND, chrome: &mut Chrome, msg: u32, wparam: WPARAM) -> Result<Option<bool>> {
    Ok(Some(match msg {
        WM_NCMOUSEMOVE => {
            let hovered = button(wparam);
            if hovered != chrome.hovered {
                chrome.hovered = hovered;
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: a valid TRACKMOUSEEVENT for this window.
                unsafe { TrackMouseEvent(&mut track)? };
            }
            false
        }
        WM_NCMOUSELEAVE => {
            chrome.hovered = None;
            chrome.pressed = None;
            true
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            chrome.pressed = button(wparam);
            chrome.pressed.is_some()
        }
        WM_NCLBUTTONUP => {
            let released = chrome.pressed.take();
            let Some(b) = button(wparam) else {
                return Ok(Some(false));
            };
            if released == Some(b) {
                let command = match b {
                    Button::Minimise => SC_MINIMIZE,
                    Button::Maximise if chrome.maximised => SC_RESTORE,
                    Button::Maximise => SC_MAXIMIZE,
                    Button::Close => SC_CLOSE,
                };
                // Posted: the command sends WM_SIZE, which needs App, while this message still holds it.
                // SAFETY: hwnd is this window.
                unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0))? };
            }
            true
        }
        _ => return Ok(None),
    }))
}

pub(crate) extern "system" fn settings_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        settings_proc_inner(hwnd, msg, wparam, lparam)
    }))
    .unwrap_or(LRESULT(0))
}

fn settings_proc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCALCSIZE if wparam.0 != 0 => return calc_size(hwnd, msg, wparam, lparam),
        WM_NCHITTEST => return hit_test(hwnd, msg, wparam, lparam, false),
        WM_NCACTIVATE => return no_dimming(hwnd, msg, wparam),
        WM_DPICHANGED => return dpi_changed(hwnd, lparam),
        WM_ERASEBKGND => return LRESULT(1),
        WM_DESTROY => {
            APP.with(|app| Some(app.try_borrow_mut().ok()?.as_mut()?.settings.take()));
            return LRESULT(0);
        }
        _ => {}
    }
    let handled = APP.with(|app| {
        Some(
            app.try_borrow_mut()
                .ok()?
                .as_mut()?
                .settings_message(msg, wparam, lparam),
        )
    });
    match handled {
        Some(Ok(true)) => LRESULT(isize::from(msg == WM_SETCURSOR)),
        Some(Err(e)) => fatal(&e.to_string()),
        // SAFETY: default handling for this window's message.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wndproc_inner(hwnd, msg, wparam, lparam)
    }))
    .unwrap_or(LRESULT(0))
}

fn wndproc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // The client area takes the caption; Windows keeps the side and bottom borders. A maximised window overhangs
        // the screen by its frame, so its top is inset by as much.
        WM_NCCALCSIZE if wparam.0 != 0 => return calc_size(hwnd, msg, wparam, lparam),
        WM_NCHITTEST if !QUICK.load(Ordering::Relaxed) => return hit_test(hwnd, msg, wparam, lparam, true),
        WM_NCACTIVATE => return no_dimming(hwnd, msg, wparam),
        WM_DPICHANGED => return dpi_changed(hwnd, lparam),
        _ if QUICK.load(Ordering::Relaxed) && msg == quick::taskbar_created() => quick::tray(hwnd, true),
        WM_DESTROY => {
            CLOSING.store(true, Ordering::Relaxed);
            if QUICK.load(Ordering::Relaxed) {
                quick::tray(hwnd, false);
            }
            // SAFETY: hwnd is this window, registered in `run`; failing to revoke only leaks at exit.
            let _ = unsafe { RevokeDragDrop(hwnd) };
            drop(APP.take());
            // SAFETY: ends the message loop.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        // Direct3D paints every pixel; erasing first only flickers. BeginPaint sends this synchronously.
        WM_ERASEBKGND => return LRESULT(1),
        // Ctrl+V, Shift+Insert and the paste action and right-click (as WM_PASTE) paste, outside the APP borrow: the question box runs its own loop.
        WM_CHAR if wparam.0 == 0x16 => return paste(hwnd),
        WM_PASTE => return paste(hwnd),
        // Outside the APP borrow too: OLE runs the drag's own loop, and a drop back on kurrilo comes through it.
        WM_DRAG_OUT => return drag_out(hwnd),
        // Outside the APP borrow too, for the same reason.
        WM_WARN => {
            let warnings = APP.with(|app| Some(std::mem::take(&mut app.try_borrow_mut().ok()?.as_mut()?.warnings)));
            if let Some(warnings) = warnings.filter(|w| !w.is_empty()) {
                const SHOWN: usize = 20;
                // Warnings quote the files, so each is shortened and loses control and direction characters.
                let shown: Vec<String> = warnings[..warnings.len().min(SHOWN)]
                    .iter()
                    .map(|w| w.chars().filter(|&c| kurrilo_vt::shown(c)).take(300).collect())
                    .collect();
                let mut text = format!("Problems in kurrilo's config:\n\n{}", shown.join("\n"));
                if warnings.len() > SHOWN {
                    text += &format!("\n…and {} more", warnings.len() - SHOWN);
                }
                // SAFETY: a modal message box owned by this window, with valid strings.
                unsafe { MessageBoxW(Some(hwnd), &HSTRING::from(text), w!("kurrilo"), MB_ICONWARNING | MB_OK) };
            }
            return LRESULT(0);
        }
        WM_QUIT_QUICK => {
            // SAFETY: hwnd is this window, outside the APP borrow.
            let _ = unsafe { DestroyWindow(hwnd) };
            return LRESULT(0);
        }
        // The quick terminal hides; Quit in the tray menu destroys it.
        WM_CLOSE if QUICK.load(Ordering::Relaxed) => {
            APP.with(|app| Some(app.try_borrow_mut().ok()?.as_mut()?.quick_show(false)));
            return LRESULT(0);
        }
        // The menu runs its own loop, so outside the APP borrow.
        WM_TRAY if matches!((lparam.0 & 0xFFFF) as u32, WM_RBUTTONUP | WM_CONTEXTMENU) => {
            let config = APP.with(|app| Some(app.try_borrow().ok()?.as_ref()?.config.0.clone()));
            let chosen = config.and_then(|c| quick::menu(hwnd, &c));
            let done = APP.with(|app| Some(app.try_borrow_mut().ok()?.as_mut()?.tray_command(chosen?)));
            if let Some(Err(e)) = done {
                failed(hwnd, &*e);
            }
            return LRESULT(0);
        }
        // Closing the window ends its copies, so it asks first; outside the APP borrow, as the box runs its own loop.
        WM_CLOSE => {
            let host = APP.with(|app| {
                let app = app.try_borrow().ok()?;
                app.as_ref()?.tabs.iter().find_map(|t| Some(t.copying()?.host.clone()))
            });
            if host.is_some_and(|host| !stop(hwnd, &host)) {
                return LRESULT(0);
            }
        }
        WM_ASK => {
            let host = APP.with(|app| {
                let app = app.try_borrow().ok()?;
                let tab = app
                    .as_ref()?
                    .tabs
                    .iter()
                    .find(|t| t.copying().is_some_and(|c| c.id == wparam.0))?;
                Some(tab.copy.as_ref()?.host.clone())
            });
            if host.is_some_and(|host| stop(hwnd, &host)) {
                let closed = APP.with(|app| {
                    let mut app = app.try_borrow_mut().ok()?;
                    let app = app.as_mut()?;
                    let i = app
                        .tabs
                        .iter()
                        .position(|t| t.copy.as_ref().is_some_and(|c| c.id == wparam.0))?;
                    app.tabs[i].copy = None;
                    Some(app.close_tab(i))
                });
                if let Some(Err(e)) = closed {
                    failed(hwnd, &*e);
                }
            }
            return LRESULT(0);
        }
        // SAFETY: reads this thread's keyboard state.
        WM_KEYDOWN if wparam.0 == VK_INSERT.0 as usize && unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 => {
            return paste(hwnd);
        }
        _ => {}
    }
    // A message sent synchronously while App is handling another one gets default handling.
    let handled = APP.with(|app| {
        app.try_borrow_mut()
            .ok()?
            .as_mut()
            .map(|app| app.handle(msg, wparam, lparam))
    });
    match handled {
        Some(Ok(true)) => LRESULT(isize::from(msg == WM_SETCURSOR)),
        Some(Err(e)) => {
            failed(hwnd, &*e);
            LRESULT(0)
        }
        // SAFETY: default handling for this window's message.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

impl App {
    /// Returns whether the message was handled.
    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Result<bool> {
        // A left press anywhere (the tabs, a divider, a box) ends a held one; mouse() holds it again if it is one.
        if msg == WM_LBUTTONDOWN {
            self.held = None;
        }
        if msg == WM_MBUTTONDOWN {
            self.middle_strip = false;
        }
        if msg == WM_RBUTTONDOWN {
            self.right_strip = false;
        }
        // A click anywhere keeps a name being typed, as in Explorer; nothing else happens to it.
        if matches!(
            msg,
            WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN
        ) && self.naming.is_some()
        {
            self.named(true)?;
        }
        if msg == WM_NCLBUTTONDOWN && self.menu.is_some() {
            self.menu = None;
            self.dirty = true;
        }
        let before = self.chrome;
        if let Some(handled) = buttons(self.hwnd, &mut self.chrome, msg, wparam)? {
            self.dirty |= self.chrome != before;
            return Ok(handled);
        }
        match msg {
            WM_SIZE => {
                // SAFETY: hwnd is this window.
                self.chrome.maximised = unsafe { IsZoomed(self.hwnd) }.as_bool();
                self.dirty = true;
                self.resize()?;
            }
            WM_PAINT => self.paint()?,
            WM_FRAME => {
                self.echoed = self.echoed.or(self.typed.take());
                self.mouse_echoed = self.mouse_echoed.or(self.mouse_pending.take());
                // A closed pane's last frame finds no pane.
                let Some(i) = self.tabs.iter().position(|t| t.panes.iter().any(|p| p.id == wparam.0)) else {
                    return Ok(true);
                };
                let tab = &mut self.tabs[i];
                let pane = tab.panes.iter_mut().find(|p| p.id == wparam.0).unwrap();
                pane.frame_pending.store(false, Ordering::Release);
                let last = |frame: &Option<Frame>| frame.as_ref().and_then(|f| f.last.clone());
                let before = last(&pane.shown);
                pane.shown = pane
                    .latest
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                    .or(pane.shown.take());
                // A command that has ended since the last frame.
                let ended = last(&pane.shown).filter(|l| !before.as_ref().is_some_and(|b| Arc::ptr_eq(b, l)));
                let mut named_blocked = false;
                if let Some(frame) = &pane.shown {
                    if !pane.dismissed.is_empty() {
                        pane.dismissed
                            .retain(|seq| frame.statuses.iter().any(|r| r.seq == *seq));
                    }
                    if frame.reports > pane.flashed {
                        named_blocked = frame
                            .statuses
                            .iter()
                            .any(|r| r.seq > pane.flashed && matches!(r.doing, Doing::Blocked(_)));
                        pane.flashed = frame.reports;
                    }
                    let (rang, posted) = (frame.bells - pane.bells, frame.notices - pane.notices);
                    (pane.bells, pane.notices) = (frame.bells, frame.notices);
                    if frame.copies > pane.copies
                        && let Some(text) = &frame.copied
                    {
                        pane.copies = frame.copies;
                        // Only the active tab may write the Windows clipboard via OSC 52.
                        if i == self.active {
                            set_clipboard(self.hwnd, text);
                            if self.config.0.copy_notice && frame.copy_notice {
                                let fades = animations();
                                self.copied = Some((Instant::now(), fades));
                                // Tick at 60 Hz for fade-in, sleep through the static plateau in WM_TIMER, then 60 Hz
                                // for fade-out.
                                let every = if fades { 16 } else { COPIED.0.as_millis() as u32 + 50 };
                                // SAFETY: hwnd is this window; a timer without a callback posts WM_TIMER.
                                unsafe { SetTimer(Some(self.hwnd), COPIED_TIMER, every, None) };
                            }
                        }
                    }
                    let notice = frame.notice.clone();
                    let held_detail = pane
                        .held
                        .is_some()
                        .then(|| first_frame_line(frame))
                        .filter(|s| !s.is_empty());
                    self.news(i, rang, posted, notice)?;
                    if let Some(detail) = held_detail {
                        let key = self.tabs[i].profile.clone();
                        if let Some((headline, cur)) = self.command_errors.get(&key)
                            && cur.is_empty()
                        {
                            let headline = headline.clone();
                            self.record_command_error(key, headline, detail);
                        }
                    }
                }
                if named_blocked && self.conf(i).bell_features.attention {
                    self.flash();
                }
                self.job(i, ended.as_deref())?;
                // A background tab's title shows on its tab.
                self.dirty = true;
                self.show_title()?;
                if self.sizing {
                    self.draw_if_ready()?;
                }
            }
            WM_EXITED => self.pane_exited(wparam.0)?,
            WM_CONTROL => {
                while let Some(request) = self.control.as_ref().and_then(|(_, r)| r.try_recv().ok()) {
                    self.control_request(request);
                }
            }
            crate::drag::WM_DRAG_PROGRESS => {
                self.job(self.active, None)?;
            }
            crate::drag::WM_GOT => {
                self.job(self.active, None)?;
                let failed = std::mem::take(&mut *crate::drag::FAILED.lock().unwrap_or_else(PoisonError::into_inner));
                let copied = std::mem::take(&mut *crate::drag::COPIED.lock().unwrap_or_else(PoisonError::into_inner));
                if let Some(why) = failed.into_iter().last() {
                    self.note_copy_failed(self.active, "Not copied".into(), why)?;
                } else if let Some((file, host)) = copied.into_iter().last() {
                    let says = if host.is_empty() {
                        "copied".to_string()
                    } else {
                        format!("copied from {host}")
                    };
                    self.note_copied(self.active, file, says)?;
                }
            }
            WM_COPY => {
                let Some(i) = self
                    .tabs
                    .iter()
                    .position(|t| t.copy.as_ref().is_some_and(|c| c.id == wparam.0))
                else {
                    return Ok(true);
                };
                let mut done_notice = None;
                let mut paste_remote = None;
                let copy = self.tabs[i].copy.as_mut().unwrap();
                if !copy.told
                    && let Some(ended) = copy.ended()
                {
                    copy.told = true;
                    match ended {
                        Ok(()) => {
                            let label = if copy.files.len() == 1 {
                                if copy.folder != "." && !copy.folder.ends_with('/') {
                                    copy.folder
                                        .rsplit('/')
                                        .next()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or(&copy.files[0].name)
                                        .to_string()
                                } else {
                                    copy.files[0].name.clone()
                                }
                            } else {
                                format!("{} files", copy.files.len())
                            };
                            let host = copy.host.clone();
                            // Avoid a duplicate background-tab "copying ... finished" entry alongside `note_copied`.
                            self.tabs[i].was = None;
                            done_notice = Some((label, format!("copied to {host}")));
                            paste_remote = self.tabs[i].paste_after.take();
                        }
                        Err(why) => {
                            self.tabs[i].paste_after = None;
                            // So the job ends as failed.
                            self.tabs[i].was = Some(Progress {
                                percent: None,
                                error: true,
                            });
                            self.tell(i, "Not copied", &why)?;
                        }
                    }
                }
                if let Some((pane_id, remote_path, _temp)) = paste_remote
                    && let Some(pane) = self.tabs[i].panes.iter().find(|p| p.id == pane_id)
                {
                    let _ = pane.events.send(Event::Paste(remote_path));
                }
                if let Some((label, says)) = done_notice {
                    self.note_copied(i, label, says)?;
                }
                self.job(i, None)?;
            }
            WM_DROP_PLAN => {
                if self.pending_drop.as_ref().is_none_or(|p| p.id != wparam.0) {
                    return Ok(true);
                }
                let pending = self.pending_drop.take().unwrap();
                let plan = pending.result.lock().unwrap_or_else(PoisonError::into_inner).take();
                let Some(plan) = plan.filter(|p| {
                    self.tab().panes.iter().any(|pane| pane.id == p.pane)
                        && self.confirm.is_none()
                        && self.paste.is_none()
                        && self.tab().copying().is_none()
                }) else {
                    return Ok(true);
                };
                let (folder, home, source) = match plan.lookup {
                    crate::herdr::Lookup::Refused(why) => {
                        self.tell(self.active, "Not copied", &why)?;
                        return Ok(true);
                    }
                    crate::herdr::Lookup::Found(folder, crate::herdr::Mux::Herdr) => {
                        (folder, false, confirm::Source::Herdr)
                    }
                    crate::herdr::Lookup::Found(folder, crate::herdr::Mux::Tmux) => {
                        (folder, false, confirm::Source::Tmux)
                    }
                    crate::herdr::Lookup::NotMatched(mux) => (
                        plan.fallback_folder,
                        plan.fallback_home,
                        match mux {
                            crate::herdr::Mux::Herdr => confirm::Source::HerdrFallback {
                                home: plan.fallback_home,
                            },
                            crate::herdr::Mux::Tmux => confirm::Source::TmuxFallback {
                                home: plan.fallback_home,
                            },
                        },
                    ),
                    crate::herdr::Lookup::NotMux => (
                        plan.fallback_folder,
                        plan.fallback_home,
                        if plan.fallback_home {
                            confirm::Source::Home
                        } else {
                            confirm::Source::Shell
                        },
                    ),
                };
                if plan.files.iter().any(|f| place::batch(&f.path, &folder).is_none()) {
                    self.tell(self.active, "Not copied", "A file's path is too long to send")?;
                    return Ok(true);
                }
                let initial = if home {
                    "~/".to_string()
                } else {
                    place::destination(&folder)
                };
                let confirm = Confirm {
                    pane: plan.pane,
                    sftp: plan.sftp,
                    field: field::Field::new(&initial),
                    editing: false,
                    drag: false,
                    over_field: false,
                    click: (0, (0.0, 0.0), 0),
                    error: None,
                    source,
                    temp_paste: plan.temp_paste,
                    host: plan.host,
                    folder,
                    rows: plan
                        .files
                        .iter()
                        .map(|f| (f.name.clone(), place::size(f.size)))
                        .collect(),
                    files: plan.files,
                    opened: Instant::now(),
                };
                self.cancel_tab_drag();
                (self.confirm, self.palette, self.menu, self.keys, self.naming) =
                    (Some(confirm), None, None, None, None);
                self.dirty = true;
            }
            // The drop box takes the keys and clicks: Enter or Copy copies once it has waited, Esc, Cancel or a
            // click outside cancels, and clicking the destination box edits the remote folder. System keys,
            // Alt+F4 among them, keep their default.
            WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCHAR if self.confirm.is_some() => return Ok(false),
            WM_KEYDOWN if self.confirm.is_some() => {
                let vk = VIRTUAL_KEY(wparam.0 as u16);
                // SAFETY: plain Win32 modifier queries.
                let (ctrl, shift, alt) = unsafe {
                    (
                        GetKeyState(VK_CONTROL.0 as i32) < 0,
                        GetKeyState(VK_SHIFT.0 as i32) < 0,
                        GetKeyState(VK_MENU.0 as i32) < 0,
                    )
                };
                let c_ref = self.confirm.as_ref().unwrap();
                let layout = self.renderer.confirm_layout(&confirm_view(c_ref));
                let editing = c_ref.editing;
                match vk {
                    // Bit 30: the key was already down, a repeat.
                    VK_RETURN
                        if c_ref.opened.elapsed() >= CONFIRM_WAIT && lparam.0 & 1 << 30 == 0 && layout.visible =>
                    {
                        let _ = chars(self.hwnd);
                        self.taken = Some(VK_RETURN.0);
                        self.answer(true)?;
                    }
                    VK_ESCAPE => {
                        let _ = chars(self.hwnd);
                        self.taken = Some(VK_ESCAPE.0);
                        self.answer(false)?;
                    }
                    VK_TAB => {
                        let _ = chars(self.hwnd);
                        if let Some(c) = &mut self.confirm {
                            c.editing = !c.editing;
                            if c.editing {
                                c.field.select_all();
                            }
                            self.dirty = true;
                        }
                    }
                    _ if editing => {
                        let c = self.confirm.as_mut().unwrap();
                        let ranges = layout.dest_ranges();
                        let mut handled = true;
                        match vk {
                            VK_A if ctrl && !alt => c.field.select_all(),
                            VK_C if ctrl && !alt => {
                                if let Some(text) = c.field.selected_text() {
                                    set_clipboard(self.hwnd, text);
                                }
                            }
                            VK_X if ctrl && !alt => {
                                if let Some(text) = c.field.selected_text().map(str::to_string) {
                                    set_clipboard(self.hwnd, &text);
                                    c.field.delete_selection();
                                    c.error = None;
                                }
                            }
                            VK_V if ctrl && !alt => {
                                if let Some(text) = clipboard_text(self.hwnd) {
                                    let clean: String = text.chars().filter(|&ch| ch >= ' ' && ch != '\x7F').collect();
                                    let room = FIELD.saturating_sub(c.field.text.chars().count());
                                    if room > 0 && !clean.is_empty() {
                                        let clipped: String = clean.chars().take(room).collect();
                                        c.field.insert(&clipped);
                                        c.error = None;
                                    }
                                }
                            }
                            VK_LEFT => c.field.left(ctrl && !alt, shift),
                            VK_RIGHT => c.field.right(ctrl && !alt, shift),
                            VK_UP => {
                                c.field
                                    .move_line(&ranges, -1, shift, |s| self.renderer.measure_confirm(s));
                            }
                            VK_DOWN => {
                                c.field
                                    .move_line(&ranges, 1, shift, |s| self.renderer.measure_confirm(s));
                            }
                            VK_HOME => c.field.home(shift),
                            VK_END => c.field.end(shift),
                            VK_BACK => {
                                if ctrl && !alt {
                                    c.field.backspace_word();
                                } else {
                                    c.field.backspace();
                                }
                                c.error = None;
                            }
                            VK_DELETE => {
                                c.field.delete();
                                c.error = None;
                            }
                            _ => handled = false,
                        }
                        if handled {
                            let _ = chars(self.hwnd);
                            self.dirty = true;
                        }
                    }
                    _ => {
                        let _ = chars(self.hwnd);
                    }
                }
            }
            WM_CHAR if let Some(c) = &mut self.confirm => {
                if c.editing
                    && let Some(ch) = char::from_u32(wparam.0 as u32)
                    && ch >= ' '
                    && ch != '\x7F'
                    && c.field.text.chars().count() < FIELD
                {
                    let mut buf = [0u8; 4];
                    c.field.insert(ch.encode_utf8(&mut buf));
                    c.error = None;
                    self.dirty = true;
                }
            }
            WM_LBUTTONDOWN if self.confirm.is_some() => {
                let (x, y) = point(lparam);
                let layout = self
                    .renderer
                    .confirm_layout(&confirm_view(self.confirm.as_ref().unwrap()));
                match layout.part_at(x, y) {
                    Some(confirm::Part::Field) => {
                        // SAFETY: plain Win32 queries.
                        let (now, gap, shift) = unsafe {
                            (
                                GetMessageTime() as u32,
                                GetDoubleClickTime(),
                                GetKeyState(VK_SHIFT.0 as i32) < 0,
                            )
                        };
                        let c = self.confirm.as_mut().unwrap();
                        c.editing = true;
                        let (prev_t, (px, py), prev_n) = c.click;
                        let near = (x - px).abs() <= 4.0 && (y - py).abs() <= 4.0;
                        let clicks = if !shift && near && now.wrapping_sub(prev_t) <= gap {
                            prev_n % 3 + 1
                        } else {
                            1
                        };
                        c.click = (now, (x, y), clicks);
                        let pos = confirm_field_hit(&self.renderer, &layout, &c.field.text, x, y);
                        match clicks {
                            3 => c.field.select_all(),
                            2 => c.field.select_word(pos),
                            _ => {
                                c.field.set_caret(pos, shift);
                                c.drag = true;
                                // SAFETY: hwnd is this window; capture keeps drag-select moves/release here.
                                unsafe { SetCapture(self.hwnd) };
                            }
                        }
                        self.dirty = true;
                    }
                    Some(confirm::Part::Copy)
                        if self.confirm.as_ref().unwrap().opened.elapsed() >= CONFIRM_WAIT && layout.visible =>
                    {
                        self.answer(true)?
                    }
                    Some(confirm::Part::Copy) => {}
                    Some(confirm::Part::Cancel) => self.answer(false)?,
                    None if layout.contains(x, y) => {
                        if let Some(c) = &mut self.confirm
                            && c.editing
                        {
                            c.editing = false;
                            self.dirty = true;
                        }
                    }
                    None => self.answer(false)?,
                }
            }
            WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT && self.confirm.is_some() => {
                let over = self.confirm.as_ref().is_some_and(|c| c.over_field);
                let cursor = if over { IDC_IBEAM } else { IDC_ARROW };
                // SAFETY: system cursor.
                unsafe { SetCursor(Some(LoadCursorW(None, cursor)?)) };
                return Ok(true);
            }
            WM_MOUSEMOVE if let Some(c) = &self.confirm => {
                let (x, y) = point(lparam);
                let layout = self.renderer.confirm_layout(&confirm_view(c));
                if c.drag {
                    let pos = confirm_field_hit(&self.renderer, &layout, &c.field.text, x, y);
                    if let Some(c) = &mut self.confirm {
                        c.field.set_caret(pos, true);
                        self.dirty = true;
                    }
                } else {
                    let over_field = layout.part_at(x, y) == Some(confirm::Part::Field);
                    if let Some(c) = &mut self.confirm {
                        c.over_field = over_field;
                    }
                    let cursor = if over_field { IDC_IBEAM } else { IDC_ARROW };
                    // SAFETY: system cursor.
                    unsafe { SetCursor(Some(LoadCursorW(None, cursor)?)) };
                }
            }
            WM_LBUTTONUP if let Some(c) = &mut self.confirm => {
                if std::mem::take(&mut c.drag) {
                    // SAFETY: plain call; harmless if not captured.
                    let _ = unsafe { ReleaseCapture() };
                }
            }
            WM_CAPTURECHANGED if let Some(c) = &mut self.confirm => {
                c.drag = false;
            }
            WM_KEYUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MOUSEWHEEL
                if self.confirm.is_some() => {}
            // The paste box takes the keys and clicks: Paste starts focused, Tab/arrows switch,
            // Enter/Space triggers the focused button, Esc or a click outside cancels.
            WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCHAR if self.paste.is_some() => return Ok(false),
            WM_KEYDOWN if let Some(p) = &mut self.paste => {
                let _ = chars(self.hwnd);
                match VIRTUAL_KEY(wparam.0 as u16) {
                    VK_ESCAPE => {
                        self.taken = Some(VK_ESCAPE.0);
                        self.finish_paste(false)?;
                    }
                    VK_TAB | VK_LEFT | VK_RIGHT => {
                        p.focused = match p.focused {
                            paste::Part::Cancel => paste::Part::Paste,
                            paste::Part::Paste => paste::Part::Cancel,
                        };
                        self.dirty = true;
                    }
                    vk @ (VK_RETURN | VK_SPACE) if lparam.0 & (1 << 30) == 0 => {
                        self.taken = Some(vk.0);
                        let ok = p.focused == paste::Part::Paste;
                        self.finish_paste(ok)?;
                    }
                    _ => {}
                }
            }
            WM_LBUTTONDOWN if let Some(p) = &self.paste => {
                let (x, y) = point(lparam);
                let layout = self.renderer.paste_layout(&p.preview);
                match layout.part_at(x, y) {
                    Some(paste::Part::Paste) => self.finish_paste(true)?,
                    Some(paste::Part::Cancel) => self.finish_paste(false)?,
                    None if layout.contains(x, y) => {}
                    None => self.finish_paste(false)?,
                }
            }
            WM_CHAR | WM_KEYUP | WM_MOUSEMOVE | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_RBUTTONDOWN
            | WM_RBUTTONUP | WM_MOUSEWHEEL
                if self.paste.is_some() => {}
            // Editors save in steps; reload once they have been quiet for 200 ms.
            // SAFETY: hwnd is this window; a timer without a callback posts WM_TIMER.
            WM_CONFIG => unsafe {
                SetTimer(Some(self.hwnd), RELOAD_TIMER, 200, None);
            },
            WM_TIMER if wparam.0 == RELOAD_TIMER => {
                // SAFETY: hwnd is this window and the timer is ours.
                // Fails only for a stray WM_TIMER from elsewhere, which is harmless.
                let _ = unsafe { KillTimer(Some(self.hwnd), RELOAD_TIMER) };
                self.reload()?;
            }
            WM_ACTIVATE => {
                self.foreground = (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE;
                if !self.foreground && self.config.0.quick.autohide && self.quick.as_ref().is_some_and(|q| q.shown) {
                    self.quick.as_mut().unwrap().autohid = Some(Instant::now());
                    self.quick_show(false)?;
                }
                if self.foreground {
                    self.flashing = false;
                    self.seen(self.active);
                    self.show_activity()?;
                }
                // Windows still gives the window the keyboard.
                return Ok(false);
            }
            WM_HOTKEY => self.quick_toggle()?,
            WM_TRAY if (lparam.0 & 0xFFFF) as u32 == WM_LBUTTONUP => {
                let autohid = self.quick.as_ref().and_then(|q| q.autohid);
                if autohid.is_none_or(|t| t.elapsed() > Duration::from_millis(300)) {
                    self.quick_toggle()?;
                }
            }
            WM_TIMER if wparam.0 == quick::SLIDE_TIMER => self.quick_step()?,
            WM_TIMER if wparam.0 == COPIED_TIMER => {
                match self.copied {
                    Some((at, fades)) if at.elapsed() < COPIED.0 => {
                        if fades {
                            let elapsed = at.elapsed();
                            let fade_out = COPIED.0.saturating_sub(COPIED.1);
                            let next = if elapsed >= COPIED.1 && elapsed < fade_out {
                                (fade_out - elapsed).as_millis().max(1) as u32
                            } else {
                                16
                            };
                            // SAFETY: hwnd is this window; sleep through the static plateau, 60 Hz on fades.
                            unsafe { SetTimer(Some(self.hwnd), COPIED_TIMER, next, None) };
                        }
                    }
                    _ => {
                        self.copied = None;
                        // SAFETY: hwnd is this window and the timer is ours.
                        let _ = unsafe { KillTimer(Some(self.hwnd), COPIED_TIMER) };
                    }
                }
                self.dirty = true;
            }
            WM_TIMER if wparam.0 == ACTIVITY_HIDE_TIMER => {
                self.activity_hide_pending = false;
                // SAFETY: hwnd is this window and the timer is ours.
                let _ = unsafe { KillTimer(Some(self.hwnd), ACTIVITY_HIDE_TIMER) };
                if self.waiting().is_empty() {
                    self.show_activity_now()?;
                }
            }
            WM_TIMER if wparam.0 == COPY_DONE_TIMER => {
                self.clear_copy_done();
                self.show_activity_now()?;
            }
            WM_ENTERSIZEMOVE => self.sizing = true,
            WM_EXITSIZEMOVE => self.sizing = false,
            WM_TIMER => {
                if self
                    .pane()
                    .shown
                    .as_ref()
                    .and_then(|f| f.cursor)
                    .is_some_and(|c| c.blinking)
                {
                    self.cursor_on = !self.cursor_on;
                    self.dirty = true;
                }
                // The clock moves on with the blink.
                let now = clock();
                if now != self.clock {
                    self.clock = now;
                    self.dirty = true;
                }
                // Catches a frame that arrived while the swap chain was busy and the border has stopped moving.
                if self.sizing && self.dirty {
                    self.draw_if_ready()?;
                }
            }
            WM_MOUSEWHEEL if let Some(keys) = &mut self.keys => {
                let most = self.renderer.keys_layout(&keys.rows).most;
                let notch = f32::from((wparam.0 >> 16) as i16) / 120.0;
                keys.scroll = (keys.scroll - notch * 48.0 * self.dpi as f32 / 96.0).clamp(0.0, most);
                self.dirty = true;
            }
            // The terminal under the palette stays still.
            WM_MOUSEWHEEL if self.palette.is_some() || self.menu.is_some() => {}
            WM_MOUSEWHEEL => {
                // Three rows a notch (120), Ghostty's default; a touchpad's part notches add up until they make a row.
                self.wheel += 3 * i32::from((wparam.0 >> 16) as i16);
                let rows = self.wheel / 120;
                self.wheel %= 120;
                if rows != 0 {
                    // The pane under the mouse scrolls, as in Ghostty; the message gives the point on the screen.
                    let mut at = POINT {
                        x: lparam.0 as i16 as i32,
                        y: (lparam.0 >> 16) as i16 as i32,
                    };
                    // SAFETY: hwnd is this window; ScreenToClient converts the point in place.
                    let _ = unsafe { ScreenToClient(self.hwnd, &mut at) };
                    let (x, y) = (at.x as f32, at.y as f32);
                    let tab = self.tab();
                    let id = tab
                        .layout(self.renderer.content(), self.line())
                        .into_iter()
                        .find(|(_, [l, t, r, b])| (*l..*r).contains(&x) && (*t..*b).contains(&y))
                        .map_or(tab.focused, |(id, _)| id);
                    let pane = tab.panes.iter().find(|p| p.id == id).unwrap();
                    pane.events.send(Event::Wheel(-rows as isize))?;
                }
            }
            WM_CHAR if self.keys.is_some() => self.keys_typed(wparam.0 as u16),
            // Keys that type nothing do nothing in the panel's filter.
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP if self.keys.is_some() => {}
            WM_LBUTTONDOWN if let Some(keys) = &self.keys => {
                let ((x, y), layout) = (point(lparam), self.renderer.keys_layout(&keys.rows));
                let spot = layout.spot(x, y);
                if spot.is_some() || !layout.contains(x, y) {
                    self.keys = None;
                }
                if spot == Some(keys::Spot::Settings) {
                    self.act(Action::OpenConfig)?;
                }
                self.dirty = true;
            }
            WM_MOUSEMOVE if let Some(keys) = &mut self.keys => {
                let (x, y) = point(lparam);
                let hovered = self.renderer.keys_layout(&keys.rows).spot(x, y);
                self.dirty |= keys.hovered != hovered;
                keys.hovered = hovered;
            }
            // The menu takes its keys from WM_KEYDOWN; nothing types while it is open.
            WM_CHAR if self.menu.is_some() => {}
            WM_KEYDOWN if let Some(chosen) = self.menu => {
                let _ = chars(self.hwnd);
                let last = self.menu_layout().1.saturating_sub(1);
                match VIRTUAL_KEY(wparam.0 as u16) {
                    VK_UP => self.menu = Some(chosen.saturating_sub(1)),
                    VK_DOWN => self.menu = Some((chosen + 1).min(last)),
                    VK_RETURN => {
                        self.taken = Some(VK_RETURN.0);
                        self.choose(chosen)?;
                    }
                    VK_ESCAPE => {
                        self.taken = Some(VK_ESCAPE.0);
                        self.menu = None;
                    }
                    _ => return Ok(true),
                }
                self.dirty = true;
            }
            // A click on a row chooses it, and one anywhere else closes the menu, the ˅ included.
            WM_LBUTTONDOWN if self.menu.is_some() => {
                let ((x, y), (layout, rows)) = (point(lparam), self.menu_layout());
                self.menu = None;
                if let Some(i) = layout.row_at(x, y, rows) {
                    self.choose(i)?;
                }
                self.dirty = true;
            }
            // An IME writes where the cursor is.
            WM_IME_STARTCOMPOSITION => {
                self.place_ime();
                return Ok(false);
            }
            WM_CHAR if self.naming.is_some() => self.naming_typed(wparam.0 as u16)?,
            WM_CHAR if self.palette.is_some() => self.palette_typed(wparam.0 as u16)?,
            WM_CHAR if self.pane().search.as_ref().is_some_and(|s| s.focused) => self.search_typed(wparam.0 as u16)?,
            // Alt+R in the find field turns regex on and off.
            WM_SYSCHAR
                if matches!(wparam.0, 0x52 | 0x72)
                    && self.palette.is_none()
                    && self.pane().search.as_ref().is_some_and(|s| s.focused) =>
            {
                self.regex ^= true;
                self.needle()?;
                self.dirty = true;
            }
            WM_CHAR
                if self.palette.is_none()
                    && self.menu.is_none()
                    && self.naming.is_none()
                    && !self.pane().search.as_ref().is_some_and(|s| s.focused)
                    && self.pane().held.is_some() => {}
            WM_CHAR => self.typed(wparam.0 as u16)?,
            WM_KEYDOWN if self.palette.is_some() => {
                let palette = self.palette.as_mut().unwrap();
                let last = palette.commands.len().saturating_sub(1);
                match VIRTUAL_KEY(wparam.0 as u16) {
                    VK_UP => palette.selected = palette.selected.saturating_sub(1),
                    VK_DOWN => palette.selected = (palette.selected + 1).min(last),
                    _ => return Ok(true),
                }
                self.dirty = true;
            }
            // A click on a command runs it, and one outside the panel closes it.
            WM_LBUTTONDOWN if self.palette.is_some() => {
                let (x, y) = point(lparam);
                let palette = self.palette.as_ref().unwrap();
                let (first, shown) = self.view(palette).shown();
                let layout = self.renderer.palette_layout();
                if let Some(row) = layout.row_at(x, y, shown) {
                    let action = palette.commands[first + row].action;
                    self.palette = None;
                    self.act(action)?;
                } else if !layout.contains(x, y, shown) {
                    self.palette = None;
                }
                self.dirty = true;
            }
            // Alt+Enter in the find field copies the full line containing the current match and closes search.
            WM_SYSKEYDOWN
                if VIRTUAL_KEY(wparam.0 as u16) == VK_RETURN
                    && self.palette.is_none()
                    && self.menu.is_none()
                    && self.naming.is_none()
                    && self.pane().search.as_ref().is_some_and(|s| s.focused) =>
            {
                let _ = chars(self.hwnd);
                self.taken = Some(VK_RETURN.0);
                self.copy_match(true)?;
            }
            // Keys that type nothing do nothing in the field; Ctrl+Enter copies the exact match.
            WM_KEYDOWN if self.naming.is_none() && self.pane().search.as_ref().is_some_and(|s| s.focused) => {
                // SAFETY: plain keyboard state query.
                if VIRTUAL_KEY(wparam.0 as u16) == VK_RETURN && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 {
                    let _ = chars(self.hwnd);
                    self.taken = Some(VK_RETURN.0);
                    self.copy_match(false)?;
                }
            }
            WM_MOUSEMOVE if self.drag.is_some() => {
                let ((x, y), n) = (point(lparam), self.drag.unwrap());
                let (room, line) = (self.renderer.content(), self.line());
                let tree = &mut self.tabs[self.active].tree;
                let across = tree.dividers(room, line).get(n).is_some_and(|d| d.across);
                // The line's middle follows the mouse.
                tree.drag(n, room, line, if across { x } else { y } - line / 2.0);
                self.fit(self.active)?;
                self.dirty = true;
            }
            WM_MOUSEMOVE if self.tab_drag.is_some() => {
                let (x, _) = point(lparam);
                let mut drag = self.tab_drag.unwrap();
                if drag.tab >= self.tabs.len() {
                    self.cancel_tab_drag();
                    return Ok(true);
                }
                if !drag.active {
                    // SAFETY: plain metric query.
                    let far = unsafe { GetSystemMetrics(SM_CXDRAG) }.max(4) as f32;
                    if (x - drag.start_x).abs() < far {
                        return Ok(true);
                    }
                    drag.active = true;
                    self.tab_click = (0, usize::MAX);
                    self.chrome.tab = None;
                }
                drag.x = x;
                let strip = self.renderer.tabs_layout(self.tabs.len());
                let left = strip.drag_left(drag.x, drag.grab_x);
                let target = strip.drag_slot(left);
                if target != drag.tab && target < self.tabs.len() {
                    self.move_tab(drag.tab, target)?;
                    drag.tab = target;
                }
                self.tab_drag = Some(drag);
                self.dirty = true;
            }
            WM_MOUSEMOVE => {
                let (x, y) = point(lparam);
                let tab = match self.renderer.tabs_layout(self.tabs.len()).at(x, y) {
                    Some(Spot::Tab(i) | Spot::Close(i)) => Some(i),
                    _ => None,
                };
                if let Some(row) = self.menu.and_then(|_| {
                    let (layout, rows) = self.menu_layout();
                    layout.row_at(x, y, rows)
                }) && self.menu != Some(row)
                {
                    self.menu = Some(row);
                    self.dirty = true;
                }
                let handle = self.divider(lparam);
                let activity_lit = self.activity_at(lparam);
                let lit = match activity_lit {
                    Some(activity::Spot::Tab(i)) if i < self.tabs.len() => Some(i),
                    Some(activity::Spot::Record(i, _, _)) if i < self.tabs.len() && i != self.active => Some(i),
                    _ => None,
                };
                let bar = self.on_bar(x, y).is_some();
                if bar != self.bar {
                    self.bar = bar;
                    self.dirty = true;
                }
                if (tab, lit, activity_lit, handle)
                    != (self.chrome.tab, self.chrome.lit, self.activity_lit, self.handle)
                {
                    (self.chrome.tab, self.chrome.lit, self.activity_lit, self.handle) =
                        (tab, lit, activity_lit, handle);
                    self.dirty = true;
                    // Now, not at the next WM_SETCURSOR, which comes before the move that reaches the divider.
                    // SAFETY: system cursors.
                    unsafe { SetCursor(Some(LoadCursorW(None, self.sizing_cursor().unwrap_or(IDC_IBEAM))?)) };
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: a valid TRACKMOUSEEVENT for this window.
                    unsafe { TrackMouseEvent(&mut track)? };
                }
                self.mouse(msg, wparam, lparam)?;
                return Ok(false);
            }
            WM_MOUSELEAVE => {
                (
                    self.chrome.tab,
                    self.chrome.lit,
                    self.activity_lit,
                    self.handle,
                    self.bar,
                ) = (None, None, None, None, false);
                self.dirty = true;
            }
            // Capture lost without a button-up (a box opening, Alt+Tab) ends the drag too. When ReleaseCapture below
            // sends this, App is borrowed and it gets default handling.
            WM_CAPTURECHANGED if self.held.is_some() => self.held = None,
            WM_CAPTURECHANGED if self.drag.is_some() => {
                self.drag = None;
                self.dirty = true;
            }
            WM_CAPTURECHANGED if self.tab_drag.is_some() => {
                self.tab_drag = None;
                self.dirty = true;
            }
            WM_LBUTTONUP if self.drag.is_some() => {
                self.drag = None;
                self.dirty = true;
                // SAFETY: the capture is this window's, from the click that started the drag.
                unsafe { ReleaseCapture()? };
            }
            WM_LBUTTONUP if self.tab_drag.is_some() => {
                self.tab_drag = None;
                let (x, y) = point(lparam);
                self.chrome.tab = match self.renderer.tabs_layout(self.tabs.len()).at(x, y) {
                    Some(Spot::Tab(i) | Spot::Close(i)) => Some(i),
                    _ => None,
                };
                self.dirty = true;
                // SAFETY: the capture is this window's, from the click that started the tab drag.
                unsafe { ReleaseCapture()? };
            }
            // Over a divider, the arrows that say it can be dragged.
            WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT && self.sizing_cursor().is_some() => {
                // SAFETY: a system cursor.
                unsafe { SetCursor(Some(LoadCursorW(None, self.sizing_cursor().unwrap())?)) };
            }
            WM_LBUTTONDOWN if self.activity_at(lparam).is_some() => match self.activity_at(lparam).unwrap() {
                // A tab that has closed since the line was drawn is gone from it at the next draw.
                activity::Spot::Tab(i) if i < self.tabs.len() => self.show_tab(i)?,
                activity::Spot::Tab(_) => {}
                activity::Spot::Record(tab, pane_id, seq) => self.act_record(tab, pane_id, seq)?,
                activity::Spot::CopyDone => {
                    self.clear_copy_done();
                    self.show_activity_now()?;
                }
                activity::Spot::More(from) => {
                    let waiting = self.waiting();
                    let rest = &waiting[from.min(waiting.len())..];
                    // Cap menu height to fit the window and at most MORE_MENU_CAP rows.
                    let room = self.renderer.content();
                    let row_px = (32.0 * self.dpi as f32 / 96.0).max(1.0);
                    let fit = (((room[3] - room[1]) / row_px).floor() as usize).saturating_sub(2);
                    let cap = fit.clamp(1, MORE_MENU_CAP);
                    let take = if rest.len() > cap {
                        cap.saturating_sub(1).max(1)
                    } else {
                        rest.len()
                    };
                    let mut items: Vec<_> = rest[..take]
                        .iter()
                        .map(|w| {
                            let choice = match w.spot {
                                activity::Spot::Record(tab, pane_id, seq) if w.actionable => {
                                    Choice::Record(tab, pane_id, seq)
                                }
                                activity::Spot::CopyDone => Choice::CopyDone,
                                activity::Spot::Tab(tab) => Choice::Tab(tab),
                                _ => Choice::Note,
                            };
                            (choice, format!("{} · {}", w.name, w.says))
                        })
                        .collect();
                    if rest.len() > take {
                        items.push((Choice::Note, format!("and {} more", rest.len() - take)));
                    }
                    if !items.is_empty() {
                        self.line_menu(activity::Spot::More(from), items);
                    }
                }
                activity::Spot::Keys => {
                    let keys = self.pane().shown.as_ref().and_then(|f| f.keys.clone());
                    let names = keys.as_ref().map_or(&[][..], |k| &k.names);
                    let mut items: Vec<_> = names.iter().map(|n| (Choice::Note, n.clone())).collect();
                    // The script sends at most 8 names.
                    if let Some(k) = &keys
                        && k.count as usize > names.len()
                    {
                        items.push((Choice::Note, format!("and {} more", k.count as usize - names.len())));
                    }
                    self.line_menu(activity::Spot::Keys, items);
                }
                activity::Spot::Clear => {
                    (0..self.tabs.len()).for_each(|i| self.seen(i));
                    for tab in &mut self.tabs {
                        for pane in &mut tab.panes {
                            if let Some(frame) = &pane.shown {
                                pane.hushed = frame.reports;
                            }
                            pane.dismissed.clear();
                        }
                    }
                    self.clear_copy_done();
                    self.show_activity_now()?;
                }
            },
            WM_LBUTTONDOWN if self.strip(lparam).is_some() => match self.strip(lparam).unwrap() {
                // A double-click names it; a drag reorders it.
                Spot::Tab(i) => {
                    // SAFETY: plain queries.
                    let (now, gap) = unsafe { (GetMessageTime() as u32, GetDoubleClickTime()) };
                    let again = self.tab_click.1 == i && now.wrapping_sub(self.tab_click.0) <= gap;
                    self.tab_click = (now, if again { usize::MAX } else { i });
                    self.show_tab(i)?;
                    if again {
                        self.act(Action::PromptTabTitle)?;
                    } else if self.tabs.len() >= 2 {
                        let (x, _) = point(lparam);
                        let strip = self.renderer.tabs_layout(self.tabs.len());
                        self.tab_drag = Some(TabDrag {
                            tab: i,
                            start_x: x,
                            grab_x: x - i as f32 * strip.width,
                            x,
                            active: false,
                        });
                        // SAFETY: hwnd is this window.
                        unsafe { SetCapture(self.hwnd) };
                    }
                }
                Spot::Close(i) => self.close_tab(i)?,
                Spot::New => self.act(Action::NewTab)?,
                // On the default profile, as the + opens.
                Spot::Profiles => {
                    self.menu_left = None;
                    (self.menu, self.palette, self.block) = (Some(self.default_row().unwrap_or(0)), None, None);
                    self.dirty = true;
                }
            },
            WM_MBUTTONDOWN
                if self.tab_drag.is_none()
                    && self.menu.is_none()
                    && self.palette.is_none()
                    && self.keys.is_none()
                    && self.strip(lparam).is_some() =>
            {
                self.middle_strip = true;
                if let Some(Spot::Tab(i) | Spot::Close(i)) = self.strip(lparam) {
                    self.close_tab(i)?;
                }
            }
            WM_MBUTTONUP if self.middle_strip => {
                self.middle_strip = false;
            }
            WM_RBUTTONDOWN if self.tab_drag.is_none() && self.keys.is_none() && self.strip(lparam).is_some() => {
                self.right_strip = true;
                if let Some(Spot::Tab(i) | Spot::Close(i)) = self.strip(lparam) {
                    self.tab_menu(i, point(lparam).0);
                }
            }
            WM_RBUTTONUP if self.right_strip => {
                self.right_strip = false;
            }
            // Right-clicking the titlebar caption (1 tab or empty space beside multiple tabs) opens the profiles & settings menu at the cursor.
            WM_NCRBUTTONDOWN
                if wparam.0 == HTCAPTION as usize
                    && self.quick.is_none()
                    && self.confirm.is_none()
                    && self.paste.is_none()
                    && self.keys.is_none() =>
            {
                let (x, y) = point(lparam);
                let mut pt = POINT {
                    x: x as i32,
                    y: y as i32,
                };
                // SAFETY: hwnd is this window; converts screen coords from WM_NCRBUTTONDOWN to client X.
                let _ = unsafe { ScreenToClient(self.hwnd, &mut pt) };
                self.menu_left = Some((pt.x as f32).max(0.0));
                (self.menu, self.palette, self.block) = (Some(self.default_row().unwrap_or(0)), None, None);
                self.dirty = true;
            }
            WM_NCRBUTTONUP
                if wparam.0 == HTCAPTION as usize
                    && self.quick.is_none()
                    && self.confirm.is_none()
                    && self.paste.is_none()
                    && self.keys.is_none() => {}
            WM_LBUTTONDOWN if self.divider(lparam).is_some() => {
                self.drag = self.divider(lparam);
                // SAFETY: hwnd is this window.
                unsafe { SetCapture(self.hwnd) };
            }
            WM_LBUTTONDOWN if self.on_bar(point(lparam).0, point(lparam).1).is_some() => {
                let row = self.on_bar(point(lparam).0, point(lparam).1).unwrap();
                self.send(Event::Scroll(ScrollViewport::Row(row as usize)))?;
            }
            // A click on another pane gives it the keyboard.
            WM_LBUTTONDOWN if self.other_pane(lparam).is_some() => self.focus(self.other_pane(lparam).unwrap())?,
            WM_LBUTTONDOWN if self.pane().search.is_some() => {
                let (x, y) = point(lparam);
                let layout = self.renderer.find_layout(self.focused_rect());
                self.dirty = true;
                match layout.part_at(x, y) {
                    Some(find::Part::Chip) if self.pane().search.as_ref().unwrap().within => {
                        self.pane_mut().search.as_mut().unwrap().within = false;
                        self.pane().events.send(Event::Find(Find::Within(None)))?;
                        self.needle()?;
                    }
                    Some(find::Part::Field | find::Part::Chip) => {
                        self.pane_mut().search.as_mut().unwrap().focused = true
                    }
                    Some(find::Part::Regex) => {
                        self.regex ^= true;
                        self.needle()?;
                    }
                    Some(find::Part::Next) => self.step(true)?,
                    Some(find::Part::Previous) => self.step(false)?,
                    Some(find::Part::Close) => self.act(Action::EndSearch)?,
                    None if layout.contains(x, y) => {}
                    // A click on the terminal gives it the keyboard back; the bar stays.
                    None => {
                        self.pane_mut().search.as_mut().unwrap().focused = false;
                        return Ok(false);
                    }
                }
            }
            WM_LBUTTONDOWN if self.pane().held.is_some() => {
                let (x, y) = point(lparam);
                let layout = held::Layout::new(self.focused_rect(), self.dpi);
                if let Some(btn) = layout.hit(x, y) {
                    let id = self.tab().focused;
                    self.held_action(id, btn)?;
                } else if !layout.contains(x, y) {
                    self.mouse(msg, wparam, lparam)?;
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP => {
                self.mouse(msg, wparam, lparam)?
            }
            WM_KEYDOWN
                if self.palette.is_none()
                    && self.menu.is_none()
                    && self.naming.is_none()
                    && !self.pane().search.as_ref().is_some_and(|s| s.focused)
                    && self.pane().held.is_some() =>
            {
                let vk = VIRTUAL_KEY(wparam.0 as u16);
                let m = mods();
                let id = self.tab().focused;
                if m == 0 && (vk == VK_RETURN || vk == VK_SPACE) {
                    let _ = chars(self.hwnd);
                    if let Some(btn) = self.pane().held.as_ref().map(|h| h.focused) {
                        self.held_action(id, btn)?;
                    }
                } else if m == 0 && vk == VK_ESCAPE {
                    let _ = chars(self.hwnd);
                    self.held_action(id, held::Button::Close)?;
                } else if m == 0 && vk == VK_E {
                    let _ = chars(self.hwnd);
                    self.held_action(id, held::Button::Edit)?;
                } else if (vk == VK_TAB && (m & !SHIFT) == 0) || ((vk == VK_RIGHT || vk == VK_LEFT) && m == 0) {
                    let _ = chars(self.hwnd);
                    let back = vk == VK_LEFT || (vk == VK_TAB && (m & SHIFT) != 0);
                    if let Some(h) = &mut self.pane_mut().held {
                        h.focused = if back { h.focused.prev() } else { h.focused.next() };
                    }
                    self.dirty = true;
                } else {
                    return self.key(msg, wparam, lparam);
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP
                if self.palette.is_none()
                    && self.menu.is_none()
                    && self.naming.is_none()
                    && !self.pane().search.as_ref().is_some_and(|s| s.focused) =>
            {
                return self.key(msg, wparam, lparam);
            }
            // With an overlay holding the keys, letting go of Alt would start Windows' menu mode, which eats the next
            // keys.
            WM_SYSKEYUP if wparam.0 == VK_MENU.0 as usize => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Runs the action bound to this key with the modifiers now held, if there is one.
    fn shortcut(&mut self, vk: u16) -> Result<bool> {
        if self.confirm.is_some() || self.paste.is_some() {
            return Ok(false);
        }
        let (mods, name, typed) = (mods(), key_name(vk), typed(vk));
        if vk == VK_ESCAPE.0 && mods == 0 && self.pending_drop.take().is_some() {
            self.taken = Some(vk);
            return Ok(true);
        }
        let Some(&(_, action)) = self.config.0.keybinds.iter().find(|(trigger, _)| {
            trigger.mods == mods
                && match trigger.key {
                    Key::Named(n) => Some(n) == name,
                    Key::Char(c) => Some(c) == typed,
                }
        }) else {
            return Ok(false);
        };
        // Esc closes the palette before a search, and reaches the terminal when neither is open.
        let (room, line, focused) = (self.renderer.content(), self.line(), self.tab().focused);
        let performable = match action {
            Action::EndSearch => {
                self.pane().search.is_some() && self.palette.is_none() && self.menu.is_none() && self.keys.is_none()
            }
            Action::CopyToClipboard => self.pane().shown.as_ref().is_some_and(|f| f.selected.is_some()),
            // Without shell integration the key goes to the program (JumpToPrompt has a default binding).
            // User-bound block actions never fall through, so they can't leak CSI-u (e.g. `;6u`) into herdr.
            Action::JumpToPrompt(_) => self.pane().shown.as_ref().is_some_and(|f| !f.marks.is_empty()),
            Action::NextBookmark => self.bookmark(true).is_some(),
            Action::PreviousBookmark => self.bookmark(false).is_some(),
            Action::NextTab | Action::PreviousTab | Action::LastTab => self.tabs.len() > 1,
            Action::GotoTab(n) => usize::from(n) <= self.tabs.len(),
            Action::GotoActivity => self.next_activity().is_some(),
            // The quick terminal has no tabs to name.
            Action::PromptTabTitle => self.quick.is_none(),
            Action::GotoSplit(to) => split::goto(&self.tab().tree.panes(room, line), focused, to).is_some(),
            Action::ResizeSplit(side, pixels) => {
                self.tab().tree.clone().resize(focused, side, pixels.into(), room, line)
            }
            _ => true,
        };
        if !performable {
            return Ok(false);
        }
        self.act(action)?;
        self.taken = Some(vk);
        Ok(true)
    }

    fn act(&mut self, action: Action) -> Result<()> {
        // Anything done closes the menu, which may no longer be under its ˅.
        self.menu = None;
        let page = self.pane().grid.1 as isize;
        let (room, line) = (self.renderer.content(), self.line());
        match action {
            Action::Ignore => {}
            Action::CopyToClipboard => self.send(Event::Copy)?,
            Action::JumpToPrompt(n) => self.send(Event::Scroll(ScrollViewport::DeltaPrompt(n.into())))?,
            Action::SelectCommandOutput => self.send(Event::SelectOutput)?,
            Action::CopyCommand => self.send(Event::Block(None, Block::CopyCommand))?,
            Action::CopyCommandOutput => self.send(Event::Block(None, Block::CopyOutput))?,
            Action::RerunCommand => self.send(Event::Block(None, Block::Rerun))?,
            Action::ToggleBookmark => self.send(Event::Block(None, Block::Bookmark))?,
            Action::NextBookmark | Action::PreviousBookmark => {
                if let Some(row) = self.bookmark(action == Action::NextBookmark) {
                    self.send(Event::Scroll(ScrollViewport::Row(row as usize)))?;
                }
            }
            // SAFETY: hwnd is this window; the paste runs outside the APP borrow, as its question box needs.
            Action::PasteFromClipboard => unsafe { PostMessageW(Some(self.hwnd), WM_PASTE, WPARAM(0), LPARAM(0))? },
            Action::PromptTabTitle if self.quick.is_some() => {}
            Action::PromptTabTitle => {
                (self.palette, self.keys) = (None, None);
                let text = self.tabs[self.active].title().to_string();
                self.naming = Some(Naming {
                    tab: self.active,
                    text,
                    fresh: true,
                });
                self.dirty = true;
            }
            Action::ToggleKeybinds => {
                (self.menu, self.palette) = (None, None);
                if self.keys.take().is_none() {
                    self.keys = Some(Keys {
                        query: String::new(),
                        rows: Vec::new(),
                        scroll: 0.0,
                        hovered: None,
                    });
                    self.filter_keys();
                }
                self.dirty = true;
            }
            Action::ToggleCommandPalette => {
                (self.menu, self.keys) = (None, None);
                if self.palette.take().is_none() {
                    self.palette = Some(Palette {
                        query: String::new(),
                        commands: keybind::commands("", &self.config.0.keybinds, &self.config.0.profiles),
                        selected: 0,
                    });
                }
                self.dirty = true;
            }
            Action::OpenConfig => {
                self.cancel_drop();
                match (&self.settings, &self.config_path) {
                    // SAFETY: a live window of this thread.
                    (Some(settings), _) => unsafe {
                        let _ = SetForegroundWindow(settings.hwnd);
                    },
                    (None, Some(path)) => {
                        let mut s = Settings::open(self.hwnd, path.clone(), &self.config.0)?;
                        for (prof, (headline, detail)) in &self.command_errors {
                            s.set_command_error(prof.clone(), headline.clone(), detail.clone());
                        }
                        self.settings = Some(s);
                    }
                    // Windows always sets LOCALAPPDATA, so there is a config path.
                    (None, None) => {}
                }
            }
            Action::ReloadConfig => {
                self.reload()?;
                // The shortcuts shown may have changed.
                if self.palette.is_some() {
                    self.filter_palette();
                }
                if self.keys.is_some() {
                    self.filter_keys();
                }
            }
            Action::ScrollPageUp => self.send(Event::Scroll(ScrollViewport::Delta(-page)))?,
            Action::ScrollPageDown => self.send(Event::Scroll(ScrollViewport::Delta(page)))?,
            Action::ScrollToTop => self.send(Event::Scroll(ScrollViewport::Top))?,
            Action::ScrollToBottom => self.send(Event::Scroll(ScrollViewport::Bottom))?,
            Action::StartSearch => {
                self.pane_mut()
                    .search
                    .get_or_insert(Search {
                        query: String::new(),
                        focused: true,
                        within: false,
                    })
                    .focused = true;
                self.dirty = true;
            }
            Action::EndSearch => {
                if self.pane_mut().search.take().is_some() {
                    self.pane().events.send(Event::Find(Find::End))?;
                    self.dirty = true;
                }
            }
            Action::NewTab => self.new_tab(self.config.0.default_profile.clone())?,
            Action::NewTabIn(i) => self.new_tab(self.config.0.profiles.get(i).map(|p| p.name.clone()))?,
            Action::CloseTab => self.close_tab(self.active)?,
            Action::NextTab => self.show_tab((self.active + 1) % self.tabs.len())?,
            Action::PreviousTab => self.show_tab((self.active + self.tabs.len() - 1) % self.tabs.len())?,
            Action::LastTab => self.show_tab(self.tabs.len() - 1)?,
            Action::GotoTab(n) => self.show_tab(usize::from(n) - 1)?,
            Action::NewSplit(side) => {
                let tab = &mut self.tabs[self.active];
                tab.zoomed = false;
                tab.tree.split(tab.focused, side, self.next_id);
                let (_, rect) = tab
                    .tree
                    .panes(room, line)
                    .into_iter()
                    .find(|p| p.0 == self.next_id)
                    .unwrap();
                let pane = match self.spawn(rect, self.tab().profile.clone().as_deref(), true) {
                    Ok(pane) => pane,
                    Err(e) => {
                        self.tabs[self.active].tree.remove(self.next_id);
                        return Err(e);
                    }
                };
                let id = pane.id;
                self.tabs[self.active].panes.push(pane);
                self.focus(id)?;
            }
            Action::GotoSplit(to) => {
                if let Some(id) = split::goto(&self.tab().tree.panes(room, line), self.tab().focused, to) {
                    self.focus(id)?;
                }
            }
            Action::ResizeSplit(side, pixels) => {
                let tab = &mut self.tabs[self.active];
                tab.tree.resize(tab.focused, side, pixels.into(), room, line);
                self.fit(self.active)?;
            }
            Action::ToggleSplitZoom => {
                let tab = &mut self.tabs[self.active];
                tab.zoomed = !tab.zoomed && tab.panes.len() > 1;
                self.fit(self.active)?;
            }
            Action::EqualizeSplits => {
                self.tabs[self.active].tree.equalize();
                self.fit(self.active)?;
            }
            Action::CloseSurface => self.close_pane(self.tab().focused)?,
            Action::GotoActivity => {
                if let Some(i) = self.next_activity() {
                    self.show_tab(i)?;
                }
            }
            Action::ToggleQuickTerminal => self.quick_toggle()?,
        }
        self.dirty = true;
        Ok(())
    }

    fn activity_at(&self, lparam: LPARAM) -> Option<activity::Spot> {
        let (x, y) = point(lparam);
        self.renderer.activity_at(x, y)
    }

    fn strip(&self, lparam: LPARAM) -> Option<Spot> {
        let (x, y) = point(lparam);
        self.renderer.tabs_layout(self.tabs.len()).at(x, y)
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn pane(&self) -> &Pane {
        self.tab().pane()
    }

    fn pane_mut(&mut self) -> &mut Pane {
        self.tabs[self.active].pane_mut()
    }

    /// The dividers' width.
    fn line(&self) -> f32 {
        split::widths(self.dpi).0
    }

    fn focused_rect(&self) -> Rect {
        let tab = self.tab();
        let layout = tab.layout(self.renderer.content(), self.line());
        layout.into_iter().find(|p| p.0 == tab.focused).unwrap().1
    }

    /// The row the focused pane's scrollbar goes to for a click at `x`, `y`, if it is near the bar and has a
    /// scrollback to show.
    fn on_bar(&self, x: f32, y: f32) -> Option<u64> {
        let (rect, frame) = (self.focused_rect(), self.pane().shown.as_ref()?);
        let bar = self.renderer.bar(rect);
        let near = (bar.hover..rect[2]).contains(&x) && (rect[1]..rect[3]).contains(&y);
        (near && frame.scroll.0 > frame.scroll.2 && self.palette.is_none() && self.menu.is_none())
            .then(|| bar.row_at(frame.scroll, &frame.marks, y))
    }

    /// The shown tab's divider under the mouse in a client-area mouse message.
    fn divider(&self, lparam: LPARAM) -> Option<usize> {
        let (x, y) = point(lparam);
        let (room, (line, grab)) = (self.renderer.content(), split::widths(self.dpi));
        let tab = self.tab();
        (!tab.zoomed)
            .then(|| split::divider_at(&tab.tree.dividers(room, line), x, y, grab))
            .flatten()
    }

    /// A pane other than the focused one under the mouse.
    fn other_pane(&self, lparam: LPARAM) -> Option<usize> {
        let (x, y) = point(lparam);
        self.pane_at(x, y)
            .map(|(id, _)| id)
            .filter(|&id| id != self.tab().focused)
    }

    /// The shown pane at `x`, `y`, and its place.
    fn pane_at(&self, x: f32, y: f32) -> Option<(usize, Rect)> {
        self.tab()
            .layout(self.renderer.content(), self.line())
            .into_iter()
            .find(|(_, [l, t, r, b])| (*l..*r).contains(&x) && (*t..*b).contains(&y))
    }

    /// A drag of files over the window, or its end: the pane under it gets the drop edge.
    pub(crate) fn drag_over(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        let dropping = at.and_then(|(x, y)| self.pane_at(x, y)).map(|(_, rect)| rect);
        if dropping != self.dropping {
            self.dropping = dropping;
            self.dirty = true;
        }
        Ok(())
    }

    /// Stops any in-flight background `herdr` drop lookup and kills its `ssh.exe` job.
    fn cancel_drop(&mut self) {
        self.pending_drop = None;
    }

    /// Files dropped at `x`, `y`: typed into a local shell, else the box that copies them, else a background
    /// `herdr` pane lookup, else a notice of why not.
    pub(crate) fn dropped(&mut self, (x, y): (f32, f32), paths: Vec<String>) -> Result<()> {
        let Some((id, rect)) = self
            .pane_at(x, y)
            .filter(|_| self.confirm.is_none() && self.paste.is_none() && !paths.is_empty())
        else {
            return Ok(());
        };
        let cell = self.cell_at(id, rect, (x, y));
        self.dispatch_files(id, cell, &paths, None)
    }

    /// Clipboard image saved to a local temp PNG: pastes the local path on a local/WSL pane, or routes through
    /// the focused pane's SSH/`herdr` CWD lookup + confirmation dialog and pastes the uploaded remote path on success.
    fn paste_image(&mut self, temp: TempPaste) -> Result<()> {
        if self.confirm.is_some() || self.paste.is_some() {
            return Ok(());
        }
        let id = self.tab().focused;
        let Some(path_str) = temp.0.as_ref().map(|p| p.to_string_lossy().into_owned()) else {
            return Ok(());
        };
        self.dispatch_files(id, None, &[path_str], Some(temp))
    }

    /// Translates client pixel `(x, y)` inside pane `id`'s `rect` to a grid `(col, row)`.
    fn cell_at(&self, id: usize, rect: Rect, (x, y): (f32, f32)) -> Option<(u32, u32)> {
        let tab = self.tab();
        let frame = tab.panes.iter().find(|p| p.id == id)?.shown.as_ref()?;
        let origin = self.renderer.grid_origin(rect, tab.profile.as_deref());
        let (cw, ch) = self.renderer.cell_size(tab.profile.as_deref());
        if cw == 0 || ch == 0 {
            return None;
        }
        let col_f = ((x - origin[0]) / cw as f32).floor();
        let row_f = ((y - origin[1]) / ch as f32).floor();
        if col_f < 0.0 || row_f < 0.0 {
            return None;
        }
        let (col, row) = (col_f as u32, row_f as u32);
        (col < u32::from(frame.cols) && row < u32::from(frame.rows)).then_some((col, row))
    }

    fn dispatch_files(
        &mut self,
        id: usize,
        cell: Option<(u32, u32)>,
        paths: &[String],
        temp_paste: Option<TempPaste>,
    ) -> Result<()> {
        self.cancel_drop();
        match self.plan(id, cell, paths, temp_paste) {
            Ok(DropAction::Type(text, mut temp)) => {
                if let Some(t) = temp.as_mut() {
                    // Local/WSL pane reads the temp PNG directly, so keep it on disk.
                    t.keep();
                }
                // Only what the terminal thread's end refuses, and its pane is closing then.
                let _ = self
                    .tab()
                    .panes
                    .iter()
                    .find(|p| p.id == id)
                    .unwrap()
                    .events
                    .send(Event::Paste(text));
            }
            Ok(DropAction::Confirm(confirm)) => {
                self.cancel_tab_drag();
                (self.confirm, self.palette, self.menu, self.keys, self.naming) =
                    (Some(confirm), None, None, None, None);
                self.dirty = true;
            }
            Ok(DropAction::Lookup {
                pane,
                sftp,
                host,
                fallback_folder,
                fallback_home,
                files,
                screen,
                cell,
                temp_paste,
            }) => {
                let drop_id = self.next_id;
                self.next_id += 1;
                let stop = Arc::new((AtomicBool::new(false), Mutex::new(None)));
                let result = Arc::new(Mutex::new(None));
                let raw = self.hwnd.0 as isize;
                let (worker_stop, worker_result) = (stop.clone(), result.clone());
                thread::spawn(move || {
                    let Some(lookup) = crate::herdr::folder(&host, &screen, cell, &worker_stop) else {
                        return;
                    };
                    *worker_result.lock().unwrap_or_else(PoisonError::into_inner) = Some(DropPlan {
                        pane,
                        sftp,
                        host,
                        fallback_folder,
                        fallback_home,
                        files,
                        lookup,
                        temp_paste,
                    });
                    // SAFETY: posting to a window that may already be gone only fails, which is harmless.
                    let _ = unsafe { PostMessageW(Some(HWND(raw as _)), WM_DROP_PLAN, WPARAM(drop_id), LPARAM(0)) };
                });
                self.pending_drop = Some(PendingDrop {
                    id: drop_id,
                    pane,
                    stop,
                    result,
                });
            }
            Err(why) => self.tell(self.active, "Not copied", &why)?,
        }
        Ok(())
    }

    /// What a drop or clipboard image paste on pane `id` of the shown tab does, from its files and the place its shell
    /// reported: the paths to type, the box to open, or a background `herdr` lookup.
    fn plan(
        &self,
        id: usize,
        cell: Option<(u32, u32)>,
        paths: &[String],
        temp_paste: Option<TempPaste>,
    ) -> std::result::Result<DropAction, String> {
        let mut files = Vec::new();
        for path in paths {
            if !place::file_ok(path) {
                return Err("Only files on this PC's drives, with names Windows allows, can be copied".into());
            }
            let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{path} can't be read: {e}"))?;
            if meta.file_type().is_symlink() {
                return Err("Symbolic links can't be copied".into());
            }
            if meta.is_dir() {
                return Err("Folders can't be copied yet".into());
            }
            if !meta.is_file() {
                return Err("Only regular files can be copied".into());
            }
            let name = Path::new(path)
                .file_name()
                .map_or(path.clone(), |n| n.to_string_lossy().into_owned());
            files.push(copy::File {
                path: path.clone(),
                name,
                size: meta.len(),
            });
        }
        let tab = self.tab();
        let pane = tab.panes.iter().find(|p| p.id == id).unwrap();
        let shown = pane.shown.as_ref();
        let report = shown.map_or("", |f| &f.folder);
        let names = copy::names();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        // Trusted `ssh` from this computer's PowerShell (`Frame.ran`), else the pane's spawn-time command.
        let ssh = match (pane.shell == Shell::Windows, shown.and_then(|f| f.ran.as_ref())) {
            (true, Some((folder, line))) => (place::place(folder, &names) == Ok(Place::Windows))
                .then(|| place::ssh(line, &names))
                .flatten(),
            (false, None) if pane.shell == Shell::Other => {
                pane.launch.as_deref().and_then(|line| place::ssh(line, &names))
            }
            _ => None,
        };
        let (host, folder, home, ask_herdr) = match (place::place(report, &names), ssh) {
            (Ok(Place::Remote { host, folder }), Some(Ok(trusted))) if place::same_host(&trusted, &host) => {
                (trusted, place::destination(&folder), false, true)
            }
            (Ok(Place::Remote { host, folder }), _) => (host, place::destination(&folder), false, false),
            (_, Some(Ok(trusted))) => (trusted, "./".to_string(), true, true),
            (_, Some(Err(why))) => return Err(why.into()),
            (Ok(Place::Windows), None) => return Ok(DropAction::Type(place::windows_paths(&refs)?, temp_paste)),
            (Ok(Place::Wsl), None) => return Ok(DropAction::Type(place::wsl_paths(&refs), temp_paste)),
            (Err(why), None) => return Err(why.into()),
        };
        let mut lower: Vec<String> = files.iter().map(|f| f.name.to_lowercase()).collect();
        lower.sort_unstable();
        if lower.windows(2).any(|w| w[0] == w[1]) {
            return Err("Two of the files have the same name".into());
        }
        if let Some(c) = tab.copying() {
            return Err(format!("Still copying to {}", c.host));
        }
        let sftp = copy::sftp().ok_or("Windows' OpenSSH client isn't installed")?;
        let lookup_cell = match (cell, temp_paste.is_some()) {
            (Some((col, row)), _) if shown.is_some_and(|f| col < u32::from(f.cols) && row < u32::from(f.rows)) => {
                Some(Some((col, row)))
            }
            (None, true) => Some(None),
            _ => None,
        };
        if let Some(frame) = shown.filter(|f| ask_herdr && f.alt)
            && let Some(cell) = lookup_cell
        {
            return Ok(DropAction::Lookup {
                pane: id,
                sftp,
                host,
                fallback_folder: folder,
                fallback_home: home,
                files,
                screen: screen_snapshot(frame),
                cell,
                temp_paste,
            });
        }
        if files.iter().any(|f| place::batch(&f.path, &folder).is_none()) {
            return Err("A file's path is too long to send".into());
        }
        let initial = if home {
            "~/".to_string()
        } else {
            place::destination(&folder)
        };
        Ok(DropAction::Confirm(Confirm {
            pane: id,
            sftp,
            field: field::Field::new(&initial),
            editing: false,
            drag: false,
            over_field: false,
            click: (0, (0.0, 0.0), 0),
            error: None,
            source: if home {
                confirm::Source::Home
            } else {
                confirm::Source::Shell
            },
            temp_paste,
            host,
            folder,
            rows: files.iter().map(|f| (f.name.clone(), place::size(f.size))).collect(),
            files,
            opened: Instant::now(),
        }))
    }

    /// Closes the drop box; `copy` validates the destination folder and starts the copy on the dropped-on pane's tab.
    fn answer(&mut self, copy: bool) -> Result<()> {
        let Some(mut c) = self.confirm.take() else {
            return Ok(());
        };
        if std::mem::take(&mut c.drag) {
            // SAFETY: plain call; harmless if not captured.
            let _ = unsafe { ReleaseCapture() };
        }
        if copy {
            let folder = match place::parse_user_destination(&c.field.text, c.files.len() == 1) {
                Ok(folder) => folder,
                Err(why) => {
                    c.error = Some(why.into());
                    c.editing = true;
                    self.confirm = Some(c);
                    self.dirty = true;
                    return Ok(());
                }
            };
            if c.files.iter().any(|f| place::batch_target(&f.path, &folder).is_none()) {
                c.error = Some("A file's path is too long to send".into());
                c.editing = true;
                self.confirm = Some(c);
                self.dirty = true;
                return Ok(());
            }
            c.folder = folder;
        }
        self.dirty = true;
        let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.panes.iter().any(|p| p.id == c.pane))
            .filter(|_| copy)
        else {
            return Ok(());
        };
        let id = self.next_id;
        self.next_id += 1;
        let paste_after = c.temp_paste.take().and_then(|temp| {
            let name = c.files.first()?.name.as_str();
            Some((c.pane, place::remote_paste_target(&c.folder, name), temp))
        });
        self.tabs[i].copy = Some(Copy::start(self.hwnd, id, c.sftp, c.host, c.folder, c.files));
        self.tabs[i].paste_after = paste_after;
        self.tabs[i].finished = None;
        self.show_activity()
    }

    /// Pastes `text`: into an active overlay field if one has focus, straight to the pane if safe, or opens the
    /// in-window paste box with Paste focused.
    fn start_paste(&mut self, text: String) -> Result<()> {
        if self.paste_into_field(&text)? {
            return Ok(());
        }
        if kurrilo_vt::paste_is_safe(&text) {
            return self.send(Event::Paste(text));
        }
        self.cancel_drop();
        self.cancel_tab_drag();
        self.paste = Some(PasteConfirm {
            pane: self.tab().focused,
            preview: paste::preview(&text),
            text,
            focused: paste::Part::Paste,
        });
        (self.palette, self.menu, self.keys) = (None, None, None);
        self.dirty = true;
        Ok(())
    }

    /// Closes the paste box; `confirm` sends the text to the pane that asked, if it is still open.
    fn finish_paste(&mut self, confirm: bool) -> Result<()> {
        let Some(p) = self.paste.take() else { return Ok(()) };
        self.dirty = true;
        if confirm && let Some(pane) = self.tabs.iter().flat_map(|t| &t.panes).find(|pane| pane.id == p.pane) {
            let _ = pane.events.send(Event::Paste(p.text));
            self.cursor_on = true;
        }
        Ok(())
    }

    /// A notice from kurrilo itself on tab `i`, shown even on the tab in front.
    fn tell(&mut self, i: usize, title: &str, body: &str) -> Result<()> {
        let tab = &mut self.tabs[i];
        tab.notices = tab.notices.saturating_add(1);
        self.posted += 1;
        tab.at = self.posted;
        tab.notice = Some(Arc::new(Notice::new(title.as_bytes(), body.as_bytes())));
        self.show_activity()
    }

    /// The cursor for the divider hovered or dragged.
    fn sizing_cursor(&self) -> Option<windows::core::PCWSTR> {
        let n = self.drag.or(self.handle)?;
        let across = self
            .tab()
            .tree
            .dividers(self.renderer.content(), self.line())
            .get(n)?
            .across;
        Some(if across { IDC_SIZEWE } else { IDC_SIZENS })
    }

    /// Starts a shell in a new pane sized for `rect`, as `profile` says; with `inherit`, in the focused pane's folder.
    fn spawn(&mut self, rect: Rect, profile: Option<&str>, inherit: bool) -> Result<Pane> {
        self.spawn_from(rect, profile, inherit.then_some(self.active))
    }

    /// Starts a shell in a new pane sized for `rect`, inheriting the working directory of `from_tab` when given.
    fn spawn_from(&mut self, rect: Rect, profile: Option<&str>, from_tab: Option<usize>) -> Result<Pane> {
        let config = self.config.0.profile(profile);
        let shell = shell(&self.config.0.profiles, profile, config.command.as_deref());
        // In the folder the tab's focused pane reported, if it is here and a folder (Ghostty's
        // `window-inherit-working-directory`).
        let computer = std::env::var("COMPUTERNAME").unwrap_or_default();
        let folder = from_tab
            .and_then(|i| self.tabs.get(i))
            .and_then(|t| activity::local_folder(&t.pane().shown.as_ref()?.folder, &computer))
            .filter(|f| fixed(f) && Path::new(f).is_dir())
            .map(PathBuf::from);
        let pane = match Pane::spawn(
            self.hwnd,
            self.next_id,
            self.renderer.grid(rect, profile),
            self.renderer.cell_size(profile),
            config,
            (config.command.as_deref(), shell.clone()),
            folder,
            self.control.as_ref().map(|(s, _)| s.name.as_str()),
        ) {
            Ok(p) => {
                let key = profile.map(str::to_string);
                self.command_errors.remove(&key);
                if let Some(s) = &mut self.settings {
                    s.clear_command_error(&key);
                }
                p
            }
            Err(e) if e.downcast_ref::<Unstarted>().is_some() && config.command.is_some() => {
                let msg = e.to_string();
                let p = Pane::spawn_failed(
                    self.hwnd,
                    self.next_id,
                    self.renderer.grid(rect, profile),
                    self.renderer.cell_size(profile),
                    config,
                    config.command.as_deref().unwrap_or(""),
                    &msg,
                    shell,
                )?;
                self.record_command_error(profile.map(str::to_string), "Couldn't start command".into(), msg);
                p
            }
            Err(e) => return Err(e),
        };
        self.next_id += 1;
        Ok(pane)
    }

    /// Stores a profile command error and forwards it to the Settings window if open.
    fn record_command_error(&mut self, profile: Option<String>, headline: String, detail: String) {
        self.command_errors
            .insert(profile.clone(), (headline.clone(), detail.clone()));
        if let Some(s) = &mut self.settings {
            s.set_command_error(profile, headline, detail);
        }
    }

    /// Handles `WM_EXITED` for pane `id`: holds the pane open with the held-pane footer bar if a custom profile
    /// `command` exited non-zero within 3 seconds of launch, otherwise closes the pane normally.
    fn pane_exited(&mut self, id: usize) -> Result<()> {
        let Some(ti) = self.tabs.iter().position(|t| t.panes.iter().any(|p| p.id == id)) else {
            return Ok(());
        };
        let Some(pi) = self.tabs[ti].panes.iter().position(|p| p.id == id) else {
            return Ok(());
        };
        let hold = {
            let pane = &self.tabs[ti].panes[pi];
            let code = *pane.exit_code.lock().unwrap_or_else(PoisonError::into_inner);
            (pane.launch.is_some() && code != Some(0) && pane.started.elapsed() <= Duration::from_secs(3))
                .then_some(code)
        };
        let Some(code) = hold else {
            return self.close_pane(id);
        };
        let status = match code {
            Some(c) => format!("Exited with code {c}"),
            None => "Command exited unexpectedly".into(),
        };
        let headline = match code {
            Some(c) => format!("Command exited with code {c}"),
            None => "Command exited unexpectedly".into(),
        };
        let profile = self.tabs[ti].profile.clone();
        let detail = {
            let pane = &mut self.tabs[ti].panes[pi];
            if let Some(frame) = pane.latest.lock().unwrap_or_else(PoisonError::into_inner).take() {
                pane.shown = Some(frame);
            }
            pane.pty = None;
            pane.held = Some(HeldPane {
                status,
                focused: held::Button::Retry,
            });
            pane.shown.as_ref().map(first_frame_line).unwrap_or_default()
        };
        self.record_command_error(profile, headline, detail);
        self.dirty = true;
        Ok(())
    }

    /// Executes an action from the held-pane footer bar (`Edit in Settings`, `Retry`, or `Close`).
    fn held_action(&mut self, pane_id: usize, btn: held::Button) -> Result<()> {
        let Some(ti) = self.tabs.iter().position(|t| t.panes.iter().any(|p| p.id == pane_id)) else {
            return Ok(());
        };
        match btn {
            held::Button::Close => self.close_pane(pane_id),
            held::Button::Edit => {
                let profile = self.tabs[ti].profile.clone();
                if self.settings.is_none()
                    && let Some(path) = self.config_path.clone()
                {
                    let mut s = Settings::open(self.hwnd, path, &self.config.0)?;
                    for (prof, (headline, detail)) in &self.command_errors {
                        s.set_command_error(prof.clone(), headline.clone(), detail.clone());
                    }
                    self.settings = Some(s);
                }
                if let Some(s) = &mut self.settings {
                    s.open_profile_command(&self.config.0, profile.as_deref());
                }
                Ok(())
            }
            held::Button::Retry => {
                let profile = self.tabs[ti].profile.clone();
                let (room, line) = (self.renderer.content(), self.line());
                let rect = self.tabs[ti]
                    .layout(room, line)
                    .into_iter()
                    .find(|(id, _)| *id == pane_id)
                    .map_or(room, |(_, r)| r);
                let replacement = self.spawn_from(rect, profile.as_deref(), None)?;
                let new_id = replacement.id;
                let tab = &mut self.tabs[ti];
                if let Some(pi) = tab.panes.iter().position(|p| p.id == pane_id) {
                    tab.panes[pi] = replacement;
                    tab.tree.replace(pane_id, new_id);
                    if tab.focused == pane_id {
                        tab.focused = new_id;
                    }
                }
                self.dirty = true;
                Ok(())
            }
        }
    }

    /// Gives pane `id` of the shown tab the keyboard, out of any zoom.
    fn focus(&mut self, id: usize) -> Result<()> {
        let tab = &mut self.tabs[self.active];
        (tab.focused, tab.zoomed) = (id, false);
        self.handle = None;
        self.fit(self.active)?;
        self.cursor_on = true;
        self.dirty = true;
        self.show_title()
    }

    /// Sizes tab `i`'s shown panes to their places.
    fn fit(&mut self, i: usize) -> Result<()> {
        let (room, line) = (self.renderer.content(), self.line());
        let tab = &mut self.tabs[i];
        let cell = self.renderer.cell_size(tab.profile.as_deref());
        for (id, rect) in tab.layout(room, line) {
            let grid = self.renderer.grid(rect, tab.profile.as_deref());
            let pane = tab.panes.iter_mut().find(|p| p.id == id).unwrap();
            if grid != pane.grid {
                pane.grid = grid;
                if let Some(pty) = &pane.pty {
                    pty.resize(grid.0, grid.1)?;
                }
                pane.events.send(Event::Resize {
                    cols: grid.0,
                    rows: grid.1,
                    cell_width: cell.0,
                    cell_height: cell.1,
                })?;
            }
        }
        Ok(())
    }

    /// Closes pane `id`, ending its shell: the pane after it, else before, gets the keyboard. The last pane closes
    /// its tab.
    fn close_pane(&mut self, id: usize) -> Result<()> {
        let Some(i) = self.tabs.iter().position(|t| t.panes.iter().any(|p| p.id == id)) else {
            return Ok(());
        };
        if self.tabs[i].panes.len() == 1 {
            return self.close_tab(i);
        }
        if self.pending_drop.as_ref().is_some_and(|p| p.pane == id) {
            self.cancel_drop();
        }
        let (room, line) = (self.renderer.content(), self.line());
        let tab = &mut self.tabs[i];
        let order = tab.tree.panes(room, line);
        let k = order.iter().position(|p| p.0 == id).unwrap();
        if tab.focused == id {
            tab.focused = order.get(k + 1).unwrap_or(&order[k.saturating_sub(1)]).0;
        }
        tab.tree.remove(id);
        tab.panes.retain(|p| p.id != id);
        tab.zoomed = false;
        (self.handle, self.drag) = (None, None);
        self.fit(i)?;
        self.dirty = true;
        self.show_title()
    }

    fn quick_toggle(&mut self) -> Result<()> {
        let shown = self.quick.as_ref().is_some_and(|q| q.shown);
        self.quick_show(!shown)
    }

    /// The quick terminal's one tab, with a new shell.
    fn respawn(&mut self) -> Result<()> {
        let profile = self.config.0.default_profile.clone();
        let pane = self.spawn(self.renderer.content(), profile.as_deref(), true)?;
        self.tabs[0] = Tab::new(pane, profile);
        let q = self.quick.as_mut().unwrap();
        (q.spawned, q.ended) = (Instant::now(), false);
        self.show_tab(0)
    }

    /// Slides the quick terminal in, with the keyboard, or away; from where it is, if it is on its way.
    fn quick_show(&mut self, show: bool) -> Result<()> {
        if !self.quick.as_ref().is_some_and(|q| q.shown != show) {
            return Ok(());
        }
        if !show {
            self.cancel_drop();
        }
        // Respawn before showing, so a failed shell doesn't slide in a dead pane.
        if show && self.quick.as_ref().is_some_and(|q| q.ended) {
            self.respawn()?;
        }
        let q = self.quick.as_mut().unwrap();
        let (rect, away) = quick::place(&self.config.0);
        let from = match q.slide {
            Some(_) => window_rect(self.hwnd)?,
            None if show => away,
            None => rect,
        };
        (q.shown, q.slide) = (show, Some((Instant::now(), from, if show { rect } else { away })));
        // SAFETY: hwnd is this window; a timer without a callback posts WM_TIMER.
        unsafe {
            if show {
                SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    from[0],
                    from[1],
                    from[2] - from[0],
                    from[3] - from[1],
                    SWP_SHOWWINDOW | SWP_NOACTIVATE,
                )?;
                quick::take_keyboard(self.hwnd);
            }
            SetTimer(Some(self.hwnd), quick::SLIDE_TIMER, 10, None);
        }
        if show {
            // The activation came while App was busy, so it is taken here.
            (self.foreground, self.flashing) = (true, false);
            self.seen(self.active);
            self.show_activity()?;
        }
        // Its size may be new (the config, or the monitor): SetWindowPos's WM_SIZE found App busy.
        self.resize()
    }

    /// A step of the slide: 0.2 s, easing out.
    fn quick_step(&mut self) -> Result<()> {
        let Some((start, from, to)) = self.quick.as_ref().and_then(|q| q.slide) else {
            return Ok(());
        };
        let t = (start.elapsed().as_secs_f32() / 0.2).min(1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        let at = |i: usize| from[i] + ((to[i] - from[i]) as f32 * eased).round() as i32;
        // SAFETY: hwnd is this window; the timer is ours.
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                at(0),
                at(1),
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )?;
            if t >= 1.0 {
                let _ = KillTimer(Some(self.hwnd), quick::SLIDE_TIMER);
                let q = self.quick.as_mut().unwrap();
                q.slide = None;
                if !q.shown {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                    self.foreground = false;
                }
            }
        }
        Ok(())
    }

    /// A command from the tray menu.
    fn tray_command(&mut self, chosen: usize) -> Result<()> {
        match chosen {
            quick::SHOW => self.quick_show(true)?,
            quick::NEW_WINDOW => drop(std::process::Command::new(std::env::current_exe()?).spawn()?),
            quick::SETTINGS => self.act(Action::OpenConfig)?,
            // Over the quick terminal, the window the tray belongs to.
            quick::KEYS => {
                self.quick_show(true)?;
                if self.keys.is_none() {
                    self.act(Action::ToggleKeybinds)?;
                }
            }
            // SAFETY: hwnd is this window. Posted: destroying it drops App, which this still holds.
            quick::QUIT => unsafe { PostMessageW(Some(self.hwnd), WM_QUIT_QUICK, WPARAM(0), LPARAM(0))? },
            _ => {}
        }
        Ok(())
    }

    /// Opens a tab of `profile` after the shown one.
    fn new_tab(&mut self, profile: Option<String>) -> Result<()> {
        // The quick terminal has one tab, with no strip to show others.
        if self.quick.is_some() {
            return Ok(());
        }
        let pane = self.spawn(self.renderer.content(), profile.as_deref(), true)?;
        self.tabs.insert(self.active + 1, Tab::new(pane, profile));
        self.show_tab(self.active + 1)
    }

    /// Duplicates tab `i` (same profile and working directory) right after it.
    fn duplicate_tab(&mut self, i: usize) -> Result<()> {
        if self.quick.is_some() || i >= self.tabs.len() {
            return Ok(());
        }
        let profile = self.tabs[i].profile.clone();
        let pane = self.spawn_from(self.renderer.content(), profile.as_deref(), Some(i))?;
        self.tabs.insert(i + 1, Tab::new(pane, profile));
        self.show_tab(i + 1)
    }

    /// Answers a script's request, unless its client has given up; a pane's own goes on to its terminal.
    /// Nothing here may fail kurrilo: every error is the answer.
    fn control_request(&mut self, Request { what, deadline, reply }: Request) {
        if Instant::now() >= deadline {
            return;
        }
        let answer = match what {
            What::List => Ok(self.list()),
            What::Open(side, profile) => self.open(side, profile).map(|id| format!("{id}\n")),
            What::Pane(id, ask) => match self.tabs.iter().flat_map(|t| &t.panes).find(|p| p.id == id) {
                Some(pane) => {
                    let _ = pane
                        .events
                        .send(Event::Control(kurrilo_vt::Asked { ask, deadline, reply }));
                    return;
                }
                None => Err("no such pane".into()),
            },
        };
        let _ = reply.send(answer);
    }

    /// A line per pane, in tab order: id, tab, focused or `-`, columns, rows, profile or `-`, title, and the folder
    /// its shell last reported; tab-separated, control characters in what programs wrote made spaces.
    fn list(&self) -> String {
        let clean = |s: &str| {
            s.chars()
                .map(|c| if kurrilo_vt::shown(c) { c } else { ' ' })
                .collect::<String>()
        };
        let mut out = String::new();
        for (n, tab) in self.tabs.iter().enumerate() {
            for p in &tab.panes {
                let focused = if n == self.active && tab.focused == p.id {
                    "focused"
                } else {
                    "-"
                };
                let (title, folder) = p
                    .shown
                    .as_ref()
                    .map_or(("", ""), |f| (f.title.as_str(), f.pwd.as_str()));
                let profile = clean(tab.profile.as_deref().unwrap_or("-"));
                out += &format!(
                    "{}\t{}\t{focused}\t{}\t{}\t{profile}\t{}\t{}\n",
                    p.id,
                    n + 1,
                    p.grid.0,
                    p.grid.1,
                    clean(title),
                    clean(folder)
                );
            }
        }
        out
    }

    /// Opens a tab of `profile`, or splits the shown tab's focused pane toward `side` with the tab's profile, as a
    /// script asked; in the profile's own folder, as a script's request has no pane of its own. The new pane's id.
    fn open(&mut self, side: Option<keybind::Side>, profile: Option<String>) -> std::result::Result<usize, String> {
        if self.tabs.iter().map(|t| t.panes.len()).sum::<usize>() >= 64 {
            return Err("the window has 64 panes already".into());
        }
        let id = self.next_id;
        match side {
            None => {
                if profile
                    .as_ref()
                    .is_some_and(|p| !self.config.0.profiles.iter().any(|q| q.name == *p))
                {
                    return Err("no such profile".into());
                }
                let pane = self
                    .spawn(self.renderer.content(), profile.as_deref(), false)
                    .map_err(|e| e.to_string())?;
                self.tabs.insert(self.active + 1, Tab::new(pane, profile));
                self.show_tab(self.active + 1).map_err(|e| e.to_string())?;
            }
            Some(side) => {
                let (room, line) = (self.renderer.content(), self.line());
                let tab = &mut self.tabs[self.active];
                tab.zoomed = false;
                tab.tree.split(tab.focused, side, id);
                let rect = tab.tree.panes(room, line).into_iter().find(|p| p.0 == id).map(|p| p.1);
                let profile = tab.profile.clone();
                let pane = rect
                    .ok_or_else(|| "no room".to_owned())
                    .and_then(|rect| self.spawn(rect, profile.as_deref(), false).map_err(|e| e.to_string()));
                match pane {
                    Ok(pane) => self.tabs[self.active].panes.push(pane),
                    Err(e) => {
                        self.tabs[self.active].tree.remove(id);
                        return Err(e);
                    }
                }
                self.focus(id).map_err(|e| e.to_string())?;
            }
        }
        Ok(id)
    }

    fn apply_backdrop(&self) {
        if !self.composition {
            return;
        }
        let profile = self.config.0.profile(self.tabs[self.active].profile.as_deref());
        quick::backdrop(
            self.hwnd,
            profile.background,
            profile.background_opacity,
            profile.background_blur,
            self.quick.is_some(),
        );
    }

    fn show_tab(&mut self, i: usize) -> Result<()> {
        self.cancel_drop();
        self.cancel_tab_drag();
        self.active = i;
        self.apply_backdrop();
        self.seen(i);
        self.show_activity()?;
        // Its entry has gone from under the mouse; the next move lights what is there now.
        (self.handle, self.drag, self.chrome.lit, self.activity_lit) = (None, None, None, None);
        TABS.store(self.tabs.len(), Ordering::Relaxed);
        self.cursor_on = true;
        self.dirty = true;
        self.show_title()
    }

    /// Ends an active tab drag and releases mouse capture, if any.
    fn cancel_tab_drag(&mut self) {
        if self.tab_drag.take().is_some() {
            // SAFETY: releasing our own tab-drag capture.
            let _ = unsafe { ReleaseCapture() };
            self.dirty = true;
        }
    }

    /// Moves tab `from` to slot `to` in the strip, keeping active and activity indices in sync.
    fn move_tab(&mut self, from: usize, to: usize) -> Result<()> {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return Ok(());
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = tabs::remap_index(self.active, from, to);
        if let Some(done) = &mut self.copy_done {
            done.tab = tabs::remap_index(done.tab, from, to);
        }
        self.chrome.lit = None;
        self.activity_lit = None;
        self.show_activity()
    }

    /// Closes tab `i`, ending its shell; the tab to its right takes its place. Closing the last closes the window.
    fn close_tab(&mut self, i: usize) -> Result<()> {
        self.cancel_tab_drag();
        // Closing the last tab closes the window, which asks itself.
        if let Some(c) = self.tabs[i].copying().filter(|_| self.tabs.len() > 1) {
            // SAFETY: hwnd is this window; the question runs outside the APP borrow.
            unsafe { PostMessageW(Some(self.hwnd), WM_ASK, WPARAM(c.id), LPARAM(0))? };
            return Ok(());
        }
        if self
            .pending_drop
            .as_ref()
            .is_some_and(|p| self.tabs[i].panes.iter().any(|pane| pane.id == p.pane))
        {
            self.cancel_drop();
        }
        // The quick terminal's last tab gives way to a fresh one, and it hides.
        if let Some(q) = self.quick.as_mut().filter(|_| self.tabs.len() == 1) {
            q.ended = true;
            // It hides even when the fresh one wouldn't start.
            let fresh = if q.spawned.elapsed() > Duration::from_secs(1) {
                self.respawn()
            } else {
                Ok(())
            };
            self.quick_show(false)?;
            return fresh;
        }
        if self.tabs.len() == 1 {
            // SAFETY: hwnd is this window. Posted: closing destroys App, which this message still holds.
            unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))? };
            return Ok(());
        }
        self.tabs.remove(i);
        (self.menu, self.naming) = (None, None);
        self.show_activity()?;
        // The mouse is over a different tab now, or none; the next move says which.
        (self.chrome.tab, self.chrome.lit, self.activity_lit) = (None, None, None);
        let active = if i < self.active { self.active - 1 } else { self.active };
        self.show_tab(active.min(self.tabs.len() - 1))
    }

    /// Takes a pane's news in tab `i`: unless you are looking at that tab, it waits on the tab and the activity line, a
    /// bell beeps and the taskbar flashes, as the config allows.
    fn news(&mut self, i: usize, rang: u64, posted: u64, notice: Option<Arc<Notice>>) -> Result<()> {
        let config = self.conf(i);
        let features = config.bell_features;
        let posted = if config.desktop_notifications { posted } else { 0 };
        if (rang == 0 && posted == 0) || (i == self.active && self.foreground) {
            return Ok(());
        }
        if rang > 0 && features.system && self.beeped.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.beeped = Some(Instant::now());
            // SAFETY: plays the default sound asynchronously; failing to is harmless.
            let _ = unsafe { MessageBeep(MB_OK) };
        }
        if features.attention {
            self.flash();
        }
        let tab = &mut self.tabs[i];
        if features.title {
            tab.bells = tab.bells.saturating_add(rang.try_into().unwrap_or(u32::MAX));
        }
        if posted > 0 {
            tab.notices = tab.notices.saturating_add(posted.try_into().unwrap_or(u32::MAX));
            tab.notice = notice;
        }
        self.posted += 1;
        tab.at = self.posted;
        self.show_activity()
    }

    /// Flashes the taskbar button until the window is used, unless it is in use.
    fn flash(&mut self) {
        if !self.foreground && !self.flashing {
            self.flashing = true;
            let flash = FLASHWINFO {
                cbSize: size_of::<FLASHWINFO>() as u32,
                hwnd: self.hwnd,
                dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                ..Default::default()
            };
            // SAFETY: hwnd is this window; the flash stops when it comes to the front. The result is only whether it
            // was already highlighted.
            let _ = unsafe { FlashWindowEx(&flash) };
        }
    }

    /// Follows tab `i`'s job and `ended`, a command that has just ended in it: a job that ends out of sight waits on
    /// the line as done, or failed if its program says so or its last report was an error, and so does a command that
    /// fails or ran 10 seconds or more; a new job clears that. A program that comes to need you flashes the
    /// taskbar.
    fn job(&mut self, i: usize, ended: Option<&Finished>) -> Result<()> {
        let away = !(i == self.active && self.foreground);
        let unseen = self.conf(i).activity_progress && away;
        let attention = self.conf(i).bell_features.attention;
        let tab = &mut self.tabs[i];
        // Tab-level alerts track unnamed (root) OSC 7501 status; named OSC 7501 records are surfaced independently in
        // `waiting` so they never duplicate tab alerts or wipe `tab.finished`.
        let (now, doing, reports) = (
            tab.root_progress(),
            tab.root_status().map(|s| s.doing),
            tab.root_reports(),
        );
        let (was, said, heard) = (
            std::mem::replace(&mut tab.was, now),
            std::mem::replace(&mut tab.said, doing),
            std::mem::replace(&mut tab.heard, reports),
        );
        let blocked = matches!(doing, Some(Doing::Blocked(_)));
        let end = |failed| match failed {
            true => Some((State::Failed, "failed".to_string())),
            false => Some((State::Done, "finished".to_string())),
        };
        let finished = if now.is_some() || blocked {
            Some(None)
        } else if unseen && reports != heard && matches!(doing, Some(Doing::Error | Doing::Done)) {
            Some(end(doing == Some(Doing::Error)))
        } else if let Some(was) = was
            // A program's own job that stopped without saying how (killed, at a new prompt) didn't finish.
            && unseen
            && !matches!(said, Some(Doing::Working(_)))
        {
            Some(end(was.error))
        } else if let Some(ended) = ended
            && away
            && (ended.exit.is_some_and(|e| e != 0) || ended.took >= Duration::from_secs(10))
        {
            Some(Some(match marks::ended(ended) {
                (Some(exit), _) => (State::Failed, format!("failed, {exit}")),
                (None, took) => (State::Done, format!("finished after {took}")),
            }))
        } else {
            None
        };
        let asks = blocked && !matches!(said, Some(Doing::Blocked(_)));
        let news = matches!(finished, Some(Some(_)));
        if let Some(finished) = finished {
            tab.finished = finished;
        }
        if asks || news {
            self.posted += 1;
            tab.at = self.posted;
        }
        if asks && attention {
            self.flash();
        }
        self.show_activity()
    }

    /// Clears tab `i`'s ephemeral tab-level news: you are looking at it. Named OSC 7501 records are NOT cleared here
    /// (only by explicit `×` or clicking an active-tab Done/Error entry).
    fn seen(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        (tab.bells, tab.notices, tab.notice, tab.finished) = (0, 0, None, None);
        tab.hushed = tab.root_reports();
        if tab.copy.as_ref().is_some_and(|c| c.told) {
            tab.copy = None;
        }
    }

    /// Tab `i`'s tab-level entry on the activity line (unnamed OSC 7501, notices, bells, OSC 133 finished).
    fn state(&self, i: usize) -> Option<State> {
        let (tab, on) = (&self.tabs[i], self.conf(i).activity_progress);
        let count = tab.bells.saturating_add(tab.notices);
        let blocked = matches!(tab.root_status(), Some(s) if matches!(s.doing, Doing::Blocked(_)));
        if blocked && i != self.active && tab.root_reports() != tab.hushed {
            Some(State::Blocked)
        } else if tab.notices > 0 {
            Some(State::Notice(count))
        } else if tab.bells > 0 {
            Some(State::Bell(count))
        } else if let Some((state, _)) = &tab.finished {
            Some(*state)
        } else if i != self.active && on {
            tab.root_progress().map(|p| {
                if p.error {
                    State::Error(p.percent)
                } else {
                    State::Running(p.percent)
                }
            })
        } else {
            None
        }
    }

    /// Tab `i`'s tab-strip icon rollup across unnamed + named OSC 7501 records (highest urgency wins:
    /// Blocked -> Failed/Error -> Working -> Done).
    fn tab_state(&self, i: usize) -> Option<State> {
        let on = self.conf(i).activity_progress;
        let tab = &self.tabs[i];
        let mut best = self.state(i);
        let rank = |s: State| match s {
            State::Blocked => 0,
            State::Notice(_) | State::Bell(_) => 1,
            State::Failed | State::Error(_) => 2,
            State::Running(_) => 3,
            State::Done => 4,
        };
        let mut consider = |candidate: State| {
            if best.is_none_or(|b| rank(candidate) < rank(b)) {
                best = Some(candidate);
            }
        };
        for pane in &tab.panes {
            if pane.held.is_some() {
                consider(State::Failed);
            }
            let Some(frame) = &pane.shown else { continue };
            for r in frame.statuses.iter() {
                if matches!(r.doing, Doing::Working(_)) {
                    if on {
                        consider(State::Running(match r.doing {
                            Doing::Working(p) => p,
                            _ => None,
                        }));
                    }
                    continue;
                }
                if r.seq <= pane.hushed || pane.dismissed.contains(&r.seq) {
                    continue;
                }
                match r.doing {
                    Doing::Blocked(_) => consider(State::Blocked),
                    Doing::Error if on => consider(State::Failed),
                    Doing::Done if on => consider(State::Done),
                    _ => {}
                }
            }
        }
        best
    }

    /// Tab `i`'s name on the activity line, cut to 24 characters: a copy's, else its title.
    fn line_name(&self, i: usize) -> String {
        let t = &self.tabs[i];
        let title = match &t.copy {
            Some(c) => match c.progress() {
                Some((_, file)) => format!("copying {file}"),
                None => format!("copy to {}", c.host),
            },
            None => t.title().to_string(),
        };
        let mut name: String = title.chars().take(24).collect();
        if name.len() < title.len() {
            name.push('…');
        }
        name
    }

    /// Why tab `i` needs you, as its entry on the activity line says.
    fn says(&self, i: usize, state: State) -> String {
        let tab = &self.tabs[i];
        match state {
            State::Blocked => doing_says(tab.root_status().map(|s| s.doing)).into(),
            // The newest notice's title, else its text.
            State::Notice(_) => match tab.notice.as_deref() {
                Some(n) if !n.title.is_empty() => n.title.clone(),
                Some(n) if !n.body.is_empty() => n.body.clone(),
                _ => "sent a notice".into(),
            },
            State::Bell(_) => "rang the bell".into(),
            _ => tab.finished.as_ref().map_or(String::new(), |f| f.1.clone()),
        }
    }

    /// Opens the right-click context menu for tab `i` at client `x`.
    fn tab_menu(&mut self, i: usize, x: f32) {
        if i >= self.tabs.len() {
            return;
        }
        let items = vec![
            (Choice::RenameTab(i), "Rename tab".into()),
            (Choice::DuplicateTab(i), "Duplicate tab".into()),
            (Choice::CloseTab(i), "Close tab".into()),
        ];
        let shortcuts = self
            .config
            .0
            .keybinds
            .iter()
            .find(|(_, a)| *a == Action::CloseTab)
            .map(|(t, _)| (2, keybind::label(t)))
            .into_iter()
            .collect();
        self.block = Some(Opened {
            pane: self.pane().id,
            id: 0,
            items,
            shortcuts,
            layout: self.renderer.tab_menu_layout(x),
            bar: None,
        });
        (self.menu, self.palette) = (Some(0), None);
        self.dirty = true;
    }

    /// Opens the list of `items` that a spot on the activity line shows.
    fn line_menu(&mut self, spot: activity::Spot, items: Vec<(Choice, String)>) {
        if let Some(layout) = self.renderer.line_menu(spot, items.len()) {
            let (pane, shortcuts, bar) = (self.pane().id, Vec::new(), None);
            self.block = Some(Opened {
                pane,
                id: 0,
                items,
                shortcuts,
                layout,
                bar,
            });
            (self.menu, self.palette) = (Some(0), None);
        }
        self.dirty = true;
    }

    /// The open menu's place and rows.
    fn menu_layout(&self) -> (menu::Layout, usize) {
        match &self.block {
            Some(b) => (b.layout, b.items.len()),
            None => {
                // The profiles, then a line and Settings and the shortcuts.
                let n = self.config.0.profiles.len();
                let mut layout = match self.menu_left {
                    Some(x) => self.renderer.tab_menu_layout(x),
                    None => self.renderer.menu_layout(self.tabs.len()),
                };
                layout.gap = (n > 0).then_some(n);
                (layout, n + EXTRAS.len())
            }
        }
    }

    /// Does the open menu's row `i`.
    fn choose(&mut self, i: usize) -> Result<()> {
        self.menu = None;
        let Some(b) = &self.block else {
            let n = self.config.0.profiles.len();
            return self.act(
                EXTRAS
                    .get(i.wrapping_sub(n))
                    .map_or(Action::NewTabIn(i), |&(_, action)| action),
            );
        };
        match (b.id, b.items.get(i).map(|&(c, _)| c)) {
            (id, Some(Choice::Block(act))) if b.pane == self.pane().id => self.send(Event::Block(Some(id), act)),
            // The focus moved to another pane while the menu was open.
            (id, Some(Choice::FindIn)) if b.pane == self.pane().id => {
                self.act(Action::StartSearch)?;
                self.pane_mut().search.as_mut().unwrap().within = true;
                self.pane().events.send(Event::Find(Find::Within(Some(id))))?;
                self.needle()
            }
            (_, Some(Choice::Block(_)) | Some(Choice::FindIn)) => Ok(()),
            (_, Some(Choice::Copy)) => self.act(Action::CopyToClipboard),
            (_, Some(Choice::Paste)) => self.act(Action::PasteFromClipboard),
            (_, Some(Choice::Tab(i))) if i < self.tabs.len() => self.show_tab(i),
            (_, Some(Choice::Record(tab, pane_id, seq))) => self.act_record(tab, pane_id, seq),
            (_, Some(Choice::CopyDone)) => {
                self.clear_copy_done();
                self.show_activity_now()
            }
            (_, Some(Choice::RenameTab(i))) if i < self.tabs.len() => {
                self.show_tab(i)?;
                self.act(Action::PromptTabTitle)
            }
            (_, Some(Choice::DuplicateTab(i))) if i < self.tabs.len() => self.duplicate_tab(i),
            (_, Some(Choice::CloseTab(i))) if i < self.tabs.len() => self.close_tab(i),
            (
                _,
                Some(
                    Choice::Tab(_)
                    | Choice::RenameTab(_)
                    | Choice::DuplicateTab(_)
                    | Choice::CloseTab(_)
                    | Choice::Note,
                )
                | None,
            ) => Ok(()),
        }
    }

    /// The menu for the command under (`x`, `y`) in the focused pane, if the shell marked its prompt.
    fn block_at(&self, x: f32, y: f32) -> Option<Opened> {
        let (rect, profile) = (self.focused_rect(), self.tab().profile.as_deref());
        let frame = self.pane().shown.as_ref()?;
        let ([_, top], (_, cell)) = (
            self.renderer.grid_origin(rect, profile),
            self.renderer.cell_size(profile),
        );
        let (cell, (total, first, _)) = (cell as f32, frame.scroll);
        let row = first + ((y - top) / cell).max(0.0) as u64;
        let i = frame.marks.iter().rposition(|m| m.row <= row)?;
        let (mark, end) = (frame.marks[i], frame.marks.get(i + 1).map_or(total, |m| m.row));
        let mut items = Vec::new();
        mark.line
            .then(|| items.push((Choice::Block(Block::CopyCommand), "Copy Command")));
        mark.ran
            .then(|| items.push((Choice::Block(Block::CopyOutput), "Copy Output")));
        mark.rerun.then(|| items.push((Choice::Block(Block::Rerun), "Rerun")));
        mark.ran.then(|| items.push((Choice::FindIn, "Find in Output…")));
        let bookmark = if mark.bookmarked { "Remove Bookmark" } else { "Bookmark" };
        items.push((Choice::Block(Block::Bookmark), bookmark));
        let gap = items.len();
        frame.selected.is_some().then(|| items.push((Choice::Copy, "Copy")));
        items.push((Choice::Paste, "Paste"));
        let shortcut = |action| {
            self.config
                .0
                .keybinds
                .iter()
                .find(|(_, a)| *a == action)
                .map(|(t, _)| keybind::label(t))
        };
        let shortcuts = items
            .iter()
            .enumerate()
            .filter_map(|(i, &(choice, _))| {
                let action = match choice {
                    Choice::Block(Block::CopyCommand) => Action::CopyCommand,
                    Choice::Block(Block::CopyOutput) => Action::CopyCommandOutput,
                    Choice::Block(Block::Rerun) => Action::RerunCommand,
                    Choice::Block(Block::Bookmark) => Action::ToggleBookmark,
                    Choice::FindIn
                    | Choice::Tab(_)
                    | Choice::Record(..)
                    | Choice::CopyDone
                    | Choice::RenameTab(_)
                    | Choice::DuplicateTab(_)
                    | Choice::CloseTab(_)
                    | Choice::Note => {
                        return None;
                    }
                    Choice::Copy => Action::CopyToClipboard,
                    Choice::Paste => Action::PasteFromClipboard,
                };
                Some((i, shortcut(action)?))
            })
            .collect();
        let room = self.renderer.content();
        let layout = menu::Layout::at(self.dpi, [x, y], [room[2], room[3]], items.len(), Some(gap));
        let at = |row: u64| (top + (row as f32 - first as f32) * cell).clamp(rect[1], rect[3]);
        let dips = (self.dpi as f32 / 96.0).round();
        let bar = [rect[0] + dips, at(mark.row), rect[0] + 4.0 * dips, at(end)];
        Some(Opened {
            pane: self.pane().id,
            id: mark.id,
            items: items.into_iter().map(|(c, name)| (c, name.into())).collect(),
            shortcuts,
            layout,
            bar: Some(bar),
        })
    }

    /// The first bookmarked command's row after the view's top, or before it.
    fn bookmark(&self, next: bool) -> Option<u64> {
        let frame = self.pane().shown.as_ref()?;
        let mut rows = frame.marks.iter().filter(|m| m.bookmarked).map(|m| m.row);
        match next {
            true => rows.find(|&r| r > frame.scroll.1),
            false => rows.rfind(|&r| r < frame.scroll.1),
        }
    }

    /// The default profile's row in the profile menu.
    fn default_row(&self) -> Option<usize> {
        let config = &self.config.0;
        config
            .profiles
            .iter()
            .position(|p| Some(&p.name) == config.default_profile.as_ref())
    }

    /// Tab `i`'s config: its profile's.
    fn conf(&self, i: usize) -> &Config {
        self.config.0.profile(self.tabs[i].profile.as_deref())
    }

    /// Handles clicking a named OSC 7501 entry: resolves its tab by unique `pane_id`, switches to that tab if
    /// background, or dismisses a Done/Error entry on the active tab after verifying `seq`.
    fn act_record(&mut self, _tab: usize, pane_id: usize, seq: u64) -> Result<()> {
        let Some(tab) = self.tabs.iter().position(|t| t.panes.iter().any(|p| p.id == pane_id)) else {
            return Ok(());
        };
        if tab != self.active {
            return self.show_tab(tab);
        }
        if let Some(pane) = self.tabs[tab].panes.iter_mut().find(|p| p.id == pane_id)
            && pane.shown.as_ref().is_some_and(|f| {
                f.statuses
                    .iter()
                    .any(|r| r.seq == seq && matches!(r.doing, Doing::Error | Doing::Done))
            })
        {
            pane.dismissed.insert(seq);
            self.show_activity()?;
        }
        Ok(())
    }

    /// Shows a green `✓` copy-success confirmation on the activity line for 5 s (or until clicked / `×`).
    fn note_copied(&mut self, tab: usize, name: String, says: String) -> Result<()> {
        self.set_copy_note(tab, name, says, false)
    }

    /// Shows a red copy-failure notice on the activity line for 10 s (survives `WM_ACTIVATE` when returning from
    /// Explorer's dialog).
    fn note_copy_failed(&mut self, tab: usize, name: String, says: String) -> Result<()> {
        self.set_copy_note(tab, name, says, true)
    }

    fn set_copy_note(&mut self, tab: usize, name: String, says: String, failed: bool) -> Result<()> {
        let mut clean = kurrilo_vt::plain(&name, 26);
        if clean.chars().count() > 24 {
            clean = clean.chars().take(24).collect();
            clean.push('…');
        }
        let says = kurrilo_vt::plain(&says, if failed { 160 } else { 80 });
        self.posted += 1;
        self.copy_done = Some(CopyDone {
            tab,
            name: clean,
            says,
            failed,
            order: self.posted,
        });
        let ms = if failed { COPY_FAILED_MS } else { COPY_DONE_MS };
        // SAFETY: hwnd is this window; a timer without a callback posts WM_TIMER.
        unsafe { SetTimer(Some(self.hwnd), COPY_DONE_TIMER, ms, None) };
        self.show_activity()
    }

    fn clear_copy_done(&mut self) {
        if self.copy_done.take().is_some() {
            // SAFETY: hwnd is this window and the timer is ours.
            let _ = unsafe { KillTimer(Some(self.hwnd), COPY_DONE_TIMER) };
        }
    }

    /// Tabs, named OSC 7501 records, and copy-done confirmations that need you on the activity line.
    fn waiting(&self) -> Vec<Waiting> {
        let mut waiting = Vec::new();
        for i in 0..self.tabs.len() {
            if let Some(state) = self.state(i).filter(|s| s.urgency().is_some()) {
                waiting.push(Waiting {
                    tab: i,
                    spot: activity::Spot::Tab(i),
                    actionable: true,
                    name: self.line_name(i),
                    state,
                    says: self.says(i, state),
                    order: self.tabs[i].at,
                });
            }
            let on = self.conf(i).activity_progress;
            for pane in &self.tabs[i].panes {
                let Some(frame) = &pane.shown else { continue };
                for r in frame.statuses.iter() {
                    if r.seq <= pane.hushed || pane.dismissed.contains(&r.seq) {
                        continue;
                    }
                    let state = match r.doing {
                        Doing::Blocked(_) => State::Blocked,
                        Doing::Error if on => State::Failed,
                        Doing::Done if on => State::Done,
                        _ => continue,
                    };
                    let actionable = i != self.active || !matches!(r.doing, Doing::Blocked(_));
                    waiting.push(Waiting {
                        tab: i,
                        spot: activity::Spot::Record(i, pane.id, r.seq),
                        actionable,
                        name: r.id.clone(),
                        state,
                        says: doing_says(Some(r.doing)).into(),
                        order: r.seq,
                    });
                }
            }
        }
        if let Some(done) = &self.copy_done {
            waiting.push(Waiting {
                tab: done.tab.min(self.tabs.len().saturating_sub(1)),
                spot: activity::Spot::CopyDone,
                actionable: true,
                name: done.name.clone(),
                state: if done.failed { State::Failed } else { State::Done },
                says: done.says.clone(),
                order: done.order,
            });
        }
        waiting.sort_by_key(|w| (w.state.urgency(), std::cmp::Reverse(w.order)));
        waiting
    }

    /// The tab not in front that most needs you.
    fn next_activity(&self) -> Option<usize> {
        self.waiting()
            .into_iter()
            .filter(|w| !matches!(w.spot, activity::Spot::CopyDone))
            .map(|w| w.tab)
            .find(|&i| i != self.active)
    }

    /// Shows the activity line immediately while anything needs you, and debounces hiding it in `when-needed` mode
    /// (500 ms) so rapid OSC 7501 cycling cannot cause a resize storm across tabs.
    fn show_activity(&mut self) -> Result<()> {
        self.dirty = true;
        if !self.waiting().is_empty() {
            if self.activity_hide_pending {
                self.activity_hide_pending = false;
                // SAFETY: hwnd is this window and the timer is ours.
                let _ = unsafe { KillTimer(Some(self.hwnd), ACTIVITY_HIDE_TIMER) };
            }
            if self.renderer.show_activity(true) {
                (0..self.tabs.len()).try_for_each(|i| self.fit(i))?;
            }
        } else if self.config.0.activity_line_show == kurrilo_config::line::Show::Needed
            && self.renderer.activity_shown()
        {
            if !self.activity_hide_pending {
                // SAFETY: hwnd is this window; a timer without a callback posts WM_TIMER.
                if unsafe { SetTimer(Some(self.hwnd), ACTIVITY_HIDE_TIMER, ACTIVITY_HIDE_DELAY_MS, None) } != 0 {
                    self.activity_hide_pending = true;
                } else {
                    return self.show_activity_now();
                }
            }
        } else if self.config.0.activity_line_show != kurrilo_config::line::Show::Needed {
            return self.show_activity_now();
        }
        Ok(())
    }

    /// Updates activity line visibility immediately without debounce (used on explicit `×` or debounce expiry).
    fn show_activity_now(&mut self) -> Result<()> {
        self.dirty = true;
        if self.activity_hide_pending {
            self.activity_hide_pending = false;
            // SAFETY: hwnd is this window and the timer is ours.
            let _ = unsafe { KillTimer(Some(self.hwnd), ACTIVITY_HIDE_TIMER) };
        }
        if self.renderer.show_activity(!self.waiting().is_empty()) {
            (0..self.tabs.len()).try_for_each(|i| self.fit(i))?;
        }
        Ok(())
    }

    /// Gives Windows the shown tab's title, for the taskbar and Alt+Tab.
    fn show_title(&mut self) -> Result<()> {
        let tab = &self.tabs[self.active];
        if tab.pane().shown.is_none() {
            return Ok(());
        }
        if tab.title() != self.title {
            self.title = tab.title().to_string();
            let title = if self.title.is_empty() { "kurrilo" } else { &self.title };
            // SAFETY: hwnd is this window. WM_SETTEXT, sent while App is borrowed, gets default handling.
            unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(title))? };
        }
        Ok(())
    }

    /// Typing in the search bar: Enter goes to the next match up, Shift+Enter down; Esc closes, Backspace deletes,
    /// Ctrl+Backspace clears. Matches show as the query changes.
    fn search_typed(&mut self, unit: u16) -> Result<()> {
        let search = self.tabs[self.active].pane_mut().search.as_mut().unwrap();
        self.dirty = true;
        match unit {
            // SAFETY: reads this thread's keyboard state.
            0x0D => return self.step(unsafe { GetKeyState(VK_SHIFT.0 as i32) } >= 0),
            0x1B => return self.act(Action::EndSearch),
            0x08 => _ = search.query.pop(),
            0x7F => search.query.clear(),
            _ if (0xD800..0xDC00).contains(&unit) => {
                self.high_surrogate = Some(unit);
                return Ok(());
            }
            // Other control characters are dropped.
            _ => {
                let before = search.query.len();
                let units = self.high_surrogate.take().into_iter().chain([unit]);
                search.query.extend(
                    char::decode_utf16(units)
                        .filter_map(|c| c.ok())
                        .filter(|c| !c.is_control()),
                );
                if search.query.len() == before {
                    return Ok(());
                }
            }
        }
        self.needle()
    }

    /// Sends the focused pane's search its field, kept to [`FIELD`] characters, and whether it is a regex.
    fn needle(&mut self) -> Result<()> {
        let regex = self.regex;
        let search = self.pane_mut().search.as_mut().unwrap();
        if let Some((cut, _)) = search.query.char_indices().nth(FIELD) {
            search.query.truncate(cut);
        }
        let query = search.query.clone();
        self.pane().events.send(Event::Find(Find::Needle(query, regex)))?;
        Ok(())
    }

    /// Chooses the next match up (toward older output) or down, out from under the bar.
    fn step(&mut self, up: bool) -> Result<()> {
        let covered = self
            .renderer
            .rows_under_find(self.focused_rect(), self.tab().profile.as_deref());
        self.pane().events.send(Event::Find(if up {
            Find::Next { covered }
        } else {
            Find::Previous { covered }
        }))?;
        Ok(())
    }

    /// Copies the current search match (`line == false`) or its full line (`line == true`) and closes search.
    fn copy_match(&mut self, line: bool) -> Result<()> {
        self.pane().events.send(Event::Find(Find::Copy { line }))?;
        self.act(Action::EndSearch)
    }

    /// Typing a tab's name: Enter keeps it, Esc cancels, Backspace deletes, Ctrl+Backspace clears; the first key
    /// replaces the whole name, which starts selected.
    fn naming_typed(&mut self, unit: u16) -> Result<()> {
        let naming = self.naming.as_mut().unwrap();
        self.dirty = true;
        match unit {
            0x0D | 0x1B => return self.named(unit == 0x0D),
            0x08 if !naming.fresh => _ = naming.text.pop(),
            0x08 | 0x7F => naming.text.clear(),
            _ => match char::from_u32(unit.into()).filter(|c| !c.is_control()) {
                Some(c) if naming.fresh => naming.text = c.to_string(),
                Some(c) => naming.text.push(c),
                None => return Ok(()),
            },
        }
        naming.fresh = false;
        Ok(())
    }

    /// Ends the typing, keeping the name or not. An untouched name changes nothing, so Enter alone can't pin the
    /// shell's title; an empty one gives the shell's title back.
    fn named(&mut self, keep: bool) -> Result<()> {
        let Some(n) = self.naming.take() else {
            return Ok(());
        };
        self.dirty = true;
        if keep && !n.fresh {
            let text = n.text.trim();
            self.tabs[n.tab].name = (!text.is_empty()).then(|| text.to_string());
        }
        self.show_title()
    }

    /// Typing in the palette: Enter runs the chosen command, Esc closes, Backspace deletes, Ctrl+Backspace clears.
    fn palette_typed(&mut self, unit: u16) -> Result<()> {
        let palette = self.palette.as_mut().unwrap();
        self.dirty = true;
        match unit {
            0x0D => {
                let chosen = palette.commands.get(palette.selected).map(|c| c.action);
                self.palette = None;
                return chosen.map_or(Ok(()), |action| self.act(action));
            }
            0x1B => {
                self.palette = None;
                return Ok(());
            }
            0x08 => _ = palette.query.pop(),
            0x7F => palette.query.clear(),
            // Other control characters, and the halves of characters outside the BMP, which no title has.
            _ => match char::from_u32(unit.into()).filter(|c| !c.is_control()) {
                Some(c) => palette.query.push(c),
                None => return Ok(()),
            },
        }
        self.filter_palette();
        Ok(())
    }

    /// The first non-blank line of pasted text goes into the palette's field, or the search bar's if it has the
    /// keyboard. False if neither does.
    fn paste_into_field(&mut self, text: &str) -> Result<bool> {
        // Nothing reaches the terminal under a modal box.
        if self.confirm.is_some() || self.paste.is_some() {
            return Ok(true);
        }
        let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        let line = line.chars().filter(|c| !c.is_control());
        if let Some(naming) = self.naming.as_mut() {
            if std::mem::take(&mut naming.fresh) {
                naming.text.clear();
            }
            naming.text.extend(line.take(FIELD));
        } else if let Some(palette) = self.palette.as_mut() {
            palette.query.extend(line);
            self.filter_palette();
        } else if let Some(search) = self.pane_mut().search.as_mut().filter(|s| s.focused) {
            search.query.extend(line.take(FIELD));
            self.needle()?;
        } else {
            return Ok(false);
        }
        self.dirty = true;
        Ok(true)
    }

    /// Typing in the shortcuts panel's filter: Esc closes, Backspace deletes, Ctrl+Backspace clears.
    fn keys_typed(&mut self, unit: u16) {
        let keys = self.keys.as_mut().unwrap();
        match unit {
            0x1B => self.keys = None,
            0x08 => _ = keys.query.pop(),
            0x7F => keys.query.clear(),
            _ => match char::from_u32(unit.into()).filter(|c| !c.is_control()) {
                Some(c) => keys.query.push(c),
                None => return,
            },
        }
        if self.keys.is_some() {
            self.filter_keys();
        }
        self.dirty = true;
    }

    fn filter_keys(&mut self) {
        let config = &self.config.0;
        let keys = self.keys.as_mut().unwrap();
        keys.rows = keybind::sheet(&keys.query, &config.keybinds, config.quick_key.as_ref().map(|(t, _)| t));
        keys.scroll = 0.0;
    }

    fn filter_palette(&mut self) {
        let palette = self.palette.as_mut().unwrap();
        palette.commands = keybind::commands(&palette.query, &self.config.0.keybinds, &self.config.0.profiles);
        palette.selected = 0;
    }

    fn view<'a>(&self, palette: &'a Palette) -> View<'a> {
        View {
            query: &palette.query,
            commands: &palette.commands,
            selected: palette.selected,
        }
    }

    /// Applies the config again if it changed: colours, fonts and padding now; `command` from the next shell started.
    /// A message for the settings window; reloads at once after it writes, so it shows what it wrote.
    fn settings_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Result<bool> {
        let Some(settings) = &mut self.settings else {
            return Ok(false);
        };
        let handled = settings.handle(&self.config.0, msg, wparam, lparam)?;
        let (wrote, warnings) = (
            std::mem::take(&mut settings.wrote),
            std::mem::take(&mut settings.warnings),
        );
        if !warnings.is_empty() {
            self.warnings.extend(warnings);
            // SAFETY: hwnd is this window.
            unsafe { PostMessageW(Some(self.hwnd), WM_WARN, WPARAM(0), LPARAM(0))? };
        }
        if wrote {
            self.reload()?;
        }
        Ok(handled)
    }

    fn reload(&mut self) -> Result<()> {
        let loaded = load_config(self.config_path.as_ref());
        // Its files may have changed when the config hasn't: a value set to what it was, say.
        if let Some(settings) = &mut self.settings {
            settings.reload(&loaded.0)?;
        }
        if loaded == self.config {
            return Ok(());
        }
        self.config = loaded;
        // Their rows and indices are the profiles, which may have changed.
        (self.menu, self.palette) = (None, None);
        let (config, warnings) = &self.config;
        self.warnings.clone_from(warnings);
        match &self.quick {
            // With no global key left, the resident goes, and its icon with it.
            Some(_) if config.quick_key.is_none() => {
                // SAFETY: hwnd is this window. Posted: destroying it drops App, which this still holds.
                unsafe { PostMessageW(Some(self.hwnd), WM_QUIT_QUICK, WPARAM(0), LPARAM(0))? };
                return Ok(());
            }
            Some(_) => {
                self.warnings.extend(quick::register(self.hwnd, config));
            }
            None => quick::ensure(config),
        }
        self.apply_backdrop();
        let (config, _) = &self.config;
        self.warnings.extend(self.renderer.set_config(config)?);
        self.diag(format_args!(
            "config_reloaded warnings={} background_opacity={:.2} uses_transparency={} swapchain={}",
            self.warnings.len(),
            self.config.0.background_opacity,
            uses_transparency(&self.config.0),
            if self.composition { "composition" } else { "hwnd" }
        ));
        // The Control API doesn't reach the quick terminal.
        match (&self.control, config.control_api && self.quick.is_none()) {
            (Some((server, _)), true) => server.allowed.store(config.control_allow, Ordering::Relaxed),
            (Some(_), false) => self.control = None,
            (None, true) => match Server::start(self.hwnd, config.control_allow) {
                Ok(control) => self.control = Some(control),
                Err(warning) => self.warnings.push(warning),
            },
            (None, false) => {}
        }
        // The terminal thread has gone only if the shell has, and WM_CLOSE is then on its way.
        for tab in &self.tabs {
            let config = config.profile(tab.profile.as_deref());
            for pane in &tab.panes {
                let _ = pane.events.send(Event::Config(Box::new(config.clone())));
            }
        }
        if !self.warnings.is_empty() {
            // SAFETY: hwnd is this window.
            unsafe { PostMessageW(Some(self.hwnd), WM_WARN, WPARAM(0), LPARAM(0))? };
        }
        self.dirty = true;
        // The cell size or padding may have changed the grid.
        self.resize()
    }

    /// A key for the terminal, encoded on its thread as the program asks; whether it was taken.
    fn key(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Result<bool> {
        let vk = VIRTUAL_KEY(wparam.0 as u16);
        let held = mods();
        let release = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
        if release && self.taken == Some(vk.0) {
            self.taken = None;
            return Ok(true);
        }
        // Windows keeps Alt+F4 and Alt+Space; an IME's keys and typed-in characters come as WM_CHAR alone.
        if held & ALT != 0 && matches!(vk, VK_F4 | VK_SPACE) || matches!(vk, VK_PROCESSKEY | VK_PACKET) {
            return Ok(false);
        }
        // Alt and keypad digits type a character by its code, which comes as WM_CHAR when Alt is let go.
        let keypad =
            lparam.0 & 1 << 24 == 0 && matches!((lparam.0 >> 16) & 0xFF, 0x47..=0x49 | 0x4B..=0x4D | 0x4F..=0x53);
        if held == ALT && keypad {
            return Ok(false);
        }
        // Ctrl+V's character pastes.
        if vk == VK_V && held == CTRL {
            return Ok(false);
        }
        let Some(typed) = (if release { Some(String::new()) } else { chars(self.hwnd) }) else {
            // A dead key waits for the next.
            return Ok(true);
        };
        // SAFETY: plain queries of the layout and this thread's keyboard state.
        let (unshifted, scan, locks) = unsafe {
            let unshifted = char::from_u32(MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_CHAR) & 0x7FFF_FFFF)
                .filter(|c| !c.is_control())
                .map(|c| c.to_ascii_lowercase());
            let scan = match ((lparam.0 >> 16) & 0xFF) as u16 {
                0 => MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC_EX) as u16,
                // The keypad without Num Lock moves, as the keys it shares a scan code with do.
                scan if lparam.0 & 1 << 24 != 0
                    || (0x47..=0x53).contains(&scan) && !matches!(scan, 0x4A | 0x4E) && !is_keypad(vk) =>
                {
                    0xE000 | scan
                }
                scan => scan,
            };
            let on = |key: VIRTUAL_KEY| GetKeyState(key.0 as i32) & 1 != 0;
            (unshifted, scan, (on(VK_CAPITAL), on(VK_NUMLOCK)))
        };
        // Ctrl makes a control character of a letter: the encoder wants the letter.
        let control = typed.chars().any(char::is_control);
        let text = match control {
            // With Shift, the capital, so Ctrl+Shift+C isn't Ctrl+C.
            true => unshifted
                .filter(|_| held & CTRL != 0)
                .map(|c| if held & SHIFT != 0 { c.to_ascii_uppercase() } else { c })
                .map(String::from),
            false => Some(typed).filter(|t| !t.is_empty()),
        };
        let (mut mods, mut consumed) = (held, 0);
        // Shift, or AltGr (Ctrl+Alt to Windows), made the text.
        if text
            .as_ref()
            .is_some_and(|t| unshifted.is_none_or(|u| !t.starts_with(u)))
        {
            if held & (CTRL | ALT) == CTRL | ALT && !control {
                mods &= !(CTRL | ALT);
                consumed |= CTRL | ALT;
            }
            consumed |= held & SHIFT;
        }
        self.send(Event::Key(KeyPress {
            scan,
            action: match (release, lparam.0 & 1 << 30 != 0) {
                (true, _) => KeyAction::Release,
                (false, true) => KeyAction::Repeat,
                (false, false) => KeyAction::Press,
            },
            mods,
            consumed,
            caps_lock: locks.0,
            num_lock: locks.1,
            text,
            unshifted,
        }))?;
        Ok(true)
    }

    /// A button or movement in the focused pane: to its program if it has asked for the mouse and Shift isn't held,
    /// else the left button selects, and the right one copies the selection or, with none, pastes.
    fn mouse(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Result<()> {
        // MK_LBUTTON, MK_MBUTTON and MK_RBUTTON.
        let held = |mk: usize| wparam.0 & mk != 0;
        let (action, button) = match msg {
            WM_LBUTTONDOWN => (MouseAction::Press, Some(MouseButton::Left)),
            WM_MBUTTONDOWN => (MouseAction::Press, Some(MouseButton::Middle)),
            WM_RBUTTONDOWN => (MouseAction::Press, Some(MouseButton::Right)),
            WM_LBUTTONUP => (MouseAction::Release, Some(MouseButton::Left)),
            WM_MBUTTONUP => (MouseAction::Release, Some(MouseButton::Middle)),
            WM_RBUTTONUP => (MouseAction::Release, Some(MouseButton::Right)),
            _ if held(0x01) => (MouseAction::Motion, Some(MouseButton::Left)),
            _ if held(0x10) => (MouseAction::Motion, Some(MouseButton::Middle)),
            _ if held(0x02) => (MouseAction::Motion, Some(MouseButton::Right)),
            _ => (MouseAction::Motion, None),
        };
        let (frame, mods) = (self.pane().shown.as_ref(), mods());
        let program = frame.is_some_and(|f| f.mouse) && mods & SHIFT == 0;
        if button.is_none() && !program {
            return Ok(());
        }
        let (x, y) = point(lparam);
        let rect = self.focused_rect();
        let inside = (rect[0]..rect[2]).contains(&x) && (rect[1]..rect[3]).contains(&y);
        // Only a program that has the mouse hears it move with no button held; a press or a bare move outside the
        // focused pane, or under the palette or menu, is no one's.
        if (action == MouseAction::Press || button.is_none()) && !inside
            || action != MouseAction::Release && (self.palette.is_some() || self.menu.is_some() || self.keys.is_some())
        {
            return Ok(());
        }
        if !program && button == Some(MouseButton::Right) {
            if action == MouseAction::Press
                && let Some(opened) = self.block_at(x, y)
            {
                (self.block, self.menu, self.palette) = (Some(opened), Some(0), None);
                self.dirty = true;
            } else if action == MouseAction::Press {
                match frame.is_some_and(|f| f.selected.is_some()) {
                    true => self.send(Event::Copy)?,
                    // SAFETY: hwnd is this window; the paste runs outside the APP borrow.
                    false => unsafe { PostMessageW(Some(self.hwnd), WM_PASTE, WPARAM(0), LPARAM(0))? },
                }
            }
            return Ok(());
        }
        let [left, top] = self.renderer.grid_origin(rect, self.tab().profile.as_deref());
        let cell = self.renderer.cell_size(self.tab().profile.as_deref());
        // A click on the sticky header goes to its prompt.
        if !program
            && action == MouseAction::Press
            && button == Some(MouseButton::Left)
            && y < top + cell.1 as f32
            && let Some(row) = frame.and_then(|f| f.header.as_ref()).map(|h| h.row)
        {
            return self.send(Event::Scroll(ScrollViewport::Row(row as usize)));
        }
        let mut clicks = 1;
        if action == MouseAction::Press {
            // SAFETY: plain queries.
            let (now, gap, near) = unsafe {
                (
                    GetMessageTime() as u32,
                    GetDoubleClickTime(),
                    GetSystemMetrics(SM_CXDOUBLECLK) as f32,
                )
            };
            let (at, before, count) = self.click;
            let again = button == Some(MouseButton::Left)
                && now.wrapping_sub(at) <= gap
                && (x - before.0).abs() <= near
                && (y - before.1).abs() <= near;
            clicks = if again { count % 3 + 1 } else { 1 };
            if button == Some(MouseButton::Left) {
                self.click = (now, (x, y), clicks);
            }
            // SAFETY: hwnd is this window; the drag goes on outside it.
            unsafe { SetCapture(self.hwnd) };
        } else if action == MouseAction::Release && wparam.0 & 0x13 == 0 {
            // SAFETY: the capture is this window's, from the press, and no button is still down.
            unsafe { ReleaseCapture()? };
        }
        let at = [x - left, y - top];
        if action != MouseAction::Motion && self.mouse_log.is_some() {
            let grid = self.pane().grid;
            if let Some(mut file) = self.mouse_log.as_ref() {
                let ts = crate::cli::utc_hms_ms();
                let line = format!(
                    "{ts} win action={action:?} btn={button:?} mods={mods:#x} dpi={} xy=({x:.1},{y:.1}) rect=[{:.1},{:.1},{:.1},{:.1}] origin=({left:.1},{top:.1}) at=({:.1},{:.1}) cell={}x{} grid={}x{} program={program}\n",
                    self.dpi, rect[0], rect[1], rect[2], rect[3], at[0], at[1], cell.0, cell.1, grid.0, grid.1
                );
                let _ = file.write_all(line.as_bytes());
            }
        }
        if self.diag_enabled && program && button.is_some() {
            match action {
                MouseAction::Press => self.mouse_pending = Some(Instant::now()),
                MouseAction::Motion | MouseAction::Release => {
                    self.mouse_pending.get_or_insert_with(Instant::now);
                }
            }
        }
        // Any press ends a held one; a held one is followed to its end even if a program has taken the mouse since.
        if action == MouseAction::Press {
            self.held = None;
        }
        // A press on the selection may start a drag of it, even where a program has the mouse: the selection is
        // kurrilo's own, made with Shift there.
        let on_selection = button == Some(MouseButton::Left)
            && action == MouseAction::Press
            && clicks == 1
            && self.on_selection(at, cell);
        if button == Some(MouseButton::Left) && (!program || self.held.is_some() || on_selection) {
            match action {
                MouseAction::Press if on_selection => {
                    self.held = Some((x, y, mods));
                    return Ok(());
                }
                MouseAction::Motion if let Some((from_x, from_y, _)) = self.held => {
                    // SAFETY: plain queries.
                    let far = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
                    if (x - from_x).abs() > far.0 as f32 || (y - from_y).abs() > far.1 as f32 {
                        self.held = None;
                        // SAFETY: hwnd is this window; OLE takes the mouse for the drag.
                        unsafe {
                            ReleaseCapture()?;
                            PostMessageW(Some(self.hwnd), WM_DRAG_OUT, WPARAM(0), LPARAM(0))?;
                        }
                    }
                    return Ok(());
                }
                // One that didn't move is a click, which clears the selection as before.
                MouseAction::Release if let Some((from_x, from_y, held_mods)) = self.held.take() => {
                    self.pane().events.send(Event::Mouse(MouseInput {
                        action: MouseAction::Press,
                        button,
                        mods: held_mods,
                        at: [from_x - left, from_y - top],
                        cell,
                        clicks,
                    }))?;
                }
                _ => {}
            }
        }
        self.pane().events.send(Event::Mouse(MouseInput {
            action,
            button,
            mods,
            at,
            cell,
            clicks,
        }))?;
        Ok(())
    }

    /// Whether the cell at `at`, in pixels from the grid's corner, is in the focused pane's selection.
    fn on_selection(&self, [x, y]: [f32; 2], (w, h): (u32, u32)) -> bool {
        let Some(frame) = self.pane().shown.as_ref() else {
            return false;
        };
        let Some(d) = frame.dragged.as_ref() else {
            return false;
        };
        let (col, row) = ((x / w as f32).floor(), (y / h as f32).floor());
        if col < 0.0 || row < 0.0 {
            return false;
        }
        let at = (frame.scroll.1 + row as u64, col as u64);
        let [x0, y0, x1, y1] = d.cells.map(u64::from);
        (y0, x0) <= at && at <= (y1, x1)
    }

    /// Puts an IME's composition at the focused pane's cursor.
    fn place_ime(&self) {
        let Some(cursor) = self.pane().shown.as_ref().and_then(|f| f.cursor) else {
            return;
        };
        let ([x, y], (w, h)) = (
            self.renderer
                .grid_origin(self.focused_rect(), self.tab().profile.as_deref()),
            self.renderer.cell_size(self.tab().profile.as_deref()),
        );
        let form = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT {
                x: x as i32 + i32::from(cursor.x) * w as i32,
                y: y as i32 + i32::from(cursor.y) * h as i32,
            },
            ..Default::default()
        };
        // SAFETY: this window's input context, released after; a failure leaves the IME where it was.
        unsafe {
            let ime = ImmGetContext(self.hwnd);
            let _ = ImmSetCompositionWindow(ime, &form);
            let _ = ImmReleaseContext(self.hwnd, ime);
        }
    }

    /// Typing that comes without a key: an IME's, or a character typed in by its code.
    fn typed(&mut self, unit: u16) -> Result<()> {
        if (0xD800..0xDC00).contains(&unit) {
            self.high_surrogate = Some(unit);
            return Ok(());
        }
        let units = self.high_surrogate.take().into_iter().chain([unit]);
        let text: String = char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        let text = if text == "\u{8}" { "\u{7f}".to_owned() } else { text };
        self.send(Event::Input(text.into_bytes()))
    }

    /// Sends typed or pasted input to the terminal thread and shows the cursor steadily while typing.
    fn send(&mut self, input: Event) -> Result<()> {
        self.pane().events.send(input)?;
        self.cursor_on = true;
        Ok(())
    }

    fn resize(&mut self) -> Result<()> {
        let (width, height) = client_size(self.hwnd)?;
        if width == 0 || height == 0 {
            return Ok(()); // minimised: keep the grid
        }
        // SAFETY: hwnd is this window.
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi != self.dpi {
            self.dpi = dpi;
            self.renderer.set_dpi(dpi)?;
            self.diag(format_args!("dpi_changed dpi={dpi} size={width}x{height}"));
        }
        self.renderer.resize(width, height)?;
        // Draw now: while a border is dragged, Windows runs its own message loop and ours doesn't get a turn.
        self.draw_if_ready()?;
        (0..self.tabs.len()).try_for_each(|i| self.fit(i))
    }

    fn paint(&mut self) -> Result<()> {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: paired BeginPaint/EndPaint on this window, which validates it.
        unsafe {
            BeginPaint(self.hwnd, &mut ps);
            let _ = EndPaint(self.hwnd, &ps);
        }
        self.draw_if_ready()
    }

    /// Draws now if the swap chain can take a frame without blocking; otherwise the frame waits for the next chance.
    fn draw_if_ready(&mut self) -> Result<()> {
        // SAFETY: the waitable stays open while the renderer lives; a zero timeout only polls it.
        self.ready |= unsafe { WaitForSingleObject(self.renderer.waitable(), 0) } == WAIT_OBJECT_0;
        if self.ready {
            self.draw()
        } else {
            self.dirty = true;
            Ok(())
        }
    }

    fn draw(&mut self) -> Result<()> {
        let (room, line) = (self.renderer.content(), self.line());
        let tab = &self.tabs[self.active];
        let panes: Vec<PaneView> = tab
            .layout(room, line)
            .into_iter()
            .filter_map(|(id, rect)| {
                let pane = tab.panes.iter().find(|p| p.id == id)?;
                let frame = pane.shown.as_ref()?;
                let (total, top, rows) = frame.scroll;
                Some(PaneView {
                    frame,
                    rect,
                    focused: id == tab.focused,
                    cursor_text: self.conf(self.active).cursor_text,
                    bar: id == tab.focused && self.bar || top + rows < total,
                    profile: tab.profile.as_deref(),
                    held: pane.held.as_ref().map(|h| held::View {
                        status: &h.status,
                        focused: h.focused,
                    }),
                })
            })
            .collect();
        let waiting = self.waiting();
        let working = if self.conf(self.active).activity_progress {
            tab.named_working()
        } else {
            Vec::new()
        };
        // A new pane is left out of the drawing until its first frame.
        if panes.iter().any(|p| p.focused) {
            let pane = tab.pane();
            let default_row = self.default_row();
            // Taken first: the menu's names borrow only `block`, so the scene leaves the renderer free.
            let menu_layout = self.menu_layout().0;
            let config = &self.config.0;
            let drag_p = (*crate::drag::PROGRESS.lock().unwrap_or_else(PoisonError::into_inner))
                .map(|percent| Progress { percent, error: false });
            let scene = Scene {
                panes,
                dividers: if tab.zoomed {
                    Vec::new()
                } else {
                    tab.tree.dividers(room, line)
                },
                handle: self.drag.or(self.handle),
                cursor_on: self.cursor_on,
                chrome: Chrome {
                    active: self.active,
                    menu: self.menu.is_some() && self.block.is_none(),
                    ..self.chrome
                },
                palette: self.palette.as_ref().map(|p| self.view(p)),
                copied: self.copied.map(|(at, fades)| match fades {
                    true => {
                        let t = at.elapsed().as_secs_f32();
                        (t.min(COPIED.0.as_secs_f32() - t) / COPIED.1.as_secs_f32()).clamp(0.0, 1.0)
                    }
                    false => 1.0,
                }),
                keys: self.keys.as_ref().map(|k| keys::View {
                    query: &k.query,
                    rows: &k.rows,
                    scroll: k.scroll,
                    hovered: k.hovered,
                }),
                menu: self.menu.map(|selected| {
                    if let Some(b) = &self.block {
                        return menu::View {
                            names: b.items.iter().map(|(_, name)| name.as_str()).collect(),
                            shortcuts: b.shortcuts.clone(),
                            selected,
                            layout: b.layout,
                        };
                    }
                    let shortcut = |action| {
                        let bound = config.keybinds.iter().find(|(_, a)| *a == action);
                        bound.map(|(t, _)| keybind::label(t))
                    };
                    let n = config.profiles.len();
                    let extras = EXTRAS.iter().enumerate().map(|(i, &(_, a))| (n + i, a));
                    let shortcuts = default_row.map(|row| (row, Action::NewTab)).into_iter().chain(extras);
                    menu::View {
                        names: config
                            .profiles
                            .iter()
                            .map(|p| p.name.as_str())
                            .chain(EXTRAS.map(|e| e.0))
                            .collect(),
                        shortcuts: shortcuts.filter_map(|(row, a)| Some((row, shortcut(a)?))).collect(),
                        selected,
                        layout: menu_layout,
                    }
                }),
                find: pane.search.as_ref().map(|s| Bar {
                    query: &s.query,
                    // Until a query is typed, and the terminal has counted for it.
                    count: pane
                        .shown
                        .as_ref()
                        .and_then(|f| f.search)
                        .filter(|_| !s.query.is_empty()),
                    focused: s.focused,
                    regex: self.regex,
                    within: pane
                        .shown
                        .as_ref()
                        .and_then(|f| f.within.as_deref())
                        .filter(|_| s.within),
                }),
                tabs: self
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(i, t)| tabs::Tab {
                        title: t.title(),
                        state: self.tab_state(i),
                        progress: t
                            .copy
                            .as_ref()
                            .and_then(Copy::progress)
                            .map(|(p, _)| p)
                            .or_else(|| (i == self.active).then_some(drag_p).flatten())
                            .or_else(|| t.progress()),
                        shell: t
                            .name
                            .as_ref()
                            .map(|_| t.pane().shown.as_ref().map_or("", |f| &f.title)),
                    })
                    .collect(),
                rename: self.naming.as_ref().map(|n| tabs::Rename {
                    tab: n.tab,
                    text: &n.text,
                    fresh: n.fresh,
                }),
                tab_drag: self.tab_drag.filter(|d| d.active).map(|d| {
                    let strip = self.renderer.tabs_layout(self.tabs.len());
                    tabs::Drag {
                        tab: d.tab,
                        left: strip.drag_left(d.x, d.grab_x),
                    }
                }),
                activity: Line {
                    items: waiting
                        .iter()
                        .map(|w| Item {
                            tab: w.tab,
                            spot: w.spot,
                            actionable: w.actionable,
                            name: &w.name,
                            state: w.state,
                            says: w.says.clone(),
                        })
                        .collect(),
                    lit: self.activity_lit,
                    notice: (0..self.tabs.len())
                        .filter_map(|i| Some((i, self.tabs[i].notice.as_deref()?)))
                        .max_by_key(|&(i, _)| self.tabs[i].at)
                        .map(|(i, n)| (i, n.title.as_str(), n.body.as_str())),
                    parts: &config.profile(tab.profile.as_deref()).activity_line,
                    front: Front {
                        progress: tab
                            .copy
                            .as_ref()
                            .and_then(Copy::progress)
                            .map(|(p, _)| p)
                            .or(drag_p)
                            .or_else(|| tab.root_progress()),
                        working: &working,
                        pwd: pane.shown.as_ref().map_or("", |f| &f.pwd),
                        homes: &self.homes,
                        size: pane.shown.as_ref().map_or((0, 0), |f| (f.cols, f.rows)),
                        clock: &self.clock,
                        search: pane.search.as_ref().and(pane.shown.as_ref().and_then(|f| f.search)),
                        selected: pane.shown.as_ref().and_then(|f| f.selected),
                        profile: tab.profile.as_deref(),
                        last: pane.shown.as_ref().and_then(|f| f.last.as_deref()),
                        keys: pane.shown.as_ref().and_then(|f| f.keys.as_deref()),
                    },
                },
                confirm: self.confirm.as_ref().map(confirm_view),
                paste: self.paste.as_ref().map(paste_view),
                dropping: self.dropping,
                block: self.menu.and(self.block.as_ref()).and_then(|b| b.bar),
            };
            let pane_count = scene.panes.len();
            let draw_start = self.diag_enabled.then(Instant::now);
            self.renderer.draw(&scene)?;
            let draw_ms = draw_start.map(|t| t.elapsed().as_secs_f64() * 1000.0);
            self.ready = false;
            if let Some(ms) = draw_ms {
                if ms >= 20.0 {
                    self.diag(format_args!(
                        "slow draw ms={ms:.1} composition={} panes={pane_count}",
                        self.composition
                    ));
                }
                if let Some(at) = self.mouse_echoed.take() {
                    let rtt_ms = at.elapsed().as_secs_f64() * 1000.0;
                    if (50.0..5000.0).contains(&rtt_ms) {
                        self.diag(format_args!("slow mouse_rtt ms={rtt_ms:.1} draw_ms={ms:.1}"));
                    }
                }
            }
            if let Some(at) = self.echoed.take() {
                let us = at.elapsed().as_micros();
                if let Some(file) = &mut self.latency {
                    let _ = writeln!(file, "{us}");
                }
                if let Some(ms) = draw_ms {
                    let key_ms = us as f64 / 1000.0;
                    if (50.0..5000.0).contains(&key_ms) {
                        self.diag(format_args!("slow key_rtt ms={key_ms:.1} draw_ms={ms:.1}"));
                    }
                }
            }
            // Images left for the next frame draw then.
            self.dirty = self.renderer.behind();
            return Ok(());
        }
        self.dirty = false;
        Ok(())
    }

    /// Writes one timestamped line to the diagnostics log when `--diagnostics` is active.
    fn diag(&self, msg: std::fmt::Arguments<'_>) {
        if self.diag_enabled
            && let Some(mut file) = self.mouse_log.as_ref()
        {
            let line = format!("{} {msg}\n", crate::cli::utc_hms_ms());
            let _ = file.write_all(line.as_bytes());
        }
    }
}

/// Visible cell grid from `frame`, matching `kurrilo_vt`'s `cells` (`""` for wide spacers, `" "` for blanks).
fn screen_snapshot(frame: &Frame) -> Vec<Vec<String>> {
    frame
        .lines
        .iter()
        .map(|row| {
            let mut prev_wide = false;
            row.iter()
                .map(|c| {
                    let s = if prev_wide && c.text.is_empty() {
                        String::new()
                    } else if c.text.is_empty() {
                        " ".to_string()
                    } else {
                        c.text.clone()
                    };
                    prev_wide = c.wide;
                    s
                })
                .collect()
        })
        .collect()
}

/// Byte offset in the drop-confirm destination field nearest `(x, y)`.
fn confirm_field_hit(renderer: &Renderer, layout: &confirm::Layout, text: &str, x: f32, y: f32) -> usize {
    let [l, t, _, _] = layout.destination_rect();
    let ranges = layout.dest_ranges();
    let line =
        (((y - (t + layout.inset)) / layout.cell.1).floor().max(0.0) as usize).min(ranges.len().saturating_sub(1));
    field::hit(text, &ranges, line, (x - (l + layout.inset)).max(0.0), |s| {
        renderer.measure_confirm(s)
    })
}

/// What the drop box shows.
fn confirm_view(c: &Confirm) -> confirm::View<'_> {
    confirm::View {
        host: &c.host,
        destination: &c.field.text,
        caret: c.editing.then_some(c.field.caret),
        selection: c
            .editing
            .then(|| c.field.selection())
            .flatten()
            .map(|r| (r.start, r.end)),
        error: c.error.as_deref(),
        files: &c.rows,
        source: c.source,
    }
}

/// What the paste box shows.
fn paste_view(p: &PasteConfirm) -> paste::View<'_> {
    paste::View {
        preview: &p.preview,
        focused: p.focused,
    }
}

/// Asks whether to stop copying to `host`.
fn stop(hwnd: HWND, host: &str) -> bool {
    let text =
        format!("Files are still being copied to {host}. Stop copying? The file being copied may be left cut short.");
    // SAFETY: a modal message box owned by this window, with valid strings.
    unsafe {
        MessageBoxW(
            Some(hwnd),
            &HSTRING::from(text),
            w!("kurrilo"),
            MB_YESNO | MB_ICONWARNING,
        ) == IDYES
    }
}

/// The local time, `HH:MM`.
fn clock() -> String {
    // SAFETY: no arguments; it can't fail.
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:02}:{:02}", now.wHour, now.wMinute)
}

/// Whether `vk` is a keypad digit or point, as Num Lock makes them.
fn is_keypad(vk: VIRTUAL_KEY) -> bool {
    (VK_NUMPAD0.0..=VK_NUMPAD9.0).contains(&vk.0) || vk == VK_DECIMAL
}

/// The characters TranslateMessage made of the key being handled, taken from the queue; `None` for a dead key, which
/// waits for the next.
fn chars(hwnd: HWND) -> Option<String> {
    let (mut units, mut msg) = (Vec::new(), MSG::default());
    // SAFETY: plain queue reads for this window; WM_CHAR..WM_DEADCHAR and WM_SYSCHAR..WM_SYSDEADCHAR, apart, as the
    // system keys lie between them.
    let next = |msg: &mut MSG| unsafe {
        PeekMessageW(msg, Some(hwnd), WM_CHAR, WM_DEADCHAR, PM_REMOVE).as_bool()
            || PeekMessageW(msg, Some(hwnd), WM_SYSCHAR, WM_SYSDEADCHAR, PM_REMOVE).as_bool()
    };
    while next(&mut msg) {
        match msg.message {
            WM_DEADCHAR | WM_SYSDEADCHAR => return None,
            _ => units.push(msg.wParam.0 as u16),
        }
    }
    Some(String::from_utf16_lossy(&units))
}

/// The mouse position in a client-area mouse message.
pub(crate) fn point(lparam: LPARAM) -> (f32, f32) {
    (
        (lparam.0 & 0xFFFF) as i16 as f32,
        ((lparam.0 >> 16) & 0xFFFF) as i16 as f32,
    )
}

/// Windows' resize frame at the window's DPI, in pixels.
fn frame_thickness(hwnd: HWND) -> i32 {
    // SAFETY: plain metric queries for this window's DPI.
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// Windows finds the side and bottom borders; the titlebar, its buttons and the top resize edge are in the client
/// area, so they are found here. `HTMAXBUTTON` is what brings Windows 11's Snap Layouts.
/// `tabbed` for the main window, whose tabs are in the titlebar.
pub(crate) fn hit_test(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, tabbed: bool) -> LRESULT {
    // SAFETY: default handling for this window's message.
    let hit = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    let Ok((width, _)) = client_size(hwnd) else { return hit };
    if hit.0 != HTCLIENT as isize {
        return hit;
    }
    let mut point = POINT {
        x: lparam.0 as i16 as i32,
        y: (lparam.0 >> 16) as i16 as i32,
    };
    // SAFETY: hwnd is this window; ScreenToClient converts the point in place.
    let (dpi, zoomed) = unsafe {
        let _ = ScreenToClient(hwnd, &mut point);
        (GetDpiForWindow(hwnd), IsZoomed(hwnd).as_bool())
    };
    let resize = if zoomed { 0.0 } else { frame_thickness(hwnd) as f32 };
    let bar = Titlebar::new(dpi);
    let tabs = match tabbed {
        true => tabs::Layout::new(dpi, width as f32, bar, TABS.load(Ordering::Relaxed)).right(),
        false => 0.0,
    };
    let code = match bar.hit(point.x as f32, point.y as f32, width as f32, resize, tabs) {
        Part::Client => HTCLIENT,
        Part::Caption => HTCAPTION,
        Part::Top => HTTOP,
        Part::TopLeft => HTTOPLEFT,
        Part::TopRight => HTTOPRIGHT,
        Part::Button(Button::Minimise) => HTMINBUTTON,
        Part::Button(Button::Maximise) => HTMAXBUTTON,
        Part::Button(Button::Close) => HTCLOSE,
    };
    LRESULT(code as isize)
}

/// The window button under a non-client mouse message's hit-test code.
fn button(hit: WPARAM) -> Option<Button> {
    match hit.0 as u32 {
        HTMINBUTTON => Some(Button::Minimise),
        HTMAXBUTTON => Some(Button::Maximise),
        HTCLOSE => Some(Button::Close),
        _ => None,
    }
}

/// The window's rectangle on the screen: `[left, top, right, bottom]`.
fn window_rect(hwnd: HWND) -> Result<[i32; 4]> {
    let mut r = RECT::default();
    // SAFETY: hwnd is a live window; r outlives the call.
    unsafe { GetWindowRect(hwnd, &mut r)? };
    Ok([r.left, r.top, r.right, r.bottom])
}

pub(crate) fn client_size(hwnd: HWND) -> Result<(u32, u32)> {
    let mut rect = RECT::default();
    // SAFETY: hwnd is a live window.
    unsafe { GetClientRect(hwnd, &mut rect)? };
    Ok(((rect.right - rect.left) as u32, (rect.bottom - rect.top) as u32))
}

/// Writes clipboard PNG bytes to a fresh random temporary folder under `%TEMP%\kurrilo-paste-<secret>\` wrapped in
/// RAII cleanup.
fn write_temp_png(bytes: &[u8]) -> Option<TempPaste> {
    use std::io::Write as _;
    use std::time::{SystemTime, UNIX_EPOCH};

    let dir = std::env::temp_dir().join(format!("kurrilo-paste-{}", secret()?));
    std::fs::create_dir(&dir).ok()?;
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let path = dir.join(format!("kurrilo-paste-{secs}.png"));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut f) => {
            if f.write_all(bytes).is_ok() {
                return Some(TempPaste::new(path));
            }
            drop(f);
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_dir(&dir);
            None
        }
        Err(_) => {
            let _ = std::fs::remove_dir(&dir);
            None
        }
    }
}

/// Pastes the clipboard's text (opening the in-window paste box if it holds a line break), or encodes a
/// clipboard image to PNG and routes it through the local/SSH/`herdr` file-paste flow.
fn paste(hwnd: HWND) -> LRESULT {
    if let Some(text) = clipboard_text(hwnd) {
        let done = APP.with(|app| app.try_borrow_mut().ok()?.as_mut().map(|app| app.start_paste(text)));
        if let Some(Err(e)) = done {
            fatal(&e.to_string());
        }
        return LRESULT(0);
    }
    let overlay_open = APP.with(|app| {
        app.try_borrow()
            .ok()
            .and_then(|a| {
                a.as_ref().map(|app| {
                    app.confirm.is_some()
                        || app.paste.is_some()
                        || app.pane().search.as_ref().is_some_and(|s| s.focused)
                        || app.palette.is_some()
                        || app.keys.is_some()
                        || app.menu.is_some()
                        || app.naming.is_some()
                })
            })
            .unwrap_or(true)
    });
    if overlay_open {
        return LRESULT(0);
    }
    let Some(bytes) = crate::png::clipboard_png(hwnd) else {
        return LRESULT(0);
    };
    let Some(temp) = write_temp_png(&bytes) else {
        return LRESULT(0);
    };
    let done = APP.with(|app| app.try_borrow_mut().ok()?.as_mut().map(|app| app.paste_image(temp)));
    if let Some(Err(e)) = done {
        fatal(&e.to_string());
    }
    LRESULT(0)
}

/// Drags the focused pane's selection out: its text, and the file it names, if any, on this computer or
/// another.
fn drag_out(hwnd: HWND) -> LRESULT {
    let Some((dragged, shell, launch, max_bytes, folder_zip)) = APP.with(|app| {
        let mut app = app.try_borrow_mut().ok()?;
        let app = app.as_mut()?;
        app.cancel_drop();
        let pane = app.pane();
        Some((
            pane.shown.as_ref()?.dragged.clone()?,
            pane.shell.clone(),
            pane.launch.clone(),
            u64::from(app.config.0.drag_max_size_mb) * 1024 * 1024,
            app.config.0.drag_folder_zip,
        ))
    }) else {
        return LRESULT(0);
    };
    let names = crate::copy::names();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let prompt = drag::Prompt {
        report: &dragged.report,
        proven: dragged.proven,
        finished: dragged.finished,
    };
    let source = dragged
        .link
        .as_deref()
        .and_then(|link| drag::linked(&dragged.text, link, &names));
    // herdr's prompt names the folder herdr started in, not a pane's.
    let via = match shell {
        Shell::Other => launch.as_deref(),
        Shell::Windows | Shell::Wsl { .. } => dragged.via.as_deref(),
    };
    let source = source
        .or_else(|| match &dragged.herdr {
            Some(screen) => drag::herdr(&dragged.text, &prompt, via, &shell, &names, screen, dragged.cells),
            None => drag::source(&dragged.text, &prompt, &shell, &names),
        })
        .map(|s| match via {
            Some(line) => drag::with_ssh(s, line, &shell, &names),
            None => s,
        })
        .filter(|s| match s {
            // A link isn't followed: it could reach the network, or a folder.
            drag::Source::Local(path) => Path::new(path).symlink_metadata().is_ok_and(|m| m.is_file()),
            drag::Source::Remote { .. } | drag::Source::Herdr { .. } => true,
        });
    // A drag that can't start leaves the selection as it was.
    let _ = crate::drag::out(hwnd, &dragged.text, source.as_ref(), max_bytes, folder_zip);
    LRESULT(0)
}

/// Windows' "Animation effects" setting (SPI_GETCLIENTAREAANIMATION), on unless it says off.
fn animations() -> bool {
    let mut on = BOOL(1);
    // SAFETY: a plain query into a BOOL that outlives it.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    on.as_bool()
}

/// Puts `text` on the clipboard with Windows line ends; another program holding it open leaves it as it was.
pub(crate) fn set_clipboard(hwnd: HWND, text: &str) {
    let units: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    // SAFETY: the clipboard is opened and closed here; the buffer is sized for `units` and, once given to the
    // clipboard, is the clipboard's.
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return;
        }
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) {
            let to = GlobalLock(memory).cast::<u16>();
            let given = !to.is_null() && {
                std::ptr::copy_nonoverlapping(units.as_ptr(), to, units.len());
                let _ = GlobalUnlock(memory);
                let _ = EmptyClipboard();
                SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))).is_ok()
            };
            if !given {
                let _ = GlobalFree(Some(memory));
            }
        }
        let _ = CloseClipboard();
    }
}

/// The clipboard's text with Windows line ends made plain, or `None` if it holds none or another program has it open.
pub(crate) fn clipboard_text(hwnd: HWND) -> Option<String> {
    // SAFETY: the clipboard is opened and closed here; the locked buffer is a NUL-terminated UTF-16 string that stays
    // valid until it is unlocked.
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0.into()).ok().and_then(|data| {
            let global = windows::Win32::Foundation::HGLOBAL(data.0);
            let bytes = windows::Win32::System::Memory::GlobalSize(global);
            let ptr = GlobalLock(global).cast::<u16>();
            let text = (!ptr.is_null() && bytes >= 2).then(|| {
                let units = std::slice::from_raw_parts(ptr, bytes / 2);
                let len = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                String::from_utf16_lossy(&units[..len])
            });
            let _ = GlobalUnlock(global);
            text
        });
        let _ = CloseClipboard();
        Some(text?.replace("\r\n", "\n"))
    }
}

/// Shows `message` and exits: a windows-subsystem app has no console to report to.
pub fn fatal(message: &str) -> ! {
    CLOSING.store(true, Ordering::Relaxed);
    // SAFETY: a modal message box with valid strings.
    unsafe { MessageBoxW(None, &HSTRING::from(message), w!("kurrilo"), MB_ICONERROR) };
    std::process::exit(1)
}

/// The modifiers held now, as a trigger has them.
pub(crate) fn mods() -> u8 {
    // SAFETY: reads this thread's keyboard state.
    let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) } < 0;
    [
        (VK_SHIFT, SHIFT),
        (VK_CONTROL, CTRL),
        (VK_MENU, ALT),
        (VK_LWIN, SUPER),
        (VK_RWIN, SUPER),
    ]
    .into_iter()
    .filter(|&(key, _)| held(key))
    .fold(0, |mods, (_, bit)| mods | bit)
}

/// The character a virtual key types on the current layout, in lower case.
pub(crate) fn typed(vk: u16) -> Option<char> {
    // SAFETY: a pure lookup in the current keyboard layout. Dead keys set the top bit, so give no character.
    char::from_u32(unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_CHAR) }).and_then(|c| c.to_lowercase().next())
}

/// Ghostty's name for a virtual key, for shortcuts. Letters and digits are by the key's meaning on the current layout,
/// where Ghostty's `key_a` means a position on a US keyboard.
pub(crate) fn key_name(vk: u16) -> Option<&'static str> {
    let name = match vk {
        0x08 => "backspace",
        0x09 => "tab",
        0x0D => "enter",
        0x1B => "escape",
        0x20 => "space",
        0x21 => "page_up",
        0x22 => "page_down",
        0x23 => "end",
        0x24 => "home",
        0x25 => "arrow_left",
        0x26 => "arrow_up",
        0x27 => "arrow_right",
        0x28 => "arrow_down",
        0x2D => "insert",
        0x2E => "delete",
        0x6A => "numpad_multiply",
        0x6B => "numpad_add",
        0x6D => "numpad_subtract",
        0x6E => "numpad_decimal",
        0x6F => "numpad_divide",
        0x30..=0x39 => return KEYS.iter().copied().find(|k| *k == format!("digit_{}", vk - 0x30)),
        0x41..=0x5A => {
            return KEYS
                .iter()
                .copied()
                .find(|k| *k == format!("key_{}", (vk as u8 + 32) as char));
        }
        0x60..=0x69 => return KEYS.iter().copied().find(|k| *k == format!("numpad_{}", vk - 0x60)),
        0x70..=0x87 => return KEYS.iter().copied().find(|k| *k == format!("f{}", vk - 0x6F)),
        _ => return None,
    };
    Some(name)
}

/// kurrilo's logo, icon resource 1 (`assets/kurrilo.ico`), at a system icon size: Windows picks the nearest picture.
/// Shared, so it is never destroyed; none if it can't be loaded, and Windows shows its default.
pub(crate) fn logo(size: SYSTEM_METRICS_INDEX) -> HICON {
    // SAFETY: plain queries; resource 1 is an integer ID, which Windows takes in place of a name.
    unsafe {
        let n = GetSystemMetrics(size);
        let instance = GetModuleHandleW(None).ok().map(Into::into);
        LoadImageW(instance, PCWSTR(1 as _), IMAGE_ICON, n, n, LR_SHARED)
            .map_or_else(|_| HICON::default(), |h| HICON(h.0))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_is_standard() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
        assert_eq!(super::base64(b""), "");
    }
}
