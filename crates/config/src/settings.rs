//! What the settings window shows: its pages, each
//! setting with its key line, whether the page's file sets it, and what changing it writes. Window-wide pages and the
//! Defaults write the config; a profile's pages write its file.

use crate::keybind::{self, Action};
use crate::line::{self, Item as Part};
use crate::themes::ThemeSwatch;
use crate::{BellFeatures, Config, LINE_KEYS, edit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Startup,
    Appearance,
    Keybinds,
    ActivityLine,
    /// The Defaults (`None`) or a profile, by its index in the config.
    Profile(Option<usize>, Section),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Appearance,
    Bell,
    Command,
}

const SECTIONS: [(Section, &str); 3] = [
    (Section::Appearance, "Appearance"),
    (Section::Bell, "Notifications and bell"),
    (Section::Command, "Command"),
];

const WINDOW: [(Page, &str); 4] = [
    (Page::Startup, "Startup"),
    (Page::Appearance, "Appearance"),
    (Page::Keybinds, "Keybinds"),
    (Page::ActivityLine, "Activity line"),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Toggle(bool),
    /// The options and the chosen one.
    Choice(Vec<String>, usize),
    Text(String),
    /// The installed fixed-width fonts to choose from, as the window lists them: kurrilo's own first.
    Font(Vec<String>),
    /// Built-in and user `themes\` entries to choose from, with colour swatches.
    Theme(Vec<ThemeSwatch>),
    /// The shortcut as Windows writes it, or empty.
    Shortcut(String),
    /// `bell-features`: each feature's name, what it does, and whether it is on.
    Features(Vec<(&'static str, &'static str, bool)>),
    /// One of the activity line's three lists, arranged in the line's builder.
    Parts,
}

/// What changing a row writes.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Key(&'static str),
    /// Each option's value; `None` removes the line.
    Choice(&'static str, Vec<Option<String>>),
    Features,
    Keybind(Action),
}

/// A new value from the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Toggle(bool),
    Choice(usize),
    /// Empty removes the line.
    Text(String),
    /// A trigger as the config writes it.
    Shortcut(String),
    /// One of `bell-features`, on or off.
    Feature(&'static str, bool),
    /// Back to what the page's file inherits.
    Reset,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub about: String,
    /// The line as it would read in the file: `bell-features = no-title`.
    pub line: String,
    pub control: Control,
    /// The page's file sets it, so it can be reset.
    pub set: bool,
    pub change: Change,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub title: String,
    pub rows: Vec<Row>,
}

/// The files' texts: the config's, then each profile's in the config's order.
pub struct Files<'a> {
    pub config: &'a str,
    pub profiles: Vec<&'a str>,
}

impl Files<'_> {
    /// The text of the file `page` writes.
    pub fn of(&self, page: Page) -> &str {
        match page {
            Page::Profile(Some(i), _) => self.profiles.get(i).copied().unwrap_or(""),
            _ => self.config,
        }
    }
}

/// An entry in the list down the window's side.
#[derive(Clone, Debug, PartialEq)]
pub enum Nav {
    Heading(&'static str),
    Page {
        label: String,
        page: Page,
        /// How far in it sits: a file's page, then a profile's section.
        indent: u8,
        /// How many lines a profile's file holds besides its name.
        lines: usize,
    },
    /// `− Delete profile` or `− Reset to WSL defaults` inside the open user profile's children.
    DeleteProfile {
        reset_wsl: bool,
    },
    NewProfile,
}

/// The side list, by file: the config's pages and its Defaults, then each profile, the chosen one opened to its
/// sections.
pub fn nav(config: &Config, files: &Files, chosen: Page) -> Vec<Nav> {
    let page = |label: &str, page, indent, lines| Nav::Page {
        label: label.into(),
        page,
        indent,
        lines,
    };
    let open = match chosen {
        Page::Profile(p, _) => Some(p),
        _ => None,
    };
    let sections = |out: &mut Vec<Nav>, profile, indent| {
        if open == Some(profile) {
            out.extend(SECTIONS.map(|(s, label)| page(label, Page::Profile(profile, s), indent, 0)));
        }
    };
    let mut out = vec![Nav::Heading("config")];
    out.extend(WINDOW.map(|(p, label)| page(label, p, 1, 0)));
    out.push(page(
        "Defaults for every profile",
        Page::Profile(None, Section::Appearance),
        1,
        0,
    ));
    sections(&mut out, None, 2);
    out.push(Nav::Heading("profiles\\"));
    for (i, p) in config.profiles.iter().enumerate() {
        let text = files.profiles.get(i).copied().unwrap_or("");
        let lines = crate::parse(std::path::Path::new(""), text)
            .iter()
            .filter(|l| l.key != "name")
            .count();
        out.push(page(&p.name, Page::Profile(Some(i), Section::Appearance), 0, lines));
        sections(&mut out, Some(i), 1);
        if open == Some(Some(i)) && p.generated.is_none() {
            out.push(Nav::DeleteProfile {
                reset_wsl: p.overrides_generated.is_some(),
            });
        }
    }
    out.push(Nav::NewProfile);
    out
}

/// The file the page writes, as the side list names it, and the page's name: `profiles\ps` and `Command`.
pub fn heading(page: Page, config: &Config) -> (String, &'static str) {
    match page {
        Page::Profile(Some(i), section) => {
            let file = config
                .profiles
                .get(i)
                .and_then(|p| p.file.file_name())
                .map(|n| n.to_string_lossy());
            (format!("profiles\\{}", file.unwrap_or_default()), section_name(section))
        }
        Page::Profile(None, section) => ("config".into(), section_name(section)),
        _ => (
            "config".into(),
            WINDOW.iter().find(|(p, _)| *p == page).map_or("", |(_, t)| t),
        ),
    }
}

fn section_name(section: Section) -> &'static str {
    SECTIONS.iter().find(|(s, _)| *s == section).map_or("", |(_, t)| t)
}

