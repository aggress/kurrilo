//! Files dropped on a pane: the window's drop target, and the copy that sends them to another computer with
//! Windows' own sftp, one file at a time.

use std::cell::Cell;
use std::io::{Read, Write};
use std::net::IpAddr;
use std::os::windows::io::OwnedHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;

use kurrilo_render::copy;
use kurrilo_vt::{Event, Progress};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, HWND, LPARAM, POINT, POINTL, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_FRIENDLY_NAME, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, ReleaseStgMedium,
};
use windows::Win32::System::SystemInformation::{
    ComputerNameDnsFullyQualified, ComputerNameDnsHostname, ComputerNameNetBIOS, GetComputerNameExW,
    GetSystemDirectoryW,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{PWSTR, Ref, implement};

use crate::win::{APP, fatal};

/// A copy has news: its progress, or its end. wparam is its id.
pub(crate) const WM_COPY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;

/// Takes files dragged from Explorer and gives them to the window.
#[implement(IDropTarget)]
pub(crate) struct Target {
    hwnd: HWND,
    /// The drag holds files.
    files: Cell<bool>,
}

impl Target {
    pub(crate) fn of(hwnd: HWND) -> IDropTarget {
        Self {
            hwnd,
            files: Cell::new(false),
        }
        .into()
    }

    /// The point in the window, and what the drag may do there.
    fn over(&self, pt: &POINTL, effect: *mut DROPEFFECT) -> (f32, f32) {
        let mut at = POINT { x: pt.x, y: pt.y };
        // SAFETY: hwnd is the window; ScreenToClient converts the point in place. OLE passes a valid effect pointer.
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut at);
            if !effect.is_null() {
                *effect = if self.files.get() {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
        (at.x as f32, at.y as f32)
    }
}

/// With the window, unless it is busy with a message that runs a loop of its own (a question box).
fn with_app(f: impl FnOnce(&mut crate::win::App) -> crate::win::Result<()>) {
    if let Some(Err(e)) = APP.with(|app| Some(f(app.try_borrow_mut().ok()?.as_mut()?))) {
        fatal(&e.to_string());
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        // SAFETY: a FORMATETC asking for files as a global memory handle, as Explorer offers them.
        // A drag out of a pane dropped back on kurrilo does nothing.
        let has = !crate::drag::OUT.load(std::sync::atomic::Ordering::Relaxed)
            && data
                .as_ref()
                .is_some_and(|d| unsafe { d.QueryGetData(&HDROP_FORMAT) }.is_ok());
        self.files.set(has);
        let at = self.over(pt, effect);
        with_app(|app| app.drag_over(has.then_some(at)));
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let at = self.over(pt, effect);
        let has = self.files.get();
        with_app(|app| app.drag_over(has.then_some(at)));
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        with_app(|app| app.drag_over(None));
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let at = self.over(pt, effect);
        if !self.files.get() {
            return Ok(());
        }
        // OLE sends no DragLeave after a drop, so the edge goes first, whatever reading the files does.
        with_app(|app| app.drag_over(None));
        let paths = data.as_ref().map(files).transpose()?.unwrap_or_default();
        with_app(|app| app.dropped(at, paths));
        Ok(())
    }
}

const HDROP_FORMAT: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

/// The dropped files' paths; a name that isn't Unicode becomes one `file_ok` refuses.
fn files(data: &IDataObject) -> windows::core::Result<Vec<String>> {
    // SAFETY: GetData gives a medium we own and release; its hGlobal is an HDROP while it lives.
    unsafe {
        let mut medium = data.GetData(&HDROP_FORMAT)?;
        let drop = HDROP(medium.u.hGlobal.0);
        let paths = (0..DragQueryFileW(drop, u32::MAX, None))
            .map(|i| {
                let mut path = vec![0; DragQueryFileW(drop, i, None) as usize + 1];
                let n = DragQueryFileW(drop, i, Some(&mut path)) as usize;
                String::from_utf16(&path[..n]).unwrap_or_default()
            })
            .collect();
        ReleaseStgMedium(&mut medium);
        Ok(paths)
    }
}

/// Drops all `KURRILO_*` variables (matched ASCII case-insensitively) before spawning ssh or sftp.
pub(crate) fn scrub_kurrilo(cmd: &mut std::process::Command) {
    for (key, _) in std::env::vars_os() {
        if key
            .as_encoded_bytes()
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"KURRILO_"))
        {
            cmd.env_remove(key);
        }
    }
}

