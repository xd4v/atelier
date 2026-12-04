# Tabs in panes, and reopening a closed tab (M1.8, M1.7): plan

- **Status:** built (M1.8, M1.7), as decisions.md §6 Space says under "As built (M1.8, M1.7)":
  the strip, its menu, the keys, dragging, ⇧⌘T, and files as editable tabs.
- **Spec:** `mockups/atelier-tabs.html` (`screenshots/atelier-tabs.png`), decisions.md §6 Space,
  execution plan M1.7 and M1.8.

## The model

- **A pane holds tabs; a tab is a terminal, an agent or a file** (the design's first rule). The
  layout's leaves were panes; each is now an ordered strip of tabs and the one it shows.
- **A tab keeps the id the protocol already calls a pane** (`PaneId`): its `ATELIER_PANE`, its
  agent's state, `atl status`, `run`, `read_pane`, the command log and the space file's entries
  all name the tab, unchanged. The layout's own words follow: its focused "pane" is the focused
  tab, of the focused pane.
- Pure, in `core::space`, tested: a new tab (after the last), closing one (the pane goes with its
  last), next and previous (round), by place, moving along the strip, moving to the pane that
  way, moving into another pane at a place, or out to a pane's edge (a new pane there), and what
  takes the focus when a tab goes (the one after it, else before; the pane's heir).
- **The space file** writes a pane as its tabs and the one it shows (schema 2); a schema 1 file
  reads as one tab per pane.

## The strip, as designed

- **One tab:** the pane header of `atelier-space`, as decided in §6. **Two or more:** the strip.
  So the + and its menu are in the strip; ⌘T, ⌥⌘T and ⌘O work in every pane.
- 34 px, `#0b0c0f`, a hairline under it; each tab 0 14 px, its label 12 px, a hairline at its
  right; the active tab `#0e0f13` (the ground) in `#e6e6ea`, over the hairline so it joins its
  pane; the others `#8b8d98`; under the pointer `#121318` in `#e6e6ea`, with its close button
  (10 px ×). The + is 34 × 34 after the last tab, `#1a1b21` under the pointer and while its menu
  is open.
- **Labels:** a terminal by its name (⌘R) or program (`zsh`, `cargo test` for a run); an agent by
  its name with its dot, lime working, blue waiting (and then its label white even in the
  background); a file by its name, `drag.rs*` while unsaved.
- **The + menu:** Terminal ⌘T · File… ⌘O · Task file (its name) · a hairline · `agent` · Claude
  Code ⌥⌘T · pi · Codex, each found or `not installed`. An agent's tab is your login shell with
  the agent's command typed, as resuming one is.

## Keys

⌘T new terminal · ⌘O open a file · ⌘W close the tab (the last closes the pane) · ⌃⇥ / ⌃⇧⇥ and
⇧⌘] / ⇧⌘[ next and previous · ⌃1 to ⌃9 by place · ⌥⇧⌘[ / ⌥⇧⌘] move it along the strip ·
⌥⇧⌘ + arrow move it to the pane that way · ⌘R rename it · ⌥⌘T a Claude Code tab · ⇧⌘T reopen the
last closed (M1.7) · ⌘S save a file.

## Files

- The task file and ⌘-clicked files are tabs. ⌘-click opens a file in a tab of the pane beside
  the one clicked (made if there is none), or focuses the tab it is already open in, at its line.
  ⌘O asks for a file, from the task's worktree.
- **Editable** (the design's rule; M2.6 had the reader read-only): `*` while unsaved, ⌘S saves,
  atomically, and only over what was read: if the file changed on disk since (an agent wrote it),
  its header says so in coral and a second ⌘S writes over it. A file not edited follows the disk
  as the reader did. A file too large or not text stays read-only, as it said.
- ⌘W on a file with unsaved changes says so first (its header, in coral: `unsaved: ⌘S saves,
  ⌘W again closes without`), and closes on the second.

## Dragging

A tab drags along its strip (to a place), onto another pane (into its strip, at the end), or onto
a pane's edge (a new pane on that side). While it drags it is veiled to 65% with a copy under the
pointer, and where it would land is a blue hairline: between two tabs, under the target's strip,
or along the edge. Escape lets go of it where it was. (The design does not draw this; it is the
board's drag language.)

## Reopening a closed tab (M1.7)

⇧⌘T reopens the last closed tab of the space, then the one before (the last 10, while the app
runs). It comes back where it was: in its pane at its place in the strip; a pane closed with its
last tab comes back beside the same pane at the same ratio while that pane is there, else to the
right of the focused one. A shell reopens in its last folder, under its name; an agent resumes
its session and comes back waiting on you; a file reopens (its unsaved changes do not). Its old
output does not come back.
