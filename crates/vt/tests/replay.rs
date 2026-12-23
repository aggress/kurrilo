use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use kurrilo_config::Config;
use kurrilo_vt::{
    Ask, Asked, CursorStyle, Doing, Event, Find, Found, Frame, KeyAction, KeyPress, Layer, MouseAction, MouseButton,
    MouseInput, Need, Progress, Read, Screen, ScrollViewport, Status,
};
use libghostty_vt::Terminal;

fn terminal(cols: u16, rows: u16) -> Terminal<'static, 'static> {
    let mut terminal = Terminal::new(cols, rows).unwrap();
    kurrilo_vt::configure(&mut terminal, &Config::default()).unwrap();
    terminal
}

fn replay(name: &str, cols: u16, rows: u16) -> Frame {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let bytes = std::fs::read(dir.join(format!("{name}.vt"))).unwrap();
    let mut terminal = terminal(cols, rows);
    terminal.vt_write(&bytes);
    let frame = Screen::new().unwrap().frame(&terminal).unwrap();
    let expected = std::fs::read_to_string(dir.join(format!("{name}.txt"))).unwrap();
    assert_eq!(frame.text(), expected);
    frame
}

#[test]
fn powershell_through_conpty() {
    replay("powershell-jump-178x41", 178, 41);
    // Prompts at rows 0, 2, 83 and 85, the view from row 45: back one, back two, then forward one.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let bytes = std::fs::read(dir.join("powershell-jump-178x41.vt")).unwrap();
    let tops = [vec![-1], vec![-1, -1], vec![-1, -1, 1]].map(|jumps| {
        let mut events = vec![Event::Output(bytes.clone())];
        events.extend(jumps.into_iter().map(|n| Event::Scroll(ScrollViewport::DeltaPrompt(n))));
        queued_at(178, 41, events).1.scroll.1
    });
    assert_eq!(tops, [2, 0, 2]);
}

#[test]
fn a_grapheme_cluster_is_one_character() {
    let (_, frame) = queued_at(12, 1, vec![Event::Output("❤\u{FE0F}👍\u{1F3FD}|".as_bytes().to_vec())]);
    let cells: Vec<_> = frame.lines[0]
        .iter()
        .take(5)
        .map(|c| (c.text.as_str(), c.wide))
        .collect();
    assert_eq!(
        cells,
        [
            ("❤\u{FE0F}", true),
            ("", false),
            ("👍\u{1F3FD}", true),
            ("", false),
            ("|", false)
        ]
    );
}

#[test]
fn bash_basic() {
    let frame = replay("bash-basic-40x8", 40, 8);
    let row = &frame.lines[0];
    let plain = &row[4];
    assert_eq!(row[0].fg, [0xCC, 0x66, 0x66], "SGR 31 is Ghostty's red");
    assert_eq!(
        (plain.fg, plain.bg),
        ([0xFF; 3], [0x28, 0x2C, 0x34]),
        "Ghostty's defaults"
    );
    assert_eq!((row[10].fg, row[10].bg), (plain.bg, plain.fg), "SGR 7 swaps `inv`");
    let cursor = frame.cursor.unwrap();
    assert_eq!((cursor.x, cursor.y, cursor.style), (0, 7, CursorStyle::Block));
}

#[test]
fn styles_and_wide() {
    let mut terminal = terminal(10, 2);
    terminal.vt_write("\x1b[1ma\x1b[0;3mb\x1b[0;4mc\x1b[0;9md\x1b[0;2me\x1b[0;8mf\x1b[0m界g\x1b[5 q".as_bytes());
    let frame = Screen::new().unwrap().frame(&terminal).unwrap();
    let row = &frame.lines[0];
    assert!(row[0].bold && row[1].italic && row[2].underline && row[3].strikethrough);
    assert_eq!(row[4].fg, [0x93, 0x95, 0x99], "faint is halfway to the background");
    assert_eq!(row[5].text, "", "invisible text is dropped");
    assert!(row[6].wide && row[6].text == "界" && row[7].text.is_empty());
    assert_eq!(row[8].text, "g");
    assert_eq!(frame.cursor.unwrap().style, CursorStyle::Bar);
}

#[test]
fn the_config_sets_the_colours_and_a_reload_resets_them() {
    let mut terminal = terminal(10, 2);
    terminal.vt_write(b"\x1b[31ma\x1b[32mb\x1b[0mc");
    let config = Config {
        background: [1, 2, 3],
        palette: vec![(1, [9, 9, 9])],
        ..Config::default()
    };
    kurrilo_vt::configure(&mut terminal, &config).unwrap();
    let mut screen = Screen::new().unwrap();
    let row = &screen.frame(&terminal).unwrap().lines[0];
    assert_eq!((row[0].fg, row[2].bg), ([9, 9, 9], [1, 2, 3]));
    let green = row[1].fg;
    kurrilo_vt::configure(&mut terminal, &Config::default()).unwrap();
    let row = &screen.frame(&terminal).unwrap().lines[0];
    assert_eq!((row[0].fg, row[1].fg), ([0xCC, 0x66, 0x66], green));
}

#[test]
fn the_program_sets_the_title() {
    let mut terminal = terminal(10, 2);
    terminal.vt_write(b"\x1b]2;~/src\x07");
    assert_eq!(Screen::new().unwrap().frame(&terminal).unwrap().title, "~/src");
}

#[test]
fn unchanged_rows_are_shared() {
    let mut terminal = terminal(10, 3);
    let mut screen = Screen::new().unwrap();
    terminal.vt_write(b"one\r\ntwo");
    let first = screen.frame(&terminal).unwrap();
    terminal.vt_write(b"!");
    let second = screen.frame(&terminal).unwrap();
    assert!(Arc::ptr_eq(&first.lines[0], &second.lines[0]));
    assert_eq!(second.text(), "one\ntwo!\n");
}

/// Frames from `kurrilo_vt::run` for the given output chunks, each sent after the previous frame or `gap`.
fn run(chunks: &[&[u8]], gap: Duration) -> Vec<String> {
    let (events, receiver) = mpsc::channel();
    let (frames_tx, frames) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        kurrilo_vt::run(10, 2, &Config::default(), None, std::io::sink(), receiver, |f| {
            frames_tx.send(f.text()).unwrap()
        })
        .unwrap()
    });
    let mut seen = Vec::new();
    for chunk in chunks {
        events.send(Event::Output(chunk.to_vec())).unwrap();
        seen.extend(frames.recv_timeout(gap));
    }
    drop(events);
    thread.join().unwrap();
    seen.extend(frames.try_iter());
    seen
}

#[test]
fn synchronized_output_holds_frames() {
    let frames = run(
        &[b"a", b"\x1b[?2026hb", b"c", b"\x1b[?2026l"],
        Duration::from_millis(200),
    );
    // The frame captured when the hold starts, then the finished one.
    assert_eq!(frames, ["a\n", "a\n", "abc\n"]);
}

#[test]
fn synchronized_output_gives_up_after_a_second() {
    // The empty second chunk waits out the hold: the first frame, captured as it began, comes at once.
    let frames = run(&[b"\x1b[?2026ha", b""], Duration::from_millis(1500));
    assert_eq!(frames, ["\n", "a\n"]);
}

#[test]
fn back_to_back_holds_still_draw() {
    // Ending one hold and starting the next in the same write must still show the finished frame.
    let frames = run(
        &[b"\x1b[?2026ha", b"b\x1b[?2026l\x1b[?2026hc"],
        Duration::from_millis(200),
    );
    assert_eq!(frames, ["\n", "ab\n"]);
}

#[test]
fn scrollback_keeps_ten_thousand_lines() {
    let mut terminal = terminal(80, 24);
    terminal.vt_write("x\r\n".repeat(12_000).as_bytes());
    // libghostty drops whole pages, so it keeps a little under the limit; the old byte default kept about 1,000.
    let kept = terminal.scrollback_rows().unwrap();
    assert!((9_000..=10_000).contains(&kept), "kept {kept}");
}

#[test]
fn paste_with_a_bare_cr_is_unsafe() {
    assert!(kurrilo_vt::paste_is_safe("echo hi"));
    assert!(!kurrilo_vt::paste_is_safe("echo hi\rrm -rf ~"));
}

/// What `kurrilo_vt::run` writes to the pty, and its last frame, for events all queued before it starts.
fn queued(events: Vec<Event>) -> (Vec<u8>, Frame) {
    queued_at(10, 2, events)
}

fn queued_at(cols: u16, rows: u16, events: Vec<Event>) -> (Vec<u8>, Frame) {
    queued_with(cols, rows, None, events)
}

