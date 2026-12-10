# Atelier: execution plan (TDD milestones)

- **Status:** draft for review, 2 December 2026. Derived from `decisions.md` (the *what*, and §17's
  build order) and the mockups.
- **Purpose:** turn the spec into dependency-ordered bricks. Each milestone is sized to **one fresh
  Claude Code conversation** and leaves the workspace green and committed.

## How to execute a milestone (read this every time)

1. Open a **fresh** conversation. Read `CLAUDE.md`, this file, and the `decisions.md` sections and
   mockups the milestone cites. Do not rely on a previous conversation's context.
2. Check the milestone's **Mode**. `GO`: build now, red/green, the tests are the guardrail.
   `PLAN FIRST`: propose the approach (crates, structure, which user files are touched) and get a
   nod before writing much code. `DESIGN FIRST`: the screen is not drawn yet (§18); the mockup
   comes before the code.
3. Red/green TDD, one behavior per cycle, pure logic split from IO.
4. Finish with the `quality-check` skill, then commit per `CLAUDE.md`.
5. Note here anything that shifted. Progress lives in the dogfood vault from M0.4 on (`~/vault`, first made as `~/atelier-vault`):
   move the milestone's task to done there; this file's checkboxes are not the record. If a
   decision changed, update `decisions.md` in the same commit.

"Matches its mockup by screenshot" means loyal to it, not pixel for pixel: same layout, spacing,
colours and states. David launches the build and confirms.

## Screens: every mockup and the milestone that builds it

Open the HTML for exact values (colours, sizes, spacing: map each to a theme token), the PNG to see
it. Every screen with a sidebar draws the vault switcher at its top (M4.5); until M4.5 is built, a
milestone builds the rest of its screen and leaves that slot to M4.5.

