# Keeping task folders light: plan

- **Status:** built (`core::lighten`, the pass in `Workspace::lighten_copies`), David to confirm.
  The status bar line is its only surface; a row in Settings › General (when it last ran, what it
  freed) waits for that page to be drawn (§18 item 8).
- **Spec:** the task `keep-task-folders-light`; decisions.md §5, §6 (deleting a task), §11, §12.

## The problem

Every task gets a copy of each of its repos (§5), and nothing takes one away but deleting its
task. A copy's source is small (about 20 MB for this repo); what it builds is not (4 to 10 GB of
`target/` each). Fifteen copies held 58 GB on David's Mac. A board hook (`cargo clean` on done)
helps one board, one language, and only tasks moved in the app.

## The rule

**Once a day, the copy of a done task whose work is on its repo's default branch goes; its branch
stays, and opening the task makes the copy again.**

One sentence a user remembers, and nothing to set up: no hook, any repo, any language.

- **Done**: the task is in its board's last column (§9), on the board whose folder holds the copy.
  A copy left on another board (its file moved by hand) follows its task when it opens (§5), and
  is not looked at here. A copy whose task is not in the vault is left alone: with `ATELIER_WORK`
  shared by two vaults it may be the other vault's, and deleting a task already takes everything.
- **Its work is on the default branch** ("landed"), as this Mac's clone knows it, for each way a
  team merges (below). Atelier fetches nothing: a PR merged on GitHub counts once the clone has
  fetched it (a pull, a new task, your own `git fetch`).
- **The copy goes whole** (`git worktree remove`): its build output, its dependencies, whatever git
  ignores, and its source. Not its branch, not its commits, not the stash.
- **Reopening is as the first open**: `task_folder::make` adds the copy back on `task/<id>` (§5
  already reuses a branch with no copy), so its first shell pane runs `atl setup` again (`.env`
  linked again, dependencies installed again, as `repos.yml` says), and an agent resumes in the
  same folder, which is what harnesses key sessions by.

### Why the whole copy, not `git clean -X`

Both lose the same thing, what git ignores: `git clean -X` takes the build output and also a
linked `.env`, `node_modules`, `.claude/settings.local.json`. Keeping the 20 MB of source keeps
nothing that matters, and a copy kept without its ignored files is worse than none: reopened, it
runs no setup (it was not made), so it lacks its `.env` and dependencies until someone notices. A
copy made again is whole. Choosing which ignored files are "build output" needs to know each
language: no.

### Why no steps by age

A first step (build output at once, the copy after N weeks) is two rules to learn and a setting to
tune. The copy goes in one step; what it costs is one cold build if a done task is reopened, which
the `cargo clean` hook already cost.

## When a copy has landed

For each base (the default branch, local and `origin/`'s, by `origin/HEAD`, else `main` or
`master`; never `HEAD`, which in a copy is the task's own branch), the first that holds:

1. **A merge or a fast-forward**: the branch is an ancestor of the base
   (`git merge-base --is-ancestor`). A branch with no commits of its own has landed too: there is
   nothing of it to lose.
2. **A rebase** (GitHub's "rebase and merge", `git rebase` then a fast-forward): each of the
   branch's commits has its equal on the base (`git cherry`: every line `-`).
3. **A squash** (GitHub's default "squash and merge"): the branch's whole change, from where it
   left the base, is one commit on the base: its patch id (`git patch-id --stable`) is among those
   of the base's commits since, read only for the files the branch changed, the latest 1,000.

A squash merged after the base changed the lines around it has another patch id and is not seen:
the copy stays. Every miss keeps a copy; none removes one wrongly.

## Never touched

- A copy not on its task's branch, or with work not committed (anything `git status` shows,
  untracked files too). `git worktree remove`, without `--force`, checks it again and refuses.
- A task whose space is open or starting, whose move's hooks are running, waiting or stopped, or
  whose folder is following it to another board: the app's busy set, read again as the pass comes
  to each task, with whether it is still done.
- A copy being taken away is claimed first (`lighten::claim`, on the UI thread, before the work
  goes off it): making a task's folder (`task_folder::make`, a space opening or hooks) and moving
  it (`move_task`) wait for the claim to end, then make the copy again. So a space opening in the
  middle of a pass gets a whole copy, never one half gone.

What is lost: files git ignores in the copy that were not linked or copied by `repos.yml`. Those
are build output almost always. A file you keep only there (notes you ignored) goes with it.
Submodules: `git worktree remove` refuses a copy with them, and it is said.

## When

At launch, a minute after the workspace is made (`lighten::FIRST_AFTER`: the space you had open
has started, so it is busy, and launch's own work has settled), then every 24 hours
(`lighten::EVERY`). CLAUDE.md's "never poll" is about reading the disk to find out what changed;
this is housekeeping on a clock: nothing it waits on raises an event Atelier can hear (a PR merged
elsewhere), a copy going hours later costs nothing, and the pass is bounded (a few git calls per
done task's copy, once a day). Only vaults with a workspace (shown this launch) run it.

## Seen

When a pass frees something, the status bar says it in grey, as a delete is said:
`freed 47 GB from 9 merged tasks' copies` (`a merged task's copy` for one). A copy that should
have gone and could not is said after it in coral (`drag-cards's copy stayed: <git's words>`).
Nothing is said when nothing went. When it last ran waits for Settings › General.

## Not built in

- **A shared build folder** (`CARGO_TARGET_DIR` per repo, sccache): it cuts disk and the cold
  build, but it is per language, and a shared `target/` serialises parallel agents on cargo's
  lock. It is the repo's to choose, in `repos.yml`'s `setup:` or the repo's own config.
- **Copies of tasks gone** from the vault, and folders with no copy: left (see Done).
- **Deleting merged branches**: the branch is the copy's way back, and a task deleted takes it.

## Done when

On real repos (`crates/core/tests/lighten.rs`): a merge, a fast-forward, a rebase and a squash are
landed; an unmerged branch is not; a repo with no default branch never is; a dirty copy, or one off
its branch, stays even landed; lightening removes the copy and its ignored build output, keeps the
branch and the clone, says what it freed, and the next `make` adds it back; a claim makes `make`
wait. In the app: a busy task's copy is never taken.
