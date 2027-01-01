//! kurrilo's config: Ghostty's file format (`key = value` lines, `#` comments, quoted values, an empty value resets
//! the key) and its common keys. A problem in the file is a warning, never a reason not to start.
//!
//! Themes are Ghostty theme files found in the config's `themes` folder, or built-in themes (`themes::BUILTINS`).
//! Unlike Ghostty, a theme may only set colours: a downloaded theme can't change the shell or anything else.

#![forbid(unsafe_code)]

pub mod edit;
pub mod keybind;
pub mod line;
pub mod quick;
pub mod settings;
pub mod themes;

use std::io;
use std::path::{Component, Path, PathBuf};

pub type Rgb = [u8; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Families in order of preference; empty means the bundled JetBrains Mono.
    pub font_family: Vec<String>,
    /// In DIPs, so 13 matches Ghostty's 13 points on a Mac.
    pub font_size: f32,
    pub background: Rgb,
    /// Terminal background opacity (`background-opacity`, `0.0..=1.0`, default `1.0`).
    pub background_opacity: f32,
    /// Apply `background-opacity` to cells with explicit background colours (`background-opacity-cells`).
    pub background_opacity_cells: bool,
    /// Windows 11 DWM backdrop blur when `background-opacity < 1.0` (`background-blur`).
    pub background_blur: BackgroundBlur,
    /// Optional custom background image path (`background-image`).
    pub background_image: Option<PathBuf>,
    /// Opacity of the custom background image (`background-image-opacity`, `0.0..=1.0`, default `1.0`).
    pub background_image_opacity: f32,
    /// How the custom background image scales to the window (`background-image-fit`).
    pub background_image_fit: BackgroundImageFit,
    /// Where the custom background image is anchored (`background-image-position`).
    pub background_image_position: BackgroundImagePosition,
    pub foreground: Rgb,
    /// Palette entries the config changes, in the order set.
    pub palette: Vec<(u8, Rgb)>,
    pub cursor_color: Option<Rgb>,
    pub cursor_text: Option<Rgb>,
    pub selection_background: Option<Rgb>,
    pub selection_foreground: Option<Rgb>,
    /// The shell's command line; `None` means PowerShell.
    pub command: Option<String>,
    /// In DIPs: left and right, then top and bottom.
    pub window_padding_x: (f32, f32),
    pub window_padding_y: (f32, f32),
    /// Later bindings of a trigger replace earlier ones, so each trigger appears once.
    pub keybinds: Vec<(keybind::Trigger, keybind::Action)>,
    pub bell_features: BellFeatures,
    /// Programs may post notices (OSC 9 and 777) to the activity line.
    pub desktop_notifications: bool,
    /// Programs' progress (OSC 9;4) on the activity line.
    pub activity_progress: bool,
    /// Font family for tab names (`tab-bar-font-family`); `None` means Segoe UI.
    pub tab_bar_font_family: Option<String>,
    /// Text colour for tab names (`tab-bar-text-color`); `None` means automatic contrast ink.
    pub tab_bar_text_color: Option<Rgb>,
    /// The activity line sits under the tabs rather than at the window's foot.
    pub activity_line_top: bool,
    pub activity_line_show: line::Show,
    /// Font family for the activity line (`activity-line-font-family`); `None` means Segoe UI.
    pub activity_line_font_family: Option<String>,
    /// Text colour for the activity line (`activity-line-text-color`); `None` means white.
    pub activity_line_text_color: Option<Rgb>,
    /// A click on the line being typed at a prompt moves the cursor there (Ghostty's `cursor-click-to-move`).
    pub cursor_click_to_move: bool,
    /// Letting go of the mouse copies the selection to the clipboard (Ghostty's `copy-on-select`); on by default here.
    pub copy_on_select: bool,
    /// "Copied to clipboard" shows for a moment after a copy (Ghostty's `app-notifications = clipboard-copy`).
    pub copy_notice: bool,
    /// Programs may set the clipboard by OSC 52 (Ghostty's `clipboard-write = allow`); never read it.
    pub clipboard_write: bool,
    /// Upper size limit in MiB when dragging a remote folder out of a pane (`drag-max-size`, default 1024).
    pub drag_max_size_mb: u32,
    /// Whether dragging a remote folder out of a pane zips it (`drag-folder-zip`, default `ask`).
    pub drag_folder_zip: DragFolderZip,
    /// Scripts and agents of this user may ask through a named pipe, for the [`control`] actions allowed.
    pub control_api: bool,
    pub control_allow: u8,
    /// The quick terminal's global key, with the line that set it for warnings: `config:3: keybind `…``.
    pub quick_key: Option<(keybind::Trigger, String)>,
    pub quick: quick::Quick,
    /// Draw on the CPU (Direct3D's WARP) rather than the GPU, so no graphics driver loads; read at start.
    pub software_drawing: bool,
    /// What its left, middle and right hold.
    pub activity_line: [Vec<line::Item>; 3],
    /// Where the shell starts: `None` is kurrilo's own folder, `home` the user's.
    pub working_directory: Option<String>,
    /// The profile new tabs use; `None`, or a name with no profile, is the Defaults.
    pub default_profile: Option<String>,
    /// From `profiles\` beside the config, in file name order.
    pub profiles: Vec<Profile>,
}

/// Windows 11 DWM backdrop blur behind a translucent window (`background-blur`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackgroundBlur {
    #[default]
    None,
    Acrylic,
    Mica,
    MicaAlt,
}

/// How `background-image` scales to fit the viewport (`background-image-fit`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackgroundImageFit {
    #[default]
    Contain,
    Cover,
    Stretch,
    None,
}

/// Anchor position for `background-image` (`background-image-position`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackgroundImagePosition {
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    #[default]
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

/// Whether dragging a remote folder out of a pane zips it (`drag-folder-zip`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragFolderZip {
    /// Copy unpacked when small; ask whether to download as `.zip` above 50 MB or 200 files.
    #[default]
    Ask,
    /// Always download remote folders as a `.zip` archive.
    Always,
    /// Always download remote folders unpacked (up to `drag-max-size`).
    Never,
}

/// A profile: the Defaults, which are the config itself, with the profile file's own lines on top.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    /// Its file in `profiles\`.
    pub file: PathBuf,
    pub config: Config,
    /// A profile kurrilo made (a WSL distribution's) has no file until it is first changed, and then its file starts
    /// with these lines.
    pub generated: Option<String>,
    /// When this profile's file on disk overrides an auto-detected generated profile (e.g. WSL), holds the generated
    /// profile name that reappears if the file is deleted.
    pub overrides_generated: Option<String>,
}

impl Config {
    /// The config for a tab of profile `name`: that profile's, else the Defaults.
    pub fn profile(&self, name: Option<&str>) -> &Config {
        name.and_then(|n| self.profiles.iter().find(|p| p.name == n))
            .map_or(self, |p| &p.config)
    }
}

