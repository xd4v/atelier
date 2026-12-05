---
name: quality-check
description: Run David's quality audit on the recent changes (the diff / latest work). Use when he says "quality check", "sanity check", "the usual quality check", "audit this", or asks whether the code is DRY / scalable / fast / maintainable / tested. Audits against what he optimizes for, FIXES the cheap high-value issues, and reports honestly.
---

# Quality check

David's bar: **software that sparks joy, not dread.** Maintainable, scalable, fast, tested, and a
pleasure to work in and extend. This skill audits the recent work against that bar, fixes what's
cheap to fix, and reports the rest honestly.

## The non-negotiables (read this first)

Atelier has **one chance at a good first impression.** It replaces the terminal people live in. If
a keystroke lags, a pane tears on resize, or the board stalls on a big vault, they'll call it
"slow and bad" and go back to their tabs. So:

- **Speed, robustness, and maintainability are not negotiable.** Do not pick the easy-but-slower or
  easy-but-fragile path on these to save effort. The app must work *great* for any user, including
  someone with forty boards, thousands of tasks and six agents streaming output on day one.
- **Be pragmatic only where it's genuinely safe** (defer a nice-to-have, ship "basic first" for a
  hard feature). Never be pragmatic *for its own sake* at the expense of speed/robustness/scale.
- When a "works fine today, slow at scale" shortcut tempts you (a full vault rescan where an
  incremental update would do, a re-render per PTY byte, an O(n) per-event path), build the version
  that scales. The cost of getting it right once is far less than the cost of a bad first
  impression.

## What David optimizes for (audit against each)

1. **Scalability**: does it hold up as boards, tasks, panes, agents and logs grow? Watch for
   O(n) or O(whole-vault) work on hot paths (per keystroke, per frame, per PTY chunk, per watcher
   event, per socket message), full reloads where incremental would do, unbounded growth
   (scrollback, channels, caches, subscriptions, the command log read back whole). Bound the
   unbounded; cap scans.
2. **Maintainability**: would future-you understand and change this safely? One concept lives in
   one place (DRY). Pure logic in `core`, GPUI wiring thin in `app`. Clear names, honest comments
   that say *why*. No dead code, no misleading references. Adding the next feature should be a
   localized change.
3. **Speed**: never block the UI thread. Disk, git, PTY reads and socket IO run on background
   executors and arrive as events. Heavy work is debounced, batched, cached, watcher-invalidated,
   **never polled**. Opening a task's space stays instant; terminal output coalesces into at most
   one repaint per frame.
4. **Quality**: correctness and craft. No silent failures (a swallowed `Result`, a `let _ =` on
   IO, an `unwrap()` on anything a user's disk or network can break). No sharp edges a real user
   would hit (an empty board, a task file edited by hand mid-session, a repo that isn't cloned,
   the pane whose shell just exited, a hook that hangs, the vault on a slow disk). Interactions
   feel deliberate and obvious. Self-evident, no manual needed.
5. **Testability**: the branchy *decisions* are pure functions with red/green unit tests (parse
   from `&str` vs load from disk; layout math without a window; OSC 133 parsing on byte slices;
   command distillation on a `Vec` of entries). The thin GPUI wiring on top is the acceptable
   untested layer, but if it keeps regressing, extract the decision and test it. Never claim
   coverage that isn't there.
6. **Sparks joy, not dread**: the sum of the above. Code you *want* to open. Honest, calm, crafted.

## How to run it

1. **Scope the change.** `git log --oneline` since the last check + `git diff` of the recent work.
   Read the new/changed modules. Focus on what *this* batch added, not the whole codebase.
2. **Audit each dimension above.** Look for the concrete smells listed below. Grep for duplication
   of a computation across files (a second parser for frontmatter, a re-derived "agents working"
   count, a re-implemented path join, a second walk of the vault). Trace the hot paths for
   O(n)-per-event work.
3. **Fix the cheap, high-value issues in place** (see the rule below). Each fix: red/green if it
   touches logic, then `cargo xtask check` (formatting, clippy over the workspace, and the tests of
   what changed), then a focused commit. Before pushing, `cargo xtask check --all`: every test and a
   build.
4. **Report honestly** (format below). Name the gaps you did *not* fix and recommend.

## The rule: quality-over-cheap (the standing principle)

**When the higher-quality path is cheap, take it.** Don't ship a known weakness (an O(n)-per-event
scan, a swallowed error, a duplicated concept) just because "it's a non-issue today" if the better
version is a small, clean change. Reserve "leave it / premature optimization" for when the better
path is genuinely expensive or speculative.

## Concrete checks (this repo's patterns)

- **DRY:** is a decision defined once? Task parsing and surgical frontmatter edits live in `core`
  only; the agent-state rollup (task, board, app-wide counts) is one function; the theme tokens are
  one module; the socket protocol types are shared by `app`, `cli` and `mcp`, never redeclared. If
  the same derivation appears in 2+ places, extract a pure helper and route both through it.
- **Pure/IO split:** new branchy logic is a function in `core` (or a pure module in `app`) with
  `#[cfg(test)]` tests next to it. Views and event handlers are thin wiring over it.
- **UI thread:** no `std::fs`, `Command::new("git")`, socket read or PTY read inside a render or
  event handler. Spawn on the background executor, send the result back.
- **Terminal hot path:** PTY output is read off-thread and batched; the view repaints once per
  frame at most, only when the grid is dirty; scrollback has a cap; resize sends one `TIOCSWINSZ`
  per settled size, not one per pixel.
- **Vault:** the board model is loaded once and updated from watcher events per file. A status
  change rewrites one line of one file, atomically (temp file + rename). Our own writes don't
  bounce back as external changes.
- **Git:** shelled-out git never runs on the UI thread, never prompts (`GIT_TERMINAL_PROMPT=0`),
  and auto-commits are debounced. A failed push surfaces as a sync state, not a log line.
- **User config:** anything written to `~/.claude/settings.json`, shell integration or git config
  merges instead of clobbering, is idempotent, and is removed exactly on disconnect.
- **Secrets:** the command log and the distilled `## Commands` list pass through redaction; no
  command output is stored.
- **Errors:** every failure a user would care about reaches a visible surface (status bar, pane
  header, sign-off screen).
- **Tokens, no emoji, no em dashes:** colours, sizes and durations come from the theme module;
  never add emoji or em dashes anywhere (UI, code, comments, commits, docs).
- **Licensing:** nothing copied from Zed's GPL crates or from cmux.
- **Dependencies:** every crate added in this batch is genuinely out of reach to build ourselves,
  and its commit says why. A crate used for one small function is replaced by our own code.

## Report format

- **Fixed this pass**: each fix with its commit and a one-line why.
- **Verified healthy**: the dimensions that hold up, with the evidence (off-thread, batched,
  bounded, tested).
- **Honest gaps**: what you did *not* fix, why, and the recommended next step. Don't pad; be
  specific.

Always end green, checked with `cargo xtask check --all` before the push: `cargo fmt --check` clean,
the full `cargo test --workspace` suite passing, clippy clean with `-D warnings`, the workspace
building.
