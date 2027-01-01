# Getting Started

## Requirements

- Windows 10 22H2 or later, or Windows 11 (x64 or ARM64).
- No Visual C++ redistributable required (statically linked CRT).

## Installation

### Portable Zip

Download `kurrilo-<version>-x64.zip` (or `-arm64.zip`, `<version>` without a leading `v`, e.g. `0.23.3`) and `SHA256SUMS` into the same folder from [GitHub Releases](https://github.com/aggress/kurrilo/releases) (or use a self-built `target/package` zip and `SHA256SUMS`, skipping `gh attestation verify`), open **Windows PowerShell 5.1 or PowerShell 7** in that folder, and run (`Unblock-File`, `Expand-Archive`, and `cd` print nothing on success; if `kurrilo\` already exists, delete it first or pass `-Force` to `Expand-Archive`; `.\kurrilo.exe` opens the window and returns your prompt immediately):

```powershell
(Get-FileHash .\kurrilo-<version>-x64.zip -Algorithm SHA256).Hash -eq ((Get-Content .\SHA256SUMS | Select-String 'kurrilo-<version>-x64.zip').Line -split '\s+')[0]
gh attestation verify .\kurrilo-<version>-x64.zip --repo aggress/kurrilo
Unblock-File .\kurrilo-<version>-x64.zip
Expand-Archive .\kurrilo-<version>-x64.zip -DestinationPath .
cd .\kurrilo
.\kurrilo.exe
```

(`gh attestation verify` applies to downloaded GitHub Releases assets and requires the GitHub CLI `gh`, logged in.)

### winget

```powershell
winget install aggress.kurrilo
```

### Uninstall

- **Portable Zip:** delete the extracted `kurrilo` folder.
- **winget:** run `winget uninstall aggress.kurrilo`.
- To also remove saved configuration and profiles, delete `%LOCALAPPDATA%\kurrilo`.

## Code signing policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

- **Authors / committers:** [@aggress](https://github.com/aggress) (maintainer; repository commits made via maintainer-controlled automation carry `@aggress`'s GitHub noreply identity, with MFA enforced on GitHub).
- **Reviewers:** [@aggress](https://github.com/aggress) (reviews all external pull requests and releases).
- **Approvers:** [@aggress](https://github.com/aggress) (approves every signing request, with MFA enforced on SignPath and GitHub).
- **Privacy:** This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. kurrilo collects and transmits no telemetry, crash reports, or usage data.

## Quick Keyboard Shortcuts

| Action | Shortcut |
|---|---|
| New tab | `Ctrl+Shift+T` |
| Close pane / tab | `Ctrl+Shift+W` |
| Split right / down | `Ctrl+Shift+O` / `Ctrl+Shift+E` |
| Command palette | `Ctrl+Shift+P` |
| Search scrollback | `Ctrl+Shift+F` |
| Copy full matched line (in search) | `Alt+Enter` |
| Open Settings | `Ctrl+,` |
| Reload config | `Ctrl+Shift+,` |
