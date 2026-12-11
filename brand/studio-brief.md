# oyez: brief for the studio

From David Baussart, founder · [date] · Confidential: the name is not public yet.

oyez is a native Mac app for developers who run several AI coding agents at once. We have chosen
its name and the direction of its identity. We are looking for a studio to **finish the identity**
and **build the design system** that carries it across everything outside the product: the site,
launch posts, the film, social, the README, stickers. This brief says what oyez is, the one rule
the brand lives by, what is already decided, what is yours, what we need delivered, the budget and
the schedule.

The product was called Atelier until December 2026. Some attached files still use that name.

---

## 1. The ask, in short

- **Part A: the identity, finished.** Our direction, "the box" (section 6), drawn properly:
  the wordmark, the box, the small mark, the app icon at every size, the terminal banner, and
  every production file.
- **Part B: the design system for the outside.** The rules, type scale, grid, components and
  templates that make every loud surface (section 5) look like one brand, built so that we can
  build the site and the rest from it ourselves.
- **Budget:** USD 14,500 is our figure for both parts. If both parts do not fit, quote them
  separately and tell us what Part B would cost done properly. We would rather pay more for a
  system that holds than get a thin one (section 13).
- **Schedule:** about eight weeks from kickoff to final files (section 12).

We are not asking for new directions. If you see something in ours that would be better done
another way, argue it once, early, with a drawing.

---

## 2. oyez in one paragraph

oyez is a native Mac workspace for running coding agents (Claude Code, Codex and others). Each
piece of work is a **task**, a markdown file on a board. Opening a task opens its **space**: real
terminals where the agents work in plain sight, and the task's own copy of the code. One small
dot, the same on every screen, says whether each agent is **working** or **waiting on you**. The
line at the bottom of the window, `2 agents working · 1 waiting on you`, sums up the product. You
review the work, your own checks run, and the task moves on. Everything is plain files in your
own git repository.

oyez has no AI of its own: no model, no account, no tracking. You bring the agents; you decide
when the work is done. It is free for individuals.

## 3. The insight

> **Agents got fast. Your attention didn't.**

Someone running five coding agents is no longer limited by how fast code gets written. They are
limited by noticing things: which agent finished, which one has been asking for permission for
twelve minutes in a terminal tab nobody has looked at. An agent waiting on you is doing nothing,
and nothing tells you. oyez makes that impossible to miss.

The site's headline: **Never leave an agent waiting.** Its closing line: **Your agents work.
You decide.**

## 4. The name

**oyez** (said "oh-YAY") is the call a court crier makes before an announcement: "hear ye,
listen". It comes into English from Anglo-Norman French, the old command form of _ouïr_, to hear.
It is the sound of something calling for your attention, which is what the product does.

- **How it is written:** `oyez`, lowercase, wherever it is written as a word: running text, the
  app's name, the command a developer types, a Hacker News title. `OYEZ.`, in capitals with its
  full stop, only as the wordmark and in the terminal banner. Never "Oyez", never OYEZ without its
  full stop.
- **Help people say it.** Some will read "oh-yez". If the system can teach "oh-yay" without a
  phonetic footnote, good.
- **No town criers.** Nothing medieval, heraldic or legal: no bells, scrolls, parchment, gavels or
  courtrooms. One namesake to stay clear of: oyez.org, an archive of the US Supreme Court's
  hearings.

---

## 5. The rule the brand lives by: a loud brand, a quiet tool

**The brand is loud outside the product and silent inside it.** The box is the cover; the product
is the pages. A Supreme box logo works because the tee under it is just a very good tee; VICE had
a loud cover and long, quiet reporting inside. Using oyez, you are not using a loud tool: you are
using a quiet tool from a loud brand, and that is why it feels cool.

| Volume | Where                                                              | Its job                                | What it may use                                                       |
| ------ | ------------------------------------------------------------------ | -------------------------------------- | --------------------------------------------------------------------- |
| Loud   | the site, launch posts, the film, social cards, stickers           | get noticed, get picked                | the box, display capitals, the whole width                            |
| Medium | the README, the `oyez --help` banner                               | be recognised, like the sign on a door | the box once, at the top; printed only when someone asks for it       |
| Quiet  | the app icon, the About window, the weekly "what you shipped" card | sign off; the work is the hero         | the box small, or `O.`; on the weekly card, the person's work set big |
| Silent | the app window, everyday command output                            | get out of the way                     | the product's own monospace, hairlines and dots; no logo, no capitals |

Three more rules come with it:

- **One filled shape on each side.** Outside, the only filled shapes are the box and the one blue
  button (the download button). Inside the app, the status dots and one blue button a screen.
  Someone who has seen the box recognises the same restraint in the app, with no logo on screen.
