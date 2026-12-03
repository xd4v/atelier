# Connecting an agent also gives it Atelier's tools (M3.4 follow-up): plan

- **Status:** proposed, waiting on David (it writes your real agent config: PLAN FIRST).
- **Spec:** decisions.md §6 Settings › Agents, §10; `docs/plans/connecting-agents.md` (the
  backup and exact undo this reuses).

## What it gives

**Connect** in Settings › Agents does both things an agent needs, per profile, with one switch: the
hooks it has today (the dot), and `atl mcp` as one of its MCP servers, named `atelier` (the tools:
create and move tasks, log work, move to review with a summary). **Disconnect** takes both out.

The connected row says it plainly: "tells Atelier when it works, waits on you, or is done, and
can manage its tasks"; **show hooks** also lists the server entry and the file it is in.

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

## Your call

1. **Approval for Atelier's tools.** Codex asks before each MCP tool call, and Claude Code asks
   unless a permission allows it, so every `update_task` would stop the agent for a yes. Atelier's
   tools only change task files in the vault, which git keeps. Recommended: connect also trusts
   them (Codex: `default_tools_approval_mode = "approve"` in its block; Claude: `mcp__atelier` in
   `permissions.allow` of the `settings.json` Atelier already merges into). The alternative is to
   leave each agent asking.

## How it is built and checked

- The pure parts in core with fixtures, red first: the Codex block (add, recognise, remove
  exactly, a file edited around it), the pi entry merge, the Claude permission merge.
- Then against throwaway `CLAUDE_CONFIG_DIR`, `PI_CODING_AGENT_DIR` and `CODEX_HOME`, then a real
  run of each agent creating and moving a task through the registered server, as M3.4 was checked.
  Your real profiles are touched only by your own click in Settings.
