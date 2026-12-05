# Sign-off (M3.8): plan

- **Status:** removed by the simplify revamp, item 3 (5 December 2026; `simplify-revamp.md`):
  review is the task file, its diff, its column's hooks and moving it on (decisions.md §9). Kept
  for the history of what was built (M3.8), as decisions.md §8 and §9 said under "As built". David took every
  recommendation below (12-04); `open log` and `open diff` wait for their screens (§18, M5.7 and M5.8).
  One change in building: signing writes `## Commands` and the status in one edit of the file,
  not two, so no crash can land between them.
- **Spec:**
  - decisions.md §9 (the screen and its failed state), §8 (the command log and `## Commands`),
    §3 (the task file);
  - `mockups/atelier-sign-off.html` and `atelier-sign-off-failed.html` (their PNGs in
    `screenshots/`);
  - execution plan M3.8.
- **Built on:**
  - the command log (M3.6);
  - lifecycle hooks (M3.7): the board already leaves its last column's hooks to sign-off;
  - `update_task`, which writes the agent's summary to `## Work log` when it moves the task to
    review (M3.4);
  - the vault model's surgical writes (M2.2).

## 1. What it is, and how you get there

- **The screen:** a place in the window, like a board or a space. Its breadcrumb is `board /
  task title`, ⌘[ comes back from it, and the sidebar and status bar stay.
- **Ways in:**
  - A task in review shows the blue **review and sign off ↵** link on its row, as §6 Board
    draws it. The link has waited on this milestone since M2.1.
  - ↵ on a selected task in review opens sign-off, not the space.
  - A click on the row still opens the space.
- **Keys:**
  - The sign-off screen: ⌘↵ signs off, ⇧⌘↵ sends back.
  - Once a hook has failed: ⌘↵ sends back (the default flips, as §9 says).

## 2. The screen, as drawn (`atelier-sign-off`)

**Header.** `● Ready to sign off`, then grey `review · Claude Code finished 6m ago`.
- **Who finished:** the harness of the agent that last reported in the task, named as everywhere
  else (models once hooks report them).
- **When:**
  - the moment it reported done, if its pane is open;
  - else when the task's file last changed.
- **No agent** (you dragged it to review): `review · 6m ago`.

**Left column.**
- **summary:** the latest `## Work log` entry, as the agent wrote it through `update_task`.
  - None: grey `no summary: it came to review without one`. Sign-off still works.
- **decisions:** the `## Decisions` lines, each without its date prefix (question 7).
- **work log:**
  - the distilled commands (section 3), each with its result at the right;
  - then `48 commands · 2 agents · 1h 12m`, read from the whole log:
    - entries;
    - distinct agent panes;
    - the span from the first command's start to the last one's end.

**Right column.**
- **changes:** for each repo the task names, `task/<id> · N commits` and the files with their
  `+ −`, then the total (section 4). A task with no repo has no changes block.
- **on sign off · from board.yml:** the `done` hooks numbered in the order they will run, as M3.7
  plans them (board, else your defaults; once per repo).
- No hooks: `no hooks: signing off moves it to done`.

**Actions.**
- **Sign off ⌘↵** (the solid blue button) and **Send back** (blue text).
- Then the grey line: `Signing moves the task to done, runs the hooks in order and writes the
  summary and key commands to <id>.md.`

**Not drawn until their screens are designed** (§6 Board: no control that does nothing):
- `open log`: the full log, §18 (M5.7);
- `open diff`: the diff, M5.8;
- the status bar's `task/pane-layout · 4 ahead of main`: M4.4.

**Load.** Everything on the screen is read off the UI thread: the task file, the log (bounded:
the last 10,000 entries), `git`. The screen shows at once and its parts fill in as they are read.

## 3. Distilling the log into `## Commands` (pure, `core::distil`)

The rules every task file will carry forever, so here are each and why. In order:

1. **Every command in the log counts, shell or agent.** Hooks never are in it.
2. **Noise goes:** looking, moving and editing commands, which say nothing about the work.
   - **Programs:** `cd ls ll la pwd cat less more head tail bat grep rg ag fd find tree file wc
     which type echo printf clear reset history man open code vim nvi vi nano emacs`, and `true`.
   - **Git:** `status diff log show branch fetch blame reflog stash list`.
   - **What counts as the program:** the first word, after `sudo`, environment assignments
     (`FOO=1 cmd`) and `time`.
   - **What stays:** anything not on the list.
3. **A command is its text,** after the redaction it was logged with:
   - whitespace collapsed, and a leading `cd <dir> &&` dropped;
   - a typo and its corrected form are two commands;
   - `cargo test` and `cargo test space::layout` are two, as the mockup lists both.
4. **Its last run speaks for it:** one line per command, with its last result.
   - A test failed three times and then passed reads `ok`.
   - One whose last run failed reads `failed · exit 101`. The reviewer should see it, and the
     screen shows it in coral.
5. **Effects are always kept, every run, not only the last.** A migration, a deploy, a publish
   (`migrate`, `deploy`, `publish`, `release`, `apply` in its words), and `git push`. Each run
   changed something.
6. **Order:** by when each line's run ended, oldest first, so the list reads as the work went.
7. **At most 12 lines.**
   - Over that, the oldest non-effect lines go first.
   - The screen's count line says how many the log holds in all.

**Each line:**
- ``- `cargo test` · ok · 41 passed``, ``- `cargo test` · failed · exit 101``, or ``- `pnpm
  build` · ran`` when nobody said how it ended (Codex never does).
- §3's fixed structure, so search reads it.

**Writing it.** Sign-off writes the section whole with `write_section`, replacing what was there:
the section is Atelier's own. It goes through redaction again.

**Tests:**
- on logs recorded from the dogfood vault (with your nod, question 8, else synthesized from
  them);
- on hand-made cases for each rule above.

## 4. Changes (git, off the UI thread)

For each of the task's worktrees, with `GIT_TERMINAL_PROMPT=0`:
- **The base** is where the task branch left its repo's default branch:
  - `git merge-base task/<id> <default>`;
  - the default is `origin/HEAD`, else `main`, else `master`.
- **Commits:** `git rev-list --count base..task/<id>`.
- **Files:** `git diff --numstat base...task/<id>`.
- **The worktree's uncommitted changes** are counted too: they are part of what you sign. A line
  `uncommitted` is added when there are any.

The numstat parsing is pure and tested (binary files are `-`, and renames are one line).

## 5. Signing off

1. **Sign off ⌘↵** runs the `done` hooks with M3.7's runner, in its own thread, in order, as
   planned for the task. Each row turns `running · 4s`, then `ok · 2.1s`. Nothing is written yet;
   the task is still in review.
2. **All pass** (or there are none):
   - `## Commands` is written;
   - then the `status:` line moves to the board's last column, the status last, so a crash
     between leaves the task in review;
   - the window goes back to the board, the row now quiet, and the status bar says `signed off
     <id>`.
3. **One fails** (`atelier-sign-off-failed`):
   - The rest do not run and nothing is written.
   - The header turns coral: `Sign-off stopped: cargo test failed · still in review · nothing was
     pushed`.
   - The failed row says `failed · exit 101 · 6.2s`, with the tail of its output (M3.7 keeps 40
     lines), shown in the mockup's box, `FAILED` and `error` words in coral.
   - The rows after it say `not run`.
4. **Then the actions are:**
   - **Send back ⌘↵** (the default, solid).
   - **Retry hooks** (blue text): runs again from the hook that failed, not from the first. The
     earlier hooks passed, and some of them (`gh pr create`) cannot run twice.
   - **Sign off without hooks** (grey text): writes and moves, no hooks.
5. **Send back ⇧⌘↵** (or ⌘↵ once failed):
   - It moves the task to the column before review, and that column's hooks run as for any move.
   - It opens the task's space with the pane of the agent that finished focused, so you tell it
     what is wrong in its own pane.
   - Nothing is written to the task's sections.

**Leaving and coming back:**
- A sign-off running keeps running if you leave the screen. The board's row says `signing off`
  meanwhile.
- If the screen is opened again during or after, it shows where the run is or how it ended.
- Hooks are not cancellable mid-run: each has M3.7's 10-minute timeout.

## 6. What is pure and tested

- **`core::distil`:** the rules, on recorded and hand-made logs.
- **`core::signoff`:**
  - the screen's model from the task, the log's facts, the agents and the planned hooks;
  - the header's words in each state;
  - the hook rows' words;
  - the next hook to retry from.
- **`core::git::numstat` parsing.**
- **`core::delete` style:** the sign-off's writes as one function from the task's text, unit
  tested.
- **Window tests:**
  - the link and ↵ open the screen;
  - ⌘↵ with passing hooks writes `## Commands` and the status, the row goes quiet;
  - a failing hook writes nothing, flips the actions, shows the tail and `not run`;
  - retry runs from the failed hook;
  - without hooks moves it;
  - send back moves it to the column before review and focuses the agent's pane.
- **Integration:** the changes block against a throwaway repo and worktree.

## 7. Build order (each a commit, each building)

1. `core::distil` with its tests.
2. The result words (question 1), if taken: what a run's last output line says, captured at the
   end of a command.
3. `core::git` changes and the numstat parsing, with the throwaway repo test.
4. `core::signoff`: the screen's model and the writes.
5. The screen, its place in the window and its ways in, drawn to `atelier-sign-off`.
6. Running the hooks, the failed state (`atelier-sign-off-failed`), retry, without hooks, send
   back.
7. decisions.md §8 and §9 as built, the open question in the execution plan settled.

## Questions for David (each with my recommendation)

1. **`41 passed`.**
   - **Why it's a question:** the mockup's results say how many tests passed, but §8 says never
     store command output, so today the log knows only `ok` or `failed · exit N`.
   - **What it would take:** a known tool's own summary line (cargo test, nextest, pytest,
     jest/vitest, go test) read from the end of a run as it ends, and only its count kept
     (`41 passed`, `40 passed, 1 failed`): no other output, and through redaction.
     - For your shell, it is read from the pane's last lines.
     - For an agent's command, from the hook's payload (Claude Code's `PostToolUse` carries the
       output).
   - *Recommend:* yes, as an exception to §8 that I write down. Else the lines read
     `cargo test · ok`.
