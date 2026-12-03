# Socket and protocol (M3.1): plan

- **Status:** built (M3.1). The queue to the UI comes with its first user, M3.2.
- **Spec:** decisions.md §10 (live tools over a local socket; one protocol for `atl` and the MCP
  server), §7 (`atl status` is a fast, silent no-op without the app), execution plan M3.1.

## What it is for

The app is the only process that knows panes, agents and what is on screen. Three things will ask
it, over one local socket and one protocol:

- `atl status working|waiting|done` (M3.2), from every agent hook on the machine: dozens of
  calls an hour, each must cost almost nothing and never hang a hook.
- The MCP server's live tools (M3.5): `open_space`, `open_pane`, `run`, `read_pane`,
  `wait_for_exit` (up to 60 seconds), `close_pane`.
- Later, anything else `atl` does with a running app.

M3.1 builds only the road: the socket, the protocol and a `ping`. M3.2 and M3.5 add their
messages to it without changing how it works.

## The protocol

- **One request per connection.** Connect, write one line, read one line, close. No session, no
  multiplexing, nothing to keep in sync; a connection costs tens of microseconds on the same Mac.
  `wait_for_exit` simply holds its connection open while it waits.
- **A line of JSON each way**, written and read by the JSON code `core` already has (no new
  dependency). Request: `{"v":1,"kind":"ping"}`; answer: `{"v":1,"ok":{...}}` or
  `{"v":1,"error":{"code":"...","message":"..."}}`. The message is written for a person, since `atl`
  and the MCP server pass it on as is.
- **Versioning.** `v` is the protocol's version, 1. Adding a new kind of request does not change it:
  an older app answers a kind it does not know with `code: "unknown"`, and the client says "update
  Atelier". Unknown fields are ignored both ways. Only changing what an existing field means bumps
  `v`; an app sent a newer `v` answers `code: "version"`.
- **Bounded.** A request line is read up to 1 MiB, an answer up to 8 MiB (`read_pane` returns a
  bounded tail, never the whole scrollback). Past that: refused, the connection closed.
- **Types in `core::protocol`**: `Request` and `Response` enums with their line codec, pure and
  tested (every kind round-trips; malformed, too long, unknown kind, newer version). M3.1 has one
  kind, `Ping` → `Pong { version, pid }`.

## Where the socket is

- `~/Library/Application Support/Atelier/atelier.sock`, in Atelier's own folder (already there,
  mode 0700). If that path is longer than a Unix socket allows (104 bytes, a very long user name),
  `$TMPDIR/atelier.sock`, which macOS makes private per user.
- **Every pane gets `ATELIER_SOCKET`** with the path its app listens on, beside `TASK_ID`, so `atl`
  in a pane always talks to the app that owns that pane. Outside a pane, clients use the
  well-known path.
- **Two apps at once** (a `cargo run` while the installed one runs, or a test vault beside the
  real one): the first owns the well-known path; the second sends it a ping, and if anything is
  there (an answer, or none within half a second: a busy app is still an app) it listens on
  `atelier-<pid>.sock` beside it instead, its panes' `ATELIER_SOCKET` pointing there. Neither steals
  the other's agents. Only a refused connect (nobody there) lets it take the path over.
- **A stale socket file** (the app crashed): on launch, a connect that is refused means nobody
  listens; the file is removed and bound afresh. On quit, the app removes its socket file, only if
  it is still the one it made (same inode), so it never deletes a newer app's.
- **Only you.** The folder is yours alone, and each connection's peer is checked
  (`getpeereid`): another user's process is refused.

## In the app

- A **listener thread** accepts connections; each connection is read and answered on a thread of
  its own, at most 32 at once (`wait_for_exit` holds one for up to a minute; past 32: answered
  `code: "busy"`). Nothing touches the UI thread except through the queue below.
- `ping` is answered on the connection's thread. Requests that need the app's state (M3.2 on) will
  go into a **bounded queue** (256), built with the first of them, and wake the UI the way the vault watcher does (`Wakeup`, never
  polled); the UI handles a batch in one frame and hands each answer back to its waiting thread. A
  full queue answers `busy` at once rather than growing.
- If the socket cannot be made, the app works anyway and the status bar says why ("agents cannot
  report: ..."), never only a log line.

## In clients (`core::socket`, shared by `atl` and the MCP server)

- `call(path, request, timeout) -> Result<Response, ClientError>`.
- **No app** (no file, or a refused connect): `NotRunning`, at once, with no waiting. `atl status`
  turns that into its silent exit 0; the MCP server's live tools say "Atelier is not running: open
  it to use panes".
- **An app that does not answer** within the timeout (it hangs): `NoAnswer`. `atl status` waits at
  most 200 ms, so a stuck app never stalls an agent's hook; live tools wait up to 61 seconds.
- No `atl` command is added in M3.1: the first user of the socket is `atl status`, in M3.2.

## Tests (the milestone's done-when)

- Protocol: every kind round-trips; each malformed case answers its error. Pure, no socket.
- Real sockets in a temp folder (`core/tests/socket.rs`): a call against nothing fails in under
  10 ms with `NotRunning`; a stale socket file is recovered on bind; a live one is left alone and
  the second listener takes the pid path; a listener that never answers gives `NoAnswer` at the
  timeout; an over-long line is refused.
- App: a ping round-trips through the real listener; quitting removes the socket file; a pane's
  environment carries `ATELIER_SOCKET`.

## Decided (David)

1. **One request per connection**, rather than a long-lived connection with request ids: simpler,
   and fast enough for hooks.
2. **Two apps at once:** the second listens on its own socket and its panes report to it. A single
   app (a second launch bringing the first forward) would rule out a test vault beside the real
   one; one shared socket would send a pane's agent to the wrong window.
3. **No new `atl` command** in M3.1; `atl status` (M3.2) is the first thing that uses it.
