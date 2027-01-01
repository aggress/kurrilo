//! A selection dragged out of a pane: which file it names, if any. Its folder and link come from programs
//! kurrilo doesn't control, so this computer's files need the prompt's proof (only kurrilo's own shell integration
//! has the pane's secret), and every name is one Windows reads one way only.

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;

use kurrilo_vt::shown;

use crate::activity::local_folder;
use crate::copy::{Place, folder_ok, host_matches, place, same_host, size, ssh_for_drag};
use kurrilo_vt::decoded;

/// Suggest offering a `.zip` download when a dragged remote folder exceeds 50 MiB or 200 files.
pub const ZIP_SUGGEST_BYTES: u64 = 50 * 1024 * 1024;
pub const ZIP_SUGGEST_FILES: usize = 200;
/// Hard cap on regular files inside a single dragged remote folder.
pub const MAX_FOLDER_FILES: usize = 5_000;
/// Hard cap on total entries (files + directories) returned by remote `find` so `head` never silently truncates.
pub const MAX_FOLDER_ENTRIES: usize = 10_000;
/// Maximum payload bytes for a standard ZIP32 archive (~4 GiB minus header headroom).
pub const MAX_ZIP32_BYTES: u64 = u32::MAX as u64 - 1024 * 1024;
/// Maximum UTF-16 length for `<root>\<relative>` inside `FILEDESCRIPTORW::cFileName[260]`.
const MAX_REL_UTF16: usize = 240;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderEntry {
    /// Forward-slash relative path inside the dragged folder (e.g. `sub1/sub2/file.txt`).
    pub rel: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preflight {
    File {
        size: u64,
    },
    Folder {
        entries: Vec<FolderEntry>,
        total_bytes: u64,
        file_count: usize,
        suggest_zip: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A file on this computer, as Windows names it.
    Local(String),
    /// A file on another computer, fetched with sftp at the drop.
    Remote { host: String, path: String },
    /// A file named in a herdr pane on another computer: at the drop, herdr there says which pane holds `cells` of
    /// `screen` and its folder, then the file is fetched as `Remote`.
    Herdr {
        host: String,
        name: String,
        screen: Arc<Vec<Vec<String>>>,
        cells: [u32; 4],
    },
}

/// The prompt above the selected rows, as the pane's marks keep it.
pub struct Prompt<'a> {
    /// What the shell reported (OSC 7).
    pub report: &'a str,
    /// Its report came with the pane's secret.
    pub proven: bool,
    /// The command after it has finished, so the rows aren't a remote session's.
    pub finished: bool,
}

/// The shell kurrilo started in a pane, which reads a local path its own way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shell {
    /// Its own PowerShell.
    Windows,
    /// A WSL profile it made.
    Wsl { distro: String },
    /// A profile's `command`.
    Other,
}

/// The file or folder `selection` names under `prompt`, else `None`: the drag is text only.
pub fn source(selection: &str, prompt: &Prompt, shell: &Shell, names: &[&str]) -> Option<Source> {
    let trimmed = selection.trim();
    match place(prompt.report, names).ok()? {
        // A proven report names this computer; another host there is a share kurrilo won't fetch from.
        Place::Remote { .. } if prompt.proven => None,
        Place::Remote { host, folder } => {
            let path = remote_path(trimmed, &folder)?;
            Some(Source::Remote { host, path })
        }
        // A remote program can print any relative name while a local `ssh` runs, so one name, once it has finished.
        place => {
            let parts = parts(trimmed)?;
            if !(prompt.proven && prompt.finished && parts.len() == 1) {
                return None;
            }
            match place {
                Place::Windows => {
                    let Shell::Windows = shell else { return None };
                    let folder = names.iter().chain(&[""]).find_map(|n| local_folder(prompt.report, n))?;
                    Some(Source::Local(format!(
                        "{}\\{}",
                        folder.trim_end_matches('\\'),
                        parts[0]
                    )))
                }
                Place::Wsl => {
                    let Shell::Wsl { distro } = shell else { return None };
                    let rest = prompt.report.strip_prefix("file://")?;
                    let folder = String::from_utf8(decoded(&rest[rest.find('/')?..])).ok()?;
                    // Win32 drops a trailing `.` or space from each step, which would name another folder.
                    let steps = folder.split('/').all(|s| !s.ends_with(['.', ' ']));
                    (distro_ok(distro) && folder_ok(&folder) && steps).then(|| {
                        let folder = folder.trim_end_matches('/').replace('/', "\\");
                        Source::Local(format!(r"\\wsl.localhost\{distro}{folder}\{}", parts[0]))
                    })
                }
                Place::Remote { .. } => unreachable!(),
            }
        }
    }
}

