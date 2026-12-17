#![no_main]

use kurrilo_render::{herdr, tmux};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let screen: Vec<Vec<String>> = vec![
        vec!["a".into(); 40],
        vec!["b".into(); 40],
        vec!["c".into(); 40],
    ];
    let nonce = "0123456789abcdef";
    let _ = herdr::path(text, nonce, &screen, [0, 0, 5, 0], "file.txt");
    let _ = herdr::folder(text, nonce, &screen, Some((2, 1)));
    let _ = herdr::folder(text, nonce, &screen, None);
    let _ = tmux::split_mux(text, nonce);
    let _ = tmux::path(text, nonce, &screen, [0, 0, 5, 0], "file.txt");
    let _ = tmux::folder(text, nonce, &screen, Some((2, 1)));
    let _ = tmux::folder(text, nonce, &screen, None);
});
