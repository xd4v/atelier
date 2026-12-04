# Notifications and the Dock: plan

- **Status:** built (M5.6), as decisions.md §7 says under "As built". Checked on David's Mac
  (4 December 2026): the ad-hoc signed development bundle asks for permission and gets banners,
  and a click lands on the pane. The banner that brings up macOS's permission prompt is refused
  while it shows, so the first time this run posts, a thread of its own asks macOS whether it was
  ever answered and, only if not, waits for the answer: a yes posts again what is shown
  (`objc2-user-notifications` and `block2`, already in the tree through GPUI, used directly). Settings › Notifications (the badge's switch, the
  soft sound) waits on a drawing. Its needs are met:
  (1) agent states in the app (M3.2, over the socket of M3.1); (2) boards, tasks and spaces, for
  the `board · task` line and for "Open task" to land somewhere (M2.1, M2.3); (3) an `.app` bundle
  with a bundle identifier, as macOS delivers `UNUserNotificationCenter` banners only to bundled
  apps, never to the bare binary `cargo run` launches: `cargo xtask bundle`, signed ad hoc
  (`docs/plans/dev-bundle.md`). If an ad-hoc signed bundle gets no banners on this macOS, this
  waits on M6.1's signing after all.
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
default (Settings › Notifications can turn on a soft one); the Dock icon stays as it is, and its
badge counts what waits on you, and can be turned off. With several vaults, banners and the badge
are the current vault's only (decisions.md §4 Several vaults).

## How it would be built, once unblocked

1. **The policy, pure, in `core`.** From state changes (a pane starts or stops waiting, with its
   reason and text), decide what to show: post, replace or withdraw, per task. Merging within 10
   seconds is a replacement under the same identifier; suppression holds while the task's space is
   open in the key window; the badge is the current vault's count of what waits on you, the same
   number as the status bar's blue half; nothing posts for another vault. Tested with a fake clock, no platform.
2. **The macOS layer, in `app`.** `UNUserNotificationCenter` through `objc2`, already in the
   dependency tree via GPUI, so no new crate: authorization asked the first time something waits;
   one category per action (Open task, Answer, Review); the task id as both the thread identifier
   (grouping) and the notification identifier (merging); no sound unless turned on. The action and
   a click on the banner open the task's space. The badge through `NSDockTile`.
3. **The icon stays as it is** (decisions.md §2): the lit Grille set at launch (M1.9), never
   changed with state.
4. **Settings › Notifications**: the soft sound, the badge on or off. Not drawn yet beyond the
   rule; designed before built.

## Open

- **The soft sound**: which one.
- **The terminal bell (BEL)**: decided, never notifies (§16 Terminal).
