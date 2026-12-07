# The task menu, deleting a task, and a selected task on the board (M2.7): plan

- **Status:** built (M2.7), as decisions.md §6 Board says under "As built (M2.7)". David took
  every recommendation below (12-04). Changed 6 December 2026 (David): everything goes, the task
  folder to the Trash with the task and its branch deleted; where this plan says its folder stays,
  decisions.md §6 Board now says otherwise.
- **Spec:** `mockups/atelier-task-menu.html`, `atelier-task-delete.html`,
  `atelier-task-delete-failed.html` (their PNGs in `screenshots/`), decisions.md §6 Board (the
  task menu, deleting a task), execution plan M2.7, §18 item 13.
- **New since M2.7 was written (David):** a task can be *selected* on the board, moved with the
  arrow keys, so ↵ opens it and ⌘⌫ deletes it without the pointer.

## 1. The selected task

One task per board is selected, or none. It is what the board's keys act on.

- **How it looks:** as the right-clicked row in `atelier-task-menu`: the sheet's grey (`#121318`)
  behind it, a 1 px `#2A2B32` ring, 4 px corners, reaching 8 px past the column on each side so
  the row's text does not move. Its hairline stays. The ring is drawn over the row (an overlay),
  not as a border, so selecting never shifts a pixel of layout.
- **Arrows:** ↑ and ↓ move within the column and stop at its ends. ← and → go to the column beside,
  to the row nearest the same height, skipping empty columns. The column's list scrolls to keep
  the selected row in view.
