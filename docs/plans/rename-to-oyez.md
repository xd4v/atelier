# Renaming the product to oyez: plan

- **Status:** built (11 December 2026), the name pass. The look (the icon, the About window, the
  `--help` banner) waits on the studio (`brand/studio-brief.md`); the release's bundle identifier
  waits on the domain (decisions.md §2 Open).
- **Spec:** decisions.md §2 (name, app and command, Volume, the box), §16 (Logotype);
  `positioning.md` §7 rule 9 and §8; the boards in `brand/oyez/boards/`.
- **When:** before M6.1. The bundle identifier and the folder in Application Support are for good
  once a signed build ships; every rename after that needs a migration for every user, not for
  one Mac.

## The rule

**Everything the app or the command shows, writes or is called becomes `oyez`; nothing the
person sees still says atelier or `atl`.** Lowercase everywhere inside (decisions.md §2 Volume):
the app's name in the menu bar, About, Finder and the cask is `oyez`.

## Decided (David, 11 December 2026)

1. **No shims.** David is the only one who has run Atelier, so there is no `atl` alias and no
   reading of `ATELIER_*` beside `OYEZ_*`. What Atelier wrote on his Mac is brought over once, at
   the first launch of oyez (below); the one `atl send` in his own `board.yml` is changed by hand.
2. **The launch moves his agents over, without a click**, as Connect would: backed up, merged,
   the first backup kept for an exact undo. Claude Code's server is changed through its own
   `claude mcp`, found where his shell finds it.
3. **The old app goes:** Atelier is quit before oyez's first launch, and `Atelier.app` leaves
   `/Applications`.
4. **The development bundle's identifier is `local.oyez.dev`** (notifications are granted once
   more); the release's comes with the domain.
5. **`oyez` with no arguments prints its help.** Opening the app from the command is not needed:
   `open` already shows a file in a space.
6. **Every instance**, the crates included (`oyez-core`, `oyez-app`, ...), the mockups
   (`mockups/oyez-*.html`) and the screenshots. Not renamed: Cell's retired brand files in
   `brand/` (they draw the old name; they stay until the studio's replace them, §2) and the
   history that names Atelier on purpose (`positioning.md` §11, decisions.md §2).
7. **The default vault is `~/oyez`.**

## What carries the name, and what became of it

### The bundle and the binaries

| Atelier                                   | oyez                                                                       |
| ----------------------------------------- | -------------------------------------------------------------------------- |
| `CFBundleName` `Atelier`                  | `oyez`                                                                     |
| `CFBundleIdentifier` `local.atelier.dev`  | `local.oyez.dev`; the release's on the domain (`sh.oyez.app` if `oyez.sh`) |
| `Atelier.app`, its executable `atelier`   | `oyez.app`, its executable `oyez-app`                                      |
| the command `atl`, beside the executable  | `oyez`, beside it: what agents' hooks run                                  |

### What it writes on this Mac

| Atelier                                                       | oyez                                    | Brought over                                       |
| ------------------------------------------------------------- | --------------------------------------- | -------------------------------------------------- |
| `~/Library/Application Support/Atelier/`                      | `.../oyez/`                             | at launch (`renamed::carry_support`), first thing  |
| the socket `atelier.sock`, `atelier-<pid>.sock`               | `oyez.sock`, `oyez-<pid>.sock`          | dropped: made at each launch                       |
| the shell integration `shell/atelier.{bash,zsh}`              | `shell/oyez.{bash,zsh}`                 | dropped: written at each launch                    |
| temporary `atelier-pasted/`, `.atelier-tmp`, `atelier-watch`  | `oyez-pasted/`, `.oyez-tmp`, ...        | none                                               |
| `ATELIER_*` in a pane, and the test and debug variables       | `OYEZ_*`                                | none: set at each pane's start                     |
| the default vault `~/Atelier`                                 | `~/oyez`                                | none: a remembered vault is where it was           |

Carrying a folder renames it whole when oyez's is not there yet, else moves only what oyez's
lacks and leaves the rest where it was (never lost); an emptied old folder goes.

### What it writes in a vault (per machine, out of git)

`.atelier/` becomes `.oyez/`, brought over at launch for every vault this Mac knows
(`renamed::carry_state`), so saved spaces, windows and `hooks-trusted.json` (no hook asks again)
come back. It keeps itself out of git, so nothing is committed and no other Mac is affected.

### What it writes into the agents' config (the user's real files)

| Atelier                                                                         | oyez                                                  |
| ------------------------------------------------------------------------------- | ----------------------------------------------------- |
| hooks running `/Applications/Atelier.app/Contents/MacOS/atl status ...`         | `/Applications/oyez.app/Contents/MacOS/oyez status ...` |
| Claude's `mcp__atelier__<tool>` rules in `permissions.allow`                    | `mcp__oyez__<tool>`                                   |
| the MCP server `atelier` (Claude's `.claude.json`, pi's `mcp.json`)             | `oyez`, renamed where it was among yours              |
| Codex's `[mcp_servers.atelier]` table, its mark and its `ATELIER_*` `env_vars`  | `[mcp_servers.oyez]`, `OYEZ_*`                        |
| pi's `extensions/atelier.ts`                                                    | `extensions/oyez.ts`; Atelier's deleted               |

- **Connect takes Atelier's for its own** (`connect::ours_program`, `server::has_ours_json`,
  `renamed::*`): a profile with anything of Atelier's reads "out of date", and connecting again
  replaces it. A file of Atelier's name that Atelier did not write (an `atelier` server of another
  tool, a pi extension of yours) is not ours and is never touched.