/// Every page there is, the window's first.
pub fn pages(config: &Config) -> Vec<Page> {
    let profiles = std::iter::once(None).chain((0..config.profiles.len()).map(Some));
    WINDOW
        .map(|(p, _)| p)
        .into_iter()
        .chain(profiles.flat_map(|p| SECTIONS.map(|(s, _)| Page::Profile(p, s))))
        .collect()
}

/// The rows of every page holding `query` in a label, a description or a key line, ignoring case, grouped by page
/// under its breadcrumb.
pub fn search(query: &str, config: &Config, files: &Files) -> Vec<(Page, Group)> {
    let query = query.to_lowercase();
    pages(config)
        .into_iter()
        .filter_map(|page| {
            let rows: Vec<Row> = groups(page, config, files)
                .into_iter()
                .flat_map(|g| g.rows)
                .filter(|r| {
                    [&r.label, &r.about, &r.line]
                        .iter()
                        .any(|t| t.to_lowercase().contains(&query))
                })
                .collect();
            (!rows.is_empty()).then(|| {
                (
                    page,
                    Group {
                        title: match heading(page, config) {
                            (file, section) if matches!(page, Page::Profile(None, _)) => {
                                format!("{file} · Defaults · {section}")
                            }
                            (file, section) => format!("{file} · {section}"),
                        },
                        rows,
                    },
                )
            })
        })
        .collect()
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn sides((a, b): (f32, f32)) -> String {
    if a == b { format!("{a}") } else { format!("{a},{b}") }
}

/// The page's rows, in groups.
pub fn groups(page: Page, config: &Config, files: &Files) -> Vec<Group> {
    let text = files.of(page);
    // The config the page shows: a profile's, else the Defaults.
    let shown = match page {
        Page::Profile(Some(i), _) => config.profiles.get(i).map_or(config, |p| &p.config),
        _ => config,
    };
    // A text row: its file's value if it sets one, else what applies.
    let text_row = |key: &'static str, label: &str, about: &str, applies: String| {
        // `font-family` is a list, of which the row is the first.
        let set = match key {
            "font-family" => edit::values(text, key).into_iter().next(),
            _ => edit::get(text, key),
        };
        let value = set.clone().unwrap_or(applies);
        Row {
            label: label.into(),
            about: about.into(),
            line: format!("{key} = {value}"),
            control: Control::Text(value),
            set: set.is_some(),
            change: Change::Key(key),
        }
    };
    let toggle = |key: &'static str, label: &str, about: &str, on: bool| Row {
        label: label.into(),
        about: about.into(),
        line: format!("{key} = {on}"),
        control: Control::Toggle(on),
        set: edit::get(text, key).is_some(),
        change: Change::Key(key),
    };
    let features = |f: BellFeatures| {
        let features = [
            ("system", "Windows' beep, for a tab that isn't in front", f.system),
            (
                "attention",
                "Flash the taskbar while kurrilo is in the background",
                f.attention,
            ),
            (
                "title",
                "An outline bell on the tab and the activity line, cleared when you look",
                f.title,
            ),
        ];
        let written = features.map(|(n, _, on)| if on { n.to_string() } else { format!("no-{n}") });
        let set = edit::get(text, "bell-features");
        Row {
            label: "Bell".into(),
            about: "What happens when a program rings it; system, attention and title, each on or off".into(),
            line: format!("bell-features = {}", set.clone().unwrap_or_else(|| written.join(","))),
            control: Control::Features(features.into()),
            set: set.is_some(),
            change: Change::Features,
        }
    };
    let group = |title: &str, rows: Vec<Row>| Group {
        title: title.into(),
        rows,
    };
    match page {
        Page::Startup => {
            let names: Vec<String> = config.profiles.iter().map(|p| p.name.clone()).collect();
            let chosen = config
                .default_profile
                .as_ref()
                .and_then(|d| names.iter().position(|n| n == d))
                .map_or(0, |i| i + 1);
            let values = std::iter::once(None).chain(names.iter().cloned().map(Some)).collect();
            vec![group(
                "New tabs",
                vec![Row {
                    label: "Profile".into(),
                    about: "For the first tab, the + and New Tab".into(),
                    line: format!("default-profile = {}", config.default_profile.as_deref().unwrap_or("")),
                    control: Control::Choice(std::iter::once("Defaults".into()).chain(names).collect(), chosen),
                    set: edit::get(text, "default-profile").is_some(),
                    change: Change::Choice("default-profile", values),
                }],
            )]
        }
        Page::Appearance => vec![
            group(
                "Font",
                vec![
                    Row {
                        control: Control::Font(Vec::new()),
                        ..text_row(
                            "font-family",
                            "Font",
                            "An installed font's name. Leave it blank to use JetBrains Mono, which comes with kurrilo",
                            config
                                .font_family
                                .first()
                                .cloned()
                                .unwrap_or_else(|| "JetBrains Mono".into()),
                        )
                    },
                    text_row(
                        "font-size",
                        "Size",
                        "In points; 13 here is Ghostty's 13 on a Mac",
                        config.font_size.to_string(),
                    ),
                ],
            ),
            group(
                "Tab bar",
                vec![
                    Row {
                        control: Control::Font(Vec::new()),
                        ..text_row(
                            "tab-bar-font-family",
                            "Tab bar font",
                            "An installed font's name for tab titles. Leave blank for Segoe UI",
                            config
                                .tab_bar_font_family
                                .clone()
                                .unwrap_or_else(|| "Segoe UI".into()),
                        )
                    },
                    text_row(
                        "tab-bar-text-color",
                        "Tab bar text colour",
                        "#RRGGBB; empty for automatic contrast",
                        config.tab_bar_text_color.map_or(String::new(), hex),
                    ),
                ],
            ),
            group(
                "Selection",
                vec![
                    toggle(
                        "copy-on-select",
                        "Copy on select",
                        "Text you select with the mouse goes on the clipboard as you let go",
                        config.copy_on_select,
                    ),
                    toggle(
                        "app-notifications",
                        "Copied notice",
                        "\"Copied to clipboard\" shows for a moment after each copy",
                        config.copy_notice,
                    ),
                    Row {
                        label: "Programs may copy".into(),
                        about: "Programs such as herdr, tmux and vim, here or over ssh, may set the clipboard; they can never read it".into(),
                        line: format!("clipboard-write = {}", if config.clipboard_write { "allow" } else { "deny" }),
                        control: Control::Choice(vec!["Allow".into(), "Deny".into()], usize::from(!config.clipboard_write)),
                        set: edit::get(text, "clipboard-write").is_some(),
                        change: Change::Choice("clipboard-write", vec![Some("allow".into()), Some("deny".into())]),
                    },
                ],
            ),
            group(
                "File transfers",
                vec![
                    text_row(
                        "drag-max-size",
                        "Max folder drag size (MB)",
                        "Upper limit in MB when dragging a remote folder out of a pane (1 to 65536)",
                        config.drag_max_size_mb.to_string(),
                    ),
                    Row {
                        label: "Zip dragged folders".into(),
                        about: "Whether remote folders dragged out of a pane are packed into a .zip archive".into(),
                        line: format!(
                            "drag-folder-zip = {}",
                            match config.drag_folder_zip {
                                crate::DragFolderZip::Ask => "ask",
                                crate::DragFolderZip::Always => "always",
                                crate::DragFolderZip::Never => "never",
                            }
                        ),
                        control: Control::Choice(
                            vec!["Ask when large".into(), "Always zip".into(), "Never zip".into()],
                            match config.drag_folder_zip {
                                crate::DragFolderZip::Ask => 0,
                                crate::DragFolderZip::Always => 1,
                                crate::DragFolderZip::Never => 2,
                            },
                        ),
                        set: edit::get(text, "drag-folder-zip").is_some(),
                        change: Change::Choice(
                            "drag-folder-zip",
                            vec![Some("ask".into()), Some("always".into()), Some("never".into())],
                        ),
                    },
                ],
            ),
            group(
                "Padding",
                vec![
                    text_row(
                        "window-padding-x",
                        "Left and right",
                        "Space beside the text, in pixels at 100%: one number, or left,right",
                        sides(config.window_padding_x),
                    ),
                    text_row(
                        "window-padding-y",
                        "Top and bottom",
                        "Space above and below the text: one number, or top,bottom",
                        sides(config.window_padding_y),
                    ),
                ],
            ),
        ],
        Page::Keybinds => {
            let ours = edit::values(text, "keybind");
            let rows = keybind::Action::listed()
                .map(|action| {
                    let (label, about) = action
                        .about()
                        .unwrap_or(("Toggle Command Palette", "Open or close the command palette."));
                    let trigger = config.keybinds.iter().find(|(_, a)| *a == action).map(|(t, _)| t);
                    let written = action.text();
                    Row {
                        label: label.into(),
                        about: about.into(),
                        line: format!("keybind = {}={written}", trigger.map_or(String::new(), keybind::text)),
                        control: Control::Shortcut(trigger.map_or(String::new(), keybind::label)),
                        set: ours.iter().any(|v| v.ends_with(&format!("={written}"))),
                        change: Change::Keybind(action),
                    }
                })
                .collect();
            vec![group("Shortcuts", rows)]
        }
        Page::ActivityLine => vec![
            group(
                "Place",
                vec![
                    Row {
                        label: "Show".into(),
                        about: "When needed: only while a tab needs you. Always: all the time".into(),
                        line: format!("activity-line-show = {}", SHOW[config.activity_line_show as usize]),
                        control: Control::Choice(
                            vec!["When needed".into(), "Always".into(), "Never".into()],
                            config.activity_line_show as usize,
                        ),
                        set: edit::get(text, "activity-line-show").is_some(),
                        change: Change::Choice("activity-line-show", SHOW.map(|s| Some(s.into())).to_vec()),
                    },
                    Row {
                        label: "Where".into(),
                        about: "Under the tabs or at the window's foot".into(),
                        line: format!(
                            "activity-line = {}",
                            if config.activity_line_top { "top" } else { "bottom" }
                        ),
                        control: Control::Choice(
                            vec!["Top".into(), "Bottom".into()],
                            usize::from(!config.activity_line_top),
                        ),
                        set: edit::get(text, "activity-line").is_some(),
                        change: Change::Choice("activity-line", vec![Some("top".into()), Some("bottom".into())]),
                    },
                ]
                .into_iter()
                .chain(
                    LINE_KEYS
                        .iter()
                        .zip(&config.activity_line)
                        .zip(["Left", "Middle", "Right"])
                        .map(|((key, part), side)| Row {
                            label: format!("{side} of the line"),
                            about: String::new(),
                            line: format!("{key} = {}", line::text(part)),
                            control: Control::Parts,
                            set: edit::get(text, key).is_some(),
                            change: Change::Key(key),
                        }),
                )
                .collect(),
            ),
            group(
                "Appearance",
                vec![
                    Row {
                        control: Control::Font(Vec::new()),
                        ..text_row(
                            "activity-line-font-family",
                            "Font",
                            "An installed font's name for the activity bar. Leave blank for Segoe UI",
                            config
                                .activity_line_font_family
                                .clone()
                                .unwrap_or_else(|| "Segoe UI".into()),
                        )
                    },
                    text_row(
                        "activity-line-text-color",
                        "Text colour",
                        "#RRGGBB; empty for default white",
                        config.activity_line_text_color.map_or(String::new(), hex),
                    ),
                ],
            ),
        ],
        Page::Profile(_, Section::Appearance) => {
            let colour =
                |key, label, about, c: Option<[u8; 3]>| text_row(key, label, about, c.map_or(String::new(), hex));
            let blur_idx = match shown.background_blur {
                crate::BackgroundBlur::None => 0,
                crate::BackgroundBlur::Acrylic => 1,
                crate::BackgroundBlur::Mica => 2,
                crate::BackgroundBlur::MicaAlt => 3,
            };
            let blur_name = match shown.background_blur {
                crate::BackgroundBlur::None => "none",
                crate::BackgroundBlur::Acrylic => "acrylic",
                crate::BackgroundBlur::Mica => "mica",
                crate::BackgroundBlur::MicaAlt => "mica-alt",
            };
            let fit_idx = match shown.background_image_fit {
                crate::BackgroundImageFit::Contain => 0,
                crate::BackgroundImageFit::Cover => 1,
                crate::BackgroundImageFit::Stretch => 2,
                crate::BackgroundImageFit::None => 3,
            };
            let fit_name = match shown.background_image_fit {
                crate::BackgroundImageFit::Contain => "contain",
                crate::BackgroundImageFit::Cover => "cover",
                crate::BackgroundImageFit::Stretch => "stretch",
                crate::BackgroundImageFit::None => "none",
            };
            let pos_idx = match shown.background_image_position {
                crate::BackgroundImagePosition::Center => 0,
                crate::BackgroundImagePosition::TopLeft => 1,
                crate::BackgroundImagePosition::TopCenter => 2,
                crate::BackgroundImagePosition::TopRight => 3,
                crate::BackgroundImagePosition::CenterLeft => 4,
                crate::BackgroundImagePosition::CenterRight => 5,
                crate::BackgroundImagePosition::BottomLeft => 6,
                crate::BackgroundImagePosition::BottomCenter => 7,
                crate::BackgroundImagePosition::BottomRight => 8,
            };
            let pos_name = match shown.background_image_position {
                crate::BackgroundImagePosition::Center => "center",
                crate::BackgroundImagePosition::TopLeft => "top-left",
                crate::BackgroundImagePosition::TopCenter => "top-center",
                crate::BackgroundImagePosition::TopRight => "top-right",
                crate::BackgroundImagePosition::CenterLeft => "center-left",
                crate::BackgroundImagePosition::CenterRight => "center-right",
                crate::BackgroundImagePosition::BottomLeft => "bottom-left",
                crate::BackgroundImagePosition::BottomCenter => "bottom-center",
                crate::BackgroundImagePosition::BottomRight => "bottom-right",
            };
            vec![
                group(
                    "Colours",
                    vec![
                        Row {
                            control: Control::Theme(Vec::new()),
                            ..text_row(
                                "theme",
                                "Theme",
                                "A built-in theme or file in themes\\; the colours below win over it",
                                edit::get(files.config, "theme")
                                    .filter(|v| !v.is_empty())
                                    .unwrap_or_else(|| crate::themes::DEFAULT_THEME.into()),
                            )
                        },
                        colour("background", "Background", "#RRGGBB", Some(shown.background)),
                        colour("foreground", "Text", "#RRGGBB", Some(shown.foreground)),
                        colour(
                            "cursor-color",
                            "Cursor",
                            "Empty for the text's colour",
                            shown.cursor_color,
                        ),
                        colour(
                            "cursor-text",
                            "Text under the cursor",
                            "Empty for the background",
                            shown.cursor_text,
                        ),
                        colour(
                            "selection-background",
                            "Selection",
                            "Empty for the usual",
                            shown.selection_background,
                        ),
                        colour(
                            "selection-foreground",
                            "Selected text",
                            "Empty for the usual",
                            shown.selection_foreground,
                        ),
                    ],
                ),
                group(
                    "Transparency & background image",
                    vec![
                        text_row(
                            "background-opacity",
                            "Background opacity",
                            "0.0 (fully transparent) to 1.0 (opaque); text stays crisp and opaque",
                            format!("{}", shown.background_opacity),
                        ),
                        toggle(
                            "background-opacity-cells",
                            "Apply opacity to cell backgrounds",
                            "Also make explicit cell backgrounds (like herdr, tmux, or Neovim) translucent",
                            shown.background_opacity_cells,
                        ),
                        Row {
                            label: "Background blur".into(),
                            about: "Windows 11 backdrop blur shown behind a translucent background".into(),
                            line: format!("background-blur = {blur_name}"),
                            control: Control::Choice(
                                vec!["Off".into(), "Acrylic".into(), "Mica".into(), "Mica Alt".into()],
                                blur_idx,
                            ),
                            set: edit::get(text, "background-blur").is_some(),
                            change: Change::Choice(
                                "background-blur",
                                vec![
                                    Some("none".into()),
                                    Some("acrylic".into()),
                                    Some("mica".into()),
                                    Some("mica-alt".into()),
                                ],
                            ),
                        },
                        text_row(
                            "background-image",
                            "Background image",
                            "Path to a PNG, JPEG, BMP, or WebP image; leave blank for none",
                            shown
                                .background_image
                                .as_ref()
                                .map_or(String::new(), |p| p.display().to_string()),
                        ),
                        text_row(
                            "background-image-opacity",
                            "Background image opacity",
                            "0.0 to 1.0; lower values dim the image behind terminal text",
                            format!("{}", shown.background_image_opacity),
                        ),
                        Row {
                            label: "Background image fit".into(),
                            about: "How the background image scales inside the terminal".into(),
                            line: format!("background-image-fit = {fit_name}"),
                            control: Control::Choice(
                                vec!["Contain".into(), "Cover".into(), "Stretch".into(), "None".into()],
                                fit_idx,
                            ),
                            set: edit::get(text, "background-image-fit").is_some(),
                            change: Change::Choice(
                                "background-image-fit",
                                vec![
                                    Some("contain".into()),
                                    Some("cover".into()),
                                    Some("stretch".into()),
                                    Some("none".into()),
                                ],
                            ),
                        },
                        Row {
                            label: "Background image position".into(),
                            about: "Where the background image is anchored".into(),
                            line: format!("background-image-position = {pos_name}"),
                            control: Control::Choice(
                                vec![
                                    "Center".into(),
                                    "Top left".into(),
                                    "Top center".into(),
                                    "Top right".into(),
                                    "Center left".into(),
                                    "Center right".into(),
                                    "Bottom left".into(),
                                    "Bottom center".into(),
                                    "Bottom right".into(),
                                ],
                                pos_idx,
                            ),
                            set: edit::get(text, "background-image-position").is_some(),
                            change: Change::Choice(
                                "background-image-position",
                                vec![
                                    Some("center".into()),
                                    Some("top-left".into()),
                                    Some("top-center".into()),
                                    Some("top-right".into()),
                                    Some("center-left".into()),
                                    Some("center-right".into()),
                                    Some("bottom-left".into()),
                                    Some("bottom-center".into()),
                                    Some("bottom-right".into()),
                                ],
                            ),
                        },
                    ],
                ),
            ]
        }
        Page::Profile(_, Section::Bell) => vec![
            group("Bell", vec![features(shown.bell_features)]),
            group(
                "From programs",
                vec![
                    toggle(
                        "desktop-notifications",
                        "Notices",
                        "Messages a program sends you, such as Claude asking for permission",
                        shown.desktop_notifications,
                    ),
                    toggle(
                        "activity-progress",
                        "Progress",
                        "Builds and installs that say how far along they are",
                        shown.activity_progress,
                    ),
                ],
            ),
        ],
        Page::Profile(profile, Section::Command) => {
            let mut rows = Vec::new();
            if let Some(p) = profile.and_then(|i| config.profiles.get(i)) {
                rows.push(text_row(
                    "name",
                    "Name",
                    "As the menu on the + shows it",
                    p.name.clone(),
                ));
            }
            rows.push(text_row(
                "command",
                "Command",
                "The shell's command line; empty for PowerShell",
                shown.command.clone().unwrap_or_default(),
            ));
            rows.push(text_row(
                "working-directory",
                "Folder",
                "Where the shell starts: inherit (kurrilo's own), home, or a path",
                shown.working_directory.clone().unwrap_or_else(|| "inherit".into()),
            ));
            vec![group("Shell", rows)]
        }
    }
}

