# Volume

The brand is loud where its job is to be noticed, and silent where the person is working. The rules are the same at every level; only the volume changes.

| Volume | Where | What's allowed | Its job |
| --- | --- | --- | --- |
| **Loud** | Website hero and sections, launch posts, the 30-second film, social cards, stickers | `display-xl`/`display-l` capitals, full-bleed type, the box large, bone cards | Get noticed, get picked |
| **Medium** | GitHub README, the top of `oyez --help` | The box or the terminal banner once, then plain mono | Be recognised, like a sign on the front door |
| **Quiet** | App icon, the weekly "what you shipped" card, the About window | A small box as a sign-off. The work is the hero | Sign off |
| **Silent** | The app window, everyday command output | Product tokens only. No wordmark, no capitals, no Archivo | Get out of the way |

## The four feelings

The site, the film and launch posts tell the same story in four parts. The brand stays quiet through the work and comes back for the part people want to show off.

1. **Anxiety**, "Which tab was it?": silent. The film shows the mess with no brand at all.
2. **Relief**, "Every agent. One glance.": silent. One dot says where you are needed.
3. **Confidence**, "Push without the flinch.": quiet. Checks pass, the task moves on, nothing celebrates for you.
4. **Pride**, "Look at what you shipped.": loud. A week of finished work, posted on the bone card with the box on it.

## Building the website (loud)

- Ground `night`, type `bone`. Headlines in `display-*`, capitals, set big and allowed to fill the width. Body copy in `brand-body` mono.
- Open each section with a 2px `bone` rule (`rule-brand`) and a short mono label in capitals.
- Nav: the box at small size on the left; on the right a text link, then the one solid `act` button, **Download for Mac**.
- Show the real product right under the headline, at its true colours. Product screens keep their own tokens even when they sit on a brand page.
- Motion: none of its own. The brand cuts; it doesn't animate. The only moving thing on the page is the product's `working` dot, breathing on its 2.4-second cycle wherever a real agent is shown working.

## Building the app (silent)

- Use only the product tokens and the `Product` type styles. If a new screen needs something they don't cover, copy what the existing screens do, then ask, before inventing anything.
- The status line at the bottom of the window (`2 agents working · 1 waiting on you`) is the product's voice: plain, counted, lowercase.
- Empty states say what is true and stop: "Nothing waiting on you." No slogans, no illustrations.
