//! Files dropped on a pane: where they go, how their paths are typed into a local shell, and the sftp batch
//! lines that copy them to another computer. The place comes from whatever program runs in the pane, so every rule
//! here is a refusal of something that could be read two ways.

use kurrilo_vt::{plain, shown};

use kurrilo_vt::decoded;

/// Windows sftp reads its batch file 2,047 bytes at a time and runs the rest of a longer line as another command.
const LINE: usize = 2000;
const FOLDER: usize = 512;
/// `Frame.folder`'s cap: a report that reached it was cut short.
const REPORT: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// A Windows shell on this computer, cmd or PowerShell.
    Windows,
    /// A shell in WSL on this computer.
    Wsl,
    Remote {
        host: String,
        folder: String,
    },
}

/// Where a drop on a pane goes, from its shell's folder report (`Frame.folder`) and this computer's names; else why
/// not, for the notice.
pub fn place(report: &str, names: &[&str]) -> Result<Place, &'static str> {
    if report.is_empty() {
        return Err("The shell hasn't said where it is");
    }
    let unread = "The shell's folder can't be read";
    let rest = report
        .strip_prefix("file://")
        .filter(|_| report.len() < REPORT)
        .ok_or(unread)?;
    let (host, path) = rest.split_at(rest.find('/').ok_or(unread)?);
    let path = String::from_utf8(decoded(path)).map_err(|_| unread)?;
    let host = host.to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    if host.is_empty() || host == "localhost" || names.iter().any(|n| n.eq_ignore_ascii_case(host)) {
        let b = path.as_bytes();
        return Ok(if b.len() >= 3 && b[1].is_ascii_alphabetic() && b[2] == b':' {
            Place::Windows
        } else {
            Place::Wsl
        });
    }
    if !host_ok(host) {
        return Err("The shell named a computer kurrilo won't copy to");
    }
    if !folder_ok(&path) {
        return Err("The folder's name can't be sent safely");
    }
    Ok(Place::Remote {
        host: host.to_string(),
        folder: path,
    })
}

/// Whether ssh's own reading of the user's config for a host (`ssh -G`'s output) sends it to this computer, as an
/// alias can: a drag never fetches from there, as only a proven prompt names this computer's files.
pub fn resolves_here(config: &str, names: &[&str]) -> bool {
    let Some(name) = config.lines().find_map(|l| l.strip_prefix("hostname ")) else {
        return true;
    };
    let name = name.trim().to_ascii_lowercase();
    let name = name.trim_end_matches('.');
    match name.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        Ok(ip) => {
            let ip = ip.to_canonical();
            let mine = |n: &&str| {
                n.trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|n| n.to_canonical() == ip)
            };
            ip.is_loopback() || ip.is_unspecified() || names.iter().any(mine)
        }
        Err(_) => {
            !host_ok(name)
                || name == "localhost"
                || name.ends_with(".localhost")
                // A dotted number short of an address, which ssh reads as one.
                || name.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                || names.iter().any(|n| n.eq_ignore_ascii_case(name))
        }
    }
}

/// A validated `[user@]host` destination parsed from a local `ssh` command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshTarget {
    pub user: Option<String>,
    pub host: String,
}

impl SshTarget {
    /// Formats as `[user@]host`.
    pub fn display(&self) -> String {
        match &self.user {
            Some(u) => format!("{u}@{}", self.host),
            None => self.host.clone(),
        }
    }
}

/// Validates `[user@]host` (and optional `-l user`) against user/host/localhost rules, stripping at most one
/// trailing dot consistently with [`place`].
fn validate_ssh_target(user: Option<&str>, to: &str, names: &[&str]) -> Result<SshTarget, &'static str> {
    let no = "kurrilo can't tell where this ssh connects; copy with sftp yourself";
    let (user, host) = match (to.rsplit_once('@'), user) {
        (Some(_), Some(_)) => return Err(no),
        (Some((u, h)), None) => (Some(u), h),
        (None, u) => (u, to),
    };
    let host = host.to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    let user_ok = |u: &str| {
        (1..=32).contains(&u.len())
            && u.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && !u.starts_with(['-', '.'])
    };
    if !host_ok(host) || !user.is_none_or(user_ok) {
        return Err(no);
    }
    if resolves_here(&format!("hostname {host}"), names) {
        return Err("That ssh connects to this computer");
    }
    Ok(SshTarget {
        user: user.map(str::to_string),
        host: host.to_string(),
    })
}

