# Task folders and worktrees (M2.4): plan

- **Status:** built (M2.4).
- **Spec:** decisions.md §5; execution plan M2.4.

## Where

A task's folder is `<work>/<board>/<task-id>/`, where `<work>` is `ATELIER_WORK`, or `work/` in the
vault: `~/Atelier/work` for the default vault, as §5 says. It holds a `.gitignore` of `*`, so the
vault's git never sees it. A work folder inside some other git repository is refused, and the
status bar says so: on a case-insensitive disk `~/Atelier` is also a code repo called
`~/atelier`, and worktrees must never land inside one.

## What opening a task does

The first time a task opens, off the UI thread: its folder is made, and for each repo in its
`repos:` one worktree is added, named after the repo, on the branch `task/<task-id>`. Panes open
in the task folder (no repo, or several) or in the one worktree (one repo). Every pane gets
`TASK_ID`, `TASK_FILE`, `TASK_DIR` and `BOARD`.

## Safety

Atelier only adds to a clone: a worktree, and its branch. It never changes a clone's own
checkout, never deletes a branch, never forces; a worktree goes only once its done task's work
has landed (`light-task-folders.md`), and comes back on the next open. An existing worktree of
the task's branch is reused; an existing branch without one is checked out as it is. A new branch
starts at the clone's default branch as it is locally: no fetch (network sync is §12). Every git
call runs off the UI thread with `GIT_TERMINAL_PROMPT=0` and a timeout; a failure reaches the
status bar.

## A repo not on this Mac

The space opens anyway, in the task folder, and the status bar says `github.com/org/api is not on
this Mac` with two actions, blue: **link a folder** (the system's folder picker; the folder's
`origin` must be that repo) and **clone** (the picker chooses where; it clones off the UI thread,
then adds the worktree). The answer is remembered per machine in
`~/Library/Application Support/Atelier/repos.json`: remote URL to clone, outside the vault.
`git@github.com:org/api.git` and `https://github.com/org/api` are both `github.com/org/api`.

## Done when

Integration tests against throwaway repos for no repo, one and several: folders, worktrees,
branches, where panes open; a clone's own checkout, branch and files untouched; opening again
changes nothing.
