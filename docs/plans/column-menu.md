# The column menu (M5.4): plan

- **Status:** part built. The menu, **Rename…**, **Edit board.yml…** (in place of When a task lands
  here) and **Delete column** are built (decisions.md §6 Board, "As built (M5.4)"). **Sort by**,
  **Collapse** and **Hide** wait on David's calls below, and Collapse and Hide on a drawing (§18):
  until then the menu does not show them, as the board draws no control that does nothing.
- Drawn: `mockups/atelier-board-column-menu.html` (the menu, 240 wide, on the column's `···`).

## Built: what follows patterns already decided

- **The menu** opens on the column's `···`, drawn like the task menu, under its button.
- **Rename…** edits the name in place in the column's header, as ⌘R does for a tab and Rename…
  for a vault: Return or clicking away keeps it, Escape leaves it. A column's name is where it is
  written, so renaming rewrites each place, surgically: its entry in `board.yml`'s `columns:`, its
  key under `hooks.on_status`, and the `status:` line of every task in it (one line each; the
  vault's auto-commit makes them one commit). The task files go first, then `board.yml`: a task
  file that cannot be written stops the rename and the ones already written are put back, so a
  column is never half renamed. A name another column has, or one that is empty or not one line,
  is refused in place. Tasks shown in a column by default (a status no column has, or none) are
  the first column's and keep their status.
- **Delete column** removes an empty column: its entry in `columns:` and its hooks, which git
  keeps. A column with tasks cannot be deleted until they are moved (its item is dimmed, and says
  how many), so nothing needs a dialog; nor the last column (where a task is done and signed off,
  §9), nor a board's only column. The status bar says what went, hooks included.

## Waiting on a call

1. **Sort by (updated ▸).** Rows are newest change first today, the order that shows what is
   moving. Recommendation: **leave it out of the column menu** and make sort part of a view
   (M5.2: a view is a filter and an order, per board), so there is one place an order lives.
   Otherwise: which orders (updated, created, title), and whether it is shared (`board.yml`) or
   yours (`.atelier/`).
2. **Collapse.** Recommendation: yours, per machine (`.atelier/`), a collapsed column a narrow
   strip with its name, count and its tasks' dots, so a waiting task still shows. Needs a drawing.
3. **Hide.** Recommendation: fold into views (M5.2), where a view names its columns and the
   `all ▾` menu brings a hidden one back; a column hidden with no way back is a trap.
4. ~~**When a task lands here (2 hooks).**~~ Decided (David, 4 December 2026): no submenu. The item
   is **Edit board.yml…** with the column's hook count, the window showing the file in Atelier's
   own editor, as a space with one pane; hooks are the file's (decisions.md §11). Built.