/// The same, for a pane with this secret.
fn queued_with(cols: u16, rows: u16, secret: Option<&str>, events: Vec<Event>) -> (Vec<u8>, Frame) {
    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Shared {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (sender, receiver) = mpsc::channel();
    events.into_iter().for_each(|e| sender.send(e).unwrap());
    drop(sender);
    let (pty_in, mut last) = (Shared::default(), None);
    kurrilo_vt::run(cols, rows, &Config::default(), secret, pty_in.clone(), receiver, |f| {
        last = Some(f)
    })
    .unwrap();
    let written = pty_in.0.lock().unwrap().clone();
    (written, last.unwrap())
}

#[test]
fn a_progress_bar_goes_after_15_s_without_a_report() {
    let (events, receiver) = mpsc::channel();
    let (frames, shown) = mpsc::channel();
    let pty_in = std::io::sink();
    std::thread::spawn(move || {
        kurrilo_vt::run(10, 2, &Config::default(), None, pty_in, receiver, |f| {
            _ = frames.send(f)
        })
    });
    events.send(Event::Output(b"\x1b]9;4;1;40\x07".to_vec())).unwrap();
    let start = std::time::Instant::now();
    let progress = |wait| shown.recv_timeout(Duration::from_secs(wait)).unwrap().progress;
    assert!(progress(5).is_some());
    assert_eq!(progress(20), None);
    assert!((14..17).contains(&start.elapsed().as_secs()));
}

#[test]
fn bells_count_and_progress_follows_osc_9_4() {
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    let frame = |events| queued(events).1;
    let last = frame(vec![out("\x07a\x07"), out("\x1b]9;4;1;62\x07")]);
    assert_eq!(last.bells, 2);
    assert_eq!(
        last.progress,
        Some(Progress {
            percent: Some(62),
            error: false
        })
    );
    let failed = frame(vec![out("\x1b]9;4;2;40\x07")]).progress;
    assert_eq!(
        failed,
        Some(Progress {
            percent: Some(40),
            error: true
        })
    );
    let busy = frame(vec![out("\x1b]9;4;3\x07")]).progress;
    assert_eq!(busy.map(|p| p.percent), Some(None));
    let unsaid = frame(vec![out("\x1b]9;4;1\x07")]).progress;
    assert_eq!(unsaid.map(|p| p.percent), Some(Some(0)));
    assert_eq!(
        frame(vec![out("\x1b]9;4;1;5\x07"), out("\x1b]9;4;0\x07")]).progress,
        None
    );
}

#[test]
fn notices_count_and_the_newest_is_kept_plain() {
    let out = |text: &[u8]| Event::Output(text.to_vec());
    let last = queued(vec![
        out(b"\x1b]9;first\x07"),
        out(b"\x1b]777;notify;Build;done \xe2\x80\xae in\n 3s\x07"),
    ])
    .1;
    assert_eq!(last.notices, 2);
    let notice = last.notice.unwrap();
    assert_eq!((notice.title.as_str(), notice.body.as_str()), ("Build", "done in 3s"));
    assert_eq!(queued(vec![out(b"\x1b]2;a\xe2\x80\x8bb\x07")]).1.title, "a b");
}

#[test]
fn programs_say_what_they_are_doing() {
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    // A program asking is answered.
    let (written, _) = queued(vec![out("\x1b]7501;?\x1b\\")]);
    assert!(written.starts_with(b"\x1b]7501;?:states="));
    // The record that most needs you shows, with its message made plain; "QmFzaDogY2FyZ28gdGVzdA==" is
    // "Bash: cargo test".
    let (_, last) = queued(vec![
        out("\x1b]7501;state=working:progress=40:id=a\x07"),
        out("\x1b]7501;state=blocked:kind=permission:id=b:msg=QmFzaDogY2FyZ28gdGVzdA==\x07"),
    ]);
    assert_eq!(
        last.status,
        Some(Status {
            doing: Doing::Blocked(Need::Permission),
            message: "Bash: cargo test".into()
        })
    );
    // A new prompt drops what was running; what finished stays.
    let (_, last) = queued(vec![
        out("\x1b]7501;state=done:id=a\x07\x1b]7501;state=working:id=b\x07"),
        out("\x1b]133;A\x07"),
    ]);
    assert_eq!(last.status.map(|s| s.doing), Some(Doing::Done));
    let (_, last) = queued(vec![out("\x1b]7501;state=done\x07\x1b]7501;state=clear\x07")]);
    assert_eq!(last.status, None);
    // Named records keep per-id urgency order and seq, stay separate from root_reports, truncate at 24 chars with …,
    // and OSC 7501 embedded inside a Kitty graphics APC sequence is ignored.
    let (_, last) = queued(vec![
        out("\x1b]7501;state=done:id=builder\x07"),
        out("\x1b]7501;state=working:id=deploy/prod-us-east-1-worker-a\x07"),
        out("\x1b]7501;state=blocked:kind=question:id=review\x07"),
        out("\x1b_Ga=T,f=24,s=1,v=1;7501;state=error:id=forged\x1b\\"),
    ]);
    assert_eq!((last.root_status, last.root_reports), (None, 0));
    let ids: Vec<(&str, Doing, u64)> = last.statuses.iter().map(|r| (r.id.as_str(), r.doing, r.seq)).collect();
    assert_eq!(
        ids,
        vec![
            ("review", Doing::Blocked(Need::Question), 3),
            ("deploy/prod-us-east-1-wo…", Doing::Working(None), 2),
            ("builder", Doing::Done, 1),
        ]
    );
}

#[test]
fn paste_is_bracketed_when_the_program_asks() {
    let (written, _) = queued(vec![Event::Paste("a\nb".into())]);
    assert_eq!(written, b"a\rb");
    let (written, _) = queued(vec![
        Event::Output(b"\x1b[?2004h".to_vec()),
        Event::Paste("a\nb".into()),
    ]);
    assert_eq!(written, b"\x1b[200~a\nb\x1b[201~");
}

#[test]
fn only_the_last_resize_in_a_batch_applies() {
    let resize = |cols, rows| Event::Resize {
        cols,
        rows,
        cell_width: 8,
        cell_height: 16,
    };
    let (_, frame) = queued(vec![resize(20, 3), Event::Output(b"x".to_vec()), resize(30, 4)]);
    assert_eq!((frame.cols, frame.rows), (30, 4));
}

#[test]
fn the_wheel_scrolls_back_and_typing_returns() {
    let lines = Event::Output(b"1\r\n2\r\n3\r\n4".to_vec());
    let (_, frame) = queued(vec![lines, Event::Wheel(-1)]);
    assert_eq!(frame.text(), "2\n3");
    let lines = Event::Output(b"1\r\n2\r\n3\r\n4".to_vec());
    let (written, frame) = queued(vec![lines, Event::Wheel(-2), Event::Input(b"x".to_vec())]);
    assert_eq!((frame.text().as_str(), written.as_slice()), ("3\n4", &b"x"[..]));
}

#[test]
fn scroll_moves_the_view() {
    use kurrilo_vt::ScrollViewport;
    let lines = || Event::Output(b"1\r\n2\r\n3\r\n4".to_vec());
    let (_, frame) = queued(vec![lines(), Event::Scroll(ScrollViewport::Top)]);
    assert_eq!(frame.text(), "1\n2");
    let (_, frame) = queued(vec![
        lines(),
        Event::Scroll(ScrollViewport::Top),
        Event::Scroll(ScrollViewport::Delta(1)),
    ]);
    assert_eq!(frame.text(), "2\n3");
}

#[test]
fn the_wheel_sends_arrows_to_a_full_screen_program() {
    let (written, _) = queued(vec![Event::Output(b"\x1b[?1049h".to_vec()), Event::Wheel(-2)]);
    assert_eq!(written, b"\x1b[A\x1b[A");
    let app_keys = Event::Output(b"\x1b[?1049h\x1b[?1h".to_vec());
    let (written, _) = queued(vec![app_keys, Event::Wheel(1)]);
    assert_eq!(written, b"\x1bOB");
    let mouse = Event::Output(b"\x1b[?1049h\x1b[?1000h".to_vec());
    let (written, _) = queued(vec![mouse, Event::Wheel(1)]);
    assert_eq!(written, b"");
}

fn find_at(cols: u16, rows: u16, output: &str, mut steps: Vec<Event>) -> Frame {
    let mut events = vec![
        Event::Resize {
            cols,
            rows,
            cell_width: 8,
            cell_height: 16,
        },
        Event::Output(output.as_bytes().to_vec()),
    ];
    events.append(&mut steps);
    queued(events).1
}

#[test]
fn matches_are_counted_and_coloured_the_chosen_apart() {
    let (yellow, orange, plain) = ([0xFF, 0xE0, 0x82], [0xF2, 0xA5, 0x7E], [0x28, 0x2C, 0x34]);
    let bg = |frame: &Frame, y: usize| frame.lines[y][..4].iter().map(|c| c.bg).collect::<Vec<_>>();
    let frame = find_at(
        10,
        3,
        "ab x\r\n界ab",
        vec![Event::Find(Find::Needle("AB".into(), false))],
    );
    assert_eq!(
        frame.search,
        Some(Found::Matches(None, 2, false)),
        "nothing chosen yet; letters match either case"
    );
    assert_eq!(bg(&frame, 0), [yellow, yellow, plain, plain]);
    assert_eq!(frame.lines[0][0].fg, plain, "the text takes the background colour");
    let frame = find_at(
        10,
        3,
        "ab x\r\n界ab",
        vec![
            Event::Find(Find::Needle("界a".into(), false)),
            Event::Find(Find::Next { covered: 2 }),
        ],
    );
    assert_eq!(frame.search, Some(Found::Matches(Some(1), 1, false)));
    assert_eq!(
        bg(&frame, 1),
        [orange, orange, orange, plain],
        "both halves of the wide character"
    );
}

#[test]
fn a_chosen_match_is_moved_out_from_under_the_bar() {
    let frame = find_at(
        10,
        4,
        "x\r\nx\r\nx\r\nx\r\nab\r\n1\r\n2\r\n3\r\n4\r\n5",
        vec![
            Event::Find(Find::Needle("ab".into(), false)),
            Event::Find(Find::Next { covered: 2 }),
        ],
    );
    assert_eq!(frame.text(), "x\nx\nab\n1");
}

#[test]
fn ending_the_search_clears_it() {
    let frame = find_at(
        10,
        2,
        "ab",
        vec![Event::Find(Find::Needle("ab".into(), false)), Event::Find(Find::End)],
    );
    assert_eq!((frame.search, frame.lines[0][0].bg), (None, [0x28, 0x2C, 0x34]));
}

#[test]
fn the_keys_a_shell_reports_last_until_a_command_starts_or_ends() {
    let keys = |text: &str| {
        let frame = queued(vec![Event::Output(text.as_bytes().to_vec())]).1;
        frame.keys.map(|k| (k.count, k.names.clone()))
    };
    let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        keys("\x1b]133;D;0\x07\x1b]6974;2;me%40workstation,work%2Ckey\x07"),
        Some((2, names(&["me@workstation", "work,key"])))
    );
    // None loaded; a count under the names it came with; empty and unprintable names dropped, a bad `%` kept.
    assert_eq!(keys("\x1b]6974;0;\x07"), Some((0, vec![])));
    assert_eq!(
        keys("\x1b]6974;0;a,,%1B%07,b%2,%E2%80%AE\x07"),
        Some((2, names(&["a", "b%2"])))
    );
    // At most 8 names, the count kept.
    assert_eq!(
        keys(&format!("\x1b]6974;12;{}\x07", ["k"; 12].join(","))).unwrap().0,
        12
    );
    assert_eq!(
        keys(&format!("\x1b]6974;12;{}\x07", ["k"; 12].join(",")))
            .unwrap()
            .1
            .len(),
        8
    );
    // Not a report: no count, another number, or cut short.
    for text in [
        "\x1b]6974\x07",
        "\x1b]6974;a\x07",
        "\x1b]69740;1;a\x07",
        "\x1b]6974;x;a\x07",
    ] {
        assert_eq!(keys(text), None, "{text:?}");
    }
    assert_eq!(keys(&format!("\x1b]6974;1;{}\x07", "a".repeat(2100))), None);
    // On a pane with a secret, after the proof the script sends, and after a proof with the wrong secret.
    let s = "0123456789abcdef0123456789abcdef";
    for secret in [s, "0123456789abcdef0123456789abcdee"] {
        let text =
            format!("\x1b]133;D;0\x07\x1b]7;file:///C:/r\x07\x1b]6973;{secret};file:///C:/r\x07\x1b]6974;1;a\x07");
        let frame = queued_with(10, 2, Some(s), vec![Event::Output(text.into_bytes())]).1;
        assert_eq!(frame.keys.map(|k| k.names.clone()), Some(names(&["a"])));
    }
    // A command starting or ending clears them; a new prompt doesn't.
    let report = "\x1b]6974;1;a\x07";
    assert_eq!(keys(&format!("{report}\x1b]133;C\x07")), None);
    assert_eq!(keys(&format!("{report}\x1b]133;D;0\x07")), None);
    assert!(keys(&format!("{report}\x1b]133;A\x07$ \x1b]133;B\x07")).is_some());
}

