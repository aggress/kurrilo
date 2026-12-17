# Security Model

This document describes what kurrilo trusts, what it listens on, its security defaults, where secrets live, and what an attacker controlling terminal output or remote hosts can and cannot do.

## Trust Boundaries

| Boundary | Trusted? | Notes |
|---|---|---|
| Local Windows user & config (`%APPDATA%\kurrilo\` / `%XDG_CONFIG_HOME%\kurrilo\`) | **Trusted** | User owns config, profiles, keybinds, and shell choice. Themes are restricted to colours only and cannot execute commands or override shell settings. |
| Local shell (`pwsh`, `powershell`, `cmd`, WSL) | **Trusted** | Runs as the local Windows user. Shell integration receives a per-pane 128-bit random secret via environment (`KURRILO_PANE_SECRET`) to authenticate local OSC 6973 prompt/command proofs. |
| Terminal output stream (PTY stdout — e.g. `cat` of untrusted files, SSH sessions, remote TUIs) | **Untrusted** | Arbitrary bytes, escape sequences, OSC 7/8/9/52/133/6974/7501/777, Kitty graphics, and terminal titles may be attacker-controlled. |
| Remote SSH hosts & `herdr` responses | **Untrusted** | Remote hosts can forge OSC 7 paths, OSC 133 prompts, or `herdr` JSON output; kurrilo validates all paths, hostnames, and nonces before acting. |
| Control API named pipe (`\\.\pipe\kurrilo-<pid>-<nonce>`) | **Local user only** | Created with a DACL restricting access to the current user's SID and `PIPE_REJECT_REMOTE_CLIENTS`. Disabled unless `control-api = true` (permissions controlled by `control-allow`, default `list, read`). |
| Windows DLL search path | **Hardened** | Linked with `/DEPENDENTLOADFLAG:0x800` (`LOAD_LIBRARY_SEARCH_SYSTEM32`) and static CRT (`+crt-static`). Bundled `conpty.dll` is loaded only by full path next to `kurrilo.exe`, never from the current working directory. |

## Security Defaults

- **No network listeners:** kurrilo never opens TCP or UDP sockets. Remote file transfers invoke Windows' own `ssh.exe` / `sftp.exe` (`System32\OpenSSH\`) with explicit `--` argument termination and no shell interpretation.
- **Control API off by default:** `control-api = false`. When enabled, the named pipe is local-user-only, defaults to `control-allow = list, read`, and never accepts network clients.
- **Clipboard protection:**
  - OSC 52 **reads** (`?`) are always refused.
  - OSC 52 **writes** are allowed by default (`clipboard-write = allow`) to support remote TUIs, and can be disabled (`clipboard-write = deny`).
  - Multi-line or control-character pastes always prompt for confirmation.
- **Bracketed & proven local actions:**
  - Local file drag-out requires a **proven** local prompt (authenticated by the per-pane `KURRILO_PANE_SECRET` via OSC 6973) and a finished command, preventing a remote SSH session or `cat` output from tricking Windows Explorer into dragging local files.
  - Remote file drag-in always displays a confirmation dialog showing the resolved host, destination path, and file list before invoking `sftp.exe`.
  - Hostnames resolving to the local computer (`localhost`, `127.0.0.0/8`, `::1`, local hostname/IPs via `ssh -G`) are refused for remote copy.
  - Dangerous Windows filenames (`NUL`, `CON`, `COM1`, trailing dots/spaces, path traversal `..`, bidi overrides) and sensitive paths (`.ssh/`) are rejected.
- **Bounded parsing & rendering:**
  - VT/OSC parsing runs in `libghostty-vt` (with `kurrilo-vt` and `kurrilo-config` compiled with `#![forbid(unsafe_code)]`).
  - Regex search uses Rust's linear-time `regex` crate with size limits to prevent ReDoS.
  - OSC 7501 status messages are sanitized and fixed-phrase rendered; untrusted strings cannot spoof UI chrome.
  - Config includes are capped to prevent circular include DoS.

## Where Secrets Live

- **`KURRILO_PANE_SECRET`:** A per-pane random hex token generated in memory using `BCryptGenRandom` and passed only to the local shell process environment. Never written to disk, never logged, and never forwarded over SSH.
- **SSH keys & credentials:** kurrilo never reads, stores, or touches SSH private keys or passphrases. All SSH/SFTP operations delegate to Windows' `ssh.exe` / `sftp.exe` and the user's configured SSH agent.

## What an Attacker Controlling Terminal Output Can and Cannot Do

- **Can:** Draw arbitrary terminal text/colours/Kitty images within the terminal grid; set the tab title (sanitized); emit OSC 9/777 notices (sanitized); write to the clipboard if `clipboard-write = allow`.
- **Cannot:** Execute local commands; read the clipboard; forge a local `KURRILO_PANE_SECRET` proof; trigger an unconfirmed file upload or download; traverse outside the destination directory; load a planted DLL from the working directory; or freeze the UI thread (VT parsing runs on a dedicated thread).

## Unsafe Code Policy

- `kurrilo-config` and `kurrilo-vt`: `#![forbid(unsafe_code)]`.
- `kurrilo-render`: `#![cfg_attr(not(windows), forbid(unsafe_code))]`; `unsafe` is isolated to Direct3D 11 / Direct2D / DirectWrite FFI (`d3d.rs`, `shape.rs`).
- `kurrilo-pty` and `kurrilo-app`: `unsafe` is isolated to Win32 / ConPTY / COM OLE drag-and-drop FFI, with `// SAFETY:` comments on every block.
- `vendor/libghostty-vt`: FFI bindings to Ghostty's `libghostty-vt` C ABI (built from pinned, hash-verified release tarballs).
