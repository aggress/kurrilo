//! kurrilo: a Windows terminal on libghostty-vt.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(not(windows), allow(dead_code))]
mod cli;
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
    let opts = cli::parse(std::env::args().skip(1));
    let diag_path = opts
        .diagnostics
        .map(|explicit| explicit.unwrap_or_else(cli::default_diagnostics_path));
    // The quick terminal's resident; a second one leaves at once.
    if opts.quick && !quick::take() {
        return;
    }
    if let Some(path) = &diag_path {
        kurrilo_vt::init_mouse_log(path);
    }
    std::thread::spawn(drag::sweep);
    if let Err(e) = win::run(opts.quick, diag_path, opts.command) {
        win::fatal(&e.to_string());
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("kurrilo runs on Windows only");
    std::process::exit(1);
}