| Mockup | Picture | Screen | Milestone |
|---|---|---|---|
| [`atelier-type-and-colour`](../../mockups/atelier-type-and-colour.html) | [png](../../screenshots/atelier-type-and-colour.png) | the type and colour sheet | M1.1 |
| [`atelier-task-states`](../../mockups/atelier-task-states.html) | [png](../../screenshots/atelier-task-states.png) | the six dots, and a card as its hooks run | M1.1 |
| [`atelier-tabs`](../../mockups/atelier-tabs.html) | [png](../../screenshots/atelier-tabs.png) | tabs in a pane: the strip, its menu, dragging | M1.8 |
| [`atelier-board`](../../mockups/atelier-board.html) | [png](../../screenshots/atelier-board.png) | the board, the vault switcher on top of the sidebar | M2.1, M4.5 |
| [`atelier-space`](../../mockups/atelier-space.html) | [png](../../screenshots/atelier-space.png) | a space: panes of tabs, agents, the task file, a file | M2.3, M1.8 |
| [`atelier-new-task`](../../mockups/atelier-new-task.html) | [png](../../screenshots/atelier-new-task.png) | the new task sheet | M2.5 |
| [`atelier-new-board`](../../mockups/atelier-new-board.html), [`-taken`](../../mockups/atelier-new-board-taken.html) | [png](../../screenshots/atelier-new-board.png) | the new board sheet | M5.7 |
| [`atelier-new-hover`](../../mockups/atelier-new-hover.html), [`atelier-new-menu`](../../mockups/atelier-new-menu.html) | [png](../../screenshots/atelier-new-menu.png) | the title bar's `+` and its menu | M5.7 |
| [`atelier-empty-first-run`](../../mockups/atelier-empty-first-run.html), [`atelier-empty-board`](../../mockups/atelier-empty-board.html) | [png](../../screenshots/atelier-empty-board.png) | a board with no task | M5.7 |
| [`atelier-empty-vault`](../../mockups/atelier-empty-vault.html) | [png](../../screenshots/atelier-empty-vault.png) | a vault with no board | M5.7 |
| [`atelier-agents-none`](../../mockups/atelier-agents-none.html) | [png](../../screenshots/atelier-agents-none.png) | Settings › Agents, no agent found | M5.7 |
| [`atelier-find`](../../mockups/atelier-find.html) | [png](../../screenshots/atelier-find.png) | find in a terminal pane | §6 Open |
| [`atelier-done-timeline`](../../mockups/atelier-done-timeline.html), [`-range`](../../mockups/atelier-done-range.html) | [png](../../screenshots/atelier-done-timeline.png) | the done timeline | §6 Board |
| [`atelier-tip-rules`](../../mockups/atelier-tip-rules.html) | [png](../../screenshots/atelier-tip-rules.png) | shortcut hints | §6 |
| [`atelier-setup`](../../mockups/atelier-setup.html) | [png](../../screenshots/atelier-setup.png) | a new task's first pane: its setup, what its copies lack | §5 |
| [`atelier-first-run`](../../mockups/atelier-first-run.html) | [png](../../screenshots/atelier-first-run.png) | choosing or cloning the first vault | M2.5 |
| [`atelier-file-reader`](../../mockups/atelier-file-reader.html) | [png](../../screenshots/atelier-file-reader.png) | a file opened with ⌘-click | M2.6 |
| [`atelier-task-menu`](../../mockups/atelier-task-menu.html) | [png](../../screenshots/atelier-task-menu.png) | a task row's right-click menu | M2.7 |
| [`atelier-task-delete`](../../mockups/atelier-task-delete.html) | [png](../../screenshots/atelier-task-delete.png) | deleting a task with live agents | M2.7 |
| [`atelier-task-delete-failed`](../../mockups/atelier-task-delete-failed.html) | [png](../../screenshots/atelier-task-delete-failed.png) | a delete that could not finish | M2.7 |
| [`atelier-settings-agents`](../../mockups/atelier-settings-agents.html) | [png](../../screenshots/atelier-settings-agents.png) | connecting agents | M3.3 |
| [`atelier-settings-boards`](../../mockups/atelier-settings-boards.html) | [png](../../screenshots/atelier-settings-boards.png) | settings, boards | revamp item 12 |
| [`atelier-space-run`](../../mockups/atelier-space-run.html) | [png](../../screenshots/atelier-space-run.png) | a long run popped into view | M3.5 |
| ~~`atelier-sign-off`~~ | | removed by the simplify revamp, item 3 ([plan](simplify-revamp.md)) | M3.8 |
| ~~`atelier-sign-off-failed`~~ | | removed by the simplify revamp, item 3 | M3.8 |
| [`atelier-board-calm`](../../mockups/atelier-board-calm.html) | [png](../../screenshots/atelier-board-calm.png) | the board, calmer: one-line meta, the last column quiet | M5.8 |
| [`atelier-review`](../../mockups/atelier-review.html) | [png](../../screenshots/atelier-review.png) | review: the task file, the agent, the diff pane | revamp 4, 5 |
| [`atelier-review-comment`](../../mockups/atelier-review-comment.html) | [png](../../screenshots/atelier-review-comment.png) | a note to the agent from lines of the diff (⌘L) | revamp 5 |
| [`atelier-move-confirm`](../../mockups/atelier-move-confirm.html) | [png](../../screenshots/atelier-move-confirm.png) | before a hook runs, one hook at a time | revamp 6 |
| [`atelier-check-failed`](../../mockups/atelier-check-failed.html) | [png](../../screenshots/atelier-check-failed.png) | a hook that failed after a move: the task back where it was, its output, retry, move anyway | revamp 6 |
| ~~`atelier-diff-all`, `-file`, `-split`, `-palette`~~ | | replaced by the diff pane (revamp item 5, [plan](simplify-revamp.md)) | M5.8 |
| [`atelier-sync-states`](../../mockups/atelier-sync-states.html) | [png](../../screenshots/atelier-sync-states.png) | the status bar's sync states | M4.2 |
| [`atelier-sync-resolve`](../../mockups/atelier-sync-resolve.html) | [png](../../screenshots/atelier-sync-resolve.png) | settling a sync conflict, piece by piece | Later: multiplayer |
| [`atelier-vault-menu`](../../mockups/atelier-vault-menu.html) | [png](../../screenshots/atelier-vault-menu.png) | the vault switcher open; a vault dragged to reorder it | M4.5 |
| [`atelier-vault-add`](../../mockups/atelier-vault-add.html) | [png](../../screenshots/atelier-vault-add.png) | adding a vault | M4.5 |
| [`atelier-vault-remove-menu`](../../mockups/atelier-vault-remove-menu.html) | [png](../../screenshots/atelier-vault-remove-menu.png) | a vault's right-click menu | M4.5 |
| [`atelier-vault-remove`](../../mockups/atelier-vault-remove.html) | [png](../../screenshots/atelier-vault-remove.png) | removing a vault | M4.5 |
| [`atelier-go-to`](../../mockups/atelier-go-to.html) | [png](../../screenshots/atelier-go-to.png) | ⌘P go to | M5.1 |
| [`atelier-commands`](../../mockups/atelier-commands.html) | [png](../../screenshots/atelier-commands.png) | ⇧⌘P commands | M5.1 |
| ~~`atelier-board-views-menu`~~ | | removed (revamp item 11) | |
| ~~`atelier-new-view`~~ | | removed (revamp item 11) | |
| [`atelier-search`](../../mockups/atelier-search.html) | [png](../../screenshots/atelier-search.png) | ⇧⌘F search | M5.3 |
| [`atelier-board-column-menu`](../../mockups/atelier-board-column-menu.html) | [png](../../screenshots/atelier-board-column-menu.png) | a column's `···` menu | M5.4 |
| [`atelier-board-app-menu`](../../mockups/atelier-board-app-menu.html) | [png](../../screenshots/atelier-board-app-menu.png) | the app menu | M5.5 |
| [`atelier-settings-shortcuts`](../../mockups/atelier-settings-shortcuts.html) | [png](../../screenshots/atelier-settings-shortcuts.png) | settings, shortcuts | M5.5 |
| [`atelier-settings-theme`](../../mockups/atelier-settings-theme.html) | [png](../../screenshots/atelier-settings-theme.png) | settings, theme | M5.5 |
| [`atelier-notifications`](../../mockups/atelier-notifications.html) | [png](../../screenshots/atelier-notifications.png) | banners, light and dark, and their rules | M5.6 |
| [`atelier-notification-desktop`](../../mockups/atelier-notification-desktop.html) | [png](../../screenshots/atelier-notification-desktop.png) | a banner while you are in another app, with the Dock | M5.6 |

## What changed from §17's build order, and why

- **`atl` moves up to Phase 0.** File-only commands need just `core`, they make `core`'s API real
  before any UI depends on it, and from M0.4 on, **Atelier's own build is tracked in an Atelier
  vault** (these milestones become its tasks). Dogfooding starts on day three, not month two.
- **Theme tokens and the dot come before the terminal.** Every surface renders through them,
  including the terminal's colours.
- **The hooks runner moves before sign-off.** Sign-off *is* running the `done` hooks.
- **A phase for the remaining surfaces** (views, search, go to, palette, settings), which §17 does
  not list.
- **Risk first inside each phase.** GPUI building without Xcode, and a terminal good enough to live
  in, are the two things that could sink the stack choice. They are proven before anything is built
  on top.

## Budgets (agreed 2 December 2026; acceptance criteria)

