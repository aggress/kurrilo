//! The Win32 side: COM1, processes, windows, input and the two USB drives.

use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::{Command, Output};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Win32::Devices::Communication::{COMMTIMEOUTS, DCB, NOPARITY, ONESTOPBIT, SetCommState, SetCommTimeouts};
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_ALL, GENERIC_READ, GENERIC_WRITE, HANDLE, HANDLE_FLAG_INHERIT, HWND, LPARAM, POINT, RECT,
    SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::Security::{
    ACL, ACL_REVISION, AddAccessAllowedAce, CreateRestrictedToken, CreateWellKnownSid, GetLengthSid,
    GetTokenInformation, InitializeAcl, LUA_TOKEN, PSID, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES,
    SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DEFAULT_DACL, TOKEN_DUPLICATE,
    TOKEN_MANDATORY_LABEL, TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER, TokenDefaultDacl, TokenIntegrityLevel, TokenOwner,
    TokenUser, WinLocalSystemSid, WinMediumLabelSid,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FlushFileBuffers, GetLogicalDrives,
    GetVolumeInformationW, OPEN_EXISTING,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateProcessAsUserW, CreateProcessW, GetCurrentProcess, GetCurrentThreadId, GetExitCodeProcess,
    INFINITE, OpenProcess, OpenProcessToken, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, STARTF_USESTDHANDLES, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GW_OWNER, GetClassNameW, GetClientRect, GetDlgItemTextW, GetForegroundWindow,
    GetSystemMetrics, GetWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    MB_OK, MessageBoxW, PostMessageW, SC_CLOSE, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SW_MAXIMIZE, SW_RESTORE, SWP_NOMOVE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos,
    ShowWindow, WM_SYSCOMMAND,
};
use windows::core::{BOOL, HSTRING, PWSTR};

use crate::protocol::{Button, Integrity, Op, Request, answer, chord, command_line, log_pixels, plain_name, run_exe};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Activates Windows' own licence, then prints its LicenseStatus (1 is licensed) and the minutes left. No double quotes,
/// which the command line would have to escape.
const ACTIVATE: &str = "$ErrorActionPreference = 'Stop'; \
    $p = Get-CimInstance SoftwareLicensingProduct -Filter \
    'ApplicationID = ''55c92734-d682-4d71-983e-d6ec3f16059f'' AND PartialProductKey IS NOT NULL' | Select-Object -First 1; \
    $p | Invoke-CimMethod -MethodName Activate | Out-Null; \
    $p = Get-CimInstance -InputObject $p; '{0} {1}' -f $p.LicenseStatus, $p.GracePeriodRemaining";

const IN: &str = r"C:\run\in";
const OUT: &str = r"C:\run\out";
/// How long `put` and `get` wait for the driver's USB drive to appear.
const DRIVE_WAIT: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Helper {
    /// The processes `run` started, by pid.
    children: HashMap<u32, OwnedHandle>,
    /// The process `run` started last, whose window the window requests act on.
    last: Option<u32>,
    /// Started once the answer is sent: a sign-out or shutdown would otherwise cut it off.
    then: Option<Command>,
}

