# Go to (⌘P) and commands (⇧⌘P) (M5.1): plan

- **Status:** built (M5.1), as decisions.md §6 says under "As built". The calls below are mine,
  for David to change.
- **Spec:** decisions.md §6 (Go to, Commands; ⌘P and ⇧⌘P), `mockups/atelier-go-to.html`,
  `mockups/atelier-commands.html`, execution plan M5.1. Vaults are separate (§4): both act on the
  current vault only.

## One palette, two lists

Both are the same panel over the window (the mockups' frame: 560 px wide, 120 px from the top, a
48 px field after a blue `›`, `esc` at its right, sections titled in grey, rows with the selected
one on the hover tone and a blue `↵`). ⌘P opens it on places, ⇧⌘P on commands; pressing either
while it is open switches it. A sheet (new task, delete) holds the window, so neither opens over
one. ↑ / ↓ move the selection across sections, ↵ runs it, a click runs a row, esc closes and gives
the keyboard back where it was.

## Go to (⌘P)

- **Nothing typed:** `recent`, then `boards`.
  - **Recent:** the tasks you opened, latest first, at most 5, kept per machine in
    `.atelier/recent.json` (gitignored; a task gone from the vault is skipped). Fewer than 5 opened
    yet (a first launch): filled with the vault's most recently changed tasks. Each row: the
    task's dot as its row shows it, its title, `board · column`.
  - **Boards:** each, in the sidebar's order, with `9 tasks`.
  - ~~**Views**~~: removed before they were built (revamp item 11).
- **Typing:** every task (by title and id; `task/<id>`, a branch, reads as `<id>`) and every board,
  ranked by our own fuzzy match: the letters in order, consecutive ones, ones starting a word and a
  prefix scoring higher. `tasks` (at most 8), then `boards` (at most 4). Nothing matching says
  `nothing matches` in grey.
- **Scale:** a keystroke ranks every task's title once: thousands of tasks in well under a frame,
  on the UI thread, with no index to keep.

## Commands (⇧⌘P)

- Every command with a name, filtered by the same fuzzy match, each with its key from the keymap
  (`⌘D`), so a rebound key (M5.5) relabels it. Only what works where you are: a space's commands
  in a space, a board's on a board, the app's everywhere.
- The names are the keymap's: one table says a command's key, scope and name.
- New commands with no key: **Sync now** (the vault syncs at once) and **Show task file** (the
  space's markdown pane, M2.3).
- Running one gives the keyboard back to where it was, then runs it there, as its key would.
- "Move pane to a new window" waits for windows: not listed.

## Tests

- Pure: the fuzzy match and its ranking; go to's sections and rows from a vault, the recent list
  and a query; the recent list kept (bounded, latest first, read from and written to its file);
  which commands show where, and their filter.
- GPUI: ⌘P opens over the board, typing narrows, ↓ ↵ opens a task's space; ⇧⌘P in a space runs
  Split pane right; esc gives the keyboard back; the panel's frame against the mockup's numbers.
