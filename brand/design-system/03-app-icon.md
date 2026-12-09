# App icon

![The Cell app icon](/_blob/3620c5257ae0f3642adf79fa7d3864ad)

A matte graphite object with six positions and one raised bone dot. It keeps the best idea of the earlier Grille icon (one point among quiet ones, a Braun-grade object) and drops the speaker grille and the gloss.

## Sizes

Each small size is drawn on its own pixel grid, not scaled down:

| Size | Drawing |
|---|---|
| 1024, 512, 256 | The vector master: body 824 on Apple's macOS grid, radius 185, a soft shadow inside the canvas, recessed pits, a raised dot with a highlight |
| 128 | Hand-placed: pits on whole pixels, the dot with a one-pixel shadow |
| 64 | Hand-placed: flat pits, the dot with a half-pixel shadow |
| 32 | Pits 4 px across, the raised dot 5 px |
| 16 | The raised dot 3 × 3 px in bone; pits as 2 × 2 px marks, barely darker than the body |

`AppIcon.iconset` in the delivered files holds every size under Apple's names; build the `.icns` on a Mac with `iconutil -c icns AppIcon.iconset`.

## macOS appearances

For macOS Tahoe, build a layered icon in Icon Composer from the three flat layers (`layer-1-background.svg`, `layer-2-pits.svg`, `layer-3-dot.svg`, all on the full 1024 canvas). Let Icon Composer add the glass and lighting; the layers stay flat. Dark appearance: body `#18191C` to `#0F1012`, same dot. Clear and tinted: the dot is the lightest layer, so it stays the one point that reads.

## Rules

- The icon never changes with agents' state, and its dot is never lime.
- The Dock badge counts what waits on you; the icon itself says nothing about state.
