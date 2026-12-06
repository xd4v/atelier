# Setting up a task's copy of a repo

Status: agreed with David (6 December 2026), the file filling itself from the ⌘N sheet. Steps 1
to 5 built (`388ceb5` to `60e4c15`); `repos.yml` is committed and synced like a board's file
(`079b0e1`). Steps 6 and 7 wait for their drawing (`atelier-setup`).

A task's copy of a repo (its worktree in the task folder) holds only what git tracks. A `.env` or a
`secrets.yml` your code needs stays in your own checkout, so scripts and agents fail in the copy.
Today you fix it by hand in every task. This plan makes it one file, written once per repo, run
before your eyes when a task's copies are made.

## The rule, in one sentence

**`repos.yml` says how each repo's copy is set up; Atelier runs it, in a tab you watch, when it
makes a task's copy.**

## The file

`repos.yml` at the vault's root, beside `boards/`, versioned with the vault:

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
- Each runs in the copy, in order, with the task's environment (`TASK_ID`, `TASK_DIR`, ...) and
  `MAIN_CHECKOUT`: this Mac's checkout of the repo (from `.atelier/clones.json`). Nothing in the
  file is per machine.
- Forgiving: no file, or a repo not in it, means no setup. Unknown keys are ignored. A file that
  does not parse is said in the status bar, and no setup runs from it.
- Optional, like `board.yml`. Nobody has to know it exists until they need it.

## It fills itself

- **The ⌘N sheet writes the repo you pick**: a repo not in `repos.yml` yet gets a bare entry
  (`github.com/me/b:`, no setup), appended, the rest of the file untouched. Nothing is asked in the
  sheet: it stays title, repo, ⌘↵.
- **The sheet's picker reads it**: the repos in `repos.yml` are offered on every Mac, beside the
  folders linked on this one (a repo with no checkout here is named by its address, as today).
- **"Link it?" fills in the setup** (below), the first time a copy of the repo is made.
- So the usual flow writes nothing by hand: pick `b` in ⌘N, the copy is made, **Link it** on
  `.env`, and every later task of `b` has it. Only commands Atelier cannot guess (`npm install`)
  are typed into the file.
- Onboarding asks nothing about repos: the first task is the moment.

## When it runs

- **When Atelier adds a copy** (`task_folder::prepare` returned it in `added`): the first time a
  task opens, or when a repo is added to its `repos:`. Never on a plain reopen.
- **Run setup** in ⇧⌘P, in a space: runs it again for every copy of the task. For tasks made
  before `repos.yml` had their repo, and after you edit it.

## How you see it

- The space opens with a **setup** tab in front: a real terminal running the commands one by one,
  each announced (`b · npm install`), its output live, colours and progress bars included.
- The tab title carries its state: running (lime dot), done, failed (coral dot).
- **A failed command stops that repo's setup** and says so at the tab's foot, in coral, with
  **retry**, which runs the setup again (its commands are the kind that run twice: `ln -sf`,
  `npm install`). The other repos still run. Each command runs in a shell of its own, as each
  hook does, through your login shell (`$SHELL -l -c`), so `npm` is found as in your terminal.
- When it is done, the tab stays until you close it (⌘W). No rule about it closing itself.
- Your shell pane opens beside it at once: you are never kept waiting to type.

## Trust

A pull can bring a `repos.yml` from someone else, so each setup command is asked about until you
trust it, exactly as a column's hook is (`hook_trust`, keyed by repo instead of board and column).
The question comes up in the setup tab before the command runs.

## "Link it?": finding what the copy is missing

After a repo's setup has run, Atelier lists, in your checkout, the files git ignores that exist:

```sh
git ls-files --others --ignored --exclude-standard --directory
```

and keeps only those that are files (not folders such as `node_modules/`), small (64 KB at most),
not noise (`.DS_Store`, `*.log`), and missing from the copy. For each one left, the setup tab's
foot asks:

> `b` has `.env` in `~/code/b` that git does not track. **Link it** into every task's copy · not this one

- **Link it** adds `- ln -sf "$MAIN_CHECKOUT/.env" .env` under the repo in `repos.yml` (appended,
  the rest of the file untouched) and links it in this copy now.
- **Not this one** is remembered on this Mac (`.atelier/setup-declined.json`) and never asked again.
- Atelier never copies or links a file you have not said yes to.

Files outside the repo (`~/.aws/credentials`, the keychain, ssh keys) work from any folder and
need nothing.

## Build order (each step test-first)

1. **`core::repos_file`**: parse `repos.yml` into repo → setup commands; forgiving reading;
   add a bare repo entry, and one setup line under a repo, surgically. Pure, from a `&str`.
2. **App, the ⌘N sheet**: picking a repo writes its bare entry (off the UI thread, auto-committed
   as any vault change); the picker offers the repos `repos.yml` lists.
3. **`core::setup`**: the script the setup tab runs (each command announced, a repo stopping at
   its first failure said with its exit code, the others still run), with `MAIN_CHECKOUT` and
   `REPO`. Pure; run by real shells in `crates/core/tests/setup.rs`.
4. **`core::setup::missing`**: filter `git ls-files` output against sizes and the copy. Pure; a
   thin wrapper runs git off the UI thread.
5. **Trust** keyed by repo, in `hook_trust`.
6. **App, the setup tab** (after `atelier-setup` is drawn): opened in front when copies were added,
   a terminal running the script; title state; failure foot with retry; **Run setup** command.
   What `repos.yml` leaves out (`Repos::bad`: a key naming no repo, a command beside its repo
   rather than under `setup:`) is said there, never only dropped.
7. **App, "Link it?"** at the tab's foot.
8. `decisions.md` §5 gets the rule; the execution plan gets the mockup.

## Not in this plan

- Copying instead of linking: a line you can write yourself (`cp`), never a default.
- Cleaning up copies when a task is done: a column hook's job, as today.
- A Settings page for `repos.yml`: it is a file, edited like `board.yml`. **Edit repos.yml** in the
  command palette opens it in Atelier's own editor (David, 6 December 2026), made first when it is
  not there, its comments saying how a setup is written.
