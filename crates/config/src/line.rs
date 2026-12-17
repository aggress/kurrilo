//! What the activity line holds: three lists, for its left, middle and right, of items the config names, and when it
//! shows. Out of the box
//! it holds only Needs you, shown when needed: line.

/// An item on the line. Nothing on it needs kurrilo to run a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// The tabs that need you, most urgent first, with "+N more" and the × that dismisses them.
    NeedsYou,
    /// The front tab's progress.
    Progress,
    /// The newest notice, or what a program that needs you says.
    Notice,
    /// The front pane's folder and host, as its shell reports them (OSC 7).
    Folder,
    Host,
    /// The front pane's columns and rows.
    Size,
    Clock,
    /// The front pane's search matches, while searching.
    Search,
    /// How much of the front pane is selected.
    Selection,
    /// The front tab's profile.
    Profile,
    /// The front pane's newest finished command, how it ended and how long it took.
    LastCommand,
    /// The ssh keys the front pane's shell reported at its prompt (kurrilo.bash).
    Keys,
    /// Words of your own, without a comma.
    Text(String),
}

/// Each item's name in the config and the settings window's words for it.
const ITEMS: [(&str, &str); 13] = [
    ("needs-you", "Needs you"),
    ("progress", "Progress"),
    ("notice", "Newest notice"),
    ("folder", "Folder"),
    ("host", "Host"),
    ("size", "Size"),
    ("clock", "Clock"),
    ("search", "Search matches"),
    ("selection", "Selection"),
    ("profile", "Profile"),
    ("last-command", "Last command"),
    ("keys", "SSH keys"),
    ("text", "Text"),
];

impl Item {
    fn index(&self) -> usize {
        match self {
            Item::NeedsYou => 0,
            Item::Progress => 1,
            Item::Notice => 2,
            Item::Folder => 3,
            Item::Host => 4,
            Item::Size => 5,
            Item::Clock => 6,
            Item::Search => 7,
            Item::Selection => 8,
            Item::Profile => 9,
            Item::LastCommand => 10,
            Item::Keys => 11,
            Item::Text(_) => 12,
        }
    }

    /// As the config writes it: `clock`, `text:Hello`.
    pub fn name(&self) -> String {
        match self {
            Item::Text(words) => format!("text:{words}"),
            item => ITEMS[item.index()].0.into(),
        }
    }

    /// The settings window's words for it.
    pub fn label(&self) -> &'static str {
        ITEMS[self.index()].1
    }

    /// Every item, with an empty text.
    /// Shown only from a shell that loaded kurrilo's script.
    pub fn needs_script(&self) -> bool {
        matches!(self, Item::LastCommand | Item::Keys)
    }

    pub fn all() -> [Item; 13] {
        use Item::*;
        [
            NeedsYou,
            Progress,
            Notice,
            Folder,
            Host,
            Size,
            Clock,
            Search,
            Selection,
            Profile,
            LastCommand,
            Keys,
            Text(String::new()),
        ]
    }
}

/// When the line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// Only while a tab needs you.
    Needed,
    Always,
    Never,
}

pub fn show(value: &str) -> Result<Show, &'static str> {
    match value {
        "when-needed" => Ok(Show::Needed),
        "always" => Ok(Show::Always),
        "never" => Ok(Show::Never),
        _ => Err("expected `when-needed`, `always` or `never`"),
    }
}

/// A list of item names, `none` for none.
pub fn items(value: &str) -> Result<Vec<Item>, String> {
    if value == "none" {
        return Ok(Vec::new());
    }
    value
        .split(',')
        .map(str::trim)
        .map(|word| match word.strip_prefix("text:") {
            Some(words) => Ok(Item::Text(words.into())),
            // name for the tabs with news ("Needs you").
            None if word == "news" => Ok(Item::NeedsYou),
            None => Item::all()
                .into_iter()
                .find(|item| !matches!(item, Item::Text(_)) && item.name() == word)
                .ok_or_else(|| format!("unknown item `{word}`")),
        })
        .collect()
}

/// As the config writes a list.
pub fn text(items: &[Item]) -> String {
    match items {
        [] => "none".into(),
        items => items.iter().map(Item::name).collect::<Vec<_>>().join(","),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_read_and_write_as_the_config_has_them() {
        let read = items("news, clock,keys,text:on call").unwrap();
        assert_eq!(
            read,
            [Item::NeedsYou, Item::Clock, Item::Keys, Item::Text("on call".into())]
        );
        assert_eq!(text(&read), "needs-you,clock,keys,text:on call");
        assert_eq!(items("none"), Ok(Vec::new()));
        assert_eq!(text(&[]), "none");
        assert_eq!(items("news,git"), Err("unknown item `git`".into()));
        assert!(items("text").is_err());
        assert_eq!(show("always"), Ok(Show::Always));
    }
}
