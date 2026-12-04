# Frontmatter merge driver (M4.3): plan

- **Status:** parked for multiplayer (David, 4 December 2026): Atelier is a solo product that uses
  git with good defaults, and a clash keeps yours, said (execution plan M4.3). The resolve sheet
  this plan's question 2 asked for is drawn: `mockups/atelier-sync-resolve.html`. Question 3 had
  an answer in the making: the latest column move wins, said, rather than a conflict (commits carry
  their time). Picked up when multiplayer is.
- **Spec:** decisions.md §12 ("custom git merge driver for frontmatter so concurrent status changes
  rarely conflict"; a true conflict is the blue `conflict in drag-cards.md · resolve`), execution
  plan M4.3. Builds on M4.2 (`docs/plans/sync.md`), which merges and, until this, aborts on any
  conflict.
- **Why plan first:** it writes git config, and a wrong merge loses someone's work without a word.

## What git does with it

Git asks a merge driver to merge one file three ways: the common ancestor, ours, theirs. The
driver writes the result over ours and exits 0 (merged) or 1 (a conflict git then records). It is
named per path in `.gitattributes` and defined, by command, in git config.

- **`.gitattributes` in the vault, committed:** `boards/**/*.md merge=atelier`. Shared with the
  team through the vault itself. A clone without Atelier has no `atelier` driver defined, and git
  then merges those files as text, as today: nothing breaks for them.
- **The vault's own `.git/config`, never your global `~/.gitconfig`:**
  `[merge "atelier"] name = Atelier task merge` and `driver = "<atl> merge-driver %O %A %B %P"`,
  `<atl>` the absolute path of the `atl` inside Atelier's bundle.
- **Written at launch, idempotently:** only when missing or different (Atelier moved), merging into
  the file through `git config`, never rewriting it. Nothing is backed up because nothing else is
  touched: two keys of one section of one repo's config. Undo is
  `git config --remove-section merge.atelier` plus the one `.gitattributes` line, and Settings says
  so; a vault opened elsewhere without Atelier needs no undo.
- `board.yml` and anything that is not a task file keep git's text merge.

## The merge, field by field

`atl merge-driver` is a thin wrapper over a pure `core::merge::task(base, ours, theirs)`:

- **Frontmatter, per key:** changed on one side only: that side's value. The same change on both:
  taken once. A key added on one side: added; removed on one side and untouched on the other:
  removed. Changed differently on both sides: **a true conflict on that key.**
  - So you moving `drag-cards` to review while a teammate sets its assignee merges cleanly. Both of
    you moving it to different columns is a conflict (no clock says who was last, and guessing
    loses a decision silently).
  - `tags:` and `repos:` are sets: both sides' additions and removals are applied.
- **Written surgically onto ours:** our text is kept and only the keys that changed on their side
  are rewritten in place, so unknown keys, ordering and comments survive and the diff stays one
  line, as everywhere (decisions.md: plain files are the truth).
- **The body, per section:** a section changed on one side only takes that side.
  - `## Work log`, `## Decisions` and `## Commands` are append-only lists: both sides' new lines
    are kept, ours first, then theirs, each once.
  - `## Spec`, the title and anything else changed on both sides go to `core::merge`, our
    line-level three-way merge (the markdown pane's, M2.3); lines changed on both sides are a
    true conflict.
- **A file deleted on one side and edited on the other:** git decides, before any driver; that is
  a conflict, said as one.
- **Anything unreadable** (a side is not a task file): the driver hands the file back to git's text
  merge rather than guess.

## A true conflict

The driver writes ours with git's conflict markers around only the conflicting key or lines, and
exits 1. M4.2 then has a merge with conflicts. Two ways to go on (question 2):

- **A. Resolve in the file.** The merge is kept in progress; `conflict in drag-cards.md · resolve`
  opens the file in a tab with its markers; saving it without markers completes the merge and
  syncs. Plain, needs no new screen, but leaves the vault mid-merge (other cards still sync).
- **B. A resolve sheet.** The merge is aborted as in M4.2; `resolve` opens a sheet listing each
  conflicting key or passage, mine and theirs, a choice each; choosing writes the result and syncs.
  Clearer, never leaves markers in a file, but it is a new screen to design first (§18).

## Tests

- Pure, `core::merge`: every rule above, each as a base / ours / theirs triple, including keys
  only one side knows, comments and ordering kept, CRLF files, append-only sections, and the
  unreadable fallback.
- Integration, `core/tests/merge_driver.rs`: two clones of a bare remote with the driver
  registered; concurrent status and assignee changes merge cleanly through real git; the same key
  changed both ways ends in the conflict state; a clone without the driver merges as text.
- Registration: idempotent, merges into an existing `.git/config` and `.gitattributes`, and is
  exactly undone.

## Questions for David

1. **Write to the vault's `.git/config` and a committed `.gitattributes` line at launch**, as
   above? (Recommended: yes. It touches only the vault's repo, never global config.)
2. **A true conflict: A (resolve in the file) or B (a resolve sheet, designed first)?**
   Recommended: B. A task file with markers in it is unreadable to the board until fixed, and
   picking "mine or theirs" per field is the decision you are actually making.
3. **Both sides moved the task to different columns: a conflict**, rather than picking one?
   Recommended: yes; a silent pick is the "wrong merge" this plan exists to avoid.
