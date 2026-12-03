# Shell integration (M1.6): plan

- **Status:** built (M1.6). Fish deferred (§8).
- **Spec:** decisions.md §8 (capture sources), execution plan M1.6.

## What it gives

Per pane, every command run at the prompt: its text, folder, exit code, start and duration.
Nothing on screen in M1.6; the running command in pane headers (M3.x), the command log (M3.6),
sign-off's work log and MCP `wait_for_exit` read it.

## Reading the marks

- The shell prints invisible escapes: OSC 133 `A` (prompt), `B` (end of prompt), `C` (command
  runs; ours carries the typed line as `cmdline_url=<percent-encoded>`, kitty's form), `D;<exit>`
  (command done), and OSC 7 `file://host/path` (the folder).
- alacritty drops OSCs it does not know, and its event loop owns the PTY. So the session hands the
  loop a wrapper of the PTY (`EventedPty` delegated); its reader passes every byte through
  unchanged and picks the marks out on the reader thread. alacritty's tested loop stays.
- Pure, tested on byte slices: a streaming scanner (marks split across reads; a mark capped at
  16 KiB, a longer command line cut and flagged; malformed escapes skipped, output never held
  back), and a fold from marks to commands. Times are taken by Atelier when a mark arrives, not
  read from the shell. Finished commands wait in a bounded queue on the session.

## Getting the hooks into a shell

The scripts are compiled into the binary and written to
`~/Library/Application Support/Atelier/shell/`, atomically and only when changed. If they cannot
be written, the shell starts plain with the user's config untouched and the status bar says so:
pointing `ZDOTDIR` at a missing folder would silently skip the user's whole zsh config.

| Shell | Entry | Hooks |
|---|---|---|
| zsh | `ZDOTDIR` = our folder; our `.zshenv` restores the user's `ZDOTDIR` (or unsets it) and sources their `.zshenv`, so zsh reads their `.zprofile`, `.zshrc`, `.zlogin` itself | `preexec` (the typed line), `precmd`, re-registered last on the first prompt so themes cannot drop them |
| bash 4+ | login shell with `--posix` and `ENV` = our script, which leaves POSIX mode and reads `/etc/profile` then the first of `~/.bash_profile`, `~/.bash_login`, `~/.profile`, as a login bash would; it stays a login shell | `PROMPT_COMMAND` (kept, ours added) and a `DEBUG` trap for the start (an existing one chained) |
| bash 3.2 | ignores `ENV` as a login shell (tested), so: non-login with `--rcfile` = our script, which reads the same login files itself | same; `logout` refuses and `~/.bash_logout` does not run, the only differences |

The scripts are installed and the bash version asked once at launch, before the first window
exists (so no UI waits on it; a few milliseconds, and the version only for bash).

## Safety

- Each script removes its own traces (`ZDOTDIR`, `ENV`, our variables), so a nested shell,
  `sudo -s` or ssh never inherits it.
- Hook functions keep `$?` and the user's options (`emulate -L zsh`), print nothing but the
  escapes, and never replace an existing `PROMPT_COMMAND` or `DEBUG` trap.
- `ATELIER_SHELL_INTEGRATION=0` turns it off until Settings exists. Shells other than zsh and bash
  start as they always did.

## ⌘K: clear the pane, keep the prompt

The marks say a prompt began, not on which row: our tap sees bytes before the emulator parses
them, and alacritty batches reads, so a row cannot be pinned without hacking the emulator. The
shell knows its prompt, so it redraws it:

- Our prompt mark carries `atelier` (`133;A;atelier`): this shell has the clear key, `ESC [9999~`
  (no keyboard sends it), bound to clear-screen in every keymap. Ctrl-L would not do: bash's
  vi-insert mode leaves it unbound.
- At one of our prompts Atelier sends the key; the shell clears and redraws its prompt whole.
  Alacritty pushes the cleared screen into history, so the reader watches for that clear
  (`ESC [2J`, within a second of the key), alacritty's wakeup (sent once a batch is parsed) makes
  the history clear due, and the next frame empties it.
- Elsewhere (a command running, a prompt without our mark, over ssh say) the cursor's line is
  kept; a full-screen program is left alone.

## Done when

Integration tests on real zsh, bash 3.2 and bash 5: command text, folder, exit code and duration
for a passing and a failing command and after a `cd`, and a marker set by the user's own rc file
is still there.
