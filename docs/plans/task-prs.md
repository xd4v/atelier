# From a branch to its task, and the task's PRs (M4.6): plan

- **Status:** built, cut down (David, 4 December 2026): PRs are a sign-off hook, so oyez does not
  open, record or track them (decisions.md §5, §11 "The loop is oyez's; the rest is hooks"). Of
  this plan only "From a branch to its spec" was built: `task/<id>` names its task, and `oyez task
  show` alone shows the pane's or the branch's task. The rest below is kept as the record of what
  was weighed, not as work to do; its calls are answered by the cut.
- **Spec:** decisions.md §5 (branches, "one PR per repo", the `Task-Id:` trailer) and its Open
  items for this feature.

## What already holds

- Every task's worktrees are on `task/<id>`, one per repo, in its task folder (§5, M2.4); the id is
  the task file's name (§3), so a branch already names its spec.
- The space's status bar shows the branch and its state (M4.4).
- Sign-off runs the board's `done` hooks; the example board opens PRs with `gh pr create --fill`
  (§9, §11), which fills the PR from the commits and knows nothing of the task.

## What this adds

1. **From a branch to its spec.** `task/<id>` is read as the task `<id>` wherever a task is named:
   `oyez task show task/drag-cards`, `oyez task show` with no argument inside a worktree (its branch),
   ⌘P go to (typing or pasting a branch). Pure: a reference is `board/id`, an `id`, or a branch;
   `task/<id>` is tried as a branch when no board is called `task`, so `board/id` never breaks.
2. **A PR that carries its task.** Opened by `oyez pr` (call 1): `gh pr create` for each repo's
   worktree, titled with the task's title, its body the task's `## Spec`, a link to the task file
   where the vault lives on GitHub (`…/blob/<default>/boards/<board>/<id>.md`, when the vault has a
   GitHub remote), the other repos' PRs of the same task, and `Task-Id: <id>`. Through `gh`, the
   user's own login: no token of ours, no GitHub crate.
3. **The task knows its PRs.** Each PR's URL is written into the task file, surgically, one line per
   repo (`prs:`, call 2), when `oyez pr` opens it, or when `gh pr view task/<id>` finds one opened
   some other way (call 3). Synced with the vault, so a teammate's task shows the same PRs.
4. **Where they show** (to design, §18 item 15): the space's status bar beside the branch
   (`task/drag-cards · PR #123 open`), the sign-off screen, maybe the card's meta line. ⌘-click
   opens the PR in the browser (M2.6).

## Calls to make (David)

1. **Who opens the PR.** Recommended: `oyez pr`, used as the `done` hook in place of
   `gh pr create --fill`, so the PR always carries the spec; a board can still keep its own command.
2. **Where the link lives.** Recommended: in the task file (`prs:` in the frontmatter, a list of
   URLs), versioned and synced like the rest of the task; not in `.oyez/`, which is per machine.
3. **Finding PRs opened elsewhere, and their state** (open, merged, closed). Recommended: asked of
   `gh` when a space or sign-off opens and on window focus at most once in 30 s, like sync (M4.2);
   never on a timer while nothing is looked at. Offline or without `gh`, the links still show,
   without state, and the status bar says why once.
4. **The `Task-Id:` trailer on code commits** (§5, decided, not built). The branch already links
   code to its task; adding the trailer means a `commit-msg` hook in the user's repos, which writes
   their config. Recommended: put it in the PR body only (2 above), and amend §5 to say so.
5. **"The task is done when all are merged"** (§5): shown only (a merged PR says so), or does a
   merge move the task? Recommended shown only: a dot never moves a card (§7), and moving stays
   explicit.

## Milestone

- In `core`, pure and tested: a branch to an id; the PR body from a task; the `prs:` line edited
  surgically; `gh`'s JSON read into links and states.
- `oyez pr`, and `oyez task show` accepting branches; ⌘P accepting them.
- The `gh` calls off the UI thread, never prompting; a failure reaches the status bar.
- **Done when:** `oyez task show` in a worktree prints its task; `oyez pr` opens one PR per repo whose
  body has the spec and a working link to the task file, and the task file gains one line per PR;
  the PRs show where the design says, by screenshot.