/// The file or folder `selection` names in an alternate-screen remote multiplexer (such as herdr); falls back to a
/// proven local `ssh` command (`via`) on Windows / direct-SSH profiles when no remote OSC 7 was emitted. An absolute
/// POSIX path (`/var/tmp/foo`) bypasses the herdr pane lookup and returns [`Source::Remote`] directly.
pub fn herdr(
    selection: &str,
    prompt: &Prompt,
    via: Option<&str>,
    shell: &Shell,
    names: &[&str],
    screen: &Arc<Vec<Vec<String>>>,
    cells: [u32; 4],
) -> Option<Source> {
    let trimmed = selection.trim();
    let host = match place(prompt.report, names).ok() {
        // As in `source`: a proven report names this computer, and another host there is a share.
        Some(Place::Remote { host, .. }) if !prompt.proven => host,
        _ if matches!(shell, Shell::Windows | Shell::Other) => {
            via.and_then(|line| ssh_for_drag(line, names))?.display()
        }
        _ => return None,
    };
    if trimmed.starts_with('/') {
        let path = remote_path(trimmed, "/")?;
        return Some(Source::Remote { host, path });
    }
    let segs = parts(trimmed)?;
    if segs.iter().any(|s| s.eq_ignore_ascii_case(".ssh")) {
        return None;
    }
    let name = segs.join("/");
    Some(Source::Herdr {
        host,
        name,
        screen: screen.clone(),
        cells,
    })
}

