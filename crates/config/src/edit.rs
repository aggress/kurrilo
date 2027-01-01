//! Changes the settings window makes to a config file: one key's lines set or removed, everything else (comments,
//! order, other keys, line endings) kept as it was. Lines a file includes aren't followed.

use std::io;
use std::path::Path;

use crate::{Config, Line};

/// A `key = value` line's key, if `line` is one.
fn key_of(line: &str) -> Option<&str> {
    let line = line.trim();
    (!line.is_empty() && !line.starts_with('#')).then(|| line.split_once('=').map_or(line, |(k, _)| k).trim())
}

/// The values of `key`'s lines in `text`, in order, quotes taken off as when reading.
pub fn values(text: &str, key: &str) -> Vec<String> {
    crate::parse(Path::new(""), text)
        .into_iter()
        .filter(|l| l.key == key)
        .map(|l| l.value)
        .collect()
}

/// The value `text` sets for `key`: its last line's, as later lines win.
pub fn get(text: &str, key: &str) -> Option<String> {
    values(text, key).pop()
}

/// `text` with the lines `drop` picks replaced by `new`, where the first of them was, else at the end.
fn replace(text: &str, drop: impl Fn(&str) -> bool, new: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut placed = false;
    for line in text.lines() {
        if !drop(line) {
            out.push(line.into());
        } else if !placed {
            out.extend_from_slice(new);
            placed = true;
        }
    }
    if !placed {
        out.extend_from_slice(new);
    }
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    out.iter().map(|l| format!("{l}{end}")).collect()
}