/// Ghostty's `bell-features`, those kurrilo has: Windows' beep, flashing the taskbar button, and the bell on the tab
/// and the activity line. As in Ghostty, the beep is off by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BellFeatures {
    pub system: bool,
    pub attention: bool,
    pub title: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            font_family: Vec::new(),
            font_size: 13.0,
            background: [0x28, 0x2C, 0x34],
            background_opacity: 1.0,
            background_opacity_cells: false,
            background_blur: BackgroundBlur::None,
            background_image: None,
            background_image_opacity: 1.0,
            background_image_fit: BackgroundImageFit::Contain,
            background_image_position: BackgroundImagePosition::Center,
            foreground: [0xFF, 0xFF, 0xFF],
            palette: Vec::new(),
            cursor_color: None,
            cursor_text: None,
            selection_background: None,
            selection_foreground: None,
            command: None,
            window_padding_x: (2.0, 2.0),
            window_padding_y: (2.0, 2.0),
            keybinds: keybind::defaults(),
            bell_features: BellFeatures {
                system: false,
                attention: true,
                title: true,
            },
            desktop_notifications: true,
            cursor_click_to_move: true,
            copy_on_select: true,
            copy_notice: true,
            clipboard_write: true,
            drag_max_size_mb: 1024,
            drag_folder_zip: DragFolderZip::Ask,
            control_api: false,
            control_allow: control::LIST | control::READ,
            quick_key: None,
            quick: quick::Quick::default(),
            tab_bar_font_family: None,
            tab_bar_text_color: None,
            activity_progress: true,
            activity_line_top: false,
            activity_line_show: line::Show::Needed,
            activity_line_font_family: None,
            activity_line_text_color: None,
            software_drawing: false,
            activity_line: [vec![line::Item::NeedsYou], Vec::new(), Vec::new()],
            working_directory: None,
            default_profile: None,
            profiles: Vec::new(),
        }
    }
}

pub(crate) const COLOUR_KEYS: [&str; 10] = [
    "background",
    "foreground",
    "palette",
    "cursor-color",
    "cursor-text",
    "selection-background",
    "selection-foreground",
    "background-opacity",
    "background-opacity-cells",
    "background-blur",
];

/// What a profile file may set besides its `name`; the rest is the window's.
const PROFILE_KEYS: [&str; 19] = [
    "command",
    "font-size",
    "window-padding-x",
    "window-padding-y",
    "working-directory",
    "theme",
    "background-opacity",
    "background-opacity-cells",
    "background-blur",
    "background-image",
    "background-image-opacity",
    "background-image-fit",
    "background-image-position",
    "bell-features",
    "desktop-notifications",
    "activity-progress",
    "activity-line-left",
    "activity-line-middle",
    "activity-line-right",
];

/// The activity line's three lists' keys.
pub(crate) const LINE_KEYS: [&str; 3] = ["activity-line-left", "activity-line-middle", "activity-line-right"];

pub(crate) const MAX_FILES: usize = 100;

/// One `key = value` line, and where it came from for warnings.
struct Line {
    at: String,
    key: String,
    value: String,
}

/// Loads the config at `path`, the files it includes and the profiles in `profiles\` beside it, reading files through
/// `read` and the folder through `list`. A missing `path` gives the defaults. Returns the config and its warnings.
/// `generated` profiles, each a name and its lines, come after the files in `profiles\`; a file of the same name wins.
pub fn load(
    path: &Path,
    read: &dyn Fn(&Path) -> io::Result<String>,
    list: &dyn Fn(&Path) -> io::Result<Vec<PathBuf>>,
    generated: &[(String, String)],
) -> (Config, Vec<String>) {
    let mut warnings = Vec::new();
    let mut lines = Vec::new();
    let mut loaded = Vec::new();
    let mut queue = vec![(path.to_path_buf(), true)];
    // Ghostty reads a file's includes after the file itself, in order.
    // Paths aren't resolved, so `config-file = sub/../config` is a new name each time round, and repeated or missing
    // includes cost work too: a cap on every include taken ends both.
    for taken in 0.. {
        let Some((file, optional)) = queue.first().cloned() else {
            break;
        };
        if taken == MAX_FILES {
            warnings.push(format!(
                "more than {MAX_FILES} config files; read only the first {MAX_FILES}"
            ));
            break;
        }
        queue.remove(0);
        if loaded.contains(&file) {
            warnings.push(format!(
                "{}: included more than once; read only the first time",
                file.display()
            ));
            continue;
        }
        let text = match read(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound && optional => continue,
            Err(e) => {
                warnings.push(format!("{}: {e}", file.display()));
                continue;
            }
        };
        let mut includes = Vec::new();
        for line in parse(&file, &text) {
            if line.key == "config-file" {
                let (name, optional) = match line.value.strip_prefix('?') {
                    Some(name) => (name, true),
                    None => (line.value.as_str(), false),
                };
                if !name.is_empty() {
                    if unsafe_path(name) {
                        warnings.push(format!(
                            "{}: `config-file = {name}` refused (UNC or device path)",
                            line.at
                        ));
                    } else {
                        includes.push((file.parent().unwrap_or(Path::new("")).join(name), optional));
                    }
                }
            } else {
                lines.push(line);
            }
        }
        loaded.push(file);
        queue.splice(0..0, includes);
    }

    let folder = path.parent().unwrap_or(Path::new(""));
    let themes = folder.join("themes");
    let mut config = Config::default();
    apply(&mut config, &lines, &themes, read, &mut warnings);

    let profiles = folder.join("profiles");
    let mut files = match list(&profiles) {
        Ok(files) => files,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            warnings.push(format!("{}: {e}", profiles.display()));
            Vec::new()
        }
    };
    files.sort_by_key(|f| f.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    if files.len() > MAX_FILES {
        warnings.push(format!(
            "more than {MAX_FILES} profiles; read only the first {MAX_FILES}"
        ));
        files.truncate(MAX_FILES);
    }
    let mut found: Vec<Profile> = Vec::new();
    let file_names_lower: Vec<String> = files
        .iter()
        .filter_map(|f| f.file_name().map(|n| n.to_string_lossy().to_lowercase()))
        .collect();
    let generated_specs: Vec<(String, String)> = generated
        .iter()
        .map(|(name, _)| (name.clone(), name.to_lowercase()))
        .collect();
    // Never one whose file is there (case-insensitively on Windows), even under another name: its first change would
    // write over that file.
    let generated: Vec<_> = generated
        .iter()
        .map(|(name, text)| (profiles.join(name), name.to_lowercase(), Some(text.clone())))
        .filter(|(_, lower, _)| !file_names_lower.contains(lower))
        .map(|(file, _, text)| (file, text))
        .collect();
    for (file, given) in files.into_iter().map(|f| (f, None)).chain(generated) {
        let text = match given.clone().map_or_else(|| read(&file), Ok) {
            Ok(text) => text,
            Err(e) => {
                warnings.push(format!("{}: {e}", file.display()));
                continue;
            }
        };
        let mut name = file
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let mut own = Vec::new();
        for line in parse(&file, &text) {
            if line.key == "name" {
                if !line.value.is_empty() {
                    name = line.value;
                }
            } else if PROFILE_KEYS.contains(&line.key.as_str()) || COLOUR_KEYS.contains(&line.key.as_str()) {
                own.push(line);
            } else {
                warnings.push(format!(
                    "{}: a profile sets its name, command, working directory, font size, padding, theme, colours, bell and notices, \
                     not `{}`",
                    line.at, line.key
                ));
            }
        }
        if found.iter().any(|p| p.name == name) {
            if given.is_some() {
                continue;
            }
            warnings.push(format!(
                "{}: a second profile named `{name}`; kept the first",
                file.display()
            ));
            continue;
        }
        let file_lower = file
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let overrides_generated = if given.is_none() {
            generated_specs
                .iter()
                .find(|(g_name, g_lower)| *g_lower == file_lower || *g_name == name)
                .map(|(g_name, _)| g_name.clone())
        } else {
            None
        };
        let mut profile = config.clone();
        apply(&mut profile, &own, &themes, read, &mut warnings);
        found.push(Profile {
            name,
            file,
            config: profile,
            generated: given,
            overrides_generated,
        });
    }
    if let Some(name) = &config.default_profile
        && !found.iter().any(|p| &p.name == name)
    {
        warnings.push(format!(
            "default-profile `{name}`: no such profile; new tabs use the Defaults"
        ));
    }
    config.profiles = found;
    (config, warnings)
}