pub fn run() -> Result<()> {
    // SAFETY: called before any window exists.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };
    // Another program at sign-in may hold the port for a moment.
    let mut tries = 0;
    let mut port = loop {
        match fs::OpenOptions::new().read(true).write(true).open(r"\\.\COM1") {
            Err(_) if tries < 60 => tries += 1,
            port => break port?,
        }
        sleep(Duration::from_secs(1));
    };
    // Return from a read as soon as any byte arrives, rather than when the buffer is full.
    let timeouts = COMMTIMEOUTS {
        ReadIntervalTimeout: u32::MAX,
        ReadTotalTimeoutMultiplier: u32::MAX,
        ReadTotalTimeoutConstant: u32::MAX - 1,
        ..Default::default()
    };
    // Every byte as sent: the guest's default was 7 data bits, which mangled UTF-8. Only
    // fBinary and DTR and RTS held on are set, so no flow control, parity checks or dropped NULs; the rate means nothing
    // to QEMU.
    let dcb = DCB {
        DCBlength: size_of::<DCB>() as u32,
        BaudRate: 115_200,
        _bitfield: 1 | 1 << 4 | 1 << 12,
        ByteSize: 8,
        Parity: NOPARITY,
        StopBits: ONESTOPBIT,
        ..Default::default()
    };
    // SAFETY: the handle is the open port.
    unsafe {
        SetCommState(HANDLE(port.as_raw_handle()), &dcb)?;
        SetCommTimeouts(HANDLE(port.as_raw_handle()), &timeouts)?;
    }
    writeln!(port, r#"{{"ready":true}}"#)?;

    let mut helper = Helper::default();
    let mut lines = BufReader::new(port.try_clone()?);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        // Bytes, not a String: a half line left by a state load may not be UTF-8, and must not end the helper.
        lines.read_until(b'\n', &mut bytes)?;
        let line = String::from_utf8_lossy(&bytes);
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Request>(&line) {
            Ok(request) => answer(Some(request.id), helper.handle(request.op).map_err(|e| e.to_string())),
            Err(e) => answer(None, Err(format!("bad request: {e}"))),
        };
        writeln!(port, "{reply}")?;
        if let Some(mut then) = helper.then.take() {
            then.spawn()?;
        }
    }
}

