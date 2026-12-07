# Setting up a task's copy of a repo

Status: built (6 December 2026), as below. The design changed once on the way (David): the setup
tab and the footer's "Link it?" became `atl setup` in a new task's first pane, before your shell,
and `atl link`. Mockup: `atelier-setup`.

A task's copy of a repo (its worktree in the task folder) holds only what git tracks. A `.env` or a
`secrets.yml` your code needs stays in your own checkout, so scripts and agents fail in the copy.
This makes it one file, written once per repo, run before your eyes when a task's copies are made.

## The rule, in one sentence

**A new task's first pane sets its copies up, as `repos.yml` says, then says what they lack, before
your shell.**

## The file

`repos.yml` at the vault's root, beside `boards/`, versioned and synced with the vault:

```yaml
github.com/me/a:
  setup:
    - ln -sf "$MAIN_CHECKOUT/secrets.yml" secrets.yml
github.com/me/b:
  setup:
    - ln -sf "$MAIN_CHECKOUT/.env" .env
    - npm install
```

- Keys are repos as a task's `repos:` names them (normalized the same way).
- A command is a string, or `name:` and `cmd:`, as in `board.yml` (the same `Hook` type).
- Each runs in the copy, in order, through your login shell (`$SHELL -l -c`, as hooks run), with
  the task's environment, `MAIN_CHECKOUT` (this Mac's checkout of the repo, from `repos.json` in
  Atelier's folder) and `REPO` (the copy's name). Nothing in the file is per machine.
- Forgiving: no file, or a repo not in it, means no setup; unknown keys are ignored. What cannot
  be used (a key naming no repo, a command beside its repo rather than under `setup:`) is said in
  coral when setup runs, never only dropped.
- **It fills itself**: the ⌘N sheet adds the repo you pick (`github.com/me/b:`), and its picker
  offers the repos the file lists; `atl link` adds a link line. **Edit repos.yml** in the command
  palette opens it in Atelier's own editor (a tab in the pane you are in, in a space), made first,
  its comments saying how a setup is written.

## When it runs, and how it looks

- **When opening a task makes copies** (`Folder.added`): the first time it opens, or when a repo
  was added to its `repos:`. Its first shell pane (never an agent's) runs `atl setup` at your
  shell's first prompt, after your `.zshrc` or `.bashrc` (David, 7 December 2026: a Homebrew PATH
  set in `.zshrc` left `direnv` unfound when it ran before the shell): the integration's scripts
  run the line handed in `ATELIER_FIRST_PROMPT` once (`integration::first`). A shell without the
  integration runs it before it starts (`integration::before`), with your login files only.
  Reopening runs nothing.
- **`atl setup`** runs it again, by hand or by an agent: after editing `repos.yml`, or for a task
  made before.
- Each command is shown as if you had typed it, its output as it comes (colours, progress bars,
  questions it asks), each line Atelier writes marked with a violet bar where a prompt would be
  (violet means automation, §16):

  ```
  ▍ web · npm install  repos.yml
  ...its output...
  ▍ ✓ 9.2s
  ```

  The repo and source are quiet, the command bright, success grey, a failure coral
  (`▍ × exit 1 · 4.1s`). A failure stops that copy's setup; the others go on; `atl setup` is
  offered again at the end, and `atl setup` exits non-zero.

## Trust

A pull can bring a `repos.yml` from someone else, so each setup command is asked about until you
trust it, as a column's hook is (`hook_trust`, `repos.yml` and the repo in place of a board and a
column): in the terminal, before it runs, `y yes · a always · n no`. Where nothing can ask (no
terminal), it is not run, and said.

## What a copy lacks

After the commands, for each copy, the files git ignores in your checkout
(`git ls-files --others --ignored --exclude-standard --directory`) whose path looks like a secret or
a setting (it holds `.env`, `config`, `secret`, `credential`, `.local`, `.pem` or `.key`, any case:
David, after everything git ignores in a real repo filled the pane with caches and samples), that
are files (not folders such as `node_modules/`), small (64 KB at most) and missing from the copy (a
link there, even dangling, counts); five at most, the rest counted. Then how it works, every time:

```
▍ ~/code/web has files that look like secrets or settings, not in this copy:
▍   .env.local
▍ link one into every task's copy: atl link .env.local
▍ how each repo's copy is set up: ~/vault/repos.yml
```

The path is ⌘-clickable, and **Edit repos.yml** opens it as a tab in the pane you are in.

**`atl link <file>`**, in the copy (or anywhere in the pane of a task with one copy), checks the
file is in your checkout, adds `ln -sf "$MAIN_CHECKOUT/<file>" <file>` under the repo in
`repos.yml`, trusts it (you asked for it) and runs it now. Atelier never links or copies a file
you have not named. Only shown when copies are new, so ignoring it is enough: nothing to decline.

Files outside the repo (`~/.aws/credentials`, the keychain, ssh keys) work from any folder and
need nothing.

## As built

- `core::repos_file`: reading, `with_repo`, `with_setup`, `add_repo`, `add_setup`, `file_to_edit`.
- `core::setup`: `copies`, `of_task` (the copies made where missing, and what went wrong),
  `run` (given how to run, ask and look: pure), `missing`, `missing_in`, `link_line`.
- `core::ink`: the terminal colours, which the theme reads.
- `atl setup`, `atl link` (`crates/cli`), tested end to end against real repos.
- The app: `Folder.added`, `Opened.setup`, `shell::Setup`, `TerminalView::restored`'s `first`.
- `repos.yml` is committed by the auto-commit and followed by the watcher (`Refresh::Repos`).

## Not in this plan

- Copying instead of linking: a line you can write yourself (`cp`), never a default.
- Cleaning up copies when a task is done: deleting a task sends its folder to the Trash and deletes
  its branch; anything else is a column hook's job.
- A Settings page for `repos.yml`: it is a file, edited like `board.yml`.