#[test]
fn a_drag_names_a_local_file_only_under_a_proven_prompt_whose_shell_is_back() {
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    let mouse = |action, col: f32, row: f32| {
        Event::Mouse(MouseInput {
            action,
            button: Some(MouseButton::Left),
            mods: 0,
            at: [col * 10.0 + 5.0, row * 20.0 + 5.0],
            cell: (10, 20),
            clicks: 1,
        })
    };
    // What a drag of row 1, `notes.md`, gives after `output`.
    let drag = |secret, output: &str| {
        let events = vec![
            out(output),
            mouse(MouseAction::Press, 0.0, 1.0),
            mouse(MouseAction::Motion, 7.0, 1.0),
            mouse(MouseAction::Release, 7.0, 1.0),
        ];
        let d = queued_with(20, 4, secret, events).1.dragged.unwrap();
        assert_eq!((d.text.as_str(), d.report.as_str()), ("notes.md", "file:///C:/r"));
        (d.proven, d.finished)
    };
    let s = "0123456789abcdef0123456789abcdef";
    let proof = format!("\x1b]6973;{s};file:///C:/r\x07");
    let prompt = |proof: &str| format!("\x1b]7;file:///C:/r\x07{proof}\x1b]133;A\x07$ \x1b]133;B\x07");
    // A command in C:\r that printed `notes.md` and finished, and the shell's next prompt.
    let ran = |proof: &str, line: &str| {
        let p = prompt(proof);
        format!("{p}\x1b]133;C;cmdline_url={line}\x07\r\nnotes.md\r\n\x1b]133;D;0\x07{p}")
    };
    assert_eq!(drag(Some(s), &ran(&proof, "ls")), (true, true));
    // No secret, the wrong one, another folder, or a proof cut short.
    assert_eq!(drag(None, &ran(&proof, "ls")), (false, false));
    // An empty secret proves nothing on a pane that has none.
    assert_eq!(drag(None, &ran("\x1b]6973;;file:///C:/r\x07", "ls")), (false, false));
    let wrong = "\x1b]6973;0123456789abcdef0123456789abcdee;file:///C:/r\x07";
    assert_eq!(drag(Some(s), &ran(wrong, "ls")), (false, false));
    assert_eq!(
        drag(Some(s), &ran(&format!("\x1b]6973;{s};file:///C:/x\x07"), "ls")),
        (false, false)
    );
    let long = format!("\x1b]6973;{s};file:///C:/r{}\x07", "/x".repeat(1100));
    assert_eq!(drag(Some(s), &ran(&long, "ls")), (false, false));
    // Only a listing command, alone: not ssh, a line the history kept out, or one that runs more.
    assert_eq!(drag(Some(s), &ran(&proof, "git%20status")), (true, true));
    for line in [
        "ssh%20evil",
        "",
        "clear%3B%20ssh%20evil",
        "%26%20ssh%20evil",
        "Enter-PSSession%20srv",
        "ls%20%24(ssh%20x)",
    ] {
        assert_eq!(drag(Some(s), &ran(&proof, line)), (true, false), "{line}");
    }
    // A 133;D from the command itself, with no proven prompt after it.
    let p = prompt(&proof);
    assert_eq!(
        drag(Some(s), &format!("{p}\x1b]133;C\x07\r\nnotes.md\x1b]133;D;0\x07")),
        (true, false)
    );
    // A newer command has started.
    let running = format!("{}\x1b]133;C\x07", ran(&proof, "ls"));
    assert_eq!(drag(Some(s), &running), (true, false));
    // A proof with no prompt after it is used up by the next mark, not kept for a program's 133;A.
    let unmarked = format!("\x1b]7;file:///C:/r\x07{proof}$ \x1b]133;C\x07\r\n\x1b]133;A\x07\x1b]133;C\x07notes.md");
    assert!(!drag(Some(s), &unmarked).0);
    // A link the whole selection carries.
    let link = "\x1b]8;;file://server/home/r/a.md\x07a.md\x1b]8;;\x07";
    let events = vec![
        out(link),
        mouse(MouseAction::Press, 0.0, 0.0),
        mouse(MouseAction::Motion, 3.0, 0.0),
    ];
    let d = queued_with(20, 4, None, events).1.dragged.unwrap();
    assert_eq!(
        (d.link.as_deref(), d.report.as_str()),
        (Some("file://server/home/r/a.md"), "")
    );
}

#[test]
fn the_shell_reports_its_folder() {
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    let (_, last) = queued(vec![out("\x1b]7;file://build-box/home/me/src%20x\x1b\\")]);
    assert_eq!(last.pwd, "file://build-box/home/me/src%20x");
}

#[test]
fn keys_are_encoded_as_the_program_asks() {
    use kurrilo_config::keybind::CTRL;
    let press = |scan, mods, text: Option<&str>| KeyPress {
        scan,
        action: KeyAction::Press,
        mods,
        consumed: 0,
        caps_lock: false,
        num_lock: false,
        text: text.map(Into::into),
        unshifted: text.and_then(|t| t.chars().next()),
    };
    let key = |scan, mods, text| Event::Key(press(scan, mods, text));
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    // Typing, Ctrl+C, and the cursor keys before and after a program asks for application mode.
    let (written, _) = queued(vec![
        key(0x1E, 0, Some("a")),
        key(0x2E, CTRL, Some("c")),
        key(0xE048, 0, None),
        out("\x1b[?1h"),
        key(0xE048, 0, None),
    ]);
    assert_eq!(written, b"a\x03\x1b[A\x1bOA");
    // Enter is typing: the view goes back to the prompt.
    let (_, frame) = queued(vec![out(&"x\r\n".repeat(5)), Event::Wheel(-3), key(0x1C, 0, None)]);
    assert_eq!(
        frame.lines[1]
            .iter()
            .map(|c| c.text.as_str())
            .collect::<String>()
            .trim(),
        ""
    );
    // Ctrl+Shift+C, unbound when nothing is selected, isn't Ctrl+C, nor text a shell would print.
    let (written, _) = queued(vec![Event::Key(KeyPress {
        unshifted: Some('c'),
        ..press(0x2E, CTRL | kurrilo_config::keybind::SHIFT, Some("C"))
    })]);
    assert_eq!(written, b"");
    // A program using the Kitty keyboard protocol tells Escape from the start of a sequence.
    let (written, _) = queued(vec![out("\x1b[>1u"), key(0x01, 0, None)]);
    assert_eq!(written, b"\x1b[27u");
}

