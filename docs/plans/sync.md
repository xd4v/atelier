# Pull, push, sync states (M4.2): plan

- **Status:** built (M4.2), as decisions.md §12 says under "As built". The calls below are mine,
  for David to change.
- **Spec:** decisions.md §12 (background pull/push on an interval and on window focus, never by
  hand; the status bar speaks only when something is off), `mockups/atelier-sync-states.html`,
  execution plan M4.2.

## When

- **At launch, on window focus, every `SYNC_INTERVAL` (5 min), and after each auto-commit.** A
  remote cannot be watched, so the interval is the one timer; focus and commits bring a sync
  forward. A sync asked for while one runs runs once after it. Focus syncs at most once per
  `SYNC_FOCUS_GAP` (30 s), so switching apps does not hammer the remote.
- **One git job at a time per vault:** a sync and an auto-commit never overlap. Before pulling,
  what waits to be committed is committed, so a merge never meets an uncommitted card.
- **Nothing when the vault has no remote:** no state, no note, no timer firing git.
- "Sync now" waits for the command palette (M5.1): no control before what it does.

## How

1. `git fetch origin` (the current branch's upstream, else `origin/<branch>`).
2. Behind: `git merge --ff-only`, else `git merge --no-edit` with the subject
   `sync: merged N changes from origin`. **Merge, not rebase:** one step, so the working tree
   changes once, not once per replayed commit, and the M4.3 merge driver applies to it.
3. Ahead: `git push`; the first push sets the upstream (`-u origin <branch>`). A push refused
   because the remote moved fetches and merges again at once, then pushes; past two tries it waits
   for the next sync.
4. Never prompts: `GIT_TERMINAL_PROMPT=0` and `ssh -o BatchMode=yes`, as every git call already.
   Credentials from the keychain helper or an SSH agent work; anything that would ask fails.

"Changes" are commits, as the mockup counts them: `pushing 2 changes…`, `pulled 2 changes`.

## The states (the status bar, right; mockup's words)

| State | Said | When |
|---|---|---|
| in sync | nothing | the last sync left nothing to push or pull |
| syncing | `pushing 2 changes…` / `pulling…` | only once a sync has run 1 s |
| offline | `3 changes not pushed · offline` | the remote cannot be reached (git's words name the network: no such host, unreachable, timed out); nothing when there is nothing waiting |
| pulled | `pulled 2 changes · 1 task assigned to you` | a pull brought commits; fades after 10 s; the link goes to that task |
| conflict | `conflict in drag-cards.md` | the merge stopped on a file (below) |
| failed | `sync failed: <git's first line>`, coral | anything else: refused credentials, no such repo, a hook |

- **Assigned to you:** a task whose `assignee:` the pull changed to you. You are the vault's
  `git config user.name`, or its email's name before the `@`, compared without case.
- **A clash (M4.3, as built):** the merge is done again keeping your side of the clashing lines
  (`git merge -X ours`), everything else taken; a file deleted on one side as the other changed it
  is kept, changed. Said in grey, with who, until you have seen it; theirs stays in history.
  Only what git cannot merge at all is aborted (`conflict in <file>`), the vault as it was.

## Tests

- Pure, in `core::sync`: what git's output says (ahead and behind counts, the network failures
  from the others), the state shown from what the last sync did, the syncing delay, who you are and
  which pulled tasks are assigned to you.
- Integration, `core/tests/sync.rs`, against a local bare remote and two clones: in sync, push,
  pull (fast-forward and merge), assigned to you, offline (an unreachable remote), conflict (both
  clones change the same line: aborted, the vault as it was), failed (a hook refusing the push).
- The app's timer and focus wiring: a gpui test with a real bare remote.
