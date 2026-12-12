# oyez: project rules

oyez is a fast, native desktop workspace for developers running coding agents. The task is the
unit of work; opening a task opens its space, where agents work visibly in terminal panes. The
spec is [`decisions.md`](decisions.md) (**Decided** is fixed, **Open** needs a call) and the
screens are [`mockups/`](mockups/), HTML served live by `cargo xtask mockups`. The build
order is [`docs/plans/execution-plan.md`](docs/plans/execution-plan.md). Read the milestone you
are on, and the spec sections it cites, before writing code. What oyez says and how it sounds
(who it is for, the pillars, the voice and its words, the brand) is
[`positioning.md`](positioning.md): read it before writing any copy, in the app or anywhere else.

## Test-driven development (red/green): required, no exceptions

Everything in oyez is built test-first:

1. **Red:** write a failing test for the next small behavior. Run it; confirm it fails for the
   expected reason (an assertion, not a compile error in an unrelated place).
2. **Green:** write the minimum code to make it pass. Run the tests; confirm green.
3. **Refactor** with the tests still green.

One behavior per cycle. No implementation before a failing test demands it. A bug fix starts with
a test that reproduces the bug. Pure logic is separated from IO so it tests without disk, network,
PTY or window: parse from a `&str` (`Task::from_raw`), load from disk in a thin wrapper
(`Task::load`). All non-UI logic lives in `crates/core`; `app` is thin GPUI wiring over it, and the
branchy decisions inside `app` (pane layout, drag targets, key dispatch) are pure functions with
their own tests. Tests sit next to the code (`#[cfg(test)]`); cross-crate and real-process tests
(PTY, git, socket) go in each crate's `tests/`.

## Focus: fewer features, done great (read before proposing any feature)

One loop is the product: **an agent works visibly in a task's pane, its dot tells you everywhere
whether it is working or waiting on you, and you decide when the work is done.** "2 agents working · 1 waiting on you"
is the line that matters most on screen. Everything else earns its place by deepening that loop.

1. **Default no.** Before building anything, ask whether it makes the agents' state more felt or
   your call on the work more sure, or whether it is terminal or kanban surface that someone else
   already ships. A feature that does not deepen the loop needs a reason beyond "it would be
   useful". `decisions.md` already says no to plugins, an embedded browser and a git panel.
   Anything a team does its own way (PRs, deploys, cleanup, chat) is a column's hook, not a
   feature (§11 "The loop is oyez's; the rest is hooks").
2. **Fewer, better.** A feature that is merely present is worse than one that is absent: it costs
   surface, upkeep, and the impression of care the whole product trades on. Cut scope before
   cutting quality; never ship a thin version of something just to have it on the list.
3. **One sentence per concept.** If a behaviour cannot be said in one sentence a user would
   remember, simplify it before building it. Prefer a forgiving reading over an error state: read
   what can be read, ignore the rest, never make something disappear. Every rule the user must
   learn is a cost; an edge case gets a better default, not a new rule.

When two options are close, pick the one the user would feel, not the one with more capability.

## Craft: software that sparks joy, not dread

oyez has one chance at a first impression. A terminal that drops a frame or a board that stalls
on a big vault gets called "slow" once and never opened again.

- **Speed, robustness and maintainability are not negotiable.** Never take the easy-but-slower or
  easy-but-fragile path on these to save effort.
- **When the higher-quality path is cheap, take it**, and say so briefly. Reserve "premature
  optimization" for when the better path is genuinely expensive or speculative.
- **Never block the UI thread.** Disk, git, PTY reads and socket traffic run on background
  executors and reach the UI as events. Per-keystroke and per-frame work is O(1) or bounded.
- **Never poll.** File watchers, socket messages and PTY output drive updates. Invalidate
  incrementally; never reload the whole vault because one task changed.
- **No silent failures.** A failed write, sync, hook or socket call reaches the user (the status
  bar, a pane header), never only a log line.
- **Bound the unbounded:** scrollback, channels, caches, the command log reader.
- **Keep dependencies to a bare minimum.** If we can build it ourselves, we most likely should:
  our own code is smaller, fits exactly, and is tested by us. Take a crate only for what is
  genuinely out of reach (GPUI, the terminal emulator, PTYs), and say why in the commit that adds it.

Run the `quality-check` skill after each batch of work.

## Plain files are the truth

