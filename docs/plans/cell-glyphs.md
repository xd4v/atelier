# Characters a pane draws itself: plan

- **Status:** building (David, 7 December 2026: "the ▶ at the end is slightly too small for the
  line height").
- **Spec:** decisions.md §16 Terminal.

## Why

A pane's row is 1.7 times its text size; a font draws a glyph about 1.2 times it. For text that is
right. For the characters meant to fill their cell it is not: Powerlevel10k's separators (from a
fallback font, a Nerd Font) stop short of the coloured segments around them, a `│` stops short of
the next row's, so a TUI's borders have gaps. Ghostty, kitty, WezTerm and iTerm2 draw these
characters themselves, sized to the cell, and so does Atelier now.

## The rule

**A character made to fill its cell is drawn as a shape the cell's size, not taken from a font.**
Everything else is text, as before.

## Which

1. Powerline separators, `U+E0B0` to `U+E0BF`: solid and thin arrows, rounded and slanted ends.
2. Box drawing, `U+2500` to `U+257F`: light, heavy and double lines, dashes, rounded corners,
   diagonals.
3. Block elements, `U+2580` to `U+259F`: halves, eighths, quadrants, shades.

## How it is built

- **`atelier_terminal::drawn`, pure geometry:** a character and a cell (its size, the screen's
  scale, a light line's thickness) give the shapes that draw it, rectangles and polygons in
  pixels from the cell's top left. Lines sit on whole device pixels, so they stay crisp and meet
  their neighbours'; shapes that touch the cell's edges reach them exactly, so cells join without
  seams. Tested as numbers.
- **The view:** when a row is shaped, its drawn characters are taken out of the text (a space in
  their place, so every glyph keeps its column) and kept with their column and colour; they are
  painted with the text, as quads and paths. Shaping happens once per changed row, as before.
- **Dial:** `theme::terminal::BOX_LINE`, a light line's thickness; heavy is twice it.
