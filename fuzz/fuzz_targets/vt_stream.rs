#![no_main]

use kurrilo_config::Config;
use kurrilo_vt::{Block, Event, Find};
use libfuzzer_sys::fuzz_target;
use std::io;
use std::sync::mpsc;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > 65_536 {
        return;
    }
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(Event::Output(data.to_vec()));
    let _ = tx.send(Event::Find(Find::Needle("SUMMARY".into(), false)));
    let _ = tx.send(Event::Find(Find::Copy { line: true }));
    let _ = tx.send(Event::Find(Find::End));
    let _ = tx.send(Event::Block(None, Block::CopyOutput));
    drop(tx);
    let _ = kurrilo_vt::run(
        40,
        12,
        &Config::default(),
        Some("0123456789abcdef0123456789abcdef"),
        io::sink(),
        rx,
        |_| {},
    );
});