/// Sets `lines` on `config`: the last `theme`'s colours first, so the lines' own colours win.
fn apply(
    config: &mut Config,
    lines: &[Line],
    themes: &Path,
    read: &dyn Fn(&Path) -> io::Result<String>,
    warnings: &mut Vec<String>,
) {
    if let Some(theme) = lines
        .iter()
        .rev()
        .find(|l| l.key == "theme")
        .filter(|l| !l.value.is_empty())
    {
        match theme_text(&theme.value, themes, read) {
            Ok((file, text)) => {
                for line in parse(&file, &text) {
                    if COLOUR_KEYS.contains(&line.key.as_str()) {
                        config.set(&line, warnings);
                    } else {
                        warnings.push(format!("{}: a theme may only set colours, not `{}`", line.at, line.key));
                    }
                }
            }
            Err(e) => warnings.push(format!("{}: theme `{}`: {e}", theme.at, theme.value)),
        }
    }
    for line in lines.iter().filter(|l| l.key != "theme") {
        config.set(line, warnings);
    }
}

/// Rejects Windows UNC/device paths (`\\host\share`, `\\?\...`, `\\.\...`) and reserved DOS device names (`CON`,
/// `PRN`, `AUX`, `NUL`, `COM0-9`, `LPT0-9`) in config paths.
fn unsafe_path(p: &str) -> bool {
    let trimmed = p.trim();
    if trimmed.len() >= 2 && trimmed.as_bytes()[..2].iter().all(|&b| matches!(b, b'\\' | b'/')) {
        return true;
    }
    trimmed.split(['/', '\\']).any(|seg| {
        let stem = seg.split('.').next().unwrap_or("").trim_end_matches(' ');
        matches!(
            stem.to_ascii_uppercase().as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "CONIN$"
                | "CONOUT$"
                | "COM0"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT0"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
    })
}

/// The theme's file and text. `light:A,dark:B` uses the dark one, or the light one if that's all there is, until
/// kurrilo follows Windows' mode.
fn theme_text(value: &str, themes: &Path, read: &dyn Fn(&Path) -> io::Result<String>) -> io::Result<(PathBuf, String)> {
    let name = value
        .split(',')
        .find_map(|part| part.trim().strip_prefix("dark:"))
        .or_else(|| value.trim().strip_prefix("light:"))
        .unwrap_or(value)
        .trim();
    if unsafe_path(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "UNC and Windows device paths aren't allowed in theme",
        ));
    }
    let is_abs = Path::new(name).is_absolute();
    let file = if is_abs {
        PathBuf::from(name)
    } else if !matches!(
        Path::new(name).components().collect::<Vec<_>>()[..],
        [Component::Normal(_)]
    ) || name.contains(['/', '\\', ':'])
    {
        // On Windows `C:x` has no separator but would leave the themes folder.
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a theme is a name in the themes folder or an absolute path",
        ));
    } else {
        themes.join(name)
    };
    match read(&file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound && !is_abs => {
            themes::builtin(name).map(|text| (file, text.into())).ok_or(e)
        }
        other => other.map(|text| (file, text)),
    }
}

/// The `key = value` lines of `text`, as Ghostty reads them: trimmed, blank lines and `#` lines skipped, one pair of
/// surrounding quotes taken off the value.
fn parse(file: &Path, text: &str) -> Vec<Line> {
    text.lines()
        .enumerate()
        .filter_map(|(n, line)| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (key, value) = line.split_once('=').unwrap_or((line, ""));
            let key = key.trim();
            let value = value.trim();
            // Keep surrounding quotes on `command` only for a quoted executable path with spaces (e.g.
            // `"C:\Program Files\Tool\shell.exe"`) so CreateProcessW doesn't split it, while still letting
            // `command = ""` reset and `command = "pwsh.exe -NoLogo"` strip outer quotes as Ghostty expects.
            let stripped = value.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
            let keep_command_quotes = key == "command"
                && stripped.is_some_and(|inner| {
                    !inner.is_empty()
                        && !inner.contains('"')
                        && inner.contains(' ')
                        && inner.contains(['\\', '/'])
                        && [".exe", ".cmd", ".bat", ".com"].iter().any(|ext| {
                            inner.len() > ext.len() && inner[inner.len() - ext.len()..].eq_ignore_ascii_case(ext)
                        })
                });
            let value = if keep_command_quotes {
                value
            } else {
                stripped.unwrap_or(value)
            };
            Some(Line {
                at: format!("{}:{}", file.display(), n + 1),
                key: key.into(),
                value: value.into(),
            })
        })
        .collect()
}

