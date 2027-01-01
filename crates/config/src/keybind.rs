//! Ghostty's `keybind = trigger=action` lines, for the actions kurrilo has so far. Checked against Ghostty's
//! `src/input/Binding.zig` at the pinned commit.

pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const ALT: u8 = 4;
/// The Windows key; Ghostty's `super`.
pub const SUPER: u8 = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// A key by Ghostty's name for it, such as `page_up` or `key_a`.
    Named(&'static str),
    /// The key that types this character without Shift on the current layout, as in Ghostty: `ctrl++` needs a `+`
    /// key, so on a US keyboard it is `ctrl+=`.
    Char(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    /// [`SHIFT`], [`CTRL`], [`ALT`] and [`SUPER`] or'd together.
    pub mods: u8,
    pub key: Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The key does nothing, not even reach the program.
    Ignore,
    /// Ghostty's opens the config file; kurrilo's opens the settings window, which links to it.
    OpenConfig,
    ReloadConfig,
    ScrollPageUp,
    ScrollPageDown,
    ScrollToTop,
    ScrollToBottom,
    /// Passes the key on when nothing is selected.
    CopyToClipboard,
    PasteFromClipboard,
    ToggleCommandPalette,
    StartSearch,
    /// Passes the key on when no search is open: Ghostty's `performable`, on by default for it.
    EndSearch,
    NewTab,
    CloseTab,
    /// These four pass the key on when there is no tab to go to.
    NextTab,
    PreviousTab,
    LastTab,
    /// Counting from 1.
    GotoTab(u8),
    /// The new pane goes on this side of the focused one.
    NewSplit(Side),
    /// Passes the key on when there is no pane that way.
    GotoSplit(Goto),
    /// Moves the nearest divider this way by this many pixels; passes the key on when there is none.
    ResizeSplit(Side, u16),
    ToggleSplitZoom,
    EqualizeSplits,
    /// Closes the focused pane.
    CloseSurface,
    /// kurrilo's own: shows the tab whose entry leads the activity line; passes the key on when there is none.
    GotoActivity,
    /// Types a name for the shown tab, kept over the shell's title until cleared.
    PromptTabTitle,
    /// A new tab of the config's profile at this index, from the palette and the profile menu.
    NewTabIn(usize),
    /// Scrolls this many prompts back (negative) or on.
    JumpToPrompt(i16),
    /// kurrilo's own: selects what the newest command in view printed.
    SelectCommandOutput,
    /// kurrilo's own, on the newest command in view.
    CopyCommand,
    CopyCommandOutput,
    RerunCommand,
    ToggleBookmark,
    NextBookmark,
    PreviousBookmark,
    /// Only with `global:`, and kept apart from the window's bindings.
    ToggleQuickTerminal,
    /// kurrilo's own: the panel of every shortcut.
    ToggleKeybinds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goto {
    Previous,
    Next,
    Side(Side),
}

const ACTIONS: [(&str, Action); 35] = [
    ("ignore", Action::Ignore),
    ("open_config", Action::OpenConfig),
    ("reload_config", Action::ReloadConfig),
    ("scroll_page_up", Action::ScrollPageUp),
    ("scroll_page_down", Action::ScrollPageDown),
    ("scroll_to_top", Action::ScrollToTop),
    ("scroll_to_bottom", Action::ScrollToBottom),
    ("copy_to_clipboard", Action::CopyToClipboard),
    ("paste_from_clipboard", Action::PasteFromClipboard),
    ("toggle_command_palette", Action::ToggleCommandPalette),
    ("start_search", Action::StartSearch),
    ("end_search", Action::EndSearch),
    ("new_tab", Action::NewTab),
    ("close_tab", Action::CloseTab),
    ("next_tab", Action::NextTab),
    ("previous_tab", Action::PreviousTab),
    ("last_tab", Action::LastTab),
    ("select_command_output", Action::SelectCommandOutput),
    ("copy_command", Action::CopyCommand),
    ("copy_command_output", Action::CopyCommandOutput),
    ("rerun_command", Action::RerunCommand),
    ("toggle_bookmark", Action::ToggleBookmark),
    ("next_bookmark", Action::NextBookmark),
    ("previous_bookmark", Action::PreviousBookmark),
    // These take their parameters from the binding.
    ("jump_to_prompt", Action::JumpToPrompt(0)),
    ("goto_tab", Action::GotoTab(0)),
    ("new_split", Action::NewSplit(Side::Right)),
    ("goto_split", Action::GotoSplit(Goto::Next)),
    ("resize_split", Action::ResizeSplit(Side::Right, 0)),
    ("toggle_split_zoom", Action::ToggleSplitZoom),
    ("equalize_splits", Action::EqualizeSplits),
    ("close_surface", Action::CloseSurface),
    ("goto_activity", Action::GotoActivity),
    ("prompt_tab_title", Action::PromptTabTitle),
    ("toggle_keybinds", Action::ToggleKeybinds),
];

/// What the palette offers, as Ghostty's does.
const PALETTE: [Action; 35] = [
    Action::OpenConfig,
    Action::ReloadConfig,
    Action::ScrollPageUp,
    Action::ScrollPageDown,
    Action::ScrollToTop,
    Action::ScrollToBottom,
    Action::CopyToClipboard,
    Action::PasteFromClipboard,
    Action::SelectCommandOutput,
    Action::CopyCommand,
    Action::CopyCommandOutput,
    Action::RerunCommand,
    Action::ToggleBookmark,
    Action::NextBookmark,
    Action::PreviousBookmark,
    Action::StartSearch,
    Action::EndSearch,
    Action::NewTab,
    Action::CloseTab,
    Action::NewSplit(Side::Left),
    Action::NewSplit(Side::Right),
    Action::NewSplit(Side::Up),
    Action::NewSplit(Side::Down),
    Action::GotoSplit(Goto::Previous),
    Action::GotoSplit(Goto::Next),
    Action::GotoSplit(Goto::Side(Side::Left)),
    Action::GotoSplit(Goto::Side(Side::Right)),
    Action::GotoSplit(Goto::Side(Side::Up)),
    Action::GotoSplit(Goto::Side(Side::Down)),
    Action::ToggleSplitZoom,
    Action::EqualizeSplits,
    Action::CloseSurface,
    Action::GotoActivity,
    Action::PromptTabTitle,
    Action::ToggleKeybinds,
];

impl Action {
    /// Ghostty's palette title and description (`src/input/command.zig`); `None` for actions the palette leaves out.
    pub fn about(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Action::Ignore
            | Action::ToggleQuickTerminal
            | Action::ToggleCommandPalette
            | Action::NextTab
            | Action::PreviousTab
            | Action::LastTab
            | Action::GotoTab(_)
            | Action::JumpToPrompt(_)
            | Action::ResizeSplit(..)
            | Action::NewTabIn(_) => return None,
            Action::OpenConfig => ("Settings", "Open the settings window."),
            Action::ReloadConfig => ("Reload Config", "Reload the config file."),
            Action::ScrollPageUp => ("Scroll Page Up", "Scroll the screen up by a page."),
            Action::ScrollPageDown => ("Scroll Page Down", "Scroll the screen down by a page."),
            Action::ScrollToTop => ("Scroll to Top", "Scroll to the top of the screen."),
            Action::ScrollToBottom => ("Scroll to Bottom", "Scroll to the bottom of the screen."),
            Action::StartSearch => ("Start Search", "Start a search if one isn't already active."),
            Action::CopyToClipboard => ("Copy to Clipboard", "Copy the selected text to the clipboard."),
            Action::PasteFromClipboard => ("Paste from Clipboard", "Paste the contents of the main clipboard."),
            Action::SelectCommandOutput => ("Select Command Output", "Select what the last command printed."),
            Action::CopyCommand => ("Copy Command", "Copy the line of the last command in view."),
            Action::CopyCommandOutput => ("Copy Command Output", "Copy what the last command in view printed."),
            Action::RerunCommand => ("Rerun Command", "Put the last command in view back on the prompt."),
            Action::ToggleBookmark => (
                "Bookmark Command",
                "Bookmark the last command in view, or remove its bookmark.",
            ),
            Action::NextBookmark => ("Next Bookmark", "Scroll to the next bookmarked command."),
            Action::PreviousBookmark => ("Previous Bookmark", "Scroll to the previous bookmarked command."),
            Action::EndSearch => ("End Search", "End the current search if any and hide any GUI elements."),
            Action::NewTab => ("New Tab", "Open a new tab."),
            Action::CloseTab => ("Close Tab", "Close the current tab."),
            Action::NewSplit(Side::Left) => ("Split Left", "Split the terminal to the left."),
            Action::NewSplit(Side::Right) => ("Split Right", "Split the terminal to the right."),
            Action::NewSplit(Side::Up) => ("Split Up", "Split the terminal up."),
            Action::NewSplit(Side::Down) => ("Split Down", "Split the terminal down."),
            Action::GotoSplit(Goto::Previous) => ("Focus Split: Previous", "Focus the previous split, if any."),
            Action::GotoSplit(Goto::Next) => ("Focus Split: Next", "Focus the next split, if any."),
            Action::GotoSplit(Goto::Side(Side::Left)) => {
                ("Focus Split: Left", "Focus the split to the left, if it exists.")
            }
            Action::GotoSplit(Goto::Side(Side::Right)) => {
                ("Focus Split: Right", "Focus the split to the right, if it exists.")
            }
            Action::GotoSplit(Goto::Side(Side::Up)) => ("Focus Split: Up", "Focus the split above, if it exists."),
            Action::GotoSplit(Goto::Side(Side::Down)) => ("Focus Split: Down", "Focus the split below, if it exists."),
            Action::ToggleSplitZoom => ("Toggle Split Zoom", "Toggle the zoom state of the current split."),
            Action::EqualizeSplits => ("Equalize Splits", "Equalize the size of all splits."),
            Action::CloseSurface => ("Close Terminal", "Close the current terminal."),
            Action::GotoActivity => ("Go to Next Activity", "Show the tab that most needs you."),
            // Ghostty's "Change Tab Title…".
            Action::PromptTabTitle => ("Rename Tab", "Give this tab a name of your own."),
            Action::ToggleKeybinds => ("Keyboard Shortcuts", "Show every keyboard shortcut."),
        })
    }
}

