//! Built-in terminal themes and discovery of user theme files in `themes\`.
//!
//! Each built-in theme is stored in Ghostty's theme file format (colours only). A user file of the same name in
//! `%LOCALAPPDATA%\kurrilo\themes\` always wins over the built-in theme.

use std::io;
use std::path::{Path, PathBuf};

use crate::{COLOUR_KEYS, Config, MAX_FILES, Rgb};

/// Name and preview colours for one entry in the Settings theme picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeSwatch {
    pub name: String,
    pub background: Rgb,
    pub foreground: Rgb,
    /// Four representative ANSI accents: red (1), green (2), yellow (3), blue (4).
    pub accents: [Rgb; 4],
    /// True when loaded from a user file in `themes\` rather than built in.
    pub custom: bool,
}

/// Label for kurrilo's built-in default colours (represented in config by no `theme` line).
pub const DEFAULT_THEME: &str = "Default (One Dark)";

const DEFAULT_ACCENTS: [Rgb; 4] = [
    [0xE0, 0x6C, 0x75],
    [0x98, 0xC3, 0x79],
    [0xE5, 0xC0, 0x7B],
    [0x61, 0xAF, 0xEF],
];

/// Built-in themes in display order.
pub const BUILTINS: &[(&str, &str)] = &[
    ("Dark", DARK),
    ("Light", LIGHT),
    ("Obsidian Aperture", OBSIDIAN_APERTURE),
    ("Estuary Glass", ESTUARY_GLASS),
    ("Warm Vellum", WARM_VELLUM),
    ("Tokyo Night", TOKYO_NIGHT),
    ("Solarized Dark", SOLARIZED_DARK),
    ("Solarized Light", SOLARIZED_LIGHT),
    ("Colorblind-Friendly Dark", COLORBLIND_DARK),
    ("Colorblind-Friendly Light", COLORBLIND_LIGHT),
    ("Campbell", CAMPBELL),
    ("Dracula", DRACULA),
    ("Catppuccin Mocha", CATPPUCCIN_MOCHA),
    ("Catppuccin Latte", CATPPUCCIN_LATTE),
    ("Gruvbox Dark", GRUVBOX_DARK),
    ("Gruvbox Light", GRUVBOX_LIGHT),
    ("Nord", NORD),
    ("Monokai", MONOKAI),
    ("GitHub Dark", GITHUB_DARK),
    ("GitHub Light", GITHUB_LIGHT),
];

/// Built-in theme text by name (case-insensitive, so `tokyo night` and `Tokyo Night` both resolve).
pub fn builtin(name: &str) -> Option<&'static str> {
    BUILTINS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, text)| *text)
}

/// Preview swatch for kurrilo's default One Dark palette.
pub fn default_swatch() -> ThemeSwatch {
    let d = Config::default();
    ThemeSwatch {
        name: DEFAULT_THEME.into(),
        background: d.background,
        foreground: d.foreground,
        accents: DEFAULT_ACCENTS,
        custom: false,
    }
}

/// Builds a preview swatch from a Ghostty-format theme's text.
pub fn swatch(name: &str, text: &str, custom: bool) -> ThemeSwatch {
    let mut cfg = Config::default();
    let mut warnings = Vec::new();
    for line in crate::parse(Path::new(name), text) {
        if COLOUR_KEYS.contains(&line.key.as_str()) {
            cfg.set(&line, &mut warnings);
        }
    }
    let mut accents = DEFAULT_ACCENTS;
    for (idx, rgb) in cfg.palette {
        if (1..=4).contains(&idx) {
            accents[(idx - 1) as usize] = rgb;
        }
    }
    ThemeSwatch {
        name: name.into(),
        background: cfg.background,
        foreground: cfg.foreground,
        accents,
        custom,
    }
}