impl Helper {
    fn handle(&mut self, op: Op) -> Result<Value> {
        Ok(match op {
            // SAFETY: no arguments.
            Op::Ping => json!({ "dpi": unsafe { GetDpiForSystem() } }),
            Op::Put => {
                // What an earlier run started would hold its exe and keep it in `C:\run\in` for `run` to start by name.
                for (_, child) in self.children.drain() {
                    let child = HANDLE(child.as_raw_handle());
                    // SAFETY: a process handle `run` owns; the wait lets go of the exe before the folder is emptied.
                    unsafe {
                        let _ = TerminateProcess(child, 1);
                        WaitForSingleObject(child, 10_000);
                    }
                }
                self.last = None;
                for dir in [IN, OUT] {
                    match fs::remove_dir_all(dir) {
                        Err(e) if e.kind() != ErrorKind::NotFound => return Err(format!("emptying {dir}: {e}").into()),
                        _ => fs::create_dir_all(dir)?,
                    }
                }
                json!({ "files": copy_tree(Path::new(&drive("IN")?), Path::new(IN), false)? })
            }
            Op::Run { exe, args, integrity } => {
                let name = run_exe(exe.as_deref())?;
                let line = command_line(name, &args)?;
                // A medium run's token fails closed: any error ends the run, never a high start instead.
                let token = if integrity == Integrity::Medium {
                    Some(medium_token()?)
                } else {
                    None
                };
                // Named by pid once it is known; Rust opens files sharing delete, so they can be renamed while open.
                let (out, err) = (Path::new(OUT).join("run.out"), Path::new(OUT).join("run.err"));
                let (pid, child) = spawn(
                    &Path::new(IN).join(name),
                    line,
                    token.as_ref(),
                    &fs::File::create(&out)?,
                    &fs::File::create(&err)?,
                )?;
                self.children.insert(pid, child);
                self.last = Some(pid);
                fs::rename(out, format!("{OUT}\\{pid}.out"))?;
                fs::rename(err, format!("{OUT}\\{pid}.err"))?;
                json!({ "pid": pid })
            }
            Op::Wait { pid, timeout_ms } => {
                let child = HANDLE(
                    self.children
                        .get(&pid)
                        .ok_or("not a process run started")?
                        .as_raw_handle(),
                );
                // SAFETY: a process handle `run` owns. A timeout past u32 waits until it exits, as before.
                match unsafe { WaitForSingleObject(child, timeout_ms.min(INFINITE as u64) as u32) } {
                    WAIT_OBJECT_0 => {
                        let mut code = 0;
                        // SAFETY: as above; the process has ended.
                        unsafe { GetExitCodeProcess(child, &mut code)? };
                        json!({ "exit": code as i32 })
                    }
                    WAIT_TIMEOUT => json!({ "running": true }),
                    _ => return Err(windows::core::Error::from_thread().into()),
                }
            }
            Op::Text { text } => {
                focus(self.window()?);
                let inputs: Vec<INPUT> = text
                    .encode_utf16()
                    .flat_map(|unit| [false, true].map(|up| key(0, unit, KEYEVENTF_UNICODE, up)))
                    .collect();
                send(&inputs)?;
                Value::Null
            }
            Op::Keys { keys } => {
                let chords = keys
                    .iter()
                    .map(|k| chord(k))
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                focus(self.window()?);
                for c in chords {
                    let flags = if c.extended {
                        KEYEVENTF_EXTENDEDKEY
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    };
                    let down = c.modifiers.iter().map(|&m| vk(m, KEYBD_EVENT_FLAGS(0), false));
                    let up = c.modifiers.iter().rev().map(|&m| vk(m, KEYBD_EVENT_FLAGS(0), true));
                    let inputs: Vec<INPUT> = down
                        .chain([vk(c.key, flags, false), vk(c.key, flags, true)])
                        .chain(up)
                        .collect();
                    send(&inputs)?;
                }
                Value::Null
            }
            Op::Resize { width, height } => {
                let hwnd = self.window()?;
                let (mut outer, mut client) = (RECT::default(), RECT::default());
                // SAFETY: hwnd is a live window; the rectangles are written on return.
                unsafe {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    GetWindowRect(hwnd, &mut outer)?;
                    GetClientRect(hwnd, &mut client)?;
                    let border_w = (outer.right - outer.left) - client.right;
                    let border_h = (outer.bottom - outer.top) - client.bottom;
                    SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        width + border_w,
                        height + border_h,
                        SWP_NOMOVE | SWP_NOZORDER,
                    )?;
                }
                Value::Null
            }
            Op::Maximise | Op::Restore => {
                let how = if matches!(op, Op::Maximise) {
                    SW_MAXIMIZE
                } else {
                    SW_RESTORE
                };
                // SAFETY: showing a live window; the result is its previous visibility.
                let _ = unsafe { ShowWindow(self.window()?, how) };
                Value::Null
            }
            Op::Close => {
                // SAFETY: posting to a live window.
                unsafe {
                    PostMessageW(
                        Some(self.window()?),
                        WM_SYSCOMMAND,
                        WPARAM(SC_CLOSE as usize),
                        LPARAM(0),
                    )?
                };
                Value::Null
            }
            Op::Mouse { at, to, clicks, button } => {
                let hwnd = self.window()?;
                focus(hwnd);
                let mut origin = POINT::default();
                // SAFETY: hwnd is a live window.
                let _ = unsafe { ClientToScreen(hwnd, &mut origin) };
                let screen = |[x, y]: [i32; 2]| [origin.x + x, origin.y + y];
                let (down, up) = match button {
                    Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                    Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                    Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
                };
                let from = screen(at);
                send(&[mouse(from, MOUSEEVENTF_MOVE)])?;
                if let Some(to) = to {
                    send(&[mouse(from, down)])?;
                    // In steps, as a hand drags, so the window sees the moves between.
                    let to = screen(to);
                    for i in 1..=20 {
                        sleep(Duration::from_millis(15));
                        let along = |a: i32, b: i32| a + (b - a) * i / 20;
                        send(&[mouse([along(from[0], to[0]), along(from[1], to[1])], MOUSEEVENTF_MOVE)])?;
                    }
                    send(&[mouse(to, up)])?;
                } else {
                    let presses: Vec<INPUT> = (0..clicks).flat_map(|_| [mouse(from, down), mouse(from, up)]).collect();
                    send(&presses)?;
                }
                Value::Null
            }
            Op::Shot => {
                let hwnd = self.window()?;
                focus(hwnd);
                // Let DWM compose the raised window before the driver's screendump.
                sleep(Duration::from_millis(300));
                let (mut frame, mut client) = (RECT::default(), RECT::default());
                let mut origin = POINT::default();
                // SAFETY: hwnd is a live window; the out-params are sized for their types.
                unsafe {
                    DwmGetWindowAttribute(
                        hwnd,
                        DWMWA_EXTENDED_FRAME_BOUNDS,
                        (&raw mut frame).cast(),
                        size_of::<RECT>() as u32,
                    )?;
                    GetClientRect(hwnd, &mut client)?;
                    let _ = ClientToScreen(hwnd, &mut origin);
                }
                json!({
                    "frame": [frame.left, frame.top, frame.right, frame.bottom],
                    "client": [origin.x, origin.y, origin.x + client.right, origin.y + client.bottom],
                })
            }
            Op::Procs => json!({ "procs": procs()? }),
            Op::Mem => {
                let mut m = MEMORYSTATUSEX {
                    dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                    ..Default::default()
                };
                // SAFETY: m is sized as the call requires.
                unsafe { GlobalMemoryStatusEx(&mut m)? };
                let mib = |b: u64| b >> 20;
                json!({
                    "total": mib(m.ullTotalPhys),
                    "avail": mib(m.ullAvailPhys),
                    "commit": mib(m.ullTotalPageFile - m.ullAvailPageFile),
                })
            }
            Op::Msgbox => {
                let boxes: Vec<Value> = top_windows()
                    .into_iter()
                    .filter(|&h| class(h) == "#32770")
                    .map(|h| {
                        let mut text = [0u16; 2048];
                        // SAFETY: a live dialog; 0xFFFF is the id of a message box's text.
                        let n = unsafe { GetDlgItemTextW(h, 0xFFFF, &mut text) } as usize;
                        json!({ "title": title(h), "text": String::from_utf16_lossy(&text[..n]) })
                    })
                    .collect();
                json!({ "boxes": boxes })
            }
            Op::Get => {
                let drive = drive("OUT")?;
                let files = copy_tree(Path::new(OUT), Path::new(&drive), true)?;
                dismount(&drive)?;
                json!({ "files": files })
            }
            Op::Scale { percent } => {
                let desktop = r"HKCU\Control Panel\Desktop";
                let dword = |name: &str, value: u32| {
                    checked(
                        Command::new("reg")
                            .args(["add", desktop, "/v", name, "/t", "REG_DWORD", "/d"])
                            .args([value.to_string().as_str(), "/f"]),
                    )
                };
                dword("LogPixels", log_pixels(percent)?)?;
                dword("Win8DpiScaling", 1)?;
                self.then = Some(shutdown(&["/l"]));
                Value::Null
            }
            Op::Activate => {
                let out = checked(Command::new("powershell.exe").args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    ACTIVATE,
                ]))?;
                let text = String::from_utf8_lossy(&out.stdout);
                let mut words = text.split_whitespace().map(str::parse::<u32>);
                match (words.next(), words.next()) {
                    (Some(Ok(status)), Some(Ok(minutes))) => json!({ "licensed": status == 1, "minutes": minutes }),
                    _ => return Err(format!("unexpected licence status {text:?}").into()),
                }
            }
            Op::Shutdown => {
                self.then = Some(shutdown(&["/s", "/t", "0"]));
                Value::Null
            }
        })
    }

    /// The last run's visible top-level window.
    fn window(&self) -> Result<HWND> {
        let pid = self.last.ok_or("nothing has been run")?;
        top_windows()
            .into_iter()
            .find(|&h| {
                let mut owner = 0;
                // SAFETY: h is a live window.
                unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
                // SAFETY: as above.
                owner == pid && unsafe { GetWindow(h, GW_OWNER) }.is_err() && class(h) != "#32770"
            })
            .ok_or_else(|| "the last run has no window".into())
    }
}

