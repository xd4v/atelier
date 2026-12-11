# Atelier brand files: Cell (retired)

> **Retired on 11 December 2026** with the name (David): the product is now oyez, and its identity
> is "the box", direction B (`direction-b/`, and `positioning.md` §8). These files stay as they are
> until the studio's replace them (`studio-brief.md`); the app still ships Cell's icon until then.
> Use nothing here for anything new.

Production files for the Cell identity. The rules live in the Atelier design system (decisions.md §2 and §16); what Atelier says and how it sounds, in `positioning.md` at the repo's root; this folder is what you ship.

## logo/
- `svg/` the cell, the redrawn wordmark, horizontal and stacked lockups and the name in braille, in four colourways: `bone` (on night, default), `night` (on bone or paper), `white` and `black` (one colour).
- `png/` 2400 px exports of the bone and night versions.
- Never retype the wordmark: the i's dot is round and sits on the raised dot's line, and the spacing is adjusted by hand.

## icon/
- `svg/cell-1024.svg` the vector master (macOS grid: body 824, radius 185). `cell-128`, `-64`, `-32`, `-16` are drawn on their own pixel grids.
- `png/` every size, each from its own master up to 128.
- The app's own copy, `AppIcon.iconset/` (Apple's file names) and the `AppIcon.icns` made from it, lives in [`crates/app/icon/`](../crates/app/icon/README.md).
- `layers/` three flat 1024 layers for Icon Composer (macOS Tahoe's layered icons): background, pits, dot.
- `appearances/` previews of the default, dark and monochrome renderings.
- The dot is bone, never lime: the icon cannot change with agents' state.

## launch/
- `web/hero.html` the landing hero, self-contained, live breathing dots, one blue button.
- `social/` 1200 x 630 cards: default, status, and the weekly template on bone.
- `github/` README headers (dark and light, use in a `<picture>`), the organisation avatar.
- `favicon/` `favicon.ico` (16, 32, 48), `favicon.svg`, apple-touch and manifest icons, `site.webmanifest`, `head-snippet.html`.
- `terminal/` the `atl --help` banner, plain and true-colour, with the rules for spinners and states.

## Fonts
Archivo and JetBrains Mono, both under the SIL Open Font License, from Google Fonts.
