//! The quick terminal. `kurrilo --quick` is the resident: it holds the global key, the tray icon and the quick
//! window, and stays while a global key is set. Any kurrilo whose config sets one starts it if none is running.

use kurrilo_config::keybind::{self, ALT, Action, CTRL, Key, SHIFT, SUPER, Trigger};
use kurrilo_config::{BackgroundBlur, Config};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::sync::OnceLock;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HLOCAL, HWND, LPARAM, LocalFree, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentThreadId, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
    VkKeyScanW,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, HICON,
    MF_SEPARATOR, MF_STRING, PostMessageW, RegisterWindowMessageW, SM_CXSMICON, SPI_GETWORKAREA,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow, SystemParametersInfoW, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_APP, WM_NULL,
};
use windows::core::{BOOL, HSTRING, w};

/// The tray icon's messages.
pub(crate) const WM_TRAY: u32 = WM_APP + 7;
/// The slide's steps.
pub(crate) const SLIDE_TIMER: usize = 3;
const HOTKEY: i32 = 1;

/// The tray menu's commands.
pub(crate) const SHOW: usize = 1;
pub(crate) const NEW_WINDOW: usize = 2;
pub(crate) const SETTINGS: usize = 3;
pub(crate) const QUIT: usize = 4;
pub(crate) const KEYS: usize = 5;

/// Per-user mutex name (`Local\kurrilo-quick-<sid>`) so another user can't squat it.
fn mutex_name() -> HSTRING {
    match crate::token::user() {
        Some(sid) => HSTRING::from(format!("Local\\kurrilo-quick-{sid}")),
        None => HSTRING::from("Local\\kurrilo-quick"),
    }
}

/// Starts the resident, unless the config sets no global key or one is running.
pub(crate) fn ensure(config: &Config) {
    if config.quick_key.is_none() {
        return;
    }
    let name = mutex_name();
    // SAFETY: valid HSTRING; the handle is closed at once.
    if let Ok(running) = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name) } {
        // SAFETY: our handle.
        let _ = unsafe { CloseHandle(running) };
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--quick").spawn();
    }
}

/// Whether this process is the one resident; it then holds the mutex for its life.
pub(crate) fn take() -> bool {
    static HELD: OnceLock<OwnedHandle> = OnceLock::new();
    let name = mutex_name();
    let sddl = crate::token::user().map(|u| format!("O:{u}D:P(A;;GA;;;{u})S:(ML;;NWNR;;;ME)"));
    // SAFETY: optional SDDL descriptor freed after CreateMutexW; handle stored for process lifetime.
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let has_sd = sddl.is_some_and(|s| {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(s), SDDL_REVISION_1, &mut sd, None)
                .is_ok()
        });
        let attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let created = CreateMutexW(has_sd.then_some(&attrs), true, &name);
        let existed = GetLastError() == ERROR_ALREADY_EXISTS;
        if has_sd {
            let _ = LocalFree(Some(HLOCAL(sd.0)));
        }
        match created {
            Ok(handle) if !existed => {
                let _ = HELD.set(OwnedHandle::from_raw_handle(handle.0));
                true
            }
            Ok(handle) => {
                let _ = CloseHandle(handle);
                false
            }
            Err(_) => false,
        }
    }
}

/// Registers the config's global key for `hwnd`, replacing any before; a warning when it can't.
pub(crate) fn register(hwnd: HWND, config: &Config) -> Option<String> {
    // SAFETY: our window and id; failing means nothing was registered.
    let _ = unsafe { UnregisterHotKey(Some(hwnd), HOTKEY) };
    let (trigger, line) = config.quick_key.as_ref()?;
    let label = keybind::label(trigger);
    let Some((mods, vk)) = virtual_key(trigger) else {
        return Some(format!("{line}: {label} can't be a global key on this keyboard"));
    };
    // SAFETY: as above.
    match unsafe { RegisterHotKey(Some(hwnd), HOTKEY, mods | MOD_NOREPEAT, vk) } {
        Ok(()) => None,
        Err(_) => Some(format!(
            "{line}: another app already uses {label}, so the quick terminal has no key. Choose another key in the config."
        )),
    }
}

fn virtual_key(trigger: &Trigger) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let vk = match trigger.key {
        Key::Named(name) => (1..=0xFE).find(|&vk| crate::win::key_name(vk) == Some(name))?,
        Key::Char(c) => {
            // SAFETY: a plain query of the keyboard layout.
            let scan = u16::try_from(unsafe { VkKeyScanW(u16::try_from(u32::from(c)).ok()?) }).ok()?;
            // A character the layout types only with Shift, Ctrl or AltGr can't be a key of its own.
            (scan >> 8 == 0).then_some(scan & 0xFF)?
        }
    };
    let mut mods = HOT_KEY_MODIFIERS(0);
    for (bit, m) in [
        (SHIFT, MOD_SHIFT),
        (CTRL, MOD_CONTROL),
        (ALT, MOD_ALT),
        (SUPER, MOD_WIN),
    ] {
        if trigger.mods & bit != 0 {
            mods |= m;
        }
    }
    Some((mods, vk.into()))
}