#[test]
fn the_mouse_selects_and_copies_or_goes_to_a_program_that_asks() {
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    // Cells 10 by 20 pixels; the second row, from its second to its fourth cell.
    let mouse = |action, button, col: f32, clicks| {
        Event::Mouse(MouseInput {
            action,
            button,
            mods: 0,
            at: [col * 10.0 + 5.0, 25.0],
            cell: (10, 20),
            clicks,
        })
    };
    let left = Some(MouseButton::Left);
    let (_, frame) = queued(vec![
        out("hello\r\nworld wide"),
        mouse(MouseAction::Press, left, 1.0, 1),
        mouse(MouseAction::Motion, left, 3.0, 1),
        mouse(MouseAction::Release, left, 3.0, 1),
        Event::Copy,
    ]);
    assert_eq!(frame.copied.as_deref(), Some("orl"));
    // Copied as the button goes up, and again by the key.
    assert_eq!((frame.selected, frame.copies), (Some((1, 3)), 2));
    // The selected cells swap their colours.
    assert_eq!(frame.lines[1][2].bg, frame.lines[0][0].fg);
    // A double click takes the word.
    let (_, frame) = queued(vec![
        out("hello\r\nworld wide"),
        mouse(MouseAction::Press, left, 7.0, 2),
        Event::Copy,
    ]);
    assert_eq!(frame.copied.as_deref(), Some("wide"));
    // A program that asks for the mouse (SGR, mode 1006) gets the click instead.
    let (written, frame) = queued(vec![
        out("\x1b[?1000h\x1b[?1006h"),
        mouse(MouseAction::Press, left, 2.0, 1),
        mouse(MouseAction::Release, left, 2.0, 1),
    ]);
    assert_eq!(written, b"\x1b[<0;3;2M\x1b[<0;3;2m");
    assert_eq!(frame.selected, None);
    // Sub-cell drag motion within the same cell is deduplicated so high-polling mice don't flood ConPTY/SSH.
    let (written, _) = queued(vec![
        out("\x1b[?1002h\x1b[?1006h"),
        mouse(MouseAction::Press, left, 2.0, 1),
        mouse(MouseAction::Motion, left, 2.1, 1),
        mouse(MouseAction::Motion, left, 2.2, 1),
        mouse(MouseAction::Motion, left, 2.3, 1),
        mouse(MouseAction::Motion, left, 3.1, 1),
        mouse(MouseAction::Motion, left, 3.4, 1),
        mouse(MouseAction::Release, left, 3.4, 1),
    ]);
    assert_eq!(written, b"\x1b[<0;3;2M\x1b[<32;3;2M\x1b[<32;4;2M\x1b[<0;4;2m");
    // SGR-Pixel (?1016h) stays on 1-based SGR cell coordinates so leaked ?1016h from a multiplexer never sends pixels.
    let (written, _) = queued(vec![
        out("\x1b[?1000h\x1b[?1006h\x1b[?1016h"),
        mouse(MouseAction::Press, left, 2.0, 1),
        mouse(MouseAction::Release, left, 2.0, 1),
    ]);
    assert_eq!(written, b"\x1b[<0;3;2M\x1b[<0;3;2m");
    // A click that wobbles within its cell selects nothing; a drag whose start the program has cleared away ends.
    let (_, frame) = queued(vec![
        out("hello\r\nworld wide"),
        mouse(MouseAction::Press, left, 1.0, 1),
        mouse(MouseAction::Motion, left, 1.2, 1),
    ]);
    assert_eq!(frame.selected, None);
    let mut events = vec![out(&"line\r\n".repeat(30))];
    events.extend([
        mouse(MouseAction::Press, left, 1.0, 1),
        out("\x1b[?1049h\x1b[3J"),
        mouse(MouseAction::Motion, left, 3.0, 1),
    ]);
    assert_eq!(queued(events).1.selected, None);
}

#[test]
fn a_script_reads_a_pane_and_types_into_it() {
    let ran = "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07a\r\nb\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ";
    let asks = |before: &str, asks: Vec<(Ask, u64)>| {
        let mut events = vec![Event::Output(format!("{ran}{before}").into_bytes())];
        let answers: Vec<_> = asks
            .into_iter()
            .map(|(ask, wait)| {
                let (reply, answer) = mpsc::channel();
                let deadline = Instant::now() + Duration::from_secs(wait);
                events.push(Event::Control(Asked { ask, deadline, reply }));
                answer
            })
            .collect();
        let (sent, frame) = queued_at(20, 4, events);
        let answers: Vec<_> = answers.iter().map(|a| a.try_recv().ok()).collect();
        (String::from_utf8(sent).unwrap(), answers, frame.selected)
    };
    let read = |what, lines| (Ask::Read { what, lines }, 5);
    let send = |text: &str, enter| {
        (
            Ask::Send {
                text: text.into(),
                enter,
            },
            5,
        )
    };
    let (sent, answers, selected) = asks(
        "",
        vec![
            read(Read::LastOutput, 100),
            read(Read::Screen, 2),
            read(Read::Scrollback, 100),
            send("echo hi", true),
            send("a\nb", false),
            send("", true),
            (
                Ask::Send {
                    text: "late".into(),
                    enter: true,
                },
                0,
            ),
        ],
    );
    let ok = |text: &str| Some(Ok(text.to_owned()));
    assert_eq!(answers[..4], [ok("a\nb"), ok("b\n$"), ok("$ ls\na\nb\n$"), ok("")]);
    for refused in &answers[4..6] {
        assert!(
            matches!(refused, Some(Err(e)) if e.starts_with("refused")),
            "{refused:?}"
        );
    }
    assert_eq!(answers[6], None, "given up on");
    assert_eq!((sent.as_str(), selected), ("echo hi\r", None));
    // Bracketed paste, which printed bytes can turn on, lets no line break through; control characters are spaces,
    // so text can't end the paste.
    let (sent, answers, _) = asks("\x1b[?2004h", vec![send("a\nb", true), send("a\x01\x1b[201~b", false)]);
    assert!(matches!(&answers[0], Some(Err(e)) if e.starts_with("refused")));
    assert_eq!((sent.as_str(), &answers[1]), ("\x1b[200~a  [201~b\x1b[201~", &ok("")));
}

#[test]
fn a_click_on_the_line_at_a_prompt_moves_the_cursor_there() {
    // "$ echo 中x" typed at a prompt, a faint suggestion " hi" after it, the cursor after the x (column 10).
    let typed = "\x1b]133;A\x07$ \x1b]133;B\x07echo 中x\x1b[2m hi\x1b[0m\x1b[3D";
    let click = |before: &str, col: u16, row: u16| {
        let mouse = |action| {
            Event::Mouse(MouseInput {
                action,
                button: Some(MouseButton::Left),
                mods: 0,
                at: [f32::from(col) * 10.0 + 5.0, f32::from(row) * 20.0 + 5.0],
                cell: (10, 20),
                clicks: 1,
            })
        };
        let out = Event::Output(format!("{typed}{before}").into_bytes());
        let (sent, _) = queued_at(20, 2, vec![out, mouse(MouseAction::Press), mouse(MouseAction::Release)]);
        String::from_utf8(sent).unwrap()
    };
    // Left to the c of echo: six characters, 中 one of them.
    assert_eq!(click("", 3, 0), "\x1b[D".repeat(6));
    // From there right to the x; past the plain text, on the suggestion, it stops at the end.
    assert_eq!(click("\x1b[4G", 9, 0), "\x1b[C".repeat(5));
    assert_eq!(click("\x1b[4G", 15, 0), "\x1b[C".repeat(6));
    // Nothing for a click off the cursor's row, nor on it once the command has started, nor with the setting off.
    assert_eq!(click("\r\n", 3, 0), "");
    assert_eq!(click("\x1b]133;C\x07\r\n", 3, 1), "");
    let off = Config {
        cursor_click_to_move: false,
        ..Config::default()
    };
    let mouse = |action| {
        Event::Mouse(MouseInput {
            action,
            button: Some(MouseButton::Left),
            mods: 0,
            at: [35.0, 5.0],
            cell: (10, 20),
            clicks: 1,
        })
    };
    let events = vec![
        Event::Config(Box::new(off)),
        Event::Output(typed.as_bytes().to_vec()),
        mouse(MouseAction::Press),
        mouse(MouseAction::Release),
    ];
    assert_eq!(queued_at(20, 2, events).0, b"");
}

#[test]
fn a_drag_keeps_its_start_when_full_scrollback_is_pruned() {
    let lines =
        |range: std::ops::Range<u32>| Event::Output(range.map(|i| format!("{i}\r\n")).collect::<String>().into());
    let mouse = |action, row: f32| {
        Event::Mouse(MouseInput {
            action,
            button: Some(MouseButton::Left),
            mods: 0,
            at: [5.0, row * 20.0 + 5.0],
            cell: (10, 20),
            clicks: 1,
        })
    };
    // Row 0 shows 10999 when it is pressed. 4,000 lines later the oldest pages have gone (about 6,800 lines are kept
    // at this width), and the drag ends on row 0.
    let (_, frame) = queued(vec![
        lines(0..11_000),
        mouse(MouseAction::Press, 0.0),
        lines(11_000..15_000),
        mouse(MouseAction::Motion, 0.0),
        mouse(MouseAction::Release, 0.0),
        Event::Copy,
    ]);
    assert!(frame.copied.unwrap().starts_with("10999\n11000\n"));
}

#[test]
fn over_ssh_select_output_takes_the_last_remote_command_only() {
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    let ssh = "\x1b]133;A\x07PS> \x1b]133;B\x07ssh remote\r\n\x1b]133;C;cmdline_url=ssh%20remote\x07Welcome\r\n";
    let remote = "me@remote:~$ ls\r\na\r\nb\r\nme@remote:~$ find\r\nc\r\nd\r\nme@remote:~$ ";
    let copied = |events| queued(events).1.copied;
    assert_eq!(
        copied(vec![out(ssh), out(remote), Event::SelectOutput, Event::Copy]).as_deref(),
        Some("c\nd")
    );
    let first = "me@remote:~$ ls\r\na\r\nme@remote:~$ ";
    assert_eq!(
        copied(vec![out(ssh), out(first), Event::SelectOutput, Event::Copy]).as_deref(),
        Some("a")
    );
    // A local build still printing a line isn't a prompt: its output so far, as before.
    let build = "\x1b]133;A\x07PS> \x1b]133;B\x07make\r\n\x1b]133;C;cmdline_url=make\x07cc a.c\r\nBuilding 45%";
    assert_eq!(
        copied(vec![out(build), Event::SelectOutput, Event::Copy]).as_deref(),
        Some("cc a.c\nBuilding 45%")
    );
    // Just logged in: no command yet, so nothing rather than the whole session.
    assert_eq!(
        copied(vec![out(ssh), out("me@remote:~$ "), Event::SelectOutput, Event::Copy]),
        None
    );
}