- **Shout about the situation, never at the person.** Big capitals state a point of view ("Never
  leave an agent waiting."), never an order to click or a claim about the reader.
- **The loud moments are the ones people choose to share:** a sticker on a laptop, a `--help`
  screenshot sent to a colleague, the weekly card posted on X.

Your work is the outside (Loud and Medium) and the Quiet surfaces. The app window is not in scope:
its visual system is fixed and stays silent.

## 6. What is decided: direction B, "the box"

It is attached as a working system (`brand/oyez/`): its rules (`README.md`, `volume.md`,
`voice.md`), tokens (`tokens.json`, `tokens.css`), working masters of the box, the wordmark, `O.`
and the icon as outlined SVG (`assets/Logos/`), the banner as text (`assets/Terminal/`), five
boards (`boards/`, with a note on where our documents override them) and the HTML they were made
from (`creative-work/`). It is a strong start, not finished work.

- **The wordmark:** `OYEZ.` in Archivo at its blackest weight, in capitals, tight. Its full stop
  is round, and it matters: it is the product's dot at rest, bone because nothing is working. In
  the app the same dot turns lime when an agent works, blue when it waits on you.
- **The box:** the wordmark knocked out of a solid slab. Bone on night by default, night on bone
  for light grounds. Padding today: half the letter height at the sides, a third above and below.
- **`O.`** for small spaces, open or boxed: favicon, avatar, the app icon.
- **The app icon:** the box made into an object, a bone slab with a black `O.`, inverted in the
  dark appearance. Never lime, never changes with what the agents do.
- **Two colours:** night `#0E0F13` and bone `#ECE8DF`. Nothing else is the brand's (section 8).
- **Two typefaces, one shouts, one types:** Archivo at its blackest, in capitals, tight (about
  -4.5% tracking, leading 0.88) for anything said out loud; JetBrains Mono for every other word,
  body text included. Both are free (SIL Open Font License).
- **The terminal banner:** `oyez --help` prints the box in block characters (`█ ▀ ▄` and space,
  two square pixels a character cell) across 80 columns, in the terminal's own text colour. Under
  80 columns a 40-column box; narrower, or on a dumb terminal, the box in reverse video or the
  words alone. Only on `--help`.
- **Motion:** it does not move, it cuts. Hard cuts and linear slides, nothing loops. The only
  thing that breathes is the product's working dot.

**What we want from you on it:** take our working masters to finished. The wordmark was drawn from
Archivo Black by us; it needs a designer's hand (the O's roundness against the straight letters, the spacing of
Y, E and Z, the full stop's size and position, the box's proportions at every size). The icon
needs drawing for the Dock at each size. The banner needs a pixel drawing that holds in real
terminals.

## 7. The reference: VICELAND, by Gretel

https://gretelny.com/viceland

The outside takes its thinking from Gretel's 2016 identity for VICELAND, not its look:

- **The unbrand:** "an exposed structure, a functional language free of decoration", an objective
  frame for the content. Our content is the product, shown as it is.
- **Plain words stated as fact:** "It's a TV channel." Ours: a native Mac workspace for running
  coding agents.
- **Type as the structure:** words set big, in capitals, across the full width, stacked,
  repeated. The product's own words (`waiting on you`, `2 agents working`) can carry a layout.
- **Monochrome, so that colour means something:** our colours belong to the product (section 8).
- **Unmotion:** "hard cuts and linear slides".

What we leave behind: VICELAND's provocation and swearing (oyez is blunt and calm: the type is
loud, the voice never is), its white ground (we are dark first), its photography of people (we
frame the product). If a piece could be mistaken for VICELAND, it has gone too far.

## 8. What cannot change

1. **The four meaning colours.** In the product each colour means one thing, and the product
   depends on people learning that language at a glance. The brand may show them only with their
   meaning, never as decoration.

   | Colour | Value     | Means, and only means                                     |
   | ------ | --------- | --------------------------------------------------------- |
   | lime   | `#C9FF3B` | an agent is working                                       |
   | blue   | `#7C9CFF` | you can act (an agent waiting on you, a button, a link)   |
   | coral  | `#FF7A6B` | failure, danger, something destructive                    |
   | violet | `#AE88BA` | automation: something the person's own files run for them |

   On the site, the one solid blue is the download button (dark text on it), and lime appears
   only on a dot that shows an agent working.

2. **The app's own interface** (JetBrains Mono only, two sizes, two weights, two tones,
   hairlines, dots) is fixed and out of scope.
3. **Dark first.** Bone grounds for the box, the weekly card, the social card and print.
4. **No emoji, no exclamation marks, no em dashes**, anywhere.
5. **Show the real product.** No invented screens, no laptop frames, no stock photography, no
   sparkles, robots, neural nets or glowing gradients.
6. **Free fonts.** Archivo and JetBrains Mono, unless you argue for another face; then say what
   its licence costs for desktop, web and use inside a Mac app.

## 9. Who it is for

Developers who already use AI coding agents in the terminal every day and pay for them
themselves; who run two or more at once and have lost one in a stack of tabs; who notice a
dropped frame, have opinions about fonts, use tools like Ghostty, Zed and Linear; and who leave at
the first marketing adjective. The brand has to earn their respect. Not for: people who want
agents running unseen in the cloud, teams who want a project tracker, Windows users.

## 10. The story the outside tells