/// Where a local `ssh` line connects, as sftp's `[user@]host`, if it is one: its first word is `ssh`, then
/// only flags without a value, `-l user` and one `[user@]host`, in any order; anything else could reach a port, key or
/// host sftp wouldn't, so it is refused.
pub fn ssh(line: &str, names: &[&str]) -> Option<Result<String, &'static str>> {
    let mut words = line.split(' ').filter(|w| !w.is_empty());
    let first = words.next()?;
    if !first.eq_ignore_ascii_case("ssh") && !first.eq_ignore_ascii_case("ssh.exe") {
        return None;
    }
    let no = Err("kurrilo can't tell where this ssh connects; copy with sftp yourself");
    if line.len() >= 1000 || !line.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        return Some(no);
    }
    let (mut user, mut to) = (None, None);
    while let Some(word) = words.next() {
        match word.strip_prefix('-') {
            Some("l") if user.is_none() => match words.next() {
                Some(u) => user = Some(u),
                None => return Some(no),
            },
            Some(flags) if !flags.is_empty() && flags.chars().all(|c| "46AaCKkNqTtvXxYy".contains(c)) => {}
            None if to.is_none() => to = Some(word),
            _ => return Some(no),
        }
    }
    let Some(to) = to else { return Some(no) };
    Some(validate_ssh_target(user, to, names).map(|t| t.display()))
}

/// Where a local `ssh` line connects for drag-out user matching: accepts forms plus POSIX option order
/// with a trailing remote command (e.g. `ssh -t alice@server bash -l`), refusing shell metacharacters and any option
/// that changes host, port, key, jump, or config.
pub fn ssh_for_drag(line: &str, names: &[&str]) -> Option<SshTarget> {
    if line.len() >= 1000
        || !line.bytes().all(|b| (b' '..=b'~').contains(&b))
        || line.contains([';', '&', '|', '$', '`', '(', ')', '{', '}', '<', '>', '\\', '"', '\''])
    {
        return None;
    }
    let mut words = line.split(' ').filter(|w| !w.is_empty());
    let first = words.next()?;
    if !first.eq_ignore_ascii_case("ssh") && !first.eq_ignore_ascii_case("ssh.exe") {
        return None;
    }
    if let Some(Ok(target)) = ssh(line, names) {
        return match target.rsplit_once('@') {
            Some((u, h)) => Some(SshTarget {
                user: Some(u.to_string()),
                host: h.to_string(),
            }),
            None => Some(SshTarget {
                user: None,
                host: target,
            }),
        };
    }
    let (mut user, mut to) = (None, None);
    while let Some(word) = words.next() {
        match word.strip_prefix('-') {
            Some("l") if user.is_none() => user = Some(words.next()?),
            Some(flags) if !flags.is_empty() && flags.chars().all(|c| "46AaCKkNqTtvXxYy".contains(c)) => {}
            None => {
                to = Some(word);
                break;
            }
            _ => return None,
        }
    }
    let to = to?;
    // Refuse options placed after the host (e.g. `ssh server -p 2222`), which aren't remote commands.
    if words.next().is_some_and(|w| w.starts_with('-')) {
        return None;
    }
    validate_ssh_target(user, to, names).ok()
}

/// Strips at most one trailing dot and ensures non-empty DNS labels.
fn clean_host(host: &str) -> Option<&str> {
    let h = host.strip_suffix('.').unwrap_or(host);
    (!h.is_empty() && !h.starts_with('.') && !h.ends_with('.') && !h.contains("..")).then_some(h)
}

/// Whether `ssh_target` (`[user@]host`) and a remote `OSC 7` host name the same computer, ignoring any `user@`
/// prefix, at most one trailing dot, and ASCII case.
pub fn same_host(ssh_target: &str, remote_host: &str) -> bool {
    let ssh_host = ssh_target.rsplit_once('@').map_or(ssh_target, |(_, h)| h);
    let (Some(a), Some(b)) = (clean_host(ssh_host), clean_host(remote_host)) else {
        return false;
    };
    a.eq_ignore_ascii_case(b)
}

/// Whether a proven Windows `ssh` host matches a remote `OSC 7`/`OSC 8` host: exact match (ignoring a single trailing
/// dot and ASCII case) or a single DNS label matching the first label of an FQDN.
pub fn host_matches(ssh_host: &str, remote_host: &str) -> bool {
    let (Some(a), Some(b)) = (clean_host(ssh_host), clean_host(remote_host)) else {
        return false;
    };
    let label_of = |short: &str, full: &str| {
        !short.contains('.')
            && full.as_bytes().get(short.len()) == Some(&b'.')
            && full.as_bytes()[..short.len()].eq_ignore_ascii_case(short.as_bytes())
    };
    a.eq_ignore_ascii_case(b) || label_of(a, b) || label_of(b, a)
}

