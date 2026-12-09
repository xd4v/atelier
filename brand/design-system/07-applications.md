# Applications

![The default social card](/_blob/ae795e28eb3ab907ed19baf4ac2be3bb)

| Where | What | File |
|---|---|---|
| Landing page | Dark, the product's ground, the horizontal lockup in the nav, the board live below the headline: two dots breathe lime, one waits in blue. The one blue is the download button | `launch/web/hero.html` in the delivered files |
| Social (X, Bluesky, Open Graph) | 1200 × 630: the default card with the icon; the status card with the live line; the weekly card on bone, filled from the done timeline | `og-default`, `og-status`, `og-week-template` |
| Hacker News | No image: the name, lowercase, in the title. "Show HN: Atelier, a native Mac workspace for running coding agents in parallel" | |
| GitHub | README header in a `<picture>` with dark and light sources; the cell on night as the organisation avatar | `readme-header-dark`, `readme-header-light`, `org-avatar-500` |
| Favicon | The 16 and 32 px icon masters, an SVG that adapts, apple-touch and manifest icons | `favicon.svg`, `apple-touch-icon.png`, `icon-192.png`, `icon-512.png` |
| Terminal | Two lines at the top of `atl --help`: `⠁ atelier 0.9.0` and the description, dimmed. The braille spinner while waiting, resting on `⠁` when done | `launch/terminal` in the delivered files |
| The film (30 s, no voice) | Ends on the done timeline, then the end card: the stacked lockup on night; the cell's spinner settles on dot 1 | |

README header markup:

```html
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="readme-header-dark-1280x320.png">
  <img alt="atelier" src="readme-header-light-1280x320.png">
</picture>
```
