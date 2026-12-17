# Contributing to kurrilo

Thank you for your interest in kurrilo!

## What Contributions Are Accepted

- **Bug fixes** — each accompanied by a test that fails before the fix and passes after it.
- **Documentation, examples, and tests.**
- **Platform support** covered by CI (Windows x64 and ARM64; Linux unit/cross-build checks).
- **Features** — please open an issue and agree on the design before writing code.

## What Is Declined

- Unagreed features or items listed under **Non-goals** in [README.md](README.md).
- New dependencies, languages, or external services without prior discussion in an issue.
- Telemetry, analytics, or vendor-specific ties.
- Large unrequested refactors.
- Bulk AI-generated code that the author cannot explain or verify.
- Outside pull requests modifying `.github/`, release scripts, or security policy files.

## AI-Assisted Contributions

AI-assisted work is welcome when:
1. You disclose it using an `Assisted-by:` trailer in the commit/PR (as prompted in the PR template), and
2. You understand, have tested, and can explain every change in your pull request.

## Developer Certificate of Origin (DCO)

Every commit must include a `Signed-off-by:` line certifying you have the right to submit the work under kurrilo's dual licence (`MIT OR Apache-2.0`):

```bash
git commit -s -m "fix: description of change"
```

There is no CLA; DCO sign-off is checked automatically in CI.

## Building & Testing Locally

### Prerequisites
- Rust `1.90+` (see `rust-toolchain.toml` for the pinned version)
- Zig `0.17.1` (to build `libghostty-vt`)
- On Linux cross-building for Windows: `cargo-xwin`, `curl`, `python3`
- On Windows native: MSVC Build Tools (Windows 10/11 SDK)

### Running Checks (Linux)
```bash
scripts/xbuild fetch          # downloads & verifies pinned libghostty-vt, ConPTY, and fonts
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --locked -p kurrilo-config -p kurrilo-render -p kurrilo-vt
scripts/xbuild build --release
```

### Code Style
- Format with `cargo fmt` (`rustfmt.toml`).
- Keep changes concise and focused; avoid speculative abstractions or boilerplate.
- Never weaken existing tests or error handling.
- All `unsafe` blocks require a `// SAFETY:` comment explaining the invariant.