/// Puts an error on screen: a windowed helper has no console, and COM1 may be what failed, so a screenshot is where
/// the builder sees it.
pub fn show(text: &str) {
    // SAFETY: no owner window; the strings outlive the call.
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("kurrilo-helper"), MB_OK) };
}

/// Runs a command to its end and fails with its error output unless it succeeded.
fn checked(command: &mut Command) -> Result<Output> {
    let out = command.output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{:?} failed: {}", command.get_program(), err.trim()).into());
    }
    Ok(out)
}

fn shutdown(args: &[&str]) -> Command {
    let mut command = Command::new("shutdown");
    command.args(args);
    command
}

/// Visible top-level windows, message boxes included.
fn top_windows() -> Vec<HWND> {
    extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the Vec passed to EnumWindows below, alive for the call.
        let found = unsafe { &mut *(found.0 as *mut Vec<HWND>) };
        // SAFETY: hwnd is a live window.
        if unsafe { IsWindowVisible(hwnd).as_bool() } {
            found.push(hwnd);
        }
        true.into()
    }
    let mut found = Vec::new();
    // SAFETY: the callback only touches `found`, which outlives the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
    found
}

fn class(hwnd: HWND) -> String {
    let mut name = [0u16; 64];
    // SAFETY: a live window and a buffer of its stated length.
    let n = unsafe { GetClassNameW(hwnd, &mut name) } as usize;
    String::from_utf16_lossy(&name[..n])
}

