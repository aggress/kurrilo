//! The helper's requests and key names, kept free of Win32 so they are tested on any host.

use serde::Deserialize;
use serde_json::{Value, json};

/// One request line: `{"id": 7, "op": "keys", "keys": ["ctrl+v"]}`.
#[derive(Debug, Deserialize, PartialEq)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub op: Op,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    /// Answers at once; the driver sends it after loading a saved state.
    Ping,
    /// Empties `C:\run\in` and `C:\run\out`, then copies the drive labelled `IN` into `C:\run\in`.
    Put,
    /// Starts `exe`, a plain `.exe` name in `C:\run\in` (`kurrilo.exe` if none), with these arguments, at the
    /// helper's high integrity or, with `integrity: "medium"`, at medium; its stdout and stderr go to
    /// `C:\run\out\<pid>.out` and `.err`.
    Run {
        exe: Option<String>,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        integrity: Integrity,
    },
    /// The exit code of a process `run` started, waiting up to `timeout_ms`.
    Wait {
        pid: u32,
        #[serde(default)]
        timeout_ms: u64,
    },
    /// Types text as Unicode key events.
    Text {
        text: String,
    },
    /// Presses chords such as `ctrl+shift+v` or `f5`, in order.
    Keys {
        keys: Vec<String>,
    },
    /// Sets the client area of the last run's window, in physical pixels.
    Resize {
        width: i32,
        height: i32,
    },
    /// Moves the mouse to `at`, in the window's client pixels, then presses `button` `clicks` times there (0 only
    /// moves it), or with `to`, holds it down and drags to `to`.
    Mouse {
        at: [i32; 2],
        to: Option<[i32; 2]>,
        #[serde(default = "one")]
        clicks: u32,
        #[serde(default)]
        button: Button,
    },
    Maximise,
    Restore,
    /// Closes the last run's window as its X button does.
    Close,
    /// Brings the last run's window to the front and reports where it is, for the driver's screendump.
    Shot,
    Procs,
    /// Physical memory and commit charge, in MiB, to size the VM.
    Mem,
    /// The title and text of every open message box.
    Msgbox,
    /// Copies `C:\run\out` to the drive labelled `OUT`, then dismounts it.
    Get,
    /// Image build only: sets the display scaling, then signs out; autologon signs back in at the new scale.
    Scale {
        percent: u32,
    },
    /// Image build only, on the boot with a network: activates Windows and reports the licence.
    Activate,
    /// Image build only: shuts Windows down after answering.
    Shutdown,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

fn one() -> u32 {
    1
}

/// The `LogPixels` value for a scaling Windows offers.
pub fn log_pixels(percent: u32) -> Result<u32, String> {
    match percent {
        100 | 125 | 150 | 175 | 200 => Ok(percent * 96 / 100),
        _ => Err(format!("no {percent}% scaling")),
    }
}

/// An answer line: the result's fields plus `id` and `ok`, or `ok: false` and `error`.
pub fn answer(id: Option<u64>, result: Result<Value, String>) -> String {
    let mut out = match result {
        Ok(Value::Object(fields)) => Value::Object(fields),
        Ok(Value::Null) => json!({}),
        Ok(other) => json!({ "value": other }),
        Err(error) => json!({ "ok": false, "error": error }),
    };
    out["id"] = json!(id);
    if out.get("ok").is_none() {
        out["ok"] = json!(true);
    }
    out.to_string()
}

/// A key and the modifiers held while it is pressed, as virtual-key codes.
#[derive(Debug, PartialEq)]
pub struct Chord {
    pub modifiers: Vec<u16>,
    pub key: u16,
    /// Arrows and the editing block are extended keys; their scan codes differ from the keypad's.
    pub extended: bool,
}

