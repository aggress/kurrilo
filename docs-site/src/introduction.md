# kurrilo

**kurrilo** is a native Windows terminal emulator written in Rust, powered by Ghostty's `libghostty-vt` state machine, bundled Microsoft ConPTY, and Direct3D 11 + DirectWrite rendering.

## Key Features

- **Modern terminal emulation:** Full VT/OSC support via `libghostty-vt`, including Kitty graphics, Kitty keyboard protocol, synchronized output, and hyperlinks.
- **Ghostty-compatible config & themes:** Drop in existing Ghostty `key = value` configuration files and colour themes.
- **Native Windows UX:** GPU-accelerated rendering with per-monitor DPI scaling, drag-and-drop tabs, splits, command palette (`Ctrl+Shift+P`), quick-terminal visor, and a native Settings window (`Ctrl+,`).
- **Fast search & copy:** Literal and regex scrollback search (`Ctrl+Shift+F`) with `Alt+Enter` full logical-line copy across screen wraps.
- **Safe file drag-and-drop:** Drag files in or out of local, WSL, and remote SSH panes (including optional `herdr` pane lookup) with explicit confirmation dialogs.