/// A command the palette offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub action: Action,
    pub title: String,
    /// The first shortcut bound to it, as Windows writes them (`Ctrl+Shift+P`), or empty.
    pub shortcut: String,
}

/// The palette's commands, with a New Tab for each profile, whose title or description holds `query`, ignoring case,
/// by title: Ghostty's filter.
pub fn commands(query: &str, binds: &[(Trigger, Action)], profiles: &[crate::Profile]) -> Vec<Command> {
    let query = query.to_lowercase();
    let fixed = PALETTE.into_iter().filter_map(|action| {
        let (title, about) = action.about()?;
        Some((action, title.to_string(), about))
    });
    let profiles = profiles.iter().enumerate().map(|(i, p)| {
        (
            Action::NewTabIn(i),
            format!("New Tab: {}", p.name),
            "Open a new tab with this profile.",
        )
    });
    let mut commands: Vec<Command> = fixed
        .chain(profiles)
        .filter(|(_, title, about)| title.to_lowercase().contains(&query) || about.to_lowercase().contains(&query))
        .map(|(action, title, _)| Command {
            action,
            title,
            shortcut: binds
                .iter()
                .find(|(_, a)| *a == action)
                .map(|(t, _)| label(t))
                .unwrap_or_default(),
        })
        .collect();
    commands.sort_by(|a, b| a.title.cmp(&b.title));
    commands
}

