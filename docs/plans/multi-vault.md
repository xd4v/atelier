# Several vaults (M4.5): plan

- **Status:** building (David's nod, 4 December 2026: "simple, elegant", the approach below under
  "How it is built"). Every call is made; nothing is left to draw.
- **Spec:** decisions.md §4 "Several vaults". Screens, each with its PNG in `screenshots/`:
  - [`atelier-vault-menu`](../../mockups/atelier-vault-menu.html)
    ([png](../../screenshots/atelier-vault-menu.png)): the switcher open.
  - [`atelier-vault-add`](../../mockups/atelier-vault-add.html)
    ([png](../../screenshots/atelier-vault-add.png)): adding a vault.
  - [`atelier-vault-remove-menu`](../../mockups/atelier-vault-remove-menu.html)
    ([png](../../screenshots/atelier-vault-remove-menu.png)): a vault's right-click menu.
  - [`atelier-vault-remove`](../../mockups/atelier-vault-remove.html)
    ([png](../../screenshots/atelier-vault-remove.png)): removing a vault.
  - [`atelier-board`](../../mockups/atelier-board.html)
    ([png](../../screenshots/atelier-board.png)): the switcher closed, at the top of the sidebar,
    as on every screen with a sidebar (the board and its menus, new view, new task, go to, search,
    commands, space, sign-off, the task menu and delete).
  - [`atelier-notification-desktop`](../../mockups/atelier-notification-desktop.html)
    ([png](../../screenshots/atelier-notification-desktop.png)): a banner while you are in
    another app, with the Dock.

## What the mockups decide