/// Parses `ctrl+alt+shift+win+<key>`, case-insensitively.
pub fn chord(text: &str) -> Result<Chord, String> {
    let lower = text.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('+').collect();
    let key = parts
        .pop()
        .filter(|k| !k.is_empty())
        .ok_or(format!("empty key in {text:?}"))?;
    let modifiers = parts
        .into_iter()
        .map(|m| match m {
            "ctrl" => Ok(0x11),
            "alt" => Ok(0x12),
            "shift" => Ok(0x10),
            "win" => Ok(0x5B),
            _ => Err(format!("unknown modifier {m:?} in {text:?}")),
        })
        .collect::<Result<_, _>>()?;
    let (key, extended) = match key {
        // A modifier alone: letting go of Alt by itself is what starts Windows' menu mode.
        "ctrl" => (0x11, false),
        "alt" => (0x12, false),
        "shift" => (0x10, false),
        "enter" => (0x0D, false),
        "tab" => (0x09, false),
        "esc" => (0x1B, false),
        "backspace" => (0x08, false),
        "space" => (0x20, false),
        "pgup" => (0x21, true),
        "pgdn" => (0x22, true),
        "end" => (0x23, true),
        "home" => (0x24, true),
        "left" => (0x25, true),
        "up" => (0x26, true),
        "right" => (0x27, true),
        "down" => (0x28, true),
        "insert" => (0x2D, true),
        "delete" => (0x2E, true),
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => {
            (k.as_bytes()[0].to_ascii_uppercase() as u16, false)
        }
        k => match k.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
            Some(n @ 1..=24) => (0x6F + n, false),
            _ => return Err(format!("unknown key {k:?} in {text:?}")),
        },
    };
    Ok(Chord {
        modifiers,
        key,
        extended,
    })
}

#[derive(Debug, Default, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Integrity {
    #[default]
    High,
    Medium,
}

/// The program `run` starts: `exe`, if it is a plain name ending `.exe`, so nothing outside `C:\run\in` runs.
pub fn run_exe(exe: Option<&str>) -> Result<&str, String> {
    match exe.unwrap_or("kurrilo.exe") {
        name if plain_name(name) && name.len() > 4 && name.to_ascii_lowercase().ends_with(".exe") => Ok(name),
        name => Err(format!("exe {name:?} is not a plain .exe file name in C:\\run\\in")),
    }
}

/// `run`'s command line: `exe` quoted, then each argument quoted as the C runtime splits them back. An argument holding
/// NUL is refused, since CreateProcess would end the line there.
pub fn command_line(exe: &str, args: &[String]) -> Result<String, String> {
    let mut line = format!("\"{exe}\"");
    for arg in args {
        if arg.contains('\0') {
            return Err("an argument holds NUL".into());
        }
        line.push_str(" \"");
        let mut slashes = 0;
        for c in arg.chars() {
            if c == '\\' {
                slashes += 1;
            } else {
                if c == '"' {
                    line.extend(std::iter::repeat_n('\\', slashes + 1));
                }
                slashes = 0;
            }
            line.push(c);
        }
        line.extend(std::iter::repeat_n('\\', slashes));
        line.push('"');
    }
    Ok(line)
}