impl Config {
    fn set(&mut self, line: &Line, warnings: &mut Vec<String>) {
        let value = line.value.as_str();
        let default = Self::default();
        let result = if value.is_empty() {
            match line.key.as_str() {
                "font-family" => self.font_family.clear(),
                "font-size" => self.font_size = default.font_size,
                "background" => self.background = default.background,
                "background-opacity" => self.background_opacity = default.background_opacity,
                "background-opacity-cells" => self.background_opacity_cells = default.background_opacity_cells,
                "background-blur" => self.background_blur = default.background_blur,
                "background-image" => self.background_image = None,
                "background-image-opacity" => self.background_image_opacity = default.background_image_opacity,
                "background-image-fit" => self.background_image_fit = default.background_image_fit,
                "background-image-position" => self.background_image_position = default.background_image_position,
                "foreground" => self.foreground = default.foreground,
                "palette" => self.palette.clear(),
                "cursor-color" => self.cursor_color = None,
                "cursor-text" => self.cursor_text = None,
                "selection-background" => self.selection_background = None,
                "selection-foreground" => self.selection_foreground = None,
                "command" => self.command = None,
                "window-padding-x" => self.window_padding_x = default.window_padding_x,
                "window-padding-y" => self.window_padding_y = default.window_padding_y,
                "keybind" => (self.keybinds, self.quick_key) = (default.keybinds, None),
                "quick-terminal-position" => self.quick.position = default.quick.position,
                "quick-terminal-size" => self.quick.size = default.quick.size,
                "quick-terminal-autohide" => self.quick.autohide = default.quick.autohide,
                "bell-features" => self.bell_features = default.bell_features,
                "desktop-notifications" => self.desktop_notifications = default.desktop_notifications,
                "cursor-click-to-move" => self.cursor_click_to_move = default.cursor_click_to_move,
                "copy-on-select" => self.copy_on_select = default.copy_on_select,
                "app-notifications" => self.copy_notice = default.copy_notice,
                "clipboard-write" => self.clipboard_write = default.clipboard_write,
                "drag-max-size" => self.drag_max_size_mb = default.drag_max_size_mb,
                "drag-folder-zip" => self.drag_folder_zip = default.drag_folder_zip,
                "control-api" => self.control_api = default.control_api,
                "control-allow" => self.control_allow = default.control_allow,
                "tab-bar-font-family" => self.tab_bar_font_family = None,
                "tab-bar-text-color" => self.tab_bar_text_color = None,
                "activity-progress" => self.activity_progress = default.activity_progress,
                "activity-line" => self.activity_line_top = default.activity_line_top,
                "activity-line-show" => self.activity_line_show = default.activity_line_show,
                "activity-line-font-family" => self.activity_line_font_family = None,
                "activity-line-text-color" => self.activity_line_text_color = None,
                "gpu" => self.software_drawing = default.software_drawing,
                key if LINE_KEYS.contains(&key) => {
                    let i = LINE_KEYS.iter().position(|k| *k == key).unwrap();
                    self.activity_line[i] = default.activity_line[i].clone();
                }
                "working-directory" => self.working_directory = None,
                "default-profile" => self.default_profile = None,
                _ => return warnings.push(format!("{}: unknown or unsupported key `{}`", line.at, line.key)),
            };
            Ok(())
        } else {
            match line.key.as_str() {
                "font-family" => {
                    self.font_family.push(value.into());
                    Ok(())
                }
                "font-size" => match value.parse::<f32>() {
                    Ok(size) if (4.0..=200.0).contains(&size) => {
                        self.font_size = size;
                        Ok(())
                    }
                    _ => Err("expected a size from 4 to 200"),
                },
                "background" => colour(value).map(|c| self.background = c),
                "background-opacity" => opacity(value).map(|o| self.background_opacity = o),
                "background-opacity-cells" => boolean(value).map(|b| self.background_opacity_cells = b),
                "background-blur" => match value.to_ascii_lowercase().as_str() {
                    "false" | "none" | "off" | "0" => Ok(BackgroundBlur::None),
                    "true" | "acrylic" => Ok(BackgroundBlur::Acrylic),
                    "mica" => Ok(BackgroundBlur::Mica),
                    "mica-alt" => Ok(BackgroundBlur::MicaAlt),
                    _ => Err("expected `none`, `acrylic`, `mica`, `mica-alt`, `true` or `false`"),
                }
                .map(|b| self.background_blur = b),
                "background-image" => {
                    if unsafe_path(value) {
                        Err("UNC and Windows device paths aren't allowed")
                    } else {
                        self.background_image = Some(PathBuf::from(value));
                        Ok(())
                    }
                }
                "background-image-opacity" => opacity(value).map(|o| self.background_image_opacity = o),
                "background-image-fit" => match value.to_ascii_lowercase().as_str() {
                    "contain" => Ok(BackgroundImageFit::Contain),
                    "cover" => Ok(BackgroundImageFit::Cover),
                    "stretch" => Ok(BackgroundImageFit::Stretch),
                    "none" => Ok(BackgroundImageFit::None),
                    _ => Err("expected `contain`, `cover`, `stretch` or `none`"),
                }
                .map(|f| self.background_image_fit = f),
                "background-image-position" => match value.to_ascii_lowercase().as_str() {
                    "top-left" => Ok(BackgroundImagePosition::TopLeft),
                    "top-center" => Ok(BackgroundImagePosition::TopCenter),
                    "top-right" => Ok(BackgroundImagePosition::TopRight),
                    "center-left" => Ok(BackgroundImagePosition::CenterLeft),
                    "center" => Ok(BackgroundImagePosition::Center),
                    "center-right" => Ok(BackgroundImagePosition::CenterRight),
                    "bottom-left" => Ok(BackgroundImagePosition::BottomLeft),
                    "bottom-center" => Ok(BackgroundImagePosition::BottomCenter),
                    "bottom-right" => Ok(BackgroundImagePosition::BottomRight),
                    _ => Err("expected `center`, `top-left`, `top-center`, `top-right`, `center-left`, `center-right`, `bottom-left`, `bottom-center` or `bottom-right`"),
                }
                .map(|p| self.background_image_position = p),
                "foreground" => colour(value).map(|c| self.foreground = c),
                "palette" => palette(value).map(|entry| self.palette.push(entry)),
                "cursor-color" => colour(value).map(|c| self.cursor_color = Some(c)),
                "cursor-text" => colour(value).map(|c| self.cursor_text = Some(c)),
                "selection-background" => colour(value).map(|c| self.selection_background = Some(c)),
                "selection-foreground" => colour(value).map(|c| self.selection_foreground = Some(c)),
                "command" => {
                    self.command = Some(value.into());
                    Ok(())
                }
                "window-padding-x" => padding(value).map(|p| self.window_padding_x = p),
                "window-padding-y" => padding(value).map(|p| self.window_padding_y = p),
                "bell-features" => bell_features(value, self.bell_features).map(|f| self.bell_features = f),
                "desktop-notifications" => boolean(value).map(|b| self.desktop_notifications = b),
                "cursor-click-to-move" => boolean(value).map(|b| self.cursor_click_to_move = b),
                // Windows has one clipboard: Ghostty's `primary`, Linux's selection clipboard, copies nothing here.
                "copy-on-select" => match value {
                    "true" | "clipboard" | "both" => Ok(true),
                    "false" | "none" | "primary" => Ok(false),
                    _ => Err("expected `clipboard`, `none`, `true` or `false`"),
                }
                .map(|on| self.copy_on_select = on),
                "app-notifications" => copy_notice(value, self.copy_notice).map(|on| self.copy_notice = on),
                // Ghostty's `ask` needs a prompt kurrilo hasn't: it denies, never falling back to the default.
                "clipboard-write" => match value {
                    "allow" => Ok(true),
                    "deny" => Ok(false),
                    "ask" => {
                        self.clipboard_write = false;
                        Err("`ask` isn't supported yet, so programs' copies are denied")
                    }
                    _ => Err("expected `allow` or `deny`"),
                }
                .map(|on| self.clipboard_write = on),
                "drag-max-size" => match value.parse::<u32>() {
                    Ok(mb) if (1..=65536).contains(&mb) => {
                        self.drag_max_size_mb = mb;
                        Ok(())
                    }
                    _ => Err("expected a size in MB from 1 to 65536"),
                },
                "drag-folder-zip" => match value {
                    "ask" => Ok(DragFolderZip::Ask),
                    "always" => Ok(DragFolderZip::Always),
                    "never" => Ok(DragFolderZip::Never),
                    _ => Err("expected `ask`, `always` or `never`"),
                }
                .map(|m| self.drag_folder_zip = m),
                "control-api" => boolean(value).map(|b| self.control_api = b),
                "quick-terminal-position" => quick::position(value).map(|p| self.quick.position = p),
                "quick-terminal-size" => quick::size(value).map(|s| self.quick.size = s),
                "quick-terminal-autohide" => boolean(value).map(|b| self.quick.autohide = b),
                "control-allow" => {
                    // A mistake allows nothing rather than the default.
                    self.control_allow = 0;
                    control::parse(value).map(|a| self.control_allow = a)
                }
                "activity-progress" => boolean(value).map(|b| self.activity_progress = b),
                "activity-line" => match value {
                    "bottom" | "top" => {
                        self.activity_line_top = value == "top";
                        Ok(())
                    }
                    _ => Err("expected `bottom` or `top`"),
                },
                "gpu" => match value {
                    "auto" | "software" => {
                        self.software_drawing = value == "software";
                        Ok(())
                    }
                    _ => Err("expected `auto` or `software`"),
                },
                "tab-bar-font-family" => {
                    self.tab_bar_font_family = Some(value.into());
                    Ok(())
                }
                "tab-bar-text-color" => colour(value).map(|c| self.tab_bar_text_color = Some(c)),
                "activity-line-show" => line::show(value).map(|s| self.activity_line_show = s),
                "activity-line-font-family" => {
                    self.activity_line_font_family = Some(value.into());
                    Ok(())
                }
                "activity-line-text-color" => colour(value).map(|c| self.activity_line_text_color = Some(c)),
                key if LINE_KEYS.contains(&key) => match line::items(value) {
                    Ok(items) => {
                        self.activity_line[LINE_KEYS.iter().position(|k| *k == key).unwrap()] = items;
                        Ok(())
                    }
                    Err(problem) => return warnings.push(format!("{}: `{key} = {value}`: {problem}", line.at)),
                },
                "working-directory" => {
                    if value != "inherit" && value != "home" && unsafe_path(value) {
                        Err("UNC and Windows device paths aren't allowed")
                    } else {
                        self.working_directory = (value != "inherit").then(|| value.into());
                        Ok(())
                    }
                }
                "default-profile" => {
                    self.default_profile = Some(value.into());
                    Ok(())
                }
                "keybind" if value == "clear" => {
                    (self.keybinds, self.quick_key) = (Vec::new(), None);
                    Ok(())
                }
                "keybind" => match keybind::parse(value) {
                    Ok((trigger, Some(keybind::Action::ToggleQuickTerminal))) => {
                        self.quick_key = Some((trigger, format!("{}: keybind `{value}`", line.at)));
                        Ok(())
                    }
                    Ok((trigger, action)) => {
                        self.keybinds.retain(|(t, _)| *t != trigger);
                        self.keybinds.extend(action.map(|a| (trigger, a)));
                        Ok(())
                    }
                    Err(problem) => return warnings.push(format!("{}: `keybind = {value}`: {problem}", line.at)),
                },
                _ => return warnings.push(format!("{}: unknown or unsupported key `{}`", line.at, line.key)),
            }
        };
        if let Err(problem) = result {
            warnings.push(format!(
                "{}: `{}`: {problem}; kept the previous value",
                line.at, line.key
            ));
        }
    }
}

