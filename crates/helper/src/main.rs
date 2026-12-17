//! kurrilo-helper: drives kurrilo inside a Windows test VM, one JSON line per request over COM1.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(not(windows), allow(dead_code))]
mod protocol;
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    if let Err(e) = win::run() {
        win::show(&format!("kurrilo-helper stopped: {e}"));
        std::process::exit(1);
    }
    #[cfg(not(windows))]
    eprintln!("kurrilo-helper runs on Windows only");
}
