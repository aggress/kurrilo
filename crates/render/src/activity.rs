//! The activity line: the items the config puts on its left, middle and right. Out of the
//! box only Needs you: the tabs that need you, most urgent first, each a button that goes
//! there; the rest behind "+N more"; × dismisses them all. Shared by the renderer, which draws it, and the window,
//! which hit-tests it.

use kurrilo_config::line::Item as Part;
use kurrilo_vt::{Finished, Found, Keys, Progress, decoded, plain};

/// In DIPs: 44 high, for 44 px targets.
const HEIGHT: f32 = 44.0;
/// Outer margin at the left and right edges of the line, matching PAD so edge spacing matches item-to-rule spacing.
const INSET: f32 = 14.0;
const ICON: f32 = 12.0;
/// An entry's padding at each side, and between its icon, name and reason.
const PAD: f32 = 14.0;
const NEAR: f32 = 8.0;
const RULE: f32 = 16.0;

/// A tab's, named OSC 7501 record's, or ephemeral copy-done entry on the activity line.
pub struct Item<'a> {
    pub tab: usize,
    /// Click target when this entry is actionable (`Tab`, `Record`, or `CopyDone`).
    pub spot: Spot,
    /// Whether clicking this entry does something (false for active-tab `Blocked` entries).
    pub actionable: bool,
    pub name: &'a str,
    pub state: State,
    pub says: String,
}

/// What a tab's icon and entry say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Its program can't go on without you (OSC 7501).
    Blocked,
    /// Bells and notices together.
    Notice(u32),
    Bell(u32),
    Failed,
    /// Still running after reporting an error; the percent if it said. On its tab only.
    Error(Option<u8>),
    Done,
    /// On its tab only.
    Running(Option<u8>),
}

impl State {
    /// How urgent its entry on the line is, from 0: asking, failed, finished; `None` for the tab's own.
    pub fn urgency(self) -> Option<u8> {
        match self {
            State::Blocked | State::Notice(_) | State::Bell(_) => Some(0),
            State::Failed => Some(1),
            State::Done => Some(2),
            State::Error(_) | State::Running(_) => None,
        }
    }
}

/// What the mouse is over in the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Tab(usize),
    /// A clickable named OSC 7501 entry: `(tab, pane_id, seq)`.
    Record(usize, usize, u64),
    /// An ephemeral file-copy success confirmation; click dismisses it early.
    CopyDone,
    /// "+N more": the entries from this one on.
    More(usize),
    Clear,
    /// The ssh keys item, which lists them all.
    Keys,
}

pub struct Line<'a> {
    /// The tabs and named records that need you, most urgent first.
    pub items: Vec<Item<'a>>,
    /// The hovered activity-line spot, for hover highlighting.
    pub lit: Option<Spot>,
    /// The newest notice: its tab, from 0, its title and its text.
    pub notice: Option<(usize, &'a str, &'a str)>,
    /// What its left, middle and right hold.
    pub parts: &'a [Vec<Part>; 3],
    pub front: Front<'a>,
}

/// What the line says of the front tab and pane.
#[derive(Clone, Copy, Debug, Default)]
pub struct Front<'a> {
    pub progress: Option<Progress>,
    /// Named OSC 7501 `Working` record IDs on the front tab, already made plain.
    pub working: &'a [String],
    /// As the shell reported it, and the user's folders, here and on a Unix host, which show as `~`.
    pub pwd: &'a str,
    pub homes: &'a [String],
    pub size: (u16, u16),
    pub clock: &'a str,
    pub search: Option<Found>,
    /// The rows selected, and on one row its cells.
    pub selected: Option<(u32, u16)>,
    pub profile: Option<&'a str>,
    pub last: Option<&'a Finished>,
    /// The ssh keys the shell last reported at a prompt, already made plain; empty for none.
    pub keys: Option<&'a Keys>,
}

impl Front<'_> {
    /// What a part of the line that is plain words says; `None` for the parts drawn their own way, and what has
    /// nothing to say.
    pub fn says(&self, part: &Part) -> Option<String> {
        let said = match part {
            Part::NeedsYou | Part::Notice | Part::Progress | Part::LastCommand | Part::Keys => return None,
            Part::Folder => place(self.pwd, self.homes).1,
            Part::Host => place(self.pwd, self.homes).0,
            Part::Size => format!("{}×{}", self.size.0, self.size.1),
            Part::Clock => self.clock.into(),
            Part::Search => crate::find::count(self.search?),
            Part::Selection => match self.selected? {
                (1, cells) => format!("{cells} selected"),
                (rows, _) => format!("{rows} lines selected"),
            },
            Part::Profile => self.profile?.into(),
            Part::Text(words) => plain(words, 100),
        };
        (!said.is_empty()).then_some(said)
    }
}

