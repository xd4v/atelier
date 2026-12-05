# The command log (M3.6): plan

- **Status:** built (M3.6), then removed by the simplify revamp, item 3 (5 December 2026): what
  runs in a pane is shown, never kept (decisions.md §8).
- **Spec:** decisions.md §8 (fields, local only, never synced, no output, redacted), execution plan
  M3.6.

## What it gives

Every command run in a task's panes, by you or by an agent, is one line appended to
`<vault>/.atelier/log/<task>.jsonl`: on this Mac only (`.atelier/` is gitignored), only you can read
it (0600), never its output. Sign-off (M3.8) distils it into the task's `## Commands`.

```json
{"ts":"2026-12-04T08:12:03.512Z","pane":3,"source":"agent","cmd":"cargo test","cwd":"/…/work/b/fix-auth","exit":0,"duration_ms":72514,"git_sha_before":"4f1c…","git_sha_after":"4f1c…"}
```

`exit` is `null` when nobody said (Codex); `git_sha_*` are `null` outside a repository.

## Where each line comes from

- **Your shell**, and an agent's MCP `run` (source `agent`): shell integration's OSC 133 marks, as
  the pane's own command tracking already reads them, its end read where output wakes the pane,
  drawn or not.
- **An agent's own shell tool**, from its hooks, as checked on the real agents:

  | | exit code | duration | folder |
  |---|---|---|---|
  | Claude Code 2.1.336 | 0 on `PostToolUse`; `Exit code N` on `PostToolUseFailure` | `duration_ms` | `cwd` |
  | Codex 0.173 | not said | Atelier's clock, from its `PreToolUse` | `cwd` |
  | pi 1.7.0 | its result's `exit_code`, else 0 or unknown by `isError` | `durationMs` | `ctx.cwd` |

  Connect adds Claude Code's `PostToolUseFailure`: without it, a failed command left the agent's
  header on `running …` until its turn ended.
- **The commit before and after** is read from the repository's own files (`.git/HEAD`, its ref,
  packed refs, a worktree's common folder), never by running git: no process per command.

## Redaction, before anything is written

On the command line only (no output is ever stored):

- **URL credentials:** `https://user:secret@host` → `https://user:***@host`.
- **Known token shapes**, anywhere: GitHub (`ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`,
  `github_pat_`), GitLab (`glpat-`), OpenAI and Anthropic (`sk-`), Stripe (`sk_live_`, `sk_test_`,
  `rk_live_`), Slack (`xoxb-` …), AWS keys (`AKIA…`, `ASIA…`), Google (`AIza…`), npm (`npm_`),
  Hugging Face (`hf_`), JWTs (`eyJ….eyJ….…`). The prefix stays, so the line still reads: `ghp_***`.
- **Assignments to secret names** (`export GITHUB_TOKEN=…`, `API_KEY=… cmd`, `env DB_PASSWORD=…`):
  a name with TOKEN, SECRET, PASSWORD, PASSWD, PASS, KEY, AUTH, CREDENTIAL, PRIVATE or COOKIE in it.
  Other assignments stay readable (`export PATH=…`).
- **Secret flags:** `--password`, `--token`, `--secret`, `--api-key` and their kin, `=value` or the
  next word; curl's `-u` / `--user user:pass` keeps the user.
- **Secret headers:** `Authorization: Bearer …`, and any header whose name has token, key, secret
  or auth in it.

A reference stays (`echo $GITHUB_TOKEN`), and so do words (`git commit -m "fix password reset"`).
The rules are tested on a corpus of both.

## Bounds

- An append is one `write` of one line to a file opened for appending: O(1), whatever the log's
  size. A command line is kept to its first 4 KiB.
- Reading takes the last lines from the end of the file, in blocks, never the whole log.
- Writing runs off the UI thread; one that fails is said in the status bar.

## As built

- As planned, plus what the real agents showed: **Claude Code runs commands at once** (two
  `PreToolUse` before either `PostToolUse`), so an agent's commands are followed as a list and each
  end names the command it ends (Claude's and Codex's payloads say it; pi's extension remembers it
  by `toolCallId`). A command waiting on your permission has not run; what never said it ended ends
  with the turn, exit unknown; a tool that is not a command (an edit) ends none.
- A command whose start went unseen (it began and ended between two reads of the pane) takes the
  commit its folder was last seen at as its commit before.
- Redaction is tested on a corpus; a value ends where the shell ends it (`;`, `&`, `|`).