- **At launch**, off the UI thread, `connect::migrate` reconnects each profile with anything of
  Atelier's left, to the `oyez` beside the app (not when that `oyez` is missing: hooks never point
  at nothing). What fails is said in the status bar, with Settings › Agents to fix it.
- **The exact undo holds:** disconnecting after the move gives back the files as they were before
  Atelier connected, when nothing else changed them since.
- **Found on the way, fixed for every reconnect:** a reconnect kept the first connect's backup
  even when the file had changed since (a `/model` switch, a server of yours like `whimbot` in
  pi's `mcp.json`), so a later disconnect undid that change too. It now keeps the first backup
  only while the file is exactly what the first connect wrote; otherwise the undo goes back to the
  file as it is, without ours.

### Words in files people and agents read

- The help, the MCP server's name and its tools' descriptions, the default template: `oyez`.
- `CLAUDE.md`, `decisions.md`, `positioning.md`, `docs/`, `mockups/`: `oyez`, lowercase, as rule 9
  says, with the history that names Atelier on purpose kept.

### Outside the repo

- The repos: `xd4v/atelier` to `xd4v/oyez`, `xd4v/atelier-site` to `xd4v/oyez-site` (GitHub
  redirects the old addresses); the vault's `repos.yml`, its tasks' `repos:` fields and this Mac's
  clones follow.
- David's vault: the board `atelier` becomes `oyez`, its tasks' copies under `work/` with it.
  Moving it moves the folders every agent of the board works in: done with no agent running.
- **How:** one script for David's Mac, `~/oyez-move.py`, not in this repo (it is one Mac's, once).
  Run from Terminal after this task went to done (its hooks install `oyez.app`) and Atelier is
  quit: a dry run first, then `--apply`. It renames the two GitHub repos and the clones, commits
  the vault's board, `repos:` and hooks renamed, moves `work/` and repairs git's worktrees,
  rewrites the saved spaces, trusted hooks and `repos.json`, moves the agents' conversations
  (Claude's `projects/`, pi's `sessions/`, filed by folder) so each still resumes, and puts
  `Atelier.app` in the Trash. Everything it edits is backed up first and every move logged;
  `--undo <backup>` puts this Mac back (the vault through a revert commit; GitHub by hand).
  Rehearsed both ways on a home made like David's. Claude Code asks once to trust each moved
  folder, and each copy's first build after the move is a full one (cargo keys on paths).
- The site's own repo follows in `landing-page/site-repo-says-oyez`.
- The Homebrew cask `oyez`, the GitHub org, the domain: decisions.md §2 Open.

## After the studio

The icon, the About window, the `--help` banner (decisions.md §2 Terminal), in their own task.

David launches the renamed build himself and checks: his agents still report (a dot turns lime
on a prompt), his spaces and histories came back, Settings kept his choices.