fn title(hwnd: HWND) -> String {
    let mut text = [0u16; 256];
    // SAFETY: a live window and a buffer of its stated length.
    let n = unsafe { GetWindowTextW(hwnd, &mut text) } as usize;
    String::from_utf16_lossy(&text[..n])
}

/// Brings `hwnd` to the front. Windows lets only the foreground thread do that, so borrow its input state first.
fn focus(hwnd: HWND) {
    // SAFETY: plain window calls; the thread input is detached again before returning.
    unsafe {
        let foreground = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let me = GetCurrentThreadId();
        let attached = foreground != me && AttachThreadInput(foreground, me, true).as_bool();
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(foreground, me, false);
        }
    }
}

fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: if up { flags | KEYEVENTF_KEYUP } else { flags },
                ..Default::default()
            },
        },
    }
}

fn vk(code: u16, flags: KEYBD_EVENT_FLAGS, up: bool) -> INPUT {
    // SAFETY: a pure lookup.
    let scan = unsafe { MapVirtualKeyW(code as u32, MAPVK_VK_TO_VSC) } as u16;
    key(code, scan, flags, up)
}

/// A mouse event at a screen point, in physical pixels.
fn mouse([x, y]: [i32; 2], flags: MOUSE_EVENT_FLAGS) -> INPUT {
    // SendInput's absolute moves are 0 to 65535 across the virtual screen.
    // SAFETY: pure lookups.
    let [left, top, width, height] = [
        SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
        SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN,
    ]
    .map(|m| unsafe { GetSystemMetrics(m) });
    // Rounded up, so Windows' mapping back (n * size / 65536, rounded down) lands on the same pixel.
    let scale =
        |v: i32, start: i32, size: i32| (((v - start) as i64 * 65536 + size as i64 - 1) / size.max(1) as i64) as i32;
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: scale(x, left, width),
                dy: scale(y, top, height),
                dwFlags: flags | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                ..Default::default()
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<()> {
    // SAFETY: a slice of initialised keyboard inputs.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) } as usize;
    if sent != inputs.len() {
        return Err(windows::core::Error::from_thread().into());
    }
    // Give the target's queue time to take them before the next request.
    sleep(Duration::from_millis(50));
    Ok(())
}

fn procs() -> Result<Vec<Value>> {
    // SAFETY: the snapshot handle is closed below; each entry is sized as Process32FirstW requires.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more && out.len() < 1000 {
            let name = &entry.szExeFile;
            let name = String::from_utf16_lossy(&name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())]);
            let mut path = None;
            if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(
                    process,
                    PROCESS_NAME_WIN32,
                    windows::core::PWSTR(buf.as_mut_ptr()),
                    &mut len,
                )
                .is_ok()
                {
                    path = Some(String::from_utf16_lossy(&buf[..len as usize]));
                }
                let _ = CloseHandle(process);
            }
            out.push(
                json!({ "pid": entry.th32ProcessID, "parent": entry.th32ParentProcessID, "name": name, "path": path }),
            );
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        Ok(out)
    }
}