/// The shortcuts panel's groups.
pub const GROUPS: [&str; 5] = ["Tabs", "Splits", "Copy and find", "Scroll", "App"];

/// A row of the shortcuts panel: its group (an index into `GROUPS`), the action's name, and its keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Shortcut {
    pub group: usize,
    pub title: String,
    pub keys: String,
}

/// Pairs that share a row: the first's name, the second's, and the row's.
const PAIRS: [(&str, &str, &str); 5] = [
    ("Previous Tab", "Next Tab", "Previous / Next Tab"),
    (
        "Focus Split: Previous",
        "Focus Split: Next",
        "Focus Split: Previous / Next",
    ),
    ("Scroll Page Up", "Scroll Page Down", "Scroll Page Up / Down"),
    ("Scroll to Top", "Scroll to Bottom", "Scroll to Top / Bottom"),
    (
        "Jump to Previous Prompt",
        "Jump to Next Prompt",
        "Jump to Previous / Next Prompt",
    ),
];

/// An action's group in the shortcuts panel (an index into `GROUPS`) and its name there; `None` for those it leaves
/// out.
fn place(action: Action) -> Option<(usize, &'static str)> {
    let (group, title) = match action {
        Action::NewTab | Action::CloseTab | Action::GotoActivity | Action::PromptTabTitle => (0, ""),
        Action::NextTab => (0, "Next Tab"),
        Action::PreviousTab => (0, "Previous Tab"),
        Action::GotoTab(_) => (0, "Go to Tab"),
        Action::LastTab => (0, "Last Tab"),
        Action::NewSplit(_) | Action::ToggleSplitZoom | Action::EqualizeSplits | Action::CloseSurface => (1, ""),
        Action::GotoSplit(Goto::Side(_)) => (1, "Focus Split: by Arrow"),
        Action::GotoSplit(_) => (1, ""),
        Action::ResizeSplit(..) => (1, "Resize Split"),
        Action::CopyToClipboard
        | Action::PasteFromClipboard
        | Action::StartSearch
        | Action::SelectCommandOutput
        | Action::CopyCommand
        | Action::CopyCommandOutput
        | Action::RerunCommand => (2, ""),
        Action::ToggleCommandPalette => (2, "Command Palette"),
        Action::ScrollPageUp
        | Action::ScrollPageDown
        | Action::ScrollToTop
        | Action::ScrollToBottom
        | Action::ToggleBookmark
        | Action::NextBookmark
        | Action::PreviousBookmark => (3, ""),
        Action::JumpToPrompt(n) if n < 0 => (3, "Jump to Previous Prompt"),
        Action::JumpToPrompt(_) => (3, "Jump to Next Prompt"),
        Action::OpenConfig | Action::ReloadConfig | Action::ToggleKeybinds => (4, ""),
        Action::ToggleQuickTerminal => (4, "Show Quick Terminal"),
        Action::Ignore | Action::EndSearch | Action::NewTabIn(_) => return None,
    };
    // The rest have the palette's names.
    Some((group, if title.is_empty() { action.about()?.0 } else { title }))
}

