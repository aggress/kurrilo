<p align="center">
  <img src="docs/media/kurrilo-logo.svg" width="84" height="84" alt="kurrilo crane logo">
</p>

<h1 align="center">kurrilo</h1>

<h3 align="center">A fast, native Windows 11 terminal built for agentic development — powered by Ghostty's VT engine.</h3>

<p align="center">
  <a href="https://apps.microsoft.com/detail/9MV5KFH23RDZ"><img src="https://img.shields.io/badge/Microsoft%20Store-Install-0078D4" alt="Install from Microsoft Store"></a>
  <a href="https://github.com/aggress/kurrilo/releases/latest"><img src="https://img.shields.io/github/v/release/aggress/kurrilo" alt="Latest release"></a>
  <a href="https://github.com/aggress/kurrilo/actions/workflows/ci.yml"><img src="https://github.com/aggress/kurrilo/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-blue" alt="MIT or Apache-2.0 licence"></a>
</p>

<p align="center">
  <strong>
    <a href="#install">Install</a> &nbsp;·&nbsp;
    <a href="#built-for-agentic-development">Agentic Workflow</a> &nbsp;·&nbsp;
    <a href="#works-with-herdr-and-tmux">Remote Drag &amp; Drop</a> &nbsp;·&nbsp;
    <a href="#configuration--profiles">Configuration</a> &nbsp;·&nbsp;
    <a href="https://aggress.github.io/kurrilo/">Docs</a> &nbsp;·&nbsp;
    <a href="https://aggress.github.io/kurrilo/file-dragging.html">Remote Setup</a> &nbsp;·&nbsp;
    <a href="ARCHITECTURE.md">Architecture</a> &nbsp;·&nbsp;
    <a href="docs/security-model.md">Security</a>
  </strong>
</p>

