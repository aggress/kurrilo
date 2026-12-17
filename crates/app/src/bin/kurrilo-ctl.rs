//! kurrilo-ctl: asks a kurrilo, through its Control API, to list its panes, read one, type into one or open
//! one. In a kurrilo pane it finds that kurrilo by `KURRILO_CONTROL`.

#[cfg(windows)]
#[path = "../token.rs"]
#[expect(dead_code, reason = "medium() is kurrilo's alone")]
mod token;

#[cfg(any(windows, test))]
const USAGE: &str = "usage: kurrilo-ctl [--to PIPE] list
       kurrilo-ctl [--to PIPE] read [--pane N] [--what screen|scrollback|last-output] [--lines N]
       kurrilo-ctl [--to PIPE] send --pane N [--enter]    (the text from stdin)
       kurrilo-ctl [--to PIPE] open [--as tab|right|down] [--profile P]";

fn main() {
    match run() {
        Ok(body) => {
            use std::io::Write;
            let _ = std::io::stdout().write_all(&body);
        }
        Err(e) => {
            eprintln!("kurrilo-ctl: {e}");
            std::process::exit(1);
        }
    }
}

/// The request the arguments make, and where to send it.
#[cfg(any(windows, test))]
fn request(
    args: impl Iterator<Item = String>,
    stdin: impl FnOnce() -> std::io::Result<Vec<u8>>,
) -> Result<(String, Vec<u8>), String> {
    let (mut opts, mut action, mut enter) = (std::collections::HashMap::new(), None, false);
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--enter" => enter = true,
            "--to" | "--pane" | "--what" | "--lines" | "--as" | "--profile" => {
                opts.insert(arg, args.next().ok_or(USAGE)?);
            }
            _ if action.is_none() && !arg.starts_with('-') => action = Some(arg),
            _ => return Err(USAGE.into()),
        }
    }
    let opt = |name: &str| opts.get(name).cloned();
    let to = opt("--to")
        .or_else(|| std::env::var("KURRILO_CONTROL").ok())
        .ok_or("no --to, and KURRILO_CONTROL isn't set (is control-api on?)")?;
    let single_token = |name: &str, v: String| -> Result<String, String> {
        if v.is_empty() || v.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(format!("{name}: invalid value"));
        }
        Ok(v)
    };
    let single_line = |name: &str, v: String| -> Result<String, String> {
        if v.is_empty() || v.chars().any(char::is_control) {
            return Err(format!("{name}: invalid value"));
        }
        Ok(v)
    };
    let line = match action.as_deref() {
        Some("list") => "list\n".into(),
        Some("read") => {
            let pane = single_token(
                "--pane",
                opt("--pane")
                    .or_else(|| std::env::var("KURRILO_PANE").ok())
                    .ok_or("read: no --pane")?,
            )?;
            let what = single_token("--what", opt("--what").unwrap_or("screen".into()))?;
            let lines = match opt("--lines") {
                Some(n) => format!(" {}", single_token("--lines", n)?),
                None => String::new(),
            };
            format!("read {pane} {what}{lines}\n").into_bytes()
        }
        // Never this pane by default: a script would type into itself.
        Some("send") => {
            let pane = single_token("--pane", opt("--pane").ok_or("send needs --pane")?)?;
            let text = stdin().map_err(|e| format!("stdin: {e}"))?;
            let enter = if enter { " enter" } else { "" };
            [format!("send {pane} {}{enter}\n", text.len()).into_bytes(), text].concat()
        }
        Some("open") => match (opt("--as").as_deref().unwrap_or("tab"), opt("--profile")) {
            ("tab", None) => "open tab\n".into(),
            ("tab", Some(profile)) => format!("open tab {}\n", single_line("--profile", profile)?).into_bytes(),
            (side @ ("right" | "down"), None) => format!("open {side}\n").into_bytes(),
            ("right" | "down", Some(_)) => return Err("a split takes its tab's profile".into()),
            _ => return Err(USAGE.into()),
        },
        _ => return Err(USAGE.into()),
    };
    Ok((to, line))
}

#[cfg(windows)]
fn run() -> Result<Vec<u8>, String> {
    use std::io::Read;
    let (to, request) = request(std::env::args().skip(1), || {
        let mut text = Vec::new();
        std::io::stdin().read_to_end(&mut text).map(|_| text)
    })?;
    // A kurrilo that has stopped answering ends the wait.
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(15));
        eprintln!("kurrilo-ctl: no answer in 15 s");
        std::process::exit(1);
    });
    ask(&to, &request)
}

#[cfg(not(windows))]
fn run() -> Result<Vec<u8>, String> {
    Err("kurrilo runs on Windows only".into())
}

