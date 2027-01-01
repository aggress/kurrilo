#![no_main]

use libfuzzer_sys::fuzz_target;
use std::io;
use std::path::Path;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = kurrilo_config::load(
        Path::new("config"),
        &|p| {
            if p == Path::new("config") {
                Ok(text.to_string())
            } else {
                Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
            }
        },
        &|_| Ok(Vec::new()),
        &[],
    );
});