#[test]
fn the_shell_marks_prompts_and_commands() {
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    let (a, b) = ("\x1b]133;A\x07$ ", "\x1b]133;B\x07");
    let (_, frame) = queued(vec![
        out(&format!(
            "{a}{b}false\r\n\x1b]133;C;cmdline_url=false\x07\x1b]133;D;1\x07"
        )),
        // An empty line is no command.
        out(&format!("{a}{b}\r\n\x1b]133;D;0\x07")),
        out(&format!(
            "{a}{b}echo hi\r\n\x1b]133;C;cmdline_url=echo%20hi\x07hi\r\n\x1b]133;D;0\x07{a}"
        )),
        Event::SelectOutput,
        Event::Copy,
    ]);
    let marks: Vec<_> = frame.marks.iter().map(|m| (m.row, m.failed, m.ran, m.line)).collect();
    assert_eq!(
        marks,
        [
            (0, true, true, true),
            (1, false, false, false),
            (2, false, true, true),
            (4, false, false, false)
        ]
    );
    assert_eq!(frame.folder, "");
    assert_eq!(frame.scroll, (5, 3, 2));
    let last = frame.last.unwrap();
    assert_eq!((last.command.as_str(), last.exit), ("echo hi", Some(0)));
    // Only the finished commands whose prompts are in view.
    assert!(frame.finished.is_empty());
    assert_eq!(frame.copied.as_deref(), Some("hi"));
    // Back a prompt from the bottom, the finished `echo hi` is in view.
    let (_, frame) = queued(vec![
        out(&format!(
            "{a}{b}echo hi\r\n\x1b]133;C;cmdline_url=echo%20hi\x07hi\r\n\x1b]133;D;0\x07{a}"
        )),
        Event::Scroll(ScrollViewport::DeltaPrompt(-1)),
    ]);
    assert_eq!(frame.finished.len(), 1);
    assert_eq!(frame.finished[0].0, 0);
    // The folder is the one reported before the newest prompt: a command's output can't change it, and a prompt
    // marked twice is one mark.
    let (_, frame) = queued(vec![out(&format!(
        "\x1b]7;file:///C:/src\x07\x1b]133;A\x07{a}{b}x\r\n\x1b]133;C\x07\x1b]7;file:///C:/evil\x07"
    ))]);
    assert_eq!((frame.folder.as_str(), frame.marks.len()), ("file:///C:/src", 1));
}

#[test]
fn a_kitty_image_is_in_the_frame_with_its_pixels_and_place() {
    // A 2x1 RGB image (red, green) at the cursor on the second row, stretched over 3 columns, below the text.
    let frame = find_at(
        10,
        3,
        "x\r\n\x1b_Ga=T,f=24,s=2,v=1,c=3,r=1,z=-1,q=2;/wAAAP8A\x1b\\",
        vec![],
    );
    let [image] = &frame.images[..] else {
        panic!("{:?}", frame.images)
    };
    assert_eq!((image.width, image.height), (2, 1));
    assert_eq!(&image.pixels[..], [255, 0, 0, 255, 0, 255, 0, 255]);
    assert_eq!((image.cell, image.size, image.source), ((0, 1), (24, 16), [0, 0, 2, 1]));
    assert_eq!(image.layer, Layer::BelowText);
}

#[test]
fn images_come_only_as_data_and_at_most_256_of_them() {
    // A program may not have kurrilo read a file, here a 1x1 RGB image named as a temporary file must be, by path or
    // as a temporary file.
    let name = format!("tty-graphics-protocol-kurrilo-{}", std::process::id());
    let file = std::env::temp_dir().join(name);
    let path = base64(file.to_str().unwrap().as_bytes());
    for medium in ["f", "t"] {
        std::fs::write(&file, [255, 0, 0]).unwrap();
        let frame = find_at(
            10,
            3,
            &format!("\x1b_Ga=T,t={medium},f=24,s=1,v=1,q=2;{path}\x1b\\"),
            vec![],
        );
        assert!(frame.images.is_empty(), "t={medium}");
    }
    std::fs::remove_file(file).unwrap();
    let many: String = (1..=300)
        .map(|i| format!("\x1b_Ga=T,f=24,s=1,v=1,i={i},C=1,q=2;/wAA\x1b\\"))
        .collect();
    assert_eq!(find_at(10, 3, &many, vec![]).images.len(), 256);
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes
        .chunks(3)
        .flat_map(|c| {
            let n = c
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
            (0..4).map(move |i| {
                if i <= c.len() {
                    ABC[(n >> (18 - 6 * i) & 63) as usize] as char
                } else {
                    '='
                }
            })
        })
        .collect()
}

#[test]
fn a_command_whose_prompt_is_above_the_view_has_it_pinned_there() {
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    let ran = format!(
        "\x1b]133;A\x07$ \x1b]133;B\x07seq\r\n\x1b]133;C;cmdline_url=seq\x07{}",
        (1..=8).map(|n| format!("{n}\r\n")).collect::<String>()
    );
    let first = |frame: &Frame| frame.lines[0].iter().map(|c| c.text.as_str()).collect::<String>();
    // At the bottom the first row is live: no header.
    let (_, frame) = queued_at(20, 4, vec![out(&ran)]);
    assert_eq!(frame.header, None);
    let (_, frame) = queued_at(20, 4, vec![out(&ran), Event::Scroll(ScrollViewport::Delta(-1))]);
    let header = frame.header.clone().unwrap();
    assert_eq!((header.row, header.finished, header.since.is_some()), (0, None, true));
    assert_eq!(first(&frame).trim_end(), "$ seq");
    // Finished, and scrolled to its prompt: no header.
    let (_, frame) = queued_at(
        20,
        4,
        vec![out(&ran), out("\x1b]133;D;0\x07"), Event::Scroll(ScrollViewport::Top)],
    );
    assert_eq!((&frame.header, first(&frame).trim_end()), (&None, "$ seq"));
    // Not while the find bar is open.
    let (_, frame) = queued_at(20, 4, vec![out(&ran), Event::Find(Find::Needle("x".into(), false))]);
    assert_eq!(frame.header, None);
}

/// Regex search: the first `n` cells' backgrounds of row `y`.
fn lit(frame: &Frame, y: usize, n: usize) -> Vec<bool> {
    frame.lines[y][..n].iter().map(|c| c.bg != [0x28, 0x2C, 0x34]).collect()
}

fn grep_at(cols: u16, rows: u16, output: &str, pattern: &str) -> Frame {
    find_at(
        cols,
        rows,
        output,
        vec![Event::Find(Find::Needle(pattern.into(), true))],
    )
}

#[test]
fn a_regex_lights_the_cells_it_matches() {
    let frame = grep_at(30, 3, "error[E0425] error[x]\r\nERROR[E1]", r"error\[E\d+\]");
    assert_eq!(frame.search, Some(Found::Matches(None, 2, false)), "case is ignored");
    assert_eq!(lit(&frame, 0, 14), [[true; 12].as_slice(), &[false; 2]].concat());
    assert_eq!(lit(&frame, 1, 10), [[true; 9].as_slice(), &[false]].concat());
    // After a wide character, the match is on the x, not its spacer.
    assert_eq!(lit(&grep_at(10, 2, "界x", "x"), 0, 4), [false, false, true, false]);
}

#[test]
fn a_regex_sees_a_line_as_printed() {
    // `foo bar` wrapped at its space keeps the space; a short row and one with trailing spaces both end at their text.
    let frame = grep_at(4, 3, "foo bar", "o b");
    assert_eq!(
        (lit(&frame, 0, 4), lit(&frame, 1, 4)),
        (vec![false, false, true, true], vec![true, false, false, false])
    );
    let frame = grep_at(10, 3, "ab\r\ncd   ", "b$|d$");
    assert_eq!(frame.search, Some(Found::Matches(None, 2, false)));
    // A match inside a character's bytes lights the character, and nothing panics.
    let frame = grep_at(10, 2, "中a", r"(?-u)\xB8");
    assert_eq!(
        (frame.search, lit(&frame, 0, 3)),
        (Some(Found::Matches(None, 1, false)), vec![true, true, false])
    );
}

#[test]
fn a_bad_pattern_says_so_and_lights_nothing() {
    let frame = grep_at(20, 2, "error[E0425]", r"error\[E(\d+");
    assert_eq!(
        (frame.search, lit(&frame, 0, 12)),
        (Some(Found::BadPattern), vec![false; 12])
    );
    // Too big an automaton is refused too.
    assert_eq!(grep_at(20, 2, "x", r"\w{100}x").search, Some(Found::BadPattern));
}

#[test]
fn a_crafted_regex_stops_at_its_budget() {
    // One find of this over 4 KiB of `ab` takes ~70 ms in a release build; every find, ~2 minutes (round 2, MF3).
    let alts: Vec<String> = (0..10)
        .map(|i| format!("{}[ab]{{{}}}{}", ["a", "b"][i % 2], 300 - i, (b'd' + i as u8) as char))
        .collect();
    let pattern = format!("(?-u)[ab]*(?:{})|[ab]", alts.join("|"));
    let text = "ab".repeat(2100);
    let started = std::time::Instant::now();
    let frame = grep_at(200, 25, &text, &pattern);
    assert!(
        matches!(frame.search, Some(Found::Matches(_, _, true))),
        "{:?}",
        frame.search
    );
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}

#[test]
fn a_row_that_changed_is_not_lit_and_the_pane_runs_on() {
    let frame = find_at(
        10,
        3,
        "ab",
        vec![
            Event::Find(Find::Needle("ab".into(), true)),
            Event::Find(Find::Next { covered: 0 }),
            Event::Output(b"\x1b[2J\x1b[3J\x1b[Hzz".to_vec()),
        ],
    );
    assert_eq!(
        (frame.search, lit(&frame, 0, 2)),
        (Some(Found::Matches(Some(1), 1, false)), vec![false, false])
    );
}