/// The host and folder in what a shell reported: OSC 7's `file://host/path`, its path %-encoded, or a bare path. A
/// Windows path is shown as Windows writes it, and the user's folders as `~`. A program sends it, so both are made
/// plain.
pub fn place(pwd: &str, homes: &[String]) -> (String, String) {
    let uri = pwd.strip_prefix("file://");
    let (host, path) = match uri {
        Some(rest) => rest.split_at(rest.find('/').unwrap_or(rest.len())),
        None => ("", pwd),
    };
    let mut path = match uri {
        Some(_) => String::from_utf8_lossy(&decoded(path)).into_owned(),
        None => path.to_string(),
    };
    // `/C:/Users/me` is `C:\Users\me`.
    let drive = path.len() >= 3 && path.as_bytes()[0] == b'/' && path.as_bytes()[2] == b':';
    if drive && path.as_bytes()[1].is_ascii_alphabetic() {
        path = path[1..].replace('/', "\\");
    }
    if let Some(home) = homes.iter().find(|home| {
        !home.is_empty()
            && path.len() >= home.len()
            && path.is_char_boundary(home.len())
            && path[..home.len()].eq_ignore_ascii_case(home)
            && path[home.len()..].chars().next().is_none_or(|c| c == '\\' || c == '/')
    }) {
        path = format!("~{}", &path[home.len()..]);
    }
    (plain(host, 100), plain(&path, 300))
}

/// The line's parts in pixels at one DPI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub height: f32,
    pub inset: f32,
    pub icon: f32,
    pub pad: f32,
    pub near: f32,
    pub rule: f32,
}

impl Layout {
    pub fn new(dpi: u32) -> Self {
        let px = |dips: f32| (dips * dpi as f32 / 96.0).round();
        Self {
            height: px(HEIGHT),
            inset: px(INSET),
            icon: px(ICON),
            pad: px(PAD),
            near: px(NEAR),
            rule: px(RULE),
        }
    }

    /// Where each part's pieces of these widths start, between `left` and `right`: the left's from the start, the
    /// right's ending at the end, the middle's centred where it fits between them; `2 × pad` between pieces.
    pub fn arrange(&self, left: f32, right: f32, widths: [&[f32]; 3]) -> [Vec<f32>; 3] {
        let apart = 2.0 * self.pad;
        let total = |w: &[f32]| w.iter().sum::<f32>() + apart * w.len().saturating_sub(1) as f32;
        let starts = |from: f32, w: &[f32]| {
            w.iter()
                .scan(from, |x, &w| {
                    let at = *x;
                    *x += w + apart;
                    Some(at)
                })
                .collect::<Vec<_>>()
        };
        let left_end = left + total(widths[0]) + if widths[0].is_empty() { 0.0 } else { apart };
        let right_start = right - total(widths[2]) - if widths[2].is_empty() { 0.0 } else { apart };
        let middle = total(widths[1]);
        let centred = ((left + right - middle) / 2.0).round();
        let from = centred.min(right_start - middle).max(left_end);
        [
            starts(left, widths[0]),
            starts(from, widths[1]),
            starts(right - total(widths[2]), widths[2]),
        ]
    }

    /// The line's rect in `room` and what is left for the panes.
    pub fn split(&self, [l, t, r, b]: [f32; 4], top: bool) -> ([f32; 4], [f32; 4]) {
        if top {
            ([l, t, r, t + self.height], [l, t + self.height, r, b])
        } else {
            ([l, b - self.height, r, b], [l, t, r, b - self.height])
        }
    }

    /// How many entries of these measured widths fit in `room` out of `total` entries, leaving `more` for "+N more"
    /// when some don't. The first always shows, cut short if it must be.
    pub fn fit(room: f32, widths: &[f32], total: usize, more: f32) -> usize {
        let mut used = 0.0;
        for (i, w) in widths.iter().enumerate() {
            let rest = if i + 1 < total { more } else { 0.0 };
            if i > 0 && used + w + rest > room {
                return i;
            }
            used += w;
        }
        widths.len()
    }
}

