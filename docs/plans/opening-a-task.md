# Opening a task (M2.3): plan

- **Status:** built (M2.3); the spike passed (10,000 lines open in 1.4 ms, typing under 1 ms a
  frame). The preview waits for its design.
- **Spec:** decisions.md §6 Space and Board (breadcrumb, back and forward), §16 Terminal (`bell`),
  `mockups/atelier-space.html`; execution plan M2.3.

## What you see

Click a task on the board: its space opens. A new task's space is a shell on the left and the
task's markdown on the right, split evenly; a reopened one comes back as it was saved. The
breadcrumb reads `board / task title`, the board part clickable. ⌘[ and ⌘] go back and forward
through boards and spaces; from a space just opened, back is its board. Spaces stay alive while
you are on the board (agents keep running); quitting ends them. A space starts only when its task
opens; relaunch reopens the window's last board or space. The untitled space and
`ATELIER_SPACE=1` retire. Panes open in your home folder until task folders (M2.4).

## The task file pane

- An ordinary pane: ⌘W closes it, saving first.
- A 28 px toggle at the title bar's top right, in a space only (David, 2026-12-03): a document
  glyph, primary while the task file is open, secondary when not, like the mockup's edit and
  preview buttons. It closes the pane, or opens it to the right of the focused pane as ⌘D would.
- "Show task file" is one of the first commands of the ⇧⌘P palette (M5.1).
- The preview (⇧⌘V) waits for its design (§18 item 3); no edit or preview icons until then.

## The editor

`gpui-base`'s `Editor` (already built: `ropey`, `lsp-types` are in the lock) with our own
`InputHighlighter` for markdown, line-based: frontmatter and decision lines secondary, headings
and body primary, as the mockup draws them; every pixel from the theme module.

**Spike gate, first:** it opens a 10,000-line file at once, soft-wraps at the pane's width, takes
our font, size and colours, and reports edits. If any fails, back to David before writing an
editor of our own.

## Saving, and agents editing the same file

- Saved 500 ms after the last keystroke and on leaving the space, atomically; ⌘S at once. Our
  own write coming back through the watcher changes nothing.
- An external change while there are unsaved edits: a line-based three-way merge (base: the file
  as last loaded or saved; ours; theirs), our own, pure and tested. Disjoint changes merge
  silently (an agent's `status:` move and your Spec edit).
- Only when both changed the same lines: autosave pauses and the pane header says `changed on
  disk` in coral, with keep mine and take theirs. The side not kept is saved under
  `.atelier/drafts/`, never thrown away.

## Bell

A pane that rings while its space is out of view puts `bell` on its task's row
(`fix-auth · bell · 2m ago`) until the space is opened.

## Done when

The space matches `atelier-space` by screenshot (preview excepted); edits save atomically; an
agent's edit during yours is merged, or shown as a clash, never lost: tested on a real file with
a concurrent writer.
