# The simplify revamp

- **Status:** in progress, one checklist item per commit, each stopped for David's review.
  Items 1 to 10 built (5 December 2026).
- **Source:** David's handover of 5 December 2026, kept below as given (em dashes made colons).
  Its screens are the reference for spacing, type and colour; their HTML is not ported.
- **Mockups:** the handover's HTML was drawn over an older copy of some of `mockups/` (its vault
  switcher and agents page predate M4.5 and the agent accounts). So `mockups/` is not replaced
  wholesale: each item brings in its own screens, merged by hand, and removes the ones it retires.
- **Calls to make with David:** before item 5, where the "since you looked" baseline is stored;
  before item 6, the `board.yml` hook schema.

## Progress

1. [x] Task template: `## Spec`, `## Implementation`, `## Open questions`.
2. [x] The file's path and the instruction when an agent starts (the instruction since removed); `atl task path`, `atl task section`.
   - [x] 2a. `atl task path [<task>]`, `atl task section <name> [<task>]`.
   - [x] 2b. Starting an agent from the new task sheet, with the path and the instruction.
3. [x] The sign-off view, Send back, the work log and the command log removed.
   - [x] 3a. The sign-off screen, Send back, the review link, `to review`, the sign-off banners;
     the last column's hooks run on arrival; the diff reached from a space (⇧⌘G).
   - [x] 3b. The work log, decisions, the command log, `## Commands` and their tools; the agents'
     hooks' test counts and the command they ran in a folder; Claude's trust rules for the two
     retired tools still read as Atelier's, so disconnecting takes them out.
