//! kurrilo: a Windows terminal on libghostty-vt.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod control;
#[cfg(windows)]
mod copy;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
mod drag_dialog;
#[cfg(windows)]
mod herdr;
#[cfg(windows)]
mod png;
#[cfg(windows)]
mod quick;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod token;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    // Another kurrilo's, when started from one of its panes: this one's panes get its own.
    // SAFETY: before any other thread.
    unsafe {
        std::env::remove_var("KURRILO_CONTROL");
        std::env::remove_var("KURRILO_PANE");
        std::env::remove_var("KURRILO_PANE_SECRET");
    }
    // The quick terminal's resident; a second one leaves at once.
    let quick = std::env::args().nth(1).as_deref() == Some("--quick");
    if quick && !quick::take() {
        return;
    }
    std::thread::spawn(drag::sweep);
    if let Err(e) = win::run(quick) {
        win::fatal(&e.to_string());
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("kurrilo runs on Windows only");
    std::process::exit(1);
}