/// The root of the drive with volume label `label`, waiting up to [`DRIVE_WAIT`] for it.
fn drive(label: &str) -> Result<String> {
    let deadline = Instant::now() + DRIVE_WAIT;
    loop {
        // SAFETY: plain queries of drive roots.
        let found = (0..26u8)
            .filter(|i| unsafe { GetLogicalDrives() } & (1 << i) != 0)
            .find_map(|i| {
                let root = format!("{}:\\", (b'A' + i) as char);
                let mut name = [0u16; 64];
                unsafe {
                    (GetVolumeInformationW(&HSTRING::from(&root), Some(&mut name), None, None, None, None).is_ok()
                        && String::from_utf16_lossy(&name[..name.iter().position(|&c| c == 0).unwrap_or(0)])
                            .eq_ignore_ascii_case(label))
                    .then_some(root)
                }
            });
        if let Some(root) = found {
            return Ok(root);
        }
        if Instant::now() >= deadline {
            return Err(format!("no drive labelled {label}").into());
        }
        sleep(Duration::from_millis(250));
    }
}

/// Copies the files under `from` into `to`, returning how many. With `plain`, every name must pass [`plain_name`].
fn copy_tree(from: &Path, to: &Path, plain: bool) -> Result<usize> {
    let mut count = 0;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .filter(|n| !plain || plain_name(n))
            .ok_or_else(|| format!("{:?}: names must be letters, digits, '.', '_' or '-'", entry.path()))?;
        // A FAT stick's own metadata folder is not the driver's.
        if name.eq_ignore_ascii_case("System Volume Information") {
            continue;
        }
        let target = to.join(name);
        if entry.file_type()?.is_dir() {
            fs::create_dir_all(&target)?;
            count += copy_tree(&entry.path(), &target, plain)?;
        } else {
            fs::copy(entry.path(), &target).map_err(|e| format!("copying {name}: {e}"))?;
            count += 1;
        }
    }
    Ok(count)
}

/// Flushes and dismounts the volume at `root` (`E:\`) so the driver can unplug it safely.
fn dismount(root: &str) -> Result<()> {
    let device = format!(r"\\.\{}", root.trim_end_matches('\\'));
    // SAFETY: the volume handle is closed on every path below.
    unsafe {
        let volume = CreateFileW(
            &HSTRING::from(device),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )?;
        let result = FlushFileBuffers(volume)
            .map_err(|e| format!("flushing {root}: {e}"))
            .and_then(|()| {
                // Defender opens each file just written to scan it, and the lock is refused while it does. A dismount
                // without the lock still ends every handle, and everything is flushed.
                let deadline = Instant::now() + Duration::from_secs(5);
                while DeviceIoControl(volume, FSCTL_LOCK_VOLUME, None, 0, None, 0, None, None).is_err()
                    && Instant::now() < deadline
                {
                    sleep(Duration::from_millis(200));
                }
                DeviceIoControl(volume, FSCTL_DISMOUNT_VOLUME, None, 0, None, 0, None, None)
                    .map_err(|e| format!("dismounting {root}: {e}"))
            });
        let _ = CloseHandle(volume);
        Ok(result?)
    }
}

