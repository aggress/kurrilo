//! A child process attached to a Windows pseudoconsole (ConPTY). Uses Microsoft's newer ConPTY when `conpty.dll` (with
//! its `OpenConsole.exe`) sits next to the executable, else the one built into Windows.
#![cfg(windows)]

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Console::{COORD, HPCON};
use windows::Win32::System::Environment::{ExpandEnvironmentStringsW, FreeEnvironmentStringsW, GetEnvironmentStringsW};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{HRESULT, PCSTR, PCWSTR, PWSTR, s, w};

/// The pseudoconsole. Dropping it closes the console, which ends the child and then the output stream.
pub struct Pty(HPCON);

// SAFETY: an HPCON is a plain handle value; ConPTY's functions may be called from any thread.
unsafe impl Send for Pty {}

/// The child process, for waiting on its exit.
pub struct Child(OwnedHandle);

/// What [`spawn`] returns: the console, the child, its output and its input, and with [`spawn_in_job`] its job.
pub struct Spawned {
    pub pty: Pty,
    pub child: Child,
    pub output: File,
    pub input: File,
    /// Closing it ends the child and every process it started.
    pub job: Option<OwnedHandle>,
}

/// Starts `command_line` in a new `cols`×`rows` pseudoconsole, in `folder` or else ours, with our environment and
/// `env` set in it.
pub fn spawn(
    command_line: &str,
    cols: u16,
    rows: u16,
    folder: Option<&Path>,
    env: &[(&str, &str)],
) -> io::Result<Spawned> {
    start(command_line, cols, rows, folder, env, false)
}

/// `text` with each `%NAME%` replaced by that environment variable, as Windows Terminal does for a profile's command;
/// a name that isn't set stays as written.
pub fn expand(text: &str) -> String {
    let source: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let mut out = vec![0u16; source.len()];
    loop {
        // SAFETY: both buffers are valid; the call writes at most out.len() units and returns the length it needs.
        let needed = unsafe { ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), Some(&mut out)) } as usize;
        match needed {
            0 => return text.to_owned(),
            n if n <= out.len() => return String::from_utf16_lossy(&out[..n - 1]),
            n => out.resize(n, 0),
        }
    }
}

/// As [`spawn`], with the child in a job of its own from before it runs, so the job's end is the end of everything
/// it started.
pub fn spawn_in_job(command_line: &str, cols: u16, rows: u16, folder: Option<&Path>) -> io::Result<Spawned> {
    start(command_line, cols, rows, folder, &[], true)
}

/// A new job whose processes all end when its handle closes.
pub fn job() -> io::Result<OwnedHandle> {
    // SAFETY: a new, unnamed job, configured before any process joins it.
    unsafe {
        let job = OwnedHandle::from_raw_handle(CreateJobObjectW(None, None)?.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            handle(&job),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )?;
        Ok(job)
    }
}

/// Our environment with `env` set in it (and, when `scrub_kurrilo` is true, all `KURRILO_*` variables removed),
/// as CreateProcessW takes it: `Ok(None)` for ours as it is.
fn environment(env: &[(&str, &str)], scrub_kurrilo: bool) -> io::Result<Option<Vec<u16>>> {
    if env.is_empty() && !scrub_kurrilo {
        return Ok(None);
    }
    // SAFETY: the block is NUL-terminated strings ending at an empty one, copied, then freed.
    let mut vars: Vec<Vec<u16>> = unsafe {
        let block = GetEnvironmentStringsW();
        if block.is_null() {
            return Err(io::Error::other("GetEnvironmentStringsW failed"));
        }
        let (mut vars, mut at) = (Vec::new(), block.0);
        while *at != 0 {
            let len = (0..).take_while(|&i| *at.add(i) != 0).count();
            vars.push(std::slice::from_raw_parts(at, len).to_vec());
            at = at.add(len + 1);
        }
        let _ = FreeEnvironmentStringsW(block);
        vars
    };
    // A name may start with `=`, as the per-drive folders' `=C:` do.
    let name = |var: &[u16]| {
        let end = var
            .iter()
            .skip(1)
            .position(|&c| c == u16::from(b'='))
            .map_or(var.len(), |i| i + 1);
        String::from_utf16_lossy(&var[..end]).to_uppercase()
    };
    vars.retain(|var| {
        let key = name(var);
        !(scrub_kurrilo && key.starts_with("KURRILO_")) && !env.iter().any(|(n, _)| key == n.to_uppercase())
    });
    for &(n, v) in env {
        if n.is_empty() || n.contains(['\0', '=']) || v.contains('\0') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid environment entry"));
        }
    }
    vars.extend(env.iter().map(|(n, v)| format!("{n}={v}").encode_utf16().collect()));
    // Sorted by name, as Windows keeps it.
    vars.sort_by_cached_key(|var| name(var));
    Ok(Some(vars.join(&0).into_iter().chain([0, 0]).collect()))
}

