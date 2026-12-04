# Lifecycle hooks (M3.7): plan

- **Status:** building (GO).
- **Spec:** decisions.md §11 (hooks per board in `board.yml`, app defaults, once per repo), §9
  (sign-off runs the `done` hooks and stops at the first failure), execution plan M3.7.

## What it gives

A board says what runs when a task lands in one of its columns:

```yaml
# boards/<board>/board.yml
columns: [todo, in-progress, review, done]
hooks:
  on_status:
    in-progress: ["git fetch", "cargo build"]
    done: ["cargo test", "gh pr create --fill"]
```

- **When:** a task entering a column runs that column's hooks, whoever moved it (you on the board,
  `atl`, an agent over MCP, an edit by hand): the app sees the status change and runs them. The
  last column's hooks are sign-off's (§9, M3.8): they run there, before the move, and are never
  run by a move alone.
- **Where:** once per repo of the task, in its worktree, hook by hook: every repo's `cargo test`
  before any repo's `gh pr create`. A task with no repo runs them in its task folder. Where the task
  works is made first if it is not yet, as opening its space makes it (its folder, a worktree per
  repo this Mac has a clone of): a task never opened still has its hooks run.
- **How:** each in your login shell (`$SHELL -l -c`), so it has your PATH, with the task's
  environment (`TASK_ID`, `TASK_FILE`, `TASK_DIR`, `BOARD`, `ATELIER_VAULT`) and `REPO`. In order;
  **the first failure stops the rest**, said `not run`. A hook is a command that finishes: one
  that runs longer than 10 minutes is stopped, its whole process group, and fails. A server belongs
  in a pane (MCP `open_pane`, `run`), not a hook.
- **What is kept:** each hook's outcome (`ok`, `failed · exit 101`, `timed out`, or why it could
  not start), its time, and the last 40 lines of its output (at most 16 KiB). Never all of it.
- **Said:** a failure in the status bar, in coral, with the task, the column and the hook
  (`fix-auth · in-progress: cargo build failed · exit 101`). Hooks that pass say nothing.
- **App defaults:** `~/Library/Application Support/Atelier/hooks.yml`, the same `hooks:` block as
  a board's, by hand: a board that says nothing for a column uses it. Not `settings.json`, which
  Atelier writes. A board that lists `[]` for a column runs nothing there.
- **The runner** is core's, pure where it decides (the steps, what stops, the tail) and tested with
  fake hooks: one that passes, one that fails, one that hangs, several repos.

## Not in M3.7

- Hooks on opening or closing a task (§11 names them): when a use for them comes.
- Showing a run of hooks as it goes: the sign-off screen does, for `done` (M3.8).