Boards and tasks are markdown and YAML a human can read, diff and edit by hand. oyez edits them
**surgically**: changing a status rewrites the `status:` line, not the whole file, so unknown keys,
ordering and comments survive and git diffs stay one line. Derived and per-machine state (spaces,
command log, caches) lives in gitignored `.oyez/`, never in the task file.

## Design (required for all UI work)

The visual system is `decisions.md` §16 and `mockups/oyez-type-and-colour.html`. Every colour,
size, spacing and duration comes from the one theme module; never hardcode a value in a view.
One family, two sizes, two weights, two tones: hierarchy by tone first, size only when tone is not
enough. Lime only where an agent is working, blue only where you can act, coral for failure,
danger and destructive actions (§16). One solid blue button per screen, its main action (Create and
open, Stop agents and delete).

**Build mockups faithfully.** A mockup is the agreed spec: read its HTML/CSS for exact values,
map each to a token, and keep layout, spacing and states. If a token cannot match, flag the
deviation; never silently drift. A screen not in `mockups/` (see §18) gets designed before it gets
built.

**Draw mockups with what GPUI draws**, so none asks for what cannot be built: flexbox, a grid of
equal columns, borders, radius, opacity, shadows. Colours, type and spacing come from
`mockups/tokens.css`, the theme module's tokens under their names (`var(--text-secondary)` is
`colour::TEXT_SECONDARY`, a test keeps them the same); a mockup drawn or changed uses them. No
image of a mockup is committed: `cargo xtask shot <mockup>` draws one to `target/mockups/` with
headless Chrome when you need to see it.

## Comments on the mockups

`cargo xtask mockups` serves `mockups/` (it prints its address, `127.0.0.1:4300` or the next free
port) with the comment tool in each page, and reloads a page when its file changes. David leaves
notes on its elements (C, then a click). They are in `mockups/.comments.json`, each with its
mockup, a CSS path, the element's words and its thread. When he says he has commented: read the
file, act on each note, then answer each on its thread, what changed or what you need from him:

```sh
curl -s -X POST 127.0.0.1:<port>/__feedback/reply -H 'content-type: application/json' \
  -d '{"id":"<note id>","by":"agent","text":"<answer>"}'
```

Never resolve a note: resolving is his, from the page. A proposal drawn for him to judge in place
carries `class="draft" data-draft="<what it is>"` (outlined by the tool) until he keeps it.

## Hard rules

- **No emoji**, anywhere: UI, copy, code, comments, commits, docs. Reach for type, a glyph, a dot,
  a hairline.
- **No em dashes (U+2014)**, anywhere, including chat. Use commas, colons, parentheses, or two
  sentences.
- **`rustfmt` owns formatting** (`rustfmt.toml`, checked in CI). Run `cargo fmt` before every
  commit; never hand-format against it.
- **No GPL code.** Zed's terminal view and markdown preview, and cmux, are reference only. GPUI
  itself is Apache-2.0.
- **Never wait silently for more than 60 seconds.** Builds, CI runs and benchmarks that take
  longer are checked in short polls, never one long `sleep`; between polls, say what is running,
  for how long, and what was last seen. When David asks whether things are fine, answer from a
  fresh check, not a guess.
- **Do not launch the app.** Build it and say what to look at; David runs it himself and judges by
  screenshot and by feel.
- **Feel work (motion, the breathing dot, drag physics): one dial per round.** Name the constant
  and its `file:line`, change only what was asked.
- **Touching the user's real config** (`~/.claude/settings.json`, shell rc files, git config) is
  always `PLAN FIRST`: merge, never clobber, back up, and make undo exact.

## Docs

`decisions.md` decisions are not re-litigated. When an **Open** item gets a call, or the code
forces a change, update `decisions.md` in the same commit. **A decision that changes what the
product is or says** (a feature added or removed, a state, a word, a price, the name) **changes
[`positioning.md`](positioning.md) in the same commit**: a line it no longer supports moves to
its Retired section, and is never written again. When that touches what the site says, add a task
on the `landing-page` board for the site to follow. When a feature depends on something that
does not exist yet, write its plan in `docs/plans/` with a `Status:` line naming the blocker, and
stop.

## Commits

- Conventional Commits prefixes (`feat:`, `fix:`, `chore:`, `docs:`, `test:`, `refactor:`).
- Never any Claude or Anthropic attribution, in the body, a trailer or a footer.
- A file appears in only one commit of a batch; a commit may hold several files. Each commit
  should build.
- Several sessions may share this working tree: stage by explicit path, never `git add -A` or a
  directory. Run `git status --short` first and account for every path.
