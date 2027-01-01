//! Asking herdr on another computer, over Windows' ssh, which of its panes holds a dragged name or a dropped
//! file. The answer is held only for the match: never logged or kept.

use std::io::Read;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use kurrilo_render::{herdr, tmux};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::AssignProcessToJobObject;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

/// A user's ssh config can keep ssh going after it has answered (`SessionType none`, `ForkAfterAuthentication`).
const LIMIT: Duration = Duration::from_secs(20);
/// Combined wall-clock budget for `elsewhere` + `herdr` lookup on a file drop.
const DROP_LIMIT: Duration = Duration::from_secs(8);
/// The most of an answer kurrilo reads; one that reaches it is refused.
const MOST: u64 = 1 << 20;
/// sftp's options, and nothing forwarded, shared, run here or asked for. `ConnectTimeout` is passed per call
/// because OpenSSH honours the first value it sees.
const OPTIONS: [&str; 28] = [
    "-n",
    "-T",
    "-a",
    "-x",
    "-o",
    "BatchMode=yes",
    "-o",
    "ClearAllForwardings=yes",
    "-o",
    "PermitLocalCommand=no",
    "-o",
    "ForwardX11Trusted=no",
    "-o",
    "ControlMaster=no",
    "-o",
    "ControlPath=none",
    "-o",
    "Tunnel=no",
    "-o",
    "RemoteCommand=none",
    "-o",
    "StrictHostKeyChecking=yes",
    "-o",
    "UpdateHostKeys=no",
    "-o",
    "RequestTTY=no",
    "-o",
    "LogLevel=ERROR",
];

/// Which remote terminal multiplexer answered a pane lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mux {
    Herdr,
    Tmux,
}

/// Outcome of asking `herdr` or `tmux` for the dropped pane's folder.
pub(crate) enum Lookup {
    /// Matched the dropped pane; normalized destination ending in `/`.
    Found(String, Mux),
    /// A multiplexer answered, but the drop cell didn't match a valid pane or folder.
    NotMatched(Mux),
    /// Neither `herdr` nor `tmux` was running/installed, SSH query failed, or timed out.
    NotMux,
    /// `elsewhere()` refused the host (e.g. alias resolving to this computer).
    Refused(String),
}

enum RunError {
    Cancelled,
    TimedOut,
    Start(std::io::Error),
}

/// Runs a hardened, non-interactive `ssh.exe` command on `host` inside a cancellable job with timeout `limit`,
/// returning its UTF-8 stdout (capped at `MOST`).
pub(crate) fn ssh_query(host: &str, remote_cmd: &str, limit: Duration) -> Result<String, String> {
    let ssh = crate::copy::system("OpenSSH\\ssh.exe").ok_or("Windows' OpenSSH client isn't installed")?;
    let failed = |e: std::io::Error| format!("kurrilo couldn't start ssh: {e}");
    let mut cmd = Command::new(ssh);
    cmd.args(OPTIONS)
        .args(["-o", "ConnectTimeout=15", "--", host, remote_cmd]);
    let (answer, ok, said) = match run_in_job(&mut cmd, None, Instant::now() + limit, MOST) {
        Ok(res) => res,
        Err(RunError::Start(e)) => return Err(failed(e)),
        Err(RunError::TimedOut | RunError::Cancelled) => {
            return Err(format!("{host} didn't answer within {} seconds", limit.as_secs()));
        }
    };
    if !ok {
        let said = String::from_utf8_lossy(&said);
        let said = kurrilo_vt::plain(said.lines().find(|l| !l.trim().is_empty()).unwrap_or(""), 200);
        return Err(match said.is_empty() {
            true => format!("{host} didn't answer"),
            false => format!("{host} didn't answer. The host said: {said}"),
        });
    }
    if answer.len() as u64 >= MOST {
        return Err("Remote folder listing was too large".into());
    }
    String::from_utf8(answer).map_err(|_| "Remote host returned non-UTF-8 output".into())
}