/// A name, not a loopback address or a number ssh would read as one.
fn host_ok(host: &str) -> bool {
    (1..=253).contains(&host.len())
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && !host.starts_with('-')
        && !host.starts_with("127.")
        && !host.bytes().all(|b| b.is_ascii_digit())
        && host.split('.').all(|label| {
            let b = label.as_bytes();
            !b.is_empty() && !(b.starts_with(b"0x") || (b.len() > 1 && b[0] == b'0' && b[1].is_ascii_digit()))
        })
}

/// One the box shows exactly as sftp gets it: no `"` or `\` (Windows sftp turns `\` into `/` before it reads the
/// quotes), no `.`, `..` or empty step, and nothing kurrilo wouldn't show as itself.
pub(crate) fn folder_ok(folder: &str) -> bool {
    folder.starts_with('/')
        && folder.len() <= FOLDER
        && !folder.contains(['"', '\\'])
        && !folder.contains("//")
        && folder.split('/').all(|s| s != "." && s != "..")
        && folder
            .chars()
            .all(|c| c == ' ' || (!c.is_whitespace() && shown(c) && plain_width(c)))
        && plain(folder, usize::MAX) == folder
}

/// Drawn left to right at the width the box counts for it: Latin, Greek, Cyrillic, kana, CJK and Hangul, with no
/// combining marks, so nothing is clipped or reordered (a strong right-to-left letter turns the steps round).
fn plain_width(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{A1}'..='\u{AC}' | '\u{AE}'..='\u{24F}' | '\u{370}'..='\u{377}' | '\u{37A}'..='\u{37F}' | '\u{384}'..='\u{38A}' | '\u{38C}'
        | '\u{38E}'..='\u{3A1}' | '\u{3A3}'..='\u{3FF}' | '\u{400}'..='\u{482}'
        | '\u{48A}'..='\u{52F}' | '\u{3041}'..='\u{3096}' | '\u{30A0}'..='\u{30FF}' | '\u{3400}'..='\u{4DB5}'
        | '\u{4E00}'..='\u{9FEF}' | '\u{AC00}'..='\u{D7A3}')
}

/// A dropped file kurrilo can name in a batch line or a paste: on a drive, with nothing Win32 forbids in a name but a
/// disk written elsewhere can hold.
pub fn file_ok(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() > 3
        && b[0].is_ascii_alphabetic()
        && &b[1..3] == b":\\"
        && !path.contains('"')
        && !path.chars().any(|c| !kurrilo_vt::shown(c))
}

/// Paths for a Windows shell, which may be cmd or PowerShell: double quotes unless PowerShell would act on something
/// inside them, then single quotes unless cmd would act on something outside double quotes.
pub fn windows_paths(paths: &[&str]) -> Result<String, &'static str> {
    let quoted: Option<Vec<String>> = paths
        .iter()
        .map(|p| {
            if !p.contains(['$', '`', '“', '”', '„']) {
                Some(format!("\"{p}\""))
            } else if !p.contains(['&', '^', '|', '<', '>']) {
                let doubled = p.chars().flat_map(|c| {
                    let quote = matches!(c, '\'' | '‘' | '’' | '‚' | '‛');
                    std::iter::repeat_n(c, 1 + usize::from(quote))
                });
                Some(format!("'{}'", doubled.collect::<String>()))
            } else {
                None
            }
        })
        .collect();
    Ok(quoted
        .ok_or("A file's name can't be typed safely in this shell")?
        .join(" "))
}

/// Paths for a WSL shell: `C:\a b` as `'/mnt/c/a b'`.
pub fn wsl_paths(paths: &[&str]) -> String {
    let quoted: Vec<String> = paths
        .iter()
        .map(|p| {
            let path = format!("/mnt/{}/{}", p[..1].to_ascii_lowercase(), p[3..].replace('\\', "/"));
            if path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_./+,:@%-".contains(&b))
            {
                path
            } else {
                format!("'{}'", path.replace('\'', r"'\''"))
            }
        })
        .collect();
    quoted.join(" ")
}

/// The destination as sftp gets it and the box shows it.
pub fn destination(folder: &str) -> String {
    if folder.ends_with('/') {
        folder.to_string()
    } else {
        format!("{folder}/")
    }
}

/// Safe POSIX path to paste into a remote pane after uploading `name` into `folder`.
pub fn remote_paste_path(folder: &str, name: &str) -> String {
    let (prefix, body) = if folder == "." || folder == "./" {
        ("~/", name.to_string())
    } else if folder.starts_with('/') {
        ("", format!("{}{name}", destination(folder)))
    } else {
        ("~/", format!("{}{name}", destination(folder)))
    };
    if body
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_./+,:@%-".contains(&b))
    {
        format!("{prefix}{body}")
    } else {
        format!("{prefix}'{}'", body.replace('\'', r"'\''"))
    }
}

