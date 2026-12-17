//! The Control API: scripts and agents of this user, on this PC, at kurrilo's integrity, ask through a named
//! pipe to list the panes, open one, read one or type into one. Off unless the config turns it on.

use std::hash::{BuildHasher, RandomState};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use kurrilo_config::control::{LIST, OPEN, READ, SEND};
use kurrilo_config::keybind::Side;
use kurrilo_vt::{Ask, READ_LINES, Read};
use windows::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, HWND, INVALID_HANDLE_VALUE, LPARAM, LocalFree,
    WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientSessionId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::HSTRING;

use crate::token;

/// Posted to the window when a request waits in its channel.
pub(crate) const WM_CONTROL: u32 = WM_APP + 6;

/// The most a request may be, and a `send`'s text.
const REQUEST: usize = 1 << 20;
const TEXT: usize = 64 << 10;

/// What a request asks of the window.
pub(crate) enum What {
    List,
    /// A tab of the profile (the Defaults with none), or with a side a split of the shown tab's focused pane.
    Open(Option<Side>, Option<String>),
    Pane(usize, Ask),
}

/// A request, answered on `reply` unless its client has given up by `deadline`.
pub(crate) struct Request {
    pub what: What,
    pub deadline: Instant,
    pub reply: Sender<Result<String, String>>,
}

/// The pipe while it is up; dropping it closes the pipe.
pub(crate) struct Server {
    pub name: String,
    pub allowed: Arc<AtomicU8>,
    stop: OwnedHandle,
}

impl Drop for Server {
    fn drop(&mut self) {
        // SAFETY: our own event; the server thread ends, closing the pipe, when it is set.
        let _ = unsafe { SetEvent(HANDLE(self.stop.as_raw_handle())) };
    }
}

impl Server {
    /// Opens the pipe; its requests come to the window in the channel, with `WM_CONTROL`. The error is a warning.
    pub(crate) fn start(hwnd: HWND, allowed: u8) -> Result<(Self, Receiver<Request>), String> {
        let off = |why: &dyn std::fmt::Display| format!("control-api: off, as {why}");
        if !token::medium() {
            return Err(off(&"kurrilo isn't at medium integrity (run as administrator?)"));
        }
        let user = token::user().ok_or_else(|| off(&"kurrilo's user can't be read"))?;
        // New each run via CSPRNG, so a program left from an earlier kurrilo can't predict or reach it.
        let suffix = crate::win::secret()
            .map(|s| s[..16].to_string())
            .unwrap_or_else(|| format!("{:016x}", RandomState::new().hash_one(())));
        let name = format!(r"\\.\pipe\kurrilo-{}-{suffix}", std::process::id());
        // No network logons (the deny first: Windows stops at entries that grant all), the user only, and nothing
        // below medium integrity.
        let sddl = format!("O:{user}D:P(D;;GA;;;NU)(A;;GRGW;;;{user})S:(ML;;NWNR;;;ME)");
        // SAFETY: the descriptor Windows allocates is freed once the pipe has copied it; the handles are our own.
        let (pipe, stop) = unsafe {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(sddl), SDDL_REVISION_1, &mut sd, None)
                .map_err(|e| off(&e))?;
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd.0,
                bInheritHandle: false.into(),
            };
            let pipe = CreateNamedPipeW(
                &HSTRING::from(&name),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                1 << 16,
                1 << 16,
                0,
                Some(&attributes),
            );
            let made = windows::core::Error::from_thread();
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            if pipe == INVALID_HANDLE_VALUE {
                return Err(off(&made));
            }
            let pipe = OwnedHandle::from_raw_handle(pipe.0);
            let stop = CreateEventW(None, true, false, None).map_err(|e| off(&e))?;
            (pipe, OwnedHandle::from_raw_handle(stop.0))
        };
        let allowed = Arc::new(AtomicU8::new(allowed));
        let (thread_stop, thread_allowed) = (stop.try_clone().map_err(|e| off(&e))?, allowed.clone());
        let (requests, received) = mpsc::channel();
        // HWND isn't Send; its value is valid to post to from any thread.
        let raw = hwnd.0 as isize;
        thread::spawn(move || serve(&pipe, &thread_stop, &thread_allowed, &requests, raw));
        Ok((Self { name, allowed, stop }, received))
    }
}

