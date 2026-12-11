# Oyez Display

The brand's display face: Archivo, made monoline like the wordmark, with the wordmark's own O Y E Z
and its round full stop. `OYEZ.` typed in it at the brand's tracking (-4.5%) is the wordmark, within
a tenth of a unit on a cap of 100. Capitals only, like every brand title.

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
   the baseline and the cap, and rounds and counters stay smooth.
3. **The wordmark's letters:** O Y E Z and the full stop are read from
   `assets/Logos/oyez-wordmark-night.svg` itself.
4. **What follows from them:** C is the O's ring opened by a level slit as tall as F's gap (16);
   G is Archivo's (its bar, its straight side down to the spur, its slit, its width) around a bowl a
   little rounder than Archivo's, to recall the O (`G_ROUND`, 0.64: a circle is 0.55, Archivo about
   0.70); Q is the O with a diagonal tail cut level on the baseline (only the comma goes under
   it); F is the E without its bottom bar, its middle bar a little lower than E's (32 against 37);
   Ø and Œ are built from the O and the E; the accented capitals carry the new letters.
5. **Round dots everywhere:** every square dot (full stop, colon, ! ? ¡ ¿, the ellipsis, ·, the
   accents' dots) becomes a circle, sized by the same ratio as the full stop. The comma is the full
   stop with a tail (two tangents to a level cut), and the quotes, the semicolon and the comma
   accents below (Ģ Ķ Ļ Ņ Ŗ) are made from it.
6. **Spacing:** Archivo's. A changed glyph keeps the room Archivo's leaves: its side bearing moves
   by the difference in white each holds inside that side (averaged over the cap height, up to 20
   units deep), so the round O sits closer than Archivo's squarish one and the dense E further.
   Four pairs (OY, YE, EZ, Z.) land `OYEZ.` on the mark. The brand's -4.5% tracking closes some pairs
   up entirely (Archivo 900's too: TT's bars, AA's feet, LX), so a last pass kerns every pair of
   capitals and digits apart: edges facing each other in parallel (two bars, two diagonals) at least
   4 units, anything else at least 1, so rounds keep their tight optical spacing. The word space is
   a third of the O.
   Hyphens and dashes sit on the capitals' height.

The build ends by setting `OYEZ.` and comparing it with the SVG, position and outline; it fails if
anything is more than one unit off.

```sh
uv run build.py      # the font, OFL.txt, and the check against the wordmark
uv run specimen.py   # specimen.html and specimen.png (headless Chrome)
```

## What it holds

Capitals (Latin-1 and Latin Extended-A), digits, punctuation, € £ $ © ® ™ and arrows: 249 glyphs,
19 KB as woff2. No lowercase: the brand sets capitals only, so lowercase is left out to make misuse
impossible. `ss01` switches C G Q F back to Archivo's own (made monoline), for comparing.

## Licence

Archivo is under the SIL Open Font License 1.1 and declares no Reserved Font Name. Oyez Display is a
modified version, so it is under the OFL too (`OFL.txt`: Archivo's copyright, ours, the licence):
free to use, embed and serve as a web font, not to be sold on its own. Anyone may reuse the font
file under the OFL; the name and the mark are protected as trademarks, not by keeping the letters
secret. What is made with it (the logo, images, the film, outlined SVGs) is ours, outside the OFL.