/// Safe POSIX path to paste into a remote pane after uploading `name` to `target`.
/// When `target` is a folder (`.` or ends with `/`), appends `name`; when `target` is a renamed single-file target
/// (no trailing `/`), uses `target` directly.
pub fn remote_paste_target(target: &str, name: &str) -> String {
    if target == "." || target == "./" || target.ends_with('/') {
        return remote_paste_path(target, name);
    }
    let (prefix, body) = if target.starts_with('/') {
        ("", target)
    } else {
        ("~/", target)
    };
    if body
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_./+,:@%-".contains(&b))
    {
        format!("{prefix}{body}")
    } else {
        format!("{prefix}'{}'", body.replace('\'', r"'\''"))
    }
}

/// Validates a user-edited remote destination in the drop confirmation box:
/// - `~` / `~/` -> `.` (home folder)
/// - `~/sub/path/` or `/path/` -> folder target ending in `/`
/// - With `allow_file = true` (single file), a path without a trailing `/` (e.g. `~/new.png` or `/var/tmp/box.png`)
///   is kept without a trailing `/` so `sftp put` renames the file on copy (or puts into it if it is an existing dir).
pub fn parse_user_destination(raw: &str, allow_file: bool) -> Result<String, &'static str> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("Enter a destination folder (e.g. ~/ or /path/)");
    }
    if s == "~" || s == "~/" {
        return Ok(".".into());
    }
    if s == "/" {
        return Ok("/".into());
    }
    if let Some(rest) = s.strip_prefix("~/") {
        let synthetic = format!("/{rest}");
        if !folder_ok(&synthetic) {
            return Err("Path can't contain quotes, backslashes, .. or //");
        }
        return Ok(if allow_file && !rest.ends_with('/') {
            rest.to_string()
        } else {
            destination(rest)
        });
    }
    if !s.starts_with('/') {
        return Err("Path must start with / or ~/");
    }
    if !folder_ok(s) {
        return Err("Path can't contain quotes, backslashes, .. or //");
    }
    Ok(if allow_file && !s.ends_with('/') {
        s.to_string()
    } else {
        destination(s)
    })
}

/// Validates a user-edited remote destination folder in the drop confirmation box.
pub fn parse_user_folder(raw: &str) -> Result<String, &'static str> {
    parse_user_destination(raw, false)
}

/// The batch that copies `path` into `folder`, unless its line would be long enough to split. `@` keeps sftp from
/// echoing it, so the folder never reaches the console.
pub fn batch(path: &str, folder: &str) -> Option<String> {
    batch_target(path, &destination(folder))
}

/// The batch that copies `path` to `target` (a folder ending in `/` or `.`, or a single-file rename target without a
/// trailing `/`).
pub fn batch_target(path: &str, target: &str) -> Option<String> {
    let remote = if target == "." { "./" } else { target };
    let line = format!("@put \"{}\" \"{remote}\"", path.replace('\\', "/"));
    (line.len() < LINE).then(|| format!("@progress\n{line}\n"))
}

/// The batch that copies another computer's `path` into this computer's folder `into`, for a drag: checked
/// as `batch`'s.
pub fn get(path: &str, into: &str) -> Option<String> {
    let line = format!("@get \"{path}\" \"{}/\"", into.replace('\\', "/"));
    (line.len() < LINE).then(|| format!("{line}\n"))
}

/// Like [`get`], with `@progress` enabled so the activity line can track transfer percentage.
pub fn get_progress(path: &str, into: &str) -> Option<String> {
    let line = format!("@get \"{path}\" \"{}/\"", into.replace('\\', "/"));
    (line.len() < LINE).then(|| format!("@progress\n{line}\n"))
}

/// Batch to fetch one remote regular file to an exact local file path, with `@progress` enabled.
pub fn get_file(remote: &str, local_file: &str) -> Option<String> {
    let line = format!("@get \"{remote}\" \"{}\"", local_file.replace('\\', "/"));
    (line.len() < LINE).then(|| format!("@progress\n{line}\n"))
}

/// The percent on sftp's newest meter line, which starts with the file's name, so the last `NN%` on it.
pub fn percent(lines: &[String]) -> Option<u8> {
    lines
        .iter()
        .rev()
        .find_map(|l| l.split_whitespace().rev().find_map(meter))
}

fn meter(token: &str) -> Option<u8> {
    token.strip_suffix('%')?.parse().ok().filter(|&p| p <= 100)
}

/// sftp's last line that isn't its meter, for why a copy failed.
pub fn said(lines: &[String]) -> Option<&str> {
    lines
        .iter()
        .rev()
        .map(|l| l.trim())
        .find(|l| !l.is_empty() && *l != "Progress meter enabled" && !l.split_whitespace().any(|t| meter(t).is_some()))
}