4. [x] A column's layout, opened when a task arrives (none by default since 6 December 2026).
5. [x] The diff pane as `atelier-review` draws it (5c's reading order since removed, below).
   - [x] 5a. The diff as a pane of the space (⇧⌘G), a section per file, saved with the layout.
   - [x] 5b. Since you looked, and viewed (a git snapshot per file, David: purely git, simple).
   - [x] 5c. Auto-fold, and the reading order from `## Implementation` (the order removed, 6 December 2026).
   - [x] 5d. Selecting lines, and the ⌘L composer typing into the agent's pane.
   The checks line comes with item 7, which keeps the results it shows.
6. [x] Moving to the next status, its confirmation, failures (per-hook trust, David).
7. [x] Check results in app state, on cards and in the diff pane; a review card's summary (removed, 6 December 2026).
8. [x] `done` replaces `signed`; `failed` added.
9. [x] The task file's preview (⌘E in it), ⇧⌘E for the task file, the `+` gone. Kept as built (David): the boxed strip, a plain header for one tab, ⌘O for a file, no split button. Dropped for now: the commands palette's "new pane" and "arrange" groups.
10. [x] Multiple vaults as drawn: the menu, Open a folder and Clone a vault, Go to's other vaults, first run's words. Kept: ⌃⌘1–9 (⌃1–9 picks a tab), the switcher's dot.
11. [x] Views removed: never built, so the spec, plans and two mockups.
12. [x] Settings › Boards, and the shortcut changes; no esc printed. Left out: Template (one template) and Hide whitespace-only changes (the diff cannot); Compare against and Fold are switches.

## After the revamp: what the agent audit took back (David, 6 December 2026)

Atelier is a terminal and a board that shows what harnesses report; a workflow is hooks and your
own agent instructions, never Atelier's (decisions.md §3, §11). The audit undid what pushed one:

- **Item 1:** the template is the vault's `template.md` when it has one (`core::template`), the
  default kept with its agent's summary section; `{title}` and `{spec}` filled in.
- **Item 2:** the prompt Atelier typed into an agent, the sheet's agent picker and ⌥⌘T: removed.
- **Item 4:** no column is laid out unless `board.yml` says so (none by default).
- **Item 5c:** the reading order from `## Implementation` (`1 of 3`): removed; the diff lists files
  by path. Auto-fold stays.
- **Item 7:** a review card's summary sentence: removed. Checks on cards and in the diff stay.
- **Notifications:** no `Ready for review`; a turn over is one banner in any column.
- **Agents' resume** is the command their own hook says (`--resume`), not Atelier's knowledge.
- **The MCP server's instructions** say what its tools do, never how to work.

## How each item lands

What each item changes in the code, what it removes, and what it waits on. Mockups come in with
the item that builds them; each item amends `decisions.md` in its own commit.

1. **Template** (built). `Task::template`; the task file draws a lone comment quiet.
2. **Agents get the file** (built). 2a: `Action::TaskPath`, `Action::TaskSection`,
   `Task::section_named`, resolved to the pane's task like `task show`. 2b:
   the prompt Atelier typed into an agent, the sheet's "start an agent" and ⌥⌘T, all removed
   (David, 6 December 2026): Atelier never starts or instructs an agent; hooks and your own
   agent instructions do.
3. **Removals.** `app/sign_off.rs`, `core/signoff.rs`, `distil.rs`, `command_log.rs`,
   `redact.rs`; `Location::SignOff` (`Location::Changes` stays, reached from a space by ⇧⌘G,
   until the diff becomes a pane in 5); the last column's hooks run on arrival, as any column's;
   MCP `append_log` and `add_decision`, `atl task edit --log/--decision`;
   `Section::WorkLog/Commands`; search's `log` results and `cmd :n` lines; sign-off-stopped
   banners; the status bar's `to review` (David: drop it). Kept: `runs.rs`, which says
   `testing 16s` on a card from the shell, not from the log (David: keep it). Mockups retired:
   `atelier-sign-off`, `-sign-off-failed`, `-diff-*`, `-board-calm`.
4. **A column's layout.** A space's layout is already saved per task (`core::space_file`); a
   column gets one too, saved from a space ("Layout for tasks here" in the column's `···`), and a
   task arriving in that column opens with it unless its space is already open. Where a column's
   layout is stored (`board.yml`, shared, or `.atelier/`, this Mac's) is a call to make then.
   Needs the diff and task-file panes of 5 and 9 to be worth it, so it may move after them.
5. **The diff pane.** `core::diff` and the fold logic carry over; `changes_view.rs` becomes a
   pane. New: the "since you looked" baseline (call before building), viewed files, auto-fold
   rules (tests, lockfiles, generated: in core, pure), reading order parsed from
   `## Implementation`'s "Read in this order", the checks line (from 7), line selection and the
   ⌘L composer typing `file:lines` and your note into the agent's pane.
6. **Moving is the sign-off.** ⌘↵ and ⌥← / ⌥→ move a task; the hooks that run move from
   sign-off to the move itself (`core::hooks::run_for_status`, stop at the first failure, the
   rest `not run`); the confirmation lists them (`atelier-move-confirm`), with its "don't ask
   again"; a failure keeps the task where it was and opens the output as a tab in the agent's
   pane group, with `retry` and `move anyway` (`atelier-check-failed`). The `board.yml` hook
   schema is a call before building.
7. **Check results** in `.atelier/` (this Mac's, never the task file), one line per hook:
   `✓ cargo test · 41 passed`, coral on failure; on review cards and the diff pane.
8. **States.** `done` (the last column) replaces signed off; `check failed`, coral, from 7.
9. **Panes.** Tabs exist (`core::space::Tabs`); every group gets them with the agent's dot on
   its tab. The editor pane grows from `reader.rs`; the task file gets edit and preview, which
   needs a small markdown renderer of our own (headings, paragraphs, lists, code): the largest
   new piece. Commands group pane actions (Terminal ⌘T, Diff ⇧⌘G, Editor ⌘E, Task file ⇧⌘E).
10. **Vaults.** Built in M4.5 to our own drawings; this brings them in line with
    `atelier-vault-menu` (⌃1–9, the Go to group, Open and Clone).
11. **Views.** Never built (M5.2): the plan, mockups and Go to's group go.
12. **Settings › Boards** and the shortcut changes; "esc" labels become a × or Cancel.

## The handover

(Atelier: simplifying the flow)

Handover for the agent implementing this. The screens in `html/` (and `screenshots/`) are the reference; this file explains what changed and why.

## The principle

Atelier gives people building blocks, not a process. The old sign-off view built one way of reviewing into a dedicated screen: summary, decisions, work log, hooks list and a Sign off button. That process doesn't suit everyone, so it is gone. Review is now assembled from parts every user already has:

- **the task file** (`<task>.md`) holds the spec *and* the agent's implementation summary
- **a diff pane**, opened like any other pane
- **hooks on status changes**, shown as one-line checks
- **moving the task** (⌘↵ or drag) replaces the Sign off button

The app keeps to this list: multi vault, multi board, multi task, hooks on status, settings, shortcuts, terminal / diff / editor panes, splittable panes with tabs.

## What changed, and why

### 1. The task file holds the work record

The template is now three headings:

```markdown
---
id: pane-layout
status: review
branch: task/pane-layout
---

## Spec            ← written by the person
## Implementation  ← rewritten by the agent each time it stops
## Open questions  ← agent → person, optional
```

- When Atelier starts an agent for a task, it passes the task file's path and one instruction: *rewrite `## Implementation` when you stop* (setting: Boards › "Ask the agent to write ## Implementation", on by default). The agent's prompt in `atelier-space` is `claude "$(atl task path)"`.
- The agent **rewrites** the section rather than appending to it, so it always describes the current state. Git keeps the earlier versions.
- `## Implementation` ends with a "Read in this order" list of files. The diff pane uses that list to sort its files.
- **Why:** everything about a task lives in one file that's versioned, readable outside Atelier, and editable by any agent harness without the MCP. The sign-off view's summary, decisions and work log were a second copy of this information.
- **Removed:** the `## Decisions` section from the template (people can add it to their own template), the work log, and writing "summary and key commands" into the file on sign-off.

### 2. Review is a layout, not a screen: `atelier-review`

When a task lands in a column that has a layout set (Review, by default), the space opens:

- left: the task file in **preview** mode; the agent's pane below it
- right: the **diff pane**

Nothing else about review is special: it is a saved pane layout. A column's layout is set from its `···` menu ("Layout for tasks here", see `atelier-board-column-menu`). The setting Boards › "Open the column's layout when a task arrives" turns this off globally.

- **Why:** people who like the sign-off ritual still get it; people who don't never see it. The sign-off view's two-column summary/changes page is no longer needed.
- **Removed:** `atelier-sign-off`.

### 3. The diff pane: quieter by default

`atelier-review` shows the reference. Behaviour:

- **Compare against: since you looked** (default) / whole branch. "Since you looked" only shows hunks added since your last review of this task. Atelier stores the commit you last looked at, per task and per person. With agents working in rounds, this is the biggest reduction in noise.
- **Viewed** checkbox per file, GitHub-style. A viewed file with no change since stays folded and reads "no change since you looked".
- **Auto-fold:** tests, lockfiles and generated files are folded and labelled (`folded: tests`, `folded: generated`). Set in Boards › Fold.
- **Reading order:** files come in the order of the "Read in this order" list in `## Implementation`, numbered `1 of 3`; unlisted files come after.
- **Checks line** at the top (see 5).
- Diff tints are new colour tokens: `diff +` `#131C16`, `diff −` `#1E1517`. They are the only filled backgrounds in the system (`atelier-type-and-colour`).

### 4. "Send back" becomes talking to the agent: `atelier-review-comment`

Select lines in the diff and press **⌘L** ("Send selection to agent"). A composer opens under the selection. ↵ pastes your note into the agent's pane, prefixed with the file and line range (`src/space/layout.rs:44–45`).

- **Why:** there's no special review state to send a task back from. You keep talking to the agent in its own pane, with context. It works with any harness because Atelier only types into the terminal.
- Selected lines get a 2px blue rule on the left (blue = you can act).
- **Removed:** the Send back button and the ⇧⌘↵ shortcut.

### 5. Hooks are checks, and moving is the sign-off

- **Moving a task** to the next column is ⌘↵ from anywhere in the task (or drag, or ⌥← / ⌥→). On the review layout, the footer shows `move to done ⌘↵` on the right. That is the only call to action.
- **Confirmation modal** (`atelier-move-confirm`): lists the hooks from `board.yml` that will run, in order, with "Don't ask again". The same switch lives in Settings › Boards › "Confirm before hooks run" (on by default). This is the setting you asked for.
- **Checks line:** each hook's last result shows as one line, e.g. `✓ cargo test · 41 passed   ✓ cargo clippy`, on the review card and at the top of the diff pane. Passed checks are secondary grey; a failure is coral.
- **Failure** (`atelier-check-failed`): the move stops and the task stays where it was. The failing hook's output opens as a new **tab** in the agent's pane group, with `send to Claude Opus 5.5 ⌘L`. Later hooks are marked "not run". The footer says what happened and offers `retry ⌘↵` and `move anyway`.
- Hook results are **not** written into the task file. They change on every run and would add commits each time. They live in app state.
- The PR hook can reuse the summary: `gh pr create --body "$(atl task section Implementation)"`. That needs a small CLI addition: `atl task section <name>` prints one section of the current task's file.
- **Removed:** `atelier-sign-off-failed`, the "Sign off without hooks" and "Retry hooks" buttons (now `move anyway` and `retry`).

### 6. Task states: "signed off" becomes "done", plus "check failed"

`atelier-task-states`: idle, thinking, waiting on you, **check failed** (coral dot: a hook stopped a move), **done** (the last column; replaces "signed off"). The dot CSS class is `done` instead of `signed`. Cards read "done 2d ago".

### 7. Board cards in review show the summary

`atelier-board`: a card in Review shows the diff size and checks (`+184 −22 · ✓ 2 checks · 6m`) and the first sentence of `## Implementation`, clamped to two lines. The "review and sign off ↵" link is gone.

### 8. Panes: tabs, splits, three pane types

`atelier-space`:

- Every pane group has **tabs** (`Claude Opus 5.5 | Claude Haiku 5.5`, `zsh | cargo watch`, `drag.rs | column.rs`). The active tab has a 1px underline. An agent's status dot shows on its tab, so a waiting agent in a background tab is still visible.
- Pane types: **terminal**, **diff**, **editor** (plain text with line numbers; nothing more), and the **task file** (edit / preview).
- Commands palette (`atelier-commands`) groups pane actions under "new pane" (Terminal ⌘T, Diff ⇧⌘G, Editor ⌘E, Task file ⇧⌘E) and "arrange" (split right/down, move to a new tab, close).

### 9. Multiple vaults

A vault is a folder of boards (one git repo). The vault switcher sits at the top of the sidebar (`work ▾`). The menu (`atelier-vault-menu`) lists vaults with their agent dots and ⌃1–9 shortcuts, plus Open a folder…, Clone a vault…, Show in Finder. Go to (⌘P) adds an "other vaults" group. First run explains the idea.

### 10. Views removed

The `all ▾` views dropdown in the board header, the views menu and the New view screen are gone, along with the "views" group in Go to.

- **Why:** they're not on the core list. "Needs me" is already the footer link "4 waiting on you", and filtering can come back later if people ask for it.
- **Removed:** `atelier-board-views-menu` (now `atelier-vault-menu`) and `atelier-new-view`.

### 11. Search covers task files only

`atelier-search`: results come from titles and task-file sections (`spec :3`, `impl :3`). Command-log matches are gone because there's no work log any more.

### 12. Settings

- **New: Settings › Boards** (`atelier-settings-boards`): confirm before hooks run; open the column's layout on arrival; task template; ask the agent to write `## Implementation`; diff default comparison, auto-fold and whitespace.
- **Shortcuts** (`atelier-settings-shortcuts`): removed Sign off and Send back. Added Move to next status ⌘↵, Send selection to agent ⌘L, New terminal ⌘T, Diff ⇧⌘G, Editor ⌘E, Next tab ⌃⇥, Switch vault ⌃1–9.
- Agents, Theme: unchanged.

### 13. No "esc" labels

Escape still closes things, but the UI never prints "esc". Dialogs and palettes (Go to, Commands, Search, New task) get a × close icon in their top-right corner. Confirmations of a status change (the move modal) get a **Cancel** button. Inline flows (the note composer in the diff, recording a shortcut) get a quiet **cancel** text button.

- **Why:** a key name is a hint for people who already know it. A visible control works for everyone and reads calmer.

## Screen map

| Screen | Status |
|---|---|
| atelier-board | changed: review card, vault switcher, no views dropdown, "done" |
| atelier-space | changed: tabs, editor pane, task-file template |
| atelier-vault-menu | new (replaces atelier-board-views-menu) |
| atelier-board-column-menu | changed: "Layout for tasks here" |
| atelier-board-app-menu | shared changes only |
| atelier-review | new (replaces atelier-sign-off) |
| atelier-review-comment | new (replaces Send back) |
| atelier-move-confirm | new |
| atelier-check-failed | new (replaces atelier-sign-off-failed) |
| atelier-go-to | changed: vaults instead of views |
| atelier-commands | changed: pane types |
| atelier-search | changed: task files only |
| atelier-new-task | changed: says where the spec goes, and what the agent writes |
| atelier-first-run | changed: vault copy |
| atelier-settings-boards | new |
| atelier-settings-shortcuts | changed |
| atelier-settings-agents, atelier-settings-theme, atelier-sync-states | unchanged |
| atelier-task-states | changed: five states |
| atelier-type-and-colour | changed: diff tints |
| atelier-sign-off, atelier-sign-off-failed, atelier-new-view | removed |

## Implementation checklist

1. Task template: `## Spec`, `## Implementation`, `## Open questions`; drop `## Decisions`.
2. Pass the task file path and the "rewrite ## Implementation when you stop" instruction when starting an agent; add `atl task path` and `atl task section <name>`.
3. Delete the sign-off view, Send back, the work log and the command log.
4. Per-column layout ("Layout for tasks here") and auto-open on arrival.
5. Diff pane: since-you-looked baseline per task and person, viewed state, auto-fold rules, reading order parsed from `## Implementation`, checks line, line selection → ⌘L composer that types into the agent pane.
6. Move to next status (⌘↵), the confirmation modal and its setting, stop-on-failure, failure output as a tab, retry / move anyway.
7. Check results kept in app state (not in the file); shown on cards and in the diff pane.
8. Task states: `done` replaces `signed`; add `failed`.
9. Tabs in every pane group; editor pane; new pane commands and shortcuts.
10. Multiple vaults: sidebar switcher, ⌃1–9, Go to group, Open / Clone.
11. Remove views (header dropdown, menu, New view, Go to group).
12. Settings › Boards page; shortcut changes.