/// The folder a new pane may start in, from what the shell reported: only `file://` on this computer (no host,
/// `localhost` or its name) with a whole path on a drive, `X:\...`. A program can send anything, so nothing that could
/// reach the network or name a device or stream (`\\`, `//`, a second `:`), and no control characters; the window
/// also checks the drive is fixed.
pub fn local_folder(pwd: &str, computer: &str) -> Option<String> {
    let rest = pwd.strip_prefix("file://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost") || host.eq_ignore_ascii_case(computer)) {
        return None;
    }
    let path = String::from_utf8(decoded(path)).ok()?;
    let b = path.as_bytes();
    let drive = b.len() >= 4 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' && b[3] == b'/';
    let rest = path.get(4..)?.replace('/', "\\");
    let bad = rest.contains("\\\\") || rest.contains(':') || rest.chars().any(|c| c < ' ' || c == '\x7F');
    (drive && !bad).then(|| format!("{}:\\{rest}", &path[1..2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_takes_its_height_from_the_chosen_side() {
        let line = Layout::new(192);
        assert_eq!(line.height, 88.0);
        assert_eq!(line.inset, 28.0);
        let room = [0.0, 64.0, 800.0, 600.0];
        assert_eq!(
            line.split(room, false),
            ([0.0, 512.0, 800.0, 600.0], [0.0, 64.0, 800.0, 512.0])
        );
        assert_eq!(
            line.split(room, true),
            ([0.0, 64.0, 800.0, 152.0], [0.0, 152.0, 800.0, 600.0])
        );
    }

    #[test]
    fn the_parts_go_left_middle_and_right() {
        let line = Layout::new(96);
        // 28 apart; the middle centres in 0..1000 unless the sides push it.
        assert_eq!(
            line.arrange(0.0, 1000.0, [&[100.0, 50.0], &[200.0], &[60.0]]),
            [vec![0.0, 128.0], vec![400.0], vec![940.0]]
        );
        assert_eq!(
            line.arrange(0.0, 1000.0, [&[500.0], &[200.0], &[]]),
            [vec![0.0], vec![528.0], vec![]]
        );
        assert_eq!(
            line.arrange(0.0, 1000.0, [&[], &[200.0], &[500.0]]),
            [vec![], vec![272.0], vec![500.0]]
        );
    }

    #[test]
    fn the_folder_and_host_come_from_what_the_shell_reported() {
        let home = &["C:\\Users\\me".to_string(), "/home/me".to_string()];
        assert_eq!(
            place("file://workstation/C:/Users/me/src/kurrilo", home),
            ("workstation".into(), "~\\src\\kurrilo".into())
        );
        assert_eq!(
            place("file://build-box/home/me/a%20b%0Ac", home),
            ("build-box".into(), "~/a b c".into())
        );
        assert_eq!(
            place("C:\\Users\\meg\\x", home),
            (String::new(), "C:\\Users\\meg\\x".into())
        );
        let front = Front {
            search: Some(Found::Matches(None, 55, false)),
            size: (120, 32),
            ..Default::default()
        };
        assert_eq!(front.says(&Part::Search).as_deref(), Some("-/55"));
        assert_eq!(front.says(&Part::Size).as_deref(), Some("120×32"));
        assert_eq!(front.says(&Part::Folder), None);
        assert_eq!(front.says(&Part::Keys), None);
    }

    #[test]
    fn a_crowded_line_keeps_the_first_and_counts_the_rest() {
        let widths = [100.0, 100.0, 100.0];
        assert_eq!(Layout::fit(300.0, &widths, 3, 50.0), 3);
        // The second needs room for "+N more" after it; the third, the last, doesn't.
        assert_eq!(Layout::fit(299.0, &widths, 3, 50.0), 2);
        assert_eq!(Layout::fit(249.0, &widths, 3, 50.0), 1);
        assert_eq!(Layout::fit(10.0, &widths, 3, 50.0), 1);
        assert_eq!(Layout::fit(10.0, &[], 0, 50.0), 0);
        // When measurement stopped early (widths.len() < total), the last measured entry still reserves "+N more".
        assert_eq!(Layout::fit(220.0, &[100.0, 100.0], 5, 50.0), 1);
    }

    #[test]
    fn only_a_whole_local_path_on_a_drive_starts_a_new_pane() {
        let local = |pwd| local_folder(pwd, "workstation");
        assert_eq!(
            local("file://WORKSTATION/C:/Users/me/a%20b/"),
            Some("C:\\Users\\me\\a b\\".into())
        );
        assert_eq!(local("file:///d:/x"), Some("d:\\x".into()));
        assert_eq!(local("file://localhost/C:/"), Some("C:\\".into()));
        for pwd in [
            "C:\\Users",
            "file://attacker/C:/x",
            "file:////attacker@80/s",
            "file://localhost/%5C%5Cattacker%5Cs",
            "file:////./GLOBALROOT/Device/Mup/a/s",
            "file:///C:/x//y",
            "file:///C:/x%5C%5Cy",
            "file:///C:x",
            "file:///home/me",
            "file:///C:/x::$INDEX_ALLOCATION",
            "file:///C:/x%0Ay",
            "file:///C:/%FF",
        ] {
            assert_eq!(local(pwd), None, "{pwd}");
        }
    }
}