Four feelings, each with its title: **Anxiety** ("Which tab was it?": nine tabs, one agent asking
for permission since lunch), **Relief** ("Every agent. One glance."), **Confidence** ("Push
without the flinch."), **Pride** ("Look at what you shipped.": a week of finished work, laid out
by day). Then the close: **Your agents work. You decide.**

On the site, all four are told loud, the product drawn under each title. In the film, the first
three carry no brand; it cuts to the box at the end. In the product, only pride comes back at full
volume, on the weekly card, and there the person's work is what is set big.

---

## 11. Deliverables

### Part A: the identity, finished

- **Wordmark and box:** `OYEZ.` drawn, the box and its proportions at large and small sizes, `O.`
  open and boxed. Four colourways (bone on night, night on bone, one-colour white, one-colour
  black). Outlined SVG and 2400 px PNG.
- **App icon:** a vector master on Apple's macOS grid; the 16, 32, 64 and 128 px sizes each drawn
  on its own pixel grid, not scaled; every size Apple's iconset asks for; flat layers for macOS
  Tahoe's Icon Composer; checked in the default, dark, clear and tinted appearances.
- **Favicons:** ICO (16, 32, 48), SVG, apple-touch and web manifest icons.
- **The terminal banner:** the 80- and 40-column boxes as plain text, with the true-colour
  version, checked in Terminal.app, iTerm2, Ghostty and kitty at their default settings (block
  characters can show gaps between rows where line spacing is added: tell us where it breaks).
- **GitHub:** README headers 1280 × 320 (dark and light), the organisation avatar, the repository
  social preview.
- **Stickers:** a sheet, print-ready, from the boards' set.

### Part B: the design system for the outside

- **Foundations:** the type scale for both faces (display capitals and mono, sizes, tracking,
  leading, from a 375 px phone to a 1440 px screen), the grid, spacing, the hairline, the two
  colours and how the meaning colours enter, as named tokens we can turn into CSS custom
  properties.
- **The site:** the landing page designed at 1440 and 375 px, every section of our copy (attached:
  the page's copy, section by section), and the components it is made of: navigation, hero, the
  download button and its command line (`brew install --cask oyez`), a section title, the frame
  that holds a drawing of the product, FAQ, footer. We build the site ourselves (Astro, plain
  CSS, no framework): we need the design and the rules, not code.
- **Templates:** social cards (default, a headline card, the weekly "what you shipped" card,
  filled from a person's week), a launch post image, the film's title and end cards.
- **Motion:** the cuts and slides, as timings and rules we can build.
- **The guide:** one document for both parts: the volume rule and what each volume may use,
  clear space, minimum sizes, colourways, type, motion, and what never to do. A PDF is fine.
- **Source files:** a Figma library (components, styles, variables) for everything above.

## 12. Schedule

Proposed; please tell us what works for your studio.

| When       | What                                                                        |
| ---------- | --------------------------------------------------------------------------- |
| Week 0     | Kickoff call: this brief, your questions                                    |
| Week 2     | Part A drawn: the wordmark, the box, the icon at 1024 and 16 px, the banner |
| Week 3     | Our feedback; Part B's foundations shown on the hero and two sections       |
| Weeks 4, 5 | Part A refined (two rounds); Part B across the whole page and the templates |
| Week 6     | Part B reviewed: one round                                                  |
| Week 8     | Final files and the guide                                                   |

I work from Europe (Central European Time), six hours ahead of New York. Calls in your morning
suit me best. Written feedback comes in one consolidated document per round, from me alone.

## 13. Budget, rights and files

- **USD 14,500 for Parts A and B.** If that does not cover both as written, quote each part, say
  what you would cut to fit, and what Part B costs without the cuts. Tell us before we start,
  rather than during.
- **Rights:** on final payment, all rights in the identity, the system, their files and sources
  are assigned to us, with no reuse of their distinctive elements for another client. You may
  show the work once oyez has launched publicly.
- **Trademark:** we run our own clearance on the name and the mark. Tell us if anything you find
  while working looks close to an existing mark.
- **Confidentiality:** the name is not public. Please do not show it, or the work, outside the
  studio until we launch.

## 14. How we will judge the work

In order:

1. Is each piece at the right volume for where it is?
2. Does it make the dot, an agent working or waiting on you, more felt?
3. Does the box pop at a glance, the way VICE does?
4. Would a developer who hates marketing respect it?
5. Does it hold at 16 px, in the Dock and in a browser tab?
6. Will it still feel right in five years, when "AI" is no longer the selling point?

## 15. Attached

- `brand/oyez/`: our working system for the box: rules, tokens, SVG masters, the terminal banner,
  the five boards (overview, identity, terminal, applied, volume) with the notes that correct
  them, and the boards' HTML.
- The page's copy, section by section.
- Screenshots of the product, as designed (the app is the content the brand frames).
- The current site: https://a5r.baussart.me (temporary; it still says Atelier).
- The reference: https://gretelny.com/viceland

## 16. Before we start

In your reply, please tell us:

- whether Parts A and B fit the budget as written, and if not, each part's price and what you
  would change;
- who would work on it, and who leads;
- your schedule, and the first date you could hold the kickoff;
- any question this brief leaves you with.

Contact: David Baussart, [email].