#[test]
fn a_line_longer_than_the_budget_still_lights_the_view() {
    // 1 MB without a newline (round 3, MF-A): searched a piece at a time, from the view up.
    let frame = grep_at(200, 10, &format!("{}x", "a".repeat(1_000_000)), "x");
    assert_eq!(
        frame.search.map(|f| matches!(f, Found::Matches(_, n, _) if n >= 1)),
        Some(true)
    );
    assert!(
        frame
            .lines
            .iter()
            .any(|row| row.iter().any(|c| c.bg != [0x28, 0x2C, 0x34]))
    );
}

#[test]
fn a_cell_holds_one_match_so_steps_move() {
    // Each é is e and a combining accent: two matches of `.` in one cell count once.
    let frame = find_at(
        10,
        2,
        "e\u{301} e\u{301}",
        vec![
            Event::Find(Find::Needle(".".into(), true)),
            Event::Find(Find::Next { covered: 0 }),
            Event::Find(Find::Next { covered: 0 }),
        ],
    );
    assert_eq!(frame.search, Some(Found::Matches(Some(2), 3, false)));
}

#[test]
fn find_in_output_searches_one_command() {
    // Two commands that each print an x; marks are numbered from 0.
    let ran = |c: &str, out: &str| {
        format!("\x1b]133;A\x07$ \x1b]133;B\x07{c}\r\n\x1b]133;C;cmdline_url={c}\x07{out}\r\n\x1b]133;D;0\x07")
    };
    let text = format!("{}{}\x1b]133;A\x07$ ", ran("first", "x"), ran("second", "x y"));
    let find = |within| {
        find_at(
            20,
            6,
            &text,
            vec![
                Event::Find(Find::Within(within)),
                Event::Find(Find::Needle("x".into(), false)),
            ],
        )
    };
    let frame = find(Some(0));
    assert_eq!(
        (frame.search, frame.within.as_deref()),
        (Some(Found::Matches(None, 1, false)), Some("first"))
    );
    assert_eq!((lit(&frame, 1, 1), lit(&frame, 3, 1)), (vec![true], vec![false]));
    // Everywhere again: plain text, libghostty's search.
    let frame = find(None);
    assert_eq!(
        (frame.search, frame.within),
        (Some(Found::Matches(None, 2, false)), None)
    );
}

#[test]
fn a_programs_copies_reach_the_clipboard_each_time_unless_denied() {
    // Programs copy with OSC 52 ("c", base64): "first", then "two\r\nlines". On the main screen kurrilo shows its notice.
    let osc = |to: &str, b64: &str| Event::Output(format!("\x1b]52;{to};{b64}\x07").into_bytes());
    let (_, frame) = queued(vec![osc("c", "Zmlyc3Q="), osc("c", "dHdvDQpsaW5lcw==")]);
    assert_eq!(
        (frame.copies, frame.copied.as_deref(), frame.copy_notice),
        (2, Some("two\nlines"), true)
    );
    // On the alternate screen (herdr, tmux, vim), OSC 52 still copies to the clipboard without kurrilo's own notice,
    // so it doesn't overlap the TUI's; a kurrilo-initiated copy on the alternate screen still shows it.
    let alt = || Event::Output(b"\x1b[?1049hme@server:~$ echo hi\r\nhi\r\nme@server:~$ ".to_vec());
    let (_, frame) = queued_at(30, 4, vec![alt(), osc("c", "Zmlyc3Q=")]);
    assert_eq!(
        (frame.copies, frame.copied.as_deref(), frame.copy_notice),
        (1, Some("first"), false)
    );
    let (_, frame) = queued_at(
        30,
        4,
        vec![
            alt(),
            osc("c", "Zmlyc3Q="),
            Event::Block(None, kurrilo_vt::Block::CopyOutput),
        ],
    );
    assert_eq!(
        (frame.copies, frame.copied.as_deref(), frame.copy_notice),
        (2, Some("hi"), true)
    );
    // Its primary selection is the one clipboard too; a query reads nothing back, and clearing it does nothing.
    let (written, frame) = queued(vec![osc("p", "Zmlyc3Q="), osc("c", "?"), osc("c", "")]);
    assert_eq!((frame.copies, written.is_empty()), (1, true));
    let deny = Config {
        clipboard_write: false,
        ..Config::default()
    };
    let (_, frame) = queued(vec![Event::Config(Box::new(deny)), osc("c", "Zmlyc3Q=")]);
    assert_eq!((frame.copies, frame.copied), (0, None));
}

#[test]
fn a_command_line_counts_as_the_shells_only_with_the_secret_just_before_it() {
    let s = "0123456789abcdef0123456789abcdef";
    let proof = |what: &str| format!("\x1b]6973;{s};{what}\x07");
    let prompt = format!(
        "\x1b]7;file:///C:/r\x07{}\x1b]133;A\x07$ \x1b]133;B\x07",
        proof("file:///C:/r")
    );
    let ran = |output: String| {
        let events = vec![Event::Output(output.into_bytes())];
        queued_with(20, 4, Some(s), events).1.ran
    };
    let ssh = Some(("file:///C:/r".to_string(), "ssh server".to_string()));
    let c = format!("{}\x1b]133;C;cmdline_url=ssh%20server\x07", proof("C"));
    assert_eq!(ran(format!("{prompt}{c}")), ssh);
    // The remote's own prompt, a forged end or command, and no folder report keep it.
    let remote = "\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07\x1b]133;C;cmdline_url=ssh%20evil\x07";
    assert_eq!(ran(format!("{prompt}{c}{remote}")), ssh);
    // No proof, the proof for something else, or one used up by another mark first.
    assert_eq!(ran(format!("{prompt}\x1b]133;C;cmdline_url=ssh%20server\x07")), None);
    assert_eq!(
        ran(format!("{prompt}{}\x1b]133;C;cmdline_url=ssh%20server\x07", proof("D"))),
        None
    );
    let used = format!("{}\x1b]133;D;0\x07\x1b]133;C;cmdline_url=ssh%20server\x07", proof("C"));
    assert_eq!(ran(format!("{prompt}{used}")), None);
    // The shell's next prompt has no command yet.
    assert_eq!(ran(format!("{prompt}{c}\r\n\x1b]133;D;0\x07{prompt}")), None);
}

#[test]
fn a_badge_goes_with_its_cleared_prompt() {
    let prompt = |i: usize| format!("\x1b]133;A\x07$ \x1b]133;B\x07c{i}\r\n\x1b]133;C\x07out\r\n\x1b]133;D;1\x07");
    let history: String = (0..12).map(prompt).collect();
    let rows = |tail: &str| {
        let (_, f) = queued_at(30, 8, vec![Event::Output(format!("{history}{tail}").into_bytes())]);
        f.finished.iter().map(|(r, _)| *r).collect::<Vec<_>>()
    };
    assert_eq!(rows(""), [1, 3, 5]);
    // A `clear`, a redraw from the top, and lines erased or written over must not leave badges on blank rows.
    for tail in ["\x1b[2J\x1b[3J\x1b[Hhello", "\x1b[H\x1b[J", "\x1b[6A\x1b[0Jredrawn"] {
        assert_eq!(rows(tail), [0u16; 0], "{tail:?}");
    }
    assert_eq!(rows("\x1b[6A\x1b[2K\x1b[2B\x1b[2Kx"), [5]);
    assert_eq!(rows("\x1b[6A\rABCDEFG"), [3, 5]);
    // A prompt that starts with a new line, an empty one, and one that starts with a colour keep theirs.
    for shape in [
        "\x1b]133;A\x07\r\n$ \x1b]133;B\x07",
        "\x1b]133;A\x07\x1b]133;B\x07",
        "\x1b]133;A\x07\x1b[32m$ \x1b[0m\x1b]133;B\x07",
    ] {
        let ran = format!("{shape}c\r\n\x1b]133;C\x07out\r\n\x1b]133;D;1\x07");
        let (_, f) = queued_at(30, 8, vec![Event::Output(ran.into_bytes())]);
        assert_eq!(f.finished.len(), 1, "{shape:?}");
    }
}

#[test]
fn alt_screen_and_sync_output_keep_place_marks() {
    let s = "0123456789abcdef0123456789abcdef";
    let proof = |what: &str| format!("\x1b]6973;{s};{what}\x07");
    let ssh = format!(
        "\x1b]7;file:///C:/r\x07{}\x1b]133;A\x07$ \x1b]133;B\x07{}\x1b]133;C;cmdline_url=ssh%20server\x07",
        proof("file:///C:/r"),
        proof("C")
    );
    let (_, normal) = queued_with(20, 4, Some(s), vec![Event::Output(ssh.as_bytes().to_vec())]);
    assert!(!normal.alt);
    let (_, in_alt) = queued_with(
        20,
        4,
        Some(s),
        vec![Event::Output(format!("{ssh}\x1b[?1049hhi").into_bytes())],
    );
    assert!(in_alt.alt);
    let (_, left_alt) = queued_with(
        20,
        4,
        Some(s),
        vec![Event::Output(format!("{ssh}\x1b[?1049hhi\x1b[?1049l").into_bytes())],
    );
    assert!(!left_alt.alt);
    // Starting synchronized output holds the previous frame, which must still carry alt, folder, and ran.
    let (events, receiver) = mpsc::channel();
    let (frames_tx, frames) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        kurrilo_vt::run(20, 4, &Config::default(), Some(s), std::io::sink(), receiver, |f| {
            let _ = frames_tx.send(f);
        })
        .unwrap()
    });
    events
        .send(Event::Output(format!("{ssh}\x1b[?1049hready").into_bytes()))
        .unwrap();
    let first = frames.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(first.alt);
    events.send(Event::Output(b"\x1b[?2026hpartial".to_vec())).unwrap();
    let held = frames.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(held.alt);
    assert_eq!(held.folder, "file:///C:/r");
    assert_eq!(held.ran, Some(("file:///C:/r".to_string(), "ssh server".to_string())));
    drop(events);
    thread.join().unwrap();
}

