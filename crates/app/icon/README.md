# Atelier app icon: "Cell"

A braille cell on a night body: six pits, one raised dot in bone, dot 1, the letter a. The brand's
masters, its other sizes and its rules are in [`brand/`](../../../brand/README.md); this folder is
what the app ships.

## Files

- `AppIcon.icns`: the bundle icon, compiled into the binary for the Dock (`src/dock_icon.rs`). Point `CFBundleIconFile` at it.
- `AppIcon.iconset/`: the same icon as Apple's 10 standard PNGs, to rebuild the `.icns` on a Mac:
  `iconutil -c icns AppIcon.iconset -o AppIcon.icns`.

## Grid

- 1024 × 1024 canvas, body 824 × 824, corner radius 185 (Apple's macOS icon grid). Vector master: `brand/icon/svg/cell-1024.svg`.
- 128, 64, 32 and 16 px are drawn on their own pixel grids (`brand/icon/svg/cell-*.svg`), not scaled down.
- The dot is bone `#ECE8DF`, never lime: the icon never changes with agents' state (decisions.md §2).