/// The file an OSC 8 `file://` link names, when the selection is exactly its last part: another computer's only, as
/// a link carries no proof.
pub fn linked(selection: &str, uri: &str, names: &[&str]) -> Option<Source> {
    let rest = uri.strip_prefix("file://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    let path = String::from_utf8(decoded(path)).ok()?;
    let (folder, last) = path.rsplit_once('/')?;
    if last != selection.trim() || !name_ok(last) {
        return None;
    }
    match place(&format!("file://{host}{folder}/"), names).ok()? {
        Place::Remote { host, .. } if folder_ok(&path) => Some(Source::Remote { host, path }),
        _ => None,
    }
}

/// Enriches a remote drag [`Source`] with the SSH user (and on Windows/direct-SSH profiles, the matching host) from a
/// proven local `ssh` command line. Never touches [`Source::Local`] and never cross-applies a user to a
/// different host.
pub fn with_ssh(source: Source, ssh_line: &str, shell: &Shell, names: &[&str]) -> Source {
    let Some(target) = ssh_for_drag(ssh_line, names) else {
        return source;
    };
    let resolve = |host: &str| match shell {
        Shell::Windows | Shell::Other if host_matches(&target.host, host) => Some(target.display()),
        Shell::Wsl { .. } => target
            .user
            .as_deref()
            .filter(|_| same_host(&target.host, host))
            .map(|u| format!("{u}@{host}")),
        _ => None,
    };
    match source {
        Source::Remote { host, path } => Source::Remote {
            host: resolve(&host).unwrap_or(host),
            path,
        },
        Source::Herdr {
            host,
            name,
            screen,
            cells,
        } => Source::Herdr {
            host: resolve(&host).unwrap_or(host),
            name,
            screen,
            cells,
        },
        local @ Source::Local(_) => local,
    }
}

/// Resolves a relative or absolute POSIX selection on a remote host, refusing `/` and `.ssh`.
fn remote_path(selection: &str, folder: &str) -> Option<String> {
    let (abs, body) = match selection.strip_prefix('/') {
        Some(rest) if !rest.is_empty() => (true, rest),
        Some(_) => return None,
        None => (false, selection),
    };
    let segs = parts(body)?;
    if segs.iter().any(|s| s.eq_ignore_ascii_case(".ssh")) {
        return None;
    }
    let path = if abs {
        format!("/{}", segs.join("/"))
    } else {
        format!("{}/{}", folder.trim_end_matches('/'), segs.join("/"))
    };
    if path.split('/').any(|s| s.eq_ignore_ascii_case(".ssh")) {
        return None;
    }
    folder_ok(&path).then_some(path)
}

/// Returns true if any `/`-separated segment of `path` is `.ssh` (ASCII case-insensitive).
pub fn has_ssh_segment(path: &str) -> bool {
    path.split('/').any(|s| s.eq_ignore_ascii_case(".ssh"))
}

/// POSIX single-quoted shell argument (`'` escaped as `'\''`).
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// POSIX `sh -c` command that inspects `path` on a remote host without following symlinks.
/// Passes `path` and `nonce` as positional arguments (`$1`, `$2`) — never interpolated into the script body —
/// and prints a framed `KDRAG:<nonce>:BEGIN` ... `KDRAG:<nonce>:END` report.
pub fn preflight_command(path: &str, nonce: &str) -> String {
    let limit = MAX_FOLDER_ENTRIES + 1;
    let script = format!(
        "p=$1; n=$2; printf 'KDRAG:%s:BEGIN\\n' \"$n\"; \
         if [ -L \"$p\" ]; then printf 'ERR:symlink\\n'; \
         elif [ -f \"$p\" ]; then s=$(wc -c < \"$p\" 2>/dev/null | tr -d ' \\t'); printf 'FILE:%s\\n' \"$s\"; \
         elif [ -d \"$p\" ]; then \
           if cd -- \"$p\" 2>/dev/null; then \
             printf 'DIR\\n'; \
             find . -mindepth 1 \\( -type d -o -type f \\) ! -type l 2>/dev/null | head -n {limit} | \
             while IFS= read -r rel; do \
               [ -L \"$rel\" ] && continue; \
               if [ -d \"$rel\" ]; then printf 'D\\t0\\t%s\\n' \"$rel\"; \
               elif [ -f \"$rel\" ]; then s=$(stat -c %s \"$rel\" 2>/dev/null || wc -c < \"$rel\" 2>/dev/null | tr -d ' \\t'); printf 'F\\t%s\\t%s\\n' \"$s\" \"$rel\"; fi; \
             done; \
           else printf 'ERR:unreadable\\n'; fi; \
         else printf 'ERR:missing\\n'; fi; \
         printf 'KDRAG:%s:END\\n' \"$n\""
    );
    format!("sh -c {} _ {} {}", sh_quote(&script), sh_quote(path), sh_quote(nonce))
}

/// Parses the framed output of [`preflight_command`], validating every nested path and enforcing size/file caps.
pub fn parse_preflight(output: &str, nonce: &str, root_name: &str, max_bytes: u64) -> Result<Preflight, String> {
    if !name_ok(root_name) || root_name.eq_ignore_ascii_case(".ssh") {
        return Err("That folder name isn't safe to copy".into());
    }
    let begin = format!("KDRAG:{nonce}:BEGIN");
    let end = format!("KDRAG:{nonce}:END");
    let mut lines = output.lines().map(|l| l.trim_end_matches('\r'));
    lines
        .by_ref()
        .find(|&l| l == begin)
        .ok_or_else(|| "Couldn't inspect the remote path".to_string())?;
    let mut body = Vec::new();
    let mut closed = false;
    for l in lines {
        if l == end {
            closed = true;
            break;
        }
        body.push(l);
    }
    if !closed || body.is_empty() {
        return Err("Remote inspection was incomplete".into());
    }
    let first = body[0];
    if let Some(err) = first.strip_prefix("ERR:") {
        return Err(match err {
            "symlink" => "Symbolic links can't be dragged out".into(),
            "unreadable" => "Permission denied reading that remote folder".into(),
            _ => "That remote file or folder doesn't exist".into(),
        });
    }
    if let Some(sz) = first.strip_prefix("FILE:") {
        let file_size = sz
            .trim()
            .parse::<u64>()
            .map_err(|_| "Couldn't read the remote file's size".to_string())?;
        if file_size > max_bytes {
            return Err(format!(
                "File is {} (limit is {} in Settings)",
                size(file_size),
                size(max_bytes)
            ));
        }
        return Ok(Preflight::File { size: file_size });
    }
    if first != "DIR" {
        return Err("Couldn't inspect the remote path".into());
    }

    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    let root_u16 = root_name.encode_utf16().count();
    for line in &body[1..] {
        if line.is_empty() {
            continue;
        }
        if entries.len() >= MAX_FOLDER_ENTRIES {
            return Err(format!("Folder has more than {MAX_FOLDER_ENTRIES} entries"));
        }
        let mut cols = line.splitn(3, '\t');
        let kind = cols.next().unwrap_or("");
        let sz_str = cols.next().unwrap_or("");
        let raw_rel = cols.next().unwrap_or("");
        let is_dir = match kind {
            "D" => true,
            "F" => false,
            _ => return Err("Unexpected entry in remote folder".into()),
        };
        let rel = raw_rel.strip_prefix("./").unwrap_or(raw_rel);
        let Some(segs) = parts(rel) else {
            return Err(format!("Folder contains an unsafe name: {rel}"));
        };
        if segs.iter().any(|s| !name_ok(s) || s.eq_ignore_ascii_case(".ssh")) {
            return Err(format!("Folder contains an unsafe name: {rel}"));
        }
        let clean_rel = segs.join("/");
        if root_u16 + 1 + clean_rel.encode_utf16().count() > MAX_REL_UTF16 {
            return Err(format!("Path inside folder is too long for Windows: {clean_rel}"));
        }
        let entry_size = if is_dir {
            0
        } else {
            file_count += 1;
            if file_count > MAX_FOLDER_FILES {
                return Err(format!("Folder has more than {MAX_FOLDER_FILES} files"));
            }
            let s = sz_str
                .trim()
                .parse::<u64>()
                .map_err(|_| "Invalid file size in remote folder")?;
            total_bytes = total_bytes.saturating_add(s);
            if total_bytes > max_bytes {
                return Err(format!(
                    "Folder is larger than {} (limit is {} in Settings)",
                    size(max_bytes),
                    size(max_bytes)
                ));
            }
            s
        };
        entries.push(FolderEntry {
            rel: clean_rel,
            is_dir,
            size: entry_size,
        });
    }
    // Sort so parent directories always precede their children.
    entries.sort_by(|a, b| {
        let da = a.rel.matches('/').count();
        let db = b.rel.matches('/').count();
        da.cmp(&db)
            .then_with(|| b.is_dir.cmp(&a.is_dir))
            .then_with(|| a.rel.cmp(&b.rel))
    });
    let suggest_zip = total_bytes > ZIP_SUGGEST_BYTES || file_count > ZIP_SUGGEST_FILES;
    Ok(Preflight::Folder {
        entries,
        total_bytes,
        file_count,
        suggest_zip,
    })
}

/// Incremental IEEE 802.3 CRC-32 update for streaming ZIP entries (no external crate needed).
fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// Packs `entries` already fetched under `root_dir` into a standard uncompressed `.zip` archive at `zip_path`,
/// streaming in 64 KiB chunks so large files never buffer whole in RAM. Returns the archive's byte length.
pub fn write_zip_from_dir(
    root_name: &str,
    entries: &[FolderEntry],
    root_dir: &Path,
    zip_path: &Path,
    max_bytes: u64,
) -> io::Result<u64> {
    let mut out = io::BufWriter::new(std::fs::File::create(zip_path)?);
    let mut central = Vec::new();
    let mut offset = 0u64;
    let mut count = 0u16;
    let mut total_payload = 0u64;
    let mut chunk = vec![0u8; 64 << 10];

    for entry in entries {
        if entry.is_dir {
            continue;
        }
        let local_path = root_dir.join(entry.rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        // Pass 1: compute CRC-32 and exact length in 64 KiB chunks.
        let mut f = std::fs::File::open(&local_path)?;
        let mut crc_state = 0xFFFF_FFFFu32;
        let mut file_len = 0u64;
        loop {
            let n = f.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            crc_state = crc32_update(crc_state, &chunk[..n]);
            file_len = file_len.saturating_add(n as u64);
            if total_payload.saturating_add(file_len) > max_bytes
                || total_payload.saturating_add(file_len) > MAX_ZIP32_BYTES
            {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "archive exceeds size limit"));
            }
        }
        let crc = !crc_state;
        total_payload = total_payload.saturating_add(file_len);
        let zip_name = format!("{root_name}/{}", entry.rel);
        let name_bytes = zip_name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "zip entry name too long"))?;
        let data_len = u32::try_from(file_len)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "file exceeds 4 GiB zip limit"))?;
        let local_offset = u32::try_from(offset)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "archive exceeds 4 GiB zip limit"))?;

        // Local file header (30 bytes + name)
        out.write_all(&0x0403_4B50u32.to_le_bytes())?;
        out.write_all(&20u16.to_le_bytes())?;
        out.write_all(&0x0800u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&crc.to_le_bytes())?;
        out.write_all(&data_len.to_le_bytes())?;
        out.write_all(&data_len.to_le_bytes())?;
        out.write_all(&name_len.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(name_bytes)?;

        // Pass 2: stream exact `file_len` bytes to the ZIP file.
        let mut f = std::fs::File::open(&local_path)?;
        let mut remaining = file_len;
        while remaining > 0 {
            let want = (remaining as usize).min(chunk.len());
            let n = f.read(&mut chunk[..want])?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "file truncated while zipping",
                ));
            }
            out.write_all(&chunk[..n])?;
            remaining -= n as u64;
        }
        offset += 30 + u64::from(name_len) + u64::from(data_len);

        // Central directory header (46 bytes + name)
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        central.extend_from_slice(&0u16.to_le_bytes()); // store
        central.extend_from_slice(&0u16.to_le_bytes()); // time
        central.extend_from_slice(&0u16.to_le_bytes()); // date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&data_len.to_le_bytes());
        central.extend_from_slice(&data_len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);

        count = count
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "too many zip entries"))?;
    }

    let cd_offset = u32::try_from(offset)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "archive exceeds 4 GiB zip limit"))?;
    let cd_size = u32::try_from(central.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "central directory too large"))?;
    out.write_all(&central)?;
    // End of central directory record (22 bytes)
    out.write_all(&0x0605_4B50u32.to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&cd_size.to_le_bytes())?;
    out.write_all(&cd_offset.to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?;
    out.flush()?;
    Ok(offset + u64::from(cd_size) + 22)
}