| What | Budget |
|---|---|
| Keystroke to glyph in a pane | under one frame (8 ms on 120 Hz) |
| Sustained output (`yes`, a big `cargo build`) | no dropped input, at most one repaint per frame |
| Open a task's space | under 50 ms to first paint |
| Cold launch to an interactive board | under 300 ms |
| Board with 1,000 tasks | scrolls and drags at full frame rate |
| Vault of 10,000 tasks | initial load under 200 ms with a warm file cache, then incremental only (cold load measured and reported, not gating) |
| Status change on drag | one line rewritten, visible to other readers within one frame (0.2 ms measured), flushed to disk off the UI thread (about 10 ms with macOS's full flush, measured in M0.2) |

Each budget gets a benchmark or a measured harness the first time its milestone touches it, so a
regression is a number, not a feeling.

---

## Phase 0: Foundations

### M0.1 Workspace, git, and an empty window · PLAN FIRST · §13
- `git init`, `.gitignore` (`target/`, `.atelier/`), the four crates (`core`, `cli`, `mcp`, `app`).
- Pin one GPUI version (crates.io release or a Zed git rev) and a compatible `gpui-component`;
  record the pin and the reason in `decisions.md` §13.
- *Shifted:* pinned `gpui-pre =0.3.15` with `gpui-base =0.12.0` (the unstyled layer) instead of
  `gpui-component`, and Rust 1.100.1 in `rust-toolchain.toml` (§13).
- `app` opens one empty window, ground `#0E0F13`, built with `runtime_shaders` and Command Line
  Tools only.
- CI on macOS: `cargo fmt --check`, test, clippy `-D warnings`, build.
- **Done when:** `cargo build --workspace` succeeds with the Command Line Tools as the active
  developer directory (Xcode is installed on the dev machine; not proven further for now); David
  launches the window; CI is green.
- **Plan first because:** the GPUI pin is the most expensive choice to reverse in the project.

### M0.2 The task file · PLAN FIRST · §3
- `Task::from_raw` / `to_raw` / `load` in `core`: frontmatter fields, the four sections, unknown
  keys preserved.
- Surgical edits: `set_status`, `set_field`, `append_decision`, `write_section(Commands)` change only
  the lines they own; everything else round-trips byte for byte.
- Task ids: slug validation, collision handling.
- Atomic write (temp file in the same directory + rename).
- *Shifted:* no YAML library; our own reader for a documented frontmatter subset. The id is the
  filename (no `id:` key), unique across the vault; the title is the body's `# heading` (§3).
- **Done when:** round-trip tests over a fixture corpus (hand-edited files, comments, odd spacing,
  CRLF, missing sections) pass byte for byte; a status change diffs as one line.
- **Plan first because:** the YAML strategy (a library plus a line-level editor, or a
  format-preserving parser) decides how every later write behaves, and the merge driver (M4.3)
  builds on it.

### M0.3 Vault and boards · GO · §4, §11
- Vault discovery (`~/Atelier`, overridable), `boards/<board>/board.yml` (columns, hooks), list
  boards and tasks; `Vault::from_raw` over an in-memory tree vs `Vault::load` from disk.
- Incremental update API: `apply(FsEvent)` changes one task without a rescan (the watcher plugs
  into it in M2.1).
- **Done when:** a 10,000-task generated vault loads within budget (benchmark committed);
  malformed `board.yml` or task files are reported per file, never fatal for the board.
- *Measured:* 130 ms median on the dev Mac (10 cores, warm cache). Reading the files is 123 ms of
  it, the OS floor; parsing is under 10 ms. Faster needs a summary cache, not worth it while under
  budget. `crates/core/tests/vault_budget.rs`, in CI at twice the budget.

### M0.4 `atl`, file commands · GO · §10
- `atl board list|new`, `atl task list|new|show|move|edit`, all over `core`, no app needed.
- Human output by default, `--json` for scripts and agents.
- *Shifted:* no `clap` and no `serde_json`: our own argument parser and JSON writer (CLAUDE.md,
  dependencies). The operations live in `core::ops`, so the MCP server (M3.4) reuses them as is.
- **Done when:** the dogfood vault exists at `~/atelier-vault` (separate from the default `~/Atelier`) and
  this plan's milestones live in it as tasks.

---

## Phase 1: A terminal worth living in

### M1.1 Tokens, the dot, the chrome · GO · §16, §7, `atelier-type-and-colour`, `atelier-task-states`
- One theme module: colours, the two sizes, two weights, spacing scale, durations. Golden test on
  the values.
- The 6 px dot in its four states; breathing honours macOS reduce motion.
- Window chrome: title bar with the breadcrumb slot, sidebar slot, status bar slot. Empty, but
  pixel-faithful to `atelier-board`.
- **Done when:** David confirms the chrome is loyal to `screenshots/atelier-board.png` in spacing
  and colour.
- *Shifted:* the chrome's measures are also checked by headless layout tests (GPUI's
  `test-support`), and `ATELIER_GALLERY=1` shows the type, colour and task-state sheets drawn with
  the real tokens, font and dot, to judge against their screenshots. JetBrains Mono 2.304 (400,
  600) is bundled; gpui-base's theme is filled from our tokens.

### M1.2 One terminal pane · PLAN FIRST · §13
- `portable-pty` + `alacritty_terminal`, output read and parsed off-thread, rendered by our own
  GPUI element (grid, colours from tokens, cursor), keyboard input, resize.
- **Done when:** `zsh`, `vim`, `htop`, `less` and `claude` all render and respond correctly; the
  sustained-output and keystroke budgets hold, measured.
- **Plan first because:** the render architecture (damage tracking, glyph cache, how output reaches
  the frame) is the heart of the product and expensive to redo. Zed's terminal view is GPL:
  reference only.
- *Agreed:* a fifth crate `terminal` (no GPUI); alacritty's own PTY layer, no `portable-pty`; a
  muted 16-colour set; 20 px rows. Output wakes the UI through a coalescing signal, at most one
  pending; the view re-shapes only damaged rows.