#[test]
fn dragged_via_tracks_proven_ssh_per_mark_and_clears_across_prompts() {
    let s = "0123456789abcdef0123456789abcdef";
    let proof = |what: &str| format!("\x1b]6973;{s};{what}\x07");
    let local_prompt = |folder: &str| format!("\x1b]7;{folder}\x07{}\x1b]133;A\x07PS> \x1b]133;B\x07", proof(folder));
    let local_cmd = |cmd: &str| format!("{}\x1b]133;C;cmdline_url={cmd}\x07\r\n", proof("C"));
    let remote_prompt = |folder: &str| format!("\x1b]7;{folder}\x07\x1b]133;A\x07$ \x1b]133;B\x07");
    let select_row = |row: f32| {
        let m = |action, col: f32| {
            Event::Mouse(MouseInput {
                action,
                button: Some(MouseButton::Left),
                mods: 0,
                at: [col * 10.0 + 5.0, row * 20.0 + 5.0],
                cell: (10, 20),
                clicks: 1,
            })
        };
        [
            m(MouseAction::Press, 0.0),
            m(MouseAction::Motion, 4.0),
            m(MouseAction::Release, 4.0),
        ]
    };

    // Sequential SSH sessions (alice then bob) plus exit back to local prompt: each listing keeps its own via.
    let seq = format!(
        "{}{}{}\x1b]133;C\x07\r\na.txt\r\n{}{}{}\x1b]133;C\x07\r\nb.txt\r\n{}",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20alice%40server"),
        remote_prompt("file://server/home/alice"),
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20bob%40server"),
        remote_prompt("file://server/home/bob"),
        local_prompt("file:///C:/r"),
    );
    let drag_row = |out: &str, row: f32| {
        let mut events = vec![Event::Output(out.as_bytes().to_vec())];
        events.extend(select_row(row));
        queued_with(30, 12, Some(s), events).1.dragged.unwrap()
    };
    let alice = drag_row(&seq, 2.0);
    assert_eq!(
        (alice.text.as_str(), alice.via.as_deref()),
        ("a.txt", Some("ssh alice@server"))
    );
    let bob = drag_row(&seq, 5.0);
    assert_eq!(
        (bob.text.as_str(), bob.via.as_deref()),
        ("b.txt", Some("ssh bob@server"))
    );

    // Survives > MARKS (1005) remote prompts in a single SSH session.
    let mut many = format!("{}{}", local_prompt("file:///C:/r"), local_cmd("ssh%20alice%40server"));
    for _ in 0..1005 {
        many.push_str(&format!(
            "{}\x1b]133;C\x07\r\n\x1b]133;D;0\x07",
            remote_prompt("file://server/home/alice")
        ));
    }
    many.push_str(&format!(
        "{}\x1b]133;C\x07\r\na.txt",
        remote_prompt("file://server/home/alice")
    ));
    let mut events = vec![Event::Output(many.into_bytes())];
    events.extend(select_row(3.0));
    let last = queued_with(30, 4, Some(s), events).1.dragged.unwrap();
    assert_eq!(
        (last.text.as_str(), last.via.as_deref()),
        ("a.txt", Some("ssh alice@server"))
    );

    // Same-row pop_back() on an idle proven prompt after exit cannot resurrect an exited SSH session.
    let pop_attack = format!(
        "{}{}\x1b]133;D;0\x07{}\r\x1b]7;file://server/home/alice\x07\x1b]133;A\x07\x1b]133;C\x07\r\na.txt",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20alice%40server"),
        local_prompt("file:///C:/r"),
    );
    let popped = drag_row(&pop_attack, 2.0);
    assert_eq!((popped.text.as_str(), popped.via.as_deref()), ("a.txt", None));

    // Theme-overwritten OSC 7 (proof != pwd) clears stale alice@server, and a new proven C updates to bob@server.
    let theme_then_bob = format!(
        "{}{}\x1b]133;D;0\x07{}\x1b]7;file:///C:/theme\x07\x1b]133;A\x07PS> \x1b]133;B\x07{}{}\x1b]133;C\x07\r\nb.txt",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20alice%40server"),
        proof("file:///C:/r"),
        local_cmd("ssh%20bob%40server"),
        remote_prompt("file://server/home/bob"),
    );
    let updated = drag_row(&theme_then_bob, 3.0);
    assert_eq!(
        (updated.text.as_str(), updated.via.as_deref()),
        ("b.txt", Some("ssh bob@server"))
    );

    // Truncated prompt proof followed by an empty/hidden proven command clears stale alice@server too.
    let hidden_cmd = format!(
        "{}{}\x1b]133;D;0\x07\x1b]7;file:///C:/r\x07\x1b]133;A\x07PS> \x1b]133;B\x07{}\x1b]133;C\x07\r\n{}\x1b]133;C\x07\r\na.txt",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20alice%40server"),
        proof("C"),
        remote_prompt("file://server/home/alice"),
    );
    let cleared = drag_row(&hidden_cmd, 3.0);
    assert_eq!((cleared.text.as_str(), cleared.via.as_deref()), ("a.txt", None));

    // Intervening 133;D between 6973 prompt proof and 133;A, and >2048-byte truncated 6973 prompt proof, both clear
    // stale alice@server before any new command runs.
    let intervening_d = format!(
        "{}{}\x1b]133;D;0\x07{}\x1b]133;D;0\x07{}\x1b]133;C\x07\r\na.txt",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20alice%40server"),
        proof("file:///C:/r"),
        remote_prompt("file://server/home/alice"),
    );
    let d_cleared = drag_row(&intervening_d, 2.0);
    assert_eq!((d_cleared.text.as_str(), d_cleared.via.as_deref()), ("a.txt", None));

    let long_url = format!("file:///C:/r{}", "/x".repeat(1100));
    let truncated_proof = format!(
        "{}{}\x1b]133;D;0\x07{}{}\x1b]133;C\x07\r\na.txt",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20alice%40server"),
        proof(&long_url),
        remote_prompt("file://server/home/alice"),
    );
    let t_cleared = drag_row(&truncated_proof, 2.0);
    assert_eq!((t_cleared.text.as_str(), t_cleared.via.as_deref()), ("a.txt", None));

    // herdr on alternate screen carries via from the outer remote prompt, even with bare 133;C (no cmdline_url=herdr,
    // e.g. HISTCONTROL=ignoreboth) or direct `ssh -t` with no remote prompt.
    let herdr_bare = format!(
        "{}{}{}\x1b]133;C\x07\x1b[?1049h\x1b[Ha.txt",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20alice%40server"),
        remote_prompt("file://server/home/alice"),
    );
    let h = drag_row(&herdr_bare, 0.0);
    assert!(h.herdr.is_some());
    assert_eq!(
        (h.text.as_str(), h.report.as_str(), h.via.as_deref()),
        ("a.txt", "file://server/home/alice", Some("ssh alice@server"))
    );
    let direct_ssh = format!(
        "{}{}\x1b[?1049h\x1b[Ha.txt",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20-t%20alice%40server%20herdr"),
    );
    let d = drag_row(&direct_ssh, 0.0);
    assert!(d.herdr.is_some());
    assert_eq!(
        (d.text.as_str(), d.via.as_deref()),
        ("a.txt", Some("ssh -t alice@server herdr"))
    );
    // Exiting ssh back to a local prompt and opening a local TUI (vim) never resurrects the old ssh via,
    // even if a local OSC 6973 proof arrived without a new 133;A.
    let local_vim = format!(
        "{}{}{}{}\x1b[?1049h\x1b[Ha.txt",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20alice%40server"),
        local_prompt("file:///C:/r"),
        local_cmd("vim%20a.txt"),
    );
    let lv = drag_row(&local_vim, 0.0);
    assert_eq!(
        (lv.report.as_str(), lv.proven, lv.via.as_deref()),
        ("file:///C:/r", true, Some("vim a.txt"))
    );
    let cleared_no_prompt = format!(
        "{}{}{}\x1b[?1049h\x1b[Ha.txt",
        local_prompt("file:///C:/r"),
        local_cmd("ssh%20alice%40server"),
        proof("file:///C:/r"),
    );
    let cnp = drag_row(&cleared_no_prompt, 0.0);
    assert_eq!(cnp.via, None);
}

