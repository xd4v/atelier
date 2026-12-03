# Atelier app icon: "Grille"

A matte dark body with a 5 × 5 speaker grille. One hole is a lens that lights up: it is the agent.

## Files

- `AppIcon.icns`: the bundle icon (light on, lime). Point `CFBundleIconFile` at it, or let `cargo-packager` use it.
- `AppIcon.iconset/`: the same icon as the 10 standard PNGs, if you need to rebuild the `.icns` (`iconutil -c icns AppIcon.iconset` on a Mac).
- `states/`: 1024 and 512 px PNGs for the three Dock states.
- `svg/`: vector masters for each state, plus the hand-tuned small versions (`-32pt` uses a 3 × 3 grille, `-16pt` a 2 × 2).
- `atelier-icon-1024.png`: the master, for the website and the README.

## Grid

- 1024 × 1024 canvas, body 824 × 824 at (100, 100), corner radius 185, soft drop shadow inside the margin (Apple's macOS icon grid).
- The lit lens is always the top-right hole.
- Sizes: 5 × 5 holes from 128 pt up, 3 × 3 at 32 pt, 2 × 2 at 16 pt. Choose by point size, not pixels: `16x16@2x` is the 16 pt design at 32 px.

## Dock behaviour

The lens follows the status bar. Set the Dock icon at runtime (`NSApplication.applicationIconImage`) from `states/`:

| state | when | file |
|---|---|---|
| idle | no agent running | `dock-idle-1024.png` (lens off) |
| working | at least one agent working | `dock-working-1024.png` (lime) |
| waiting | at least one agent waiting on you | `dock-waiting-1024.png` (blue, wins over lime) |

Only swap on a state change, never every frame. Colours: lime `#C9FF3B`, blue `#7C9CFF`.
