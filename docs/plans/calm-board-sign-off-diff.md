# A calmer board, the new sign-off, and the diff: plan

- **Status:** built (5 December 2026), as decisions.md §6 Board "Calm", §7 and §9 say; open
  below under "Not yet". Its sign-off was removed the same day by the simplify revamp (item 3);
  the calm board and the diff stay, the diff reached from a task's space until it becomes a pane
  (item 5). Drawn by David's design agent, 5 December
  2026: `atelier-board-calm`, `atelier-sign-off` (replacing the M3.8 drawing),
  `atelier-diff-all`, `atelier-diff-file`, `atelier-diff-split`, `atelier-diff-palette`. This is M5.8, and the calm board
  comes with it.
- **Why together:** the three screens are one path, from a card in review, to its sign-off, to its
  changes, and back with esc. They share the changes' data (files, counts, the diff) and its
  words.

## What the drawings change

### The board (`atelier-board-calm`, against `atelier-board` and the app today)

1. **A title is at most two lines**, then cut with `…` (`M5.7 Board settings, new board, empty
   states, full log, diff,…`).
2. **The meta line is one line**, cut with `…`, never wrapped (today `thinking · just` / `now`
   breaks).
3. **An agent's card says what it does as one word in the primary tone, then for how long:**
   `replace-esc-new · testing 16s`, `clicking-task-name · editing 4s`. Today it says
   `thinking · just now`, or a running command (`cargo test · 4m`). See call 2.
4. **No avatars.** Cards are two columns: the dot, then the title and meta line.
5. **"review and sign off ↵" shows on one card only:** the one under the pointer or selected, on
   the hover ground (`#16171C`, reaching 12 px past the column). Today every card in review
   shows it.
6. **The last column is quiet:** titles in the secondary tone, regular weight, no meta line, the
   signed dot; the 8 newest, then `27 more`.
7. **The status bar says `2 agents working · 3 to review`.** No card on the board is blue, the
   review cards' dots are idle. See call 1: this touches the unread rule (§7).

### Sign-off (`atelier-sign-off`, against the M3.8 drawing)

1. **`checks`, in place of `work log`:** the distilled commands, a failure's counts in coral
   (`cargo test -p atelier-app · 76 failed · 231 passed`), then `14 commands · 22m · open log`.
2. **The changes list each file as its folder (secondary tone) then its name (primary),** its
   `+a −r`, or `image` for one that is not text. A row can be selected: the hover ground and `↵`;
   ↵ or a click opens its diff. The footer: `5 files · +36 −2 · all files`, `all files` a link (it
   was `open diff`).
3. **Hooks are named:** `1 · merge into main`, its command under it in the secondary tone, cut
   with `…`. See call 3.
4. **The footer is the two buttons alone** (David, 5 December 2026: the sentence the drawing had,
   "Moves the task to done, runs the 2 hooks…", is removed from it and from the app).
5. **A decision can be quiet:** the third is in the secondary tone (`Leave the add-vault sheet as
   is, another task`). See call 6.

### The diff (`atelier-diff-all`, `atelier-diff-file`, `atelier-diff-palette`)

1. **A place in the window**, from sign-off: the breadcrumb `atelier / <task> / changes`, and
   `/ workspace.rs` for one file. Esc goes back to sign-off (so does ⌘[).
2. **At the left, the files:** `changes · 2 commits`, `all files +36 −2`, then each file by name
   with its counts (`image` for a binary one), the one shown on the hover ground; under them the
   keys: `↑ ↓ file`, `n p next change`, `esc back to sign off`.
3. **At the right, each file as a card:** its header (folder, name, `3 of 5` when one file is
   shown, counts) sticks as it scrolls; then **unified** lines (`atelier-diff-all`) or **split**
   (`atelier-diff-split`), as you choose: `unified | split` under the file list, `s` to switch, the
   choice kept per Mac (David, 5 December 2026: both). Split hides the sidebar for room, puts the
   old side at the left and the new at the right, a run of removals beside the additions after
   it, the shorter side hatched, a long line cut with `…`. Unified: the old and new
   line numbers, a `+` or `−`, the text. Added lines on `#191B22` in the primary tone; removed on
   `#141519`, their text `#767985`; unchanged in the secondary tone. Between hunks,
   `··· 57 unchanged lines` on `#111216`, a button: a click shows them.
4. **From go to and commands (⌘P, ⇧⌘P), on a task's sign-off:** typing `changes` offers
   `Show changes · all files +36 −2`, then a section `changed in this task` with each file.
5. **Not drawn, so not built here:** the change within a line (words), a diff as a tab in a
   space, a window too narrow for the file list, light theme.

## Calls (David)

1. ~~**"3 to review" and the blue dot.**~~ Decided (David, 5 December 2026), as recommended: The calm board has no blue card and its status bar counts
   tasks in review, where §7 and CLAUDE.md say the line that matters is `· 1 waiting on you`,
   blue for an agent's turn you have not seen. Recommended: the status bar says both when there
   are both, `2 agents working · 1 waiting on you · 3 to review`: an agent stuck on a permission
   or a question stays blue on its card and counts as waiting (that is urgent); a task in review
   counts as to review, its card's dot idle; a turn over elsewhere, unseen, is no longer blue (the
   banner says it). §7 is amended to say so.