/// Answers clients one at a time, a request each, until the window drops its [`Server`].
fn serve(pipe: &OwnedHandle, stop: &OwnedHandle, allowed: &AtomicU8, requests: &Sender<Request>, hwnd: isize) {
    // SAFETY: an event of our own for the overlapped I/O, closed when this thread ends.
    let Ok(event) = (unsafe { CreateEventW(None, true, false, None) }) else {
        return;
    };
    let event = unsafe { OwnedHandle::from_raw_handle(event.0) };
    let io = Io {
        pipe: HANDLE(pipe.as_raw_handle()),
        stop: HANDLE(stop.as_raw_handle()),
        event: HANDLE(event.as_raw_handle()),
    };
    let session = |pid| {
        let mut id = 0;
        // SAFETY: a plain query.
        unsafe { ProcessIdToSessionId(pid, &mut id) }.ok().map(|()| id)
    };
    let ours = session(std::process::id());
    let mut buf = vec![0; 1 << 16];
    loop {
        // SAFETY: ConnectNamedPipe with the OVERLAPPED that `run` waits on.
        let connected = io.run(None, |ov| unsafe { ConnectNamedPipe(io.pipe, Some(ov)) });
        // SAFETY: a plain wait on our own event.
        if unsafe { WaitForSingleObject(io.stop, 0) } == WAIT_OBJECT_0 {
            return;
        }
        if connected.is_some() {
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut client = 0;
            // An ssh login runs in a session of its own.
            // SAFETY: a plain query on our pipe.
            let local = unsafe { GetNamedPipeClientSessionId(io.pipe, &mut client) }.is_ok() && Some(client) == ours;
            let request = local
                .then(|| io.request(&mut buf, Instant::now() + Duration::from_millis(500)))
                .flatten();
            if let Some(request) = request {
                let answer = match answer(&request, allowed.load(Ordering::Relaxed), requests, hwnd, deadline) {
                    Ok(body) => [format!("ok {}\n", body.len()).as_bytes(), body.as_bytes()].concat(),
                    Err(why) => format!("error {why}\n").into_bytes(),
                };
                // SAFETY: WriteFile and ReadFile with the OVERLAPPED that `run` waits on; the buffers outlive it.
                if io
                    .run(Some(deadline), |ov| unsafe {
                        WriteFile(io.pipe, Some(&answer), None, Some(ov))
                    })
                    .is_some()
                {
                    // Drain until client EOF, capped at 250 ms so a stalled client can't starve the pipe.
                    let drain = Instant::now() + Duration::from_millis(250);
                    while io
                        .run(Some(drain), |ov| unsafe {
                            ReadFile(io.pipe, Some(&mut buf), None, Some(ov))
                        })
                        .is_some_and(|n| n > 0)
                    {}
                }
            }
        } else {
            // A client gone before it was seen; anything else, given time to pass.
            thread::sleep(Duration::from_millis(50));
        }
        // SAFETY: our pipe, ready for the next client.
        let _ = unsafe { DisconnectNamedPipe(io.pipe) };
    }
}

struct Io {
    pipe: HANDLE,
    stop: HANDLE,
    event: HANDLE,
}

impl Io {
    /// Runs one overlapped operation on the pipe to its end, or cancels it at `deadline` or the stop: the bytes it
    /// moved, or `None` if it failed or was cancelled.
    fn run(
        &self,
        deadline: Option<Instant>,
        op: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> Option<u32> {
        let mut ov = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        // SAFETY: `ov`, and the buffer `op` passes, outlive the operation: it is always waited for to its end, after
        // a cancel too, before they go.
        unsafe {
            let _ = ResetEvent(self.event);
            match op(&mut ov) {
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Some(0),
                Err(e) if e.code() != ERROR_IO_PENDING.to_hresult() => return None,
                _ => {}
            }
            let wait = deadline.map_or(INFINITE, |d| {
                d.saturating_duration_since(Instant::now()).as_millis() as u32
            });
            let done = WaitForMultipleObjects(&[self.event, self.stop], false, wait) == WAIT_OBJECT_0;
            if !done {
                let _ = CancelIoEx(self.pipe, Some(&ov));
            }
            let mut moved = 0;
            let finished = GetOverlappedResult(self.pipe, &ov, &mut moved, true).is_ok();
            (done && finished).then_some(moved)
        }
    }

    /// A request: its line, and a `send`'s text after it; `None` if it isn't whole by `deadline` or is too long.
    fn request(&self, buf: &mut [u8], deadline: Instant) -> Option<Vec<u8>> {
        let mut got = Vec::new();
        loop {
            if let Some(end) = got.iter().position(|&b| b == b'\n') {
                let need = end + 1 + text_len(&got[..end]);
                if got.len() >= need {
                    got.truncate(need);
                    return Some(got);
                }
            }
            if got.len() >= REQUEST {
                return None;
            }
            // SAFETY: ReadFile with the OVERLAPPED that `run` waits on; `buf` outlives it.
            let n = self.run(Some(deadline), |ov| unsafe {
                ReadFile(self.pipe, Some(buf), None, Some(ov))
            })?;
            got.extend_from_slice(&buf[..n as usize]);
        }
    }
}

/// How many bytes of text follow a `send` line; none for a text too long, which [`parse`] refuses.
fn text_len(line: &[u8]) -> usize {
    let line = String::from_utf8_lossy(line);
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["send", _, bytes, ..] => bytes.parse().ok().filter(|&n| n <= TEXT).unwrap_or(0),
        _ => 0,
    }
}