/// Every bound action once, by group in the order of `binds`, with the quick terminal's `global` key, keeping those
/// whose name or keys hold `query`, ignoring case. An action bound twice shows its first keys, as in the palette;
/// the tabs by number, the splits by arrow and each of `PAIRS` share a row.
pub fn sheet(query: &str, binds: &[(Trigger, Action)], global: Option<&Trigger>) -> Vec<Shortcut> {
    let mut rows: Vec<(usize, &str, Vec<_>)> = Vec::new();
    let quick = global.map(|t| (t, Action::ToggleQuickTerminal));
    for (trigger, action) in binds.iter().map(|(t, a)| (t, *a)).chain(quick) {
        let Some((group, own)) = place(action) else { continue };
        let title = PAIRS.iter().find(|p| p.0 == own || p.1 == own).map_or(own, |p| p.2);
        match rows.iter_mut().find(|(_, t, _)| *t == title) {
            Some((.., bound)) => bound.push((trigger, action, own)),
            None => rows.push((group, title, vec![(trigger, action, own)])),
        }
    }
    let key = |t: &Trigger| {
        label(&Trigger {
            mods: 0,
            key: t.key.clone(),
        })
    };
    // "Ctrl+Shift+← / →", or both in full when their modifiers differ.
    let both = |a: &Trigger, b: &Trigger| match a.mods == b.mods {
        true => format!("{} / {}", label(a), key(b)),
        false => format!("{} / {}", label(a), label(b)),
    };
    let mut rows: Vec<Shortcut> = rows
        .into_iter()
        .map(|(group, title, bound)| {
            let (first, last) = (bound[0].0, bound[bound.len() - 1].0);
            let keys = label(first);
            let shared = bound.iter().all(|(t, ..)| t.mods == first.mods);
            let pick = |name| bound.iter().find(|b| b.2 == name).map(|b| b.0);
            let (title, keys) = match (title, &bound[..]) {
                ("Go to Tab", [(_, Action::GotoTab(a), _), .., (_, Action::GotoTab(b), _)]) if shared => {
                    (format!("Go to Tab {a}–{b}"), format!("{keys} … {}", label(last)))
                }
                ("Go to Tab", [(_, Action::GotoTab(a), _)]) => (format!("Go to Tab {a}"), keys),
                ("Focus Split: by Arrow" | "Resize Split", _) if shared => {
                    let arrows: String = bound.iter().map(|(t, ..)| key(t)).collect();
                    (
                        title.into(),
                        format!("{}{arrows}", keys.strip_suffix(&key(first)).unwrap()),
                    )
                }
                _ => match PAIRS.iter().find(|p| p.2 == title) {
                    Some(&(a, b, _)) => match (pick(a), pick(b)) {
                        (Some(x), Some(y)) => (title.into(), both(x, y)),
                        _ => (bound[0].2.into(), keys),
                    },
                    None => (title.into(), keys),
                },
            };
            Shortcut { group, title, keys }
        })
        .collect();
    let query = query.to_lowercase();
    rows.retain(|r| r.title.to_lowercase().contains(&query) || r.keys.to_lowercase().contains(&query));
    rows.sort_by_key(|r| r.group);
    rows
}

/// A trigger as Windows writes shortcuts: `Ctrl+Shift+PgUp`.
pub fn label(trigger: &Trigger) -> String {
    let mut out = String::new();
    for (bit, name) in [(CTRL, "Ctrl+"), (SHIFT, "Shift+"), (ALT, "Alt+"), (SUPER, "Win+")] {
        if trigger.mods & bit != 0 {
            out += name;
        }
    }
    match trigger.key {
        Key::Char(c) => out.extend(c.to_uppercase()),
        Key::Named(name) => match name {
            "page_up" => out += "PgUp",
            "page_down" => out += "PgDn",
            "arrow_up" => out += "↑",
            "arrow_down" => out += "↓",
            "arrow_left" => out += "←",
            "arrow_right" => out += "→",
            "escape" => out += "Esc",
            "delete" => out += "Del",
            "insert" => out += "Ins",
            _ => {
                let name = name
                    .trim_start_matches("key_")
                    .trim_start_matches("digit_")
                    .replace("numpad_", "Num ");
                let mut chars = name.chars();
                out.extend(chars.next().into_iter().flat_map(char::to_uppercase).chain(chars));
            }
        },
    }
    out
}

/// A trigger as the config writes it: `ctrl+shift+page_up`.
pub fn text(trigger: &Trigger) -> String {
    let mut out = String::new();
    for (bit, name) in [(CTRL, "ctrl+"), (SHIFT, "shift+"), (ALT, "alt+"), (SUPER, "super+")] {
        if trigger.mods & bit != 0 {
            out += name;
        }
    }
    match trigger.key {
        Key::Char(c) => out.push(c),
        Key::Named(name) => out += name,
    }
    out
}

impl Action {
    /// As the config writes it: `new_split:right`.
    pub fn text(self) -> String {
        let side = |s| match s {
            Side::Left => "left",
            Side::Right => "right",
            Side::Up => "up",
            Side::Down => "down",
        };
        let name = |a: Action| {
            ACTIONS
                .iter()
                .find(|(_, b)| std::mem::discriminant(b) == std::mem::discriminant(&a))
                .map_or("", |(n, _)| n)
        };
        match self {
            Action::GotoTab(n) => format!("goto_tab:{n}"),
            Action::JumpToPrompt(n) => format!("jump_to_prompt:{n}"),
            Action::NewSplit(s) => format!("new_split:{}", side(s)),
            Action::GotoSplit(Goto::Previous) => "goto_split:previous".into(),
            Action::GotoSplit(Goto::Next) => "goto_split:next".into(),
            Action::GotoSplit(Goto::Side(s)) => format!("goto_split:{}", side(s)),
            Action::ResizeSplit(s, n) => format!("resize_split:{},{n}", side(s)),
            other => name(other).into(),
        }
    }

    /// What the palette lists, which the settings window lists too.
    pub fn listed() -> impl Iterator<Item = Action> {
        PALETTE.into_iter().chain([Action::ToggleCommandPalette])
    }
}