/// Refuses a reported host that the user's ssh config sends to this computer, as an alias can: only a
/// proven prompt names this computer's files and folders. Read as sftp will ask it, without connecting.
pub(crate) fn elsewhere(host: &str) -> Result<(), String> {
    let ssh = system("OpenSSH\\ssh.exe").ok_or("Windows' OpenSSH client isn't installed")?;
    let mut cmd = std::process::Command::new(ssh);
    scrub_kurrilo(&mut cmd);
    let config = cmd
        .args(["-G", "-o", "RemoteCommand=none", "-s", "--", host, "sftp"])
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("kurrilo couldn't start the copy: {e}"))?;
    check_elsewhere(host, config.status.success(), &config.stdout)
}

/// Checks `ssh -G` output from [`elsewhere`] or [`crate::herdr::folder`].
pub(crate) fn check_elsewhere(host: &str, ok: bool, stdout: &[u8]) -> Result<(), String> {
    if !ok {
        return Err(format!("kurrilo couldn't read the ssh settings for {host}"));
    }
    let names = names();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    match copy::resolves_here(&String::from_utf8_lossy(stdout), &names) {
        true => Err(format!("{host} is this computer by another name")),
        false => Ok(()),
    }
}

/// Windows' sftp, by its whole path.
pub(crate) fn sftp() -> Option<PathBuf> {
    system("OpenSSH\\sftp.exe")
}

/// A program in System32 by its whole path, if it is there: never a bare name, which CreateProcess would look for in
/// kurrilo's folder first.
pub(crate) fn system(name: &str) -> Option<PathBuf> {
    let mut dir = [0; 260];
    // SAFETY: a buffer of MAX_PATH; the result is the length written, or 0 on failure.
    let n = unsafe { GetSystemDirectoryW(Some(&mut dir)) } as usize;
    let path = PathBuf::from(String::from_utf16(dir.get(..n)?).ok()?).join(name);
    (n > 0 && path.is_file()).then_some(path)
}

/// One dropped file: its path, name and size.
pub(crate) struct File {
    pub path: String,
    pub name: String,
    pub size: u64,
}

/// This computer's NetBIOS and DNS names and its addresses, for telling a local shell's report from another
/// computer's: a remote program can read this computer's address from `$SSH_CLIENT`.
pub(crate) fn names() -> Vec<String> {
    let names = [
        ComputerNameNetBIOS,
        ComputerNameDnsHostname,
        ComputerNameDnsFullyQualified,
    ]
    .into_iter()
    .filter_map(|kind| {
        let mut name = [0; 256];
        let mut n = name.len() as u32;
        // SAFETY: a buffer of `n` units; on success `n` is the length written.
        unsafe { GetComputerNameExW(kind, Some(PWSTR(name.as_mut_ptr())), &mut n) }.ok()?;
        String::from_utf16(&name[..n as usize]).ok()
    });
    names.chain(addresses().iter().map(ToString::to_string)).collect()
}

/// Every unicast address on this computer's adapters.
fn addresses() -> Vec<IpAddr> {
    let flags =
        GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_FRIENDLY_NAME;
    let mut size = 16 * 1024;
    let mut buffer: Vec<u64> = Vec::new();
    // SAFETY: a buffer of `size` bytes, aligned for the list; on ERROR_BUFFER_OVERFLOW `size` is the size it needs.
    // The list's pointers stay inside the buffer, and each address is as long as its length says.
    unsafe {
        // Three tries, as Microsoft's example: adapters can change between the size and the list.
        for tries in 1.. {
            buffer = vec![0; (size as usize).div_ceil(8)];
            let list = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            match GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(list), &mut size) {
                0 => break,
                n if n == ERROR_BUFFER_OVERFLOW.0 && tries < 3 => continue,
                _ => return Vec::new(),
            }
        }
        let mut found = Vec::new();
        let mut adapter = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while let Some(a) = adapter.as_ref() {
            let mut unicast = a.FirstUnicastAddress.cast_const();
            while let Some(u) = unicast.as_ref() {
                let at = u.Address.lpSockaddr.cast::<u8>().cast_const();
                let len = u.Address.iSockaddrLength.max(0) as usize;
                let bytes = if at.is_null() || len == 0 {
                    &[]
                } else {
                    std::slice::from_raw_parts(at, len)
                };
                let family = bytes.get(..2).map(|f| u16::from_le_bytes([f[0], f[1]]));
                let ip = match family {
                    Some(f) if f == AF_INET.0 => bytes.get(4..8).map(|b| IpAddr::from(<[u8; 4]>::try_from(b).unwrap())),
                    Some(f) if f == AF_INET6.0 => {
                        bytes.get(8..24).map(|b| IpAddr::from(<[u8; 16]>::try_from(b).unwrap()))
                    }
                    _ => None,
                };
                found.extend(ip);
                unicast = u.Next.cast_const();
            }
            adapter = a.Next.cast_const();
        }
        found
    }
}