/// Why a copy to `host` failed, in words picked by what sftp said; else its words, labelled, as the server may have
/// written them.
pub fn why(host: &str, said: Option<&str>) -> String {
    let said = said.unwrap_or("");
    if said.contains("Could not resolve") {
        format!("Windows can't reach {host} directly")
    } else if said.contains("Host key verification failed") {
        format!("{host}'s key isn't known to Windows")
    } else if said.contains("Permission denied (") {
        format!("Windows can't sign in to {host} without a password")
    } else if said.is_empty() {
        format!("Windows can't copy to {host}")
    } else {
        format!("Windows can't copy to {host}. sftp said: {}", plain(said, 200))
    }
}

/// A file's size as the box shows it.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{} KB", bytes / 1000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_lines() {
        let names = ["workstation"];
        let to = |line| ssh(line, &names);
        assert_eq!(to("ls"), None);
        assert_eq!(to("sshd"), None);
        assert_eq!(to("ssh server"), Some(Ok("server".into())));
        assert_eq!(to("SSH.exe  -At  Alice@Server -v"), Some(Ok("Alice@server".into())));
        assert_eq!(to("ssh server -l alice"), Some(Ok("alice@server".into())));
        assert_eq!(to("ssh 192.0.2.10"), Some(Ok("192.0.2.10".into())));
        assert_eq!(to("ssh WORKSTATION"), Some(Err("That ssh connects to this computer")));
        assert_eq!(to("ssh localhost"), Some(Err("That ssh connects to this computer")));
        for refused in [
            "ssh",
            "ssh -p 2222 server",
            "ssh server -p 2222",
            "ssh -J jump server",
            "ssh -oProxyCommand=x server",
            "ssh server ls",
            "ssh -l a -l b server",
            "ssh -l a b@server",
            "ssh -l -oX server",
            "ssh -lroot server",
            "ssh ssh://server",
            "ssh server;calc",
            "ssh 'server'",
            "ssh a%b@server",
            "ssh .a@server",
            "ssh 127.0.0.1",
            "ssh ::1",
            "ssh server\u{200b}",
            "ssh -",
            "ssh server -l",
            "ssh localhost.",
            "ssh x.localhost",
            "ssh 10.1",
        ] {
            assert!(matches!(to(refused), Some(Err(_))), "{refused}");
        }
        assert!(matches!(to(&format!("ssh {}", "a".repeat(1000))), Some(Err(_))));
    }

    const NAMES: &[&str] = &["DESKTOP-1", "desktop-1.home.arpa"];

    fn remote(host: &str, folder: &str) -> Result<Place, &'static str> {
        Ok(Place::Remote {
            host: host.into(),
            folder: folder.into(),
        })
    }

    #[test]
    fn a_report_names_the_place() {
        assert_eq!(
            place("file://remote/home/r/notes", NAMES),
            remote("remote", "/home/r/notes")
        );
        assert_eq!(place("file://Remote./home/r%20x", NAMES), remote("remote", "/home/r x"));
        assert_eq!(place("file:///C:/Users/r", NAMES), Ok(Place::Windows));
        assert_eq!(place("file://desktop-1/C:/Users/r", NAMES), Ok(Place::Windows));
        assert_eq!(place("file://LOCALHOST./home/r", NAMES), Ok(Place::Wsl));
        assert_eq!(place("file://DESKTOP-1.home.arpa/home/r", NAMES), Ok(Place::Wsl));
        assert!(place("", NAMES).is_err());
        assert!(place("/home/r", NAMES).is_err());
        assert!(place(&format!("file://a/{}", "x".repeat(REPORT)), NAMES).is_err());
        assert!(place("file://a/%FF", NAMES).is_err());
    }

    #[test]
    fn hosts_that_could_be_read_two_ways_are_refused() {
        for host in [
            "-oProxyCommand=x",
            "127.0.0.1",
            "127.1",
            "2130706433",
            "0x7f.1",
            "0177.0.0.1",
            "a_b",
            "a:b",
        ] {
            assert!(place(&format!("file://{host}/tmp"), NAMES).is_err(), "{host}");
        }
        assert!(place("file://192.0.2.18/tmp", NAMES).is_ok());
        assert!(place("file://198.51.100.1/tmp", NAMES).is_ok());
        assert!(place(&format!("file://{}/tmp", "a".repeat(254)), NAMES).is_err());
    }

    #[test]
    fn folders_that_could_be_read_two_ways_are_refused() {
        for folder in [
            "/a\"b",
            "/a%5Cb",
            "/a//b",
            "/a/../b",
            "/a/./b",
            "/a%0Ab",
            "/a%09b",
            "/a\u{202E}b",
            "/a\u{200B}b",
            "/a%E2%80%AEb",
            "/a%20%20b",
            "/a%C2%A0b",
            "/r/%F0%9F%9A%80/hidden",
            "/srv/%D7%90%D7%91/%D7%92%D7%93",
            "/a%CC%81b",
            "/a%C2%ADb",
            "/a%CD%B8b",
        ] {
            assert!(place(&format!("file://h{folder}"), NAMES).is_err(), "{folder}");
        }
        assert!(place(&format!("file://h/{}", "x".repeat(FOLDER)), NAMES).is_err());
        assert_eq!(place("file://h/a b/c#'d/[e]", NAMES), remote("h", "/a b/c#'d/[e]"));
        assert_eq!(place("file://h/", NAMES), remote("h", "/"));
        assert_eq!(
            place("file://h/srv/%E6%BC%A2/%C3%A9t%C3%A9", NAMES),
            remote("h", "/srv/漢/été")
        );
    }

    #[test]
    fn dropped_files_must_be_on_a_drive_and_nameable() {
        assert!(file_ok(r"C:\Users\r\a b.txt"));
        assert!(!file_ok(r"\\server\share\a"));
        assert!(!file_ok(r"\\?\C:\a"));
        assert!(!file_ok("E:\\a\nb"));
        assert!(!file_ok("E:\\a\"b"));
    }

    #[test]
    fn windows_paths_are_quoted_for_both_shells() {
        assert_eq!(
            windows_paths(&[r"C:\a b.txt", r"C:\c"]),
            Ok(r#""C:\a b.txt" "C:\c""#.into())
        );
        assert_eq!(windows_paths(&[r"C:\x$(calc).txt"]), Ok(r"'C:\x$(calc).txt'".into()));
        assert_eq!(windows_paths(&["C:\\it's ‘$’.txt"]), Ok("'C:\\it''s ‘‘$’’.txt'".into()));
        assert_eq!(windows_paths(&["C:\\a”;calc;”.txt"]), Ok("'C:\\a”;calc;”.txt'".into()));
        assert!(windows_paths(&[r"C:\$a&calc&.txt"]).is_err());
        assert!(windows_paths(&[r"C:\`a^b"]).is_err());
        assert!(windows_paths(&[r"E:\$x|calc|y"]).is_err());
        assert!(windows_paths(&[r"E:\$x>C:\out"]).is_err());
        assert!(windows_paths(&[r"E:\$x<in"]).is_err());
        assert_eq!(windows_paths(&[r"C:\a&calc.txt"]), Ok(r#""C:\a&calc.txt""#.into()));
    }

    #[test]
    fn wsl_paths_go_through_mnt() {
        assert_eq!(wsl_paths(&[r"C:\Users\r\a.txt"]), "/mnt/c/Users/r/a.txt");
        assert_eq!(wsl_paths(&[r"D:\it's a$b"]), r"'/mnt/d/it'\''s a$b'");
    }

    #[test]
    fn a_batch_puts_one_file_into_the_folder() {
        assert_eq!(
            batch(r"C:\Users\r\a b.txt", "/home/r/notes").as_deref(),
            Some("@progress\n@put \"C:/Users/r/a b.txt\" \"/home/r/notes/\"\n")
        );
        assert_eq!(destination("/"), "/");
        let folder = format!("/{}", "é".repeat(255));
        let path = format!(r"C:\{}", "x".repeat(LINE - folder.len() - 15));
        assert!(batch(&path, &folder).is_some());
        assert!(
            batch(&format!("{path}x"), &folder).is_none(),
            "counted in UTF-8 bytes, with @put and quotes"
        );
    }

    #[test]
    fn a_host_ssh_sends_to_this_computer_is_refused() {
        let here = |name: &str| resolves_here(&format!("user r\nhostname {name}\nport 22\n"), &["PC1", "pc1.lan"]);
        for name in [
            "localhost",
            "LOCALHOST.",
            "a.localhost",
            "127.0.0.1",
            "127.1",
            "0.0.0.0",
            "::1",
            "[::1]",
            "2130706433",
            "::ffff:127.0.0.1",
            "[::ffff:7f00:1]",
            "0.1",
            "0x7f.1",
            "pc1",
            "PC1.lan",
        ] {
            assert!(here(name), "{name}");
        }
        for name in ["server", "server.lan", "192.0.2.18", "2001:db8::1"] {
            assert!(!here(name), "{name}");
        }
        assert!(resolves_here("user r\n", &[]), "no hostname line");
        let mine = ["PC1", "192.0.2.20", "fe80::1"];
        assert!(resolves_here("hostname 192.0.2.20\n", &mine), "its own address");
        assert!(
            resolves_here("hostname ::ffff:192.0.2.20\n", &mine),
            "its own address, mapped"
        );
        assert!(resolves_here("hostname [fe80::1]\n", &mine), "its own IPv6 address");
        assert!(!resolves_here("hostname 192.0.2.18\n", &mine), "another computer's");
    }

    #[test]
    fn a_get_batch_fetches_one_file_into_the_temp_folder() {
        assert_eq!(
            get("/home/r/a b.txt", r"C:\Temp\kurrilo-get-1").as_deref(),
            Some("@get \"/home/r/a b.txt\" \"C:/Temp/kurrilo-get-1/\"\n")
        );
        assert!(get(&format!("/{}", "x".repeat(LINE)), r"C:\T").is_none());
    }

    #[test]
    fn the_meter_gives_the_percent_and_the_rest_why() {
        let lines: Vec<String> = [
            "Progress meter enabled",
            "50% of 99%.bin                       48%  1.2MB   2.0MB/s   00:03 ETA",
        ]
        .map(String::from)
        .into();
        assert_eq!(percent(&lines), Some(48));
        assert_eq!(said(&lines), None);
        let failed: Vec<String> = [
            "Progress meter enabled",
            "ssh: Could not resolve hostname db1: No such host is known.",
        ]
        .map(String::from)
        .into();
        assert_eq!(percent(&failed), None);
        assert_eq!(why("db1", said(&failed)), "Windows can't reach db1 directly");
        assert_eq!(
            why("h", Some("Connection closed\u{1b}[2J")),
            "Windows can't copy to h. sftp said: Connection closed [2J"
        );
        assert_eq!(why("h", None), "Windows can't copy to h");
        let remote = why("h", Some("remote open(\"/x/a\"): Permission denied"));
        assert_eq!(
            remote,
            "Windows can't copy to h. sftp said: remote open(\"/x/a\"): Permission denied"
        );
    }

    #[test]
    fn sizes_read_as_on_the_mock() {
        assert_eq!(size(512), "512 B");
        assert_eq!(size(310_000), "310 KB");
        assert_eq!(size(2_400_000), "2.4 MB");
    }

    #[test]
    fn same_host_matches_ignoring_user_case_and_trailing_dots() {
        assert!(same_host("server", "server"));
        assert!(same_host("alice@Server.", "server"));
        assert!(same_host("alice@server", "SERVER."));
        assert!(!same_host("server", "remote"));
        assert!(!same_host("alice@", "alice"));
        assert!(!same_host("server..", "server"));
        assert!(!same_host("server..", "server.."));
        assert!(!same_host(".server", ".server"));
        assert!(!same_host("server..foo", "server..foo"));
        assert!(!same_host("...", "..."));
        assert!(!same_host("", ""));
    }

    #[test]
    fn host_matches_and_ssh_for_drag_follow_0022() {
        assert!(host_matches("server", "server"));
        assert!(host_matches("server.", "SERVER"));
        assert!(host_matches("server", "server.home.arpa"));
        assert!(host_matches("server.home.arpa.", "server"));
        assert!(!host_matches("server.home.arpa", "server.corp.example"));
        assert!(!host_matches("server", "remote"));
        assert!(!host_matches("server", "server.."));
        assert!(!host_matches("server..", "server"));
        assert!(!host_matches("server", "server..home.arpa"));
        assert!(!host_matches(".server", ".server.home.arpa"));
        assert!(!host_matches("se", "server.home.arpa"));
        // Non-ASCII input where short.len() lands mid-UTF-8-char never panics on byte slicing.
        assert!(!host_matches("a", "é.example"));
        assert!(host_matches("é", "é.example"));

        let names = ["workstation"];
        let drag = |line| ssh_for_drag(line, &names);
        assert_eq!(
            drag("ssh alice@server"),
            Some(SshTarget {
                user: Some("alice".into()),
                host: "server".into()
            })
        );
        assert_eq!(
            drag("ssh -At -l alice Server. bash -l"),
            Some(SshTarget {
                user: Some("alice".into()),
                host: "server".into()
            })
        );
        assert_eq!(
            drag("ssh.exe alice@server.home.arpa tmux attach"),
            Some(SshTarget {
                user: Some("alice".into()),
                host: "server.home.arpa".into()
            })
        );
        assert_eq!(
            drag("ssh server"),
            Some(SshTarget {
                user: None,
                host: "server".into()
            })
        );
        // Trailing dot stripped consistently in ssh() too.
        assert_eq!(ssh("ssh alice@server.", &names), Some(Ok("alice@server".into())));
        for bad in [
            "ssh alice@server..",
            "ssh alice@.server",
            "ssh alice@server..foo",
            "ssh -p 2222 alice@server bash",
            "ssh alice@server -p 2222",
            "ssh -- alice@server",
            "ssh alice@server; ls",
            "ssh alice@server && ls",
            "ssh alice@server {a,b}",
            r"ssh alice@server \x",
            "ssh alice@workstation",
            "ssh alice@localhost",
        ] {
            assert_eq!(drag(bad), None, "{bad}");
        }
    }

    #[test]
    fn parse_user_folder_validates_and_normalizes() {
        assert_eq!(parse_user_folder("~"), Ok(".".into()));
        assert_eq!(parse_user_folder("~/"), Ok(".".into()));
        assert_eq!(parse_user_folder("~/work/tmp"), Ok("work/tmp/".into()));
        assert_eq!(parse_user_folder("~/work/tmp/"), Ok("work/tmp/".into()));
        assert_eq!(parse_user_folder("/var/tmp"), Ok("/var/tmp/".into()));
        assert_eq!(parse_user_folder("/var/tmp/"), Ok("/var/tmp/".into()));
        assert_eq!(parse_user_folder(" /srv/data "), Ok("/srv/data/".into()));
        for bad in [
            "",
            "   ",
            "relative/path",
            "~/../etc",
            "/var/../etc",
            "/var//tmp",
            r#"/var/"tmp""#,
            r"/var\tmp",
        ] {
            assert!(parse_user_folder(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn remote_paste_path_formats_and_quotes_safely() {
        assert_eq!(remote_paste_path(".", "shot.png"), "~/shot.png");
        assert_eq!(remote_paste_path("./", "shot.png"), "~/shot.png");
        assert_eq!(remote_paste_path("work/tmp/", "shot.png"), "~/work/tmp/shot.png");
        assert_eq!(remote_paste_path("-dir/", "shot.png"), "~/-dir/shot.png");
        assert_eq!(remote_paste_path("my dir/", "shot.png"), "~/'my dir/shot.png'");
        assert_eq!(remote_paste_path("a'b/", "shot.png"), "~/'a'\\''b/shot.png'");
        assert_eq!(
            remote_paste_path("/home/alice/kurrilo", "kurrilo-paste.png"),
            "/home/alice/kurrilo/kurrilo-paste.png"
        );
        assert_eq!(
            remote_paste_path("/home/alice/my dir/", "shot.png"),
            "'/home/alice/my dir/shot.png'"
        );
    }

    #[test]
    fn single_file_destination_without_trailing_slash_renames_on_copy() {
        // Folder targets (trailing / or ~ or /).
        assert_eq!(parse_user_destination("~", true), Ok(".".into()));
        assert_eq!(parse_user_destination("~/", true), Ok(".".into()));
        assert_eq!(parse_user_destination("/", true), Ok("/".into()));
        assert_eq!(parse_user_destination("/var/tmp/", true), Ok("/var/tmp/".into()));
        assert_eq!(parse_user_destination("~/work/", true), Ok("work/".into()));
        // Single-file rename targets (no trailing /).
        assert_eq!(
            parse_user_destination("/var/tmp/box.png", true),
            Ok("/var/tmp/box.png".into())
        );
        assert_eq!(parse_user_destination("~/box.png", true), Ok("box.png".into()));
        assert_eq!(
            parse_user_destination("~/work/box.png", true),
            Ok("work/box.png".into())
        );
        // Multi-file drops always normalize to folders.
        assert_eq!(
            parse_user_destination("/var/tmp/box.png", false),
            Ok("/var/tmp/box.png/".into())
        );
        // sftp batch preserves exact file target without appending /.
        assert_eq!(
            batch_target(r"C:\Users\r\shot.png", "/var/tmp/box.png").as_deref(),
            Some("@progress\n@put \"C:/Users/r/shot.png\" \"/var/tmp/box.png\"\n")
        );
        assert_eq!(
            batch_target(r"C:\Users\r\shot.png", ".").as_deref(),
            Some("@progress\n@put \"C:/Users/r/shot.png\" \"./\"\n")
        );
        // Paste path for renamed single file does not append the original filename.
        assert_eq!(remote_paste_target("/var/tmp/box.png", "shot.png"), "/var/tmp/box.png");
        assert_eq!(remote_paste_target("work/box.png", "shot.png"), "~/work/box.png");
        assert_eq!(remote_paste_target("my dir/box.png", "shot.png"), "~/'my dir/box.png'");
        assert_eq!(remote_paste_target("/var/tmp/", "shot.png"), "/var/tmp/shot.png");
        assert_eq!(remote_paste_target(".", "shot.png"), "~/shot.png");
    }
}
