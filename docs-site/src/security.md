# Security Model

kurrilo is designed around explicit trust boundaries between the local user, the local shell, and untrusted terminal output or remote hosts.

- **No network listeners:** kurrilo never binds TCP/UDP sockets; remote file transfers delegate to Windows' `ssh.exe` / `sftp.exe`.
- **Hardened DLL loading:** Linked with `/DEPENDENTLOADFLAG:0x800` (`LOAD_LIBRARY_SEARCH_SYSTEM32`) and static CRT. Bundled `conpty.dll` is loaded only by full path next to `kurrilo.exe`.
- **Safe Rust parsers:** `kurrilo-config` and `kurrilo-vt` are compiled with `#![forbid(unsafe_code)]`; untrusted input parsers have `cargo-fuzz` targets.
- **Proven local file actions:** Local drag-out requires per-pane `KURRILO_PANE_SECRET` prompt proofs; remote drag-in always requires confirmation.

For the full threat model and security defaults, see [`docs/security-model.md`](https://github.com/aggress/kurrilo/blob/main/docs/security-model.md). To report a vulnerability, see [`SECURITY.md`](https://github.com/aggress/kurrilo/blob/main/SECURITY.md).