- **A vault is a set of boards with its own folder and its own git**, as §4 describes one; a Mac
  can hold several (`personal` in `~/Atelier`, `whimsical` cloned from the team's remote, `oss`).
  The window shows one at a time.
- **The switcher** sits at the top of the sidebar, above the boards: the current vault's name and
  a chevron, in grey. A blue dot beside it says another vault has something waiting on you
  (its title names it: `whimsical: 1 waiting on you`).
- **Its menu** (`vaults`): one row per vault, the name over its folder (`~/Work/whimsical-vault ·
  git` when it syncs), on the right its agents working (lime dot, count) and waiting on you (blue
  dot, count), and a check on the current one. Then a hairline, **Add vault…** and **Show in
  Finder**, a hairline, and the hint `⌃⌘1 ⌃⌘2 ⌃⌘3 to switch` (the design drew ⌃1, which tabs own;
  changed in the mockup to the decided keys).
- **Add a vault** is a sheet like the first run's: **Clone** a team's vault from git (the remote),
  **Open folder** (a vault already on this Mac), or **New vault** (an empty folder, with git);
  then its **name**, with the folder it will use beside it (`whimsical`, `~/Work/whimsical-vault`).
  Cancel, or **Add vault** (⌘↵).
- **The status bar counts the current vault** (`3 agents working · 4 waiting on you` match
  `personal`'s row); other vaults reach you through the switcher's dot.
- **Away from the window** nothing changes for the current vault: a banner per task, `board ·
  task` on its second line. The Dock icon stays as it is (the desktop mockup's lens was redrawn
  lime to match).

## What already holds

- Every pane carries `ATELIER_VAULT`, its own vault (`workspace.rs`), and `atl mcp` passes it on
  (`connect/server.rs`): `atl status`, `atl` and the MCP tools already act on the pane's vault.
- Task folders (`<vault>/work`), spaces and the command log (`<vault>/.atelier/`), auto-commit and
  sync (M4.1, M4.2) are all per vault already: a second vault is a second instance of each.
- The first run already clones and creates a vault (M2.5): Add vault reuses it and adds Open
  folder.

## What changes

1. **This Mac's vaults, in `core::settings`.** `settings.json` goes from one `vault` to a list:
   name, folder, in the menu's order, and the current one. Schema up; a schema 1 file reads as one
   vault named after its folder. Pure and tested. `ATELIER_VAULT` still opens that vault, as the
   only one, for that launch.
2. **The app holds several vaults.** One `VaultModel` (watcher, auto-commit, sync) per vault, all
   following their files from launch, so the counts and dots of a vault you are not looking at are
   live. Switching a window's vault swaps what it shows; nothing is reloaded.
3. **The rollup stops at the vault** (M3.2): pane, task, board, vault, and no app-wide level, as
   vaults are separate. The menu's counts and the switcher's dot read each vault; the status bar,
   ⇧⌘U, notifications and the badge read the current one. One function still.
4. **The socket** stays one per app. A status names its pane; the app knows each pane's vault.
5. **Windows** (`.atelier/windows.json`, M1.5) are saved per vault today; each window's location
   gains its vault, saved once for the app (Application Support), so a relaunch reopens each
   window on its own vault.
6. **The switcher, its menu and Add vault** in `app`, from the mockups, keys in the M1.4 keymap.
7. **A vault's menu** (right-click a row): Switch to (its ⌃⌘ key), Show in Finder, Rename…, Remove
   from Atelier….
8. **Removing a vault** forgets it in `settings.json`, never touches its folder: what the sheet
   lists is worked out off the UI thread (its live agents from the rollup, commits not pushed from
   its sync, M4.2); `push first` pushes now and the row updates; Remove vault ends its agents,
   stops its watcher, auto-commit and sync, and a window showing it switches to the next vault.
   A row with nothing to say is left out. Pure and tested: what the sheet says, which vault comes
   next.
9. **Rename… edits in place** in its row (Return or clicking away keeps it, Escape leaves it), as
   ⌘R does for a tab; only the name changes, in `settings.json`. **Removing the current vault**
   switches its windows to the next vault in the menu first; **the last vault** cannot be removed,
   its item dimmed.

## How it is built (the approach David nodded to)

- **A vault the app has open is one thing**, `app::vaults::Open`: its `VaultModel` (files,
  watcher), its agents, its git (auto-commit and sync), its code state, and its `Workspace` once a
  window has shown it. The app holds the list, `Vaults`, opened from `settings.json` at launch, so
  a vault you are not looking at still follows its files, commits, syncs and hears its agents.
  This replaces the per-app globals (the agents, the code, the git, the socket's one window).
- **An agent is found by vault, then task, then pane.** Every request a pane sends names its vault
  (`ATELIER_VAULT`, which every pane and `atl mcp` already carry): the socket hands it to that
  vault's agents or workspace. A request naming no vault (an `atl` from before) goes to the one
  vault open, or is refused when there are several.
- **The rollup stops at the vault on its own:** each vault's agents are its own, so the status
  bar, ⇧⌘U, go to and commands read the current one, and the switcher's dot and the menu's counts
  read each.
- **Switching** shows another vault's workspace in the window: its spaces and agents keep running
  behind, nothing is reloaded.
- **Settings** go from one `vault` to a list (name, folder) and the current one; a schema 1 file
  reads as one vault named after its folder. `atl` with no `--vault` uses the current one.

## Decided (David, 4 December 2026)

1. **Vaults are separate.** Everything acts on the current vault only: its boards on ⌘1 to ⌘9,
   ⇧⌘U, go to, search, commands, notifications and the Dock badge. An agent waiting in another
   vault posts no banner and adds nothing to the badge.
2. **Only switching crosses vaults:** the menu, and ⌃⌘1 to ⌃⌘9 in the menu's order. ⇧⌘1 to ⇧⌘9
   were considered: macOS keeps ⇧⌘3 and ⇧⌘4 for screenshots, so the third and fourth vaults could
   never be reached. ⌃1 to ⌃9 stay tabs'.
3. **What tells you to switch** is the switcher's blue dot and the menu's counts, as drawn.
4. **Ids** are unique within a vault, not across vaults.
5. **Rename… edits in place; removing the current vault switches first; the last one stays.**
6. **The Dock icon** stays as it is (decisions.md §2); its following agents' state is an idea
   (`docs/ideas.md`), not planned.

## Milestone

- In `core`, pure and tested: the vault list (read, write, migrate), the rollup's vault level,
  which vault a pane, a window and a status belong to.
- In `app`: one model per vault; the switcher and its menu; Add vault; Show in Finder; the keys;
  windows reopening on their vaults.
- **Done when:** the switcher, menu and sheet match their mockups by screenshot; an agent waiting
  in a vault you are not looking at turns the switcher's dot blue and its menu row's count within
  a frame of `atl status waiting`; a schema 1 `settings.json` reopens as before; adding a cloned
  vault and switching to it never reloads the first.
