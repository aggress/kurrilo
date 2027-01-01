# Replay fixtures

Each `<name>-<cols>x<rows>.vt` is a raw byte stream recorded from a real terminal session; `<name>-<cols>x<rows>.txt`
is the screen it must produce (trailing blanks trimmed), written by hand.

- `bash-basic-40x8`: `script(1)` on Linux, bash running printf, `tput clear`, SGR colours and inverse,
  `ls --color=always`, a line wrap at 40 columns and two cursor moves.
- `powershell-jump-178x41`: Windows PowerShell 5.1 with kurrilo's shell integration and PSReadLine, through the
  bundled ConPTY, captured from a clean Windows 11 session: `echo one`,
  `1..80 | % { "out $_" }`, `echo after`, ending at the next prompt. PSReadLine redraws each keystroke with absolute
  cursor moves; ConPTY passes OSC 133 and OSC 7 through in order.