2. ~~**Where `testing` and `editing` come from.**~~ Decided (David, 5 December 2026), as recommended: Atelier sees an agent's shell commands, not its
   file edits. Recommended: `testing` while it runs a test runner (the rule the command log
   already has), `running` for another command, `thinking` with nothing running; `editing`
   waits, as it needs the agents' edit tools hooked (a change to their config, plan first). The
   time is since that began, in seconds then minutes.
3. ~~**Where a hook's name comes from**~~ Decided (David, 5 December 2026): not a comment. A hook
   is either a command, as today, or a map with an optional `name` and its `cmd`:

   ```yaml
   hooks:
     on_status:
       done:
         - name: merge into main
           cmd: git -C "$(git worktree list | head -1 | cut -d' ' -f1)" merge --no-edit "task/$TASK_ID"
         - git push   # a plain command still works, shown as its command
   ```

   Both forms mix in one list. A map without `cmd` is a problem on `board.yml` (said, its other
   hooks kept), as an unknown hook key is. Atelier's own YAML reader learns list items that are
   maps (today a list holds text only), and renaming a column keeps both forms as written.
4. ~~**Unified, not side by side.**~~ Decided (David, 5 December 2026): both, drawn in
   `atelier-diff-split`.
5. ~~**`27 more`.**~~ Decided (David, 5 December 2026), as recommended: a click shows the whole
   column until you leave the board.
6. **The quiet decision.** No rule given: all decisions in the primary tone until there is one.
7. ~~**`atelier-sign-off-failed`**~~ Decided (David, 5 December 2026), as recommended: built as the
   new sign-off with the M3.8 failed state (coral header, output tail, retry).

## How it is built, in order (red/green throughout)

1. **Untracked files counted** (a bug, first): `core::changes::read` leaves out files never
   `git add`ed, so a new file an agent wrote is missing from the card's and sign-off's counts. They
   are read too (`git ls-files --others --exclude-standard`), each wholly added; a binary one is
   `image`/`binary`, not counted.
2. **The diff in core, pure:** `git diff <base>` text (untracked files as wholly added) to files,
   hunks and lines with both line numbers; the folds between hunks with how many lines each hides
   (from the hunks' starts and the file's length); a binary, renamed or deleted file said, not
   drawn. Read off the UI thread; a fold's lines come from the file at the base or in the
   worktree, on a click.
3. **The board, calm,** and the status bar's `· 1 waiting on you · 3 to review` (§7 amended in
   the same commit: blue only for an agent stuck on a question or a permission). Every value
   from the theme; the four new greys (`#191B22`, `#141519`, `#767985`, `#111216`) become tokens
   and join §16's list.
4. **Sign-off, as drawn:** `checks`, the file rows (folder and name, `image`, selectable), `all
   files`, named hooks (`name` and `cmd` in `board.yml`, call 3), the footer its two buttons.
5. **The diff view:** unified and split, one model of paired rows under both;
   `Location::Changes(task, file)` (saved and restored like a sign-off, its
   sign-off behind it for back); only visible lines laid out, so a 5,000-line diff opens at once;
   sticky file headers; the keys; followed from M4.4's file events, never polled.
6. **Its ways in:** a file row and `all files` on sign-off, ↵ on the selected row, and go to and
   commands on a sign-off (`Show changes · all files`, `changed in this task`).

Each step lands on its own and is used by the next; steps 1 and 2 need no call and can start now.

## Not yet

- The card's header sticking at the top as its lines scroll (drawn); the sidebar hiding in split
  (drawn); the hover ground reaching 12 px past a column (built as the selection ring's 8 px).
- The diff's keys (↑ ↓, n p, s, esc) are the view's own, not in the keymap's table yet (§6).
