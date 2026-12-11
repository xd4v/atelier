# The box: boards, and where `brand/oyez/` differs from the docs

`brand/oyez/` is the design system for oyez's identity, direction B, "the box" (David, 11 December
2026), saved from two exports of the design tool:

- **The first** (`~/vault/oyez-design`): the rules (`README.md`, `volume.md`, `voice.md`),
  `tokens.json`, the masters with their 2400 px PNGs, the banner with `oyez-banner.sh`, and
  `creative-work/`, the HTML the boards below were made from (design references, not code; open
  the `.dc.html` files in a browser). `creative-work/the terminal-html/` is saved as
  `creative-work/terminal-html/`.
- **The second** (`~/vault/OYEZ`, the system as the tool now keeps it): `manifest.json`, `api/`
  (the generated token and logo references), `components/Cover/preview.html`, and newer
  `README.md` and `tokens.css` (each token commented, a shorthand `font` token and a class per
  type style, no Google Fonts import). Its folders are `assets/Logos/` and `assets/Terminal/`, as
  its manifest names them; its SVGs are the first's, written out differently, with the same
  shapes. It has no PNGs, no `oyez-banner.sh` and no `creative-work/`: those are kept from the
  first.

Em dashes in the generated files' headers are replaced (the repo's rule); nothing else is edited.

| Board            | What it shows                                                                                 |
| ---------------- | --------------------------------------------------------------------------------------------- |
| `1-overview.png` | the wordmark `OYEZ.`; two colours, two typefaces, one box                                     |
| `2-identity.png` | the box in its colourways, `O.` for small spaces, type, the palette, the app icon             |
| `3-terminal.png` | `oyez --help`: the box in block characters, at 80 and 40 columns, and its fallbacks           |
| `4-applied.png`  | the landing hero, the social card, the favicon, README headers, the film's end card, stickers |
| `5-volume.png`   | loud brand, quiet tool: the four volumes, one filled shape, the four feelings                 |

## Where it differs, and what holds

`positioning.md` and `decisions.md` win. Known differences, 11 December 2026:

- **One filled shape.** The extract says the box outside and the dot inside are the only filled
  shapes. The one blue button (the download button outside, a screen's main action inside, §16)
  is filled on both sides, and is the same on both.
- **The weekly card** is on bone, the work set big, the box small in a corner. The volume board
  draws it on night.
- **Confidence** happens inside the app, so it is silent, not quiet.
- **Never inside: capitals**, all of them, not only "capitals aimed at the user". An empty state
  is the app's own words, lowercase, no full stop (`no tasks yet`): `volume.md`'s "Nothing waiting
  on you.", capital and full stop, is written the way a slogan is. David to confirm the words.
- **Fonts on the site** are self-hosted, never from Google Fonts (`atelier-site`'s `CLAUDE.md`).
  The README and the cover load them from Google: the site takes the values, not the link.
- **The product's tokens** were measured from screenshots; the app's are in
  `crates/app/src/theme.rs` (§16), which wins:
  - `row-selected` `#16171D` is `SELECTED` `#16171C`.
  - `ground-sunken` `#0B0C0F` is `STRIP`.
  - `tool-ground` `#1D3027` is not the app's: it is the agent's own drawing inside a terminal.
  - `text-faint` `#6B7175` is not in the theme; the quiet greys are `IDLE_RING` `#5C5F6B` and
    `QUIET` `#4A4C55`.
  - The strong weight is 600 (`SEMIBOLD`), not 700: `ui-sm-strong` and `doc-h1` are 600.
- **Display tracking.** The README sets display type at -4.5% in capitals; the second
  `tokens.css`'s display classes set `letter-spacing: 0` and no capitals, and it dropped the
  tracking token. The README holds: `letter-spacing: -0.045em; text-transform: uppercase`.
- **The cover** (`components/Cover/preview.html`) sets a lime square and a blue one beside the
  slab as ornament. Lime and blue only ever mean their state (§8 of `positioning.md`): on a
  cover nothing is working and nothing can be acted on, so they go.