/// A file name the driver accepts back: `[A-Za-z0-9._-]`, not `.` or `..`.
pub fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_parse() {
        let r: Request = serde_json::from_str(r#"{"id":3,"op":"run","args":["cmd.exe","/k","x.cmd"]}"#).unwrap();
        assert_eq!(
            r.op,
            Op::Run {
                exe: None,
                args: vec!["cmd.exe".into(), "/k".into(), "x.cmd".into()],
                integrity: Integrity::High,
            }
        );
        let r: Request =
            serde_json::from_str(r#"{"id":7,"op":"run","exe":"example.exe","integrity":"medium"}"#).unwrap();
        assert_eq!(
            r.op,
            Op::Run {
                exe: Some("example.exe".into()),
                args: Vec::new(),
                integrity: Integrity::Medium,
            }
        );
        assert!(serde_json::from_str::<Request>(r#"{"id":7,"op":"run","integrity":"low"}"#).is_err());
        let r: Request = serde_json::from_str(r#"{"id":4,"op":"wait","pid":12}"#).unwrap();
        assert_eq!(r.op, Op::Wait { pid: 12, timeout_ms: 0 });
        assert!(serde_json::from_str::<Request>(r#"{"id":5,"op":"format"}"#).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"op":"ping"}"#).is_err());
        let r: Request = serde_json::from_str(r#"{"id":6,"op":"scale","percent":150}"#).unwrap();
        assert_eq!(r.op, Op::Scale { percent: 150 });
    }

    #[test]
    fn scaling_is_one_windows_offers() {
        assert_eq!((log_pixels(100), log_pixels(150)), (Ok(96), Ok(144)));
        assert!(log_pixels(130).is_err() && log_pixels(0).is_err());
    }

    #[test]
    fn answers_carry_id_and_ok() {
        assert_eq!(
            answer(Some(1), Ok(json!({ "pid": 9 }))),
            r#"{"id":1,"ok":true,"pid":9}"#
        );
        assert_eq!(answer(Some(2), Ok(Value::Null)), r#"{"id":2,"ok":true}"#);
        assert_eq!(
            answer(None, Err("bad".into())),
            r#"{"error":"bad","id":null,"ok":false}"#
        );
    }

    #[test]
    fn mouse_parses() {
        let r: Request = serde_json::from_str(r#"{"id":1,"op":"mouse","at":[5,6],"to":[50,6]}"#).unwrap();
        assert_eq!(
            r.op,
            Op::Mouse {
                at: [5, 6],
                to: Some([50, 6]),
                clicks: 1,
                button: Button::Left
            }
        );
        let r: Request =
            serde_json::from_str(r#"{"id":2,"op":"mouse","at":[1,2],"clicks":2,"button":"right"}"#).unwrap();
        assert_eq!(
            r.op,
            Op::Mouse {
                at: [1, 2],
                to: None,
                clicks: 2,
                button: Button::Right
            }
        );
    }

    #[test]
    fn chords_parse() {
        assert_eq!(
            chord("Ctrl+Shift+V"),
            Ok(Chord {
                modifiers: vec![0x11, 0x10],
                key: b'V' as u16,
                extended: false
            })
        );
        assert_eq!(
            chord("up"),
            Ok(Chord {
                modifiers: vec![],
                key: 0x26,
                extended: true
            })
        );
        assert_eq!(chord("f12").unwrap().key, 0x7B);
        assert_eq!(chord("alt+1").unwrap().key, b'1' as u16);
        assert_eq!(
            (chord("alt").unwrap().key, chord("alt").unwrap().modifiers.len()),
            (0x12, 0)
        );
        for bad in ["", "ctrl+", "hyper+a", "f25", "f0", "ab"] {
            assert!(chord(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn command_lines() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(command_line("k.exe", &[]).unwrap(), r#""k.exe""#);
        assert_eq!(
            command_line("k.exe", &args(&["a b", "", r#"say "hi""#, r"C:\dir\", r#"a\"b"#])).unwrap(),
            r#""k.exe" "a b" "" "say \"hi\"" "C:\dir\\" "a\\\"b""#
        );
        assert!(command_line("k.exe", &args(&["a\0b"])).is_err());
    }

    #[test]
    fn run_exes() {
        assert_eq!(run_exe(None), Ok("kurrilo.exe"));
        assert_eq!(run_exe(Some("Example.EXE")), Ok("Example.EXE"));
        for bad in [
            ".exe",
            "x.cmd",
            "..\\x.exe",
            "C:\\x.exe",
            "a/b.exe",
            "x.exe:s",
            "x.exe.",
            "x .exe",
            "",
        ] {
            assert!(run_exe(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn plain_names() {
        assert!(plain_name("frame-1.png"));
        for bad in ["", ".", "..", "a b", "a/b", "é", "con:"] {
            assert!(!plain_name(bad), "{bad}");
        }
    }
}