- **The first arrow, with nothing selected,** selects the task you last opened on this board
  (coming back from a space with ⌘[ shows where you were), else the row under the pointer, else
  the first row of the first column that has one.
- **What acts on it:**
  - ↵ opens it.
  - ⌘⌫ deletes it (section 3).
  - ⌥← / ⌥→ move it a column, and it stays selected, so ⌥→ ⌥→ moves it twice. With nothing
    selected they move the row under the pointer, as today.
  - Escape lets go of it.
- **Right-click selects the row** and opens its menu: the mockup's ringed row is the menu's task.
- **A click still opens the task** (question 1).
- **It follows the task, not the place.** Moved by an agent or `atl`, it stays selected in its new
  column. Gone (deleted, filtered out), the selection goes to the row after it in its column,
  else the one before, else none.
- It is kept per board while the app runs, never saved.

## 2. The menu (`atelier-task-menu`)

- **Opening:** a right-click on a row opens it at the pointer, kept inside the window. It is drawn
  with the `+` menu's tokens: 230 px wide, 4 px padding, `#121318`, hairline border, 6 px corners,
  the `0 16px 40px` shadow, 14 px items.
- **Items:**
  - **Open** `↵`.
  - **Move to** `▸`, whose submenu (200 px, 4 px to its right, its first item level with "Move
    to") lists the board's columns in order. The task's own column is grey and says `current`,
    and cannot be chosen.
  - A hairline.
  - **Delete task** `⌘⌫`.
- **How it is used:**
  - Hovering Move to opens the submenu, and the item keeps its hover grey while it is open.
  - Choosing a column writes the `status:` line through M2.2's path: one line of one file, as a
    drag does, and the column's hooks run (M3.7).
- **It closes** on a choice, Escape, or a click anywhere else.
- **Keys:** the menu has no arrow-key navigation of its own. Every item has its key on the board
  (question 6).

## 3. Deleting a task

**What goes and what stays** is pure, in `core` (`core::delete`), from the task and facts read
off the UI thread:

- **To the Trash:** the task file, its saved layout (`.atelier/spaces/<task>.json`) and its
  command log, those that exist. Finder's Put Back restores each.
- **Stays:** the task folder (`<vault>/work/<task>`), its worktrees and its branch. Only what
  exists is named, counted ("2 worktrees · their branches").
- **The command log** (`.atelier/log/<task>.jsonl`) goes to the Trash too (question 4), so Put
  Back brings the whole task back: the dialog's line reads `drag-cards.md · saved layout ·
  command log`, naming only what exists.

**Whether to confirm:**

- **No agent live in the task:** no dialog. The task goes to the Trash at once, and the status bar
  says what went and where its folder stays (question 2).
- **Live agents** (any agent of the task, working or waiting, in any tab): the dialog of
  `atelier-task-delete`.
  - **Title:** `Delete drag-cards?`.
  - **Body:** the agents named after a dot (lime if any works, else blue), then `are running in
    this task. Deleting stops them.`
  - **What goes and stays:** the two rows of the plan, between hairlines, the labels 14ch wide.
  - **Buttons:** Cancel `esc`, and **Stop agents and delete** `⌘⌫`.
  - **Drawn like the new task sheet:** 480 px, 200 px from the top, `20px 24px` padding, 8 px
    corners, its shadow, over the backdrop. It holds the window, as a sheet does.
  - **Naming agents:** agents report their harness, not their model, so they are named by
    harness until a model is reported: `Claude Code and pi`, `2 Claude Code agents`
    (question 5).

**The order of things, so a failed delete changes nothing:**

1. The task file goes to the Trash (off the UI thread, `NSFileManager trashItemAtURL`).
2. On success, the saved layout goes to the Trash.
3. The task's space is dropped, which ends its programs and so its agents.
4. The row leaves the board in the same frame, and the selection moves on.
5. The watcher's event for the file that went is then already accounted for.

**If the task file cannot go** (`atelier-task-delete-failed`), nothing else happens: the row and
agents stay, and the status bar's right says, after a coral dot, `couldn't move export-md.md to
the Trash · permission denied` (the reason in coral), with **retry** in blue, which tries again
with no dialog. If only the layout cannot go, the task is still deleted and the status bar says
that its layout stayed, and why.

**Fixing an existing hole along the way:** a task's space is never dropped from the workspace's
cache today. A task deleted any way (Finder, `atl`, an agent) leaves its shells and agents
running, unseen. From now on, a task that leaves the vault takes its space, and its programs,
with it.

**The Trash call** uses `objc2-foundation`, already a dependency since M1.9 (the Dock icon): only
its `NSFileManager`, `NSURL`, `NSString` and `NSError` features are added, with no new crate. It
lives in `app`; `core` keeps zero dependencies and decides everything else. Tests:

- **Fake Trash:** delete is given the trash call, and tests pass one that moves files into a temp
  folder, so a test run never litters your real Trash.
- **Real Trash:** one integration test calls the real one on a throwaway file, checks that
  `resultingItemURL` is in the Trash, then removes it from there.

## 4. Keys (the keymap, `Scope::Board`)

| | |
|---|---|
| Select the task above / below / left / right | ↑ / ↓ / ← / → |
| Open the selected task | ↵ |
| Delete the selected task | ⌘⌫ |
| Let go of the selection | esc |
| Move the selected task (else the one under the pointer) | ⌥← / ⌥→ (as now) |

The dialog has its own Form keys: `esc` cancels, and ⌘⌫ confirms (written on the button).

## 5. What is pure and tested

- **`core::delete`:**
  - the plan (what goes, what stays, how it is said) from a task and the facts on disk;
  - whether to confirm, from the task's agents;
  - naming the agents.
- **`board` (pure, `app`):**
  - stepping the selection (↑ ↓ ← →, ends, empty columns, nearest height);
  - where the selection goes when its task does;
  - the first arrow's choice.
- **The menu's rows** from the columns and the task's own column.
- **Window tests:**
  - arrows, ↵, ⌘⌫ and ⌥→ on the selection;
  - right-click selects and opens the menu at the pointer;
  - Move to writes one line;
  - a delete with no agents goes straight to the (fake) Trash and its row is gone within a frame;
  - a delete with an agent asks first, and Cancel leaves everything;
  - a failing Trash leaves the row and says so, and retry deletes;
  - a deleted task's space is dropped and its program ends;
  - the worktree is untouched (a throwaway vault and repo).
- **Screenshots:** compared to the three PNGs by David.

## 6. Build order (each a commit, each building)

1. `core::delete` and its tests, and the space of a task that leaves the vault dropped (the
   existing hole).
2. The Trash call and deleting without agents, with the status bar's said and failed states and
   retry.
3. The selected task: drawing, arrows, ↵, ⌘⌫, esc, ⌥← / ⌥→, scrolling into view.
4. The menu, with Move to.
5. The dialog for live agents.
6. decisions.md §6 Board and the keymap table as built; §18 item 13 marked drawn and built.

## Questions for David (each with my recommendation; all taken)

1. **Click:** a click keeps opening the task, as now, and arrows or a right-click select.
   *Recommend:* keep it. Making click select and double-click open would slow the most common
   act on the board.
2. **Deleting with no agents:** no dialog; the status bar says `export-md.md is in the Trash ·
   its folder stays at ~/atelier-vault/work/export-md`. That success line is not drawn.
   *Recommend:* the failure's place and size, grey, no dot, gone with the next thing said.
3. **The dialog's solid blue button** is `form::solid_button`, "the screen's main action", as on
   the new task sheet and first run. But CLAUDE.md and §16 still say "the one solid fill is the
   blue Sign off button". *Recommend:* reword both to "one solid blue button per screen, its main
   action", in the docs commit.
4. **The command log** (`.atelier/log/<task>.jsonl`): your mockup sends the file and the layout
   to the Trash. *Recommend:* the log goes too, with the line reading `drag-cards.md · saved
   layout · command log`, so Put Back brings the whole task back and nothing is left orphaned.
5. **Naming agents by model** (`Claude Opus 5.5`) needs the hooks to report the model, which
   they do not yet. *Recommend:* name by harness now, and check on the real agents whether their
   hooks carry the model, as a separate small change.
6. **Keys in the menu:** none beyond Escape, since every item has its board key. *Recommend:*
   as is. Arrow keys in the menu can come if you miss them.
7. **`#C4C5CC`** (the dialog's sentence, and the tabs mockup's rules) is not a token, and §16
   has two tones of text. *Recommend:* use the secondary tone `#8B8D98` there and keep two
   tones; else name it in the theme as a third.
