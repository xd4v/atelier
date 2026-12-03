# Connecting agents (M3.3): plan

- **Status:** decided, with the investigation of all three agents; building next.
- **Spec:** decisions.md §6 Settings › Agents (`atelier-settings-agents`), §6 Space (restore on
  relaunch, agent pane headers), §7, execution plan M3.3.

## What it gives

Today an agent lights its dots only if you wire `atl status` into its hooks yourself (M3.2). After
M3.3, one click connects Claude Code. From then on:
- every Claude session in a task's pane lights its dots by itself;
- its pane header names it and says what it waits on ("needs permission");
- a shell command it runs shows as `running cargo test · 1m 04s`;
- reopening the space brings the session back, waiting on you.

## What each agent gets (investigated on this Mac: Claude Code 2.1.335, pi 1.7.0, Codex 0.173)

All three report through the same `atl status working | waiting | done | running`, run with the full
path of Atelier's own `atl` (an agent's PATH may not have it). Outside a task's pane `atl status`
does nothing, as today.

| | Claude Code | pi | Codex |
|---|---|---|---|
| How it hooks in | hooks in `settings.json` | an extension file, `extensions/atelier.ts` | hooks in `hooks.json` |
| working | `UserPromptSubmit` | `agent_start` | `UserPromptSubmit` |
| waiting | `Notification` (its message: `needs permission`, or a question) | (pi asks no permissions) | `PermissionRequest` (`needs permission`) |
| done | `Stop` | `agent_settled` (pi's "won't continue on its own") | `Stop` |
| a command it runs | `PreToolUse` / `PostToolUse`, matcher `Bash` | `tool_execution_start` / `_end`, tool `bash` | `PreToolUse` / `PostToolUse`, its shell tool |
| session id | the hook's payload (`session_id`) | `ctx.sessionManager.getSessionId()` | the hook's payload (`session_id`) |
| resume | `claude --resume <id>` | `pi --session <id>` | `codex resume <id>` |
| profiles | `CLAUDE_CONFIG_DIR` (`~/.claude`, `~/.claude-personal`, ...) | `PI_CODING_AGENT_DIR` (`~/.pi/agent`, `~/.pi/agent-personal`) | `CODEX_HOME` (`~/.codex`) |

- **`atl status` reads what it is given.**
  - **Claude and Codex** send JSON on stdin. `atl` reads it only when stdin isn't a terminal, at
    most 64 KiB, giving up after 100 ms, and takes the session id, the message and the command from
    it.
  - **pi's extension** passes the same as flags (`--harness pi --session <id> --command ...`).
  - **Any other agent** can use the flags.
  - **The profile:** from its own environment, `atl` also forwards which profile the agent runs
    under, so a session resumes in the same one.
  - **Compatibility:** the protocol's `Status` gains these as optional fields, so an older app still
    reads a newer `atl`.
- **`running`** is the one new word: a command the agent runs in its own shell, shown as
  `running cargo test · 1m 04s`. Atelier only observes it. It never changes or blocks one.
- **Profiles.** Each config folder Atelier finds is its own row with its own connect:
  `~/.claude`, `~/.claude-*`, `~/.pi/agent`, `~/.pi/agent-*`, `~/.codex`. On this Mac that is work
  and personal for Claude and pi, as `.zshrc`'s `pi-personal` and `claude-personal` set them.
- **Codex asks once.** Codex keeps a record of the hooks you trust. After a connect it shows its own
  "trust these hooks?" the next time it starts. That is Codex's safety, and Atelier won't bypass it.
  The Agents tab says so.
- **Checked against the real thing first.** The exact `hooks.json` shape and Codex's shell tool name
  are confirmed against a throwaway `CODEX_HOME`, and pi's extension against a throwaway
  `PI_CODING_AGENT_DIR`, before anything touches your real folders.

## Writing your config safely

The rules CLAUDE.md sets for your real config: plan first, merge, back up, undo exactly.

- **pi:** Atelier writes one file of its own, `extensions/atelier.ts`, in each pi folder you
  connect. Disconnect deletes it (and the `extensions` folder if Atelier made it and it is empty).
  None of pi's own files is edited.
- **Claude Code and Codex:** their JSON is read and changed as JSON.
  - **Merge, never clobber.** Every key, and every hook of yours (even on the same events), stays as
    it is and in its order. Ours are added as their own entries, recognised later by their command:
    the path to Atelier's `atl`, then `status`.
  - **Back up first.** Before the first write, the file as it was (or the fact that there was none)
    goes to `~/Library/Application Support/Atelier/backups/`, kept until you disconnect.
  - **Idempotent.** Connecting twice changes nothing the second time. A reconnect after the app has
    moved replaces our entries' path rather than adding entries.
  - **Disconnect, exactly:**
    - **If the file is still exactly what Atelier wrote,** the backup's bytes go back, byte for
      byte. A file Atelier created is deleted.
    - **If you or the agent changed it since** (a `/model` switch, say), only our entries come out
      and everything else stays. That can't be byte for byte, because the later change is kept.
  - **Written atomically** (temporary file, then rename), so an agent never reads a half-written
    file. A file that isn't valid JSON is refused, untouched, with why in the Agents tab.
- **Tested on real-world fixtures:**
  - an empty file;
  - one like yours (ten keys, no hooks);
  - one with hooks of its own on the same events;
  - one with unusual escapes and numbers;
  - an invalid one.

  For each: connect, disconnect, compare bytes. Connect twice, compare.

## Finding the agents

- **Detection:** your login shell is asked where `claude`, `pi` and `codex` are, then each is asked
  its version, all off the UI thread. An app opened from the Dock has a bare PATH, and inside cmux
  the names are cmux's wrapper scripts; asking the login shell finds what your terminal finds.
- **Connected or not** is read from the files themselves, so a connect made elsewhere or edited by
  hand shows truly. Our entries pointing at an `atl` that no longer exists (the app moved) show as
  "reconnect".

## Coming back after a relaunch

- `atl status` forwards the session id and the profile. The app keeps them in the space file
  (`SavedPane.agent`, which is already there, plus the profile).
- When the space reopens, that pane starts as your usual shell, and the harness's resume command is
  typed into it as its first input, its profile in front (`CLAUDE_CONFIG_DIR=~/.claude-personal
  claude --resume <id>`).
  - **Through your own shell,** so its functions and setup apply (your `pi` wraps `direnv`).
  - **The pane stays a shell** when the agent exits, and the command is in its history.
  - **It comes back blue,** waiting on you (§6 Space): its interrupted turn does not continue, so
    your move is the truth.
- **A session that cannot resume** (deleted, or the agent not installed) leaves the pane on the
  shell, saying why the way that agent says it.
- **Plain shells** still reopen blank in their folder (David, M3.3: resuming the agent's own
  conversation is what matters).

## Where it lives in the app

The Settings window (⌘,), drawn in `atelier-settings-agents`, with only the tabs that work: Agents
for now. General, Boards, Shortcuts and Theme appear as each is built (no control before what it
does).

## Not in M3.3

- **The command log** (§8), which the same `PreToolUse`/`PostToolUse` hooks will feed: M3.6.
- **⇧⌘T resuming a closed agent pane:** with M1.7's reopen, not built yet.

## Decided (David)

1. **All three now**, so they all work right away (the investigation above).
2. **The backup lives in Atelier's folder,** not beside an agent's own config.
3. **A Settings window with only the Agents tab** for now.
4. **An agent pane comes back by resuming its own conversation;** plain shells stay as they are.
