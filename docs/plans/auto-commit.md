# Vault auto-commit (M4.1): plan

- **Status:** built (M4.1), as decisions.md §12 says under "As built". The calls below are mine,
  for David to change.
- **Spec:** decisions.md §12 (board data: the app owns git, debounced auto-commits with structured
  messages, an agent author and a `Task-Id:` trailer for agents' edits), execution plan M4.1.

## What is committed, and when

- **What:** what changed under `boards/` and nothing else of the vault. `work/` (task folders) and
  `.atelier/` ignore themselves, and other files in the vault are yours to commit. A write's temp
  file (`*.atelier-tmp`) is never staged; every writer writes atomically (temp file and rename),
  so a commit only ever holds whole files.
- **Found by git, not tracked by hand:** `git status` under `boards/`. Atelier's own writes, `atl`'s,
  agents' and hand edits are all committed, including those made while the app was closed (at
  the next launch).
- **When:** once the vault has been quiet for `COMMIT_SETTLE` (5 s) after a change, and at most
  `COMMIT_MAX_WAIT` (60 s) after the first change of a burst that never settles. A burst of 20
  moves is one commit. Quitting commits what is waiting, bounded.
- **Off the UI thread:** every git call runs on the background executor, and none prompts.

## Messages

- One line per file, read from the file before (`git show HEAD:<path>`) and after:
  - `pane-layout: review → done`;
  - `drag-cards: created in todo`;
  - `fix-auth: deleted`;
  - `fix-auth: title · decisions · work log` (what else changed: the title, fields by name,
    sections by name);
  - `board atelier: board.yml`.
- **Subject:**
  - one change: its line;
  - several: their lines joined with `; `, when that fits in 72 characters;
  - else `N tasks: <first ids>, …`.
- **Trailers:** each task touched gets a `Task-Id: <id>` line.

## Who is the author

- **The agent, for its edits:** the MCP server tells the app which file it wrote
  (`Request::Wrote`, from the agent's pane). Those files are committed apart, authored by the
  agent: its harness's name (`Claude Code`) with your git email, so nothing claims an address that
  is not yours. Committer: you.
- **You, for everything else:** that includes `atl` run in a terminal, which may be you or an agent
  and cannot be told apart.

## Failures

The status bar says them, in coral:
- no git identity;
- a hook refusing;
- the vault not a repository (said once).

The changes wait for the next try.

## Tests

- Pure, in `core::autocommit`:
  - `git status --porcelain -z` parsing (renames, deletions, new files);
  - each change's line;
  - the message and its trailers;
  - the grouping by author;
  - when a burst is due.
- Against a real repository:
  - 20 moves in a burst make one commit, its message saying each;
  - a writer rewriting files during commits never leaves a half-written file in any commit;
  - an agent's write is authored by its harness;
  - a failure is said.