/// Strips control characters (including `\r`, `\n`, `\0`) so a written value can never inject a new config line.
fn single_line(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// `text` with `key` set to `value` on one line, where its first line was; `None` removes its lines.
pub fn set(text: &str, key: &str, value: Option<&str>) -> String {
    let key = single_line(key);
    let new: Vec<String> = value
        .map(|v| format!("{key} = {}", single_line(v)))
        .into_iter()
        .collect();
    replace(text, |line| key_of(line) == Some(key.as_str()), &new)
}

/// `text` with the first of `key`'s lines set to `value`, the rest kept: for a list such as `font-family`'s.
pub fn set_first(text: &str, key: &str, value: &str) -> String {
    let key = single_line(key);
    let value = single_line(value);
    let first = std::cell::Cell::new(true);
    replace(
        text,
        |line| key_of(line) == Some(key.as_str()) && first.replace(false),
        &[format!("{key} = {value}")],
    )
}

/// The bell features `text` names, each on or off, in order: what its `bell-features` lines change.
pub fn features(text: &str) -> Vec<(String, bool)> {
    let mut named: Vec<(String, bool)> = Vec::new();
    for word in values(text, "bell-features")
        .iter()
        .flat_map(|v| v.split(','))
        .map(str::trim)
    {
        let changed: Vec<(String, bool)> = match word.parse::<bool>() {
            Ok(all) => ["system", "attention", "title"].map(|n| (n.into(), all)).into(),
            Err(_) if word.is_empty() => Vec::new(),
            Err(_) => vec![
                word.strip_prefix("no-")
                    .map_or((word.into(), true), |n| (n.into(), false)),
            ],
        };
        for (name, on) in changed {
            named.retain(|(n, _)| *n != name);
            named.push((name, on));
        }
    }
    named
}

/// `text` with feature `name` turned on or off, or, with `None`, left to the lines before.
pub fn set_feature(text: &str, name: &str, on: Option<bool>) -> String {
    let mut named = features(text);
    named.retain(|(n, _)| n != name);
    named.extend(on.map(|on| (name.to_string(), on)));
    let words: Vec<String> = named
        .iter()
        .map(|(n, on)| if *on { n.clone() } else { format!("no-{n}") })
        .collect();
    set(
        text,
        "bell-features",
        (!words.is_empty()).then(|| words.join(",")).as_deref(),
    )
}

/// `text` with `action` on `trigger` alone: its `defaults` unbound, unless one is `trigger`. `None` removes what an
/// earlier call wrote, so the defaults come back. Triggers and the action are as the config writes them.
pub fn set_keybind(text: &str, action: &str, defaults: &[String], trigger: Option<&str>) -> String {
    let ours = |line: &str| {
        key_of(line) == Some("keybind")
            && line.split_once('=').is_some_and(|(_, v)| {
                let v = v.trim();
                v.ends_with(&format!("={action}")) || defaults.iter().any(|d| v == format!("{d}=unbind"))
            })
    };
    let mut new: Vec<String> = Vec::new();
    if let Some(trigger) = trigger {
        let trigger = single_line(trigger);
        let action = single_line(action);
        new.extend(
            defaults
                .iter()
                .filter(|d| *d != &trigger)
                .map(|d| format!("keybind = {}=unbind", single_line(d))),
        );
        new.push(format!("keybind = {trigger}={action}"));
    }
    replace(text, ours, &new)
}

/// Whether `key = value` would be taken, or what is wrong with it.
pub fn check(key: &str, value: &str) -> Result<(), String> {
    if key.chars().any(char::is_control) || value.chars().any(char::is_control) {
        return Err("control characters and line breaks aren't allowed in config values".into());
    }
    let mut warnings = Vec::new();
    let line = Line {
        at: String::new(),
        key: key.into(),
        value: value.into(),
    };
    Config::default().set(&line, &mut warnings);
    match warnings.pop() {
        None => Ok(()),
        Some(w) => Err(w
            .trim_start_matches([':', ' '])
            .trim_end_matches("; kept the previous value")
            .into()),
    }
}

/// Writes `text` to `file` whole or not at all: to a dot file beside it, which loading skips, then over it.
pub fn write(file: &Path, text: &str) -> io::Result<()> {
    let folder = file.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(folder)?;
    let name = file.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let mut temp = std::ffi::OsString::from(".");
    temp.push(name);
    temp.push(".new");
    let temp = folder.join(temp);
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_set_where_it_was_and_the_rest_is_kept() {
        let text = "# mine\nfont-size = 12\nbackground = #000\n\nfont-size = 14\n";
        assert_eq!(get(text, "font-size").as_deref(), Some("14"));
        assert_eq!(
            set(text, "font-size", Some("16")),
            "# mine\nfont-size = 16\nbackground = #000\n\n"
        );
        assert_eq!(set(text, "font-size", None), "# mine\nbackground = #000\n\n");
        assert_eq!(set("", "theme", Some("Campbell")), "theme = Campbell\n");
        let fonts = "font-family = A\nfont-family = B\n";
        assert_eq!(
            set_first(fonts, "font-family", "C"),
            "font-family = C\nfont-family = B\n"
        );
        assert_eq!(set_first("", "font-family", "C"), "font-family = C\n");
        // Comments that mention the key, and Windows line endings.
        assert_eq!(
            set("#font-size = 1\r\na = b\r\n", "font-size", Some("9")),
            "#font-size = 1\r\na = b\r\nfont-size = 9\r\n"
        );
    }

    #[test]
    fn features_are_named_one_by_one() {
        let text = "bell-features = true\nbell-features = no-system\n";
        assert_eq!(
            features(text),
            [
                ("attention".into(), true),
                ("title".into(), true),
                ("system".into(), false)
            ]
        );
        assert_eq!(
            set_feature(text, "title", Some(false)),
            "bell-features = attention,no-system,no-title\n"
        );
        assert_eq!(set_feature("bell-features = no-title\n", "title", None), "");
        assert_eq!(set_feature("", "system", Some(true)), "bell-features = system\n");
    }

    #[test]
    fn a_keybind_replaces_its_defaults_and_is_undone() {
        let defaults = ["ctrl+shift+t".to_string()];
        let text = set_keybind("keybind = ctrl+a=reload_config\n", "new_tab", &defaults, Some("ctrl+t"));
        assert_eq!(
            text,
            "keybind = ctrl+a=reload_config\nkeybind = ctrl+shift+t=unbind\nkeybind = ctrl+t=new_tab\n"
        );
        assert_eq!(
            set_keybind(&text, "new_tab", &defaults, Some("ctrl+n")),
            "keybind = ctrl+a=reload_config\nkeybind = ctrl+shift+t=unbind\nkeybind = ctrl+n=new_tab\n"
        );
        assert_eq!(
            set_keybind(&text, "new_tab", &defaults, None),
            "keybind = ctrl+a=reload_config\n"
        );
        assert_eq!(
            set_keybind("", "new_tab", &defaults, Some("ctrl+shift+t")),
            "keybind = ctrl+shift+t=new_tab\n"
        );
    }

    #[test]
    fn values_are_checked_as_the_config_reads_them() {
        assert_eq!(check("font-size", "14"), Ok(()));
        assert_eq!(
            check("font-size", "400"),
            Err("`font-size`: expected a size from 4 to 200".into())
        );
        assert!(check("background", "red").is_err());
        // Newlines and control chars cannot inject new config keys.
        assert!(check("command", "pwsh\ncontrol-api = true").is_err());
        assert_eq!(
            set("", "font-family", Some("Mono\ncommand = evil")),
            "font-family = Monocommand = evil\n"
        );
    }

    #[test]
    fn a_write_replaces_the_file_whole() {
        let folder = std::env::temp_dir().join(format!("kurrilo-edit-{}", std::process::id()));
        let file = folder.join("profiles").join("ssh build.box");
        write(&file, "name = a\n").unwrap();
        write(&file, "name = b\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "name = b\n");
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