/// Ghostty's Windows and Linux defaults for the actions above.
pub fn defaults() -> Vec<(Trigger, Action)> {
    let named = |mods, name| Trigger {
        mods,
        key: Key::Named(name),
    };
    let char = |mods, c| Trigger {
        mods,
        key: Key::Char(c),
    };
    let mut binds = vec![
        (
            Trigger {
                mods: CTRL | SHIFT,
                key: Key::Char(','),
            },
            Action::ReloadConfig,
        ),
        (char(CTRL, ','), Action::OpenConfig),
        (char(CTRL | SHIFT, 'c'), Action::CopyToClipboard),
        (char(CTRL | SHIFT, 'v'), Action::PasteFromClipboard),
        (named(CTRL, "insert"), Action::CopyToClipboard),
        (named(SHIFT, "home"), Action::ScrollToTop),
        (named(SHIFT, "end"), Action::ScrollToBottom),
        (named(SHIFT, "page_up"), Action::ScrollPageUp),
        (named(SHIFT, "page_down"), Action::ScrollPageDown),
        (
            Trigger {
                mods: CTRL | SHIFT,
                key: Key::Char('p'),
            },
            Action::ToggleCommandPalette,
        ),
        (
            Trigger {
                mods: CTRL | SHIFT,
                key: Key::Char('f'),
            },
            Action::StartSearch,
        ),
        (named(0, "escape"), Action::EndSearch),
        (char(CTRL | SHIFT, 't'), Action::NewTab),
        (char(CTRL | SHIFT, 'w'), Action::CloseTab),
        (named(CTRL | SHIFT, "arrow_up"), Action::JumpToPrompt(-1)),
        (named(CTRL | SHIFT, "arrow_down"), Action::JumpToPrompt(1)),
        (named(CTRL | SHIFT, "arrow_left"), Action::PreviousTab),
        (named(CTRL | SHIFT, "arrow_right"), Action::NextTab),
        (named(CTRL, "page_up"), Action::PreviousTab),
        (named(CTRL, "page_down"), Action::NextTab),
        (named(CTRL | SHIFT, "tab"), Action::PreviousTab),
        (named(CTRL, "tab"), Action::NextTab),
    ];
    binds.extend((1..=8).map(|n| (char(ALT, char::from(b'0' + n)), Action::GotoTab(n))));
    binds.push((char(ALT, '9'), Action::LastTab));
    binds.extend([
        (char(CTRL | SHIFT, 'o'), Action::NewSplit(Side::Right)),
        (char(CTRL | SHIFT, 'e'), Action::NewSplit(Side::Down)),
        (char(CTRL | SUPER, '['), Action::GotoSplit(Goto::Previous)),
        (char(CTRL | SUPER, ']'), Action::GotoSplit(Goto::Next)),
        (named(CTRL | SHIFT, "enter"), Action::ToggleSplitZoom),
        (char(CTRL | SHIFT, 'u'), Action::GotoActivity),
        (char(CTRL | SHIFT, '/'), Action::ToggleKeybinds),
    ]);
    for (key, side) in [
        ("arrow_up", Side::Up),
        ("arrow_down", Side::Down),
        ("arrow_left", Side::Left),
        ("arrow_right", Side::Right),
    ] {
        binds.push((named(CTRL | ALT, key), Action::GotoSplit(Goto::Side(side))));
        binds.push((named(CTRL | SHIFT | SUPER, key), Action::ResizeSplit(side, 10)));
    }
    binds
}

/// The key names kurrilo can tell apart on Windows: Ghostty's names for them.
pub const KEYS: &[&str] = &[
    "arrow_up",
    "arrow_down",
    "arrow_left",
    "arrow_right",
    "page_up",
    "page_down",
    "home",
    "end",
    "insert",
    "delete",
    "backspace",
    "enter",
    "tab",
    "escape",
    "space",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
    "f13",
    "f14",
    "f15",
    "f16",
    "f17",
    "f18",
    "f19",
    "f20",
    "f21",
    "f22",
    "f23",
    "f24",
    "key_a",
    "key_b",
    "key_c",
    "key_d",
    "key_e",
    "key_f",
    "key_g",
    "key_h",
    "key_i",
    "key_j",
    "key_k",
    "key_l",
    "key_m",
    "key_n",
    "key_o",
    "key_p",
    "key_q",
    "key_r",
    "key_s",
    "key_t",
    "key_u",
    "key_v",
    "key_w",
    "key_x",
    "key_y",
    "key_z",
    "digit_0",
    "digit_1",
    "digit_2",
    "digit_3",
    "digit_4",
    "digit_5",
    "digit_6",
    "digit_7",
    "digit_8",
    "digit_9",
    "numpad_0",
    "numpad_1",
    "numpad_2",
    "numpad_3",
    "numpad_4",
    "numpad_5",
    "numpad_6",
    "numpad_7",
    "numpad_8",
    "numpad_9",
    "numpad_add",
    "numpad_subtract",
    "numpad_multiply",
    "numpad_divide",
    "numpad_decimal",
];

/// Ghostty's older names that still work.
const OLD_NAMES: [(&str, &str); 14] = [
    ("up", "arrow_up"),
    ("down", "arrow_down"),
    ("left", "arrow_left"),
    ("right", "arrow_right"),
    ("kp_0", "numpad_0"),
    ("kp_1", "numpad_1"),
    ("kp_2", "numpad_2"),
    ("kp_3", "numpad_3"),
    ("kp_4", "numpad_4"),
    ("kp_5", "numpad_5"),
    ("kp_6", "numpad_6"),
    ("kp_7", "numpad_7"),
    ("kp_8", "numpad_8"),
    ("kp_9", "numpad_9"),
];