/// The helper's token made a standard user's: Administrators deny-only, a standard user's privileges (LUA_TOKEN), medium
/// integrity, and owned by the user with a default DACL for the user and SYSTEM, since the administrators' grants no
/// longer apply to it (the child must still open its own token and process).
fn medium_token() -> Result<OwnedHandle> {
    // SAFETY: each handle is owned as soon as it is made; every buffer is aligned for its structure and as long as the
    // length passed; the SIDs outlive the calls that copy them into the token.
    unsafe {
        let mut own = HANDLE::default();
        let access = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT;
        OpenProcessToken(GetCurrentProcess(), access, &mut own)?;
        let own = OwnedHandle::from_raw_handle(own.0);
        let mut token = HANDLE::default();
        CreateRestrictedToken(HANDLE(own.as_raw_handle()), LUA_TOKEN, None, None, None, &mut token)?;
        let token = OwnedHandle::from_raw_handle(token.0);
        let t = HANDLE(token.as_raw_handle());

        let mut user = [0u64; 64];
        let mut n = 0;
        GetTokenInformation(
            t,
            TokenUser,
            Some(user.as_mut_ptr().cast()),
            size_of_val(&user) as u32,
            &mut n,
        )?;
        let user = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let owner = TOKEN_OWNER { Owner: user };
        SetTokenInformation(
            t,
            TokenOwner,
            (&raw const owner).cast(),
            size_of::<TOKEN_OWNER>() as u32,
        )?;

        let mut system = [0u64; SECURITY_MAX_SID_SIZE as usize / 8 + 1];
        let system = well_known(WinLocalSystemSid, &mut system)?;
        let mut acl = [0u64; 64];
        let list = acl.as_mut_ptr().cast::<ACL>();
        InitializeAcl(list, size_of_val(&acl) as u32, ACL_REVISION)?;
        for sid in [user, system] {
            AddAccessAllowedAce(list, ACL_REVISION, GENERIC_ALL.0, sid)?;
        }
        let dacl = TOKEN_DEFAULT_DACL { DefaultDacl: list };
        SetTokenInformation(
            t,
            TokenDefaultDacl,
            (&raw const dacl).cast(),
            size_of::<TOKEN_DEFAULT_DACL>() as u32,
        )?;

        let mut medium = [0u64; SECURITY_MAX_SID_SIZE as usize / 8 + 1];
        let medium = well_known(WinMediumLabelSid, &mut medium)?;
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: medium,
                Attributes: SE_GROUP_INTEGRITY as u32,
            },
        };
        let length = size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(medium);
        SetTokenInformation(t, TokenIntegrityLevel, (&raw const label).cast(), length)?;
        Ok(token)
    }
}

/// A well-known SID written into `buffer`.
fn well_known(kind: windows::Win32::Security::WELL_KNOWN_SID_TYPE, buffer: &mut [u64]) -> Result<PSID> {
    let sid = PSID(buffer.as_mut_ptr().cast());
    let mut n = size_of_val(buffer) as u32;
    // SAFETY: a buffer of `n` bytes, at least SECURITY_MAX_SID_SIZE.
    unsafe { CreateWellKnownSid(kind, None, Some(sid), &mut n)? };
    Ok(sid)
}

/// Starts `exe` in `C:\run\in` with `token` (the helper's own when there is none), its stdout and stderr in `out` and
/// `err` and no stdin. Only those two handles are made inheritable, and the helper's copies close when the caller
/// drops the files.
fn spawn(
    exe: &Path,
    line: String,
    token: Option<&OwnedHandle>,
    out: &fs::File,
    err: &fs::File,
) -> Result<(u32, OwnedHandle)> {
    let (out, err) = (HANDLE(out.as_raw_handle()), HANDLE(err.as_raw_handle()));
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESTDHANDLES,
        hStdOutput: out,
        hStdError: err,
        ..Default::default()
    };
    let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let (exe, dir) = (HSTRING::from(exe.as_os_str()), HSTRING::from(IN));
    let mut info = PROCESS_INFORMATION::default();
    let flags = PROCESS_CREATION_FLAGS(0);
    // SAFETY: `line` is a mutable, NUL-terminated buffer; the handles are open files and, when given, a primary token;
    // `startup` and `info` outlive the call, which returns handles the caller then owns.
    unsafe {
        for h in [out, err] {
            SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        }
        let command = Some(PWSTR(line.as_mut_ptr()));
        match token {
            Some(t) => CreateProcessAsUserW(
                Some(HANDLE(t.as_raw_handle())),
                &exe,
                command,
                None,
                None,
                true,
                flags,
                None,
                &dir,
                &startup,
                &mut info,
            )?,
            None => CreateProcessW(&exe, command, None, None, true, flags, None, &dir, &startup, &mut info)?,
        }
        let _ = CloseHandle(info.hThread);
        Ok((info.dwProcessId, OwnedHandle::from_raw_handle(info.hProcess.0)))
    }
}