/// What a copy's thread has reached.
#[derive(Default)]
struct Reached {
    file: usize,
    percent: Option<u8>,
    /// Done, or failed and why.
    ended: Option<Result<(), String>>,
}

/// A copy running on a tab. Dropping it ends sftp and the ssh it started.
pub(crate) struct Copy {
    pub id: usize,
    pub host: String,
    pub folder: String,
    pub files: Vec<File>,
    /// Its end has been taken: the tab told of a failure, and the line of done or failed.
    pub told: bool,
    reached: Arc<Mutex<Reached>>,
    /// Set to stop, with the running file's job, whose end is sftp's.
    stop: Arc<(AtomicBool, Mutex<Option<OwnedHandle>>)>,
}

impl Drop for Copy {
    fn drop(&mut self) {
        let mut job = self.stop.1.lock().unwrap_or_else(PoisonError::into_inner);
        self.stop.0.store(true, Ordering::Relaxed);
        job.take();
    }
}

impl Copy {
    /// Starts copying `files` into `folder` on `host`, each by `sftp`; news comes as `WM_COPY`.
    pub(crate) fn start(hwnd: HWND, id: usize, sftp: PathBuf, host: String, folder: String, files: Vec<File>) -> Self {
        let reached = Arc::new(Mutex::new(Reached::default()));
        let stop = Arc::new((AtomicBool::new(false), Mutex::new(None)));
        let raw = hwnd.0 as isize;
        let post = move || {
            // SAFETY: posting to a window that may already be gone only fails, which is harmless.
            let _ = unsafe { PostMessageW(Some(HWND(raw as _)), WM_COPY, WPARAM(id), LPARAM(0)) };
        };
        let (paths, to, state, stopped) = (
            files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
            host.clone(),
            reached.clone(),
            stop.clone(),
        );
        let target = folder.clone();
        thread::spawn(move || {
            let mut ended = elsewhere(&to);
            for (i, path) in paths.iter().enumerate().filter(|_| ended.is_ok()) {
                let set = |f: &dyn Fn(&mut Reached)| f(&mut state.lock().unwrap_or_else(PoisonError::into_inner));
                set(&|r| (r.file, r.percent) = (i, None));
                post();
                let lines =
                    copy::batch_target(path, &target).ok_or_else(|| "The file's path is too long to send".to_string());
                match lines.and_then(|lines| {
                    one(&sftp, &to, &lines, id, &stopped, &|percent| {
                        set(&|r| r.percent = percent);
                        post();
                    })
                }) {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(why) => {
                        ended = Err(why);
                        break;
                    }
                }
            }
            state.lock().unwrap_or_else(PoisonError::into_inner).ended = Some(ended);
            post();
        });
        Self {
            id,
            host,
            folder,
            files,
            told: false,
            reached,
            stop,
        }
    }

    /// How far it has got over all its files, by size, and the file it is on, until it ends.
    pub(crate) fn progress(&self) -> Option<(Progress, &str)> {
        let reached = self.reached.lock().unwrap_or_else(PoisonError::into_inner);
        if reached.ended.is_some() {
            return None;
        }
        let total: u64 = self.files.iter().map(|f| f.size).sum();
        let done: u64 = self.files[..reached.file].iter().map(|f| f.size).sum();
        let file = &self.files[reached.file.min(self.files.len() - 1)];
        let percent = (total > 0 && (reached.percent.is_some() || reached.file > 0)).then(|| {
            let now = file.size * u64::from(reached.percent.unwrap_or(0)) / 100;
            ((done + now) * 100 / total) as u8
        });
        Some((Progress { percent, error: false }, &file.name))
    }

