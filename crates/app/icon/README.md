# oyez app icon: the box

The box made into an object: a bone slab with a black `O.` (decisions.md §2). The brand's master
and its rules are in [`brand/oyez/`](../../../brand/oyez/README.md); this folder is what the app
ships.

## Files

- `AppIcon.icns`: the bundle icon, compiled into the binary for the Dock (`src/dock_icon.rs`). Point `CFBundleIconFile` at it.
- `AppIcon.iconset/`: the same icon as Apple's 10 standard PNGs, to rebuild the `.icns` on a Mac:
  `iconutil -c icns AppIcon.iconset -o AppIcon.icns`.

## Grid

- 1024 × 1024 canvas, body 824 × 824, corner radius 185 (Apple's macOS icon grid). Vector master: `brand/oyez/assets/Logos/oyez-app-icon-1024.svg`.
- Every size is rendered from that master (`rsvg-convert -w <px> -h <px>`), the 16 and 32 px too:
  the studio's hand-tuned small sizes and the inverted dark appearance are still to come
  (`brand/studio-brief.md`), and replace these when they do.
- The slab is bone `#ECE8DF`, the `O.` night `#0E0F13`, never lime: the icon never changes with agents' state (decisions.md §2).