/// Sends the request to kurrilo's pipe, once sure it is kurrilo's, and gives back the answer's body.
#[cfg(windows)]
fn ask(to: &str, request: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows::Win32::Security::{
        ACL, GetAce, LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
        SYSTEM_MANDATORY_LABEL_ACE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_NONE, OPEN_EXISTING, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    };
    use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};
    use windows::Win32::System::SystemServices::{
        SECURITY_MANDATORY_MEDIUM_RID, SYSTEM_MANDATORY_LABEL_ACE_TYPE, SYSTEM_MANDATORY_LABEL_NO_WRITE_UP,
    };
    use windows::core::HSTRING;

    let not_kurrilo = || format!("{to} isn't kurrilo's pipe");
    // Exactly `kurrilo-<pid>-<16 hex>`: nothing that could lead the open elsewhere, such as `..` to another host.
    let pid: u32 = (to.strip_prefix(r"\\.\pipe\kurrilo-"))
        .and_then(|rest| rest.split_once('-'))
        .filter(|(_, id)| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|(pid, _)| pid.parse().ok())
        .ok_or_else(not_kurrilo)?;
    let name = HSTRING::from(to);
    // SAFETY: Win32 calls on our own handle, with buffers that outlive them; the descriptor Windows allocates is
    // freed once read.
    let pipe = unsafe {
        if !WaitNamedPipeW(&name, 2000).as_bool() {
            return Err(format!("no kurrilo answers at {to}"));
        }
        // Identification only: a pipe that isn't kurrilo's can't act as the user.
        let pipe = CreateFileW(
            &name,
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )
        .map_err(|e| format!("{to}: {e}"))?;
        let pipe = OwnedHandle::from_raw_handle(pipe.0);
        let handle = HANDLE(pipe.as_raw_handle());
        let mut server = 0;
        GetNamedPipeServerProcessId(handle, &mut server).map_err(|e| e.to_string())?;
        // Its owner is the user, and its label medium with no-write-up, which a lower process can't set.
        let (mut owner, mut sacl, mut sd) = (
            PSID::default(),
            std::ptr::null_mut::<ACL>(),
            PSECURITY_DESCRIPTOR::default(),
        );
        let read = GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            Some(&mut sacl),
            Some(&mut sd),
        );
        let owned = read.is_ok() && token::sid_string(owner).is_some_and(|o| Some(o) == token::user());
        let mut ace = std::ptr::null_mut();
        let labelled = owned && !sacl.is_null() && GetAce(sacl, 0, &mut ace).is_ok() && {
            let ace = &*ace.cast::<SYSTEM_MANDATORY_LABEL_ACE>();
            u32::from(ace.Header.AceType) == SYSTEM_MANDATORY_LABEL_ACE_TYPE
                && ace.Mask & SYSTEM_MANDATORY_LABEL_NO_WRITE_UP != 0
                && token::rid(PSID(std::ptr::from_ref(&ace.SidStart).cast_mut().cast()))
                    == Some(SECURITY_MANDATORY_MEDIUM_RID as u32)
        };
        if read.is_ok() {
            let _ = LocalFree(Some(HLOCAL(sd.0)));
        }
        if server != pid || !labelled {
            return Err(not_kurrilo());
        }
        pipe
    };
    let mut pipe = std::fs::File::from(pipe);
    pipe.write_all(request).map_err(|e| e.to_string())?;
    // `ok <bytes>` and the body, or `error <why>`.
    let mut reader = BufReader::new(pipe);
    let mut head = String::new();
    reader.read_line(&mut head).map_err(|e| e.to_string())?;
    let head = head.trim_end();
    if let Some(why) = head.strip_prefix("error ") {
        return Err(why.into());
    }
    const MAX_BODY: usize = 32 << 20;
    let len: usize = (head.strip_prefix("ok ").and_then(|n| n.parse().ok()))
        .filter(|&n| n <= MAX_BODY)
        .ok_or("kurrilo's answer was garbled")?;
    let mut body = vec![0; len];
    reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(args: &[&str], stdin: &str) -> Result<String, String> {
        let args = ["--to", "p"].iter().chain(args).map(|a| a.to_string());
        let stdin = stdin.as_bytes().to_vec();
        request(args, || Ok(stdin)).map(|(_, r)| String::from_utf8(r).unwrap())
    }

    #[test]
    fn the_arguments_make_one_request() {
        assert_eq!(line(&["list"], ""), Ok("list\n".into()));
        assert_eq!(
            line(&["read", "--pane", "2", "--what", "last-output"], ""),
            Ok("read 2 last-output\n".into())
        );
        assert_eq!(
            line(&["send", "--pane", "2", "--enter"], "ls é"),
            Ok("send 2 5 enter\nls é".into())
        );
        assert_eq!(
            line(&["open", "--profile", "Ubuntu (WSL)"], ""),
            Ok("open tab Ubuntu (WSL)\n".into())
        );
        assert_eq!(line(&["open", "--as", "down"], ""), Ok("open down\n".into()));
        assert!(line(&["send"], "x").is_err(), "send needs --pane");
        assert!(line(&["open", "--as", "right", "--profile", "P"], "").is_err());
        assert!(line(&["close"], "").is_err());
    }
}
