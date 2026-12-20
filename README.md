# kurrilo

[![CI](https://github.com/aggress/kurrilo/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/aggress/kurrilo/actions/workflows/ci.yml)
[![Licence](https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-blue)](LICENSE-MIT)
[![Release](https://img.shields.io/github/v/release/aggress/kurrilo)](https://github.com/aggress/kurrilo/releases/latest)
[![Microsoft Store](https://img.shields.io/badge/Microsoft%20Store-Install-0078D4)](https://apps.microsoft.com/detail/9MV5KFH23RDZ)

A fast, native Windows terminal emulator in Rust powered by `libghostty-vt`, bundled Microsoft ConPTY, and Direct3D 11.

![kurrilo demo](docs/media/hero.gif)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/main-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/main-light.png">
  <img alt="kurrilo main window with tabs, split panes, and inline graphics" src="docs/media/main-dark.png">
</picture>

## Highlights

- **Ghostty VT engine (`libghostty-vt`):** Full modern terminal emulation including Kitty graphics, Kitty keyboard protocol, synchronized output, OSC 7/8/9/52/133, and Ghostty-compatible `key = value` configuration & themes.
- **Native Windows GPU rendering:** Direct3D 11 instanced renderer + DirectWrite glyph atlas with per-monitor DPI scaling and automatic WARP software fallback.
- **Zero-install portable binary:** Statically linked CRT, bundled `conpty.dll` + `OpenConsole.exe`, and bundled JetBrains Mono + Nerd Fonts Symbols (no VC++ redistributable required).
- **Power features built in:**
  - Drag-and-drop tabs, splits, command palette (`Ctrl+Shift+P`), quick-terminal visor, and a native Settings window (`Ctrl+,`).
  - Regex & literal scrollback search (`Ctrl+Shift+F`) with `Alt+Enter` full logical-line copy across screen wraps.
  - Safe local and remote SSH/SFTP drag-in & drag-out (including optional `tmux` and `herdr` pane awareness) with confirmation dialogs.
  - Optional local-only control pipe (`kurrilo-ctl`) and OSC 7501 status activity line.

![Tab strip and activity line across multiple sessions](docs/media/sessions-bar-dark.png)

## Works with herdr and tmux

kurrilo detects remote [herdr](https://herdr.dev) and `tmux` sessions over SSH so file transfers target the exact pane under your cursor rather than the outer SSH shell:

- **[herdr](https://herdr.dev) (deepest integration):**
  - **Pane-aware drag-in and clipboard image paste:** drop local files or paste a clipboard image onto any visible `herdr` pane (including zoomed panes) — kurrilo queries the remote `herdr` layout, confirms the target host and pane folder, uploads via `sftp.exe`, and pastes the safely quoted path into that pane.
  - **Pane-aware drag-out:** select a filename or folder inside any `herdr` pane and drag it straight to Windows Explorer or another app; kurrilo resolves the pane's working directory (with preflight size and optional `.zip` checks) and streams it over SFTP. Files copied from a remote server arrive tagged with Windows' Mark-of-the-Web (`Zone.Identifier`) with no extra security prompt.
  - **Zoomed and split panes:** handles active/zoomed workspaces and multi-pane layouts without needing `tmux -CC` control mode.
  - **Remote `herdr` requirement:** `herdr` **0.9.5** (or a later version that still speaks protocol 22) installed on the remote `PATH` (or `~/.local/bin/herdr`), since kurrilo runs `herdr api snapshot` and `herdr pane read` over your SSH login.

![kurrilo driving a remote herdr session over SSH](docs/media/herdr-dark.png)

### Remote drag-and-drop in action

![Dragging a file from Windows Explorer into a remote herdr pane](docs/media/herdr-drag-in.gif)

![Dragging a file out of a remote herdr pane to Windows Explorer](docs/media/herdr-drag-out-file.gif)

![Dragging a remote folder out as a .zip archive](docs/media/herdr-drag-out-zip.gif)

![Remote folder drag-out preflight showing size and .zip option](docs/media/drag-out-preflight-dark.png)

- **`tmux`:**
  - Supports pane-aware remote drag-in, clipboard image paste, and drag-out across splits and zoomed windows in the same way.
  - Add `set -g allow-passthrough on` to `~/.tmux.conf` so kurrilo's OSC 6974 prompt/path updates pass through `tmux`.
- **Remote host requirements:** Windows' built-in `ssh.exe`/`sftp.exe` on the client, a POSIX `sh` plus `herdr` or `tmux` on the remote host, and `shell-integration/kurrilo.bash` sourced in your remote `~/.bashrc` for OSC 7/133/6974 reporting. See the **[File Dragging & Remote Setup guide](docs-site/src/file-dragging.md)** for the `~/.bashrc` snippet, what `kurrilo.bash` does, and exact drag-in / `Shift`+click drag-out instructions.

## Try It in One Minute

Quick start (or install from the [Microsoft Store](https://apps.microsoft.com/detail/9MV5KFH23RDZ), or follow [Install → 2. Portable Zip](#2-portable-zip-github-releases) first to verify checksums and provenance, then skip straight to the `demo.ps1` lines below from inside `kurrilo\`):

Download `kurrilo-<version>-x64.zip` (where `<version>` has no leading `v`, e.g. `0.20.0`) from [GitHub Releases](https://github.com/aggress/kurrilo/releases), open **Windows PowerShell 5.1 or PowerShell 7** in the folder containing the zip, and run (`Unblock-File`, `Expand-Archive`, and `cd` print nothing on success; the zip unpacks into a `kurrilo\` subfolder — if `kurrilo\` already exists, delete it first or pass `-Force` to `Expand-Archive`):

```powershell
Unblock-File .\kurrilo-<version>-x64.zip
Expand-Archive .\kurrilo-<version>-x64.zip -DestinationPath .
cd .\kurrilo
.\kurrilo.exe

# Run the bundled scripted demo from inside the kurrilo\ folder
# (opens its own isolated window with two splits, a second tab, colours, an inline Kitty graphic,
# and activity-line notices using kurrilo-ctl; prints nothing to the console and returns your prompt
# immediately; uses a temp config under %TEMP%\kurrilo-demo-<pid>, never touching %APPDATA%\kurrilo;
# no need to close the first window):
powershell -NoProfile -ExecutionPolicy Bypass -File .\examples\demo.ps1
# Optional light-theme preview (opens another isolated window in GitHub Light):
powershell -NoProfile -ExecutionPolicy Bypass -File .\examples\demo.ps1 -Theme "GitHub Light"
```

`.\kurrilo.exe` opens the kurrilo terminal window, prints nothing to the console, and returns your prompt immediately.

## Install

Tested on **Windows 11 (x64, 24H2 build 26100)** only; other Windows versions (and ARM64) are untested.

### 1. Microsoft Store (Recommended)

Install directly from the **[Microsoft Store](https://apps.microsoft.com/detail/9MV5KFH23RDZ)** (signed by Microsoft, automatic updates, no SmartScreen warning):

```powershell
winget install 9MV5KFH23RDZ
```

### 2. Portable Zip (GitHub Releases)

Download `kurrilo-<version>-x64.zip` (or `-arm64.zip`, `<version>` without a leading `v`, e.g. `0.20.0`) and `SHA256SUMS` into the same folder from the [Releases](https://github.com/aggress/kurrilo/releases) page, open **Windows PowerShell 5.1 or PowerShell 7** in that folder, and run:

```powershell
# Compare SHA-256 against SHA256SUMS (prints True on match; False on mismatch or a mistyped filename; PowerShell -eq is case-insensitive)
(Get-FileHash .\kurrilo-<version>-x64.zip -Algorithm SHA256).Hash -eq ((Get-Content .\SHA256SUMS | Select-String 'kurrilo-<version>-x64.zip').Line -split '\s+')[0]

# Verify GitHub build provenance (downloaded release assets only; requires GitHub CLI `gh`, logged in)
gh attestation verify .\kurrilo-<version>-x64.zip --repo aggress/kurrilo

# Unblock, unpack into kurrilo\ (delete any existing kurrilo\ first or pass -Force), enter it, and launch
# (each command prints nothing on success; .\kurrilo.exe opens the window and returns your prompt immediately)
Unblock-File .\kurrilo-<version>-x64.zip
Expand-Archive .\kurrilo-<version>-x64.zip -DestinationPath .
cd .\kurrilo
.\kurrilo.exe
```

On Linux / Git Bash (in the folder holding both files):

```bash
sha256sum -c SHA256SUMS --ignore-missing
gh attestation verify kurrilo-<version>-x64.zip --repo aggress/kurrilo
```

> **Note on signing:** Early public `0.x` releases are unsigned (Windows SmartScreen may warn "unknown publisher" — run `Unblock-File` first or choose **More info → Run anyway**) until SignPath Foundation code signing is enabled; see the [Code signing policy](#code-signing-policy) below.

### 3. winget

```powershell
winget install aggress.kurrilo
```

### 4. Build from Source

Requires Rust (`rust-toolchain.toml` pins **1.99.1** and `x86_64-pc-windows-msvc`; **1.90+** is the library MSRV), Zig **0.17.1**, a host C compiler, `curl`, `git`, `patch`, `python3`, `tar`, and `sha256sum`. Expect ~5–12 minutes on a 4-CPU machine, ~350–500 MB of downloads, and ~3.3 GB of disk space across Rust, Zig, MSVC CRT/SDK, crates, `libghostty-vt`, ConPTY, fonts, and build artifacts.

**Linux cross-build for Windows x64** (run steps 1–3 outside the repo, e.g. in `$HOME`; repeat `source "$HOME/.cargo/env"` and the `PATH` export in any new shell; `scripts/package` requires a clean git working tree and refuses uncommitted or untracked files):

```bash
# 1. Host C toolchain (Ubuntu/Debian)
sudo apt-get update && sudo apt-get install -y build-essential curl git patch python3

# 2. Rust (via https://rustup.rs — rust-toolchain.toml automatically installs 1.99.1 + x86_64-pc-windows-msvc)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none --profile minimal
source "$HOME/.cargo/env"

# 3. Zig 0.17.1 (unpacked in $HOME so the git repo stays clean; verify sha256 and add to PATH)
cd "$HOME"
curl -fsSLO https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz
echo "3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a  zig-x86_64-linux-0.17.1.tar.xz" | sha256sum -c -
tar -xf zig-x86_64-linux-0.17.1.tar.xz
export PATH="$HOME/zig-x86_64-linux-0.17.1:$PATH"

# 4. Clone the repo and install cross-linker & packaging tools
git clone https://github.com/aggress/kurrilo && cd kurrilo
cargo install --locked cargo-xwin@0.25.0
cargo install --locked --features cli cargo-about@0.9.3

# 5. Fetch pinned upstream dependencies (libghostty-vt, ConPTY, fonts), build, and package the zip
#    Note: cargo-xwin downloads Microsoft's MSVC CRT and Windows SDK automatically with no prompt, which implies accepting Microsoft's licence terms.
scripts/xbuild fetch
scripts/package
```

`scripts/package` builds the release binaries and writes `target/package/kurrilo-<version>-x64.zip` (printing its SHA-256). To write and verify a local `SHA256SUMS` file:

```bash
(cd target/package && sha256sum kurrilo-*.zip > SHA256SUMS && sha256sum -c SHA256SUMS)
```

(The hash matches what `scripts/package` printed; a self-built `target/package` zip and `SHA256SUMS` install on Windows using the same [Portable Zip](#2-portable-zip-github-releases) steps above, skipping `gh attestation verify`, which applies only to downloaded GitHub Releases assets.) For ARM64, add the target and set `ARCH=arm64`:

```bash
rustup target add aarch64-pc-windows-msvc
ARCH=arm64 scripts/package
```

To reproduce an official release build with embedded `cargo-auditable` dependency metadata, also install `cargo-auditable` (`cargo install --locked cargo-auditable`) and run `REPRODUCIBLE=1 CARGO_AUDITABLE=1 scripts/package`.

On native Windows with MSVC Build Tools, unpack `libghostty-vt` via `scripts/xbuild fetch` (Git Bash/WSL) or point `GHOSTTY_SOURCE_DIR` / `GHOSTTY_ZIG_SYSTEM_DIR` at the `libghostty-vt` 1.0.0 release tarballs and run `cargo build --release --locked`.

### Uninstall

- **Portable Zip:** delete the extracted `kurrilo` folder.
- **winget:** run `winget uninstall aggress.kurrilo`.
- To also remove saved configuration and profiles, delete `%LOCALAPPDATA%\kurrilo`.

## Configuration & Profiles

Global settings live in `%LOCALAPPDATA%\kurrilo\config` (or `$XDG_CONFIG_HOME\kurrilo\config` when set) using Ghostty-compatible `key = value` lines, and can also be edited in the native Settings window (`Ctrl+,`).

Profiles are stored as separate files inside `%LOCALAPPDATA%\kurrilo\profiles\<name>` (loaded in filename order alongside auto-detected PowerShell and WSL profiles). Each profile file uses the same `key = value` format and overrides only the keys it sets:

```ini
# %LOCALAPPDATA%\kurrilo\profiles\web1
name = web1
command = ssh web1
theme = Default (One Dark)
```

## About the name

*Kurrilo* (*kurrilo arrunta*) is the Basque name for the **common crane** (*Grus grus*), a large migratory wading bird that breeds across northern and central Europe and migrates in V-formation flocks through the Basque Country to winter in Iberia and North Africa.

## Code signing policy

Releases are currently unsigned; we will apply for free signing from [SignPath Foundation](https://signpath.org/) once the project has the track record it asks for.

- **Privacy:** This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. kurrilo collects and transmits no telemetry, crash reports, or usage data.

## Status & Non-Goals

- **Status:** Active `0.x` development. Daily-driven on Windows 11 with PowerShell, WSL, and SSH. Breaking config changes increment the minor version; `1.0.0` marks the first stable release.
- **Non-goals:**
  - Not a cross-platform terminal (Windows only; macOS/Linux users already have Ghostty).
  - No built-in SSH client, multiplexer daemon, or `tmux -CC` control mode (delegates to Windows' `ssh.exe`/`sftp.exe` and works alongside `tmux`/`herdr`/`zellij`).
  - No telemetry, auto-updater daemon, or plugin runtime.

## Why It Was Built (the human written section)

Normally I'm a Mac user, but my home desktop still runs Windows 11 and the Windows Terminal I've always found lacking. On the Mac, Ghostty is where it's at, but there's no native Windows build. Mitchell Hashimoto, the legend that he is, made libghostty-vt and I decided to build my own Windows terminal emulator around it. Kurrilo is very opinionated to my needs and tastes and could be missing a lot of things you may want. I genuinely use it as a daily driver and it's been fun to be the product designer, whilst Opus 5.5 and Gemini 4 Neon have done all the hard work.

## How It Was Built

This codebase is written mostly by AI agents, directed, tested, and reviewed by Richard. Every release passes automated formatting, Clippy, unit/replay tests, `cargo-deny`, and Windows VM checks; security boundaries are documented in [docs/security-model.md](docs/security-model.md).

## Documentation

- [Architecture](ARCHITECTURE.md)
- [Security Model](docs/security-model.md)
- [Contributing](CONTRIBUTING.md)
- [Security Policy](SECURITY.md)
- [Changelog](CHANGELOG.md)

## Licence

Dual-licensed under either [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option.
Third-party notices: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and [CRATE_NOTICES.md](CRATE_NOTICES.md).
