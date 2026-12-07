# Live tools: agents run commands in panes you can see (M3.5): plan

- **Status:** built (M3.5).
- **Spec:** decisions.md §10 (the tools, the 60-second rule), §6 Space (long runs pop into view),
  `mockups/atelier-space-run.html`.

## What an agent gets

Six tools in `atl mcp`, beside the file tools, over the app's socket. They need the app running
and say so when it is not. "Pane" is what each tool names (a tab, once panes hold tabs, M1.8). An
agent in a pane calls them from that pane, which `atl mcp` knows from `ATELIER_PANE`.

| Tool | Takes | Does |
|---|---|---|
| `run` | `command`, `pane`? | No `pane`: a new pane beside the agent's runs it in your login shell, in the agent's folder. With one: types it into that pane. Answers at once with the pane. |
| `wait_for_exit` | `pane`, `seconds`? (at most 60) | Waits for the command to end: `ok · exit 0 · 2m 10s`, `failed · exit 101 · 6.2s`, `stopped by the user after 2m 14s`; else `still running · 2m 14s` with its last line. |
| `read_pane` | `pane`?, `lines`? (default 100, at most 1000) | The pane's last lines, scrollback included, as text. No `pane`: the space's other terminal, named first, or the list of them when there are several. |
| `open_pane` | `direction`? (right, down), `cwd`? | A shell pane beside the agent's. |
| `close_pane` | `pane` | Closes it, stopping what runs; never the agent's own. |
| `open_space` | `task`? | Starts that task's space if it is not running (its panes as saved), without changing what you look at; says its panes. |

## How a run goes

- Its pane is a login shell with Atelier's shell integration, so the command runs with your PATH
  and aliases, and its end and exit code arrive as OSC 133 marks (the shell's own word, not a
  guess).
- It is kept out of view for its first 10 seconds: quick commands never flash a pane. Then it is
  put to the right of the agent's pane, without taking focus. A quick one stays readable by
  `read_pane` and is let go when the agent's turn ends.
- Its header names the command and says how it goes, as drawn: elapsed, `quiet 1m`, then
  `ok · 2m 10s`, `failed · exit 101` in coral, `stopped by you · 2m 14s`.
- **Stopped by you:** Ctrl-C typed in its pane while it runs; a second Ctrl-C stops the command's
  whole job at once (twice insists); ⌘W closes the pane and stops it. Either way the agent hears
  `stopped by the user`, not a failure.
- **Folding away:** when the agent reports its turn done (`atl status done`), its runs that ended
  ok close; a failed or stopped one stays until you close it.

## The socket

- New requests carry the task and the caller's pane; answers name panes. `wait_for_exit` holds its
  connection for up to 60 seconds: the app answers it when the run ends, or at its deadline with
  `still running`, from the UI thread, never blocking it. A connection waits for the UI at most 5
  seconds for anything else, as today.
- Codex passes `ATELIER_PANE` and `ATELIER_SOCKET` to the server too (its `env_vars`): a Codex
  profile connected before reads out of date until connected again.

## Not in M3.5

- Tabs (M1.8): a run pane is a pane until then.
- The command log (M3.6), which a run's command will join.

## As built

- Everything above, with two calls of my own: a run's header ticks once a second, so it shows whole
  seconds while it runs (`6s`) and tenths only once it has ended (`6.2s`); and a quick run never
  shown is let go at the end of the agent's turn whatever its outcome (the agent heard it).
- Checked: the space's runs on a stand-in shell that prints the integration's marks (shown at 10 s
  without taking focus, its end heard by a waiting agent, stopped by closing and by Ctrl-C, folding
  away); `wait_for_exit` held and answered at its deadline over a real socket; and real Claude Code
  (2.1.336, Haiku) against a stand-in app, which ran `cargo test`, heard `still running`, waited
  again, read the last line and answered.
- Needs Atelier's shell integration in the run's pane (zsh, bash): without it the shell says no end,
  and `wait_for_exit` keeps saying the run goes on.