/// `a/b/c` as its steps: one row, no `.`, `..` or empty step, nothing hidden or that Windows or sftp would read
/// another way, and a last step Windows writes as itself.
fn parts(selection: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = selection.split('/').collect();
    let plain = selection.chars().all(|c| c == ' ' || (!c.is_whitespace() && shown(c)));
    let steps = parts.iter().all(|p| !p.is_empty() && *p != "." && *p != "..");
    (plain && steps && !selection.contains(['\\', '"', ':']) && name_ok(parts.last()?)).then_some(parts)
}

/// A file name Windows writes as itself in the folder it is dropped on: not too long, no character it forbids, not
/// ending in a dot or space, not a device, and not an 8.3 short name that could stand for another file there.
pub fn name_ok(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let device = {
        let base = name
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end_matches(' ')
            .to_uppercase();
        let numbered = |prefix: &str| {
            base.strip_prefix(prefix).is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        };
        matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || numbered("COM")
            || numbered("LPT")
    };
    !name.is_empty()
        && name.encode_utf16().count() <= 255
        && !name.chars().any(|c| c < ' ' || "<>:\"/\\|?*".contains(c))
        && !name.ends_with(['.', ' '])
        && !chars.windows(2).any(|w| w[0] == '~' && w[1].is_ascii_digit())
        && !device
}