/// Ghostty's other names for character keys, and `grave`, the name people guess.
const OLD_CHARS: [(&str, char); 15] = [
    ("grave_accent", '`'),
    ("grave", '`'),
    ("backquote", '`'),
    ("zero", '0'),
    ("one", '1'),
    ("two", '2'),
    ("three", '3'),
    ("four", '4'),
    ("five", '5'),
    ("six", '6'),
    ("seven", '7'),
    ("eight", '8'),
    ("nine", '9'),
    ("plus", '+'),
    ("apostrophe", '\''),
];

/// One `keybind` value other than `clear`: the trigger, and its action or `None` for `unbind`.
pub fn parse(value: &str) -> Result<(Trigger, Option<Action>), String> {
    let global = value.strip_prefix("global:");
    if let Some((flag, _)) = value
        .split_once(':')
        .filter(|(f, _)| ["all", "unconsumed", "performable"].contains(f))
    {
        return Err(format!("the `{flag}:` prefix isn't supported yet"));
    }
    let value = global.unwrap_or(value);
    // The first `=` not followed by `+` or `=`, so `ctrl+==…` binds the `=` key.
    let at = value
        .match_indices('=')
        .map(|(i, _)| i)
        .find(|&i| !matches!(value.as_bytes().get(i + 1), Some(b'+' | b'=')))
        .ok_or("expected trigger=action")?;
    let (trigger, action) = (&value[..at], &value[at + 1..]);
    if trigger.contains('>') {
        return Err("key sequences (`a>b`) aren't supported yet".into());
    }
    // As Ghostty: `name/…` is a table, but `/` alone or after a `+` is the `/` key.
    if trigger
        .split_once('/')
        .is_some_and(|(table, _)| !table.is_empty() && !table.contains(['+', '>']))
    {
        return Err("key tables (`name/`) aren't supported yet".into());
    }
    let trigger = parse_trigger(trigger)?;
    match (global.is_some(), action == "toggle_quick_terminal") {
        (true, true) => return Ok((trigger, Some(Action::ToggleQuickTerminal))),
        (true, false) => return Err("`global:` is only for `toggle_quick_terminal`".into()),
        (false, true) => {
            return Err(
                "`toggle_quick_terminal` needs `global:`, such as `global:super+grave_accent=toggle_quick_terminal`"
                    .into(),
            );
        }
        _ => {}
    }
    if action == "unbind" {
        return Ok((trigger, None));
    }
    let (name, param) = action.split_once(':').map_or((action, None), |(n, p)| (n, Some(p)));
    let side = |s: &str| match s {
        "left" => Some(Side::Left),
        "right" => Some(Side::Right),
        "up" => Some(Side::Up),
        "down" => Some(Side::Down),
        _ => None,
    };
    let takes = |what: &str, example: &str| format!("`{name}` takes {what}, such as `{name}:{example}`");
    let action = match ACTIONS.iter().find(|(n, _)| *n == name).map(|&(_, a)| a) {
        None => Err(format!("kurrilo doesn't have the action `{name}` yet")),
        Some(Action::GotoTab(_)) => param
            .and_then(|n| n.parse().ok())
            .filter(|&n| n >= 1)
            .map(Action::GotoTab)
            .ok_or_else(|| takes("a tab number from 1 to 255", "1")),
        Some(Action::JumpToPrompt(_)) => param
            .and_then(|n| n.parse().ok())
            .map(Action::JumpToPrompt)
            .ok_or_else(|| takes("a number of prompts, back if negative", "-1")),
        Some(Action::NewSplit(_)) => param
            .and_then(side)
            .map(Action::NewSplit)
            .ok_or_else(|| takes("`right`, `down`, `left` or `up`", "right")),
        Some(Action::GotoSplit(_)) => param
            .and_then(|p| match p {
                "previous" => Some(Goto::Previous),
                "next" => Some(Goto::Next),
                _ => side(p).map(Goto::Side),
            })
            .map(Action::GotoSplit)
            .ok_or_else(|| takes("`previous`, `next`, `left`, `right`, `up` or `down`", "left")),
        Some(Action::ResizeSplit(..)) => param
            .and_then(|p| p.split_once(','))
            .and_then(|(s, n)| Some(Action::ResizeSplit(side(s)?, n.parse().ok()?)))
            .ok_or_else(|| takes("a direction and a number of pixels", "up,10")),
        Some(_) if param.is_some() => Err(format!("`{name}` takes no parameter")),
        Some(action) => Ok(action),
    }?;
    Ok((trigger, Some(action)))
}