/// The row with `change` on `page` as it would read without its line: the Defaults' for a profile, else kurrilo's
/// own. `None` for a row the Defaults don't have, a profile's name.
pub fn unset(page: Page, change: &Change, config: &Config, files: &Files) -> Option<Row> {
    let found = |groups: Vec<Group>| groups.into_iter().flat_map(|g| g.rows).find(|r| r.change == *change);
    match page {
        Page::Profile(Some(_), section) => found(groups(Page::Profile(None, section), config, files)),
        _ => {
            let empty = Files {
                config: "",
                profiles: files.profiles.clone(),
            };
            found(groups(page, &Config::default(), &empty))
        }
    }
}

/// `activity-line-show`'s values, in [`line::Show`]'s order.
const SHOW: [&str; 3] = ["when-needed", "always", "never"];

/// `text`, the config, with the activity line's three lists written; one as the default has no line.
pub fn set_line(text: &str, parts: &[Vec<Part>; 3]) -> String {
    let default = Config::default().activity_line;
    LINE_KEYS
        .iter()
        .zip(parts)
        .zip(&default)
        .fold(text.into(), |text, ((key, part), default)| {
            edit::set(&text, key, (part != default).then(|| line::text(part)).as_deref())
        })
}

/// `text`, the page's file, with `value` written for the row whose change is `change`, or what is wrong with it.
pub fn apply(text: &str, change: &Change, value: &Value) -> Result<String, String> {
    Ok(match (change, value) {
        (Change::Key(key), Value::Reset) | (Change::Choice(key, _), Value::Reset) => edit::set(text, key, None),
        (Change::Key(key), Value::Toggle(on)) => edit::set(text, key, Some(&on.to_string())),
        (Change::Key(key), Value::Text(v)) => {
            let v = v.trim();
            if v.is_empty() {
                edit::set(text, key, None)
            } else {
                if v.chars().any(char::is_control) {
                    return Err("control characters and line breaks aren't allowed".into());
                }
                // A profile's `name` and the `theme` file are read before the config's keys, so aren't checked here.
                if !matches!(*key, "name" | "theme") {
                    edit::check(key, v)?;
                }
                match *key {
                    "font-family" => edit::set_first(text, key, v),
                    _ => edit::set(text, key, Some(v)),
                }
            }
        }
        (Change::Choice(key, values), Value::Choice(i)) => {
            edit::set(text, key, values.get(*i).cloned().flatten().as_deref())
        }
        (Change::Features, Value::Feature(name, on)) => edit::set_feature(text, name, Some(*on)),
        (Change::Features, Value::Reset) => edit::set(text, "bell-features", None),
        (Change::Keybind(action), value) => {
            let defaults: Vec<String> = keybind::defaults()
                .iter()
                .filter(|(_, a)| a == action)
                .map(|(t, _)| keybind::text(t))
                .collect();
            let trigger = match value {
                Value::Shortcut(t) => {
                    edit::check("keybind", &format!("{t}={}", action.text()))?;
                    Some(t.as_str())
                }
                _ => None,
            };
            edit::set_keybind(text, &action.text(), &defaults, trigger)
        }
        _ => text.into(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    fn loaded(config: &str, profile: &str) -> Config {
        let read = |p: &Path| match p.to_str() {
            Some("c/config") => Ok(config.to_string()),
            Some("c/profiles/ps") => Ok(profile.to_string()),
            _ => Err(std::io::ErrorKind::NotFound.into()),
        };
        let list = |_: &Path| Ok(vec![PathBuf::from("c/profiles/ps")]);
        crate::load(Path::new("c/config"), &read, &list, &[]).0
    }

    #[test]
    fn a_profile_row_says_whether_its_file_sets_it() {
        let (main, ps) = (
            "bell-features = system\n",
            "name = PowerShell\nbell-features = no-title\n",
        );
        let config = loaded(main, ps);
        let files = Files {
            config: main,
            profiles: vec![ps],
        };
        let bell = &groups(Page::Profile(Some(0), Section::Bell), &config, &files)[0].rows[0];
        // The beep comes from the Defaults, the bell is the profile's; the line is the file's own.
        let Control::Features(features) = &bell.control else {
            panic!()
        };
        assert_eq!(
            features.iter().map(|&(n, _, on)| (n, on)).collect::<Vec<_>>(),
            [("system", true), ("attention", true), ("title", false)]
        );
        assert_eq!((bell.line.as_str(), bell.set), ("bell-features = no-title", true));
        assert_eq!(apply(ps, &bell.change, &Value::Reset), Ok("name = PowerShell\n".into()));
        assert_eq!(
            apply(ps, &bell.change, &Value::Feature("system", false)),
            Ok("name = PowerShell\nbell-features = no-title,no-system\n".into())
        );
        // Unset, the line says what applies.
        let empty = Files {
            config: "",
            profiles: vec![],
        };
        let blank = &groups(Page::Profile(None, Section::Bell), &loaded("", ""), &empty)[0].rows[0];
        assert_eq!(
            (blank.line.as_str(), blank.set),
            ("bell-features = no-system,attention,title", false)
        );
        assert!(nav(&config, &files, Page::Startup).contains(&Nav::Page {
            label: "PowerShell".into(),
            page: Page::Profile(Some(0), Section::Appearance),
            indent: 0,
            lines: 1
        }));
        // Without its line the profile's bell is the Defaults', which the config sets.
        let back = unset(Page::Profile(Some(0), Section::Bell), &bell.change, &config, &files).unwrap();
        assert_eq!(back.line, "bell-features = system");
        let size = unset(Page::Appearance, &Change::Key("font-size"), &config, &files);
        assert_eq!(
            size.unwrap().line,
            format!("font-size = {}", Config::default().font_size)
        );
        assert_eq!(
            heading(Page::Profile(Some(0), Section::Command), &config),
            ("profiles\\ps".into(), "Command")
        );
    }

    #[test]
    fn a_bad_value_isnt_written() {
        let change = Change::Key("font-size");
        assert_eq!(
            apply("", &change, &Value::Text("12".into())),
            Ok("font-size = 12\n".into())
        );
        assert!(apply("", &change, &Value::Text("huge".into())).is_err());
        assert_eq!(
            apply(
                "font-family = A\nfont-family = B\n",
                &Change::Key("font-family"),
                &Value::Text("C".into())
            ),
            Ok("font-family = C\nfont-family = B\n".into())
        );
        assert_eq!(
            apply("", &Change::Key("theme"), &Value::Text("Campbell".into())),
            Ok("theme = Campbell\n".into())
        );
        assert_eq!(
            apply("font-size = 12\n", &change, &Value::Text(" ".into())),
            Ok("".into())
        );
        let shortcut = Change::Keybind(Action::NewTab);
        assert_eq!(
            apply("", &shortcut, &Value::Shortcut("ctrl+t".into())),
            Ok("keybind = ctrl+shift+t=unbind\nkeybind = ctrl+t=new_tab\n".into())
        );
    }

    #[test]
    fn the_line_writes_only_what_isnt_the_default() {
        let parts = [vec![Part::NeedsYou], vec![], vec![Part::Clock]];
        assert_eq!(
            set_line("activity-line-middle = size\n", &parts),
            "activity-line-right = clock\n"
        );
        assert_eq!(set_line("", &[vec![], vec![], vec![]]), "activity-line-left = none\n");
    }

    #[test]
    fn search_finds_rows_on_every_page() {
        let config = loaded("", "name = PowerShell\n");
        let files = Files {
            config: "",
            profiles: vec!["name = PowerShell\n"],
        };
        let found = search("RINGS", &config, &files);
        assert_eq!(
            found.iter().map(|(_, g)| g.title.as_str()).collect::<Vec<_>>(),
            [
                "config · Defaults · Notifications and bell",
                "profiles\\ps · Notifications and bell"
            ]
        );
        assert!(!search("new_tab", &config, &files).is_empty());
    }

    #[test]
    fn nav_places_delete_profile_only_under_open_user_profile() {
        let mut config = loaded("", "name = Plum\n");
        let files = Files {
            config: "",
            profiles: vec!["name = Plum\n"],
        };
        // Not shown on global pages or Defaults.
        assert!(
            !nav(&config, &files, Page::Appearance)
                .iter()
                .any(|n| matches!(n, Nav::DeleteProfile { .. }))
        );
        assert!(
            !nav(&config, &files, Page::Profile(None, Section::Appearance))
                .iter()
                .any(|n| matches!(n, Nav::DeleteProfile { .. }))
        );
        // Shown right after Command inside an open user profile.
        let open = nav(&config, &files, Page::Profile(Some(0), Section::Appearance));
        let pos = open
            .iter()
            .position(|n| matches!(n, Nav::DeleteProfile { reset_wsl: false }))
            .unwrap();
        assert!(matches!(
            open[pos - 1],
            Nav::Page {
                page: Page::Profile(Some(0), Section::Command),
                ..
            }
        ));
        assert!(matches!(open[pos + 1], Nav::NewProfile));
        // WSL override shows reset_wsl = true.
        config.profiles[0].overrides_generated = Some("Ubuntu".into());
        assert!(
            nav(&config, &files, Page::Profile(Some(0), Section::Command))
                .iter()
                .any(|n| matches!(n, Nav::DeleteProfile { reset_wsl: true }))
        );
        // Untouched auto-generated WSL profile shows no delete row.
        config.profiles[0].generated = Some("name = Ubuntu\n".into());
        assert!(
            !nav(&config, &files, Page::Profile(Some(0), Section::Appearance))
                .iter()
                .any(|n| matches!(n, Nav::DeleteProfile { .. }))
        );
    }

    #[test]
    fn unset_theme_displays_default_one_dark_label() {
        let config = Config::default();
        let files = Files {
            config: "",
            profiles: Vec::new(),
        };
        let groups = groups(Page::Profile(None, Section::Appearance), &config, &files);
        let theme_row = &groups[0].rows[0];
        assert!(!theme_row.set);
        assert_eq!(theme_row.line, format!("theme = {}", crate::themes::DEFAULT_THEME));
    }

    #[test]
    fn tab_bar_and_activity_line_font_and_color_rows_round_trip() {
        let config = Config::default();
        let files = Files {
            config: "",
            profiles: Vec::new(),
        };
        let app_groups = groups(Page::Appearance, &config, &files);
        let tab_group = app_groups.iter().find(|g| g.title == "Tab bar").unwrap();
        assert_eq!(tab_group.rows.len(), 2);
        assert!(matches!(tab_group.rows[0].control, Control::Font(_)));
        assert_eq!(tab_group.rows[0].line, "tab-bar-font-family = Segoe UI");
        assert_eq!(tab_group.rows[1].line, "tab-bar-text-color = ");

        let act_groups = groups(Page::ActivityLine, &config, &files);
        let act_app = act_groups.iter().find(|g| g.title == "Appearance").unwrap();
        assert_eq!(act_app.rows.len(), 2);
        assert!(matches!(act_app.rows[0].control, Control::Font(_)));
        assert_eq!(act_app.rows[0].line, "activity-line-font-family = Segoe UI");
        assert_eq!(act_app.rows[1].line, "activity-line-text-color = ");

        let text = apply("", &Change::Key("tab-bar-font-family"), &Value::Text("Consolas".into())).unwrap();
        let text = apply(
            &text,
            &Change::Key("tab-bar-text-color"),
            &Value::Text("#88ccff".into()),
        )
        .unwrap();
        let text = apply(
            &text,
            &Change::Key("activity-line-font-family"),
            &Value::Text("JetBrains Mono".into()),
        )
        .unwrap();
        let text = apply(
            &text,
            &Change::Key("activity-line-text-color"),
            &Value::Text("#ffd166".into()),
        )
        .unwrap();
        assert!(text.contains("tab-bar-font-family = Consolas"));
        assert!(text.contains("tab-bar-text-color = #88ccff"));
        assert!(text.contains("activity-line-font-family = JetBrains Mono"));
        assert!(text.contains("activity-line-text-color = #ffd166"));
        assert!(apply("", &Change::Key("tab-bar-text-color"), &Value::Text("bad".into())).is_err());
        assert!(apply("", &Change::Key("activity-line-text-color"), &Value::Text("bad".into())).is_err());
    }

    #[test]
    fn transparency_and_background_image_rows_round_trip() {
        let config = Config::default();
        let files = Files {
            config: "",
            profiles: Vec::new(),
        };
        let app_groups = groups(Page::Profile(None, Section::Appearance), &config, &files);
        let bg = app_groups
            .iter()
            .find(|g| g.title == "Transparency & background image")
            .unwrap();
        assert_eq!(bg.rows.len(), 7);
        assert_eq!(bg.rows[0].line, "background-opacity = 1");
        assert_eq!(bg.rows[2].line, "background-blur = none");
        assert_eq!(bg.rows[3].line, "background-image = ");

        let text = apply("", &Change::Key("background-opacity"), &Value::Text("0.85".into())).unwrap();
        let text = apply(
            &text,
            &Change::Choice("background-blur", vec![Some("none".into()), Some("acrylic".into())]),
            &Value::Choice(1),
        )
        .unwrap();
        let text = apply(
            &text,
            &Change::Key("background-image"),
            &Value::Text(r"C:\img\bg.png".into()),
        )
        .unwrap();
        assert!(text.contains("background-opacity = 0.85"));
        assert!(text.contains("background-blur = acrylic"));
        assert!(text.contains(r"background-image = C:\img\bg.png"));
        assert!(apply("", &Change::Key("background-opacity"), &Value::Text("2.0".into())).is_err());
    }
}