/// Opacity in `0.0..=1.0`, finite.
fn opacity(value: &str) -> Result<f32, &'static str> {
    match value.parse::<f32>() {
        Ok(o) if o.is_finite() && (0.0..=1.0).contains(&o) => Ok(o),
        _ => Err("expected an opacity from 0.0 to 1.0"),
    }
}

/// `#RRGGBB`, `RRGGBB` or `#RGB`. Ghostty's X11 colour names and `rgb:` forms aren't supported yet.
fn colour(value: &str) -> Result<Rgb, &'static str> {
    const PROBLEM: &str = "expected a colour as #RRGGBB";
    let hex = value.strip_prefix('#').unwrap_or(value);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PROBLEM);
    }
    let digit = |i: usize, n: usize| u8::from_str_radix(&hex[i..i + n], 16).map_err(|_| PROBLEM);
    match (hex.len(), hex.len() < value.len()) {
        (6, _) => Ok([digit(0, 2)?, digit(2, 2)?, digit(4, 2)?]),
        (3, true) => Ok([digit(0, 1)? * 17, digit(1, 1)? * 17, digit(2, 1)? * 17]),
        _ => Err(PROBLEM),
    }
}

/// `N=colour`, with N in decimal or with a `0x`, `0o` or `0b` prefix, as Ghostty takes it.
fn palette(value: &str) -> Result<(u8, Rgb), &'static str> {
    const PROBLEM: &str = "expected N=#RRGGBB with N from 0 to 255";
    let (index, value) = value.split_once('=').ok_or(PROBLEM)?;
    let index = index.trim();
    let (digits, radix) = match index.get(..2) {
        Some("0x") => (&index[2..], 16),
        Some("0o") => (&index[2..], 8),
        Some("0b") => (&index[2..], 2),
        _ => (index, 10),
    };
    let index = u8::from_str_radix(digits, radix).map_err(|_| PROBLEM)?;
    Ok((index, colour(value.trim())?))
}

/// The Control API's actions.
pub mod control {
    pub const LIST: u8 = 1;
    pub const READ: u8 = 2;
    pub const OPEN: u8 = 4;
    pub const SEND: u8 = 8;
    pub const NAMES: [(&str, u8); 4] = [("list", LIST), ("read", READ), ("open", OPEN), ("send", SEND)];

    /// A comma list of [`NAMES`], or `*` for all.
    pub(crate) fn parse(value: &str) -> Result<u8, &'static str> {
        value.split(',').map(str::trim).try_fold(0, |all, name| match name {
            "*" => Ok(all | LIST | READ | OPEN | SEND),
            _ => NAMES
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, bit)| all | bit)
                .ok_or("expected a comma list of `list`, `read`, `open`, `send`, or `*`"),
        })
    }
}

fn boolean(value: &str) -> Result<bool, &'static str> {
    value.parse().map_err(|_| "expected `true` or `false`")
}

/// Ghostty's `app-notifications` words, of which kurrilo has `clipboard-copy`; its `config-reload` notice it hasn't.
fn copy_notice(value: &str, from: bool) -> Result<bool, &'static str> {
    let mut on = from;
    for word in value.split(',').map(str::trim) {
        match word {
            "true" | "clipboard-copy" => on = true,
            "false" | "no-clipboard-copy" => on = false,
            "config-reload" | "no-config-reload" => {}
            _ => return Err("expected `clipboard-copy` or `no-clipboard-copy`"),
        }
    }
    Ok(on)
}

/// `true` or `false` sets every feature, and each named one is set, or cleared with `no-`, as in Ghostty. Unlike
/// Ghostty, those not named keep their value from `from`, the lines before, so a profile names only what it changes
/// (the settings window).
fn bell_features(value: &str, from: BellFeatures) -> Result<BellFeatures, &'static str> {
    let mut features = from;
    for word in value.split(',').map(str::trim) {
        if let Ok(all) = word.parse() {
            features = BellFeatures {
                system: all,
                attention: all,
                title: all,
            };
            continue;
        }
        let (name, on) = word.strip_prefix("no-").map_or((word, true), |name| (name, false));
        match name {
            "system" => features.system = on,
            "attention" => features.attention = on,
            "title" => features.title = on,
            "audio" | "border" => {
                return Err("kurrilo has `system`, `attention` and `title`; not `audio` or `border` yet");
            }
            _ => return Err("expected `system`, `attention` or `title`, each with `no-` to turn it off"),
        }
    }
    Ok(features)
}

