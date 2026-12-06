# Images in a pane

Status: built (6 December 2026), steps 1 to 7 as below. One change from the plan: a placeholder
holds only the first cell of each of the image's rows, not every cell, so placing an image adds
about 50 bytes a row and a read never leaves much behind for the next (alacritty stops reading
after 64 KB a turn); the image is drawn from those cells over its whole width, like kitty's own
layer. An image taller than the screen is held from its top on screen.

An agent that reads a screenshot should show it where it works. pi draws images with the Kitty
graphics protocol when the terminal says it can; Atelier's terminal cannot yet, so pi falls back
to a text line (`32ec8dc`). This plan draws them, in the subset pi uses, with no new dependency
and nothing for the user to set up.

## What pi sends, read from its code (`pi-tui/dist/terminal-image.js`)

- **Detection:** environment only. `PI_IMAGE_PROTOCOL=kitty` wins over its guess, so Atelier sets
  it in a pane, beside `TERM_PROGRAM=Atelier`. pi itself is untouched.
- **Cell size:** it asks `CSI 16 t` and reads `CSI 6 ; height ; width t`; unanswered, it assumes
  9 x 18 px and sizes images wrong. alacritty answers `14 t`, not `16 t`: we answer it.
- **Upload and place:** `ESC _ G a=T,f=100,q=2,c=<cols>,r=<rows>,i=<id>[,C=1] ; <base64> ESC \`,
  split into 4096-byte chunks (`m=1` until the last, `m=0`). PNG only (`f=100`), sent inline,
  never compressed, never a file path. `q=2`: no reply wanted.
- **Place again:** `a=p,i=<id>,c,r[,C=1]` shows an image it sent before without sending it again.
- **Delete:** `a=d,d=I,i=<id>` (one image and its data), `d=A` (all), `d=a` (all placements, the
  data kept for `a=p`).

## The design

### 1. Take the commands out of the byte stream (`crates/terminal`, pure)

Every byte from the PTY already passes through our reader (`session::Tapped`) before alacritty
parses it. A new `graphics::Scanner`, fed byte slices like `marks::Scanner`, finds `ESC _ G ...
ESC \` across read boundaries, takes it out, and joins its chunks into one upload. Its key
parser, the base64 decoder (ours, about 30 lines) and the chunk joining are pure functions
tested on byte slices. What the program sends is capped: an upload past 16 MB of PNG is dropped
and its chunks discarded until `m=0`.

### 2. Hold the image's place as text (the decision that makes the rest simple)

The image needs a place in the grid that scrolls, clears, falls out of scrollback, is
overwritten and lives in the alternate screen exactly as text does. Keeping a side list of
positions in sync with alacritty's grid is where terminals usually go wrong, and we could not
even read the cursor: alacritty holds the grid's lock across its reads.

So the command is replaced, in the stream alacritty parses, by bytes that write **placeholder
cells**: one private-use character at the start of each of the image's rows (as built; the plan
first had one in every cell), each saying which placement it holds and which row it starts:

- its foreground colour (24 bits): the placement's number in this pane;
- its underline colour (24 bits, no underline drawn): the image's row. alacritty keeps an
  underline colour on a cell whether or not it is underlined.

The bytes, made by a pure function from the command and the pane's size
(`graphics::placement_bytes`):

1. `r - 1` line feeds, then `CSI r-1 A`: room below the cursor, the screen scrolling if it must,
   as kitty does, and the cursor back on its line. An image taller than the screen gets rows up
   to the screen's height, so its top stays on screen.
2. `ESC 7` (save the cursor and the program's text style), autowrap off (`CSI ? 7 l`).
3. Each row: `ESC 8`, down to it, its two colours and the placeholder.
4. Autowrap back as the program had it (the filter follows its `CSI ? 7 h/l`), `ESC 8` (cursor
   and style back), then, unless `C=1`, the cursor to the cell after the image's last column on
   its last row, as kitty leaves it.

About 50 bytes a row: a read rarely gives the emulator more than the PTY gave, and the reader's
queue, which it empties before reading the PTY again, holds what does not fit.

### 3. Keep the images (`crates/terminal`)

A pane's `graphics::Store`: each image's PNG bytes by the program's id, and each placement's
image by its number. `a=p` makes a new placement of a kept image; `d=I`/`d=A` drop images,
`d=a` placements. Bounded: at most 64 MB of PNG and 4,096 placements a pane, the least recently
placed going first. A placement whose image is gone draws nothing.

### 4. Draw them (`crates/terminal/src/screen.rs`, `crates/app/src/terminal_view.rs`)

- `screen::row_parts` draws placeholder cells as blanks and reports them as tiles, which a
  frame carries per row; the view finds, per placement shown, where its top-left cell is (the
  first of its cells seen, less that cell's row: `terminal_images::anchors`), so an image
  scrolled half off the top still draws.
- The app decodes each image once, off the UI thread (`gpui::Image::from_bytes(Png, ..)
  .to_image_data`), into a per-pane cache bounded by decoded size (64 MB), and paints it with
  `window.paint_image` over its `c x r` cells, clipped to the pane. Until it is decoded the cells
  are blank; per frame the cost is one paint per placement on screen.
- An image that cannot be decoded is said in its cells, one quiet line (`image could not be
  shown`, `TEXT_SECONDARY`), never a blank that looks like a bug.
- Copy (`screen::selected_text`), what an agent's `read_pane` reads (`tail_text`) and ⌘-click
  (`text_line`) read the grid's text: the placeholder character is left out of all three, so an
  agent reading a pane never sees it.

### 5. Say it can

- `PI_IMAGE_PROTOCOL=kitty` in a pane's environment (`session.rs`, beside `TERM_PROGRAM`).
- `CSI 16 t` answered `CSI 6 ; cell height ; cell width t`, through the replies alacritty's own
  answers take (`Event::PtyWrite`).
- `a=q` (the query `kitten icat` and others send) answered `OK` for PNG sent inline, an error
  for what we do not take, unless `q` asks for silence.

## Left out, on purpose

- Raw pixels (`f=24`, `f=32`), compression (`o=z`), files and shared memory (`t=f/t/s`): pi sends
  none. `a=q` tells a tool that asks, and it falls back.
- Pixel offsets, source crops, z-order (`x y w h X Y z`), animation, and the protocol's own
  Unicode placeholders (`U=1`, for tmux): nothing we run sends them.
- iTerm2's `OSC 1337 File=`: pi picks Kitty's protocol when told.
- Claude Code draws no image in any terminal; its panes are unchanged.

## Known limits

- A program's own saved cursor (`ESC 7`) is overwritten by an image drawn between its save and
  its restore. pi does not do this.
- Narrowing a pane reflows its lines; an image's cells may then be cut. pi draws again on a
  resize, so its images come back whole.

## Build order (test first, one commit each)

1. `graphics::Scanner` and the command parser, with base64: chunks across reads, caps, the
   commands pi sends, read from byte slices.
2. The placeholder bytes and their reading back: a pure round trip through alacritty's `Term`
   fed bytes in a test (cells, cursor after, scrolling at the bottom, `C=1`, the right edge, the
   program's style and autowrap restored).
3. The store and its bounds, `a=p` and the three deletes.
4. `Tapped` rewrites the stream through its queue; `CSI 16 t` and `a=q` answered;
   `PI_IMAGE_PROTOCOL` set. A real-PTY test (`crates/terminal/tests`): a shell prints a 2 x 2 PNG
   and the frame shows one placement where it was printed, the text after it below it.
5. The frame's placements, and copy, `read_pane` and ⌘-click without placeholders.
6. Decoding off the UI thread and painting (`terminal_view`), its cache bounded; an image that
   cannot be decoded said in its cells. A view test: the image's bounds where its cells are,
   moved when the pane scrolls.
7. `decisions.md`: the terminal draws images in Kitty's protocol, the subset above; this plan
   marked built.

About 3 to 4 days. The risky step is 2; it goes first among the drawing steps so a wrong
assumption about alacritty shows before anything is built on it.
