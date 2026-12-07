# Renaming and deleting a board: plan

- **Status:** building (David, 7 December 2026: "I need to be able to rename a board! Same UI
  component as renaming the task, click on the title bar, or right click with menu with items:
  rename, show in finder and delete").
- **Spec:** decisions.md §6 Board. The patterns: the task's title renamed where it is said
  (`task_title.rs`), the vault's right-click menu (`atelier-vault-remove-menu`), the task's
  delete (`atelier-task-delete`, "everything goes").

## The rules

- **A click on the board's name in the title bar renames it**, as a task's title is renamed: the
  name becomes a field, all of it selected; Return or clicking away keeps it, Escape leaves it.
- **Right-click the board's name, or its row in the sidebar**, for its menu, drawn as a vault's:
  **Rename…**, **Show in Finder**, a hairline, **Delete board…** (coral).
- **Renaming a board renames everything named by it:** its folder (`boards/<name>`), its tasks'
  copies (`work/<name>`, git told where they went, `git worktree repair`), the hooks you trust on
  it. Its tasks keep their ids, spaces and agents; open spaces' environment says the new name.
  The name is a new board's: lowercase letters, digits and single hyphens, not taken. A rename
  that cannot be done changes nothing and says why.
- **Deleting a board is everything goes, as for a task, asked first:** the dialog says how many
  tasks go and the agents it stops. Its folder goes to the Trash with its tasks' files and
  `board.yml`; then each task's state, folder and branch, as a deleted task's. A board without
  tasks goes without asking (it is in the Trash).

## How it is built

1. `core::ops::rename_board`: checks the name (as `check_board`), renames the folder; the
   changes it makes, as the vault model takes them (each file removed, each written), so the
   board moves on screen at once, its tasks with it, before the watcher says so.
2. `core::task_folder::move_board`: `work/<from>` to `work/<to>`, then `git worktree repair` in
   each copy. Git: off the UI thread.
3. `core::hook_trust::Trust::rename_board`: pure.
4. `core::delete::board_plan`: each task's `delete::Plan`, and the board's folder.
5. App: the breadcrumb's title renames a task in a space and the board on a board (one
   component, `crumb_title.rs`); the board menu on the crumb and the sidebar row; the board's
   delete dialog (`DeleteSheet`, its words for a board).