2. **The noise list and the effect words** in section 3. *Recommend:* as listed. They're one
   table in `core::distil` either way, easy to extend.
3. **A command whose last run failed** is listed as failed. *Recommend:* yes. Dropping it would
   hide the one thing a reviewer should see.
4. **`open log` and `open diff`** are drawn in both mockups, but their screens are not designed.
   *Recommend:* leave them out until M5.7, per the rule of no control that does nothing. The
   count line stays.
5. **Retry hooks** runs from the failed hook, not from the first. *Recommend:* yes, because a
   hook that pushes or opens a PR cannot run twice.
6. **Send back** opens the space with the finishing agent's pane focused, so you give your
   reason there. *Recommend:* yes, rather than a note field that isn't designed.
7. **Decisions:** §9 says "the last one can still be in progress, greyed", but nothing in a task
   says a decision is in progress. *Recommend:* show them all alike. If you want the grey, an
   agent could mark one with a trailing `(in progress)`.
8. **Fixtures:** distillation tests want real logs. *Recommend:* I copy a few of the dogfood
   vault's `.atelier/log/*.jsonl` into the test fixtures, after checking they hold no secret or
   private path you'd mind in the repo. Else I synthesize lookalikes.
9. **Uncommitted changes** in the worktree are counted in "changes" with an `uncommitted` line.
   *Recommend:* yes. Signing with uncommitted work is exactly what this screen should make
   visible. A later rule could refuse it.