/// Checks a request, has the window or a pane answer it, and waits for that answer until `deadline`.
fn answer(
    request: &[u8],
    allowed: u8,
    requests: &Sender<Request>,
    hwnd: isize,
    deadline: Instant,
) -> Result<String, String> {
    let end = request.iter().position(|&b| b == b'\n').unwrap_or(request.len());
    let line = std::str::from_utf8(&request[..end]).map_err(|_| "the request isn't UTF-8")?;
    let (action, what) = parse(line.trim_end_matches('\r'), request.get(end + 1..).unwrap_or_default())?;
    if allowed & action == 0 {
        return Err("not allowed by control-allow".into());
    }
    let sending = matches!(what, What::Pane(_, Ask::Send { .. }));
    let (reply, answered) = mpsc::channel();
    requests
        .send(Request { what, deadline, reply })
        .map_err(|_| "kurrilo is closing")?;
    // SAFETY: posting to a window that may already be gone only fails.
    unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_CONTROL, WPARAM(0), LPARAM(0)) }.map_err(|e| e.to_string())?;
    match answered.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(answer) => answer,
        Err(RecvTimeoutError::Timeout) if sending => Err("timed out; the text may have been sent".into()),
        Err(RecvTimeoutError::Timeout) => Err("timed out".into()),
        Err(RecvTimeoutError::Disconnected) => Err("no such pane".into()),
    }
}

/// A request's line, and a `send`'s text: the action it needs, and what it asks.
fn parse(line: &str, text: &[u8]) -> Result<(u8, What), String> {
    if let Some(profile) = line.strip_prefix("open tab ") {
        return Ok((OPEN, What::Open(None, Some(profile.to_owned()))));
    }
    let pane = |id: &str| id.parse().map_err(|_| format!("`{id}` isn't a pane id"));
    let number = |n: &str| n.parse::<usize>().map_err(|_| format!("`{n}` isn't a number"));
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["list"] => Ok((LIST, What::List)),
        ["read", id, what, ref lines @ ..] if lines.len() < 2 => {
            let what = match what {
                "screen" => Read::Screen,
                "scrollback" => Read::Scrollback,
                "last-output" => Read::LastOutput,
                _ => return Err("expected `screen`, `scrollback` or `last-output`".into()),
            };
            let lines = lines.first().map_or(Ok(READ_LINES), |n| number(n))?;
            Ok((READ, What::Pane(pane(id)?, Ask::Read { what, lines })))
        }
        ["open", "tab"] => Ok((OPEN, What::Open(None, None))),
        ["open", "right"] => Ok((OPEN, What::Open(Some(Side::Right), None))),
        ["open", "down"] => Ok((OPEN, What::Open(Some(Side::Down), None))),
        ["send", id, bytes, ref enter @ ..] if matches!(enter, [] | ["enter"]) => {
            if number(bytes)? > TEXT {
                return Err("the text is over 64 KiB".into());
            }
            if text.len() != number(bytes)? {
                return Err("the text isn't the length given".into());
            }
            let text = String::from_utf8(text.to_vec()).map_err(|_| "the text isn't UTF-8")?;
            Ok((
                SEND,
                What::Pane(
                    pane(id)?,
                    Ask::Send {
                        text,
                        enter: !enter.is_empty(),
                    },
                ),
            ))
        }
        _ => Err("expected `list`, `read`, `open` or `send`; see kurrilo-ctl".into()),
    }
}