/// The path of `name` in the folder of the `herdr` or `tmux` pane on `host` that holds `cells` of `screen`.
pub(crate) fn path(host: &str, name: &str, screen: &[Vec<String>], cells: [u32; 4]) -> Result<String, String> {
    let ssh = crate::copy::system("OpenSSH\\ssh.exe").ok_or("Windows' OpenSSH client isn't installed")?;
    let failed = |e: std::io::Error| format!("kurrilo couldn't query the remote multiplexer: {e}");
    // Tells this run's lines from text a pane shows; not a secret, as the host's other users can read ssh's command.
    let nonce = crate::win::secret().ok_or("kurrilo couldn't query the remote multiplexer")?[..16].to_string();
    let mut cmd = Command::new(ssh);
    cmd.args(OPTIONS)
        .args(["-o", "ConnectTimeout=15", "--", host, &tmux::mux_command(&nonce)]);
    let (answer, ok, said) = match run_in_job(&mut cmd, None, Instant::now() + LIMIT, MOST) {
        Ok(res) => res,
        Err(RunError::Start(e)) => return Err(failed(e)),
        Err(RunError::TimedOut | RunError::Cancelled) => {
            return Err(format!("Remote multiplexer on {host} didn't answer within 20 seconds"));
        }
    };
    if !ok {
        let said = String::from_utf8_lossy(&said);
        let said = kurrilo_vt::plain(said.lines().find(|l| !l.trim().is_empty()).unwrap_or(""), 200);
        return Err(match said.is_empty() {
            true => format!("No herdr or tmux session answered on {host}"),
            false => format!("No herdr or tmux session answered on {host}. The host said: {said}"),
        });
    }
    if answer.len() as u64 >= MOST {
        return Err("Remote multiplexer's answer was too long".into());
    }
    let answer = String::from_utf8(answer).map_err(|_| "Remote pane not found")?;
    let (h_sec, t_sec) = tmux::split_mux(&answer, &nonce);
    let mut last_err: Option<&'static str> = None;
    if let Some(sec) = h_sec {
        match herdr::path(sec, &nonce, screen, cells, name) {
            Ok(p) => return Ok(p),
            Err(e) => last_err = Some(e),
        }
    }
    if let Some(sec) = t_sec {
        match tmux::path(sec, &nonce, screen, cells, name) {
            Ok(p) => return Ok(p),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or("Remote pane not found").into())
}

/// Asks `herdr` or `tmux` on `host` for the folder of the pane at `cell` (`Some` for a mouse drop, `None` for the
/// focused/active pane on keyboard paste) of `screen`, running `elsewhere` and the multiplexer query in the
/// cancellable job `stop` within one 8-second budget. Returns `None` if cancelled.
pub(crate) fn folder(
    host: &str,
    screen: &[Vec<String>],
    cell: Option<(u32, u32)>,
    stop: &(AtomicBool, Mutex<Option<OwnedHandle>>),
) -> Option<Lookup> {
    let deadline = Instant::now() + DROP_LIMIT;
    let Some(ssh) = crate::copy::system("OpenSSH\\ssh.exe") else {
        return Some(Lookup::NotMux);
    };
    let mut check = Command::new(&ssh);
    check.args(["-G", "-o", "RemoteCommand=none", "-s", "--", host, "sftp"]);
    match run_in_job(&mut check, Some(stop), deadline, MOST) {
        Err(RunError::Cancelled) => return None,
        Err(RunError::TimedOut) => {
            return Some(Lookup::Refused(format!(
                "kurrilo couldn't read the ssh settings for {host}"
            )));
        }
        Err(RunError::Start(e)) => {
            return Some(Lookup::Refused(format!("kurrilo couldn't start the copy: {e}")));
        }
        Ok((stdout, ok, _)) => {
            if stdout.len() as u64 >= MOST {
                return Some(Lookup::Refused(format!(
                    "kurrilo couldn't read the ssh settings for {host}"
                )));
            }
            if let Err(why) = crate::copy::check_elsewhere(host, ok, &stdout) {
                return Some(Lookup::Refused(why));
            }
        }
    }
    let Some(nonce) = crate::win::secret().map(|s| s[..16].to_string()) else {
        return Some(Lookup::NotMux);
    };
    let mut query = Command::new(ssh);
    query
        .args(OPTIONS)
        .args(["-o", "ConnectTimeout=5", "--", host, &tmux::mux_command(&nonce)]);
    let (answer, ok, _) = match run_in_job(&mut query, Some(stop), deadline, MOST) {
        Ok(res) => res,
        Err(RunError::Cancelled) => return None,
        Err(RunError::TimedOut | RunError::Start(_)) => return Some(Lookup::NotMux),
    };
    if !ok || answer.len() as u64 >= MOST {
        return Some(Lookup::NotMux);
    }
    let Ok(answer) = String::from_utf8(answer) else {
        return Some(Lookup::NotMux);
    };
    let (h_sec, t_sec) = tmux::split_mux(&answer, &nonce);
    let mut saw_mux: Option<Mux> = None;
    if let Some(sec) = h_sec {
        match herdr::folder(sec, &nonce, screen, cell) {
            Ok(dir) => return Some(Lookup::Found(dir, Mux::Herdr)),
            Err(herdr::FolderError::NotMatched(_)) => saw_mux = Some(Mux::Herdr),
            Err(herdr::FolderError::NotHerdr(_)) => {}
        }
    }
    if let Some(sec) = t_sec {
        match tmux::folder(sec, &nonce, screen, cell) {
            Ok(dir) => return Some(Lookup::Found(dir, Mux::Tmux)),
            Err(tmux::FolderError::NotMatched(_)) => {
                if saw_mux.is_none() {
                    saw_mux = Some(Mux::Tmux);
                }
            }
            Err(tmux::FolderError::NotTmux(_)) => {}
        }
    }
    Some(match saw_mux {
        Some(mux) => Lookup::NotMatched(mux),
        None => Lookup::NotMux,
    })
}

/// Runs `cmd` inside a kill-on-close Job Object (stored in `stop` when provided for immediate cancellation) until
/// `deadline`, scrubbing `KURRILO_*` from its environment and capping stdout at `most` bytes.
fn run_in_job(
    cmd: &mut Command,
    stop: Option<&(AtomicBool, Mutex<Option<OwnedHandle>>)>,
    deadline: Instant,
    most: u64,
) -> Result<(Vec<u8>, bool, Vec<u8>), RunError> {
    if stop.is_some_and(|(flag, _)| flag.load(Ordering::Acquire)) {
        return Err(RunError::Cancelled);
    }
    if deadline.saturating_duration_since(Instant::now()).is_zero() {
        return Err(RunError::TimedOut);
    }
    crate::copy::scrub_kurrilo(cmd);
    cmd.creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let job = kurrilo_pty::job().map_err(RunError::Start)?;
    // Spawn and assign to the kill-on-close job before locking `stop.1` so UI-thread cancellation never stalls on
    // `CreateProcessW` or `CreateToolhelp32Snapshot`.
    let mut child = cmd.spawn().map_err(RunError::Start)?;
    if let Err(e) = assign(&job, &child) {
        let _ = child.kill();
        return Err(RunError::Start(e));
    }
    let _local_job = match stop {
        Some((flag, slot)) => {
            let mut held = slot.lock().unwrap_or_else(PoisonError::into_inner);
            if flag.load(Ordering::Acquire) {
                return Err(RunError::Cancelled);
            }
            *held = Some(job);
            None
        }
        None => Some(job),
    };
    if let Err(e) = resume(&child) {
        if let Some((_, slot)) = stop {
            slot.lock().unwrap_or_else(PoisonError::into_inner).take();
        }
        if stop.is_some_and(|(flag, _)| flag.load(Ordering::Acquire)) {
            return Err(RunError::Cancelled);
        }
        let _ = child.kill();
        return Err(RunError::Start(e));
    }
    let (sent, got) = mpsc::channel();
    std::thread::spawn(move || {
        let err = child.stderr.take();
        let said = std::thread::spawn(move || read(err, 4096));
        let answer = read(child.stdout.take(), most);
        let ok = child.wait().is_ok_and(|s| s.success());
        let _ = sent.send((answer, ok, said.join().unwrap_or_default()));
    });
    let remaining = deadline.saturating_duration_since(Instant::now());
    let res = got.recv_timeout(remaining);
    if let Some((_, slot)) = stop {
        slot.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
    if stop.is_some_and(|(flag, _)| flag.load(Ordering::Acquire)) {
        return Err(RunError::Cancelled);
    }
    res.map_err(|_| RunError::TimedOut)
}

/// Puts the suspended `child` in `job`.
fn assign(job: &OwnedHandle, child: &Child) -> std::io::Result<()> {
    // SAFETY: handles that live through the call.
    unsafe {
        AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child.as_raw_handle()))?;
        Ok(())
    }
}

/// Lets the suspended `child`'s initial thread run.
fn resume(child: &Child) -> std::io::Result<()> {
    // SAFETY: handles that live through the calls; the snapshot is closed below, and each entry sized as the calls
    // require. A process made suspended has one thread.
    unsafe {
        let threads = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?;
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut found = Thread32First(threads, &mut entry);
        while found.is_ok() && entry.th32OwnerProcessID != child.id() {
            found = Thread32Next(threads, &mut entry);
        }
        let _ = CloseHandle(threads);
        found?;
        let thread = OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID)?;
        let resumed = ResumeThread(thread);
        let _ = CloseHandle(thread);
        // 1: it was suspended once, as made, and now runs.
        match resumed {
            1 => Ok(()),
            u32::MAX => Err(std::io::Error::last_os_error()),
            _ => Err(std::io::Error::other("ssh's thread wasn't the one made suspended")),
        }
    }
}

/// Up to `most` bytes of `pipe`, as far as it gets.
fn read(pipe: Option<impl Read>, most: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Some(pipe) = pipe {
        let _ = pipe.take(most).read_to_end(&mut bytes);
    }
    bytes
}
