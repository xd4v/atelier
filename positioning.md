# oyez: what it is, who it is for, what it says and how it sounds

The one place for oyez's positioning, voice and brand. Every agent and every surface (the app's
own words, the landing page, a launch post, a README) reads it first and takes its words from it.
`decisions.md` says what the product does; this says what we say about it. Where they disagree,
`decisions.md` wins and this document is wrong: fix it.

**How it stays true** (David, 11 December 2026):

- A decision that changes what the product is or says (a feature added or removed, a state, a
  word, a price, the name) changes this document in the same commit as `decisions.md`.
- A line the product left behind moves to §11, Retired, with when and why. It is never brought
  back without a decision.
- When a change here touches what the site says, a task on the `landing-page` board brings the
  site along (`oyez-site`, whose `docs/positioning.md` is only the page's copy).

`§` numbers alone (§7) are `decisions.md`'s; this document's own are written "§3 here".

**The name is oyez** (David, 11 December 2026; §8 here). It was Atelier, and `atl` its command:
both are retired (§11 here), in the app, the command, the code and the docs alike
(`docs/plans/rename-to-oyez.md`).

---

## 1. The one thing

> **Agents got fast. Your attention didn't.**

A developer running three or five coding agents is no longer limited by how fast code gets
written. They are limited by noticing: which agent finished, which one is stuck on a permission
prompt in a tab they have not looked at for ten minutes, which terminal belonged to which task.
An agent waiting on you is doing nothing, and nothing tells you.

oyez makes that impossible to miss. One dot, on every surface, says whether a task's agent is
**working** (lime) or **waiting on you** (blue). The line at the bottom of the window,
`2 agents working · 1 waiting on you`, is the product in one sentence (§1).

**The loop** is the product, and everything else earns its place by deepening it: **an agent works
visibly in a task's pane, its dot tells you everywhere whether it is working or waiting on you,
and you decide when the work is done.**

**The roles:** the person is the master who composes and decides; the agents are the many hands.
That is why the copy flatters the person's judgement, never the AI. The name is the call for your
attention when it is needed (§8 here).

---

## 2. Who it is for, and who it is not for

**For** (the first thousand users):

- Already uses Claude Code, Codex or pi in the terminal every day, and pays for it themselves.
- Runs two or more agents at once, on separate tasks, and has felt the tab hunt.
- Lives in a terminal, on a Mac, uses git without thinking about it.
- Cares how tools feel: notices a dropped frame, has opinions about fonts, uses Ghostty or Zed.
  Smells marketing at a distance and leaves.
- Works alone, or in a small team that shares a repo.

**Not for** (say so: it builds trust with the people it is for):

- Anyone who wants agents to run unseen in the cloud and hand back a pull request.
- Anyone who wants oyez to pick, start or prompt their agents for them (§3: it never does).
- Teams looking for a project tracker with sprints, estimates and reports.
- Windows users. Linux later (§13).

---

## 3. The positioning statement

For **developers who run several CLI coding agents at once** (Claude Code, Codex, pi) and lose
track of them across terminal tabs, **oyez** is a **native Mac workspace for running coding
agents** that gives every task its own space, terminals, branch and markdown file, and tells you
at a glance, everywhere, which agent is waiting on you. Unlike a terminal with tabs, it knows what
each terminal is _for_; unlike background and cloud agents, the work happens where you can see it
and step in; unlike a task tracker, the board is alive with what the agents are doing right now.

**Category:** _a workspace for running coding agents._ Not "agent orchestration" (it orchestrates
nothing: it never starts an agent or tells it what to do, §3), not "AI IDE" (it has no AI and no
editor ambitions), not "terminal" (it is one, but that sells it short).

**In one line** (title tags, a bio, a cask's description): oyez, a native Mac workspace for
running coding agents.

### What they use today, and where it breaks

| Today                                                    | What it gets right                    | Where it breaks                                                                                                 |
| -------------------------------------------------------- | ------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Terminal tabs and splits (iTerm, Ghostty, tmux)          | Fast, familiar, the agent is visible  | A tab has no purpose, no status and no memory. Finding the agent that waits means clicking through all of them. |
| Agent-aware terminals (cmux)                             | Notifications when an agent needs you | Still tabs: the work has no shape beyond the window.                                                            |
| Background and cloud agents                              | Many runs at once, nothing to watch   | You cannot see the work or steer it mid-run; you meet it as a finished diff.                                    |
| A task tracker beside the terminal (Linear, a TODO file) | The work has a shape                  | Dead: it does not know an agent is working, waiting or done. Two places to keep in sync.                        |
| Kanban tools for agents                                  | Tasks with agents attached            | Usually web-based or background-first; tasks live in their database, not your files.                            |

Whether to name any of them in public is a call per surface (the page's is L0 call 5); check
each claim against the product's current version first.

---

## 4. The pillars

Each pillar is one sentence a user would remember, then the proof, then what it is worth.

### Pillar 1. Know which agent needs you, without looking for it.

_The dot._ One 6 px dot, six meanings, the same on the sidebar, the board, a tab and the status
bar (§7): idle (a hollow ring), working (lime, breathing), waiting on you (blue), automating
(violet, breathing: your board's hooks are running), check failed (coral), done (quiet).

- `2 agents working · 1 waiting on you` at the bottom of every screen; a click goes to the one
  waiting longest.
- ⇧⌘U jumps to the next agent waiting on you, its pane focused, from anywhere.
- Away from the window, a macOS banner only when something waits on you: a permission, a
  question, a finished turn. Never for working. The Dock badge counts what waits.
- A waiting agent in a background tab still shows blue on its tab.

**Worth:** no agent sits idle because you did not notice. It should feel like relief, not a
feature list.

### Pillar 2. Every task gets its own space, and agents work in it where you can see them.

_The task is the unit of work, not the tab_ (§1). Opening a task opens its space: terminal panes,
its markdown file, a worktree on `task/<id>` for each repo it touches, set up as your `repos.yml`
says before your shell starts: dependencies installed, `.env` linked, and the ignored files the
copy still lacks named (§5).

- Agents run in real terminal panes. You type `claude`, `codex` or `pi` and use them exactly as
  you do today. oyez never starts or prompts one (§3).
- A long command an agent runs pops into its own pane after 10 seconds, with a timer, and goes
  `quiet 1m` when it stops printing: slow keeps printing, stuck goes quiet (§6).
- Close the app, come back: the layout, the folders, each agent's session and what each shell
  showed return (§6). ⇧⌘F finds what any task's terminals printed, closed spaces included.

**Worth:** five tasks in flight feel like five desks, not one desk with fifty tabs. Context lives
in the task, not in your head.

### Pillar 3. Be sure of the work before the PR exists.

_Building blocks, not a process_ (§9). oyez imposes no review ritual. It puts what you need to
judge the work in the task's space, and your board decides what moving on means.

- The agent keeps its task's status true: `ongoing` when it starts, `review` with its summary
  written into the task file's `## Implementation`, `done` when you say it is merged. You never
  drag a card to keep the board honest. The default template asks this, and the template is
  yours (§3, §10).
- A diff pane that shows only what changed **since you looked**: mark a file viewed, and the
  agent's next round shows alone. Agents work in rounds, so you review rounds, not the whole
  branch again (§9).
- Select lines and press ⌘L: your note goes to the agent's pane with the file and lines. Review is
  talking to the agent, not filing comments.
- Your board's own checks (`cargo test`, `git push`, `gh pr create`) run when a task lands in a
  column, one line each: `✓ cargo test · 41 passed`. The card moves at once and its dot breathes
  violet while they run; one that fails takes the task back where it came from, in coral, its
  output beside the agent, one ⌘L from being sent to it (§9, §11).

**Worth:** the pull request your team reads is one you already trust. GitHub stays where your
team reviews; oyez is where you decide the work is ready to go there. The diff is the pass
before the PR, never a replacement for GitHub's: David still reviews in GitHub's PR diff
(December 2026), so the checks and the agent keeping the board true lead this pillar until the
in-app diff is where he reviews. If GitHub's still reads clearer after real use, that is a fix for
the diff, not for the copy.

### Foundation A. Your board, and the way you work, are files in git.

A board is a folder; a task is a `.md` file with a few lines of frontmatter (§3, §4). oyez
changes a status by rewriting one line. It commits and syncs on its own, and says nothing while
all is well (§12).

How you work lives beside the tasks, in three more files, each opened from ⇧⌘P:

- `board.yml`: what runs when a task lands in a column, one line of YAML each (tests, push,
  `gh pr create`, a deploy, a message to your chat), and how its space is laid out (§9, §11).
- `template.md`: what a new task looks like, and what it asks of its agent (§3).
- `repos.yml`: how a task's fresh worktree gets ready before your shell starts (§5).

Every hook and setup command asks before it first runs, until you trust it; one that changes, or
arrives with a pull, asks again (§9, §5). The loop is oyez's; the rest is your hooks (§11).

**Worth:** no lock-in, no account, no database. Read it on GitHub, edit it in vim, grep it, diff
it. If oyez disappeared tomorrow you would still have every task. And oyez bends to the way
you already work, not the other way round.

### Foundation B. Works with the agents you already pay for.

Claude Code, Codex and pi connect in one click from Settings › Agents (their hooks merged into
their config, backed up first, taken out again on Disconnect). Any other CLI agent reports with
one line, `oyez status working | waiting | done`. Agents also get oyez's MCP tools and the `oyez`
CLI to manage tasks and run commands in visible panes (§6 Settings, §10).

**Worth:** bring your own agent, your own model, your own subscription. Switch agents tomorrow;
the board does not care.

### Foundation C. Fast, because it is native.

Rust, drawn on the GPU with GPUI (Zed's UI framework), terminals on `alacritty_terminal` (§13).
Measured, not claimed:

- a 1,000-task board scrolls at about 1 ms a frame (§6 Board);
- searching 10,000 task files: 124 ms to open, under 3 ms a keystroke (§6 Search);
- an 8 MB file opens in about 2 ms (§6 Space).

**Worth:** it never makes you wait, so it never gets called slow. Each number is measured again on
the release build, on a stated Mac, before it is said in public (L0 call 8).

---

## 5. What it does not do

Said plainly, on purpose. Each is true of the product (§1, §3, §11, §6).

- It doesn't run agents in the cloud. They run on your Mac, where you can see them.
- It doesn't start or prompt your agents. You do.
- It has no AI of its own. No model, no tokens, no bill from us.
- It doesn't impose a process. Your columns, your hooks, your template.
- No plugins, no git panel, no embedded browser. A column's hook is one line of YAML, and it can
  run anything.
- It doesn't need an account. Open it and point it at a folder.
- No tracking, no telemetry. Your work leaves your Mac only through your own git remote (§12;
  §14: even a crash report stays on it).

---

## 6. Price

**Free for individuals** (David, 11 December 2026): every feature, sync through your own git
remote, any number of boards and agents. No account, no card.

Nothing is said about a paid plan until there is one to say: no "teams later", no relay promised.
`decisions.md` §15 is an internal direction, never copy.

---

## 7. The voice

**Rams, with a pulse.** Less, but better. Candid like PostHog (say who it is not for, show the real
product, a dry line about the situation now and then) with oyez's restraint (no exclamation
marks, no hype, no mascots). How loud it says it depends on where it is (Volume, §8 here); what it
says, and these rules, do not.

### Rules

1. **Concrete over clever.** Name the thing: `waiting on you`, ⇧⌘U, `cargo test · 41 passed`. The
   product's own words are the best copy we have.
2. **Numbers over adjectives.** "1 ms a frame", not "blazing fast".
3. **Short sentences. Then a shorter one.**
4. **Humour is dry and aimed at the situation**, never at the user, never at the agents. One line
   per section at most. ("You have nine terminal tabs open. One of them has been asking for
   permission since lunch.")
5. **Say what it does not do.** It is the fastest way to be believed (§5 here).
6. **Possessive, not grand:** your board, your agents, your week. The person decides; the copy
   flatters their judgement, never the AI.
7. **Plain at the top, technical as it goes** (David, 11 December 2026: "think like apple.com"):
   on the page and in a post, the first lines say what it does for you in words anyone gets;
   keys, commands, file names and how it works come further down. No shortcut in a caption near
   the top.
8. **Shout about the situation, never at the person** (David, 11 December 2026). Big capitals say
   a point of view ("Never leave an agent waiting."), never an order to click or a claim about
   you. Inside the product the same thought is plain: `1 waiting on you`.
9. **The name is `oyez`, lowercase, wherever it is written as a word:** running text, the app, the
   command, the cask, a title tag, a Hacker News title. **`OYEZ.`**, in capitals with its full
   stop, only as the wordmark (the box, §8 here) and in the terminal banner. Never "Oyez", never
   OYEZ without its full stop, never "the oyez app".
10. **Headlines end with a full stop.** Outside, a loud headline is set in capitals; inside, and in
    running text, sentence case.
11. **No emoji, no em dashes, no exclamation marks.** Anywhere: the app, the page, posts, commits.

### Words

| Use                             | Never                                           |
| ------------------------------- | ----------------------------------------------- |
| task, board, space, pane, agent | workflow, swarm, fleet, teammate, copilot       |
| working, waiting on you, done   | autonomous, agentic, orchestrate                |
| review, move it on, your call   | ship 10x faster, supercharge, unleash, seamless |
| plain files, your git           | AI-powered, next-generation, revolutionary      |
| native, fast, measured numbers  | blazing, lightning, magical                     |

The nouns stay plain: boards, tasks, panes. The words are not themed (§2): no criers, no
proclamations, no "hear ye" in the copy. "Sign off" is retired (§11 here).

### In the app

The app's own words follow the same rules, and a few of its own (§6, §7, §12, §16). The app is
silent (Volume, §8 here): no capitals, no wordmark, no slogans.

- **A state is a word or two, lowercase:** `thinking`, `needs permission`, `needs you`, `done`,
  `quiet 1m`, `testing 16s`. A fact, then its action, after a middle dot:
  `no agents connected · connect`.
- **Silence when all is well.** "The sync you don't see is the good sync": the status bar speaks
  only when something is off, and passing hooks say nothing.
- **A failure says what, then why**, in coral, never only in a log:
  `Not moved to done: cargo test failed  back in review · nothing else ran`.
- **Numbers say what was done:** `freed 47 GB from 9 merged tasks' copies`,
  `pulled 2 changes · 1 task assigned to you`.
- **No "please", no "successfully", no "oops".** An empty place says what it is and the one thing
  to do: `no tasks yet`, then New task. Never a slogan.
- **Escape is never printed**; a dialog's way out is a plain Cancel (§16).

### Lines we use

- **Never leave an agent waiting.** The page's headline.
- **Agents got fast. Your attention didn't.** The insight.
- `2 agents working · 1 waiting on you`. The product in one line.
- **Terminals have no idea what they are for.**
- **If oyez disappeared tomorrow, you would still have every task.**
- **Your agents work. You decide.** The close (David, 11 December 2026): the release after the
  story, the person in charge. The opening is them waiting on you; the close is you deciding.

---

## 8. The brand

### The name

**oyez** (said "oh-YAY"; David, 11 December 2026): the call a court crier makes before an
announcement, "hear ye, listen". It came into English from Anglo-Norman French, the old command
form of _ouïr_, to hear; French speakers still know it from "oyez, oyez, braves gens". It is the
sound of something calling for your attention, which is what the product does when an agent waits
on you, and it keeps the French roots the old name had.

- **Written:** `oyez` as a word, `OYEZ.` only as the wordmark and the banner (§7 rule 9 here).
  The command and the app are both `oyez` (§2).
- **Why it replaced Atelier:** Atelier clashed with tools in the same category under the same
  metaphor (`atelier.so`, `atelier.dev`, `bipa-app/atelier`), and every plain atelier domain was
  taken (`landing-page/name-and-domain`).
- **Where it lives:** `oyez.sh`, free when checked on 11 December 2026 and not yet bought (L0 call
  1). `oyez.com` is oyez.org's, the US Supreme Court's audio archive since 1998: a namesake outside
  software. `getoyez.com` is "Oyez AI", a news tool. No developer tool, Homebrew cask, crate or
  macOS command of the name was found; the trademark search (classes 9 and 42) is a lawyer's, and
  comes before anything public.
- **Never themed:** no town criers, bells, scrolls, gavels or courtrooms, in the copy or the
  pictures. The name is a call for attention; the product is a modern, plain tool.

### Volume: a loud brand, a quiet tool

**The positioning does not change** (David, 11 December 2026): what oyez is, who it is for, what
it says and the voice it says it in are as §1 to §7 here have them. What changes is how boldly it
is said outside the product: remarkable, in the plain sense, worth remarking on.

**The brand is loud outside the product and silent inside it** (David, 11 December 2026). The box
is the cover; the product is the pages. A Supreme box logo works because the tee under it is just
a very good tee; VICE had a loud cover and long, quiet reporting inside. You are not using a loud
tool: you are using a quiet tool from a loud brand, and that is why it feels cool.

| Volume | Where                                                              | Its job                                | What it may use                                                                  |
| ------ | ------------------------------------------------------------------ | -------------------------------------- | -------------------------------------------------------------------------------- |
| Loud   | the site, launch posts, the film, social cards, stickers           | get noticed, get picked                | the box, display capitals, the whole width                                       |
| Medium | the README, `oyez --help`                                          | be recognised, like the sign on a door | the box once, at the top; printed only when someone asks for it                  |
| Quiet  | the app icon, the About window, the weekly "what you shipped" card | sign off; the work is the hero         | the box small, or the icon's `O.`; on the card, the work in big capitals, not us |
| Silent | the app window, everyday command output                            | get out of the way                     | the product's own mono, hairlines and dots. No wordmark, no capitals, no Archivo |

- **One filled shape on each side.** Outside, the only filled shapes are the box and the one blue
  button. Inside, the dots and the one blue button a screen (§16). The button is the same on both
  sides, because it is where you act. Someone who has seen the box recognises that restraint in
  the app, with no logo on screen.
- **The loud moments are the ones people choose to share:** the sticker on a laptop, a `--help`
  screenshot sent to a colleague, the weekly card posted on X. Cool comes from what people show
  others, never from the tool shouting while they work.
- **Never inside:** Archivo; capitals; the box in a toolbar or the title bar; the banner on every
  command; slogans in empty states.

### Character

- **Outside: blunt, plain, loud type.** The reference is Gretel's VICELAND (2016): "an exposed
  structure, a functional language free of decoration", an objective frame for the content. Ours
  is the product. Its thinking, never its look; a piece that could be mistaken for VICELAND has
  gone too far.
- **Inside: a calm, well-run workshop on a good day**, not a control room in an emergency. Rams,
  with a pulse: hairlines, restraint, real things shown as they are. The pulse is the one living
  element: a lime dot that breathes while an agent works.
- **Candid** on both sides: honest about what it does not do, numbers over adjectives.
- **Earns respect, not attention**, from developers who notice a dropped frame and leave at the
  first adjective. The loud type is a point of view stated plainly, never hype.
- **Not an AI product in the hype sense.** If a piece could be mistaken for any other AI coding
  tool launched this year, it has missed.

### Identity: the box

Direction B, "the box" (David, 11 December 2026). Its system is `brand/oyez/`: the rules
(`README.md`, `volume.md`, `voice.md`), the tokens (`tokens.json`, `tokens.css`), working masters
of the box, the wordmark, `O.` and the icon (`assets/Logos/`, outlined SVG), the banner
(`assets/Terminal/`), the boards (`boards/`) and their HTML (`creative-work/`). Where it and this
document differ, this document wins; `brand/oyez/boards/README.md` lists where. A studio finishes
the identity and draws the outside's design system from it (`brand/studio-brief.md`). The app's
icon is rendered from its working master (David, 11 December 2026) until the studio's lands;
nothing else is drawn from it in the app until the studio's banner does.

- **The wordmark:** `OYEZ.`, drawn from Archivo at its blackest weight, in capitals, tight; an
  outlined drawing, never retyped. Its full stop is round: it is the product's dot at rest, bone
  because nothing is working (never a meaning colour). In the app the same dot is lime or blue.
- **Square corners** outside: the box, cards, buttons. The product keeps its own radii (§16).
- **The box:** the wordmark knocked out of a solid slab. Bone on night is the default, night on
  bone the light version. Its padding is fixed: half the letter height at the sides, a third above
  and below. The wordmark without the box only on images and in motion.
- **`O.`** for small spaces, open or boxed: the favicon, the avatar, the icon.
- **App icon:** the box made into an object, a bone slab with a black `O.`; the dark appearance
  inverts it. It never changes with what the agents do, and is never lime; the Dock badge counts
  what waits on you.
- **Terminal:** `oyez --help` opens with the box drawn in block characters (`█ ▀ ▄` and space, two
  square pixels a cell) across 80 columns, in the terminal's own text colour (bone with true
  colour, never lime, blue, coral or violet), then the headline and the version. Under 80 columns
  the 40-column box, under 40 or with `TERM=dumb` the box in reverse video or the words alone.
  Only on `--help`; when its output is not a terminal, plain text. Nothing else in the command is
  branded.
- **Motion:** it does not move, it cuts. Hard cuts and linear slides; nothing loops. The breathing
  dot is the product's, and the only thing that breathes.
- **Minimum sizes:** the box 64 px wide on screen, the wordmark 48 px, `O.` 16 px.
- The files: `brand/oyez/`, §2 and §16. `brand/`'s other folders hold Cell's files, retired (§11
  here), until the studio's replace them.

### Colour: two materials, four meanings

The brand is two colours: night `#0E0F13` (ground, ink) and bone `#ECE8DF` (type, the box). The
product's four colours keep their meanings, and appear only where the product is on screen or
drawn (§16 has the values):

| Colour | Means, and only means                                   |
| ------ | ------------------------------------------------------- |
| lime   | an agent is working                                     |
| blue   | you can act (an agent waiting on you, a button, a link) |
| coral  | failure, danger, something destructive                  |
| violet | automation: something your own files run for you        |

On a marketing surface, the one solid blue is the download button and lime is only a working
dot. A brand that splashes lime everywhere teaches the wrong language before anyone installs.

### Type

- **Outside, two typefaces: one shouts, one types.** Archivo at its blackest weight, in capitals,
  tight (about -4.5% tracking, leading 0.88), for anything said out loud. JetBrains Mono for every
  other word, the site's body text included. Both under the SIL Open Font License, and
  self-hosted on the site, never from a font CDN.
- **Inside, one:** the app is JetBrains Mono only, at two sizes, two weights and two tones (§16).
  No Archivo, no capitals.

### Ground, imagery

- **Dark first.** The product has no light theme. Bone grounds for the box, the weekly card, the
  social card (the bright card in a dark feed) and print.
- **Show the real product.** Product screens drawn as they are, never fake ones. No laptop
  frames, no stock people, no emoji, no sparkles, no robots, no neural nets, no glowing gradients.

### How we judge a piece

In order: is it at the right volume for where it is? Does it make the dot, an agent working or
waiting on you, more felt? Would a developer who hates marketing respect it? Does it hold at
16 px? Will it still feel right in five years, when "AI" is no longer the selling point?

---

## 9. The story: anxiety, relief, confidence, pride

Every surface that tells the story (the page, the 30-second film, a launch post) tells it in four
feelings, and anything that belongs to none is cut. Each act has its title (David, 11 December
2026), read in a row as the story itself: from panic, to seeing, to calm, to pride.

1. **Anxiety: "Which tab was it?"** Nine terminal tabs. One of them has been asking for
   permission since lunch. (The problem; "Agents got fast. Your attention didn't." is its
   insight.)
2. **Relief: "Every agent. One glance."** One dot, everywhere, tells you where you are needed.
   (Pillars 1 and 2.)
3. **Confidence: "Push without the flinch."** You are sure of the work before anyone else sees
   it: no half-second of doubt as the PR goes out. (Pillar 3, the foundations.)
4. **Pride: "Look at what you shipped."** A week of finished work, laid out by day: the done
   timeline (§6). Not a report for anyone else. Yours.

Then the close, the release: **"Your agents work. You decide."** (§7 here).

**The story at each volume** (§8 here). On the page and in a post, outside, all four acts are
told loud: each title in display capitals, the product drawn under it. In the film, the first
three acts carry no brand at all (the problem does not get a logo); it cuts to the box at the end.
In daily use, anxiety, relief and confidence happen while you work, so they stay silent: one
glance at the dot, a check passing, the task moving on, and nothing celebrating on your behalf.
**Pride is the one moment the brand comes back at full volume**, and even then the work is what is
loud: the weekly card, on bone, sets your week in big capitals with the box small in a corner.
The done timeline in the app stays silent.

The landing page's sections, in order, with their copy: `oyez-site`, `docs/positioning.md`
§7. The film: the board breathing, one dot turning blue, ⇧⌘U, the agent working again, its card
sliding into review on its own, a note sent with ⌘L, the move to done and its checks one line at a
time, the task going quiet, the done timeline, then a hard cut to the box. No voice-over, no music.

---

## 10. Where each thing lives

| What                                           | Where                                                   |
| ---------------------------------------------- | ------------------------------------------------------- |
| What it says, how it sounds (this)             | `positioning.md`, this repo                             |
| What the product does                          | `decisions.md`, this repo                               |
| The box: its system, masters, boards and HTML  | `brand/oyez/`, this repo                                |
| The brief for the studio                       | `brand/studio-brief.md`, this repo                      |
| Brand files and their rules                    | `brand/`, `brand/design-system/` (Cell's until redrawn) |
| Renaming the product to oyez                   | `docs/plans/rename-to-oyez.md`, this repo               |
| The page's copy, section by section, its calls | `docs/positioning.md`, `oyez-site`                      |
| How an agent works in a repo                   | `CLAUDE.md` in each repo, pointing here for words       |

---

## 11. Retired

What the product left behind. Never brought back without a decision; when you meet one on a
surface, it is a bug.

| Retired                                                                                  | Since                                                          | Say instead                                                                |
| ---------------------------------------------------------------------------------------- | -------------------------------------------------------------- | -------------------------------------------------------------------------- |
| the name Atelier, "the workshop where a master works with many hands"                    | 11 December 2026 (David): namesakes in the category, no domain | oyez, the call for your attention (§8 here)                                |
| `atl` as the command                                                                     | 11 December 2026 (David), with the name                        | `oyez`                                                                     |
| Cell: the braille mark, dot 1 as the letter a, the redrawn lowercase wordmark `atelier`  | 11 December 2026 (David), direction B                          | the box, `OYEZ.`; `O.` for small spaces                                    |
| `⠁ atelier <version>` at the top of `--help`; the brand's spinner resting on dot 1       | the same                                                       | the box in block characters, on `--help` only                              |
| "your atelier", the lockup's tagline                                                     | the same                                                       | no tagline; "your board", "your agents", "your week"                       |
| "a calm, well-run workshop" as the whole brand's character                               | 11 December 2026 (David), Volume                               | a loud brand, a quiet tool: the workshop is the product's character        |
| sentence case for every heading; Archivo for the site's body text                        | the same                                                       | loud headlines in capitals; JetBrains Mono for every word that is not one  |
| "sign off", "signed off", the Sign off button, `review and sign off ↵`                   | 5 December 2026, the sign-off screen gone (revamp item 3, §9)  | the task moves on; done; you decide when the work is done                  |
| "Your agents work. You sign off." / "The master composes. The atelier paints. You sign." | the same                                                       | "Your agents work. You decide."                                            |
| `3 to review` in the status bar                                                          | the same                                                       | `2 agents working · 1 waiting on you`                                      |
| "five meanings", five states                                                             | 9 December 2026, automating (violet) added (§7)                | six meanings                                                               |
| "checks run first", "a failing check stops the move"                                     | 9 and 10 December 2026 (§9)                                    | the task moves at once; its checks run after; one that fails takes it back |
| a teams plan, "teams will pay for a hosted relay later", "free for solo use"             | 11 December 2026 (David)                                       | free for individuals; nothing about paid plans                             |
| Grille, the speaker-grille icon with a lit lens; a lime dot in the icon or the logotype  | 9 December 2026, Cell (§2)                                     | the box's icon, its `O.` black on bone                                     |
| the app starting an agent, telling it its task, a Claude Code tab with ⌥⌘T               | 6 December 2026 (revamp item 2, §3)                            | you type `claude`, `codex` or `pi`; oyez never starts or prompts one       |
| a command log, a summary and commands list at sign-off                                   | 5 December 2026 (revamp item 3, §8)                            | what runs is shown, never kept; the task file is the record                |
| saved views and filters                                                                  | 5 December 2026 (revamp item 11, §6)                           | `1 waiting on you` and ⇧⌘U                                                 |
| a "ready for review" notification                                                        | 6 December 2026 (§7)                                           | a turn over is a banner like any (`pi finished`)                           |
| `at` as the command                                                                      | §2                                                             | `oyez`                                                                     |

---

## 12. Open

- [x] **The close line**: "Your agents work. You decide." (David, 11 December 2026; §7 here).
- [x] **The name**: oyez (David, 11 December 2026; §8 here).
- [ ] **The domain**: buy `oyez.sh` (David; L0 call 1). Check at Porkbun that it is not
      premium-priced: about USD 31 the first year, 47 after.
- [ ] **The trademark search** on OYEZ, classes 9 and 42, US and EU: a lawyer's, before anything
      public and before the studio is paid.
- [ ] **The studio**: the finished box, the outside's design system, the icon and the banner
      (`brand/studio-brief.md`). Budget USD 14,500, perhaps more for the design system (David).
- [x] **The rename in the code** (`docs/plans/rename-to-oyez.md`): done 11 December 2026, before
      M6.1; the release's bundle identifier waits on the domain.
- [ ] **The site's revamp**: the page at full volume (`landing-page/site-goes-loud`), after the
      studio's design system.