**kurrilo** is a fast, native Windows 11 terminal emulator written in Rust on [`libghostty-vt`](https://github.com/ghostty-org/ghostty), bundled Microsoft ConPTY, and Direct3D 11. It brings Ghostty-grade rendering and `key = value` configuration to Windows — and adds the workflow tools you need when supervising AI coding agents across local shells and remote Linux hosts.

<p align="center">
  <img src="docs/media/hero.gif" alt="kurrilo demo showing tabs, split panes, inline Kitty graphics, and live activity line">
  <br>
  <sub>Native Direct3D 11 rendering, tabs and splits, inline Kitty graphics, command palette, and live activity bar.</sub>
</p>

## Built for agentic development

When you run multiple AI coding agents (Claude Code, Codex, Gemini CLI, and friends) across local PowerShell/WSL tabs and remote Linux servers, a plain terminal leaves you tab-hunting and manually running `scp`. kurrilo is built around that workflow:

- **See which agent needs you at a glance:** The activity line and tab strip track **OSC 7501** (`Working`, `Needs you`, `Done`, `Error`) and **OSC 9;4** progress across every tab and split — so parallel agents never silently stall waiting for approval.
- **Paste screenshots straight into remote agents:** Copy a UI bug screenshot on Windows and press `Ctrl+Shift+V` (or `Ctrl+V`) in a remote SSH, `herdr`, or `tmux` pane — kurrilo uploads the PNG over SFTP into that pane's working directory and pastes the safely quoted path.
- **Drag files and folders in and out of agent panes:** Drop specs, logs, or configs directly into an agent's split pane; `Shift`+click any file or generated folder name in terminal output and drag it straight to Windows Explorer (with automatic `.zip` preflight for large folders and live transfer progress).
- **Stay in flow:** Quick-terminal visor, command palette (`Ctrl+Shift+P`), regex scrollback search (`Ctrl+Shift+F`) with `Alt+Enter` full-line copy across wraps, and an optional local-only control pipe (`kurrilo-ctl`).

<p align="center">
  <img src="docs/media/sessions-bar-dark.png" alt="Tab strip and activity line tracking status across multiple sessions">
  <br>
  <sub>Tab strip and bottom activity line surfacing live progress, completions, and sessions waiting for input.</sub>
</p>

## At a glance

| Area | What kurrilo gives you |
| --- | --- |
| **VT engine** | `libghostty-vt` — Kitty graphics, Kitty keyboard protocol, synchronized output, OSC 7/8/9/52/133/7501, and Ghostty-compatible `key = value` config & themes. |
| **GPU rendering** | Direct3D 11 instanced renderer + DirectWrite glyph atlas, per-monitor DPI scaling, and automatic WARP software fallback. |
| **Remote SSH / SFTP** | Pane-aware drag-in, drag-out (single files and nested folders, optional `.zip`), and clipboard image paste over Windows' built-in `ssh.exe`/`sftp.exe` for `herdr` and `tmux`. |
| **Native UI** | Drag-and-drop tabs and splits, visual Settings window (`Ctrl+,`) with live reload, configurable tab/activity fonts & colours, window transparency, Windows 11 Acrylic/Mica blur, custom background images, and 20 built-in dark, light, and glass themes (**Obsidian Aperture**, **Estuary Glass**, **Warm Vellum**). |
| **Zero-bloat install** | Microsoft Store (signed, auto-updating) or a zero-install portable zip with statically linked CRT, bundled `conpty.dll` + `OpenConsole.exe`, and bundled JetBrains Mono + Nerd Fonts Symbols. No telemetry, no account required. |

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/main-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/media/main-light.png">
    <img alt="kurrilo main window with tabs, split panes, and inline graphics" src="docs/media/main-dark.png">
  </picture>
</p>

## Works with herdr and tmux

kurrilo detects remote [herdr](https://herdr.dev) and `tmux` sessions over SSH so file transfers and screenshot pastes target the **exact pane under your cursor** rather than the outer SSH shell:

- **[herdr](https://herdr.dev) (deepest integration):**
  - **Pane-aware drag-in & clipboard image paste:** drop local files or paste a screenshot onto any visible `herdr` pane (including zoomed panes) — kurrilo queries the remote `herdr` layout, confirms (and optionally lets you rename) the destination, uploads via `sftp.exe`, and pastes the safely quoted path into that pane.
  - **Pane-aware drag-out:** `Shift`+click a filename or folder inside any `herdr` pane and drag it straight to Windows Explorer; kurrilo resolves the pane's working directory, prompts to `.zip` large folders, streams over SFTP with live activity-line progress, and tags files with Windows' Mark-of-the-Web (`Zone.Identifier`) with no extra security prompt.
  - **Zoomed and split panes:** handles active/zoomed workspaces and multi-pane layouts without `tmux -CC` control mode. Requires `herdr` **0.9.5** (or later speaking protocol 22) on the remote `PATH` (or `~/.local/bin/herdr`).
- **`tmux`:** supports the same pane-aware drag-in, clipboard image paste, and drag-out across splits and zoomed windows. Add `set -g allow-passthrough on` to `~/.tmux.conf`.
- **Remote host setup:** uses Windows' built-in `ssh.exe`/`sftp.exe`, a POSIX `sh` plus `herdr` or `tmux`, and `shell-integration/kurrilo.bash` in `~/.bashrc`. See the **[File Dragging & Remote Setup guide](https://aggress.github.io/kurrilo/file-dragging.html)** for the snippet and step-by-step usage.

<p align="center">
  <img src="docs/media/herdr-dark.png" alt="kurrilo driving a remote herdr session over SSH">
</p>

### Remote drag-and-drop in action

<p align="center">
  <img src="docs/media/herdr-drag-in.gif" alt="Dragging a file from Windows Explorer into a remote herdr pane">
  <br>
  <sub>Drag a local file from Windows Explorer directly into a remote <code>herdr</code> split pane (with optional rename).</sub>
</p>

<p align="center">
  <img src="docs/media/herdr-drag-out-file.gif" alt="Dragging a file out of a remote herdr pane to Windows Explorer">
  <br>
  <sub><code>Shift</code>+click a remote filename and drag it straight to Explorer — arrives tagged with Mark-of-the-Web, no security prompt.</sub>
</p>

<p align="center">
  <img src="docs/media/herdr-drag-out-zip.gif" alt="Dragging a remote folder out as a .zip archive">
  <br>
  <sub>Drag a nested remote folder to Explorer — large folders offer a dark-theme <code>.zip</code> / unpacked prompt with live progress.</sub>
</p>

## Install

Tested on **Windows 11 (x64, 24H2 build 26100)** only; other Windows versions (and ARM64) are untested.

### 1. Microsoft Store (Recommended)

Install directly from the **[Microsoft Store](https://apps.microsoft.com/detail/9MV5KFH23RDZ)** (signed by Microsoft, automatic updates, no SmartScreen warning):

```powershell
winget install 9MV5KFH23RDZ
```

### 2. Portable Zip (GitHub Releases)

Download `kurrilo-<version>-x64.zip` (or `-arm64.zip`, without a leading `v`, e.g. `0.23.2`) from [GitHub Releases](https://github.com/aggress/kurrilo/releases), open **PowerShell** in that folder, and run:

```powershell
Unblock-File .\kurrilo-<version>-x64.zip
Expand-Archive .\kurrilo-<version>-x64.zip -DestinationPath .
cd .\kurrilo
.\kurrilo.exe
```

> **Note on signing:** Microsoft Store installs are signed by Microsoft. Standalone GitHub Releases zips are currently unsigned (Windows SmartScreen may warn "unknown publisher" — run `Unblock-File` first or choose **More info → Run anyway**).

<details>
<summary>Verify SHA-256 checksums, GitHub build provenance, or run the 1-minute scripted demo</summary>

Download `SHA256SUMS` alongside `kurrilo-<version>-x64.zip` from [GitHub Releases](https://github.com/aggress/kurrilo/releases):

```powershell
# Compare SHA-256 against SHA256SUMS (prints True on match)
(Get-FileHash .\kurrilo-<version>-x64.zip -Algorithm SHA256).Hash -eq ((Get-Content .\SHA256SUMS | Select-String 'kurrilo-<version>-x64.zip').Line -split '\s+')[0]

# Verify GitHub build provenance (requires GitHub CLI `gh`, logged in)
gh attestation verify .\kurrilo-<version>-x64.zip --repo aggress/kurrilo
```

On Linux / Git Bash:

```bash
sha256sum -c SHA256SUMS --ignore-missing
gh attestation verify kurrilo-<version>-x64.zip --repo aggress/kurrilo
```

Run the bundled scripted demo from inside the unpacked `kurrilo\` folder (opens an isolated window using a temp config under `%TEMP%\kurrilo-demo-<pid>`, never touching `%LOCALAPPDATA%\kurrilo`):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\examples\demo.ps1
# Optional light-theme preview:
powershell -NoProfile -ExecutionPolicy Bypass -File .\examples\demo.ps1 -Theme "GitHub Light"
```

</details>

### 3. winget (GitHub package)

```powershell
winget install aggress.kurrilo
```

<details>
<summary>4. Build from source (Linux cross-build, ARM64, reproducible builds, native Windows)</summary>

Requires Rust (`rust-toolchain.toml` pins **1.99.1** and `x86_64-pc-windows-msvc`; **1.90+** is the library MSRV), Zig **0.17.1**, a host C compiler, `curl`, `git`, `patch`, `python3`, `tar`, and `sha256sum`. Expect ~5–12 minutes on a 4-CPU machine, ~350–500 MB of downloads, and ~3.3 GB of disk space.

**Linux cross-build for Windows x64** (run steps 1–3 outside the repo, e.g. in `$HOME`; `scripts/package` requires a clean git working tree):

```bash
# 1. Host C toolchain (Ubuntu/Debian)
sudo apt-get update && sudo apt-get install -y build-essential curl git patch python3

# 2. Rust (via https://rustup.rs — rust-toolchain.toml installs 1.99.1 + x86_64-pc-windows-msvc)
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

`scripts/package` writes `target/package/kurrilo-<version>-x64.zip` (printing its SHA-256). To write and verify a local `SHA256SUMS` file:

```bash
(cd target/package && sha256sum kurrilo-*.zip > SHA256SUMS && sha256sum -c SHA256SUMS)
```

For ARM64, add the target and set `ARCH=arm64`:

```bash
rustup target add aarch64-pc-windows-msvc
ARCH=arm64 scripts/package
```

To reproduce an official release build with embedded `cargo-auditable` dependency metadata, also install `cargo-auditable` (`cargo install --locked cargo-auditable`) and run `REPRODUCIBLE=1 CARGO_AUDITABLE=1 scripts/package`.

On native Windows with MSVC Build Tools, unpack `libghostty-vt` via `scripts/xbuild fetch` (Git Bash/WSL) or point `GHOSTTY_SOURCE_DIR` / `GHOSTTY_ZIG_SYSTEM_DIR` at the `libghostty-vt` 1.0.0 release tarballs and run `cargo build --release --locked`.

</details>

### Uninstall

- **Microsoft Store:** uninstall from **Settings → Apps → Installed apps** (or `winget uninstall 9MV5KFH23RDZ`).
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
theme = Obsidian Aperture
background-opacity = 0.85
background-blur = acrylic
```

Opaque windows (`background-opacity = 1`, the default) stay on a zero-overhead `CreateSwapChainForHwnd` Independent Flip path; translucent themes and custom background images (`background-image`, `background-image-opacity`, `background-image-fit`, `background-image-position`) use triple-buffered DirectComposition with Windows 11 Acrylic or Mica blur while keeping terminal text 100% opaque.

<p align="center">
  <img src="docs/media/glass-themes.png" alt="kurrilo Obsidian Aperture Acrylic glass theme over Windows 11 desktop">
  <br>
  <sub>Translucent Acrylic glass (<code>Obsidian Aperture</code>) alongside <code>Estuary Glass</code> and <code>Warm Vellum</code>, configurable per profile or globally in Settings (<code>Ctrl+,</code>).</sub>
</p>

## About the name

*Kurrilo* (*kurrilo arrunta*) is the Basque name for the **common crane** (*Grus grus*), a large migratory wading bird that breeds across northern and central Europe and migrates in V-formation flocks through the Basque Country to winter in Iberia and North Africa.

## Why It Was Built (the human written section)

Normally I'm a Mac user, but my home desktop still runs Windows 11 and the Windows Terminal I've always found lacking. On the Mac, Ghostty is where it's at, but there's no native Windows build. Mitchell Hashimoto, the legend that he is, made libghostty-vt and I decided to build my own Windows terminal emulator around it. Kurrilo is very opinionated to my needs and tastes and could be missing a lot of things you may want. I genuinely use it as a daily driver and it's been fun to be the product designer, whilst Opus 5.5 and Gemini 4 Neon have done all the hard work.

## How It Was Built

This codebase is written mostly by AI agents, directed, tested, and reviewed by Richard. Every release passes automated formatting, Clippy, unit/replay tests, `cargo-deny`, and Windows 11 VM checks; security boundaries are documented in [docs/security-model.md](docs/security-model.md).

## Status & Non-Goals

- **Status:** Active `0.x` development. Daily-driven on Windows 11 with PowerShell, WSL, and SSH. Breaking config changes increment the minor version; `1.0.0` marks the first stable release.
- **Non-goals:**
  - Not a cross-platform terminal (Windows only; macOS/Linux users already have Ghostty).
  - No built-in SSH client, multiplexer daemon, or `tmux -CC` control mode (delegates to Windows' `ssh.exe`/`sftp.exe` and works alongside `tmux`/`herdr`/`zellij`).
  - No telemetry, auto-updater daemon, or plugin runtime.

## Code signing & privacy

- **Signing:** Microsoft Store packages are signed by Microsoft. Standalone GitHub Releases zips are currently unsigned; we will apply for free signing from [SignPath Foundation](https://signpath.org/) once the project has the track record it asks for.
- **Privacy:** This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. kurrilo collects and transmits no telemetry, crash reports, or usage data.

## Documentation

- [Documentation site](https://aggress.github.io/kurrilo/)
- [File Dragging & Remote Setup](https://aggress.github.io/kurrilo/file-dragging.html)
- [Architecture](ARCHITECTURE.md)
- [Security Model](docs/security-model.md)
- [Contributing](CONTRIBUTING.md)
- [Security Policy](SECURITY.md)
- [Changelog](CHANGELOG.md)

## Licence

Dual-licensed under either [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option.
Third-party notices: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and [CRATE_NOTICES.md](CRATE_NOTICES.md).
