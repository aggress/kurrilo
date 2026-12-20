# File Dragging & Remote Setup

kurrilo lets you drag files in both directions between Windows Explorer and your terminal — including straight into and out of specific split panes inside remote SSH sessions running `herdr` or `tmux` — and paste clipboard screenshots with `Ctrl+Shift+V`.

Local shells (PowerShell and WSL) work out of the box. For **remote Linux hosts over SSH**, one line in `~/.bashrc` enables full remote directory tracking and pane-aware transfers.

---

## 1. Remote Host Setup (`~/.bashrc`)

Copy [`shell-integration/kurrilo.bash`](https://github.com/aggress/kurrilo/blob/main/shell-integration/kurrilo.bash) (or `kurrilo.zsh` for Zsh) onto your remote Linux host and source it at the **end** of `~/.bashrc` (after any prompt theme such as Starship or Oh My Bash):

```bash
mkdir -p ~/.config/kurrilo
curl -fsSL https://raw.githubusercontent.com/aggress/kurrilo/main/shell-integration/kurrilo.bash \
  -o ~/.config/kurrilo/kurrilo.bash
```

Then add this line to the bottom of `~/.bashrc`:

```bash
# kurrilo shell integration (working directory, prompt marks, and SSH key status)
[[ -f ~/.config/kurrilo/kurrilo.bash ]] && source ~/.config/kurrilo/kurrilo.bash
```

Reload your shell (`source ~/.bashrc`) or reconnect over SSH.

### Using `tmux` over SSH

If you run `tmux` on the remote host, add this line to `~/.tmux.conf` so kurrilo's status escape sequences pass through `tmux`, then reload with `tmux source-file ~/.tmux.conf`:

```tmux
set -g allow-passthrough on
```

### Using `herdr` over SSH

Make sure `herdr` **0.9.5** (or a later version speaking protocol 22) is on your remote `PATH` (or `~/.local/bin/herdr`). kurrilo queries `herdr api snapshot` and `herdr pane read` over your existing SSH session to target the exact pane under your cursor.

---

## 2. What Is Inside `kurrilo.bash`?

You should always know what you are sourcing in `~/.bashrc`. `shell-integration/kurrilo.bash` is ~140 lines of plain Bash with **no external dependencies**, **no network calls**, **no background daemons**, and **no files written to disk**:

- **Interactive shells only:** exits immediately in non-interactive shells (`[[ $- == *i* ]] || return 0`) and guards against being sourced twice (`__kurrilo=1`).
- **Working directory reporting (`OSC 7`):** on each prompt via `PROMPT_COMMAND`, prints an invisible `file://$HOSTNAME<url-encoded $PWD>` escape sequence so kurrilo knows the remote host and folder you are currently in.
- **Prompt and command marks (`OSC 133`):** wraps `PS1` in invisible `133;A`/`133;B` markers, emits `133;C` when a command starts (via `PS0`, leaving any existing user `DEBUG` trap untouched), and emits `133;D;<exit-code>` when it finishes. Nothing visible is added to your prompt, and commands excluded from history (such as leading-space commands under `HISTCONTROL=ignorespace`) are never echoed.
- **SSH agent key display (`OSC 6974`):** runs `timeout 1 ssh-add -l` (capped at 1 second so a stuck forwarded agent never stalls your prompt) and reports only the key count and key comments/filenames — never private key material.
- **Local WSL pane authentication (`OSC 6973`):** in local WSL panes only, reads `KURRILO_PANE_SECRET` into an unexported shell variable and immediately `unset`s it from the environment so child processes never inherit it. Not used over SSH.
- **Never modifies `PATH`, aliases, or your visible prompt.**

You can read the entire script before installing it at [`shell-integration/kurrilo.bash`](https://github.com/aggress/kurrilo/blob/main/shell-integration/kurrilo.bash).

---

## 3. How to Drag Files in Practice

### Dragging a file or folder OUT (terminal → Windows Explorer)

1. List the file or folder in your terminal (for example with `ls` or `ls -la`).
2. **Hold `Shift` and click** on the filename or folder name to select it (or **hold `Shift` and drag** across a name that contains spaces).
   - *(Holding `Shift` bypasses mouse reporting inside `herdr`, `tmux`, `vim`, etc., so kurrilo makes a real text selection.)*
3. **Click inside the highlighted selection and drag it out** of the kurrilo window onto Windows Explorer, your Desktop, or another app, then release.
4. **What happens next:**
   - **Single file:** kurrilo resolves the active pane's working directory (including the exact `herdr` or `tmux` split pane under your selection), fetches the file over Windows' built-in `sftp.exe`, tags it with Windows' Mark-of-the-Web (`Zone.Identifier`, `ZoneId=3`), and drops it into Explorer with no extra security prompt.
   - **Folder:** kurrilo runs a quick preflight showing the file count and total size. Depending on your **Settings → Appearance → File transfers** (`drag-folder-zip`: *Ask when large*, *Always zip*, or *Never zip*, and `drag-max-size`, default `1024 MB`), it downloads the folder unpacked or as a `.zip` archive, showing live transfer progress in the activity line.
   - *Note on `sudo` / `root` shells:* Inside `herdr` or `tmux`, Linux prevents your normal user from reading `/proc/<pid>/cwd` of a `root` shell, so relative filenames dragged from a `sudo` prompt resolve against your pre-`sudo` directory. Exit `sudo` first or drag an absolute path (e.g. `/var/tmp/file.png`).

### Dragging files IN (Windows Explorer → terminal)

1. Drag one or more files from Windows Explorer onto the kurrilo window — if you are in a `herdr` or `tmux` split layout, drop directly onto the pane you want to receive the file.
2. A confirmation dialog appears showing the target host and destination folder.
   - Keep the trailing `/` (e.g. `/home/alice/app/`) to upload with the original filename.
   - Remove the trailing `/` and type a new filename (e.g. `/home/alice/app/report.png`) to **rename the file on upload**.
3. Press **`Enter`** (or click **Copy**): kurrilo uploads the file via `sftp.exe`, shows a completion notice in the activity line, and pastes the safely shell-quoted remote path into that pane.

### Pasting a clipboard image (`Ctrl+Shift+V`)

1. Copy a screenshot or image to your Windows clipboard.
2. Click inside the target pane (local shell, SSH, `herdr`, or `tmux`) and press **`Ctrl+Shift+V`**.
3. Confirm or edit the destination path and press **`Enter`**: kurrilo saves the PNG, uploads it over `sftp.exe` if the pane is remote, and pastes the path into the pane.