- *Measured* (`crates/terminal/tests/budget.rs`, dev Mac, release): a keystroke reaches the grid
  in 53 µs median, 225 µs p99; 80-column output streams at 78 MB/s, the macOS PTY's own ceiling
  for that stream (76 MB/s by `script`); a typed line reaches the program during a flood in
  0.9 ms median, 2.3 ms p99, none dropped. `yes` runs at only 2 MB/s, as it does for `script`:
  macOS's PTY spends that time on newlines, one every two bytes. Drawing cost per frame is logged
  by the app with `ATELIER_FRAME_LOG=1`.

### M1.3 Terminal fidelity · GO
- Selection and copy, paste (bracketed), scrollback with a cap, mouse reporting, cursor shapes
  (block, bar, underline), wide characters and emoji-width glyphs from programs, IME, the bell.
- **Done when:** each item has a test or a scripted check (`vttest` sections where they apply),
  and the reference list of programs from M1.2 still passes.
- *Done:* each item is tested (pure encoders, emulator-level selection and scrolling, real-PTY
  paste, bell and scroll tests, headless view tests for drag-copy, paste, wheel and IME). `vttest`
  was not run: it is not installed, and installing it changes the dev machine. The bell is decided
  (§16 Terminal): nothing in the pane you look at, `bell` on its task row otherwise; the session
  reports it, and the row shows it from M2.1.

### M1.4 Panes · GO · §6 Space
- **One keymap.** Every action Atelier binds lives in one table: the action, its default keys from
  §6 Shortcuts, the context it applies in (board, space, pane, terminal). A pure function from a
  key press and the current context to an action, with tests. Every later milestone adds its keys
  here, never a stray `KeyBinding`; M5.5 rebinds by editing this table. The bindings already in
  `main.rs` (⌘Q, ⌘C, ⌘V) move into it.
- A pure pane tree (split right ⌘D, down ⇧⌘D, close ⌘W, focus by direction ⌥⌘ + arrow, resize
  by ratio with ⌃⇧H / J / K / L, even out ⌃⇧⌘=) with tests, then GPUI wiring and draggable
  hairline dividers. Directional focus picks the nearest pane on that side, tested on uneven trees.
- Pane headers: `zsh`, or harness + model + state (the state comes in M3.2); ⌘R renames a pane.
- Terminal keys: ⇧⌘K clears the screen and keeps the scrollback; ⌃⌘= / ⌃⌘- / ⌃⌘0 step the
  terminal text size (§16 Terminal). ⌃⌘F toggles full screen.
- **Done when:** the layout math is fully unit-tested; splitting and resizing resize each PTY once
  per settled size.
- *Done:* the keymap (`crates/app/src/keymap.rs`) with its resolver; the pane tree in `core::space`
  (rects, directional focus, nudge, even out, names); a pane's size settles for 100 ms before its
  program hears of it, tested by counting resizes through splits and a ten-step drag. Choices not
  in a mockup: panes at least 176 × 120 px, dividers grabbed across 7 px, 5% per resize key, text
  from 8 to 32 px. A pane closes when its program exits, except the last.

### M1.5 Layout persistence · GO · §6 Space
- `.atelier/spaces/<task-id>.json`: tree, ratios, cwd per pane, agent session ids; saved on every
  change (debounced), restored on reopen. A missing cwd falls back to the task folder.
- The last location (a board or a task's space) is saved and reopened on launch (§6 Space,
  restore on relaunch). ⇧⌘N opens a new window on the current board; each window keeps its own
  location. Agent panes store their session id; resuming them lands in M3.3.
- **Done when:** serialize/restore round-trips in tests, and a schema version is written so later
  changes can migrate.
- *Shifted:* ⇧⌘N (a second window) is not built: Atelier has one window for now. It waits for
  windows, with "Move pane to a new window" (M5.1 leaves it out of the commands).

### M1.6 OSC 133 and shell integration · PLAN FIRST · §8
- Pure OSC 133 parser over byte slices: prompt start, command start, command end with exit code;
  timing and pane id attached.
- Shell integration injected without editing the user's rc files (the zsh `ZDOTDIR` shim; bash 4+
  in POSIX mode with `ENV`, staying a login shell; bash 3.2 with `--rcfile`), still sourcing their
  own config. Fish deferred (§8). Plan: `docs/plans/shell-integration.md`.
- **Done when:** zsh, bash 3.2 and bash 5 each report command text, cwd, exit code and duration in
  an integration test, a failing command and a `cd` included, and the user's own rc file still
  runs.
- ⌘K clears the pane, screen and scrollback, keeping the prompt being typed on: at one of our
  prompts the shell redraws it whole on a key only Atelier sends, so a two-line prompt survives;
  else the cursor's line. Nothing in a full-screen program. Added to the M1.4 keymap (§16
  Terminal).
- **Plan first because:** it sits in every user's shell startup; a mistake there breaks their
  terminal.

### M1.7 Reopen a closed pane · GO · §6 Space
- In `core::space`, pure and tested: a stack of the last 10 closed panes per space (place, ratio,
  folder, name, agent session id) and where one goes back (beside its old sibling at its old
  ratio, sibling gone, nested splits, a space down to one pane). ⇧⌘T in the M1.4 keymap.
- A shell reopens in its last folder; an agent pane needs M3.3's resume, so until then it
  reopens as a shell in its folder.
- **Done when:** close three panes, ⇧⌘T three times, and the layout matches the one before the
  first close, ratios included.
- *Shifted:* with tabs (M1.8) the stack holds closed tabs, a pane closed with its last tab among
  them; a tab comes back in its pane at its place in the strip. Built after M1.8, or with it.

### M1.8 Tabs in panes · DESIGN FIRST (the strip with 2+ tabs, §18 item 14) · §6 Space
- In `core::space`, pure and tested: a pane holds an ordered list of tabs and a focused one; new,
  close (the pane goes with its last), next and previous, by number, move along the strip, move
  to the pane that way. The focused pane's focused tab is what keys reach.
