# Renaming the product to oyez: plan

- **Status:** not started. The name is decided (David, 11 December 2026; decisions.md §2,
  `positioning.md` §8). Blocked on nothing for the code; the public parts (the cask, the GitHub
  org, anything shipped) wait on the domain being bought and the trademark search (§2 Open).
  **Mode: PLAN FIRST**: it touches the user's real config (the agents' hooks and MCP entries).
- **Spec:** decisions.md §2 (name, app and command, Volume, the box), §16 (Logotype);
  `positioning.md` §7 rule 9 and §8; the boards in `brand/oyez/boards/`.
- **When:** before M6.1. The bundle identifier and the folder in Application Support are for good
  once a signed build ships; every rename after that needs a migration for every user, not for
  one Mac.

## The rule

**Everything the app or the command shows, writes or is called becomes `oyez`; nothing the
person sees still says atelier or `atl`.** Lowercase everywhere inside (decisions.md §2 Volume):
the app's name in the menu bar, About, Finder and the cask is `oyez`.

## Two passes

1. **The name (this plan):** identifiers, paths, words. Nothing drawn. It can land now.
2. **The look (after the studio delivers, `brand/studio-brief.md`):** the app icon, the About
   window, the `--help` banner. Until then the app keeps Cell's icon and prints no banner; it is
   silent anyway.

## What carries the name today

Found on 11 December 2026 (`grep` on `crates/`, David's Mac). Each line is a red/green change
unless it says otherwise.

### The bundle and the binaries

| Today                                           | Becomes                                                         | Where                               |
| ----------------------------------------------- | --------------------------------------------------------------- | ----------------------------------- |
| `CFBundleName`, `CFBundleDisplayName` `Atelier` | `oyez`                                                          | `crates/xtask/src/bundle.rs`, tests |
| `CFBundleIdentifier` `local.atelier.dev`        | a reverse-DNS on the domain bought (`sh.oyez.app` if `oyez.sh`) | the same; M6.1 signs it             |
| `Atelier.app`, its executable `atelier`         | `oyez.app`, executable `oyez`                                   | `crates/app/Cargo.toml` `[[bin]]`   |
| the command `atl`                               | `oyez`                                                          | `crates/cli/Cargo.toml` `[[bin]]`   |

One binary or two: today the app and `atl` are separate executables in `Contents/MacOS/`. With one
name for both, decide whether `oyez` with no arguments in a terminal opens the app (as `code` and
`zed` do) or prints `--help`. Proposal: `--help`, and `oyez open` opens the app; the app's own
executable stays a separate binary under another file name inside the bundle.

### What it writes on this Mac

| Today                                                                                                                                                    | Becomes                        | Migration                                                                           |
| -------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------ | ----------------------------------------------------------------------------------- |
| `~/Library/Application Support/Atelier/` (settings, histories, drafts, backups, avatars, repos, shell)                                                   | `.../oyez/`                    | moved once at first launch if the new one is absent                                 |
| the socket `atelier.sock`, `atelier-<pid>.sock`                                                                                                          | `oyez.sock`, `oyez-<pid>.sock` | none: made at each launch                                                           |
| temporary folders `atelier-pasted/`, `atelier-tmp`, `atelier-watch`                                                                                      | `oyez-...`                     | none                                                                                |
| `ATELIER_*` in a pane's environment (`ATELIER_VAULT`, `ATELIER_PANE`, `ATELIER_SOCKET`, `ATELIER_WORK`, `ATELIER_FIRST_PROMPT`, the shell integration's) | `OYEZ_*`                       | read both for one release where a user sets them (`ATELIER_WORK`); set only the new |
| test and debug variables (`ATELIER_TEST_RC`, `ATELIER_BUDGET_FACTOR`, `ATELIER_FRAME_LOG`, `ATELIER_GALLERY`, `ATELIER_CHECK`)                           | `OYEZ_*`                       | none                                                                                |

### What it writes in a vault (per machine, out of git)

| Today                                                                                                                         | Becomes  | Migration                               |
| ----------------------------------------------------------------------------------------------------------------------------- | -------- | --------------------------------------- |
| `.atelier/` (spaces, checks, drafts, kept, looked, `hooks-trusted.json`, `windows.json`, `recent.json`, its own `.gitignore`) | `.oyez/` | renamed at open when `.oyez/` is absent |

`.atelier/` keeps itself out of git, so nothing is committed and no other Mac is affected. The
one thing to keep is `hooks-trusted.json`: lost, every hook asks again before it runs (§9), which
is safe but noisy.

### What it writes into the agents' config (the user's real files)

| Today                                                                                                                                          | Becomes                                                 |
| ---------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------- |
| hooks running `/Applications/Atelier.app/Contents/MacOS/atl status <word> --harness ...` in `~/.claude/settings.json`, Codex's and pi's config | `/Applications/oyez.app/Contents/MacOS/oyez status ...` |
| the MCP server named `atelier` in `mcpServers`                                                                                                 | `oyez`                                                  |

- Connect already recognises its own hooks by their program (`connect/mod.rs`, `program == "atl"`)
  so Disconnect can take them out. It must recognise **both** names for the migration: at
  launch, a harness connected with the old hooks is reconnected with the new ones in one write,
  backed up first, as Connect does; the old MCP entry goes in the same write.
- Until then, a renamed app with old hooks would leave every agent silent (no dot), the worst
  failure the product has. This is the one part that is not optional.

### Words in files people and agents read

- Each board's `template.md` and `board.yml` hooks that call `atl` (David's `boards/atelier/
board.yml`: `atl send ...`). The app cannot rewrite a person's hooks; it says so once, in the
  status bar, when a hook runs `atl` and `atl` is gone, and `oyez` keeps an `atl` alias for one
  release. The default template the app writes says `oyez`.
- The MCP tools' descriptions and the CLI's own help: `oyez`.
- `CLAUDE.md`, `decisions.md`, `docs/`: decisions.md §2 says to read Atelier as oyez until this
  lands; the words change after the code, in one `docs:` commit.
- The crates (`atelier-app`, `atelier-core`, ...) are internal: renaming them is optional and
  costs only churn. Proposal: rename with the repo, in one `refactor:` commit, or never.

### Outside the app

- The repos: `xd4v/atelier` and `xd4v/atelier-site` (GitHub redirects renamed repos; the vault's
  `repos:` fields and the worktree folders follow).
- The Homebrew cask `oyez` (M6.1), the GitHub org, the domain: decisions.md §2 Open.

## Order

1. Connect recognises both names, and migrates (tests first: the old hooks in, the new ones out,
   a backup made, nothing else in the file touched).
2. The bundle, the binaries, the `atl` alias.
3. Application Support, the socket, the temporary folders, the environment.
4. `.atelier/` to `.oyez/`.
5. Words: help, MCP descriptions, the default template, the docs.
6. After the studio: the icon, the About window, the `--help` banner (decisions.md §2 Terminal).

David launches the renamed build himself and checks: his agents still report (a dot turns lime
on a prompt), his spaces and histories came back, Settings kept his choices.
