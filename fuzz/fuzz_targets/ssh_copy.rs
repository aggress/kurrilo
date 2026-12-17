#![no_main]

use kurrilo_render::{copy, drag};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let names = ["workstation", "workstation.home.arpa"];
    let _ = copy::ssh(text, &names);
    let _ = copy::ssh_for_drag(text, &names);
    let _ = copy::place(text, &names);
    let _ = copy::parse_user_destination(text, true);
    let _ = copy::parse_user_destination(text, false);
    let _ = copy::resolves_here(text, &names);
    let prompt = drag::Prompt {
        report: text,
        proven: false,
        finished: true,
    };
    let _ = drag::source("file.txt", &prompt, &drag::Shell::Windows, &names);
    let _ = drag::linked("file.txt", text, &names);
});
