# Oyez Display

The brand's display face: Archivo, made monoline like the wordmark, with the wordmark's own O Y E Z
and its round full stop. `OYEZ.` typed in it at the brand's tracking (-4.5%) is the wordmark, within
a tenth of a unit on a cap of 100. Titles are set in its capitals; its lowercase is for a statement in
sentence case.

![specimen](specimen.png)

## How it is made

`build.py` goes from Archivo's variable font (downloaded at a pinned commit, checked by hash) to
`OyezDisplay.otf` and `OyezDisplay.woff2`. No hand edits: change a rule, run it again.

1. **Archivo where it meets the mark:** weight 810, width 92. There its stems are 26 on a cap of
   100, as the wordmark's, and its E, Y and Z are within two units of the mark's widths. (Archivo 900
   is 32 to the stem and 10% wider: the mark's letters looked light and narrow beside it.)
2. **Monoline:** Archivo's horizontals are thinner than its stems (20 against 26); the wordmark's are
   the same. Every glyph is thickened vertically, then scaled back to the cap height, so stems stay
   26 and bars become 26: each edge moves up or down, away from the ink, and each point goes where
   its two moved edges meet (FreeType's emboldening, vertical only). A diagonal keeps its corner on
   the baseline and the cap, and rounds and counters stay smooth. Where that would close white
   Archivo leaves open (a 6's terminal over its bowl, the bars of ¥ and €, the plus over the bar of
   ±), the edges facing it grow less, so it keeps at least 5 units (`KEEP_WHITE`). The figures grow
   half as much (`FIGURE_GROWTH`): narrow and mostly horizontals, at full growth they came out 6%
   darker than the capitals, where Archivo's are a little lighter. S, s, $, §, & % ° @ ¤, 3 6 8 9,
   a e g, ß and ẞ are grown every way at once instead (`OFFSET`, 8 units: each edge pushed out
   along its normal, corners kept square), then scaled back into Archivo's box: thickening only up
   and down flattened their diagonal spines and narrow bays into slots and points and squeezed
   their small counters into lenses; an offset keeps Archivo's curves. $'s bar
   stops at its S, above and below, as Archivo 900 draws it, rather than crossing its bays. Small
   forms (superiors, the fractions' figures, ª º ™) grow in proportion to their size and are
   scaled back into their own height. The accents are Archivo's own, unthickened, where Archivo
   puts them: swept with their letter they grew onto it (a gap of one unit over the cap) and turned
   heavy.
3. **The wordmark's letters:** O Y E Z and the full stop are read from
   `assets/Logos/oyez-wordmark-night.svg` itself.
4. **What follows from them:** C is the O's ring opened by a level slit as tall as F's gap (16);
   G is Archivo's (its bar, its straight side down to the spur, its slit, its width) around a bowl a
   little rounder than Archivo's, to recall the O (`G_ROUND`, 0.64: a circle is 0.55, Archivo about
   0.70); Q is the O with a tail on a line from its centre, from the counter's edge to a
   level cut on the baseline (only the comma goes under it; `Q_FOOT`); F is the E without its bottom bar, its middle bar a little lower than E's (32 against 37);
   Ø and Œ are built from the O and the E; the accented capitals carry the new letters.
   ⌘, which Archivo lacks ("⌘-click everything"), is drawn here: a square whose sides curl into four
   loops, lighter than the letters (`COMMAND_T`, 16) so its counters stay open, spaced as the O.
   **The lowercase** is Archivo's, made monoline as the capitals are, but half the way
   (`LOWERCASE_GROWTH`): its counters are small, and thickening only up and down pinches them first.
   o is a true ring on the baseline and the x-height, as the O is, its stroke the lowercase stem's; c
   is that ring opened by C's slit; ø (its slash lighter, `SLASH_LC`) and œ follow. The dots of i
   and j are as wide as the stem (`LOWERCASE_DOT`) and keep Archivo's gap to it, as the accents
   keep theirs to their letters.
5. **Round dots everywhere:** every square dot (full stop, colon, ! ? ¡ ¿, the ellipsis, ·, the
   accents' dots) becomes a circle, sized by the same ratio as the full stop. The comma is the full
   stop with a tail (two tangents to a level cut), and the quotes, the semicolon and the comma
   accents below (Ģ Ķ Ļ Ņ Ŗ Ș Ț, and their lowercase) are made from it.
6. **Spacing:** Archivo's. Every glyph keeps the room Archivo's leaves: its side bearing moves by
   the difference in white each holds inside that side (averaged over the cap height, up to 15 units
   deep, `WHITE_DEPTH`), so the round O sits closer than Archivo's squarish one, the dense E further, and a round
   whose shoulders thickening filled (B, S, the figures) or a diagonal whose feet it spread (K, X)
   no closer than Archivo's. Tabular figures, the fractions' figures and the math signs keep
   Archivo's widths.
   Four pairs (OY, YE, EZ, Z.) land `OYEZ.` on the mark. The brand's -4.5% tracking closes some pairs
   up entirely (Archivo 900's too: TT's bars, AA's feet, LX), so a last pass kerns every pair of
   letters and digits apart, at the tracking it is set at (-4.5%, or a statement's -2% once a
   lowercase letter is in the pair): edges facing each other in parallel (two bars, two diagonals)
   at least 4 units, anything else at least 1, so rounds keep their tight optical spacing. The word
   space is a third of the O.
   Hyphens, dashes, ¡ and ¿ sit on the lowercase's height; the `case` feature raises them to the
   capitals' (oyez-site turns it on for every title).

Every outline is stored clean: overlaps merged, wound as PostScript wants, a point at each curve's
extremes, on whole units, without the slivers and zero-length segments rounding leaves.

The build ends with two checks: every glyph has as many pieces and counters as Archivo's (nothing
closed, no accent joined to its letter), and `OYEZ.` set in the font matches the SVG, position and
outline, within one unit.

```sh
uv run build.py      # the font, OFL.txt, and the checks
uv run specimen.py   # specimen.html and specimen.png (headless Chrome)
uv run proof.py      # proof.html and proof/*.png: the proof against Archivo
```

## The proof

`proof.py` proofs the font as built against Archivo 900, the way a type designer does: both at the
same cap height and the brand's tracking, on night and on bone. Every title on the site (read from
oyez-site's built pages, `--site` or beside this repo; kept in `proof-titles.json`), the spacing
strings (`HHxHH OOxOO HOxOH`), every pair of capitals, words of common letter pairs, pangrams, the
squint and upside-down tests, a waterfall, the accents, and the same measured: each glyph's ink over
its width, and the white each side and each pair holds against Archivo's. Then fontspector
(`cargo install fontspector`), each of its findings either to fix or said why it does not apply.

## What it holds

Capitals and lowercase (Latin-1, Latin Extended-A, and the rest of Google Fonts' Latin Core but its
combining accents), digits, punctuation, € £ $ © ® ™, arrows and ⌘: 396 glyphs, 29 KB as woff2.
Titles are set in capitals; the lowercase is for a statement in sentence case, at -2% (David,
12 December 2026: it was left out until then, to make misuse impossible). `ss01` ("Archivo's C G Q F")
switches C G Q F back to Archivo's own (made monoline), for comparing.

## Licence

Archivo is under the SIL Open Font License 1.1 and declares no Reserved Font Name. Oyez Display is a
modified version, so it is under the OFL too (`OFL.txt`: Archivo's copyright, ours, the licence):
free to use, embed and serve as a web font, not to be sold on its own. Anyone may reuse the font
file under the OFL; the name and the mark are protected as trademarks, not by keeping the letters
secret. What is made with it (the logo, images, the film, outlined SVGs) is ours, outside the OFL.
