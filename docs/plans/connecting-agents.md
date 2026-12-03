# Connecting agents (M3.3): plan

- **Status:** proposed, waiting for a nod.
- **Spec:** decisions.md §6 Settings › Agents (`atelier-settings-agents`), §6 Space (restore on
  relaunch, agent pane headers), §7, execution plan M3.3.

## What it gives

Today an agent lights its dots only if you wire `atl status` into its hooks yourself (M3.2). After
M3.3, one click connects Claude Code. From then on:
- every Claude session in a task's pane lights its dots by itself;
- its pane header names it and says what it waits on ("needs permission");
- a shell command it runs shows as `running cargo test · 1m 04s`;
- reopening the space brings the session back, waiting on you.

## The hooks Atelier writes for Claude Code

Into `~/.claude/settings.json`, beside whatever is there, each command the full path of Atelier's
own `atl` (hooks run with Claude's PATH, where `atl` may not be):

| Claude event | command | what it does |
|---|---|---|
| `UserPromptSubmit` | `atl status working` | lime |
| `Notification` | `atl status waiting` | blue; the notification's words say why (`needs permission`) |
| `Stop` | `atl status done` | blue, `done` |
| `PreToolUse`, matcher `Bash` | `atl status running` | `running cargo test · 1m 04s` in its pane header |
| `PostToolUse`, matcher `Bash` | `atl status working` | back to thinking |

- **`atl status` reads the hook's payload** on stdin (Claude sends JSON): the session id, for resume;
  the notification's message, for the header's words; the command, for `running`. It reads only
  when stdin is not a terminal, at most 64 KiB, and gives up after 100 ms, so a hook never hangs on
  it. Without a payload (`atl status` typed by hand, or another agent) it works as today.
- `atl status running` is the one new word: a command the agent runs in its own shell. Atelier only
  observes it; it never changes or blocks one. The protocol's `Status` gains optional fields (the
  session, the message, the command), so an older app still reads a newer `atl`.

## Writing your config safely

The rules CLAUDE.md sets for your real config: plan first, merge, back up, undo exactly.

- **Merge, never clobber.** The file is read and changed as JSON. Every key, and every hook of yours
  (even on the same events), stays as it is and in its order. Ours are added as their own entries,
  recognised later by their command: the path to Atelier's `atl`, then `status`.
- **Back up first.** Before the first write, the file as it was goes to
  `~/Library/Application Support/Atelier/backups/claude-settings-<date>.json`, kept until you
  disconnect. That is outside `~/.claude`, so Claude's folder holds no file of ours.
- **Idempotent.** Connecting twice changes nothing the second time. A reconnect after the app has
  moved replaces our entries' path rather than adding entries.
- **Disconnect, exactly.**
  - **If the file is still exactly what Atelier wrote,** the backup's bytes go back, byte for byte.
  - **If you or Claude changed it since** (a `/model` switch, say), only our entries come out, and
    everything else stays. That one can't be byte for byte, because your later change is kept.
- **Written atomically** (temporary file, then rename), so Claude never reads a half-written file.
  A file that isn't valid JSON is refused, untouched, with why in the Agents tab.
- **Tested on real-world fixtures:**
  - an empty file;
  - your current one (ten keys, no hooks);
  - one with hooks of its own on the same events;
  - one with unusual escapes and numbers;
  - an invalid one.

  For each: connect, disconnect, compare bytes. Connect twice, compare.

## Finding the agents

- **Detection:** your login shell is asked where `claude`, `pi` and `codex` are, then each is asked
  its version, all off the UI thread. An app opened from the Dock has a bare PATH; asking the login
  shell finds what your terminal finds.
- **Connected or not** is read from the config file, so a connect made from another Atelier, or
  edited by hand, shows truly. Our entries pointing at an `atl` that no longer exists (the app
  moved) show as "reconnect".

## Coming back after a relaunch

- `atl status` forwards the session id. The app keeps it in the space file (`SavedPane.agent`, which
  is already there).
- When the space reopens, that pane starts your login shell running `claude --resume <id>`, then
  stays a shell when Claude exits. It comes back blue, waiting on you (§6 Space). Its interrupted
  turn does not continue, so your move is the truth.
- **A session that cannot resume** (deleted, or Claude not installed) leaves the pane on a shell in
  the same folder, and its header says why.

## Where it lives in the app

The Settings window (⌘,), drawn in `atelier-settings-agents`, with only the tabs that work: Agents
for now. General, Boards, Shortcuts and Theme appear as each is built (no control before what it
does).

## Not in M3.3

- **The command log** (§8), which the same `PreToolUse`/`PostToolUse` hooks will feed: M3.6.
- **⇧⌘T resuming a closed agent pane:** with M1.7's reopen, not built yet.

## For a nod

1. **Claude Code in full now; pi and Codex as a follow-up.**
   - **Why:** both hook in differently. pi loads TypeScript extension files, with
     `pi --session <id>` to resume. Codex has its own hooks behind a trust prompt, with
     `codex resume <id>`. Each needs a short spike before I can promise a clean connect and an exact
     disconnect.
   - **Until then:** their rows show the version, with the "Other" row's instructions (call
     `atl status` from the agent's own hooks). Nothing is drawn as a connect button until it works.
2. **The backup lives in Atelier's folder,** not beside your settings in `~/.claude`.
3. **A Settings window with only the Agents tab,** rather than a full Settings window or a
   Settings-less "connect" command.
4. **Shell scrollback** (the question saved for this milestone): with agents resuming, do plain
   shells coming back blank still feel wrong? If yes, the plan would be the last 1,000 lines per pane,
   readable only by you, shown above a hairline, as its own change to §6.
