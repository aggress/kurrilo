# Changelog

All notable changes to kurrilo are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.23.3] - 2027-01-01

### Changed
- Maintenance release published from the fresh repository baseline with immutable releases and 7-day Dependabot cooldown enabled.

## [0.23.2] - 2026-12-24

### Added
- **Troubleshooting CLI flag (`--diagnostics` / `/diagnostics`):** Captures startup environment, swap-chain mode (`hwnd` vs `composition`), transparency/blur settings, DPI, window/cell/grid size, config warnings, DPI changes, config reloads, UTC-timestamped mouse press/release events, slow frame draws (`>= 20 ms`), and slow mouse/key input-to-paint round-trips (`50 ms`–`5000 ms`, paired with `draw_ms`) to `%TEMP%\kurrilo-diagnostics.log` (or an explicit path via `--diagnostics=<path>` / `/diagnostics:<path>`). Zero overhead when disabled.

## [0.23.1] - 2026-12-23

### Fixed
- **Performance (swap chain):** Keep opaque windows (`background-opacity = 1.0`, the default) on `CreateSwapChainForHwnd` (`DXGI_ALPHA_MODE_IGNORE`, Independent Flip) for zero overhead, and use triple-buffered DirectComposition (`BufferCount: 3` + `Present(0, 0)`) when transparency is enabled so DWM never double-waits on VSync.
- **Mouse offset & hover flood in multiplexers (`herdr`):** Stay on 1-based SGR cell coordinates even when a child app leaks `CSI ? 1016 h` (SGR-Pixel mouse mode), preventing pixel coordinates from being misread as rows/columns.
- **Drag lag:** Deduplicate consecutive sub-cell mouse motion reports before writing to ConPTY/SSH so high-polling mice don't flood mouse-tracking TUIs during drag selection.

## [0.23.0] - 2026-12-22

### Added
- Configurable window transparency (`background-opacity`, `background-opacity-cells`) and Windows 11 DWM backdrop blur (`background-blur`: `none`, `acrylic`, `mica`, `mica-alt`) with instant live reload via DirectComposition. Text stays 100% opaque.
- Custom background image support (`background-image`, `background-image-opacity`, `background-image-fit`: `contain`/`cover`/`stretch`/`none`, `background-image-position`: `top-left`..`bottom-right`) decoded once via Windows WIC into an immutable D3D11 texture with zero idle CPU or extra working-set RAM.
- New **Transparency & background image** group under **Settings → Appearance** (directly beneath **Colours** / **Theme**), configurable globally and per profile.
- Themes can now carry `background-opacity`, `background-opacity-cells`, and `background-blur` while user `config` and profile settings still override them.
- Three new translucent built-in themes: **Obsidian Aperture** (smoked midnight glass with cyan/ice accents), **Estuary Glass** (coastal teal-charcoal Acrylic glass with terracotta cursor), and **Warm Vellum** (frosted light paper-glass with Windows 11 Mica).

### Fixed
- Single-tab titlebar text and window caption buttons now automatically switch to dark ink on light themes for high contrast.

## [0.22.3] - 2026-12-20

### Added
- Added Microsoft Store install link (`https://apps.microsoft.com/detail/9MV5KFH23RDZ` / `winget install 9MV5KFH23RDZ`) as the primary recommended install method in `README.md`.