    /// Done, or failed and why, once it has ended.
    pub(crate) fn ended(&self) -> Option<Result<(), String>> {
        self.reached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ended
            .clone()
    }
}

/// Runs one file's sftp `lines`: its batch in a new folder of its own in the temp folder, sftp in a hidden console whose screen a
/// terminal reads for the meter, in a job the copy can end. `Ok(false)` when stopped.
pub(crate) fn one(
    sftp: &std::path::Path,
    host: &str,
    lines: &str,
    id: usize,
    stop: &(AtomicBool, Mutex<Option<OwnedHandle>>),
    meter: &(dyn Fn(Option<u8>) + Sync),
) -> Result<bool, String> {
    let failed = |e: std::io::Error| format!("kurrilo couldn't start the copy: {e}");
    // New for each file, so one left behind (a scanner holding it, an earlier kurrilo with this process id) can't clash.
    let tag = crate::win::secret().unwrap_or_else(|| format!("{}-{id}", std::process::id()));
    let dir = std::env::temp_dir().join(format!("kurrilo-copy-{tag}"));
    std::fs::create_dir(&dir).map_err(failed)?;
    let ran = (|| {
        let batch = dir.join("batch");
        std::fs::File::create_new(&batch)
            .and_then(|mut f| f.write_all(lines.as_bytes()))
            .map_err(failed)?;
        // The temp folder's path holds no `"` and doesn't end in `\`, so quotes are all MSVC's rules need.
        let line = format!(
            "\"{}\" -b \"{}\" -o StrictHostKeyChecking=yes -o UpdateHostKeys=no -o RemoteCommand=none \
             -o RequestTTY=no -o LogLevel=ERROR -o ConnectTimeout=15 -- {host}",
            sftp.display(),
            batch.display()
        );
        let (cols, rows) = (200, 8);
        let spawned = {
            let mut job = stop.1.lock().unwrap_or_else(PoisonError::into_inner);
            if stop.0.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let mut spawned = kurrilo_pty::spawn_in_job(&line, cols, rows, Some(&dir)).map_err(failed)?;
            *job = spawned.job.take();
            spawned
        };
        let (events, received) = mpsc::channel();
        let mut output = spawned.output;
        let reader = thread::spawn(move || {
            let mut buf = vec![0; 1 << 14];
            while let Ok(n @ 1..) = output.read(&mut buf) {
                if events.send(Event::Output(buf[..n].to_vec())).is_err() {
                    break;
                }
            }
        });
        let screen = Arc::new(Mutex::new(Vec::new()));
        let shown = screen.clone();
        let input = spawned.input;
        let terminal = thread::scope(|s| {
            let terminal = s.spawn(move || {
                // COM for the PNG decoder, as on a window's terminal threads.
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                kurrilo_vt::run(
                    cols,
                    rows,
                    &kurrilo_config::Config::default(),
                    None,
                    input,
                    received,
                    |frame| {
                        let lines: Vec<String> = frame
                            .lines
                            .iter()
                            .map(|l| {
                                l.iter()
                                    .map(|c| if c.text.is_empty() { " " } else { &c.text })
                                    .collect::<String>()
                            })
                            .collect();
                        meter(copy::percent(&lines));
                        *shown.lock().unwrap_or_else(PoisonError::into_inner) = lines;
                    },
                )
            });
            let code = spawned.child.wait();
            // Closing the console ends the output, then the reader, then the terminal.
            drop(spawned.pty);
            let _ = reader.join();
            (code, terminal.join())
        });
        let lines = std::mem::take(&mut *screen.lock().unwrap_or_else(PoisonError::into_inner));
        match terminal {
            (Ok(0), _) => Ok(Some(())),
            _ if stop.0.load(Ordering::Relaxed) => Ok(None),
            _ => Err(copy::why(host, copy::said(&lines))),
        }
    })();
    let _ = std::fs::remove_dir_all(&dir);
    ran.map(|r| r.is_some()).map_err(|e: String| e)
}
