# Reopening the last location, and ⇧⌘N: plan

- **Status:** blocked. Needs boards and task spaces in the app: a window has no board to reopen
  until M2.1, and no task's space until M2.3. The rest of M1.5 is built: spaces save and restore
  (`core::space_file`, `SpaceView::reopen`), and window locations round-trip
  (`core::windows`).
- **Spec:** decisions.md §6 Space, restore on relaunch; execution plan M1.5.

## What is left

1. **Save where each window is.** `core::windows::{to_json, from_json}` exist with their tests;
   add `load`/`save` on `.atelier/windows.json` through `core::state` (`prepare`, `StateFileError`; atomic write,
   a damaged or newer file left alone and said). Save when a window's location changes and on
   quit, front window first.
2. **Reopen on launch.** One window per saved location: a board opens its board; a space opens
   its task's space with `Store { vault, task: Some(id) }`, `space_file::load_to_reopen` run on the background executor first. A location that is gone (a deleted
   board or task) opens the first board instead, never an error window. No saved file: the first
   board.
3. **⇧⌘N** opens a new window on the current board. Each window keeps its own location. The
   keymap gets `NewWindow` then (it is in the shortcut plan, §6).
4. **Retire the untitled space.** Until M2.3 the app's one space is saved as
   `.atelier/spaces/_untitled.json` (`Store { task: None }`). Once spaces belong to tasks, drop
   `task: None` and that file name; nothing migrates, since it is per-machine state.
5. **Pane folders on a task.** A restored pane whose folder is gone falls back to the task folder
   (§4) instead of where the app was started.
