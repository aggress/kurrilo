//! Command-line flag parsing for kurrilo.

use std::path::PathBuf;

/// Parsed startup flags and optional initial command for the first pane.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cli {
    pub quick: bool,
    /// When `Some`, diagnostics logging is enabled; `Some(Some(path))` overrides the default log file path.
    pub diagnostics: Option<Option<PathBuf>>,
    /// Remaining positional arguments passed as the first pane's initial command.
    pub command: Vec<String>,
}

/// Strips an ASCII case-insensitive `prefix` from `s` without panicking on UTF-8 boundaries.
fn strip_ascii_prefix<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &s[prefix.len()..])
}

/// Parses command-line arguments after `argv[0]`.
pub fn parse<I, S>(args: I) -> Cli
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut cli = Cli::default();
    let mut after_sep = false;
    for arg in args {
        let s = arg.as_ref();
        if after_sep {
            cli.command.push(s.to_string());
            continue;
        }
        if s == "--" {
            after_sep = true;
        } else if s == "--quick" {
            cli.quick = true;
        } else if s == "--diagnostics" || s.eq_ignore_ascii_case("/diagnostics") {
            cli.diagnostics = Some(None);
        } else if let Some(rest) = s
            .strip_prefix("--diagnostics=")
            .or_else(|| strip_ascii_prefix(s, "/diagnostics:"))
            .or_else(|| strip_ascii_prefix(s, "/diagnostics="))
        {
            cli.diagnostics = Some((!rest.is_empty()).then(|| PathBuf::from(rest)));
        } else {
            cli.command.push(s.to_string());
        }
    }
    cli
}

/// Default diagnostics log path when `--diagnostics` / `/diagnostics` is passed without an explicit path.
pub fn default_diagnostics_path() -> PathBuf {
    std::env::temp_dir().join("kurrilo-diagnostics.log")
}

/// Formats the current UTC wall-clock time as `HH:MM:SS.mmmZ` for diagnostic log lines.
pub fn utc_hms_ms() -> String {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs() % 86_400;
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    let ms = dur.subsec_millis();
    format!("{h:02}:{m:02}:{s:02}.{ms:03}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_empty_args() {
        assert_eq!(parse(Vec::<&str>::new()), Cli::default());
    }

    #[test]
    fn parses_quick_and_diagnostics_forms() {
        assert_eq!(
            parse(["--quick"]),
            Cli {
                quick: true,
                diagnostics: None,
                command: Vec::new(),
            }
        );
        assert_eq!(
            parse(["--diagnostics"]),
            Cli {
                quick: false,
                diagnostics: Some(None),
                command: Vec::new(),
            }
        );
        assert_eq!(
            parse(["/diagnostics"]),
            Cli {
                quick: false,
                diagnostics: Some(None),
                command: Vec::new(),
            }
        );
        assert_eq!(
            parse(["/DIAGNOSTICS"]),
            Cli {
                quick: false,
                diagnostics: Some(None),
                command: Vec::new(),
            }
        );
    }

    #[test]
    fn parses_diagnostics_explicit_and_empty_paths() {
        assert_eq!(
            parse(["--diagnostics=C:\\tmp\\d.log"]),
            Cli {
                quick: false,
                diagnostics: Some(Some(PathBuf::from("C:\\tmp\\d.log"))),
                command: Vec::new(),
            }
        );
        assert_eq!(
            parse(["/diagnostics:C:\\tmp\\d.log"]),
            Cli {
                quick: false,
                diagnostics: Some(Some(PathBuf::from("C:\\tmp\\d.log"))),
                command: Vec::new(),
            }
        );
        assert_eq!(
            parse(["/DIAGNOSTICS=C:\\tmp\\d.log"]),
            Cli {
                quick: false,
                diagnostics: Some(Some(PathBuf::from("C:\\tmp\\d.log"))),
                command: Vec::new(),
            }
        );
        assert_eq!(
            parse(["--diagnostics="]),
            Cli {
                quick: false,
                diagnostics: Some(None),
                command: Vec::new(),
            }
        );
        assert_eq!(
            parse(["/diagnostics:"]),
            Cli {
                quick: false,
                diagnostics: Some(None),
                command: Vec::new(),
            }
        );
    }

    #[test]
    fn strips_flags_and_preserves_initial_command() {
        assert_eq!(
            parse(["--diagnostics", "ssh", "atlas"]),
            Cli {
                quick: false,
                diagnostics: Some(None),
                command: vec!["ssh".into(), "atlas".into()],
            }
        );
        assert_eq!(
            parse(["/diagnostics:C:\\tmp\\d.log", "powershell", "-NoLogo"]),
            Cli {
                quick: false,
                diagnostics: Some(Some(PathBuf::from("C:\\tmp\\d.log"))),
                command: vec!["powershell".into(), "-NoLogo".into()],
            }
        );
        assert_eq!(
            parse(["--", "--diagnostics"]),
            Cli {
                quick: false,
                diagnostics: None,
                command: vec!["--diagnostics".into()],
            }
        );
    }

    #[test]
    fn handles_multibyte_utf8_args_without_panicking() {
        let arg = "aaaaaaaaaaaaébbb";
        assert_eq!(
            parse([arg]),
            Cli {
                quick: false,
                diagnostics: None,
                command: vec![arg.into()],
            }
        );
    }

    #[test]
    fn utc_hms_ms_has_expected_shape() {
        let ts = utc_hms_ms();
        assert_eq!(ts.len(), 13);
        assert!(ts.ends_with('Z'));
        assert_eq!(&ts[2..3], ":");
        assert_eq!(&ts[5..6], ":");
        assert_eq!(&ts[8..9], ".");
    }
}
