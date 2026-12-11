# OYEZ.

**Loud brand. Quiet tool.** oyez is a native Mac workspace for developers who run several AI coding agents at once. This system has two layers that look nothing alike, and the first thing to decide on any job is which one you are in.

| Layer | Where | How it looks |
| --- | --- | --- |
| **Brand** | the website, launch posts, the film, social cards, stickers, the README, the top of `oyez --help` | Night and bone. Archivo Black capitals that shout, JetBrains Mono for every other word. The box. Square corners. |
| **Product** | the app window, everyday command output | Night ground, JetBrains Mono only, two sizes, two weights, two tones. Hairlines, never boxes. Nothing filled but the status dots. No wordmark, no capitals, no Archivo. |

The bridge between them is one rule: **one filled shape**. Outside, the box is the only solid shape and everything else is type. Inside, the dot is the only solid shape and everything else is hairlines and mono.

## Before you build anything

1. **Name the layer.** A landing page is Brand. A settings screen is Product. An About window or the weekly "what you shipped" card is Brand at low volume (see `volume.md`).
2. **Read `volume.md`** for how loud this surface may be, and `voice.md` before writing any copy.
3. **Use the real product.** Show real screens as they are. No invented UI, no laptop or device frames, no stock photography, no illustrations of agents or robots.
4. **No emoji, anywhere.** Reach for type, a glyph, a dot or a hairline.

## Colour

Two brand colours: `night` #0E0F13 and `bone` #ECE8DF. That's the whole palette.

Four colours belong to the product and each means one thing only. Use them only with their meaning, never as decoration or as a brand colour:

- `working` #C9FF3B: an agent is working. Only ever on a dot.
- `act` #7C9CFF: you can act (an agent waiting on you, a button, a link). On the site the one solid blue is the **Download for Mac** button, with `night` text on it (7.4:1).
- `failure` #FF7A6B: failure, danger, something destructive.
- `automation` #AE88BA: something the person's own files run for them.

The product's own tokens (`ground`, `hairline`, `row-selected`, `text`, `text-muted` and the rest) were measured from screenshots of the current app. They match what ships today. Confirm them against the app's code before treating them as final. `text-faint` is about 3.9:1 on the ground, below 4.5:1, so it is flagged.

## Type

Two families, both free under the OFL, loaded from Google Fonts:

- **Archivo**, weight 900, capitals only, tracking −4.5%, line height 0.86–0.92 (`display-*` styles). For anything said out loud: headlines, the film's cards, stickers. **Brand layer only.** Never lowercase, never for body text, never inside the app.
- **JetBrains Mono** for every other word. On the site that includes body copy (`brand-body`, `brand-lede`) and labels (`brand-label`, in capitals with +4% tracking). In the product it is the only face (`ui` 14px, `ui-sm` 12px, `doc-h1` 20px, regular and bold). The product sizes were measured from screenshots; confirm in code.

## The marks (`assets/logos/`)

- **The box** (`oyez-box-bone.svg`, `oyez-box-night.svg`) is the primary logo: the wordmark knocked out of a solid slab. Padding is fixed: half the letter height at the sides, about a third above and below. Never rounded, outlined, rotated (stickers aside), recoloured, or set on a busy image.
- **The wordmark** (`oyez-wordmark-bone.svg`, `oyez-wordmark-night.svg`) is for places the box can't sit, such as over a full-bleed screenshot or in motion. It is custom-drawn, not a font, so never retype it. Its full stop is always the wordmark's own colour, never a meaning colour.
- **O.** (`oyez-monogram-bone.svg`) is for avatars and tiny spaces.
- **App icon** (`oyez-app-icon-1024.svg`) is a bone slab with a black O. It never changes with agent state; the Dock badge counts the agents waiting. This SVG is a working master; the final one will be drawn on Apple's macOS icon grid with hand-tuned 16 and 32 px sizes.
- Minimum sizes: the box at 64px wide on screen, the wordmark at 48px wide, the O. at 16px.

## Writing the name

In running text, always **oyez**, lowercase, the same as the command. **OYEZ.** in capitals with the full stop appears only as the wordmark and in the terminal banner. Say it "oh-YAY". Never write Oyez, OYEZ without the full stop, or "the oyez app".

## The terminal (`assets/terminal/`)

The box also exists as plain text. `banner-80.txt` is the full-width slab printed at the top of `oyez --help`. It is made of four characters (█ ▀ ▄ and space) and prints in the terminal's own text colour, or in `bone` when true colour is on. `banner-40.txt` is for windows under 80 columns. Below 40 columns, or with `TERM=dumb`, print ` OYEZ. ` in reverse video (`ESC[7m`), or just `OYEZ. 1.0.0`. The banner prints on `--help` only, never on every command.

## Never

- Sparkles, glowing gradients, purple-to-blue washes, robots, neural-net imagery, mascots. If it could be mistaken for any other AI tool launched this year, it's wrong.
- Anything medieval, heraldic or legal: town criers, bells, scrolls, parchment, gavels, courtrooms.
- A lime app icon, or any meaning colour used to decorate.
- Archivo, capitals or the box inside the app window.
- Copy that flatters the AI. The person decides; the agents are the hands.

## This folder

- `README.md` (start here), `volume.md`, `voice.md`: the rules.
- `tokens.json`: every token with a usage note. `tokens.css`: the same tokens as CSS custom properties, plus the Google Fonts import.
- `assets/logos/`: outlined SVG masters, plus 2400 px PNGs for places that can't take SVG.
- `assets/terminal/`: the 80- and 40-column banners as plain text, and `oyez-banner.sh`, which prints the top of `--help` the way the README describes.
