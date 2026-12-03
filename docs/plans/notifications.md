# Notifications and the Dock: plan

- **Status:** blocked. Needs (1) agent states in the app: an agent waiting, with what it waits
  for (M3.2, over the socket of M3.1); (2) boards, tasks and spaces in the app, for the
  `board · task` line and for "Open task" to land somewhere (M2.1, M2.3); (3) a signed `.app`
  bundle with a bundle identifier: macOS delivers `UNUserNotificationCenter` banners only to
  bundled apps, never to the bare binary `cargo run` launches (M6.1, or a development bundle
  earlier).
- **Design:** `mockups/atelier-notifications.html` (decisions.md §18 item 7, now drawn; rules in
  §7 "Away from the window").

## What the mockup decides

Native macOS banners, light and dark, never a window of ours. They only come when something waits
on you.

| Case | Title | Action |
|---|---|---|
| An agent needs permission | `Claude Haiku needs permission` | Open task |
| An agent asks a question | `pi has a question` | Answer |
| An agent is done | `Ready to sign off` | Review |
| A sign-off hook failed | `Sign-off stopped` | Open task |

The second line is `board · task`; the body is the agent's own words (`Allow Bash: cargo test
board::drag?`), or what happened (`cargo test failed · nothing was pushed`).

Rules: only waiting notifies (working, done or idle never do); one action, the one that opens the
right place; grouped per task, so a busy task stacks instead of flooding; nothing while you are
looking at that task in Atelier; changes within 10 seconds merge into one banner; no sound by
default (Settings › Notifications can turn on a soft one); the Dock's lens follows the status bar,
and its badge counts what waits on you, and can be turned off.

## How it would be built, once unblocked

1. **The policy, pure, in `core`.** From state changes (a pane starts or stops waiting, with its
   reason and text), decide what to show: post, replace or withdraw, per task. Merging within 10
   seconds is a replacement under the same identifier; suppression holds while the task's space is
   open in the key window; the badge is the app-wide count of what waits on you, the same number
   as the status bar's blue half. Tested with a fake clock, no platform.
2. **The macOS layer, in `app`.** `UNUserNotificationCenter` through `objc2`, already in the
   dependency tree via GPUI, so no new crate: authorization asked the first time something waits;
   one category per action (Open task, Answer, Review); the task id as both the thread identifier
   (grouping) and the notification identifier (merging); no sound unless turned on. The action and
   a click on the banner open the task's space. The badge through `NSDockTile`.
3. **The lens.** The Dock icon's lens follows the status bar: lime while agents work, blue while
   something waits on you, unlit otherwise. Needs the app icon as an asset and a Dock tile drawn
   per state.
4. **Settings › Notifications**: the soft sound, the badge on or off. Not drawn yet beyond the
   rule; designed before built.

## Open

- **The app icon**: the mockup draws one (a grid of nine lenses, one lit blue). §2 says an icon
  comes later, drawn separately: is this the one?
- **The soft sound**: which one.
- **The terminal bell (BEL)**: by the rule "only waiting notifies", a program's bell never
  notifies. What it looks like inside the app is still undecided (M1.3).
