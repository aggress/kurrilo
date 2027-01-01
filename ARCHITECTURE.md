# Architecture

kurrilo is a native Windows terminal emulator written in Rust, built on Ghostty's terminal state machine (`libghostty-vt`), Microsoft's bundled ConPTY, and a custom Direct3D 11 + DirectWrite GPU renderer.

## Workspace Layout

```
crates/
  vt/       Terminal thread owning libghostty-vt::Terminal (!Send). Produces immutable Frame snapshots.
            Compiled with #![forbid(unsafe_code)].
  config/   Ghostty-compatible key=value config, themes, keybinds, profiles, and activity-line parser.
            Compiled with #![forbid(unsafe_code)].
  pty/      Windows ConPTY wrapper loading bundled conpty.dll + OpenConsole.exe by full path.
  render/   Layout & hit-testing (tabs, splits, search bar, command palette, settings, activity line,
            drag/copy/herdr parsers) plus Direct3D 11 / Direct2D / DirectWrite GPU renderer (Windows).
  app/      Win32 windowing, input, OLE drag-and-drop, SSH/SFTP transfer orchestration, control pipe,
            and the `kurrilo-ctl` CLI.
vendor/
  libghostty-vt/      Pinned Rust bindings to libghostty-vt 1.0.0.
  libghostty-vt-sys/  C ABI FFI + Zig build integration.
shell-integration/    Optional prompt/CWD/command/SSH-agent hooks for PowerShell, bash, and zsh.
```

## Threading Model

The UI thread never blocks on PTY I/O, VT parsing, or SSH subprocesses:

1. **UI thread (`crates/app/src/win.rs`):** Runs the Win32 message loop, handles keyboard/mouse/IME/DPI/drag-and-drop events, and submits frames to Direct3D 11.
2. **PTY reader thread (one per pane, `crates/pty`):** Reads raw bytes from the ConPTY output pipe and sends `Event::Output` chunks to the pane's VT thread.
3. **VT thread (one per pane, `crates/vt`):** Owns `libghostty-vt::Terminal`, processes PTY bytes, OSC sequences (7, 8, 9, 52, 133, 6973, 6974, 7501, 777), search, and selection, and publishes immutable, row-shared `Frame` snapshots back to the UI thread.
4. **Background transfer threads (`crates/app/src/copy.rs`, `drag.rs`, `herdr.rs`):** Run `ssh.exe` / `sftp.exe` in cancellable Win32 Job Objects with strict timeouts so slow or unreachable hosts never stall the window.

## Rendering Pipeline

- **Glyph atlas:** DirectWrite shapes and rasterizes glyphs on demand into a `2048×2048` D3D11 texture atlas via Direct2D, with fallback across bundled JetBrains Mono, Nerd Fonts Symbols, and system fonts.
- **Instanced quads (`crates/render/src/quad.hlsl`):** Terminal cells (backgrounds, glyphs, box-drawing/block sprites, underlines, cursors, Kitty graphics images) render in a single instanced D3D11 pass.
- **Native chrome:** Titlebar, tabs, splits, search bar, command palette, activity line, and the Settings window are drawn with Direct2D at per-monitor DPI (`WM_DPICHANGED`), with software WARP fallback (`gpu = software`).

## Bundled Runtime Components

Every release zip is self-contained and requires no VC++ redistributable (static CRT):

- `kurrilo.exe` and `kurrilo-ctl.exe`
- `conpty.dll` and `OpenConsole.exe` (Microsoft Terminal ConPTY, MIT)
- `fonts/JetBrainsMono-*.ttf` (SIL OFL 1.1) and `fonts/SymbolsNerdFontMono-Regular.ttf` (MIT, with unlicensed Font Logos glyphs stripped at build time)
- `LICENSE-MIT`, `LICENSE-APACHE`, `THIRD_PARTY_NOTICES.md`, `CRATE_NOTICES.md`