fn start(
    command_line: &str,
    cols: u16,
    rows: u16,
    folder: Option<&Path>,
    env: &[(&str, &str)],
    in_job: bool,
) -> io::Result<Spawned> {
    let job = in_job.then(job).transpose()?;
    let (console_in, input) = pipe()?;
    let (output, console_out) = pipe()?;
    let mut hpc = HPCON::default();
    // The bundled ConPTY's PSEUDOCONSOLE_GLYPH_WIDTH_GRAPHEMES (its inc/conpty.h): a grapheme cluster such as 👍🏽 or ❤️
    // takes the cells the terminal gives it, which turns on mode 2027 to match.
    const GRAPHEMES: u32 = 0x08;
    // SAFETY: both handles are valid pipe ends; ConPTY duplicates them, so ours close when they drop.
    unsafe {
        (api().create)(
            size(cols, rows),
            handle(&console_in),
            handle(&console_out),
            GRAPHEMES,
            &mut hpc,
        )
        .ok()?
    };
    let pty = Pty(hpc);

    let mut attr_size = 0;
    // SAFETY: a size query; it reports ERROR_INSUFFICIENT_BUFFER by design, so its result is ignored.
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut attr_size) };
    let mut attr_buf = vec![0usize; attr_size.div_ceil(size_of::<usize>())];
    let attrs = LPPROC_THREAD_ATTRIBUTE_LIST(attr_buf.as_mut_ptr().cast());
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // Null standard handles, as Windows Terminal does: without them a shell gets kurrilo's own when they aren't a
    // console (kurrilo started with its output sent to a file), and writes there instead of to the pane.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = attrs;
    let mut command: Vec<u16> = command_line.encode_utf16().chain([0]).collect();
    let folder: Option<Vec<u16>> = folder.map(|f| f.as_os_str().encode_wide().chain([0]).collect());
    let environment = environment(env, in_job)?;
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: `attr_buf` outlives every use of `attrs`; the pseudoconsole attribute takes the HPCON by value, as
    // Microsoft's ConPTY sample does; `command` is a mutable, NUL-terminated buffer as CreateProcessW requires, and
    // `folder` and `environment`, when there are, are NUL-terminated and outlive the call.
    unsafe {
        InitializeProcThreadAttributeList(Some(attrs), 1, None, &mut attr_size)?;
        let created = UpdateProcThreadAttribute(
            attrs,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            Some(hpc.0 as *const c_void),
            size_of::<HPCON>(),
            None,
            None,
        )
        .and_then(|()| {
            CreateProcessW(
                None,
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_UNICODE_ENVIRONMENT
                    | if in_job { CREATE_SUSPENDED } else { Default::default() },
                environment.as_ref().map(|e| e.as_ptr().cast()),
                folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())),
                &startup.StartupInfo,
                &mut info,
            )
        });
        DeleteProcThreadAttributeList(attrs);
        created?;
        let thread = OwnedHandle::from_raw_handle(info.hThread.0);
        if let Some(job) = &job {
            let joined = AssignProcessToJobObject(handle(job), info.hProcess);
            if joined.is_err() {
                let _ = TerminateProcess(info.hProcess, 1);
                drop(OwnedHandle::from_raw_handle(info.hProcess.0));
                joined?;
            }
            if ResumeThread(handle(&thread)) == u32::MAX {
                let failed = io::Error::last_os_error();
                let _ = TerminateProcess(info.hProcess, 1);
                drop(OwnedHandle::from_raw_handle(info.hProcess.0));
                return Err(failed);
            }
        }
    }
    // SAFETY: CreateProcessW succeeded, so hProcess is a handle we own.
    let child = Child(unsafe { OwnedHandle::from_raw_handle(info.hProcess.0) });
    Ok(Spawned {
        pty,
        child,
        output: output.into(),
        input: input.into(),
        job,
    })
}

impl Pty {
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        // SAFETY: self.0 is a live pseudoconsole until drop.
        unsafe { (api().resize)(self.0, size(cols, rows)).ok()? };
        Ok(())
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        // SAFETY: self.0 is a live pseudoconsole, closed only here.
        unsafe { (api().close)(self.0) }
    }
}

impl Child {
    /// Blocks until the child exits; returns its exit code.
    pub fn wait(&self) -> io::Result<u32> {
        let mut code = 0;
        // SAFETY: self.0 is a process handle we own.
        unsafe {
            if WaitForSingleObject(handle(&self.0), INFINITE) != WAIT_OBJECT_0 {
                return Err(io::Error::last_os_error());
            }
            GetExitCodeProcess(handle(&self.0), &mut code)?;
        }
        Ok(code)
    }
}

/// The pseudoconsole functions, from the bundled `conpty.dll` or from kernel32.
struct Api {
    create: CreateFn,
    resize: ResizeFn,
    close: CloseFn,
}

type Proc = unsafe extern "system" fn() -> isize;
type CreateFn = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type ResizeFn = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type CloseFn = unsafe extern "system" fn(HPCON);

fn api() -> &'static Api {
    static API: OnceLock<Api> = OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: conpty.dll (and its dependencies) is looked for only next to the executable and in System32; kernel32
        // is always loaded. Both export these functions with the signatures above (Microsoft's consoleapi.h).
        unsafe {
            let module = LoadLibraryExW(
                w!("conpty.dll"),
                None,
                LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .or_else(|_| GetModuleHandleW(w!("kernel32.dll")))
            .expect("kernel32 is loaded");
            let proc = |name: PCSTR| GetProcAddress(module, name).expect("pseudoconsole function exported");
            Api {
                create: std::mem::transmute::<Proc, CreateFn>(proc(s!("CreatePseudoConsole"))),
                resize: std::mem::transmute::<Proc, ResizeFn>(proc(s!("ResizePseudoConsole"))),
                close: std::mem::transmute::<Proc, CloseFn>(proc(s!("ClosePseudoConsole"))),
            }
        }
    })
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: on success both out-params are new handles that we own.
    unsafe {
        CreatePipe(&mut read, &mut write, None, 0)?;
        Ok((
            OwnedHandle::from_raw_handle(read.0),
            OwnedHandle::from_raw_handle(write.0),
        ))
    }
}

fn handle(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

fn size(cols: u16, rows: u16) -> COORD {
    COORD {
        X: cols as i16,
        Y: rows as i16,
    }
}