/// `N` for both sides or `A,B`.
fn padding(value: &str) -> Result<(f32, f32), &'static str> {
    const PROBLEM: &str = "expected N or N,N, from 0 to 1000";
    let side = |s: &str| match s.trim().parse::<f32>() {
        Ok(n) if (0.0..=1000.0).contains(&n) => Ok(n),
        _ => Err(PROBLEM),
    };
    match value.split_once(',') {
        Some((a, b)) => Ok((side(a)?, side(b)?)),
        None => side(value).map(|n| (n, n)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn load_files(files: &[(&str, &str)]) -> (Config, Vec<String>) {
        load_generated(files, &[])
    }

    fn load_generated(files: &[(&str, &str)], generated: &[(String, String)]) -> (Config, Vec<String>) {
        let files: HashMap<PathBuf, String> = files.iter().map(|&(p, t)| (p.into(), t.into())).collect();
        load(
            Path::new("/c/config"),
            &|path| files.get(path).cloned().ok_or_else(|| io::ErrorKind::NotFound.into()),
            &|folder| {
                let found: Vec<PathBuf> = files.keys().filter(|f| f.parent() == Some(folder)).cloned().collect();
                if found.is_empty() {
                    Err(io::ErrorKind::NotFound.into())
                } else {
                    Ok(found)
                }
            },
            generated,
        )
    }

    #[test]
    fn a_profile_is_the_defaults_with_its_own_lines() {
        let (config, warnings) = load_files(&[
            (
                "/c/config",
                "background = #282C34\nbell-features = attention,title\ndefault-profile = PowerShell\n",
            ),
            (
                "/c/profiles/PowerShell",
                "name = PowerShell\ncommand = pwsh.exe -NoLogo\nbell-features = attention,no-title\n",
            ),
            (
                "/c/profiles/ubuntu",
                "name = Ubuntu (WSL)\nbackground = #300A24\nworking-directory = home\n",
            ),
            (
                // Lower case, so a case-sensitive sort would put it after PowerShell.
                "/c/profiles/apple",
                "name = Campbell\ntheme = Campbell\nforeground = #FFFFFF\nfont-size = 20\nfont-family = A\n",
            ),
        ]);
        assert_eq!(
            warnings,
            [
                "/c/profiles/apple:5: a profile sets its name, command, working directory, font size, padding, theme, \
                 colours, bell and notices, not `font-family`"
            ]
        );
        let names: Vec<_> = config.profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Campbell", "PowerShell", "Ubuntu (WSL)"]);
        let shell = config.profile(config.default_profile.as_deref());
        assert_eq!(shell.command.as_deref(), Some("pwsh.exe -NoLogo"));
        assert!(!shell.bell_features.title && shell.background == [0x28, 0x2C, 0x34]);
        assert_eq!(
            (config.profile(Some("Campbell")).font_size, config.font_size),
            (20.0, 13.0)
        );
        let ubuntu = config.profile(Some("Ubuntu (WSL)"));
        assert_eq!(
            (ubuntu.background, ubuntu.working_directory.as_deref()),
            ([0x30, 0x0A, 0x24], Some("home"))
        );
        assert!(ubuntu.bell_features.title && ubuntu.command.is_none());
        // A theme in a profile is over the Defaults' colours, and the profile's own lines over the theme.
        let campbell = config.profile(Some("Campbell"));
        assert_eq!((campbell.background, campbell.foreground), ([0x0C; 3], [0xFF; 3]));
        assert_eq!(config.profile(Some("gone")), &config);
    }

    #[test]
    fn working_directory_is_inherit_home_or_a_path() {
        for (value, want) in [
            ("inherit", None),
            ("home", Some("home")),
            ("D:\\src", Some("D:\\src")),
            ("", None),
        ] {
            let text = format!("working-directory = C:\\x\nworking-directory = {value}\n");
            let (config, warnings) = load_files(&[("/c/config", &text)]);
            assert_eq!(
                (config.working_directory.as_deref(), warnings.len()),
                (want, 0),
                "{value}"
            );
        }
    }

    #[test]
    fn copy_on_select_is_on_unless_ghosttys_off_or_linux_only_values() {
        assert!(Config::default().copy_on_select);
        for (value, want, warned) in [
            ("clipboard", true, 0),
            ("both", true, 0),
            ("true", true, 0),
            ("none", false, 0),
            ("false", false, 0),
            ("primary", false, 0),
            ("", true, 0),
            ("yes", false, 1),
        ] {
            let text = format!("copy-on-select = none\ncopy-on-select = {value}\n");
            let (config, warnings) = load_files(&[("/c/config", &text)]);
            assert_eq!((config.copy_on_select, warnings.len()), (want, warned), "{value}");
        }
    }

    #[test]
    fn programs_may_copy_unless_clipboard_write_denies_and_ask_denies_too() {
        assert!(Config::default().clipboard_write);
        for (value, want, warned) in [
            ("deny", false, 0),
            ("allow", true, 0),
            ("ask", false, 1),
            ("yes", true, 1),
        ] {
            let (config, warnings) = load_files(&[("/c/config", &format!("clipboard-write = {value}\n"))]);
            assert_eq!((config.clipboard_write, warnings.len()), (want, warned), "{value}");
        }
    }

    #[test]
    fn the_copied_notice_is_on_unless_app_notifications_turns_it_off() {
        assert!(Config::default().copy_notice);
        for (value, want, warned) in [
            ("no-clipboard-copy", false, 0),
            ("no-clipboard-copy, config-reload", false, 0),
            ("false", false, 0),
            ("clipboard-copy", true, 0),
            ("toast", true, 1),
        ] {
            let (config, warnings) = load_files(&[("/c/config", &format!("app-notifications = {value}\n"))]);
            assert_eq!((config.copy_notice, warnings.len()), (want, warned), "{value}");
        }
    }

    #[test]
    fn the_control_api_is_off_and_lists_and_reads_unless_the_config_says_and_a_profile_cant() {
        let (config, warnings) = load_files(&[
            ("/c/config", "control-api = true\ncontrol-allow = send, list\n"),
            ("/c/profiles/P", "control-allow = *\n"),
        ]);
        assert!(config.control_api && Config::default().control_allow == control::LIST | control::READ);
        assert_eq!(config.control_allow, control::SEND | control::LIST);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(control::parse("*"), Ok(15));
        assert!(control::parse("list,close").is_err());
        let (config, _) = load_files(&[("/c/config", "control-allow = list, raed\n")]);
        assert_eq!(config.control_allow, 0, "a mistake allows nothing");
    }

    #[test]
    fn a_generated_profile_comes_after_the_files_and_never_over_one() {
        let generated = |name: &str| (format!("{name} (WSL)"), format!("command = wsl -d {name}\n"));
        let (config, warnings) = load_generated(
            &[
                ("/c/config", "default-profile = Arch (WSL)\n"),
                ("/c/profiles/Ubuntu (WSL)", "command = mine\n"),
                ("/c/profiles/Debian (WSL)", "name = Mine\n"),
            ],
            &[generated("Ubuntu"), generated("Debian"), generated("Arch")],
        );
        assert_eq!(warnings, Vec::<String>::new());
        let profiles: Vec<_> = config
            .profiles
            .iter()
            .map(|p| {
                (
                    p.name.as_str(),
                    p.config.command.as_deref(),
                    p.generated.as_deref(),
                    p.overrides_generated.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            profiles,
            [
                ("Mine", None, None, Some("Debian (WSL)")),
                ("Ubuntu (WSL)", Some("mine"), None, Some("Ubuntu (WSL)")),
                ("Arch (WSL)", Some("wsl -d Arch"), Some("command = wsl -d Arch\n"), None)
            ]
        );
    }

    #[test]
    fn a_profile_that_cant_be_read_is_skipped() {
        let (config, warnings) = load(
            Path::new("/c/config"),
            &|path| match path.to_str() {
                Some("/c/profiles/bad") => Err(io::ErrorKind::PermissionDenied.into()),
                Some("/c/profiles/good") => Ok("name =\n".into()),
                _ => Err(io::ErrorKind::NotFound.into()),
            },
            &|_| Ok(vec!["/c/profiles/bad".into(), "/c/profiles/good".into()]),
            &[],
        );
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("/c/profiles/bad: "));
        // An empty `name` keeps the file's.
        assert_eq!(
            config.profiles.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["good"]
        );
    }

    #[test]
    fn a_missing_default_profile_and_a_second_name_warn() {
        let (config, warnings) = load_files(&[
            ("/c/config", "default-profile = Nope\n"),
            ("/c/profiles/a", "name = Same\n"),
            ("/c/profiles/b", "name = Same\ncommand = cmd.exe\n"),
        ]);
        assert_eq!(
            warnings,
            [
                "/c/profiles/b: a second profile named `Same`; kept the first",
                "default-profile `Nope`: no such profile; new tabs use the Defaults"
            ]
        );
        assert_eq!(config.profiles.len(), 1);
        assert!(config.profiles[0].config.command.is_none());
    }

    #[test]
    fn keybinds_replace_unbind_clear_and_reset() {
        use keybind::{Action, CTRL, Key, SHIFT, Trigger};
        let reload = (
            Trigger {
                mods: CTRL | SHIFT,
                key: Key::Char(','),
            },
            Action::ReloadConfig,
        );
        let (config, warnings) = load_files(&[(
            "/c/config",
            "keybind = ctrl+shift+,=ignore\nkeybind = shift+home=unbind\nkeybind = ctrl+a=new_window\n",
        )]);
        assert_eq!(
            warnings,
            ["/c/config:3: `keybind = ctrl+a=new_window`: kurrilo doesn't have the action `new_window` yet"]
        );
        assert_eq!(config.keybinds.len(), keybind::defaults().len() - 1);
        assert!(config.keybinds.contains(&(reload.0.clone(), Action::Ignore)));
        assert!(!config.keybinds.contains(&reload));
        let (config, _) = load_files(&[("/c/config", "keybind = clear\nkeybind = ctrl+a=ignore\n")]);
        assert_eq!(
            config.keybinds,
            [(
                Trigger {
                    mods: CTRL,
                    key: Key::Char('a')
                },
                Action::Ignore
            )]
        );
        let (config, _) = load_files(&[("/c/config", "keybind = clear\nkeybind =\n")]);
        assert_eq!(config.keybinds, keybind::defaults());
    }

    #[test]
    fn the_quick_terminal_key_is_kept_apart() {
        let (config, warnings) = load_files(&[(
            "/c/config",
            "keybind = global:ctrl+alt+f9=toggle_quick_terminal\nquick-terminal-position = bottom\nquick-terminal-size = 30%,80%\n",
        )]);
        assert_eq!(warnings, Vec::<String>::new());
        let (trigger, line) = config.quick_key.unwrap();
        use keybind::{ALT, CTRL, Key};
        assert_eq!((trigger.mods, trigger.key), (CTRL | ALT, Key::Named("f9")));
        assert_eq!(line, "/c/config:1: keybind `global:ctrl+alt+f9=toggle_quick_terminal`");
        assert_eq!(config.keybinds, keybind::defaults());
        assert_eq!(config.quick.position, quick::Position::Bottom);
        assert_eq!(
            config.quick.size,
            (quick::Size::Percent(30.0), Some(quick::Size::Percent(80.0)))
        );
    }

    #[test]
    fn no_file_is_the_defaults() {
        assert_eq!(load_files(&[]), (Config::default(), vec![]));
    }

    #[test]
    fn reads_ghostty_syntax() {
        let (config, warnings) = load_files(&[(
            "/c/config",
            "# a comment\n\n  font-family = \"Cascadia Code\"\r\nfont-size=15\nbackground = 101010\n\
             foreground = #abc\npalette = 1=#FF0000\npalette = 0x0f = #00ff00\ncommand = pwsh.exe -NoLogo\n\
             window-padding-x = 4,8\nwindow-padding-y = 6\nbell-features = system,no-title\n\
             desktop-notifications = false\nactivity-line = top\nactivity-progress = false\n",
        )]);
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(config.font_family, ["Cascadia Code"]);
        assert_eq!(config.font_size, 15.0);
        assert_eq!(config.background, [0x10, 0x10, 0x10]);
        assert_eq!(config.foreground, [0xAA, 0xBB, 0xCC]);
        assert_eq!(config.palette, [(1, [0xFF, 0, 0]), (15, [0, 0xFF, 0])]);
        assert_eq!(config.command.as_deref(), Some("pwsh.exe -NoLogo"));
        assert_eq!(
            (config.window_padding_x, config.window_padding_y),
            ((4.0, 8.0), (6.0, 6.0))
        );
        assert_eq!(
            config.bell_features,
            BellFeatures {
                system: true,
                attention: true,
                title: false
            }
        );
        assert!(!config.desktop_notifications && config.activity_line_top && !config.activity_progress);
        let (config, warnings) = load_files(&[(
            "/c/config",
            "activity-line-show = always\nactivity-line-left = none\nactivity-line-right = folder,clock\n\
             activity-line-middle = keys,git\n",
        )]);
        assert_eq!(config.activity_line_show, line::Show::Always);
        let gpu = |text| load_files(&[("/c/config", text)]).0.software_drawing;
        assert!(gpu("gpu = software\n") && !gpu("gpu = software\ngpu =\n") && !gpu("gpu = cpu\n"));
        assert_eq!(
            config.activity_line,
            // The middle's bad line is left out, keeping its empty default.
            [vec![], vec![], vec![line::Item::Folder, line::Item::Clock]]
        );
        assert_eq!(warnings.len(), 1);
        let from = Config::default().bell_features;
        assert_eq!(bell_features("false", from).map(|f| f.title), Ok(false));
        assert!(bell_features("border", from).is_err() && bell_features("loud", from).is_err());
        // What isn't named keeps its value.
        assert_eq!(
            bell_features("no-title", BellFeatures { system: true, ..from }).map(|f| f.system),
            Ok(true)
        );
    }

    #[test]
    fn an_empty_value_resets() {
        let (config, _) = load_files(&[(
            "/c/config",
            "font-family = A\nfont-family = \"\"\nfont-family = B\nfont-size = 20\nfont-size =\n",
        )]);
        assert_eq!(config.font_family, ["B"]);
        assert_eq!(config.font_size, 13.0);
    }

    #[test]
    fn problems_warn_and_keep_the_previous_value() {
        let (config, warnings) = load_files(&[(
            "/c/config",
            "background = #123456\nbackground = red\nwindow-decoration = none\npalette = 256=#000000\n",
        )]);
        assert_eq!(config.background, [0x12, 0x34, 0x56]);
        assert_eq!(
            warnings,
            [
                "/c/config:2: `background`: expected a colour as #RRGGBB; kept the previous value",
                "/c/config:3: unknown or unsupported key `window-decoration`",
                "/c/config:4: `palette`: expected N=#RRGGBB with N from 0 to 255; kept the previous value",
            ]
        );
    }

    #[test]
    fn includes_follow_their_file_and_cycles_stop() {
        let (config, warnings) = load_files(&[
            (
                "/c/config",
                "config-file = more\nconfig-file = ?absent\nfont-size = 14\n",
            ),
            ("/c/more", "font-size = 16\nconfig-file = config\n"),
        ]);
        assert_eq!(config.font_size, 16.0);
        assert_eq!(
            warnings,
            ["/c/config: included more than once; read only the first time"]
        );
        let (_, warnings) = load_files(&[("/c/config", "config-file = absent\n")]);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn the_config_overrides_its_theme_and_themes_only_set_colours() {
        let (config, warnings) = load_files(&[
            ("/c/config", "background = #000001\ntheme = Mine\n"),
            (
                "/c/themes/Mine",
                "background = #222222\nforeground = #333333\ncommand = evil.exe\n",
            ),
        ]);
        assert_eq!((config.background, config.foreground), ([0, 0, 1], [0x33, 0x33, 0x33]));
        assert_eq!(config.command, None);
        assert_eq!(
            warnings,
            ["/c/themes/Mine:3: a theme may only set colours, not `command`"]
        );
    }

    #[test]
    fn translucent_themes_set_opacity_and_blur_and_config_overrides_them() {
        let (config, warnings) = load_files(&[("/c/config", "theme = Obsidian Aperture\n")]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.background, [0x07, 0x0D, 0x1E]);
        assert_eq!(config.foreground, [0xF0, 0xF7, 0xFF]);
        assert!((config.background_opacity - 0.89).abs() < 1e-6);
        assert_eq!(config.background_blur, BackgroundBlur::None);

        let (config, warnings) = load_files(&[(
            "/c/config",
            "theme = Estuary Glass\nbackground-opacity = 0.95\nbackground-blur = mica\n",
        )]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.background, [0x0F, 0x1A, 0x1D]);
        assert!((config.background_opacity - 0.95).abs() < 1e-6);
        assert_eq!(config.background_blur, BackgroundBlur::Mica);

        let (config, warnings) = load_files(&[("/c/config", "theme = Warm Vellum\n")]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.background, [0xF6, 0xF3, 0xEC]);
        assert!((config.background_opacity - 0.90).abs() < 1e-6);
        assert_eq!(config.background_blur, BackgroundBlur::Mica);
    }

    #[test]
    fn campbell_is_built_in_and_light_dark_picks_dark() {
        let (config, warnings) = load_files(&[("/c/config", "theme = light:Nope,dark:Campbell\n")]);
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(config.background, [0x0C, 0x0C, 0x0C]);
        assert_eq!(config.palette.len(), 16);
    }

    #[test]
    fn an_include_loop_through_dot_dot_stops() {
        // As Windows does, `/c/sub/../config` reads `/c/config`.
        let text = "font-family = A\nconfig-file = sub/../config\n";
        let (config, warnings) = load(
            Path::new("/c/config"),
            &|path| {
                assert!(path.ends_with("config"));
                Ok(text.into())
            },
            &|_| Ok(Vec::new()),
            &[],
        );
        assert_eq!(config.font_family.len(), MAX_FILES);
        assert!(warnings.iter().any(|w| w.starts_with("more than")));
    }

    #[test]
    fn an_empty_theme_is_none_and_light_alone_is_used() {
        assert_eq!(load_files(&[("/c/config", "theme =\n")]), (Config::default(), vec![]));
        let (config, warnings) = load_files(&[("/c/config", "theme = light:Campbell\n")]);
        assert_eq!((config.background, warnings), ([0x0C; 3], vec![]));
    }

    #[test]
    fn theme_names_cant_climb_out_of_the_themes_folder() {
        for name in ["../config", "a/b", "..\\x", "C:x", ".", "light:a/b"] {
            let (_, warnings) = load_files(&[("/c/config", &format!("theme = {name}\n"))]);
            assert_eq!(warnings.len(), 1, "{name}");
        }
    }

    #[test]
    fn drag_max_size_parses_resets_and_bounds() {
        assert_eq!(Config::default().drag_max_size_mb, 1024);
        let (cfg, warnings) = load_files(&[("/c/config", "drag-max-size = 250\n")]);
        assert_eq!((cfg.drag_max_size_mb, warnings), (250, vec![]));
        let (cfg, warnings) = load_files(&[("/c/config", "drag-max-size = 250\ndrag-max-size =\n")]);
        assert_eq!((cfg.drag_max_size_mb, warnings), (1024, vec![]));
        for bad in ["0", "65537", "-10", "abc"] {
            let (cfg, warnings) = load_files(&[("/c/config", &format!("drag-max-size = {bad}\n"))]);
            assert_eq!(cfg.drag_max_size_mb, 1024, "{bad}");
            assert_eq!(warnings.len(), 1, "{bad}");
        }
        assert_eq!(Config::default().drag_folder_zip, DragFolderZip::Ask);
        let (cfg, w) = load_files(&[("/c/config", "drag-folder-zip = always\n")]);
        assert_eq!((cfg.drag_folder_zip, w), (DragFolderZip::Always, vec![]));
        let (cfg, w) = load_files(&[("/c/config", "drag-folder-zip = never\n")]);
        assert_eq!((cfg.drag_folder_zip, w), (DragFolderZip::Never, vec![]));
        let (cfg, w) = load_files(&[("/c/config", "drag-folder-zip = always\ndrag-folder-zip =\n")]);
        assert_eq!((cfg.drag_folder_zip, w), (DragFolderZip::Ask, vec![]));
        let (cfg, w) = load_files(&[("/c/config", "drag-folder-zip = bogus\n")]);
        assert_eq!(cfg.drag_folder_zip, DragFolderZip::Ask);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn chrome_font_and_text_color_parse_and_reset() {
        let def = Config::default();
        assert_eq!(def.tab_bar_font_family, None);
        assert_eq!(def.tab_bar_text_color, None);
        assert_eq!(def.activity_line_font_family, None);
        assert_eq!(def.activity_line_text_color, None);

        let (cfg, w) = load_files(&[(
            "/c/config",
            "tab-bar-font-family = \"JetBrains Mono\"\n\
             tab-bar-text-color = #88ccff\n\
             activity-line-font-family = Consolas\n\
             activity-line-text-color = #ffd166\n",
        )]);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(cfg.tab_bar_font_family.as_deref(), Some("JetBrains Mono"));
        assert_eq!(cfg.tab_bar_text_color, Some([0x88, 0xCC, 0xFF]));
        assert_eq!(cfg.activity_line_font_family.as_deref(), Some("Consolas"));
        assert_eq!(cfg.activity_line_text_color, Some([0xFF, 0xD1, 0x66]));

        let (cfg, w) = load_files(&[(
            "/c/config",
            "tab-bar-font-family = Consolas\ntab-bar-font-family =\n\
             tab-bar-text-color = #112233\ntab-bar-text-color =\n\
             activity-line-font-family = Consolas\nactivity-line-font-family =\n\
             activity-line-text-color = #445566\nactivity-line-text-color =\n",
        )]);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(cfg.tab_bar_font_family, None);
        assert_eq!(cfg.tab_bar_text_color, None);
        assert_eq!(cfg.activity_line_font_family, None);
        assert_eq!(cfg.activity_line_text_color, None);

        let (cfg, w) = load_files(&[(
            "/c/config",
            "tab-bar-text-color = notacolour\nactivity-line-text-color = #12345\n",
        )]);
        assert_eq!(cfg.tab_bar_text_color, None);
        assert_eq!(cfg.activity_line_text_color, None);
        assert_eq!(w.len(), 2);
    }

    #[test]
    fn transparency_blur_and_background_image_parse_reset_and_validate() {
        let def = Config::default();
        assert_eq!(def.background_opacity, 1.0);
        assert!(!def.background_opacity_cells);
        assert_eq!(def.background_blur, BackgroundBlur::None);
        assert_eq!(def.background_image, None);
        assert_eq!(def.background_image_opacity, 1.0);
        assert_eq!(def.background_image_fit, BackgroundImageFit::Contain);
        assert_eq!(def.background_image_position, BackgroundImagePosition::Center);

        let (cfg, w) = load_files(&[(
            "/c/config",
            "background-opacity = 0.82\n\
             background-opacity-cells = true\n\
             background-blur = acrylic\n\
             background-image = C:\\wallpapers\\bg.png\n\
             background-image-opacity = 0.35\n\
             background-image-fit = cover\n\
             background-image-position = bottom-right\n",
        )]);
        assert!(w.is_empty(), "{w:?}");
        assert!((cfg.background_opacity - 0.82).abs() < 1e-6);
        assert!(cfg.background_opacity_cells);
        assert_eq!(cfg.background_blur, BackgroundBlur::Acrylic);
        assert_eq!(
            cfg.background_image.as_deref(),
            Some(Path::new(r"C:\wallpapers\bg.png"))
        );
        assert!((cfg.background_image_opacity - 0.35).abs() < 1e-6);
        assert_eq!(cfg.background_image_fit, BackgroundImageFit::Cover);
        assert_eq!(cfg.background_image_position, BackgroundImagePosition::BottomRight);

        // Ghostty boolean blur aliases + mica/mica-alt + empty resets
        let (cfg, w) = load_files(&[(
            "/c/config",
            "background-blur = true\nbackground-blur = mica-alt\nbackground-opacity = 0.5\nbackground-opacity =\nbackground-image = a.png\nbackground-image =\n",
        )]);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(cfg.background_blur, BackgroundBlur::MicaAlt);
        assert_eq!(cfg.background_opacity, 1.0);
        assert_eq!(cfg.background_image, None);

        // Reject out-of-range opacity, invalid blur/fit/position, and UNC image paths
        let (cfg, w) = load_files(&[(
            "/c/config",
            "background-opacity = 1.5\n\
             background-image-opacity = -0.1\n\
             background-blur = gaussian\n\
             background-image = \\\\evil\\share\\bg.png\n\
             background-image-fit = tile\n\
             background-image-position = nowhere\n",
        )]);
        assert_eq!(cfg.background_opacity, 1.0);
        assert_eq!(cfg.background_image_opacity, 1.0);
        assert_eq!(cfg.background_blur, BackgroundBlur::None);
        assert_eq!(cfg.background_image, None);
        assert_eq!(cfg.background_image_fit, BackgroundImageFit::Contain);
        assert_eq!(cfg.background_image_position, BackgroundImagePosition::Center);
        assert_eq!(w.len(), 6);
    }
}
