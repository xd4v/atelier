# Connecting an agent also gives it Atelier's tools (M3.4 follow-up): plan

- **Status:** built (David: yes, and connect trusts the tools).
- **Spec:** decisions.md §6 Settings › Agents, §10; `docs/plans/connecting-agents.md` (the
  backup and exact undo this reuses).

## What it gives

**Connect** in Settings › Agents does both things an agent needs, per profile, with one switch: the
hooks it has today (the dot), and `atl mcp` as one of its MCP servers, named `atelier` (the tools:
create and move tasks, log work, move to review with a summary). **Disconnect** takes both out.

The connected row says it plainly: "its dot follows it everywhere, and it can manage its tasks", in
its profile's folder; **show details** lists the hooks, the server, how its tools are trusted, and
the files written.

## Per agent

Checked on this Mac (Claude Code 2.1.336, pi 1.7.0, Codex 0.173), read-only.

| | Where its MCP servers live | How Atelier adds `atelier` | The pane's task reaches the server |
|---|---|---|---|
| Claude Code | `.claude.json` in the profile (`~/.claude.json`: 260 KB of state Claude rewrites all the time) | Claude's own command: `claude mcp add-json --scope user atelier '{"command": "<atl>", "args": ["mcp"]}'`, with the profile's `CLAUDE_CONFIG_DIR`; `claude mcp remove --scope user atelier` to undo | Claude passes the pane's environment through (checked: `TASK_ID` arrived) |
| pi | `mcp.json` in the profile (`~/.pi/agent/mcp.json`), small, not rewritten by pi | merged like the hooks: backup first, exact undo | `"env": {"TASK_ID": "${TASK_ID}", "ATELIER_VAULT": "${ATELIER_VAULT}"}` (pi expands `${}`; to check on a throwaway profile) |
| Codex | `config.toml` in `CODEX_HOME` | our own `[mcp_servers.atelier]` table appended at the end; disconnect removes exactly that block (or restores the file byte for byte if nothing else changed it); backup first | `env_vars = ["TASK_ID", "ATELIER_VAULT"]` (checked: without it Codex starts servers with a filtered environment and `TASK_ID` is lost) |

- **Claude's file is never written by Atelier.** Claude rewrites `.claude.json` constantly, so the
  only safe writer is Claude itself; undo is "the entry is gone", not byte for byte, since that
  file's bytes are Claude's own.
- **Codex needs no TOML parser:** the block is Atelier's own, self-contained, at the end of the
  file, recognised by its exact text, like the hooks are by their `atl` command.
- **A server already named `atelier` that is not ours** is left alone, and the row says so.
- **Which vault:** every pane gets `ATELIER_VAULT` set to the vault the app shows (today it is only
  inherited), so `atl mcp` in a pane acts on that pane's vault, from the Dock or from `cargo run`.
- **Profiles connected before this** read "out of date" (their entries are not all there), and
  connecting again adds the server.

## Decided (David)

1. **Connect trusts Atelier's task tools.** Codex asks before each MCP tool call, and Claude Code
   asks unless a permission allows it, so every `update_task` would stop the agent for a yes;
   Atelier's task tools only change task files in the vault, which git keeps. Codex:
   `default_tools_approval_mode = "approve"` in its block; Claude: one `mcp__atelier__<tool>` rule
   each in `permissions.allow` of the `settings.json` Atelier already merges into; both taken out on
   disconnect. Since M3.5 the server also runs commands: `run`, `open_pane`, `close_pane` and
   `open_space` are never trusted, and ask as the agent's own shell commands do (Codex:
   `approval_mode = "prompt"` for each; checked on both agents).

## As built and checked

Each run used a throwaway profile; your own were not touched.

- **Claude Code 2.1.336:** `claude mcp add-json --scope user` on a throwaway `CLAUDE_CONFIG_DIR`
  wrote only that profile's `.claude.json`; `claude mcp list` then said `atelier: … ✔ Connected`;
  disconnect's `claude mcp remove` took it out. Default profile: no `CLAUDE_CONFIG_DIR` at all.
- **pi 1.7.0** puts an MCP server's tools behind its `codemode` tool by default, so its model never
  saw them: pi's entry says `"exposure": "direct"`, and pi then declared all eight to its model,
  which moved its pane's own task to review (pi passes the pane's environment, `TASK_ID` with it).
- **Codex 0.173:** the table `link` appends worked with no approval stop; disconnect gave
  `config.toml` back byte for byte.
- A server entry is "connected" only exactly as Atelier writes it now; an older one reads "out of
  date" and connecting again rewrites it (found when pi's older entry was kept as it was).
- Partly connected (Claude Code's hooks in, its tools not, because `claude` was not found) reads
  "out of date" with why, not "not connected".

## How it was to be built and checked

- The pure parts in core with fixtures, red first: the Codex block (add, recognise, remove
  exactly, a file edited around it), the pi entry merge, the Claude permission merge.
- Then against throwaway `CLAUDE_CONFIG_DIR`, `PI_CODING_AGENT_DIR` and `CODEX_HOME`, then a real
  run of each agent creating and moving a task through the registered server, as M3.4 was checked.
  Your real profiles are touched only by your own click in Settings.
