# Shell Integration

kurrilo ships optional shell integration scripts in `shell-integration/` for PowerShell, bash, and zsh:

- `shell-integration/kurrilo.ps1` — PowerShell (Windows)
- `shell-integration/kurrilo.bash` — Bash (WSL or remote Linux hosts)
- `shell-integration/kurrilo.zsh` — Zsh (WSL or remote Linux hosts)

## What Shell Integration Enables

- **Current directory reporting (OSC 7):** New tabs and splits inherit the active working directory; the activity line displays the current folder and host.
- **Prompt & command marks (OSC 133):** Jump between prompts, click to reposition the cursor on the command line, and copy the last command's output.
- **Proven local drag-out (OSC 6973):** Uses the per-pane `KURRILO_PANE_SECRET` environment variable to authenticate local shell prompts so untrusted remote output cannot trigger local file drags.
- **SSH agent key display (OSC 6974):** Optionally displays loaded SSH agent key names on the activity line.

## Enabling on Remote Linux Hosts

Copy `shell-integration/kurrilo.bash` (or `kurrilo.zsh`) to the remote host and add this line at the end of `~/.bashrc` (or `~/.zshrc`):

```bash
[[ -f ~/.config/kurrilo/kurrilo.bash ]] && source ~/.config/kurrilo/kurrilo.bash
```

For a line-by-line breakdown of what `kurrilo.bash` does and step-by-step instructions on dragging files in and out (including `Shift` + double-click drag-out, `herdr`/`tmux` setup, and clipboard image paste), see **[File Dragging & Remote Setup](file-dragging.md)**.