fn parse_trigger(text: &str) -> Result<Trigger, String> {
    let (mut mods, mut key) = (0, None);
    let mut rest = text;
    while !rest.is_empty() {
        let (part, tail) = rest.split_once('+').unwrap_or((rest, ""));
        rest = tail;
        let bit = match part {
            "shift" => SHIFT,
            "ctrl" | "control" => CTRL,
            "alt" | "opt" | "option" => ALT,
            "super" | "cmd" | "command" => SUPER,
            _ => 0,
        };
        if bit != 0 {
            if mods & bit != 0 {
                return Err(format!("`{part}` twice in `{text}`"));
            }
            mods |= bit;
            continue;
        }
        if key.is_some() {
            return Err(format!("more than one key in `{text}`"));
        }
        let mut chars = part.chars();
        key = Some(match (chars.next(), chars.next()) {
            // `ctrl++` splits into `ctrl` and ``: the empty part is the `+` key.
            (None, _) => Key::Char('+'),
            // Windows reports letter keys in capitals; kurrilo, unlike Ghostty, takes `ctrl+A` as `ctrl+a`.
            (Some(c), None) => Key::Char(c.to_lowercase().next().unwrap_or(c)),
            _ => {
                if let Some(&name) = KEYS.iter().find(|&&k| k == part) {
                    Key::Named(name)
                } else if let Some(&(_, name)) = OLD_NAMES.iter().find(|(old, _)| *old == part) {
                    Key::Named(name)
                } else if let Some(&(_, c)) = OLD_CHARS.iter().find(|(old, _)| *old == part) {
                    Key::Char(c)
                } else {
                    return Err(format!("unknown or unsupported key `{part}`"));
                }
            }
        });
    }
    let key = key.ok_or_else(|| format!("no key in `{text}`"))?;
    Ok(Trigger { mods, key })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bind(value: &str) -> Result<(Trigger, Option<Action>), String> {
        parse(value)
    }

    #[test]
    fn reads_ghostty_triggers() {
        let named = |mods, name| Trigger {
            mods,
            key: Key::Named(name),
        };
        let char = |mods, c| Trigger {
            mods,
            key: Key::Char(c),
        };
        assert_eq!(
            bind("shift+page_up=scroll_page_up"),
            Ok((named(SHIFT, "page_up"), Some(Action::ScrollPageUp)))
        );
        assert_eq!(
            bind("control+shift+R=reload_config"),
            Ok((char(CTRL | SHIFT, 'r'), Some(Action::ReloadConfig)))
        );
        assert_eq!(bind("ctrl+==ignore"), Ok((char(CTRL, '='), Some(Action::Ignore))));
        assert_eq!(bind("ctrl++=ignore"), Ok((char(CTRL, '+'), Some(Action::Ignore))));
        assert_eq!(bind("ctrl+/=ignore"), Ok((char(CTRL, '/'), Some(Action::Ignore))));
        assert_eq!(bind("cmd+opt+up=unbind"), Ok((named(SUPER | ALT, "arrow_up"), None)));
        assert_eq!(bind("alt+one=ignore"), Ok((char(ALT, '1'), Some(Action::Ignore))));
        assert_eq!(
            bind("alt+z=goto_tab:12"),
            Ok((char(ALT, 'z'), Some(Action::GotoTab(12))))
        );
        assert_eq!(
            bind("alt+z=new_split:up"),
            Ok((char(ALT, 'z'), Some(Action::NewSplit(Side::Up))))
        );
        assert_eq!(
            bind("alt+z=goto_split:previous"),
            Ok((char(ALT, 'z'), Some(Action::GotoSplit(Goto::Previous))))
        );
        assert_eq!(
            bind("alt+z=resize_split:left,25"),
            Ok((char(ALT, 'z'), Some(Action::ResizeSplit(Side::Left, 25))))
        );
        assert_eq!(
            bind("global:super+grave_accent=toggle_quick_terminal"),
            Ok((char(SUPER, '`'), Some(Action::ToggleQuickTerminal)))
        );
        assert_eq!(
            bind("global:ctrl+grave=toggle_quick_terminal"),
            Ok((char(CTRL, '`'), Some(Action::ToggleQuickTerminal)))
        );
    }

    #[test]
    fn the_palette_filters_like_ghostty_and_shows_shortcuts() {
        let titles = |query| {
            commands(query, &defaults(), &[])
                .into_iter()
                .map(|c| c.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            titles(""),
            [
                "Bookmark Command",
                "Close Tab",
                "Close Terminal",
                "Copy Command",
                "Copy Command Output",
                "Copy to Clipboard",
                "End Search",
                "Equalize Splits",
                "Focus Split: Down",
                "Focus Split: Left",
                "Focus Split: Next",
                "Focus Split: Previous",
                "Focus Split: Right",
                "Focus Split: Up",
                "Go to Next Activity",
                "Keyboard Shortcuts",
                "New Tab",
                "Next Bookmark",
                "Paste from Clipboard",
                "Previous Bookmark",
                "Reload Config",
                "Rename Tab",
                "Rerun Command",
                "Scroll Page Down",
                "Scroll Page Up",
                "Scroll to Bottom",
                "Scroll to Top",
                "Select Command Output",
                "Settings",
                "Split Down",
                "Split Left",
                "Split Right",
                "Split Up",
                "Start Search",
                "Toggle Split Zoom"
            ]
        );
        let split = &commands("split right", &defaults(), &[])[0];
        assert_eq!(split.shortcut, "Ctrl+Shift+O");
        assert_eq!(commands("needs you", &defaults(), &[])[0].shortcut, "Ctrl+Shift+U");
        assert_eq!(titles("PAGE"), ["Scroll Page Down", "Scroll Page Up"]);
        // The description counts too.
        assert_eq!(titles("file"), ["Reload Config"]);
        assert_eq!(titles("palette"), Vec::<&str>::new());
        let end = &commands("end search", &defaults(), &[])[0];
        assert_eq!(end.shortcut, "Esc");
        let reload = &commands("reload", &defaults(), &[])[0];
        assert_eq!(
            (reload.action, reload.shortcut.as_str()),
            (Action::ReloadConfig, "Ctrl+Shift+,")
        );
        assert_eq!(commands("reload", &[], &[])[0].shortcut, "");
        let profiles = [crate::Profile {
            name: "Ubuntu (WSL)".into(),
            file: Default::default(),
            config: crate::Config::default(),
            generated: None,
            overrides_generated: None,
        }];
        let ubuntu = &commands("ubuntu", &defaults(), &profiles)[0];
        assert_eq!(
            (ubuntu.title.as_str(), ubuntu.action),
            ("New Tab: Ubuntu (WSL)", Action::NewTabIn(0))
        );
    }

    #[test]
    fn the_sheet_groups_each_action_once_and_filters() {
        let quick = Trigger {
            mods: SUPER,
            key: Key::Named("grave_accent"),
        };
        let sheet = sheet("", &defaults(), Some(&quick));
        let row = |title: &str| {
            sheet
                .iter()
                .find(|r| r.title == title)
                .map(|r| (r.group, r.keys.as_str()))
        };
        assert_eq!(row("Previous / Next Tab"), Some((0, "Ctrl+Shift+← / →")));
        assert_eq!(row("Scroll Page Up / Down"), Some((3, "Shift+PgUp / PgDn")));
        assert_eq!(row("Focus Split: Previous / Next"), Some((1, "Ctrl+Win+[ / ]")));
        assert_eq!(row("Go to Tab 1–8"), Some((0, "Alt+1 … Alt+8")));
        assert_eq!(row("Focus Split: by Arrow"), Some((1, "Ctrl+Alt+↑↓←→")));
        assert_eq!(row("Resize Split"), Some((1, "Ctrl+Shift+Win+↑↓←→")));
        assert_eq!(row("Keyboard Shortcuts"), Some((4, "Ctrl+Shift+/")));
        assert_eq!(row("Show Quick Terminal").map(|r| r.0), Some(4));
        assert_eq!(row("End Search"), None);
        assert!(sheet.is_sorted_by_key(|r| r.group));
        let titles: Vec<_> = sheet.iter().map(|r| r.title.as_str()).collect();
        let mut unique = titles.clone();
        unique.dedup();
        assert_eq!(titles, unique);
        // By name or by key.
        let found = |query| sheet_titles(query, &quick);
        assert_eq!(found("zoom"), ["Toggle Split Zoom"]);
        assert_eq!(found("ctrl+shift+t"), ["New Tab"]);
    }

    fn sheet_titles(query: &str, quick: &Trigger) -> Vec<String> {
        sheet(query, &defaults(), Some(quick))
            .into_iter()
            .map(|r| r.title)
            .collect()
    }

    #[test]
    fn labels_read_as_windows_writes_them() {
        let label = |mods, key| label(&Trigger { mods, key });
        assert_eq!(label(SHIFT, Key::Named("page_up")), "Shift+PgUp");
        assert_eq!(label(CTRL | ALT, Key::Named("arrow_right")), "Ctrl+Alt+→");
        assert_eq!(label(SUPER | SHIFT | CTRL, Key::Char('p')), "Ctrl+Shift+Win+P");
        assert_eq!(label(ALT, Key::Named("key_a")), "Alt+A");
        assert_eq!(label(CTRL, Key::Named("numpad_add")), "Ctrl+Num add");
        assert_eq!(label(0, Key::Named("f5")), "F5");
        assert_eq!(label(0, Key::Named("enter")), "Enter");
    }

    #[test]
    fn what_kurrilo_cant_do_is_an_error() {
        for (value, problem) in [
            ("ctrl+a=new_window", "kurrilo doesn't have the action `new_window` yet"),
            ("ctrl+a=text:hi", "kurrilo doesn't have the action `text` yet"),
            ("ctrl+a>b=ignore", "key sequences (`a>b`) aren't supported yet"),
            ("vim/j=ignore", "key tables (`name/`) aren't supported yet"),
            ("global:ctrl+a=ignore", "`global:` is only for `toggle_quick_terminal`"),
            (
                "unconsumed:ctrl+a=ignore",
                "the `unconsumed:` prefix isn't supported yet",
            ),
            (
                "super+grave_accent=toggle_quick_terminal",
                "`toggle_quick_terminal` needs `global:`, such as `global:super+grave_accent=toggle_quick_terminal`",
            ),
            ("ctrl+shift=ignore", "no key in `ctrl+shift`"),
            ("ctrl+ctrl+a=ignore", "`ctrl` twice in `ctrl+ctrl+a`"),
            ("a+b=ignore", "more than one key in `a+b`"),
            ("ctrl+media_play=ignore", "unknown or unsupported key `media_play`"),
            ("ctrl+a", "expected trigger=action"),
            ("ctrl+a=scroll_page_up:1", "`scroll_page_up` takes no parameter"),
            (
                "ctrl+a=goto_tab",
                "`goto_tab` takes a tab number from 1 to 255, such as `goto_tab:1`",
            ),
            (
                "ctrl+a=goto_tab:0",
                "`goto_tab` takes a tab number from 1 to 255, such as `goto_tab:1`",
            ),
            (
                "ctrl+a=new_split:auto",
                "`new_split` takes `right`, `down`, `left` or `up`, such as `new_split:right`",
            ),
            (
                "ctrl+a=resize_split:up",
                "`resize_split` takes a direction and a number of pixels, such as `resize_split:up,10`",
            ),
        ] {
            assert_eq!(bind(value), Err(problem.into()), "{value}");
        }
    }
}
