# AGENTS.md — kurrilo

A native Windows terminal emulator in Rust built on `libghostty-vt`, bundled Microsoft ConPTY, and Direct3D 11 + DirectWrite.

## Build & Test

- **MSRV:** Rust `1.90` (pinned toolchain in `rust-toolchain.toml`).
- **Required tools:** `cargo`, `zig` `0.17.1`; for Linux -> Windows cross-builds, `cargo-xwin`, `curl`, `python3`.
- **Fetch pinned build assets** (`libghostty-vt`, ConPTY, fonts):
  ```bash
  scripts/xbuild fetch
  ```
- **Format, lint, and unit tests (Linux/Windows):**
  ```bash
  cargo fmt --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --locked -p kurrilo-config -p kurrilo-render -p kurrilo-vt
  ```
- **Windows release cross-build (Linux):**
  ```bash
  scripts/xbuild build --release
  ```
- **Fuzzing (`cargo-fuzz`, nightly):**
  ```bash
  cargo +nightly fuzz run vt_stream -- -max_total_time=60
  ```

## Code Style & Rules

- Keep changes concise and focused; avoid speculative abstractions or boilerplate.
- Follow `rustfmt.toml` formatting.
- Maintain `#![forbid(unsafe_code)]` in `kurrilo-config` and `kurrilo-vt`, and `#![cfg_attr(not(windows), forbid(unsafe_code))]` in `kurrilo-render`.
- Every `unsafe` block must carry a `// SAFETY:` comment explaining the invariant.
- Every bug fix must include a regression test that fails before the fix.
- Never add dependencies without prior agreement in an issue.
- Sign off every outside commit with `Signed-off-by:` (DCO).