/// All selectable themes in picker order: `Default (One Dark)`, built-in themes (with any same-named user file in
/// `themes_dir` replacing the built-in entry), then remaining user files in `themes_dir` sorted by name.
pub fn list(
    themes_dir: &Path,
    read: &dyn Fn(&Path) -> io::Result<String>,
    list_dir: &dyn Fn(&Path) -> io::Result<Vec<PathBuf>>,
) -> Vec<ThemeSwatch> {
    let mut user_files = list_dir(themes_dir).unwrap_or_default();
    user_files.sort_by_key(|f| f.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    user_files.truncate(MAX_FILES);

    let mut custom: Vec<(String, String)> = Vec::new();
    for file in user_files {
        let Some(name) = file.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if name.is_empty() || name.starts_with('.') || name.chars().any(char::is_control) {
            continue;
        }
        if let Ok(text) = read(&file) {
            custom.push((name, text));
        }
    }

    let mut out = Vec::with_capacity(1 + BUILTINS.len() + custom.len());
    out.push(default_swatch());
    let mut used = vec![false; custom.len()];
    for &(name, text) in BUILTINS {
        if let Some((i, (cname, ctext))) = custom
            .iter()
            .enumerate()
            .find(|(_, (n, _))| n.eq_ignore_ascii_case(name))
        {
            used[i] = true;
            out.push(swatch(cname, ctext, true));
        } else {
            out.push(swatch(name, text, false));
        }
    }
    for (i, (name, text)) in custom.into_iter().enumerate() {
        if !used[i] {
            out.push(swatch(&name, &text, true));
        }
    }
    out
}

const DARK: &str = "\
background = #1E1E2E
foreground = #E6EDF3
cursor-color = #E6EDF3
cursor-text = #1E1E2E
selection-background = #3B4261
selection-foreground = #E6EDF3
palette = 0=#282C34
palette = 1=#F38BA8
palette = 2=#A6E3A1
palette = 3=#F9E2AF
palette = 4=#89B4FA
palette = 5=#CBA6F7
palette = 6=#89DCEB
palette = 7=#CBD5E1
palette = 8=#585B70
palette = 9=#F38BA8
palette = 10=#A6E3A1
palette = 11=#F9E2AF
palette = 12=#89B4FA
palette = 13=#CBA6F7
palette = 14=#89DCEB
palette = 15=#FFFFFF
";

const LIGHT: &str = "\
background = #FAFAFA
foreground = #1F2328
cursor-color = #1F2328
cursor-text = #FAFAFA
selection-background = #CCE0FF
selection-foreground = #1F2328
palette = 0=#24292F
palette = 1=#CF222E
palette = 2=#1A7F37
palette = 3=#9A6700
palette = 4=#0969DA
palette = 5=#8250DF
palette = 6=#1B7C83
palette = 7=#6E7781
palette = 8=#57606A
palette = 9=#A40E26
palette = 10=#116329
palette = 11=#7D4E00
palette = 12=#0550AE
palette = 13=#6639BA
palette = 14=#136066
palette = 15=#8C959F
";

const TOKYO_NIGHT: &str = "\
background = #1A1B26
foreground = #C0CAF5
cursor-color = #C0CAF5
cursor-text = #1A1B26
selection-background = #33467C
selection-foreground = #C0CAF5
palette = 0=#15161E
palette = 1=#F7768E
palette = 2=#9ECE6A
palette = 3=#E0AF68
palette = 4=#7AA2F7
palette = 5=#BB9AF7
palette = 6=#7DCFFF
palette = 7=#A9B1D6
palette = 8=#414868
palette = 9=#F7768E
palette = 10=#9ECE6A
palette = 11=#E0AF68
palette = 12=#7AA2F7
palette = 13=#BB9AF7
palette = 14=#7DCFFF
palette = 15=#C0CAF5
";

const SOLARIZED_DARK: &str = "\
background = #002B36
foreground = #839496
cursor-color = #93A1A1
cursor-text = #002B36
selection-background = #073642
selection-foreground = #93A1A1
palette = 0=#073642
palette = 1=#DC322F
palette = 2=#859900
palette = 3=#B58900
palette = 4=#268BD2
palette = 5=#D33682
palette = 6=#2AA198
palette = 7=#EEE8D5
palette = 8=#586E75
palette = 9=#CB4B16
palette = 10=#586E75
palette = 11=#657B83
palette = 12=#839496
palette = 13=#6C71C4
palette = 14=#93A1A1
palette = 15=#FDF6E3
";

const SOLARIZED_LIGHT: &str = "\
background = #FDF6E3
foreground = #586E75
cursor-color = #586E75
cursor-text = #FDF6E3
selection-background = #EEE8D5
selection-foreground = #073642
palette = 0=#073642
palette = 1=#DC322F
palette = 2=#859900
palette = 3=#B58900
palette = 4=#268BD2
palette = 5=#D33682
palette = 6=#2AA198
palette = 7=#EEE8D5
palette = 8=#586E75
palette = 9=#CB4B16
palette = 10=#586E75
palette = 11=#657B83
palette = 12=#839496
palette = 13=#6C71C4
palette = 14=#93A1A1
palette = 15=#FDF6E3
";

/// Okabe-Ito colorblind-safe palette on dark background.
const COLORBLIND_DARK: &str = "\
background = #161922
foreground = #F0F4F8
cursor-color = #F0F4F8
cursor-text = #161922
selection-background = #2B4C7E
selection-foreground = #FFFFFF
palette = 0=#222736
palette = 1=#E69F00
palette = 2=#56B4E9
palette = 3=#F0E442
palette = 4=#009E73
palette = 5=#CC79A7
palette = 6=#88CCEE
palette = 7=#D8DEE9
palette = 8=#5C677D
palette = 9=#FFAD33
palette = 10=#7AC7F2
palette = 11=#FFF066
palette = 12=#33B894
palette = 13=#DE9BC0
palette = 14=#A6DCF7
palette = 15=#FFFFFF
";

/// Okabe-Ito colorblind-safe palette on light background.
const COLORBLIND_LIGHT: &str = "\
background = #F7F8FA
foreground = #1A1E24
cursor-color = #1A1E24
cursor-text = #F7F8FA
selection-background = #B8D8F8
selection-foreground = #1A1E24
palette = 0=#1A1E24
palette = 1=#D55E00
palette = 2=#0072B2
palette = 3=#B58900
palette = 4=#009E73
palette = 5=#CC79A7
palette = 6=#007A87
palette = 7=#596270
palette = 8=#4A5260
palette = 9=#E66C00
palette = 10=#0082CC
palette = 11=#C99700
palette = 12=#00B383
palette = 13=#B85C8E
palette = 14=#008E9E
palette = 15=#2E3440
";

/// Windows Terminal's default colours.
const CAMPBELL: &str = "\
background = #0C0C0C
foreground = #CCCCCC
cursor-color = #FFFFFF
selection-background = #FFFFFF
palette = 0=#0C0C0C
palette = 1=#C50F1F
palette = 2=#13A10E
palette = 3=#C19C00
palette = 4=#0037DA
palette = 5=#881798
palette = 6=#3A96DD
palette = 7=#CCCCCC
palette = 8=#767676
palette = 9=#E74856
palette = 10=#16C60C
palette = 11=#F9F1A5
palette = 12=#3B78FF
palette = 13=#B4009E
palette = 14=#61D6D6
palette = 15=#F2F2F2
";

const DRACULA: &str = "\
background = #282A36
foreground = #F8F8F2
cursor-color = #F8F8F2
cursor-text = #282A36
selection-background = #44475A
selection-foreground = #F8F8F2
palette = 0=#21222C
palette = 1=#FF5555
palette = 2=#50FA7B
palette = 3=#F1FA8C
palette = 4=#BD93F9
palette = 5=#FF79C6
palette = 6=#8BE9FD
palette = 7=#F8F8F2
palette = 8=#6272A4
palette = 9=#FF6E6E
palette = 10=#69FF94
palette = 11=#FFFFA5
palette = 12=#D6ACFF
palette = 13=#FF92DF
palette = 14=#A4FFFF
palette = 15=#FFFFFF
";

const CATPPUCCIN_MOCHA: &str = "\
background = #1E1E2E
foreground = #CDD6F4
cursor-color = #F5E0DC
cursor-text = #1E1E2E
selection-background = #585B70
selection-foreground = #CDD6F4
palette = 0=#45475A
palette = 1=#F38BA8
palette = 2=#A6E3A1
palette = 3=#F9E2AF
palette = 4=#89B4FA
palette = 5=#F5C2E7
palette = 6=#94E2D5
palette = 7=#BAC2DE
palette = 8=#585B70
palette = 9=#F38BA8
palette = 10=#A6E3A1
palette = 11=#F9E2AF
palette = 12=#89B4FA
palette = 13=#F5C2E7
palette = 14=#94E2D5
palette = 15=#A6ADC8
";

const CATPPUCCIN_LATTE: &str = "\
background = #EFF1F5
foreground = #4C4F69
cursor-color = #DC8A78
cursor-text = #EFF1F5
selection-background = #ACB0BE
selection-foreground = #4C4F69
palette = 0=#5C5F77
palette = 1=#D20F39
palette = 2=#40A02B
palette = 3=#DF8E1D
palette = 4=#1E66F5
palette = 5=#EA76CB
palette = 6=#179299
palette = 7=#ACB0BE
palette = 8=#6C6F85
palette = 9=#D20F39
palette = 10=#40A02B
palette = 11=#DF8E1D
palette = 12=#1E66F5
palette = 13=#EA76CB
palette = 14=#179299
palette = 15=#BCC0CC
";

const GRUVBOX_DARK: &str = "\
background = #282828
foreground = #EBDBB2
cursor-color = #EBDBB2
cursor-text = #282828
selection-background = #504945
selection-foreground = #EBDBB2
palette = 0=#282828
palette = 1=#CC241D
palette = 2=#98971A
palette = 3=#D79921
palette = 4=#458588
palette = 5=#B16286
palette = 6=#689D6A
palette = 7=#A89984
palette = 8=#928374
palette = 9=#FB4934
palette = 10=#B8BB26
palette = 11=#FABD2F
palette = 12=#83A598
palette = 13=#D3869B
palette = 14=#8EC07C
palette = 15=#EBDBB2
";

const GRUVBOX_LIGHT: &str = "\
background = #FBF1C7
foreground = #3C3836
cursor-color = #3C3836
cursor-text = #FBF1C7
selection-background = #D5C4A1
selection-foreground = #3C3836
palette = 0=#FBF1C7
palette = 1=#CC241D
palette = 2=#98971A
palette = 3=#D79921
palette = 4=#458588
palette = 5=#B16286
palette = 6=#689D6A
palette = 7=#7C6F64
palette = 8=#928374
palette = 9=#9D0006
palette = 10=#79740E
palette = 11=#B57614
palette = 12=#076678
palette = 13=#8F3F71
palette = 14=#427B58
palette = 15=#3C3836
";

const NORD: &str = "\
background = #2E3440
foreground = #D8DEE9
cursor-color = #D8DEE9
cursor-text = #2E3440
selection-background = #434C5E
selection-foreground = #D8DEE9
palette = 0=#3B4252
palette = 1=#BF616A
palette = 2=#A3BE8C
palette = 3=#EBCB8B
palette = 4=#81A1C1
palette = 5=#B48EAD
palette = 6=#88C0D0
palette = 7=#E5E9F0
palette = 8=#4C566A
palette = 9=#BF616A
palette = 10=#A3BE8C
palette = 11=#EBCB8B
palette = 12=#81A1C1
palette = 13=#B48EAD
palette = 14=#8FBCBB
palette = 15=#ECEFF4
";

const MONOKAI: &str = "\
background = #272822
foreground = #F8F8F2
cursor-color = #F8F8F0
cursor-text = #272822
selection-background = #49483E
selection-foreground = #F8F8F2
palette = 0=#272822
palette = 1=#F92672
palette = 2=#A6E22E
palette = 3=#F4BF75
palette = 4=#66D9EF
palette = 5=#AE81FF
palette = 6=#A1EFE4
palette = 7=#F8F8F2
palette = 8=#75715E
palette = 9=#F92672
palette = 10=#A6E22E
palette = 11=#F4BF75
palette = 12=#66D9EF
palette = 13=#AE81FF
palette = 14=#A1EFE4
palette = 15=#F9F8F5
";

const GITHUB_DARK: &str = "\
background = #0D1117
foreground = #E6EDF3
cursor-color = #58A6FF
cursor-text = #0D1117
selection-background = #264F78
selection-foreground = #E6EDF3
palette = 0=#484F58
palette = 1=#FF7B72
palette = 2=#3FB950
palette = 3=#D29922
palette = 4=#58A6FF
palette = 5=#BC8CFF
palette = 6=#39C5CF
palette = 7=#B1BAC4
palette = 8=#6E7681
palette = 9=#FFA198
palette = 10=#56D364
palette = 11=#E3B341
palette = 12=#79C0FF
palette = 13=#D2A8FF
palette = 14=#56D4DD
palette = 15=#F0F6FC
";

const GITHUB_LIGHT: &str = "\
background = #FFFFFF
foreground = #1F2328
cursor-color = #0969DA
cursor-text = #FFFFFF
selection-background = #CCE0FF
selection-foreground = #1F2328
palette = 0=#24292F
palette = 1=#CF222E
palette = 2=#116329
palette = 3=#9A6700
palette = 4=#0969DA
palette = 5=#8250DF
palette = 6=#1B7C83
palette = 7=#6E7781
palette = 8=#57606A
palette = 9=#A40E26
palette = 10=#1A7F37
palette = 11=#633C01
palette = 12=#218BFF
palette = 13=#A475F9
palette = 14=#3192AA
palette = 15=#8C959F
";

/// Smoked midnight glass with crisp cyan/ice accents, mirrored from Lokkira's Obsidian Aperture theme.
const OBSIDIAN_APERTURE: &str = "\
background = #070D1E
foreground = #F0F7FF
cursor-color = #7DD3FC
cursor-text = #070D1E
selection-background = #163A5C
selection-foreground = #F0F7FF
background-opacity = 0.89
background-blur = none
palette = 0=#0F172A
palette = 1=#FCA5A5
palette = 2=#5EEAD4
palette = 3=#FCD34D
palette = 4=#38BDF8
palette = 5=#818CF8
palette = 6=#7DD3FC
palette = 7=#E6F4FF
palette = 8=#64748B
palette = 9=#FECACA
palette = 10=#99F6E4
palette = 11=#FDE68A
palette = 12=#93C5FD
palette = 13=#A5B4FC
palette = 14=#BAE6FD
palette = 15=#F0F7FF
";

/// Deep coastal teal-charcoal acrylic glass with warm curlew terracotta and seafoam accents.
const ESTUARY_GLASS: &str = "\
background = #0F1A1D
foreground = #E8F0EE
cursor-color = #E07A5F
cursor-text = #0F1A1D
selection-background = #203D42
selection-foreground = #E8F0EE
background-opacity = 0.84
background-blur = acrylic
palette = 0=#18292D
palette = 1=#F28482
palette = 2=#7FC8A9
palette = 3=#E9C46A
palette = 4=#74B3CE
palette = 5=#C7A4E0
palette = 6=#72D6D1
palette = 7=#D8E6E2
palette = 8=#6E8A8F
palette = 9=#F7A19F
palette = 10=#A1DEC3
palette = 11=#F2D68B
palette = 12=#95CAE0
palette = 13=#DABFF0
palette = 14=#96E6E2
palette = 15=#F2F8F6
";

/// Soft frosted paper-glass light theme with Windows 11 Mica and high-contrast ink tones.
const WARM_VELLUM: &str = "\
background = #F6F3EC
foreground = #1E242B
cursor-color = #B84A39
cursor-text = #F6F3EC
selection-background = #DDE6F0
selection-foreground = #1E242B
background-opacity = 0.90
background-blur = mica
palette = 0=#2B323B
palette = 1=#B83B3B
palette = 2=#2E6F4E
palette = 3=#9A6312
palette = 4=#1F5D99
palette = 5=#7A428F
palette = 6=#1B6E75
palette = 7=#59636E
palette = 8=#646F7A
palette = 9=#992828
palette = 10=#22593D
palette = 11=#7D4F0B
palette = 12=#164B7D
palette = 13=#633075
palette = 14=#14575C
palette = 15=#1E242B
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_theme_parses_cleanly_with_zero_warnings() {
        assert_eq!(BUILTINS.len(), 20);
        for &(name, text) in BUILTINS {
            let mut cfg = Config::default();
            let mut warnings = Vec::new();
            for line in crate::parse(Path::new(name), text) {
                assert!(
                    COLOUR_KEYS.contains(&line.key.as_str()),
                    "{name}: unexpected key {}",
                    line.key
                );
                cfg.set(&line, &mut warnings);
            }
            assert!(warnings.is_empty(), "{name}: warnings {warnings:?}");
            assert_eq!(cfg.palette.len(), 16, "{name}: expected 16 palette entries");
        }
    }

    #[test]
    fn builtin_lookup_is_case_insensitive() {
        assert!(builtin("Tokyo Night").is_some());
        assert!(builtin("tokyo night").is_some());
        assert!(builtin("SOLARIZED DARK").is_some());
        assert!(builtin("Campbell").is_some());
        assert!(builtin("NonExistent").is_none());
    }

    #[test]
    fn list_merges_user_themes_and_lets_them_override_builtins() {
        let dir = Path::new("/cfg/themes");
        let list_dir = |_: &Path| {
            Ok(vec![
                dir.join("My Custom Theme"),
                dir.join("Tokyo Night"),
                dir.join(".hidden"),
            ])
        };
        let read = |p: &Path| match p.file_name().and_then(|n| n.to_str()) {
            Some("My Custom Theme") => Ok("background = #2B193D\nforeground = #F4ECFF\n".into()),
            Some("Tokyo Night") => Ok("background = #111111\nforeground = #EEEEEE\n".into()),
            _ => Err(io::Error::from(io::ErrorKind::NotFound)),
        };
        let all = list(dir, &read, &list_dir);
        assert_eq!(all[0].name, DEFAULT_THEME);
        assert!(!all[0].custom);
        // Tokyo Night overridden in place by user file.
        let tn = all.iter().find(|t| t.name == "Tokyo Night").unwrap();
        assert!(tn.custom);
        assert_eq!(tn.background, [0x11, 0x11, 0x11]);
        // Extra user theme appended at end; hidden file skipped.
        let custom = all.last().unwrap();
        assert_eq!(custom.name, "My Custom Theme");
        assert!(custom.custom);
        assert_eq!(custom.background, [0x2B, 0x19, 0x3D]);
        assert!(!all.iter().any(|t| t.name == ".hidden"));
    }
}