/// A distro name as `wsl -l` gives it.
fn distro_ok(distro: &str) -> bool {
    !distro.is_empty() && distro.len() <= 64 && distro.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: &[&str] = &["workstation"];
    const DONE: Prompt = Prompt {
        report: "file://workstation/C:/Users/r/notes",
        proven: true,
        finished: true,
    };

    #[test]
    fn this_computer_needs_the_proof_a_finished_command_and_one_name() {
        let local = |p: &Prompt, sel| source(sel, p, &Shell::Windows, NAMES);
        assert_eq!(
            local(&DONE, " todo.md "),
            Some(Source::Local(r"C:\Users\r\notes\todo.md".into()))
        );
        assert_eq!(local(&Prompt { proven: false, ..DONE }, "todo.md"), None);
        assert_eq!(
            local(
                &Prompt {
                    finished: false,
                    ..DONE
                },
                "todo.md"
            ),
            None
        );
        assert_eq!(local(&DONE, ".ssh/id_ed25519"), None);
        assert_eq!(
            local(
                &Prompt {
                    report: "file:///C:/Users/r",
                    ..DONE
                },
                "a.txt"
            ),
            Some(Source::Local(r"C:\Users\r\a.txt".into()))
        );
        // A proven report naming a share is text only.
        assert_eq!(
            local(
                &Prompt {
                    report: "file://nas/share",
                    ..DONE
                },
                "a.txt"
            ),
            None
        );
        // A drive path in a WSL profile, and a POSIX one in a Windows profile, are text only.
        assert_eq!(
            source(
                "todo.md",
                &DONE,
                &Shell::Wsl {
                    distro: "Ubuntu".into()
                },
                NAMES
            ),
            None
        );
        let wsl = Prompt {
            report: "file://workstation/home/r/src",
            ..DONE
        };
        assert_eq!(source("x.rs", &wsl, &Shell::Windows, NAMES), None);
        assert_eq!(
            source(
                "x.rs",
                &wsl,
                &Shell::Wsl {
                    distro: "Ubuntu-24.04".into()
                },
                NAMES
            ),
            Some(Source::Local(r"\\wsl.localhost\Ubuntu-24.04\home\r\src\x.rs".into()))
        );
        assert_eq!(source("x.rs", &wsl, &Shell::Wsl { distro: "a b".into() }, NAMES), None);
        assert_eq!(source("x.rs", &wsl, &Shell::Other, NAMES), None);
        let dotted = Prompt {
            report: "file://workstation/home/r/foo.",
            ..DONE
        };
        assert_eq!(
            source(
                "x.rs",
                &dotted,
                &Shell::Wsl {
                    distro: "Ubuntu".into()
                },
                NAMES
            ),
            None
        );
    }

    #[test]
    fn another_computer_by_any_relative_name_under_its_folder() {
        let remote = Prompt {
            report: "file://server/home/r/reports",
            proven: false,
            finished: false,
        };
        assert_eq!(
            source("q3/summary oct.pdf", &remote, &Shell::Other, NAMES),
            Some(Source::Remote {
                host: "server".into(),
                path: "/home/r/reports/q3/summary oct.pdf".into()
            })
        );
        for bad in [
            "../x",
            "a//b",
            "./x",
            "a\\b",
            "a\"b",
            "x:y",
            "two\nrows",
            "x\u{202E}fdp.exe",
            "",
            "a/",
        ] {
            assert_eq!(source(bad, &remote, &Shell::Other, NAMES), None, "{bad:?}");
        }
        assert_eq!(
            source(
                "x",
                &Prompt {
                    report: "file://127.0.0.1/h",
                    ..remote
                },
                &Shell::Other,
                NAMES
            ),
            None
        );
        assert_eq!(
            source("x", &Prompt { report: "", ..remote }, &Shell::Other, NAMES),
            None
        );
    }

    #[test]
    fn herdr_only_on_another_computer() {
        let screen = Arc::new(vec![]);
        let at = |report, proven, via, shell: &Shell, sel| {
            let prompt = Prompt {
                report,
                proven,
                finished: false,
            };
            herdr(sel, &prompt, via, shell, NAMES, &screen, [0; 4])
        };
        assert_eq!(
            at("file://box/home/r", false, None, &Shell::Windows, " logs/a.txt "),
            Some(Source::Herdr {
                host: "box".into(),
                name: "logs/a.txt".into(),
                screen: screen.clone(),
                cells: [0; 4]
            })
        );
        assert_eq!(at("file://box/home/r", true, None, &Shell::Windows, "a.txt"), None);
        assert_eq!(
            at("file://workstation/C:/Users/r", false, None, &Shell::Windows, "a.txt"),
            None
        );
        assert_eq!(at("file://box/home/r", false, None, &Shell::Windows, "../a.txt"), None);
        // Direct `ssh -t` or profile command with no remote OSC 7 falls back to proven `via` on Windows/Other,
        // never on WSL or non-SSH commands.
        assert_eq!(
            at("", false, Some("ssh -t alice@server herdr"), &Shell::Other, "a.txt"),
            Some(Source::Herdr {
                host: "alice@server".into(),
                name: "a.txt".into(),
                screen: screen.clone(),
                cells: [0; 4]
            })
        );
        assert_eq!(
            at(
                "file:///C:/Users/r",
                true,
                Some("ssh alice@server"),
                &Shell::Windows,
                "a.txt"
            ),
            Some(Source::Herdr {
                host: "alice@server".into(),
                name: "a.txt".into(),
                screen: screen.clone(),
                cells: [0; 4]
            })
        );
        assert_eq!(
            at(
                "file://localhost/home/r",
                false,
                Some("ssh alice@server"),
                &Shell::Wsl {
                    distro: "Ubuntu".into()
                },
                "a.txt"
            ),
            None
        );
        assert_eq!(
            at("file:///C:/Users/r", true, Some("vim a.txt"), &Shell::Windows, "a.txt"),
            None
        );
    }

    #[test]
    fn a_link_only_for_another_computer_and_only_for_its_own_name() {
        let server = Source::Remote {
            host: "server".into(),
            path: "/home/r/a b.md".into(),
        };
        assert_eq!(linked("a b.md", "file://server/home/r/a%20b.md", NAMES), Some(server));
        assert_eq!(linked("notes.md", "file://server/home/r/.ssh/id_rsa", NAMES), None);
        for local in [
            "file:///C:/Users/r/.ssh/id_ed25519",
            "file://workstation/C:/x/id",
            "file://localhost/home/r/id",
        ] {
            assert_eq!(linked(local.rsplit('/').next().unwrap(), local, NAMES), None, "{local}");
        }
    }

    #[test]
    fn names_windows_writes_as_themselves() {
        for good in ["notes.md", "a b.txt", "日本.txt", ".bashrc", "CONFIG", "x~a.txt"] {
            assert!(name_ok(good), "{good}");
        }
        let long = "a".repeat(256);
        for bad in [
            "NUL.txt",
            "con.d",
            "con .md",
            "Com1",
            "lpt²",
            "CONOUT$",
            "REPORT~1.PDF",
            "a.",
            "a ",
            "a?b",
            "a|b",
            &long,
            "",
        ] {
            assert!(!name_ok(bad), "{bad}");
        }
        assert!(name_ok(&"é".repeat(255)) && !name_ok(&"😀".repeat(128)));
    }

    #[test]
    fn with_ssh_enriches_matching_remote_sources_without_cross_host_escalation() {
        let remote = |host: &str| Source::Remote {
            host: host.into(),
            path: "/home/r/notes.md".into(),
        };
        let herdr_src = |host: &str| Source::Herdr {
            host: host.into(),
            name: "notes.md".into(),
            screen: Arc::new(vec![]),
            cells: [0; 4],
        };
        let wsl = Shell::Wsl {
            distro: "Ubuntu".into(),
        };
        // Windows PowerShell & direct-SSH profiles enrich exact and short-vs-FQDN matches with the user's own target.
        assert_eq!(
            with_ssh(remote("server"), "ssh alice@server", &Shell::Windows, NAMES),
            remote("alice@server")
        );
        assert_eq!(
            with_ssh(
                herdr_src("server"),
                "ssh -t -l alice server.home.arpa bash -l",
                &Shell::Other,
                NAMES
            ),
            herdr_src("alice@server.home.arpa")
        );
        assert_eq!(
            with_ssh(remote("server.home.arpa"), "ssh server", &Shell::Windows, NAMES),
            remote("server")
        );
        // Second hop / different domain never gets the user applied.
        assert_eq!(
            with_ssh(remote("remote"), "ssh alice@server", &Shell::Windows, NAMES),
            remote("remote")
        );
        assert_eq!(
            with_ssh(
                remote("server.corp.example"),
                "ssh alice@server.home.arpa",
                &Shell::Windows,
                NAMES
            ),
            remote("server.corp.example")
        );
        // WSL requires exact host match and explicit user@ (no short-vs-FQDN cross-host escalation!).
        assert_eq!(
            with_ssh(remote("server"), "ssh alice@server", &wsl, NAMES),
            remote("alice@server")
        );
        assert_eq!(
            with_ssh(remote("db"), "ssh root@db.staging.example", &wsl, NAMES),
            remote("db")
        );
        assert_eq!(
            with_ssh(remote("server.other.example"), "ssh admin@server", &wsl, NAMES),
            remote("server.other.example")
        );
        assert_eq!(
            with_ssh(remote("server.home.arpa"), "ssh server", &wsl, NAMES),
            remote("server.home.arpa")
        );
        // Local source and refused ssh options are left untouched.
        assert_eq!(
            with_ssh(
                Source::Local(r"C:\a.txt".into()),
                "ssh alice@server",
                &Shell::Windows,
                NAMES
            ),
            Source::Local(r"C:\a.txt".into())
        );
        assert_eq!(
            with_ssh(remote("server"), "ssh -p 2222 alice@server", &Shell::Windows, NAMES),
            remote("server")
        );
    }

    #[test]
    fn absolute_remote_paths_work_in_ssh_and_herdr_while_refusing_root_and_ssh_dir() {
        let remote = Prompt {
            report: "file://server/home/alice",
            proven: false,
            finished: false,
        };
        assert_eq!(
            source("/var/tmp/kurrilo-media", &remote, &Shell::Other, NAMES),
            Some(Source::Remote {
                host: "server".into(),
                path: "/var/tmp/kurrilo-media".into(),
            })
        );
        // Absolute path in herdr resolves straight to Source::Remote without a pane lookup.
        let screen = Arc::new(vec![]);
        assert_eq!(
            herdr(
                "/var/tmp/kurrilo-media",
                &remote,
                None,
                &Shell::Windows,
                NAMES,
                &screen,
                [0; 4]
            ),
            Some(Source::Remote {
                host: "server".into(),
                path: "/var/tmp/kurrilo-media".into(),
            })
        );
        // Root `/`, `.ssh`, and traversal are always refused.
        for bad in [
            "/",
            "/.ssh",
            "/home/alice/.ssh",
            "/home/alice/.ssh/id_ed25519",
            "/var/../etc",
        ] {
            assert_eq!(source(bad, &remote, &Shell::Other, NAMES), None, "{bad}");
        }
        // Relative `.ssh` inside herdr is also refused.
        assert_eq!(
            herdr(
                ".ssh/id_ed25519",
                &remote,
                None,
                &Shell::Windows,
                NAMES,
                &screen,
                [0; 4]
            ),
            None
        );
        assert!(has_ssh_segment("/home/alice/.ssh/id_ed25519"));
        assert!(!has_ssh_segment("/home/alice/project/file.txt"));
    }

    #[cfg(unix)]
    #[test]
    fn preflight_command_runs_on_real_nested_folders_skips_symlinks_and_prevents_injection() {
        use std::os::unix::fs::symlink;
        use std::process::Command;

        let base = std::env::temp_dir().join(format!("kurrilo-preflight-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("my bundle");
        let deep = root.join("level 1").join("level2").join("level3");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(root.join("top.txt"), b"top-data").unwrap();
        std::fs::write(deep.join("deep.txt"), b"nested-three-levels").unwrap();
        // Symlink inside the folder must be silently skipped by find/loop.
        symlink("/etc/passwd", root.join("sneaky-link")).unwrap();

        let nonce = "abcdef0123456789";
        let cmd = preflight_command(&root.to_string_lossy(), nonce);
        let out = Command::new("sh").args(["-c", &cmd]).output().unwrap();
        assert!(out.status.success());
        let stdout = String::from_utf8(out.stdout).unwrap();
        let Preflight::Folder {
            entries,
            total_bytes,
            file_count,
            suggest_zip,
        } = parse_preflight(&stdout, nonce, "my bundle", 1024 * 1024).unwrap()
        else {
            panic!("expected Folder, got: {stdout}");
        };
        assert_eq!((file_count, total_bytes, suggest_zip), (2, 8 + 19, false));
        assert!(entries.iter().all(|e| !e.rel.contains("sneaky-link")));
        assert!(
            entries
                .iter()
                .any(|e| e.rel == "level 1/level2/level3/deep.txt" && !e.is_dir)
        );

        // Shell metacharacters in path must never execute.
        let pwn = base.join("pwned");
        let evil_path = format!("{}/$(touch {})", base.display(), pwn.display());
        let evil_cmd = preflight_command(&evil_path, nonce);
        let _ = Command::new("sh").args(["-c", &evil_cmd]).output().unwrap();
        assert!(!pwn.exists(), "command injection occurred!");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn preflight_parses_multi_level_nested_folders_and_enforces_limits() {
        const N: &str = "0123456789abcdef";
        let out = format!(
            "Welcome banner\n\
             KDRAG:{N}:BEGIN\n\
             DIR\n\
             F\t120\t./level1/level2/level3/deep.txt\n\
             D\t0\t./level1/level2/level3\n\
             D\t0\t./level1\n\
             D\t0\t./level1/level2\n\
             F\t40\t./top.txt\n\
             KDRAG:{N}:END\n"
        );
        let Preflight::Folder {
            entries,
            total_bytes,
            file_count,
            suggest_zip,
        } = parse_preflight(&out, N, "bundle", 1024 * 1024).unwrap()
        else {
            panic!("expected Folder");
        };
        assert_eq!((total_bytes, file_count, suggest_zip), (160, 2, false));
        // Parent directories must be ordered before their children.
        let order: Vec<&str> = entries.iter().map(|e| e.rel.as_str()).collect();
        assert_eq!(
            order,
            vec![
                "level1",
                "top.txt",
                "level1/level2",
                "level1/level2/level3",
                "level1/level2/level3/deep.txt",
            ]
        );

        // Size limit exceeded -> error.
        assert!(parse_preflight(&out, N, "bundle", 100).is_err());

        // Soft zip suggestion triggers over 50 MiB.
        let big = format!(
            "KDRAG:{N}:BEGIN\nDIR\nF\t{}\t./big.bin\nKDRAG:{N}:END\n",
            ZIP_SUGGEST_BYTES + 1
        );
        let Preflight::Folder { suggest_zip, .. } = parse_preflight(&big, N, "bundle", 2 * ZIP_SUGGEST_BYTES).unwrap()
        else {
            panic!("expected Folder");
        };
        assert!(suggest_zip);

        // Symlink, traversal, reserved Windows device name, and `.ssh` inside nested folder are rejected.
        let sym = format!("KDRAG:{N}:BEGIN\nERR:symlink\nKDRAG:{N}:END\n");
        assert!(parse_preflight(&sym, N, "link", 1024).is_err());
        for bad_rel in ["./../escape", "./a/CON.txt", "./a/.ssh/key", "./a/b/NUL"] {
            let bad = format!("KDRAG:{N}:BEGIN\nDIR\nF\t10\t{bad_rel}\nKDRAG:{N}:END\n");
            assert!(parse_preflight(&bad, N, "bundle", 1024).is_err(), "{bad_rel}");
        }

        // Single regular file preflight.
        let file = format!("KDRAG:{N}:BEGIN\nFILE:2048\nKDRAG:{N}:END\n");
        assert_eq!(
            parse_preflight(&file, N, "note.txt", 4096),
            Ok(Preflight::File { size: 2048 })
        );
        assert!(parse_preflight(&file, N, "note.txt", 1024).is_err());
    }

    #[test]
    fn write_zip_from_dir_packs_multi_level_nested_folder() {
        let base = std::env::temp_dir().join(format!("kurrilo-zip-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("bundle");
        let deep = root.join("level1").join("level2").join("level3");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(root.join("top.txt"), b"hello top").unwrap();
        std::fs::write(deep.join("deep.txt"), b"hello deep nested").unwrap();

        let entries = vec![
            FolderEntry {
                rel: "level1".into(),
                is_dir: true,
                size: 0,
            },
            FolderEntry {
                rel: "top.txt".into(),
                is_dir: false,
                size: 9,
            },
            FolderEntry {
                rel: "level1/level2/level3/deep.txt".into(),
                is_dir: false,
                size: 17,
            },
        ];
        let zip_path = base.join("bundle.zip");
        let written = write_zip_from_dir("bundle", &entries, &root, &zip_path, 1024 * 1024).unwrap();
        let bytes = std::fs::read(&zip_path).unwrap();
        assert_eq!(written as usize, bytes.len());
        // Verify ZIP local file header magic, EOCD magic, and nested entry names.
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        assert_eq!(&bytes[bytes.len() - 22..bytes.len() - 18], b"PK\x05\x06");
        let hay = String::from_utf8_lossy(&bytes);
        assert!(hay.contains("bundle/top.txt"));
        assert!(hay.contains("bundle/level1/level2/level3/deep.txt"));
        assert!(hay.contains("hello deep nested"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