#[test]
fn copy_command_output_works_in_herdr_panes_and_plain_ssh() {
    use kurrilo_vt::Block;
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());

    // 1. Plain SSH without remote shell integration: Block::CopyOutput uses typed_output.
    let ssh = "\x1b]133;A\x07PS> \x1b]133;B\x07ssh remote\r\n\x1b]133;C;cmdline_url=ssh%20remote\x07Welcome\r\n";
    let remote = "me@remote:~$ ls\r\na\r\nb\r\nme@remote:~$ find\r\nc\r\nd\r\nme@remote:~$ ";
    let (_, f) = queued_at(
        40,
        10,
        vec![out(ssh), out(remote), Event::Block(None, Block::CopyOutput)],
    );
    assert_eq!((f.copies, f.copied.as_deref()), (1, Some("c\nd")));

    // 2. Two-pane herdr layout on alternate screen with sidebar, borders, scrollbar, wide chars, and indentation.
    // Sidebar cols 0..8, left pane cols 9..29 (inner 10..28), right pane cols 30..60 (inner 31..59, scrollbar col 58).
    let mut screen = String::from("\x1b[?1049h\x1b[2J");
    screen.push_str("\x1b[1;1Hspaces  │  1  +");
    screen.push_str("\x1b[2;1H        │┌──────────────────┐┌────────────────────────────┐");
    screen.push_str("\x1b[3;1H · left ││me@host1:~$ ls    ││me@host1:~$ echo hi        ▕│");
    screen.push_str("\x1b[4;1H        ││left_only         ││  indented 世界             ▐│");
    screen.push_str("\x1b[5;1H        ││me@host1:~$       ││second line                ▕│");
    screen.push_str("\x1b[6;1H        ││                  ││me@host1:~$                ▕│");
    screen.push_str("\x1b[7;1H        │└──────────────────┘└────────────────────────────┘");
    // Place cursor right after `me@host1:~$ ` in the right pane (row 6, col 43 = 1-based: 30('|') + 12("me@host1:~$ ") + 1).
    screen.push_str("\x1b[6;43H");
    let (_, f) = queued_at(64, 8, vec![out(&screen), Event::Block(None, Block::CopyOutput)]);
    assert_eq!(
        (f.copies, f.copied.as_deref()),
        (1, Some("  indented 世界\nsecond line"))
    );

    // 3. 2-over-1 split with `┴` and titled top border `┌ shell ───┐`: bottom pane with no prior prompt must not
    // scan across the border into the upper pane.
    let mut split = String::from("\x1b[?1049h\x1b[2J");
    split.push_str("\x1b[1;1Hme@host1:~$ echo upper");
    split.push_str("\x1b[2;1Hupper_out             │other");
    split.push_str("\x1b[3;1H──────────────────────┴───────");
    split.push_str("\x1b[4;1Hme@host1:~$ ");
    split.push_str("\x1b[4;13H");
    let (_, f) = queued_at(30, 6, vec![out(&split), Event::Block(None, Block::CopyOutput)]);
    assert_eq!((f.copies, f.copied), (0, None));

    let mut titled = String::from("\x1b[?1049h\x1b[2J");
    titled.push_str("\x1b[1;1H│me@host1:~$ echo above│");
    titled.push_str("\x1b[2;1H┌ shell ───────────────┐");
    titled.push_str("\x1b[3;1H│me@host1:~$           │");
    titled.push_str("\x1b[3;14H");
    let (_, f) = queued_at(30, 5, vec![out(&titled), Event::Block(None, Block::CopyOutput)]);
    assert_eq!((f.copies, f.copied), (0, None));

    // 4. Non-prompt alternate-screen program (e.g. vim) copies nothing.
    let vim = "\x1b[?1049h\x1b[2J\x1b[1;1Hline one\x1b[2;1Hline two\x1b[2;5H";
    let (_, f) = queued_at(30, 6, vec![out(vim), Event::Block(None, Block::CopyOutput)]);
    assert_eq!((f.copies, f.copied), (0, None));
}

#[test]
fn search_copy_copies_matched_line_or_exact_match_including_alt_screen_panes() {
    let out = |s: &str| Event::Output(s.as_bytes().to_vec());
    // 1. Literal search: Find::Copy { line: true } copies the entire line without stepping first.
    let text = "step 1 ok\r\nSUMMARY: all 42 checks passed\r\ndone\r\n";
    let (_, f) = queued_at(
        80,
        10,
        vec![
            out(text),
            Event::Find(Find::Needle("SUMMARY".into(), false)),
            Event::Find(Find::Copy { line: true }),
            Event::Find(Find::End),
        ],
    );
    assert_eq!(
        (f.copies, f.copied.as_deref()),
        (1, Some("SUMMARY: all 42 checks passed"))
    );

    // 2. Literal search: Find::Copy { line: false } copies only the exact match.
    let (_, f) = queued_at(
        80,
        10,
        vec![
            out(text),
            Event::Find(Find::Needle("SUMMARY".into(), false)),
            Event::Find(Find::Copy { line: false }),
            Event::Find(Find::End),
        ],
    );
    assert_eq!((f.copies, f.copied.as_deref()), (1, Some("SUMMARY")));

    // 3. Regex search: Find::Copy { line: false } copies the regex match, line: true copies the full line.
    let (_, f) = queued_at(
        80,
        10,
        vec![
            out(text),
            Event::Find(Find::Needle("42 checks".into(), true)),
            Event::Find(Find::Copy { line: false }),
        ],
    );
    assert_eq!((f.copies, f.copied.as_deref()), (1, Some("42 checks")));

    let (_, f) = queued_at(
        80,
        10,
        vec![
            out(text),
            Event::Find(Find::Needle("^SUMMARY:.*".into(), true)),
            Event::Find(Find::Copy { line: true }),
        ],
    );
    assert_eq!(
        (f.copies, f.copied.as_deref()),
        (1, Some("SUMMARY: all 42 checks passed"))
    );

    // 4. Alternate-screen split pane (herdr-style │ borders): line copy clips to the pane's borders.
    let alt = "\x1b[?1049h\x1b[2J\x1b[1;1Hsidebar │SUMMARY: 99% ok      ▕│right";
    let (_, f) = queued_at(
        40,
        5,
        vec![
            out(alt),
            Event::Find(Find::Needle("SUMMARY".into(), false)),
            Event::Find(Find::Copy { line: true }),
        ],
    );
    assert_eq!((f.copies, f.copied.as_deref()), (1, Some("SUMMARY: 99% ok")));
}

#[test]
fn search_copy_line_unwraps_across_screen_wraps_on_primary_and_alt_panes() {
    let out = |text: &str| Event::Output(text.as_bytes().to_vec());
    let long = "SUMMARY: OK export on 2026-12-12T19:48:27Z: source rsync://198.51.100.10:874/backup generation 20261212T051120Z; /var/data/export/list_20261212T051120Z.csv (0600) sha256 88a0e4e0e2855980d452bd471aee7690e0a0763bd932840b3c616c5653879e21";

    // 1. Primary screen soft-wrapped line (native row.wrap).
    let (_, f) = queued_at(
        60,
        10,
        vec![
            out(&format!("before\r\n{long}\r\nafter\r\n")),
            Event::Find(Find::Needle("SUMMARY".into(), false)),
            Event::Find(Find::Copy { line: true }),
        ],
    );
    assert_eq!((f.copies, f.copied.as_deref()), (1, Some(long)));

    // 2. Alternate-screen split pane (herdr-style │...▕ borders) with hard-wrapped 4-row output painted via CUP.
    let pane_w = 60usize;
    let chunks: Vec<&str> = long
        .as_bytes()
        .chunks(pane_w)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    let mut alt = String::from("\x1b[?1049h\x1b[2J");
    alt.push_str(&format!("\x1b[1;1Hleft│{:<pane_w$}▕│r\r\n", "header line"));
    for (i, chunk) in chunks.iter().enumerate() {
        alt.push_str(&format!("\x1b[{};1Hleft│{:<pane_w$}▕│r", i + 2, chunk));
    }
    alt.push_str(&format!(
        "\x1b[{};1Hleft│{:<pane_w$}▕│r",
        chunks.len() + 2,
        "user@host:~$ "
    ));
    // Match on first row ("SUMMARY") walks down across all 4 rows.
    let (_, f) = queued_at(
        70,
        10,
        vec![
            out(&alt),
            Event::Find(Find::Needle("SUMMARY".into(), false)),
            Event::Find(Find::Copy { line: true }),
        ],
    );
    assert_eq!((f.copies, f.copied.as_deref()), (1, Some(long)));

    // Match on a middle row ("list_20261212") walks both up and down to recover the full line.
    let (_, f) = queued_at(
        70,
        10,
        vec![
            out(&alt),
            Event::Find(Find::Needle("list_20261212".into(), false)),
            Event::Find(Find::Copy { line: true }),
        ],
    );
    assert_eq!((f.copies, f.copied.as_deref()), (1, Some(long)));

    // 3. Alternate-screen TUI word-wrapped output (2-space indent, genuinely word-wrapped at pw = 66).
    let w_rows = [
        "  SUMMARY: OK export on 2026-12-12T19:48:27Z: source",
        "  rsync://198.51.100.10:874/backup generation 20261212T051120Z;",
        "  /var/data/export/list_20261212T051120Z.csv (0600) sha256",
        "  88a0e4e0e2855980d452bd471aee7690e0a0763bd932840b3c616c5653879e21",
    ];
    let pw = 66usize;
    let mut tui = String::from("\x1b[?1049h\x1b[2J");
    for (i, r) in w_rows.iter().enumerate() {
        tui.push_str(&format!("\x1b[{};1H│{:<pw$}│", i + 1, r));
    }
    tui.push_str(&format!("\x1b[{};1H│{:<pw$}│", w_rows.len() + 1, ""));
    tui.push_str(&format!(
        "\x1b[{};1H│{:<pw$}│",
        w_rows.len() + 2,
        "  unrelated next line"
    ));
    let (_, f) = queued_at(
        70,
        12,
        vec![
            out(&tui),
            Event::Find(Find::Needle("SUMMARY".into(), false)),
            Event::Find(Find::Copy { line: true }),
        ],
    );
    assert_eq!((f.copies, f.copied.as_deref()), (1, Some(long)));

    // 4. Separate short lines on alt screen are NOT merged together.
    let short_alt = format!(
        "\x1b[?1049h\x1b[2J\x1b[1;1H│{:<40}│\x1b[2;1H│{:<40}│",
        "SUMMARY: all 42 ok", "done"
    );
    let (_, f) = queued_at(
        45,
        5,
        vec![
            out(&short_alt),
            Event::Find(Find::Needle("SUMMARY".into(), false)),
            Event::Find(Find::Copy { line: true }),
        ],
    );
    assert_eq!((f.copies, f.copied.as_deref()), (1, Some("SUMMARY: all 42 ok")));
}