/// Gives `hwnd` the keyboard. Windows refuses SetForegroundWindow to a process that isn't in front, even on its own
/// global key, unless its thread shares input with the window in front for the call.
pub(crate) fn take_keyboard(hwnd: HWND) {
    // SAFETY: plain calls on live windows and threads; the threads are detached again.
    unsafe {
        let front = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let me = GetCurrentThreadId();
        let joined = front != 0 && front != me && AttachThreadInput(me, front, true).as_bool();
        let _ = SetForegroundWindow(hwnd);
        if joined {
            let _ = AttachThreadInput(me, front, false);
        }
    }
}

/// Applies Windows 11 DWM backdrop (`none`, `acrylic`, `mica`, `mica-alt`) and dark/light tint behind a
/// DirectComposition window. The quick terminal defaults to 86% acrylic when `opacity` and `blur` are unset.
pub(crate) fn backdrop(hwnd: HWND, background: [u8; 3], opacity: f32, blur: BackgroundBlur, quick: bool) {
    let [r, g, b] = background.map(f32::from);
    let dark = BOOL::from(0.299 * r + 0.587 * g + 0.114 * b < 127.5);
    let eff_opacity = if quick && opacity >= 1.0 { 0.86 } else { opacity };
    let eff_blur = if quick && opacity >= 1.0 && blur == BackgroundBlur::None {
        BackgroundBlur::Acrylic
    } else if eff_opacity < 1.0 {
        blur
    } else {
        BackgroundBlur::None
    };
    let kind = match eff_blur {
        BackgroundBlur::None => DWMSBT_NONE,
        BackgroundBlur::Acrylic => DWMSBT_TRANSIENTWINDOW,
        BackgroundBlur::Mica => DWMSBT_MAINWINDOW,
        BackgroundBlur::MicaAlt => DWMSBT_TABBEDWINDOW,
    };
    let margins = if eff_blur == BackgroundBlur::None {
        MARGINS::default()
    } else {
        MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        }
    };
    // SAFETY: hwnd is a live window; each value is the attribute's documented type and size.
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, std::ptr::from_ref(&kind).cast(), 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, std::ptr::from_ref(&dark).cast(), 4);
    }
}

/// The quick terminal's rectangle on the primary monitor, and where it slides from.
pub(crate) fn place(config: &Config) -> ([i32; 4], [i32; 4]) {
    let mut area = RECT::default();
    // SAFETY: plain queries, with an output that outlives them. The system DPI is the primary monitor's at sign-in.
    let dpi = unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut area).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        GetDpiForSystem()
    };
    let rect = config
        .quick
        .rect([area.left, area.top, area.right, area.bottom], dpi as f32 / 96.0);
    (rect, config.quick.away(rect))
}

/// Shows or removes the tray icon.
pub(crate) fn tray(hwnd: HWND, shown: bool) {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: if shown {
            crate::win::logo(SM_CXSMICON)
        } else {
            HICON::default()
        },
        ..Default::default()
    };
    let tip: Vec<u16> = "kurrilo: show or hide the quick terminal".encode_utf16().collect();
    data.szTip[..tip.len()].copy_from_slice(&tip);
    // SAFETY: a filled-in structure for our window.
    unsafe {
        let _ = Shell_NotifyIconW(if shown { NIM_ADD } else { NIM_DELETE }, &data);
    }
}

/// The message Explorer sends when it (re)starts, after which the tray icon must be added again.
pub(crate) fn taskbar_created() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    // SAFETY: a constant name.
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

/// The tray menu at the pointer; the command chosen.
pub(crate) fn menu(hwnd: HWND, config: &Config) -> Option<usize> {
    let key = |t: Option<&Trigger>| t.map(|t| format!("\t{}", keybind::label(t))).unwrap_or_default();
    let bound = |action| config.keybinds.iter().find(|(_, a)| *a == action).map(|(t, _)| t);
    // SAFETY: a menu we make, show and destroy here, for our own window.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let item = |id, text: String| AppendMenuW(menu, MF_STRING, id, &HSTRING::from(text));
        let _ = item(
            SHOW,
            format!("Show quick terminal{}", key(config.quick_key.as_ref().map(|(t, _)| t))),
        );
        let _ = item(NEW_WINDOW, "New window".into());
        let _ = item(SETTINGS, format!("Settings{}", key(bound(Action::OpenConfig))));
        let _ = item(
            KEYS,
            format!("Keyboard shortcuts{}", key(bound(Action::ToggleKeybinds))),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = item(QUIT, "Quit kurrilo".into());
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // So the menu closes on a click elsewhere (TrackPopupMenu's documented need).
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        usize::try_from(chosen.0).ok().filter(|&c| c != 0)
    }
}