### Fixed
- Fixed live remote drag-out progress not appearing in the activity line during transfer (`post_progress` now triggers `WM_PAINT` via `InvalidateRect` so updates paint even while `SHDoDragDrop` is inside COM's modal wait loop, active file-transfer progress takes priority over background OSC 7501 `Working` items in `Part::Progress`, and drag-out progress is scoped to the active tab only).
- Hardened `Renderer::measure()` to force leading alignment on temporary DirectWrite layouts so trailing- or center-aligned formats never measure as ~0 width.
- Upgraded all three README drag-and-drop GIFs to crisp antialiased TrueType `DejaVu Sans` typography.

## [0.22.2] - 2026-12-20

### Fixed
- Fixed a deadlock when dragging out large remote folders under `drag-folder-zip = ask` that hung both Windows File Explorer and kurrilo without showing the confirmation dialog: `RemoteData` now runs in the process-wide COM MTA (`Agile = false`, marshaled via `CoMarshalInterThreadInterfaceInStream` + `CoUnmarshalInterface`) and shows kurrilo's dark-theme folder-zip prompt in a standalone top-level popup window (`crates/app/src/drag_dialog.rs`) independent of `SHDoDragDrop`'s COM modal loop.
- Fixed the Settings sidebar footer version label clipping (`v0.22.1` rendering as `1`) by measuring and drawing with the leading-aligned 11 DIP text format instead of the trailing-aligned shortcut format.

## [0.22.1] - 2026-12-20

### Added
- Custom dark-theme confirmation dialog for remote folder drag-out `.zip` preflight (`Download as .zip` / `Download unpacked` / `Cancel`), replacing Windows' native `MessageBoxW`.
- Right-clicking the empty titlebar area beside multiple tabs now opens the profiles & settings menu (matching single-tab mode).
- Dedicated `File Dragging & Remote Setup` documentation page (`docs-site/src/file-dragging.md`) covering `~/.bashrc` setup, what is inside `kurrilo.bash`, and `Shift` + click drag-out instructions.

### Fixed
- Remote drag-out `"Not found"` errors now show the resolved remote path and hint about `sudo` / `root` shells (`Not found: <path> — if in sudo, exit sudo or drag full path`).
- Settings sidebar footer hover pill around the crane logo and version number now uses symmetric 8 DIP horizontal padding and measures the version with its drawn text format.

## [0.22.0] - 2026-12-19

### Added
- Configurable font family and text colour for the tab bar (`tab-bar-font-family`, `tab-bar-text-color`) and activity line (`activity-line-font-family`, `activity-line-text-color`), editable in `config` and in Settings (**Appearance → Tab bar** and **Activity line → Appearance**) with live reload and installed-font picker previews.
- Added the `Why It Was Built` section to `README.md`.

## [0.21.1] - 2026-12-19

*(Note: `v0.21.0` was tagged without a published GitHub Release after `CRATE_NOTICES.md` tripped CI's freshness check; `v0.21.1` carries all `v0.21.0` changes plus the packaging updates below.)*

### Added
- Unsigned x64 MSIX packaging (`packaging/msix/AppxManifest.xml.in`, `scripts/msix-pack`, `MakeAppx.exe` CI job, `MinVersion="10.0.22000.0"` Windows 11 x64) for Microsoft Store submission.
- `PRIVACY.md` (zero telemetry / zero background network requests) and explicit Windows 11 (x64, 24H2 build 26100) tested-platform statement in `README.md`.
- Pre-release + tag-gated release promotion workflow (`.github/workflows/promote-release.yml`, `scripts/promote-release`) so releases are promoted to `latest` only after `scripts/release-gate` passes on the CI-built zip and MSIX (`A-242`).

### Fixed
- Refreshed `CRATE_NOTICES.md` for `0.21.1` so `scripts/notices --check` passes in Release CI.

## [0.21.0] - 2026-12-19

### Added
- Profile Settings `Test` button and inline status/error band beside the `Command` row, plus a held terminal pane footer bar on fast non-zero exit or spawn failure (`Edit in Settings`, `Retry`, `Close`).
- Clickable `kurrilo` logo and version in the Settings sidebar footer (pointer cursor + `"kurrilo on GitHub"` tooltip) opening `https://github.com/aggress/kurrilo`.
- Remote drag-and-drop showcase GIFs, `Configuration & Profiles` guide, and `About the name` section in `README.md`.

### Changed
- Remote SSH drag-out now tags every fetched file and `.zip` with Windows' NTFS Mark-of-the-Web (`Zone.Identifier`, `ZoneId=3`) and delivers it via lazy `CF_HDROP`, eliminating Windows Explorer's misleading `"from this website"` security prompt while keeping downloaded files tagged.

## [0.20.0] - 2026-12-17

### Added
- `tmux` pane awareness for remote drag-in, clipboard image paste, and drag-out (multi-pane layouts, zoomed panes, status bar top/bottom, and hosts running both `herdr` and `tmux` in one SSH round-trip, with zero remote setup).
- `tmux` DCS passthrough for OSC 6974 SSH-key status in `shell-integration/kurrilo.bash` (when `allow-passthrough on` is enabled).

### Fixed
- Active and dragged tab titles and hover close buttons now switch to dark ink on light theme backgrounds.

## [0.19.0] - 2026-12-16

### Added
- Remote folder drag-out (unpacked multi-level folders or `.zip` archive) with absolute POSIX path support and live activity-line progress bar.
- `drag-max-size` (default `1024` MB) and `drag-folder-zip` (`ask` / `always` / `never`) settings under Appearance -> File transfers.
- Public documentation (`README.md`, `ARCHITECTURE.md`, `docs/security-model.md`, `CONTRIBUTING.md`, `SECURITY.md`, mdBook docs site).
- `cargo-fuzz` targets for VT/OSC stream, `herdr` snapshot parser, config parser, and SSH/drag-drop parsers.
- `#![forbid(unsafe_code)]` on `kurrilo-config`, `kurrilo-vt`, and non-Windows `kurrilo-render`.
- Build-time stripping of unlicensed Font Logos glyphs (`U+F300`–`U+F381`) from bundled Nerd Fonts Symbols.

## [0.18.9] - 2026-12-13

### Fixed
- Support base-36 alphanumeric workspace and pane IDs in `herdr` remote file drag-out and drop lookups.

## [0.18.8] - 2026-12-13

### Fixed
- Read pane IDs directly from `herdr api snapshot` for remote drag-out/drop lookups.

## [0.18.7] - 2026-12-13

### Fixed
- DirectWrite-measured Settings popover widths across all controls and DPI scales.
- Display renamed destination filename on the activity line after single-file drag-drop rename.

## [0.18.6] - 2026-12-13

### Added
- Single-file drag-drop rename on SSH copy when the destination path omits a trailing `/`.
- Persistent failure notice on the activity line when remote drag-out fails.

## [0.18.5] - 2026-12-12

### Fixed
- `Alt+Enter` in search copies the full unwrapped logical line across screen wraps on primary and alternate screens.
- Fractional DPI scaling for Settings popovers.

## [0.18.4] - 2026-12-12

### Added
- Tab right-click context menu (Rename, Duplicate, Close).
- Single-tab titlebar right-click profiles and settings menu.
- `Alt+Enter` / `Ctrl+Enter` in search to copy matched line or exact match.

## [0.18.3] - 2026-12-12

### Added
- Tab drag reordering and middle-click close.
- Security hardening (`/DEPENDENTLOADFLAG:0x800`, strict SSH/drag-drop validation) and rendering/VT performance optimizations.