- The space file (`.atelier/spaces/`, M1.5) stores tabs per pane: schema version up, and a file
  from before reads as one tab per pane.
- A tab is the terminal the protocol already calls a pane: its own PTY, pane id in its
  environment, its own state in the rollup (M3.2), so `atl status`, `read_pane` and `run` need no
  change. A tab out of view keeps running and keeps its dot on its tab; ⇧⌘U focuses that tab.
- Keys from §6 in the M1.4 keymap: ⌘T, ⇧⌘] / ⇧⌘[, ⌃1 to ⌃9, ⌥⇧⌘[ / ⌥⇧⌘], ⌥⇧⌘ + arrow; ⌘W
  and ⌘R move from pane to tab. Tabs drag along their strip and onto another pane's.
- **Done when:** the strip matches its mockup by screenshot; the tab model is fully unit-tested;
  an agent in a hidden tab turns its tab blue within a frame of `atl status waiting`; a space
  saved with tabs reopens with them, and one saved before tabs reopens as it was.

### M1.9 The app's icon in the Dock · GO · §2 App icon
- Today `cargo run` starts a bare binary, so the Dock and ⌘-Tab show macOS's generic `exec`
  icon. At launch, the app sets `NSApplication.applicationIconImage` to the lit Grille
  (`crates/app/icon/AppIcon.icns`, every size with the hand-tuned small ones), compiled into the
  binary like the fonts: no bundle needed, so every development build shows it. Through `objc2-app-kit`, already built
  for GPUI: no new crate in the tree.
- Set once, on the main thread, before the first window; never per frame. A bundled build
  (M6.1) gets the same icon from `AppIcon.icns` before launch, so the Dock never flashes the
  generic one there.
- Only the lit icon (§2). The Dock following agent state stays an open item (§2 Open).
- **Done when:** a test checks the compiled icon holds every size from 16 to 1024 px; David runs
  the app and sees the Grille in the Dock and in ⌘-Tab.
- *Built:* `crates/app/src/dock_icon.rs`, called first thing at launch. The icns rather than one
  PNG, so macOS picks the hand-tuned 3 × 3 and 2 × 2 grilles where it draws small (680 KB in the
  binary). The lockfile names `objc2`, `objc2-app-kit` and `objc2-foundation` for the app; all
  three were already built for GPUI, at the same versions and features.

---

## Phase 2: Boards

### M2.1 Sidebar and board · GO · §6 Board, `atelier-board`
- Read-only board from the vault: columns, counts, task rows (dot, title, avatar, meta line), signed
  tasks grey; sidebar of boards.
- File watcher feeding `Vault::apply`; our own writes don't bounce.
- ~~A task whose pane rang the bell while out of view says `bell` in its meta line~~: moved to
  M2.3, where tasks first have panes.
- ⌘B shows and hides the sidebar; ⌘1 to ⌘9 open the boards in sidebar order.
- **Done when:** matches `atelier-board` by screenshot; editing a task file in another editor
  updates its row within a frame of the watcher event; the 1,000-task board scrolls within budget.

### M2.2 Moving tasks · GO · §6 Board
- Drag and drop between columns, ⌥← / ⌥→; status written surgically (M0.2). The column `+`
  comes with the new task sheet (M2.5): no control before what it does.
- **Done when:** a drag is one line in one file; Escape cancels; order inside a column is kept.

### M2.3 Opening a task · PLAN FIRST · §6 Space, `atelier-space`
- Task → space, breadcrumb. ⌘[ and ⌘] go back and forward through where you have been, a pure
  history (boards and spaces) with tests; from a space just opened, back is its board.
- A task whose pane rang the bell while out of view says `bell` in its meta line (§16 Terminal;
  moved from M2.1). The untitled space and `ATELIER_SPACE=1` retire (`docs/plans/last-location.md`).
- The markdown pane: plain-text editing with highlighting, rendered preview on ⇧⌘V (our own
  renderer over `pulldown-cmark`; Zed's is GPL). Closable like any pane; a title bar toggle brings
  it back. Plan: `docs/plans/opening-a-task.md`.
- **Done when:** matches `atelier-space` by screenshot (preview is DESIGN FIRST, §18 item 3, and
  ships behind it); edits save atomically and are not clobbered by an agent editing the same file
  (external change while dirty is surfaced, never lost).
- **Plan first because:** text editing in GPUI (`gpui-base`'s input vs our own) is a big,
  sticky choice.

### M2.4 Task folders and worktrees · PLAN FIRST · §5
- Remote URL → local clone config (per machine, outside the vault); ask once or offer to clone.
- `~/Atelier/work/<board>/<task-id>/`, one worktree per repo on `task/<id>`; panes open in the
  right place; `TASK_ID`, `TASK_FILE`, `TASK_DIR`, `BOARD` in every pane.
- **Done when:** the no-repo, one-repo and several-repo cases each have an integration test against
  throwaway repos.
- **Plan first because:** it creates branches and worktrees in the user's real repos. Plan:
  `docs/plans/task-folders.md`.

### M2.5 New task and first run · GO · `atelier-new-task`, `atelier-first-run`
- ⌘N sheet (title, column, repo, branch, spec; its agent picker removed, 6 December 2026), Create and Create and open. A
  column's `+` opens it with that column chosen (moved from M2.2).
- First run: start fresh (choose the vault) or join a team (clone a remote).
- **Done when:** both match their mockups; Create and open lands in a ready space.

### M2.6 ⌘-click to open · GO, the reader DESIGN FIRST · §6 Space, §18 item 12
- Pure and tested: the path or URL candidates on a row at a column (spaces, quotes, trailing
  punctuation, `path:line:col`), resolution against a folder and `~`, OSC 8 hyperlinks from the
  emulator.
- The pane's current folder: shell integration's (M1.6), else the PTY's foreground process (its
  cwd read from macOS, no shell needed). The existence check runs on a background executor; the
  blue underline shows while ⌘ is held, and only over what exists.
- ⌘-click: a folder opens in Finder, a URL in the default browser, any other file in the file
  reader beside the pane, at its line if one was given. A failed open says why in the pane header.
- The file reader (§18 item 12) is drawn first, then built on M2.3's text view: read-only, line
  numbers, live on watcher events, only visible lines laid out.
- **Done when:** ⌘-clicking each name in an `ls -l` listing, a `cargo` error's `file:line:col`, a
  URL and an OSC 8 link each does the right thing (scripted, against a real shell in a temp
  folder); hovering never stalls a frame; the reader matches its mockup by screenshot.

### M2.7 The task menu · PLAN FIRST (drawn: `atelier-task-menu`, `-delete`, `-delete-failed`) · §6 Board, §18 item 13
- Right-click a task row: Open, Move to ▸ (writes the `status:` line through M2.2's path), Delete
  task. Plan: `docs/plans/task-menu.md`.
- A selected task on the board (David): arrows move it, ↵ opens it, ⌘⌫ deletes it, ⌥← / ⌥→ move
  it; drawn as the menu's ringed row.
- Delete in `core`, pure where it can be: which files go (the task file to the Trash, its
  `.atelier/spaces/` state), which stay (task folder, worktrees, branches), whether to confirm
  (live agents). The Trash call and the file removal run off the UI thread; a failure shows in
  the status bar and the row stays.
- **Done when:** the menu matches its mockup by screenshot; moving is one line in one file;
  a deleted task is in the Trash, its row gone within a frame of the watcher event, its worktrees
  untouched (integration test against a throwaway vault and repo).

---

## Phase 3: Agents (the loop comes alive)

### M3.1 Socket and protocol · PLAN FIRST · §10
- Local Unix socket in the app (background thread, channel to the UI); versioned, line-delimited
  JSON protocol types in `core`, shared by `app`, `cli`, `mcp`.
- **Done when:** protocol round-trip tests; a client against a stopped app fails fast with a clear
  message; a stale socket file is recovered.
- **Plan first because:** three binaries depend on this protocol; changing it later is a migration.

### M3.2 `atl status` and the dots everywhere · GO · §7
- `atl status working|waiting|done` reads `TASK_ID` and the pane id from the env. With no
  `TASK_ID` or no app running it is a fast, silent no-op (exit 0, no file written): the Claude Code
  hooks are global, so it runs in every Claude session on the machine. No status ever moves a card
  (§7).
- One rollup function: pane → task → board → app-wide. Dots in pane headers, task rows, sidebar;
  "3 agents working · 4 waiting on you" in the status bar, the blue half clickable.
- A running command in a pane header and task row, with its elapsed time and `quiet 1m` after 60
  seconds without output (§6 Space).
- ⇧⌘U jumps to the next task waiting on you, longest waiting first: its space opens with the
  waiting pane focused. The order is a pure function over the rollup, with tests.
- **Done when:** the rollup is unit-tested; a scripted fake agent flips every surface within one
  frame. **This is the first build that replaces tabs for daily work.**

### M3.3 Connecting agents · PLAN FIRST · §6 Settings → Agents, `atelier-settings-agents`
- Detect Claude Code, pi and Codex (version, status). Connect writes the three status hooks plus
  observe-only `PreToolUse`/`PostToolUse` on shell commands into `~/.claude/settings.json`;
  disconnect removes exactly those.
- Resume per harness: `atl status` forwards the session id from the hook payload into the space
  file; opening the space runs the harness's resume command (`claude --resume <session>`, pi's
  equivalent) and the pane comes back waiting on you (§6 Space, restore on relaunch). ⇧⌘T on a
  closed agent pane (M1.7) resumes it the same way.
- **Then revisit shell scrollback** (David, after M1.5): §6 keeps it unsaved (size and secrets).
  With agents resuming, ask whether plain shells coming back blank still feels wrong; if so, plan
  the last ~1000 lines per pane, owner-only, shown above a hairline, as a change to §6.
- **Done when:** connect is idempotent, preserves every unrelated key and hook, backs up first, and
  disconnect restores the original byte for byte (tested on real-world settings fixtures).
- **Plan first because:** it writes the user's real config.

### M3.4 MCP server, file tools · GO · §10
- MCP spoken by our own code over core's JSON (David, M3.4: not `rmcp`, which would bring an async
  runtime and two serialization crates for newline-delimited JSON-RPC and a handful of methods),
  served by `atl mcp` (the `mcp` crate is a library); `list_boards`, `create_board`,
  `list_tasks`, `get_task`, `create_task`, `update_task`, `append_log`, `add_decision`, all over
  `core`, working with the app closed. `update_task` to `review` carries the agent's summary (§9).
- **Done when:** each tool has a test; a Claude Code session can create and move a task.

### M3.5 MCP server, live tools · GO · §10
- `open_space`, `open_pane`, `run`, `read_pane`, `wait_for_exit` (OSC 133 exit code),
  `close_pane`, over the socket. No call waits longer than 60 seconds (§10).
- Long runs pop into view (§6 Space): the `run` pane shows after 10 seconds, without focus;
  Ctrl-C and ⌘W stop it; its header settles to ok, failed or stopped by you; success folds away
  at the end of the agent's turn.
- **Done when:** an agent opens a pane, runs `cargo test` visibly, and gets the exit code back; a
  run longer than 60 seconds returns `still running` and the agent can answer in the meantime; a
  run stopped with Ctrl-C reaches the agent as stopped by the user.

### M3.6 The command log · GO · §8
- Append-only JSONL per task in `.atelier/`, from OSC 133 and agent hooks (`PostToolUse`); fields
  per §8; secrets redacted before the write; no output stored.
- **Done when:** redaction has a test corpus (tokens, keys, URLs with credentials, `export`
  lines); appends are O(1); reading is bounded.

### M3.7 Lifecycle hooks · GO · §11
- `board.yml` hooks per status, app defaults, once per repo, in order, stop at the first failure,
  output tail kept, timeouts.
- **Done when:** the runner is tested with fake hooks (pass, fail, hang, several repos).

### M3.8 Sign-off · PLAN FIRST · §9, `atelier-sign-off`, `atelier-sign-off-failed`
- The screen: summary, decisions, the distilled commands, changes (diff stats), hooks in order;
  Sign off ⌘↵ and Send back ⇧⌘↵; the failed state and its flipped actions.
- Distillation: a pure function from the log to the `## Commands` list.
- **Done when:** both mockups match by screenshot; distillation is tested on recorded logs; a
  failing hook pushes nothing and leaves the task in review.
- **Plan first because:** the distillation rules define what every task file will say forever.
  (The summary arrives with the agent's move to review, §9.)

---

## Phase 4: Git and sync

### M4.1 Vault auto-commit · GO · §12
- Debounced commits on meaningful events, structured messages, agent author, `Task-Id` trailer.
- **Done when:** a burst of 20 moves makes one commit; the vault never has a half-written file
  committed.
- *Built:* what changed under `boards/` only, found by `git status` (hand edits and changes made
  while the app was closed included), once the vault has held still 5 s or 60 s into a burst, and
  at quit. An agent's edits through its MCP tools are its own commit (`Request::Wrote`), authored
  by its harness with your email. [Plan](auto-commit.md).

### M4.2 Pull, push, sync states · GO · §12, `atelier-sync-states`
- Interval and focus-triggered pull/push, never prompting; the six status bar states.
- **Done when:** each state is reproduced in an integration test against a local bare remote.
- *Built:* at launch, on window focus (at most once in 30 s), every 5 minutes, after each commit,
  and "Sync now" (M5.1); merge, never rebase. A pull's own writes commit nothing and fetch nothing
  more. A pull's or a clash's note stays until the window has been in front 10 s. [Plan](sync.md).

### M4.3 A clash keeps yours, and says so · GO · §12
- Atelier is a solo product that uses git with good defaults; multiplayer is what git gives as a
  by-product (David, 4 December 2026). So no merge driver and no resolve screen yet: a sync whose
  merge clashes keeps your side of the clashing lines (`git merge -X ours`), takes everything
  else, and says it (`drag-cards.md: you and Sam changed the same lines; yours kept`). Theirs
  stays in the vault's history. A task deleted on one side and edited on the other is kept.
  Syncing never stops on a clash.
- **Done when:** two clones changing the same line of a task both end in sync, with the vault
  holding yours and the status bar saying so; a delete against an edit keeps the file.
- The field-level merge driver and the resolve sheet wait for multiplayer (below).

### M4.4 Code state, read only · GO · §12 Code
- Branch, ahead/behind, diff stats per repo, on cards and in the status bar; refreshed from
  watcher events on `.git`, not polled.
- **Done when:** a commit in a worktree shows on its card without a manual refresh.
- *Built:* the card says `+184 −22` (committed or not, all its worktrees); a space's status bar
  says `task/x · 2 ahead · 1 behind main` per worktree. Followed from file events on the work folder
  and each known clone's `.git`; a clone's base moving reads only that clone's tasks again.

### M4.5 Several vaults · built · §4 Several vaults · [plan](multi-vault.md)
- Screens: [`atelier-vault-menu`](../../mockups/atelier-vault-menu.html)
  ([png](../../screenshots/atelier-vault-menu.png)), the switcher open;
  [`atelier-vault-add`](../../mockups/atelier-vault-add.html)
  ([png](../../screenshots/atelier-vault-add.png)), adding a vault;
  [`atelier-vault-remove-menu`](../../mockups/atelier-vault-remove-menu.html)
  ([png](../../screenshots/atelier-vault-remove-menu.png)), a vault's right-click menu;
  [`atelier-vault-remove`](../../mockups/atelier-vault-remove.html)
  ([png](../../screenshots/atelier-vault-remove.png)), removing one;
  [`atelier-board`](../../mockups/atelier-board.html)
  ([png](../../screenshots/atelier-board.png)), the switcher closed on top of the sidebar, as on
  every screen with one.
- This Mac's vaults in `core::settings` (a list; a schema 1 file is one vault); one `VaultModel`
  per vault, all live from launch; the rollup stops at the vault (M3.2); windows remember their
  vault; the switcher, its menu, Add vault (the first run's clone and create, plus Open folder),
  Show in Finder, and a vault's own menu: switch to, rename, remove from Atelier (never its
  folder).
- *Shifted:* the socket did need a change. Task ids and pane numbers repeat across vaults, so
  every request now names its vault (`ATELIER_VAULT`, which `atl status` and `atl mcp` send), and
  an agent is found by vault, then task, then pane. Each open vault is one thing in the app (its
  files, agents, git, code state, workspace), which replaced the per-app globals. The calls were
  David's (vaults are separate, ⌃⌘1 to ⌃⌘9); the approach got his nod. A vault removed saves its
  spaces' task files first, as closing their tabs does.
- **Done when:** the switcher, both menus and both sheets match their mockups by screenshot;
  removing a vault leaves its folder byte for byte as it was; an agent waiting
  in another vault turns the switcher's dot blue within a frame of `atl status waiting`; a schema 1
  `settings.json` reopens as before; adding and switching to a vault never reloads the first.

### M4.6 From a branch to its task · built · §5 · [plan](task-prs.md)
- `task/<id>` names its task wherever a task is named (`atl`, its MCP tools, ⌘P); `atl task show`
  alone shows the pane's task, else the branch's.
- *Shifted* (David, 4 December 2026): PRs are a sign-off hook, a line of the `done` column in
  `board.yml`, so `atl pr`, a task's recorded PRs, their state from `gh` and their design are cut
  (decisions.md §11 "The loop is Atelier's; the rest is hooks").

---

## Phase 5: The rest of the surfaces

Each matches its mockup by screenshot.

- [x] **M5.1 Go to (⌘P) and commands (⇧⌘P)** · GO · `atelier-go-to`, `atelier-commands`; among
  the first commands, Show task file (the space's task markdown pane, M2.3). *Built:* the
  mockup's "Close pane" and "Rename pane" are "Close tab" and "Rename tab" since tabs; "Delete
  selected task" is not a command by name (destructive, a typo away in a fuzzy list); no
  `views` (removed, revamp item 11). [Plan](go-to-and-commands.md).
- [x] ~~**M5.2 Views and the filter query**~~: removed before it was built (revamp item 11).
- [x] **M5.3 Search the vault (⇧⌘F)**, titles, bodies, commands · GO · `atelier-search`. *Built:*
  as decisions.md §6 says under "As built": a phrase, letters in any case, not fuzzy; unfinished
  tasks first; titles and task files only, since the command log went (revamp items 3 and 11).
  What a terminal shows is found in its pane, with ⌘F (`atelier-find`).
- [ ] **M5.4 Column menu** · GO · `atelier-board-column-menu` · *Part built:* the menu, Rename,
  Edit board.yml… (for When a task lands here) and Delete column. Sort by and Hide left out
  (David, 6 December 2026); Collapse waits on a drawing: [plan](column-menu.md).
- [ ] **M5.5 Settings: shortcuts and theme** (*shortcuts built*, M5.5a; dark only, no light theme for now, so the Theme tab waits for what is left in it, [plan](settings-theme.md)), opened with ⌘, · GO · `atelier-settings-shortcuts`, `atelier-settings-theme` · the shortcuts mockup shows 21 of the defaults (redrawn in revamp item 12d), and the page lists all of §6's; rebinding edits the M1.4 keymap
- [x] **M5.6 Away from the window**, notification and Dock badge · designed (`atelier-notifications`) · needs an app bundle: the development one (`cargo xtask bundle`, [plan](dev-bundle.md)), once it
  is checked to get banners; else M6.1's signing: `docs/plans/notifications.md`
- [ ] **M5.7 New board, empty states, General** · DESIGN FIRST (§18) · *New board, the empty board and vault, no agents connected, and no agent found built* (⇧⌘B, the `+` menu) · board settings are `board.yml` (Edit board.yml…), the full log went with the work log, and the light theme is not for now (David, 6 December 2026)
- [x] **M5.8 The diff** · built, with the calm board and the new sign-off · drawn (`atelier-diff-all`, `-file`, `-split`, `-palette`, with `atelier-board-calm` and the new `atelier-sign-off`): [plan](calm-board-sign-off-diff.md), its calls first · §9, §12 Code · out of M5.7 (David,
  4 December 2026): it makes the sign-off trustworthy, so it does not wait on light theme. A view
  of its own, read only, side by side against where the task's branch left the default branch,
  every file or one; a tab in a space (live as an agent works) and a place from sign-off (⌘[ back).
  In order:
  1. **Untracked files in the changes** (a bug, test first): `core::changes::read` counts
     `git diff --numstat <base>`, which leaves out files never `git add`ed, so a new file an agent
     wrote is missing from the card's and sign-off's `+/−` while `uncommitted` still says so. Read
     them too (`git ls-files --others --exclude-standard`), each counted as wholly added.
  2. **The diff, parsed and paired** in `core`, pure: unified diff text (`git diff -U3 <base>`)
     to files and hunks, then side-by-side rows (context on both sides; a run of removals beside
     the additions after it, the shorter side padded); the change inside a line by our own small
     diff over words; binary, renamed and deleted files said, not drawn.
  3. **Draw `atelier-diff`** (§18 item 5): both scopes, the file list, a window too narrow for two
     sides, a long line, a large or generated file folded, the tones of added and removed lines.
  4. **The view**: only visible rows laid out (a 5,000-line diff opens at once), both sides in one
     row so they scroll as one, read off the UI thread, followed from M4.4's file events, never
     polled; keys between files and hunks.
  5. **Its ways in**: a tab in a space (the `+` menu, go to), and from sign-off `open diff` (every
     file), a file's row (that file) and a key (not ⌘D, split right).

## Phase 6: Ship

- [ ] **M6.1 Signing, notarization, DMG, Homebrew cask** · PLAN FIRST · §14
- [ ] **M6.2 Auto-update** · PLAN FIRST (open in §14)
- [ ] **M6.3 Domain, landing page, brand assets** · §2 Open

---

## Later: multiplayer

Not before the solo product is lived in. Drawn and planned already, for when it comes:

- **The frontmatter merge driver** (was M4.3): field-level merge of task files, registered in the
  vault's `.gitattributes` and its own git config. [Plan](merge-driver.md), parked.
- **Settling a conflict** in a sheet, piece by piece, yours or theirs, who and when:
  [`atelier-sync-resolve`](../../mockups/atelier-sync-resolve.html)
  ([png](../../screenshots/atelier-sync-resolve.png)), four states: one field, a field and a spec
  passage, deleted against edited, the second of several files. Its "Later" leaves the conflict
  said in the status bar (`conflict in drag-cards.md · resolve`).

---

## Open questions that block a milestone

Settled 2 December 2026: `rustfmt` from day one (`decisions.md` §13); the budgets above; `atl
status` with the app closed is a no-op (§7); the agent writes the summary when it moves the task to
review (§9); quitting the app ends every agent, no daemon (§6 Space); MCP served by `atl mcp`
(§10); JetBrains Mono bundled (§16); the dogfood vault at `~/vault`; the GPUI pin (§13).

| Question | Blocks |
|---|---|
| ~~Distillation rules~~: settled by David (M3.8), decisions.md §8 | M3.8 |
