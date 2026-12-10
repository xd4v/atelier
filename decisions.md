# Atelier: product and technical decisions

> Status: everything decided as of 2 December 2026, including the mockups in `mockups/`. Atelier is the next version of Monom, rebuilt from scratch.
> Audience: whoever implements it, human or agent. **Decided** is fixed; **Open** needs a call before or during the relevant phase.

---

## 1. Product

Atelier is a fast, native desktop workspace for developers running coding agents. The **task** is the unit of work, not the tab. A sidebar lists **boards**; each board is a kanban of **tasks**; each task is a markdown file. Opening a task opens its **space**: a terminal (splittable into panes) plus the task's markdown. Agents work *visibly* in panes rather than in the background, and can manage boards, tasks and panes through an MCP server. Everything is plain files versioned in git.

**Positioning:** cmux is a terminal primitive with tabs; Atelier gives every workspace a purpose, a status and a memory. The human is the master who composes and signs off; agents are the many hands.

**Where it came from:** too many things in flight to keep track of, across projects and agent sessions. The one line that matters most on screen: **"2 agents working · 1 waiting on you"**.

**Your time is the scarcest thing on screen.** Nothing makes you wait without telling you what is happening, for how long, and whether it is still alive.

---

## 2. Name and brand: Decided

- **Name:** Atelier.
- **CLI:** `atl` (free on the dev machine; `at` is avoided, it's an existing Unix command).
- **Vocabulary stays plain:** boards, tasks, panes. The brand carries the theme; nouns are not themed.
- **Direction:** a craft studio. Dieter Rams, "less, but better", Swiss grid. Draft lines: "The master composes. The atelier paints. You sign." / "Your atelier."
- **Flattery lives in the product:** possessive copy ("your atelier"), and a **sign-off** moment when a task is completed (since the revamp, moving it on: §9).
- **Identity: "Cell"** (David, 9 December 2026): a braille cell whose one raised dot, dot 1, is the letter a. Bone `#ECE8DF` on night `#0E0F13`. The files are in `brand/` (see its README): the mark, the wordmark, the lockups, the landing hero, social cards, README headers, favicons and the terminal banner.
- **Logotype:** outside the app, the wordmark redrawn from Archivo, never retyped (`brand/logo/`). In the UI, the word `atelier`, lowercase, JetBrains Mono, and no mark.
- **App icon:** the Cell, its raised dot in bone, never lime. The icon never changes with agents' state (David, 4 December 2026). The app's files and grid live in `crates/app/icon/` (see its README), the masters in `brand/icon/`.
- **Terminal:** `atl --help` and `atl --version` open with `⠁ atelier <version>`; nothing else in the CLI is branded. The rules, spinner included, are in `brand/launch/terminal/README.md`.
- Visual system: see §16.

### Open
- [ ] Domain: try `atelier.sh`, then `atelier.dev`, `getatelier.com`
- [ ] GitHub org (`atelier` / `atelier-sh`), crates.io names, Homebrew formula/cask name, social handles
- [ ] Trademark search for "Atelier" in software (EUIPO, INPI, USPTO; classes 9 and 42)

---

## 3. Core model: Decided

| Concept | What it is | Stored where | Synced? |
|---|---|---|---|
| Board | A project: a folder of tasks, shown as a kanban. Not tied to a repo. | Vault (§4) | Yes (git) |
| Task | One markdown file: frontmatter + spec + implementation + open questions (§3) | Board folder | Yes (git) |
| Space | Runtime view of a task: pane layout, pane cwd, agent session IDs | `.atelier/spaces/<task-id>.json` (gitignored) | No, per machine |
| Task folder | Where a task's worktrees live | `~/Atelier/work/<board>/<task-id>/` | No, per machine |
| Worktree | One git worktree + branch per repo the task touches | Inside the task folder | Via normal code git |

### Task file format

`boards/<board>/fix-auth.md`:

```markdown
---
status: in-progress          # columns are defined per board
tags: [auth, backend]
assignee: david
repos: [github.com/org/api, github.com/org/web]   # zero, one or several; remote URLs, never local paths
branch: task/fix-auth
agent_sessions: [claude:abc123]
created: 2026-12-01
---

# Fix token refresh race

## Spec
Requirements and acceptance criteria, written by you.

## Implementation
The agent's summary of the work, rewritten when it moves the task to review: what the work is
now, not a log of it (git keeps the earlier versions).

## Open questions
From the agent to you; optional.
```

- **Starting a task assigns it to you** (David, 9 December 2026, `core::you`): a task whose status becomes `ongoing` or `in-progress` (the two names boards give the working column) with no `assignee:` becomes yours, in the same write as its status: the `status:` line changes and one `assignee: <you>` line is added, one auto-commit. It holds for every way in (a drag or Move to, `atl`, the MCP's `update_task`), so an agent moving its task as the template asks needs no other word. An assignee already there is kept (starting someone's task never takes it), as is one named in the same edit; moving a task back out leaves its assignee as it is. **You** are a GitHub username, the first of: `"username"` in this Mac's `settings.json` (Atelier's folder), always winning; `git config user.name` read in the task's repo (its copy, else its clone, else the vault; so `includeIf` identities hold) when it is a username (`David Baussart` is not); the name the host of that repo's remote greets you by over SSH (`Hi <user>!`, GitLab's `Welcome to GitLab, @<user>!`), asked at the remote's own host alias as git reaches it (`git@github.com-xd4v`, not `github.com`, which may hold another account's key), with `BatchMode` so it never prompts, off the UI thread, once per host a launch, what it said kept in `.atelier/greeted.json` (the app asks again each launch and uses what was kept when the host greets nobody; `atl` and the MCP server use what was kept). `gh` and `glab` are not asked: their account is the CLI's, not the repo's. With none of these, the task moves without an assignee and that is said: once a launch in the status bar, in the quiet tone (`no assignee set: Atelier does not know your GitHub username; set it as "username" in ~/Library/Application Support/Atelier/settings.json`), and in `atl`'s and the MCP's answer. A row for it in Settings waits for Settings › General to be drawn (§18). The same you is sync's `1 task assigned to you` (§12).
- **A new task starts as the vault's template** (David, 6 December 2026): `template.md` beside `boards/`, shared with the vault, yours to refine; the default above when there is none. Its `{title}` and `{spec}` are filled in (one without them gets the title as its heading and the spec under it); a frontmatter of its own (default tags) is kept, its status and date set in it. The new task sheet's spec label names the section the spec goes under (`goes under ## Context in undo-moves.md`). What a template's comments ask of an agent (the default's: write the summary before moving to review) is all an agent is told: Atelier types nothing into it. The sheet reads the template off the UI thread as it opens, and one that cannot be read is said there, the default used; `atl task new` and the MCP's `create_task` say it and stop.

- ~~**An agent Atelier starts gets the file**~~ (revamp item 2): removed (David, 6 December 2026). Atelier never starts an agent nor tells it anything of its own accord: you type `pi`, `claude` or `codex` in a pane and choose its model there. What a workflow wants of an agent (its instructions, a flag from a tag) is your own agent instructions (CLAUDE.md, AGENTS.md) or a column's hook, which can say it to the agent with `atl send` (§10). Every pane has `TASK_ID`, and `atl task path` gives the task's file.
- **The task file holds the work record** (David, 5 December 2026; `docs/plans/simplify-revamp.md`, item 1). A new task is made with these three headings, `## Implementation` holding `<!-- the agent's summary of the work, rewritten when it moves the task to review -->` until then (since 6 December 2026, David, the same note opening with `the agent moves the task to in-progress when it starts the work;`: a workflow the template asks, never Atelier) (since 9 December 2026, David: `the agent moves the task as its work goes, without asking: to ongoing when it starts the work, to review with its summary of the work here (rewritten each time), to done when the person says it is merged, or straight to done with its summary when there is nothing to merge` (and since 9 December 2026, David: work done with nothing to merge needs no stop in review); and the MCP server tells every agent a task's status is its to keep true, without asking, a column's hooks asking the person before they run) (drawn quiet, `atelier-space`); since 6 December 2026, the vault's `template.md` when it has one (below). Everything about a task lives in one file, versioned and readable outside Atelier. `## Decisions` is no longer in the template: add it to your own if you want it. Atelier writes nothing into a task's body: no work log, no decisions, no commands (revamp item 3); those sections in older tasks are their text like any other.

### Identity and title
- **The id is the filename, whatever it is** (`fix-auth`, `My notes`, `README`; David, 5 December 2026: every markdown file in a board is a task), and there is no `id:` key: one source of truth. It names everything outside the file: the branch `task/<id>` (its name cleaned up where git needs it, `My notes` on `task/my-notes`, said as `TASK_BRANCH`), the task folder, `TASK_ID`, the `Task-Id:` trailer, `atl` and MCP calls. The ids Atelier makes are slugs (below), so their branches are `task/<id>` exactly.
- **Ids are unique across the whole vault**, not per board, so `TASK_ID` alone names one task and two boards never claim the same branch. A name two boards have (a `README.md` in each) is told apart by its board while they both do: `infra/README`, `web/README`, each its own task, space and checks, on `task/infra-readme`; alone again, it is `README` (David, 5 December 2026; it replaces "a duplicate is reported on that file"). `atl` asked for `README` then says which boards have it.
- **An id is fixed at creation.** It is suggested from the first title, can be adjusted before Create, and never changes after. A file renamed by hand is a different task, and Atelier says so.
- **Suggesting an id**, URL-slug style: transliterate accents, lowercase, drop filler words (`a`, `the`, `for`, `of`, `to`, `our`, ...; `task` is not filler), keep the first three words. If taken, add the title's next word; when the title runs out, `-2`, `-3`. "Undo for task moves" gives `undo-task-moves`.
- **The title is the first `# heading`** of the body, so the file reads as a document anywhere markdown renders. Renaming a task edits that line; the id does not move.

### Frontmatter: a deliberate subset of YAML
Atelier reads frontmatter with its own small reader, not a YAML library (fewer dependencies, and the code that reads a key is the code that edits it). Supported: `key: value` (plain, `"double"` or `'single'` quoted), lists as `[a, b]` or one `- item` per line, and `#` comments. Anything else (nested maps, anchors, multi-line strings, a stray line) is ignored, key by key, its lines left as they are: never misread, never an error (David, 5 December 2026: a forgiving reading; it replaces "reported on that file"). A file with no closed `---` block at its top has no frontmatter: a task with nothing but its text. Edits are surgical: a status change rewrites the value on the `status:` line and keeps its trailing comment in place; a file with no frontmatter gets one at its top, the rest untouched.

---

## 4. Where boards live: Decided

**Boards live in a vault, not inside code repos.**

- Path: `~/Atelier/boards/<board>/<task>.md`, plus `board.yml` per board. `ATELIER_VAULT` overrides the location (a leading `~/` is your home folder).
- **A board is any folder in `boards/`.** `board.yml` is optional: without one, or without `columns`, a board has `todo`, `in-progress`, `review`, `done`. Unknown keys in it are ignored, so a newer file still loads.
- **Every markdown file in a board is a task, and it sits in the column its `status` names, or in `no status`** (David, 5 December 2026; it replaces "a broken task is left out" and "a status that is not a column shows in the first column, flagged"). `no status` is shown first on its board while it holds a task, with no menu and no `+`; cards are moved out of it (into the first column with ⌥→ or ⌘↵), none into it. A task never disappears for what its file says. A malformed `board.yml` still falls back to the default columns and is reported on that file; hooks for a status that is not a column would never run, so `board.yml` is flagged too.
- **A board is a project, not a repo.** Its tasks can work in any repos.
- Tasks reference code repos by **remote URL** (paths differ per machine; resolved locally, §5).
- Why: avoids the branch trap (status changes invisible until merged), supports cross-repo and non-code tasks, keeps card-move commits out of code history, one sync for all boards.

### Several vaults (drawn: `atelier-vault-menu`, `atelier-vault-add`, `atelier-vault-remove-menu`, `atelier-vault-remove`; plan `docs/plans/multi-vault.md`, M4.5)
- **A Mac can hold several vaults** (`personal`, a team's `whimsical`, `oss`), each the vault above: its own folder, boards, git and sync. A window shows one at a time.
- **The switcher** tops the sidebar on every screen that has one: the current vault's name and a chevron, in grey, and a blue dot when another vault has something waiting on you.
- **Its menu** (revamp item 10, `atelier-vault-menu`): one row per vault: its name, a dot an agent (working first, as the sidebar's boards), its key (`⌃⌘2`; the current one has its check instead); then **Open a folder…**, **Clone a vault…**, **Show <vault> in Finder**. (It replaces name over folder, the counts, the `vaults` label, the keys' footer and Add vault….) The keys stay ⌃⌘1–9, not the handover's ⌃1–9: ⌃1–9 picks a tab in a space (§6).
- **Right-click a vault in the menu** for its own menu: **Switch to** (with its ⌃⌘ key), **Show in Finder**, **Rename…**, a hairline, **Remove from Atelier…**.
- **Removing a vault** asks first: "Remove whimsical from Atelier?" Atelier forgets it and deletes nothing; it comes back with Add vault › Open folder. The sheet says what stays on disk (its folder, with git), the agents that will be stopped (`1 waiting on you · it will be stopped`), and changes not pushed (`2 changes · push first`, which pushes now). Cancel (esc) or **Remove vault** (⌘⌫).
- **A vault is a folder of boards: open any folder as one, or clone one** (David, 5 December 2026; one sentence, CLAUDE.md). **Open a folder…** is the system's panel: a vault opens; an empty folder (New Folder in the panel) is made one, its first board and git; a folder holding other files is not, and the status bar says why (it could be a code repo). It is named after its folder, renamed in its row. **Clone a vault…** is a sheet: the git remote, then a name with its folder beside it, **Clone** (⌘↵). (It replaces Add vault's three choices, New vault among them.)
- **The status bar counts the current vault**; the others reach you through the switcher's dot.
- **Vaults are separate** (David, 4 December 2026). Everything acts on the current vault only: ⌘1 to ⌘9 (its boards), ⇧⌘U, go to, search, commands, notifications and the Dock badge. Only switching crosses vaults: the menu, ⌃⌘1 to ⌃⌘9 (in the menu's order), Go to's `other vaults` group (revamp item 10, `atelier-go-to`: each with its boards and agents waiting, `3 boards · 1 waiting`; found by name as you type; chosen, the window switches to it), and the switcher's dot and the menu's counts that say where to switch. Ids are unique within a vault, not across vaults.
- Which vaults this Mac holds is per-machine state (`settings.json`), never in a vault.
- **Rename…** edits the name in place in its menu row: Return or clicking away keeps it, Escape leaves it, as ⌘R does for a tab. Only the name changes, never the folder (David, 4 December 2026).
- **Removing the vault you are in** switches the window to the next vault in the menu first. **The last vault cannot be removed:** its item is dimmed (David, 4 December 2026).
- As built (M4.5, `docs/plans/multi-vault.md` "How it is built"): a vault the app opens is one thing (its files, agents, git, code state, and its workspace once shown), in the app's list, found by its real folder; the vaults not shown open at launch behind the window, read off the UI thread, so they follow their files, commit, sync and hear their agents. **Every request a pane sends names its vault** (`ATELIER_VAULT`: `atl status`, `atl mcp`), so an agent is found by vault, then task, then pane; a request naming none (an older `atl`) goes to the one vault open, or is refused asking to update `atl` when several are. Switching shows the vault's workspace as it was, its spaces having run behind, nothing reloaded, the keyboard where it was (David, 7 December 2026: ⌃⌘1–9 worked once, then the keyboard pointed at nothing and the keys were dead), and is remembered for the next launch (`settings.json` schema 2: the vaults, named, in order, and the current one; a schema 1 file reads as one vault named after its folder). A vault not shown is looked at by no one: its agents' turns stay unread. `ATELIER_VAULT` is that vault alone, for the launch, nothing remembered. **Add vault**: a clone's name follows its repo until you write your own; a new or cloned vault goes beside the vault shown, after its name (`~/whimsical-vault`), and a click on the folder chooses another; Open folder asks for its folder at once; what is missing is said in the footer. **Removing** lets everything live about the vault go (its spaces' programs hung up as a closed pane's are), forgets it in settings off the UI thread, and never touches its folder; push first syncs it now and counts again. The sheet's sentence is drawn in the delete dialog's grey, where the mockup has `#C4C5CC`.
- **A hook failing in a vault not shown is said in the one shown** (6 December 2026: no failure only where you are not looking): the status bar's left, in coral, `work · fix-auth: tests failed`, a link to that vault and task, where the stopped move is said as any is. Gone once it is retried or moved on.

---

## 5. Repos and worktrees: Decided

- Every task gets its own **task folder**, per machine, never versioned: `<work>/<board>/<task-id>/`, where `<work>` is `ATELIER_WORK` or `work/` in the vault (`~/Atelier/work` for the default vault), ignoring itself in git. A work folder inside another git repository is refused: on a case-insensitive disk `~/Atelier` can be a code repo called `~/atelier`. Created the first time the task opens.
- **A task's folder follows it to another board** (David, 9 December 2026, `move-task-to-board`): moved there (`work/<board>/<task-id>/`) and each copy told where it went (`git worktree repair`), its branch still checked out in it, its work not committed kept; its saved space's folders and files with it. A link is left where it was, so what runs there still (an agent, a shell) keeps working; it goes the next time Atelier starts, when nothing started there runs. However the task moved (a drop, `atl`, an agent, Finder, a pull), the folder follows as Atelier sees it; one moved while Atelier was not running is found on its old board (its copies on the task's branch) and brought over as the task opens, so a hand move never leaves a task unable to reopen its code. What cannot follow is said in the status bar; the move stands.
- **One worktree per repo** inside it, all on the same branch name `task/<task-id>`:

  ```
  ~/Atelier/work/<board>/<task-id>/
    api/   → worktree of github.com/org/api, branch task/<task-id>
    web/   → worktree of github.com/org/web, branch task/<task-id>
  ```

| Task | Worktrees | Panes open in |
|---|---|---|
| No repo (writing, research) | none | the task folder |
| One repo | one | that worktree, directly |
| Several repos | one per repo, side by side | the task folder |

- **Why one task can span repos** (rather than one task per repo): most multi-repo work is one change (an endpoint in `api` used in `web`), and the agent needs both at once to keep them consistent.
- **PRs are a done hook** (David, 4 December 2026): the last column's hooks run once per repo, in its worktree on `task/<id>`, so a board that wants one PR per repo says so in `board.yml` (`git push -u origin HEAD`, then `gh pr create --title "$TASK_ID" --body "$(atl task section Implementation)"`, or `glab`, or a draft, or none). Atelier neither opens, tracks nor waits on PRs, and a merge never moves a card (§7).
- The branch `task/<id>` links code to its task. A `Task-Id:` trailer on code commits is the team's to add, in a hook or its own git config; Atelier writes nothing into your repositories' config.
- **A new task's first pane sets its copies up, as `repos.yml` says, then says what they lack, before your shell** (David, 6 December 2026, `docs/plans/repo-setup.md`, `atelier-setup`). `repos.yml`, at the vault's root and versioned, holds each repo's `setup:` commands (written as `board.yml`'s hooks are), run in a copy through your login shell with `MAIN_CHECKOUT` (this Mac's checkout) and `REPO`. When opening a task makes copies, its first shell pane (never an agent's) runs `atl setup` at your shell's first prompt, after your `.zshrc` or `.bashrc` (David, 7 December 2026: your PATH, functions and direnv, as if you had typed it; Atelier's shell integration runs it once, handed over in `ATELIER_FIRST_PROMPT`; a shell without the integration runs it before it starts, with your login files only): each command shown as if you had typed it, its output as it comes, each line Atelier writes marked with a violet bar (§16: violet means automation), its end said (`▍ ✓ 9.2s`, a failure in coral); a failure stops that copy, the others go on. Each command is asked about in the terminal until trusted (`y yes · a always · n no`), never run where nothing can ask. Then the small files git ignores in your checkout that look like secrets or settings (their path holds `.env`, `config`, `secret`, `credential`, `.local`, `.pem` or `.key`; David: a few words, not everything git ignores, which in a real repo is caches and data by the hundred) and that the copy lacks, five at most (`and 3 more`). It ends on how it works: the `atl link` line, and the path to `repos.yml` (⌘-click opens it). `atl link .env` adds `ln -sf "$MAIN_CHECKOUT/.env" .env` to `repos.yml`, trusted, and links it now. `atl setup` runs it again. Reopening runs nothing. It fills itself: the ⌘N sheet adds the repo you pick (`github.com/me/b:`); **Edit repos.yml** in ⇧⌘P opens it in Atelier's own editor, as a tab in the pane you are in when in a space, else in the window (made first, its comments saying how), no Settings page. **Edit board.yml** in ⇧⌘P does the same for the board shown (in a space, its task's), as a column's menu does (David, 8 December 2026). Atelier never links or copies a file you have not named. (It replaces the setup tab and the footer's "Link it?" of the first plan, same day.)
- Lifecycle hooks (§11) run **once per repo**.
- **Remote URL → local clone:** a small per-machine config. If a repo isn't known, Atelier asks once or offers to clone it.
- **Clones in your home folder are found, not linked** (David, 9 December 2026: "a hassle to handle several repositories at once"): a folder directly in your home folder whose git `origin` names a repo is that repo's clone (the one named after it when several are), remembered in the per-machine config; a clone you linked is kept while its folder is there. The new task sheet offers them all, and a task's repo not linked is looked for there before you are asked. Its config is read, not git run, and folders macOS asks before reading (Documents, Desktop, Downloads...) are never looked in. Not GitHub's list of the repos you can reach: SSH cannot list them, and an address typed is a repo too.
- **A branch leads back to its spec** (M4.6, `docs/plans/task-prs.md`): `task/<id>` is read as the task wherever a task is named (`atl`, its MCP tools, ⌘P), unless a board is named `task`; `atl task show` with no task shows its pane's (`TASK_ID`), else the one whose branch is checked out where it runs. So do `atl task path` (the file's path alone: an agent starts with `claude "$(atl task path)"`) and `atl task section <name>` (one `## <name>` section as written, in any case, its blank lines at the end dropped; a section the file lacks is an error naming the file, never empty output) (revamp item 2, 5 December 2026).

---

## 6. Screens and UI: Decided

Source of truth: the mockups in `mockups/` and `screenshots/` (§20).

### Window
- **Title bar:** sidebar toggle, `+` (new task), then a breadcrumb: `board / view ▾ · 9 tasks` on a board, `board / task title` in a space.
- **A click on the task's title renames it** there, as for a tab, a column or a vault: the title becomes a field, all of it selected; Return or clicking away keeps it, Escape leaves it, and the keyboard goes back where it was. Nothing advertises it (no hover, no underline): you click a title to rename it. The new title shows at once and is written off the UI thread to the file's `# ` heading, one line; one that cannot be written comes back and the status bar says why. Only the title changes, never the id (§3). A press that moves more than a few pixels drags the window, as the rest of the title bar does (David, 5 December 2026).
- **Sidebar:** the boards (projects), the current one highlighted. Each board shows **one dot per live agent** (lime working, blue waiting on you), so `monom-core ●●●●` reads at a glance. Settings icon at the bottom. ⌘B shows and hides it; ⌘1 to ⌘9 open the boards in sidebar order.
- **Status bar:** left, the current vault's: `● 3 agents working · ● 4 waiting on you` (blue part is clickable). Right, in a space: the branch and its state (`task/drag-cards · 12m`, `task/pane-layout · 4 ahead of main`). Sync notes appear here too (§12).
- **⇧⌘U jumps to the next task waiting on you**, from anywhere: its space opens with the waiting pane focused. Pressed again, the next one, longest waiting first.
- **⌘[ and ⌘] go back and forward** through where you have been (boards and spaces), like a browser. From a space you just opened, back is its board.

### Board
- Columns come from `board.yml` (`todo`, `in-progress`, `review`, `done`). Each column header: name, count, `···` menu, `+` to add a task there.
- **Column menu:** Rename, ~~Sort by (updated ▸)~~, Collapse, ~~Hide~~ (both left out, David, 6 December 2026: rows stay newest change first, and a hidden column with no way back is a trap), **When a task lands here** (its hooks, e.g. "2 hooks"), **Layout for tasks here** (`agent + task ▸`, revamp item 4), Delete column.
- As built (M5.4, `docs/plans/column-menu.md`): the `···` opens it under itself, its right edge on the column's. **Rename** makes the name a field in the header, as for a tab or a vault (Return or clicking away keeps it, Escape leaves it); the new name shows at once, and is written off the UI thread where the name is: the `status:` line of each task in the column, then `board.yml`'s `columns:` and its key under `hooks.on_status`, each one line, surgically (a board on the defaults gets its `columns:` written). A task file that cannot be written stops it and the ones done are put back exactly, so a column is never half renamed; the name comes back and the status bar says why. A name the board has, or none, is refused. **Delete column** is for an empty column (one with tasks says how many, dimmed) and never the last, where tasks are done; its hooks go with it (git keeps them). The status bar says what was done (`renamed in-progress to doing, with its 2 tasks`, `deleted column qa and its hook`). Where the mockup has **When a task lands here** (`2 hooks`), the menu says **Edit board.yml…** with the column's hook count, and the window shows the board's file in Atelier's own editor (the file reader), as opening a task shows its space (David, 4 December 2026): `board / board.yml` in the breadcrumb, ⌘S saves, ⌘W or ⌘[ goes back (⌘W asks first with changes not saved, as in a space), ⌘] opens it again, and a window left there opens there. A board on the defaults gets its columns written first. The board follows the file as it is saved. Hooks are the file's, edited by hand (§11). Sort by, Collapse and Hide are not shown yet: they wait on calls, Collapse and Hide on a drawing (the plan).
- **A task row:** state dot, title, assignee avatar on the right, then one grey meta line: `<id> · <latest activity> · <age>`. Examples: `shortcuts · by pi · 2m ago`, `drag-cards · 2 agents, 1 needs permission · 12m`, `task-store · cargo test · 4m`, `pane-layout · +184 −22 · done 6m ago`, `pty-resize · signed 2d ago`.
- ~~A task in review shows a blue "review and sign off ↵" link~~: gone with the sign-off (§9, revamp item 3); ↵ on any task opens its space.
- Signed tasks go quiet: grey title.
- Drag and drop between columns.
- **A board is renamed where the title bar says it, and has a menu** (David, 7 December 2026, `docs/plans/board-menu.md`): a click on its name in the title bar makes it a field, as a task's title (what is typed read kindly: `Engine Room` is `engine-room`); a right-click on its name, or its row in the sidebar, opens its menu, drawn as a vault's: **Rename…**, **Show in Finder**, a hairline, **Delete board…**. Renaming moves everything named by it: its folder, its tasks' copies (git told where they went), the hooks trusted on it, the window's place and history; its tasks keep their spaces and agents, open spaces told the new name. Deleting is everything goes, as for a task: asked first when it has tasks (how many go, the agents stopped), its folder to the Trash, then each task's state, folder and branch; you go to another board.
- **A task goes to another board by a drop on it in the sidebar** (David, 9 December 2026: "drag and drop a task in the sidebar", `atelier-move-to-board`): while a task row is dragged, a board in the sidebar it can land on is ringed in blue (a 1 px ring, taken from the row's padding so rows stay as drawn), its own board never. Let go, it leaves the board in the frame its file is written (off the UI thread), you stay where you were, and the status bar says `drag-cards moved to landing-page` in grey; one that cannot move (a task of its name there) stays and says why in coral. Its file moves as written, only its `status:` line rewritten when it must be: it keeps its column when the new board has it, else lands in its first (a forgiving reading, no error); a move that starts it with no assignee makes it yours in the same write, as any start. Its space, its agents and its code go with it (§5); its open space is told the new board (new panes get its `BOARD`, `TASK_FILE`, `TASK_DIR`), and its task file pane follows its file. No column's hooks run: going to another board files a task, it does not move its work on (a default: David to confirm; §11). `atl task move <task> --board <b> [<status>]` and MCP `update_task`'s `board` do the same (`ops::move_to_board`). The task menu's Board ▸ the spec offered is not built: the drop is the way in (David).
- **Right-click a task row** for its menu, drawn like the column menu: **Open**, **Move to ▸** (the board's columns, its own marked), a hairline, **Delete task**. Moving writes the `status:` line, as a drag does.
- **Deleting a task** moves its file to the macOS Trash (Finder's Put Back restores it), and its saved layout with it. With live agents in it, a confirmation names them first, since deleting ends them. **Everything goes** (David, 6 December 2026; it replaces "its task folder, worktrees and branches stay", then "its branch stays"): its task folder goes to the Trash with it (the copies of its repos, and work not committed in them, come back with Put Back), and its branch, `task/<id>`, is deleted in each repo once the folder has gone (git first forgets the copies whose folder is gone; a commit only on that branch is git's to recover for a while, not Atelier's to show). Only the local branch: one you pushed, and its PR, stay where they are (a column hook's to delete). A branch checked out elsewhere than its copy, or another branch, is not touched. The status bar says `drag-cards deleted`; what would not go, in coral after it. Nothing about a delete is silent.
- As built (M2.7, `atelier-task-menu`, `atelier-task-delete`, `atelier-task-delete-failed`, `docs/plans/task-menu.md`): **a task can be selected** (David), drawn as the right-clicked row: the sheet's grey with a `#2A2B32` ring, reaching 8 px past its column. ↑ / ↓ move within the column, ← / → to the next column with tasks, to the row nearest the same height; with ⌘ they go all the way, to the top or bottom of the column, or the first or last column with tasks (David); the first arrow selects the task last opened from the board, else the row under the pointer, else the first. ↵ opens it, ⌘⌫ deletes it, ⌥← / ⌥→ move it and it stays selected (with none, they move the row under the pointer), Escape lets go; it follows its task, and goes to the next in its column when its task does. A click still opens a task. A right-click selects the row and opens its menu at the pointer; Move to's submenu opens under the pointer, the task's own column grey and `current`. With no agent live in it, a task is deleted at once and the status bar says, in grey, `drag-cards deleted`, until you go elsewhere. With agents, the dialog names them by harness and counted (`Claude Code and pi are running in this task. Deleting stops them.`; models once hooks report them), with what goes and what stays; Escape cancels and ⌘⌫ confirms. The task file goes first: refused, nothing else happens and the status bar's right says why in coral, with retry; once it is in the Trash, the task leaves the board in the same frame and its space goes, ending its programs, and its layout and log follow. **A task whose file goes any other way** (Finder, `atl`, an agent) also takes its space and programs with it, once the file has been gone 2 s (a task moved to another board is a removal then a write); a file that only cannot be read keeps them.
- Until the features behind them exist, the board draws no control that does nothing: the column `···` and `+` come with the column menu and new task (M2.5). Before agents report (M3.2), a task's dot says what its column says: idle, quiet in the last column (since the unread rule, §7, review is no exception: its link offers the sign-off, its dot is its agents'); its meta line is `<id> · <age>`, the age from when its file last changed.
- **An assignee's avatar** (David, 6 December 2026: "we want avatar, I changed my mind"; it reverses the calm card's "No avatars" below): a small circle, 18 px, at the card's top right, beside its title. `assignee:` is read as a GitHub username (`assignee: xd4v`), and its public avatar (`github.com/<user>.png`, no key, no API) is fetched with the system's `curl` off the UI thread, kept per Mac in Atelier's folder (`avatars/`) and fetched again after a week, the old one kept when that fails. Until it is loaded, and when there is none (offline, no such user, a name that is not a username), the circle holds the assignee's initial in the quiet tone. Each user is loaded once a launch. A card with no assignee has no circle.
- **Calm** (David, 5 December 2026, `atelier-board-calm`, M5.8; it supersedes the avatar and the link on every review card above): a card is its dot, a title of at most two lines (cut with `…`) and one meta line never wrapped, its quiet part cut first: `<id> · <code> · <age>`, or while something is doing in it, that, the word in the primary tone and for how long (`testing 16s`: a test run; `running` another command; `thinking` an agent with nothing running; `needs permission`, `needs you`, `done` until seen; `2 agents, 1 needs you`). ~~No avatars~~ (an assignee's circle since 6 December 2026, above). `review and sign off ↵` shows on the card under the pointer or selected, on the selected grey (the drawing's hover ground reaches 12 px past the column; built as the selection ring's 8 px, one shape for both). The last column is quiet: secondary titles in the regular weight, no meta line, its 8 newest then `27 more`, which shows the whole column until you leave the board. The status bar says `2 agents working · 1 waiting on you · 3 to review`, every board's tasks in review counted, a click on it opening the sign-off of the one waiting longest, then the next.
- **The done timeline** (David, 6 December 2026, `atelier-done-timeline`, `atelier-done-range`): a board's tasks in its last column, a day at a time, newest first (`today · sun 6 dec`, `yesterday · sat 5 dec`, `fri 4 dec`, the year said once it is not this one, each day's count at its right). Each row: when it got there (`17:52`), its quiet dot on the day's rail, its title, id, what its code changed (`+210 −34`) and its assignee. When it got there is the vault's history's (each move is an auto-commit line, `m4-2: review → done`), else its file's time; read off the UI thread, again only when the tasks there or the range change. The breadcrumb says `atelier / done / last 28 days ▾  35 tasks`; the range menu offers last 7, 28 (the default) and 90 days, this year, all time, and a custom range typed `8 nov 2026` (or `2026-11-08`), ↵ to apply, one that cannot be read said in coral. Opened by the command **Done timeline** (⇧⌘P, no key), from a board or a task's space; ↑ and ↓ go through it (⌘↑ and ⌘↓ to its ends), ↵ or a click opens the task's space, ⌘[ comes back. A place of its own, saved with the window. Board-only commands are listed in ⇧⌘P there too (its keys are the board's) and do nothing.
- **Shortcut hints** (David, 6 December 2026, `atelier-tip-rules`; 1 s, not the drawing's 3, then 2, which were slow): a control with a shortcut, the pointer resting on it 1 s, shows a hint below it, its left edge on the control's (above when there is no room below; its right edge on the control's when there is none to the right): the command's name and keys as Settings › Shortcuts has them, following a change of keys. After one, the next control shows its at once, until the pointer has been off controls for 1 s. A click, a key or a scroll hides it, and none shows on that control again until the pointer has been on another. Never on a control without a shortcut. Hinted: the sidebar toggle, Settings, the task file toggle, the task file's edit or preview, find's next and previous, a tab's close. Not the `+`: its menu, open under the pointer, says its keys already. The rules are `hints::Hints`, apart from drawing.
- **An empty board says so** (David, 6 December 2026, `atelier-empty-first-run`, `atelier-empty-board`, `board_view::empty`), under its first column's header: a title in the card title's weight, one sentence, and New task. While the whole vault has no task (the first run): `no tasks yet`, `A task is a markdown file. Each one opens in its own space, where an agent works on it.`, and **New task ⌘N** as its solid button. A board empty while others are not: `ideas is empty`, `Add a task, or put a markdown file in boards/ideas.`, and New task ⌘N as a link. Its first task, and it says nothing.
- **A vault with no board says so** (`atelier-empty-vault`), in the main area: `notes has no boards` (its name as the switcher says it), `~/code/notes/boards/ is empty. A board is a folder in it; Atelier writes the board.yml for you.`, and **New board ⇧⌘B**, its solid button. Its first board, and it shows that.
- **No agent connected is said** (`atelier-empty-first-run`'s status bar): while no agent's profile on this Mac has Atelier's hooks (`connect::any_connected`, read at launch off the UI thread, kept current by Settings › Agents) and no agent has reported, the status bar's left says `no agents connected · connect`, connect opening Settings on Agents. Once one is, or one reports, its counts take the place as ever. Only there: a pane's header says nothing of it (David, 6 December 2026: it would repeat on every shell).
- Each column scrolls on its own and lays out only the rows in view, so a 1,000-task board scrolls at about 1 ms a frame; when the columns do not fit at 220 px each, the board scrolls sideways rather than wrapping them.
- A window reopens on the board it last showed (`.atelier/windows.json`).
- **Moving a task** rewrites only its `status:` line (its comment kept), off the UI thread; the row moves in the frame you let go, and a write that fails puts it back and says why in the status bar. A drop lands on a column, not a slot: the board sorts by last change, so the moved task tops its new column and the others keep their order. While a row is dragged it is veiled to 65%, a copy follows the pointer, and the header hairline of a column it can land in turns blue; Escape lets go of it where it started.
- ⌥← / ⌥→ (on a board only; in a terminal they move by word) move the task under the pointer to the next column, and keep moving that task until the pointer moves, so a second press never takes whatever row slid under it.

### ~~Views (the `▾` in the breadcrumb)~~
- Removed before they were built (revamp item 11, David, 5 December 2026): saved filters are not on the core loop. "Needs me" is already the status bar's `1 waiting on you`; filtering can come back if people ask for it. The board shows every task, the breadcrumb has no `▾`, and ⌘F is not bound.

### Space (opening a task)
- **A terminal pane by default**; panes split right (⌘D) and down (⇧⌘D). **A new pane opens in the folder of the terminal in focus** (David, 7 December 2026: ⌘D opened at `/`), as a new tab does; from a pane showing a file, in the space's terminal's folder; with none, in the task's folder, never the app's own.
- Focus moves by direction (⌥⌘ + arrow): left and right step through the focused pane's tabs first, then on to the pane beside at the end of its strip, landing on the tab that pane shows; up and down go from pane to pane. The pane on a side is the nearest, then the one overlapping most. It never wraps round. ⌃⇧H / J / K / L move the focused pane's nearest divider that way, 5% of its split a press; ⌃⇧⌘= evens out the splits, nested ones included; ⌘R renames the focused tab in its pane's strip (Return or clicking away keeps the name, Escape leaves it), and the name lives with the tab.
- With more than one pane, the focused one is drawn at full strength and the others at 65%, so where you are reads at a glance (the caret alone does not).
- Panes meet on a 1 px hairline, grabbed across 7 px; no pane gets smaller than 176 × 120 px (about 20 columns and 2 rows). A pane's new size reaches its program once it has held still for 100 ms, so a drag costs one resize. A pane closes when its program exits, except the last, which shows how it ended.
- **A file's tab right-clicked offers Show in Finder** (David, 7 December 2026): a file read or the task file, its tab in a strip or its pane's header alone, a menu at the pointer drawn as a board's. Other tabs have none.
- **⇧⌘T reopens the tab you last closed** in this space; pressed again, the one before (the last 10, kept while the app runs). It comes back where it was: in its pane at its place in the strip; a pane closed with its last tab comes back beside the same pane at the same ratio while that pane is still there, else split right of the focused one. A shell reopens in its last folder, under its name; an agent pane resumes its session and comes back waiting on you, as on relaunch. Its old output does not come back: its program has ended.
- **Tabs in panes**, as in cmux: a pane holds one or more terminals as tabs, side by side in a strip along its top. ⌘T opens a shell tab in the focused pane, in the focused tab's folder; ⇧⌘] and ⇧⌘[ step through them, ⌃1 to ⌃9 pick one by place; ⌘W closes the focused tab, and its pane with its last. A tab drags along its strip, or onto another pane's strip; ⌥⇧⌘[ / ⌥⇧⌘] move it along the strip and ⌥⇧⌘ + arrow into the next pane that way. ⌘D and ⇧⌘D split into a new pane with one shell tab.
- **Every tab carries its own dot.** An agent in a tab you are not looking at still shows lime or blue on that tab, so splitting never has to be the only way to keep an agent in view; ⇧⌘U opens the waiting tab itself. With one tab, the strip is the pane header as drawn in `atelier-space`; the second tab is what makes it a row of tabs (§18 item 14). A tab is what the agent protocol calls a pane: the pane id in its environment, `atl status`, `read_pane` and `run` all name the tab.
- **Tab header:** for an agent, its harness and model plus its state on the right (`● Claude Opus 5.5 high · thinking`, `● Claude Haiku 5.5 · needs permission`); for a shell, `zsh`; for the task file, `drag-cards.md` with edit and preview icons.
- As built (M1.8, M1.7, `atelier-tabs`): the strip is 34 px on `#0B0C0F` over a hairline, as tall as the one-tab header, so a second tab never moves the pane's text. Each tab is its dot, its label and, under the pointer, a 10 px close in a 20 px target; the shown tab sits on the ground over the strip's hairline, joining its pane; the others are grey, white under the pointer or while their agent waits on you. The strip stays boxed (David, 5 December 2026: not the revamp handover's underline; `atelier-review`, `atelier-review-comment`, `atelier-check-failed` and `atelier-move-confirm` are redrawn with it). There is no `+` (David, 5 December 2026, revamp item 9): ⌘T opens a terminal tab and an agent is started by typing its name there (`claude`, `pi`, `codex`), ⌘O a file, ⇧⌘E the task file. ~~⌥⌘T, a Claude Code tab told its task~~: removed with every agent Atelier started (§3, David, 6 December 2026). What the header says at the right of its name (an agent's state, a run's outcome, the task file's clash) stays at the right of the strip for the tab shown: the mockup draws strips alone, and dropping it would hide a failed run. ⌘R names a tab in its strip. **A pane's name is at most 240 px, about 33 characters, in its tab and in its header** (David, 8 December 2026: a command an agent ran, as a tab's name, ran across the pane): the rest is cut with an ellipsis. ⇧⌘T keeps what each closed tab comes back as: a shell's folder, an agent's session, a file's path; a run's own pane, Atelier's to fold away, is not kept. ⌘O asks with the system's open panel, which starts where macOS last left it (GPUI's panel takes no folder). A file in a tab is editable (David's rule in `atelier-tabs`): `drag.rs*` until ⌘S saves it, atomically and only over what was read; an agent's change under your edit is said in coral at the right (`changed on disk: ⌘S writes over it`), your text stays, and the next ⌘S writes over it; a save that meets a change not yet seen is refused and says the same. Not edited, it follows the disk as before. ⌘W on unsaved changes says `unsaved: ⌘S saves, ⌘W again closes without` and closes on the second; an agent's `close_pane` leaves it open. A tab dragged is veiled at 65% where it was with its copy under the pointer, and a blue hairline shows where it lands: between two tabs, under a pane's strip (its end), or along a side, within a quarter of the pane, for a pane of its own; Escape lets go of it. **A pane with one tab drags by its header, as that tab** (David, 7 December 2026: "drag and drop panes and tabs"): onto another pane's strip or header it becomes a tab there, onto a side it moves there; while dragged the whole pane is veiled at 65%, and a drag shows no landing where letting go would change nothing (a tab beside itself, a pane on itself). A press that does not move is a click, as before.
- Several agents can work in one space; each tab carries its own state.
- **A running command says so.** The pane header shows it with its elapsed time (`cargo test · 2m 14s`), and `quiet 1m` in grey once it has printed nothing for 60 seconds: slow keeps printing, stuck goes quiet. The task row's meta line says the same (`task-store · cargo test · 4m`).
- **Long runs pop into view.** A command an agent starts with MCP `run` gets a real terminal pane beside the agent's, shown once it has run for 10 seconds (quick commands never flash a pane), without taking keyboard focus. Ctrl-C stops it (twice insists), ⌘W closes and stops it. Its header settles to `ok · 2m 10s`, `failed · exit 101` in coral, or `stopped by you · 2m 14s` in grey. A successful run folds away when the agent's turn ends; a failed one stays until you close it. **An agent's new pane goes beside its own when that is the only pane, else into the pane next to it** (David, 9 December 2026: not a new pane each time), as a tab shown there (unless you are typing in it), focus left where it is; alone with no room, a tab of its own pane. A run still going after its 10 seconds is so never left out of view (a prompt waiting on him was hidden), and **`run`'s `show_now` shows it at once**, for what the person types into (a token, a prompt). `open_pane` places its pane the same way, its direction for the pane beside an agent's alone.
- **When an agent uses its own shell instead,** its `PreToolUse`/`PostToolUse` hooks still put `running cargo test · 1m 04s` in its pane header, and Esc in that pane interrupts it as the harness always does. Atelier only observes those commands; it never rewrites one.
- **Markdown pane:** plain-text editing with highlighting (§16's syntax colour, `atelier-file-reader-syntax`) + a rendered preview toggle (⌘E in it, David, 5 December 2026; ⇧⌘E opens it). No WYSIWYG. It closes like any pane; a toggle at the title bar's top right (in a space) closes it or brings it back beside the focused pane, and Show task file in ⇧⌘P does the same. Its edits save on their own and merge with an agent's edits to the same file; only a clash on the same lines asks you, and the side not kept is saved, never lost (`docs/plans/opening-a-task.md`).
- As built (revamp item 9a, `atelier-review`'s preview): the task file's header has one icon to the other mode (David, 5 December 2026: the eye while editing, the pencil while previewing; 24 px, grey, brighter under the pointer), and ⌘E in the pane switches them (only there: in a shell ⌘E does nothing); ⇧⌘E opens or closes the task file, as the title bar's toggle does. The preview is our own small reading of markdown (`core::markdown`, no crate): the frontmatter as one quiet 12 px line of `key: value`, `##` headings 12 px and quiet over a hairline, paragraphs at 14 px with a 62-character measure, lists with their markers as written, inline code on a wash (`colour::CODE`, the hairline's value: David, 9 December 2026, code did not show, the text being one family and one tone; the mockup's 13 px is 14, two sizes, §16), `**strong**` in the second weight and the bright tone, `*emphasis*` in italic (the bundled italic faces), a link reads as its text, comments say nothing, and the title is left to the breadcrumb. Fenced code, quotes and rules are not drawn in a mockup: code is 12 px inset like a list, a quote a quiet paragraph, a rule a hairline. It follows the file as an agent writes it (read again only once the text changed) and keeps the editor's merge with yours. The review layout shows the task file in its preview; the choice is kept with the space.
- **Any markdown file previews as the task file does** (David, 7 December 2026: "since it works for the task file, why not any markdown file"): a `.md` or `.markdown` file open in a tab has the same icon and ⌘E, the same blocks drawn, following the file as it changes; its own `# title` is kept (only the task file's is in the breadcrumb). A tab left in its preview comes back in it. **Its headings are a document's** (David, 7 December 2026: the task file's quiet labels made a title look like a caption), within the two sizes, by weight, tone and space: the title semibold over a hairline, a section semibold, what is deeper semibold and secondary, each with more space over it than under (`PREVIEW_H1_SPACE` and on); ~~the task file keeps its mockup's labels~~: **the task file's too** (David, 9 December 2026), its title left to the breadcrumb, so `atelier-review`'s quiet labels are no longer drawn. **A table is drawn as one** (David, 9 December 2026: it read as a paragraph of pipes): `| a | b |` over `| --- | --- |`, its header in the second weight, a hairline under each row, at 12 px, its columns sharing the width by their longest cell (4 to 48 characters' worth, `PREVIEW_COLUMN_CHARS`) so every row lines up and long cells wrap in theirs; pipes without the line under a header stay a paragraph, `\|` is a pipe in a cell. Its cells are selected, copied and found as any text. Not drawn in a mockup. **A preview's text is selected and copied as a document's** (David, 8 December 2026), the task file's too: a drag from its text selects across headings, paragraphs, lists and code in reading order, washed as a terminal's selection; ⌘C copies it as read, without markdown's marks (`**`, a list's markers). In its text, ⌘C is the editor's own.
- **Pane layout auto-saves on every change** (sizes stored as ratios, not pixels) and restores on reopen. Agent sessions reattach when the harness supports it; otherwise the pane reopens on a shell in the same folder. ~~Scrollback isn't saved (size and secrets).~~ **A shell pane comes back with what it showed** (David, 6 December 2026: "save the terminal's history", as cmux does): when Atelier quits, each shell pane's screen and history (its 10,000 lines at most, colours and styles kept, a wrapped line wrapping again at the new width) is kept, and when its space reopens the pane starts with it, a quiet `restored · 3h ago` under it and the shell's new prompt below. It is only shown: nothing is run again, and a program that was running stays stopped. Kept on this Mac only, in Atelier's own folder (`histories/`, a folder per task, readable only by you), never in the vault, so never in git; a clone starts fresh. An agent's pane comes back by its agent's resume, which redraws its conversation, never with what it kept; it keeps its history all the same, for search. A full-screen program (vim) keeps nothing of its screen; images come back blank. Read as Atelier quits (a full pane in about 15 ms), so a crash keeps what the last quit kept. Deleting a task forgets its histories for good, not to the Trash. Each shell's folder is asked of the system when the space is saved, so a `cd` counts without help from the shell. A space file Atelier cannot read (damaged, or written by a newer version) is left as it is: the space opens fresh, the status bar says why, and nothing is saved over it. `.atelier/` holds its own `.gitignore`, so it stays out of git whatever the vault ignores.
- **Quitting Atelier ends every pane's process, agents included.** PTYs live in the app process, as cmux's ordinary terminals do; there is no background daemon in v1.
- **Restore on relaunch:**
  1. Relaunching reopens where you left off: the board, or the space you had open.
  2. Agents resume only when their task's space opens, never all at launch. The pane runs the harness's own resume command (`claude --resume <session>`, pi's equivalent) with the session id captured from its hooks; `atl status` forwards it into the space file. Shells reopen in their last folder.
  3. A resumed agent comes back **waiting on you** (blue), not working: its interrupted turn does not continue, so your move is the truth.
- Every pane gets env vars: `TASK_ID`, `TASK_FILE`, `TASK_DIR`, `TASK_BRANCH`, `BOARD`.
- **⌘-click opens what a pane shows.** Holding ⌘ over a path or a URL in a terminal pane underlines it in blue, but only a path that exists, so `staff` or `Dec` in an `ls -l` listing never light up. Paths can be absolute, `~/`, or bare names (`Cargo.toml`, `crates`) relative to the pane's current folder: shell integration's (§8), else the foreground program's. OSC 8 hyperlinks that programs print count too. ⌘-click opens a folder in Finder, a URL in the default browser, and any other file in Atelier's **file reader**, a pane beside the one clicked; `src/main.rs:42:5` opens at line 42. The existence check runs off the UI thread; the underline appears when it answers.
- As built (M2.6): the underline is a blue hairline at the foot of the text, with a pointing hand; a ⌘-click on a link does nothing else (no selection, nothing told the program). Names with spaces are found quoted, escaped, or by trying the words a single space apart around the pointer (two spaces end a run, as between `ls -l`'s columns), the longest that exists winning; punctuation around a name is not part of it, a URL keeps its balanced parentheses, `file:line:col` and grep's `file:line:` open at the line, and a path that wraps onto the next line is read whole. A `file://` link, printed or OSC 8, opens as a path. **The file reader** (`atelier-file-reader`): since tabs (M1.8), each file opens in a tab of the pane beside the one clicked (to its right, else its left, else a new pane split right), and a file open already is gone to, at the line asked. It takes the keyboard, so ⌘W closes it; it follows the file live, keeping your place; it comes back with its space after a relaunch. A file that is not text, or larger than 16 MB, is said with "show in Finder" (an 8 MB file opens at its middle in about 2 ms). **An image file shows** (David, 6 December 2026): PNG, JPEG, GIF or WebP, known by its first bytes, at its size on this screen (a 2x screenshot at half its pixels), shrunk to fit and never enlarged, at the top left within the reader's 16 px padding; no zoom. It is decoded off the UI thread once per read, and follows the file like text does, so an agent taking a screenshot again shows the new one; one that cannot be decoded says `shot.png could not be shown` with "show in Finder". The decode is the terminal panes' own (`images::decode`). Markdown shows as source until the preview is designed (§18 item 3). **YAML and markdown are in colour** (David, 9 December 2026: `board.yml`'s keys, values, comments and commands blurred in one tone), by the file's name (`.yml`, `.yaml`, `.md`, `.markdown`) and drawn as §16's syntax colour says; any other file stays one tone (§18 item 12).
- **⌘-click opens links in a file's text and in a markdown preview too** (David, 9 December 2026: "on cmd+click, just like the terminal"): what is under the pointer is read as a terminal reads its row (a URL, or a path that is there: `~/`, absolute, or under the file's folder), and in a preview a markdown link (`[text](address)`) opens its address; each opens as a terminal's do (a URL in the browser, a folder in Finder, a file in a tab beside). In a file's text it is the place the click put the cursor, a click and not a drag. A path is looked for beside the file, then, in the task file, in each of the task's copies of its repos (its paths are the repo's); a ⌘-click on a markdown link's text in a file's text opens its address too (David, 9 December 2026). In a preview, as in a document (David, 9 December 2026: "links and file paths are blue and underlined; when clicked, they open"): a markdown link, and a URL or a path written plain that is there (a word with a `/`, an extension or a leading `~`, found off the UI thread once per reading), is blue, something to act on (§16), underlined with a blue hairline, the underline gone while the pointer is on it, the pointer a hand; a click that selects nothing opens it, ⌘ or not. ⌘ held over what a click opens underlines it in blue and makes the pointer a hand, as in a terminal (David, 9 December 2026), in a preview and in a file's text: a markdown link, or a URL or path written plain; ⌘ pressed or let go with the pointer still counts. In a file's text it is the editor's own go-to-definition, the link the definition Atelier finds.
- **⌘-click a task's id opens its space** (David, 9 December 2026: agents name tasks all the time, and the hand reached for it; it works like a path). A task is written three ways: `board/id` (as MCP and `atl` say it), `task/<id>` (its branch) and a bare `id`; it lights up only if it names a task in the vault shown, as a path only if it is there. A bare id on several boards is the one on the board you are on (in a space, its task's), else it is not underlined; `board/id` always works. One order everywhere: a URL, then a path that is there, then a task; punctuation around it is not part of it, as for paths. A ⌘-click takes the window to that task's space, as Go to (⌘P) does: started if it is not running, ⌘[ back to where you were, never a tab beside; its own task's id in its space does nothing visible. It works wherever ⌘-click finds paths: a terminal pane, a file's text, a markdown preview, where a task's id written plain is blue and a link as a path is (so a task file naming another shows it as one). The look is a link's (§16), no new style. The names are read from the vault in memory: a snapshot taken once after the vault changes, so a preview or a pane's row reads it off the UI thread with the paths. A task in another vault is not found (vaults are separate, §4).
- **Out of scope:** embedded browser pane (GPUI can't embed a webview).

### New task (⌘N)
- A sheet over the board, "new task in <board>": **title**, **column**, **repo** (picker), **branch**, **spec** (free text). ~~**start an agent**~~ removed (David, 6 December 2026): the space opens on a shell, and you start what you want in it.
- **Create**, or **Create and open** (⌘↵) straight into its space.
- **The title bar's `+`** (David, 6 December 2026, `atelier-new-hover`, `atelier-new-menu`): a click is a new task; under the pointer it opens a menu, **Task ⌘N** and **Board ⇧⌘B**, the keys as the keymap has them, closed a moment (`NEW_MENU_GRACE`) after the pointer has left it and its button.
- **New board** (⇧⌘B, the `+` menu, `atelier-new-board`, `atelier-new-board-taken`): a sheet, "new board in <vault>": its **name** (lowercase letters, digits and single hyphens; its folder, said under the label: `boards/ideas`) and its **columns**, in order by commas (`todo, ongoing, review, done` until you change them; none, those; `ongoing`, not `in-progress`: shorter, David, 9 December 2026; boards that name `in-progress` keep it). **Create ⌘↵**, its one solid button: checked against the vault in memory, written off the UI thread, and the window shows the board in the same frame; a name taken or not a name is said in its footer in coral, and nothing is written. `atl board new` checks and writes the same way.
- As built (M2.5): ⌘N, the title bar's `+` and a column's `+` open it (a column's chooses that column; the `···` menu waits for something to put in it). Like a Mac sheet it holds the window until it closes (back, forward and ⌘1 to ⌘9 wait). Escape closes it, Tab and ⇧Tab move between fields, ↑ / ↓ change a picker. The **branch** is `task/<id>` (§3): it follows the title until you edit it, and editing it sets the id; emptied, it follows again. The **repo** picker offers the repos the vault's tasks name and the clones this Mac knows, chosen at first as the repo of the board's most recently changed task that names one; "no repo" writes no `repos:`. **Typing in a select narrows its list** (David, 9 December 2026: `data` shows the repo, Return takes it): the options holding what is typed, letters in any case, shown in its box in place of the choice; ↑ ↓ among them, Backspace widens, Return picks the one lit, `no match` when none; opening or closing it lets the typing go. Its list is as wide as its longest option (its box's width at least), so a repo's name is never cut. Below a hairline it offers two ways to a repo not offered yet (David, 4 December 2026), so a first task is never stuck on "no repo": **A folder on this Mac…** (the folder chooser; the repo its `origin` names, linked as this Mac's clone and chosen; a folder with no remote, or an origin that is no address, said in the footer) and **By its address…** (the picker becomes a field: `github.com/org/repo` or any git URL, Return takes it, Escape goes back; the task names it, and opening it offers to clone or link, as for a repo not on this Mac). The picker's list, like the column's, is drawn as every menu is. The spec's label says where it goes (`spec · goes under ## Spec in undo-moves.md`, quiet). Its agent picker (revamp item 2) is removed (David, 6 December 2026: Atelier is a terminal and a board, never choosing an agent for you). The task is checked against the vault in memory, written off the UI thread, and on the board in the same frame; what cannot be made (no title, an id already taken) is said in the sheet's footer, in coral, and nothing is written.

### Go to (⌘P)
- One field over everything: **recent** tasks (with board · column), **boards** (with task counts), **other vaults** (revamp item 10b).
- As built (M5.1, `docs/plans/go-to-and-commands.md`): with nothing typed, `recent` is the tasks you opened, latest first, at most 5 (kept per machine in `.atelier/recent.json`; a task gone is skipped), filled with the vault's latest changed, each with its row's dot; then `boards` with their counts. Typing finds tasks by title or id (`task/<id>`, a branch, reads as its task) and boards, ranked by our own fuzzy match (letters in order; runs, word starts and a prefix higher), at most 8 tasks and 4 boards; nothing matching says `nothing matches`. ↑ / ↓ move across sections, ↵ or a click goes, Escape, the field's ×, or a click outside closes it and gives the keyboard back. The selected row is its grey alone: the mockups' `↵` beside it is not drawn, in go to, commands or search (David, 4 December 2026). A sheet holding the window keeps it closed.

### Search the vault (⇧⌘F)
- Matches across all boards in **titles · task files · terminals** (revamp item 11 of the handover, done with item 12's batch: there is no command log; terminals since 6 December 2026, David: "searching through all terminal panes"), each hit with its board · column and the line it matched, said by its section's first word and its line (`spec :8`, `impl :3`; `body :2` before any section). Footer: "7 matches in 4 tasks · 2 boards", and `titles · task files`.
- **Search finds what a task's terminals show** (`atelier-search`, 6 December 2026): after its file's lines, each named by its pane (a renamed tab's name, else its agent's, `pi`, `Claude Code`, else `shell`). An open space's panes as they are, a closed one's as kept when Atelier last quit (§6 Space). Their text is read off the UI thread as search opens (of closed spaces, at most 64 MB, the latest kept first), then searched as task files are (20 full panes: about 15 ms a phrase); nothing more is kept. ↵ on a task found in a terminal opens its space with that pane focused and the place found selected, brought into view when it is out of it; no find bar opens (David, 6 December 2026), ⌘F is there to look further.
- As built (M5.3, `core::search`): the same panel as go to, at the mockup's 720 wide, with the footer. What you type is found as typed (trimmed), letters in any case (accented letters as typed); it is not a fuzzy match: go to finds a task by its name, search by what is written in it. A task is found by its `# title`, its body (not its frontmatter, nor the `##` lines of its sections, nor a comment alone on its line such as the template's hint; a list's marker is dropped from the line shown), (a `## Commands` an older task kept is its text like any other). Line numbers are the file's. Unfinished tasks first, then the latest changed; the first 6 tasks are shown, each with its first 3 lines, a line far in cut to start near its match; the footer counts all, and says `no matches`. Each task's file is read off the UI thread as the panel opens (10,000 tasks: 124 ms), then each keystroke is searched off it too (under 3 ms), a newer phrase dropping the search before it. ↵ or a click opens the task. A file changed while the panel is open is found as it was when it opened.

### Commands (⇧⌘P)
- A command palette: Split pane right (⌘D), Split pane down (⇧⌘D), Close tab (⌘W), Move pane to a new window, Rename tab, Sync now, …
- As built (M5.1): the same panel as go to. Every named command that works where the keyboard was (a space's in a space, a board's on a board, the app's everywhere), each with its key from the keymap, filtered by the same match; the names live in the keymap with the keys. Running one gives the keyboard back first, then runs it there, as its key would. Sync now and Show task file have no key yet. ⌘P and ⇧⌘P switch the open palette; the same key again closes it. "Move pane to a new window" waits for windows. The mockup's "Close pane" and "Rename pane" are "Close tab" and "Rename tab" since tabs (M1.8).

### App menu
- Settings (⌘,), Shortcuts (⌘/), Theme (dark), Agents (claude · pi), Check for updates, Quit (⌘Q).

### Settings
- Tabs: **General, Agents, Boards, Shortcuts, Theme**.
- **Agents:** one row per harness with version and status:
  - Claude Code (`claude · 2.1.4`, connected, disconnect). Its hooks, written to `~/.claude/settings.json`: `UserPromptSubmit → atl status working`, `Notification → atl status waiting`, `Stop → atl status done`, plus `PreToolUse` and `PostToolUse` on shell commands, observe-only, for the running command (§6 Space, §8).
  - pi (`pi · 0.84.2`, not connected, connect). Codex (not found, install).
  - A connected row says what connecting does in plain words, "its dot follows it everywhere, and it can manage its tasks", then its profile's folder and **show details**, which lists the hooks, Atelier's MCP server and how its tools are trusted, and the files written (David: the hook table alone read as machinery, not as what it does for you).
  - **Connect also gives the agent Atelier's tools** (`docs/plans/registering-mcp.md`): `atl mcp` as its MCP server `atelier`. Its task tools and the two that only read (`wait_for_exit`, `read_pane`) are trusted (David: they change task files, which git keeps); `run`, `open_pane`, `close_pane` and `open_space` ask first, as the agent's own shell commands do (a blanket trust would have let `run` skip them). Claude Code through its own `claude mcp add-json --scope user` (its `.claude.json` is Claude's to write) and one `mcp__atelier__<tool>` rule per trusted tool in `permissions.allow`; pi in its `mcp.json`, `"exposure": "direct"` (pi asks no permissions); Codex in a `[mcp_servers.atelier]` table of Atelier's own at the end of `config.toml`, passing `TASK_ID`, `ATELIER_VAULT`, `ATELIER_PANE` and `ATELIER_SOCKET`, its tools approved but for those four (`approval_mode = "prompt"`). Every pane gets `ATELIER_VAULT`. An `atelier` server that is not Atelier's is left alone and said.
  - **Other, any CLI agent:** call `atl status working | waiting | done` from the agent's own hooks, with `--session <id> --resume '<command with {session}>'` to come back after a relaunch. `TASK_ID` is already set in every pane.
  - As built (M3.3, `docs/plans/connecting-agents.md`): all three connect, each profile on its own row (`~/.claude`, `~/.claude-*`, `~/.pi/agent`, `~/.pi/agent-*`, `~/.codex`). Claude Code and Codex get hooks merged into `settings.json` / `hooks.json` (Codex: `PermissionRequest` for waiting, and Codex asks once to trust them); pi gets one extension file of Atelier's own, `extensions/atelier.ts`. Every hook runs the `atl` beside the app by its full path; without it nothing connects. The file as it was is backed up first (Atelier's `backups/`), connecting twice is once, and disconnecting gives it back byte for byte unless something changed it since (then only Atelier's hooks come out); a config behind a link stays a link. `atl status running` is an agent's own shell command (`running cargo test · 1m 04s`); its message says `needs permission`. Checked against the real agents (the plan's "Checked against the real agents"): Claude Code's wait is its `PermissionRequest`, at once, and of its `Notification`s only the kinds that wait on you count (its `idle_prompt`, a minute after every turn, does not); `PostToolUse` matches any tool, so an approved edit is working again. No hook fires between an approval and the run, so Enter in the pane of an agent asking a permission is the answer: it works again, running what it asked to (David: only a sent message, or an answered prompt, makes an agent busy; typing does not). An agent pane comes back on relaunch by the command its own hook said, typed into the pane's shell, blue (David, 6 December 2026: Atelier knows no harness's resume): each hook says `--resume '<command>'`, `{session}` standing for its session, and connecting writes it for the profile (`CLAUDE_CONFIG_DIR=… claude --resume {session}`, `pi --session {session}`, `codex resume {session}`). **An agent comes back in the profiles it ran in** (David, 7 December 2026: pi started as `pi-personal` runs its Claude bridge in `~/.claude-personal`, which its resume line did not say): `atl status` runs in its agent's environment and puts in front of the line each profile variable set there that the line does not set (`CLAUDE_CONFIG_DIR`, `PI_CODING_AGENT_DIR`, `CODEX_HOME`), so nothing is configured per profile or per repo, and an extension written before needs no reconnect. A hook that says none resumes nothing: its pane comes back a shell. Hooks connected before say none, and read as out of date until connected again; a space saved before comes back without its agent once. An agent not found shows no install link (not one I could vouch for). **No agent found at all** (David, 6 December 2026, `atelier-agents-none`): the page says `No agent found on this Mac`, that Atelier looked for claude, pi and codex on your PATH, and links each one's docs as its own files name them (`code.claude.com/docs/en/overview`, `github.com/earendil-works/pi`, `github.com/openai/codex`), never an install command; **Look again ⌘R**, its solid button, and it looks again each time the window comes back to the front; then any CLI agent's way in (`atl status`).
- **Boards** (revamp item 12, `atelier-settings-boards`): this Mac's, kept in its `settings.json` beside its vaults, read key by key (one missing or odd keeps its default), and each switch applies from the next move or agent. A write that fails is said in coral on the page until one works. **Confirm before hooks run** (on): a move asks before each hook until you trust it (§11); off, hooks just run, and a failing one still stops the rest and turns the task coral. **Open the column's layout when a task arrives** (on): off, a task arriving keeps its space as it is (§9 Review is a layout). ~~**Ask the agent to write ## Implementation**~~: removed with the prompt Atelier typed (§3, David, 6 December 2026). **Open on what changed since you looked** (on): off, a diff opens on the whole branch; its header switches either way. **Fold tests** and **Fold generated files and lockfiles** (on): off, those open like any other file; both read at the diff's next read, so an open space follows. Left out of the handover's page: **Template** (there is one template; a choice of one is a control that does nothing) and **Hide whitespace-only changes** (the diff cannot, and it would be new diff surface). Two of its dropdowns are switches: Compare against had two choices, and Fold's three kinds are the diff's two (lockfiles fold as generated). The window shows the tabs that work: Agents, Boards and Shortcuts.
- **Shortcuts:** click a shortcut to change it ("press keys", and a quiet **cancel**; Escape cancels too, never printed), Reset all. The mockup (revamp item 12d, from the handover with our keys: ⌘B, ⌃⌘1–9, ⌘O, ⌘E, ⌥⌘→) shows 21 of the defaults below; Sign off and Send back are gone with the sign-off. As built (M5.5a, `keymap::ROWS`): every command run by name has a row, in §6's four groups, two by two; the numbered families (boards, tabs, vaults 1 to 9) are rows whose keys stay. The search field finds rows by name; the groups scroll between it and the footer. A click on a row takes the next keys pressed: a shortcut needs ⌘, ⌃ or ⌥ (`A shortcut needs ⌘, ⌃ or ⌥: that key would be typed.`), and keys another command has where both work (the app's anywhere, a space's in its terminals, diff, hook output and task file) are refused and named (`⌘K is Clear the pane's already.`), the row still listening. Taken, they apply at once: every screen saying a key says the new one, and GPUI's bindings are made again. Your keys are this Mac's, kept in `settings.json` by command name; choosing a default again forgets the choice; one the file holds that is not a command on the page, or not a shortcut, is left out. Reset all shows while you have chosen keys. The defaults are cmux's wherever both apps have the action, so hands trained there work here; Atelier's own actions keep their keys (⌘↵ moves a task on, where cmux zooms a pane). Defaults:

  | | |
  |---|---|
  | **navigate** | |
  | Go to task or board | ⌘P |
  | Commands | ⇧⌘P |
  | Search the vault | ⇧⌘F |
  | Back / forward | ⌘[ / ⌘] (and a mouse's back and forward buttons, anywhere in the window; not ⌘← / ⌘→, which move to the start and end of a line in text and in the terminal) |
  | Up to the board (David, 9 December 2026: from a task to its board, whatever came before; from a board's file or repos.yml too, by ⇧⌘P where the keyboard is in its text, whose ⌘↑ is the text's top; on a board and its done timeline ⌘↑ stays the column's top) | ⌘↑ |
  | Next task waiting on you | ⇧⌘U |
  | Board 1 to 9 (current vault) | ⌘1 to ⌘9 |
  | Board above / below, on a board (in a space these keys focus panes; none past the first or last) | ⌥⌘↑ / ⌥⌘↓ |
  | Vault 1 to 9 | ⌃⌘1 to ⌃⌘9 |
  | Toggle sidebar | ⌘B |
  | **tasks** | |
  | New task | ⌘N |
  | New board | ⇧⌘B |
  | Select a task | ↑ / ↓ / ← / → |
  | Select the top / bottom of the column, the first / last column | ⌘↑ / ⌘↓ / ⌘← / ⌘→ |
  | Open / delete the selected task | ↵ / ⌘⌫ |
  | Move task left / right (the selected one, else under the pointer) | ⌥← / ⌥→ |
  | Diff: the task's, as a tab, or where it is (in a space) | ⇧⌘G |
  | Send the lines selected in the diff, or a hook's output, to the agent | ⌘L |
  | Retry a move a hook stopped (in a space) | ⌘↵ |
  | **panes** | |
  | Split right / down | ⌘D / ⇧⌘D |
  | Close tab (its pane with the last) | ⌘W |
  | Reopen closed tab | ⇧⌘T |
  | New tab | ⌘T |
  | Next / previous tab | ⇧⌘] / ⇧⌘[, ⌃⇥ / ⌃⇧⇥ |
  | Open a file in a tab | ⌘O |
  | Tab 1 to 9 | ⌃1 to ⌃9 |
  | In a terminal, the caret a word back / forward, to the line's start / end; delete a word, to the line's start (as Terminal.app, cmux and VS Code send them: `ESC b` / `ESC f`, `⌃A` / `⌃E`, `ESC DEL`, `⌃U`) | ⌥← / ⌥→, ⌘← / ⌘→, ⌥⌫, ⌘⌫ |
  | Move tab left / right in its strip | ⌥⇧⌘[ / ⌥⇧⌘] |
  | Move tab to the pane left / right / up / down | ⌥⇧⌘ + arrow |
  | Focus left / right (through tabs, then panes) / up / down | ⌥⌘← / ⌥⌘→ / ⌥⌘↑ / ⌥⌘↓ |
  | Resize pane | ⌃⇧H / J / K / L |
  | Even out splits | ⌃⇧⌘= |
  | Rename tab | ⌘R |
  | Show or hide the task file | ⇧⌘E |
  | In a markdown file, the task file's or another's, edit or preview | ⌘E |
  | Clear the pane, scrollback included | ⌘K |
  | Clear screen, keep scrollback | ⇧⌘K |
  | Find in the pane; next, previous | ⌘F; ⌘G, ⌥⌘G |
  | Terminal text bigger / smaller / reset | ⌃⌘= / ⌃⌘- / ⌃⌘0 |
  | **window** | |
  | New window (not built; ⇧⌘N kept for it) | ⇧⌘N |
  | Full screen | ⌃⌘F |
  | Settings | ⌘, |
  | Quit | ⌘Q |

- **Theme:** dark only for now (David, 6 December 2026: no light theme, so no Appearance choice; `docs/plans/settings-theme.md`). Drawn: appearance Dark / Light / Match system; font (JetBrains Mono) and size pair (12/14, 13/15, 14/16); terminal font (same as app); the three colours (agent, you, failed) editable; breathing dot (off when macOS reduces motion); terminal uses Atelier colours; cursor block / bar / underline.

### First run
- "Your atelier". **Start fresh:** choose where the vault lives (movable later), Create (⌘↵). **Or join a team:** paste the git remote of an existing vault, Clone. It says what a vault is first (revamp item 10): "A vault is a folder of boards, and every task is a markdown file in it, versioned with git. Start with one; add more from the sidebar later, one per client or side of your life." The folder it suggests stays `~/Atelier`, not the handover's `~/Atelier/work`: `atl` outside Atelier finds a vault there.
- As built (M2.5): shown when there is no vault where Atelier looks: `ATELIER_VAULT`, else the vault this Mac remembers (`settings.json` in Atelier's Application Support folder, written by the first run), else `~/Atelier`; `atl` looks in the same order. **Create** makes `boards/` with one board, `tasks` (default columns), and runs `git init`, only in a missing or empty folder: any other folder is refused, since on a case-insensitive disk `~/Atelier` can be a code repo. **choose…** is the system's save panel (a place and a name). **Clone** puts the team's vault where the vault field says, and refuses what has no `boards/`. ⌘↵ in the remote's field clones rather than creates. Git runs off the UI thread; while it works the button's row says so, and a failure is said there in coral. Then the window becomes the vault's board.

### Open
- [x] **Find in a terminal pane** (David, 6 December 2026, `atelier-find`): ⌘F opens a bar over the pane's top right, under its tabs: its field, `2 of 3`, previous, next and close. It finds the phrase as typed, letters in any case, not a pattern (as search does), in the screen and its history, a line wrapped onto the next read as one, at most 1,000 places (`1 of 1000+`), off the UI thread. A new phrase shows its newest place; ⌘G or ↵ the next, ⌥⌘G or ⇧↵ the one before, round at either end. The place shown is lit in the selection's wash and selected (⌘C copies it), brought into view only when it is out of it; the others are washed quieter. Its light is find's own, not the selection's: a shell's line editor redraws the line you type (clearing it, and the emulator's selection with it), and the place stays lit. Output finds again, at most every 150 ms however much comes (`motion::REFIND`), keeping the place shown and the view where they are. Escape or × closes it, the place kept selected and the keyboard back in the pane; `no matches` when there are none.
- **Find in a file, and in a markdown preview** (David, 9 December 2026): ⌘F opens the same bar over a file's text (the reader's, the task file's), on the editor's own search: every place lit, ⌘G and ⌥⌘G (and Return, ⇧Return) to the next and the one before, the place brought into view; and over a markdown preview, the places lit in its text as a terminal's are (the one shown in the selection's grey) and brought a third of the way down when out of view. ⌘E with it open finds again in what shows. Escape closes it, the keyboard back in the text or the preview. A file's editor never opens its own search panel.

---

## 7. Agent signals: Decided

The product's job is to make agents' state felt at a glance. **One 6px dot, six meanings** (revamp item 8, `atelier-task-states`), used everywhere (sidebar, task rows, pane headers, status bar):

| State | Dot | Meaning |
|---|---|---|
| idle | hollow grey ring | Queued. No agent yet. |
| thinking | lime, breathing slowly | An agent is working. |
| waiting on you | blue | Stuck on you (a question, a permission), or its turn over and not seen yet: your move. |
| automating | violet, breathing slowly | Its column's hooks are running. |
| check failed | coral | A hook failed in its column. It stays there. |
| done | solid dark grey | In the last column. It goes quiet. Its card says `done 2d ago`. |

- **Lime only where an agent is working. Blue only where you can act.** Coral for failure, danger and destructive actions.
- Agents report their state through **`atl status working | waiting | done`**, called from their own hooks (§6, Settings → Agents). `TASK_ID` in the pane's env tells `atl` which task.
- **A dot never moves a card.** `done` (Claude Code's `Stop`, which fires after every turn) turns the dot blue and nothing else. Moving a task to review is explicit (§9, §11).
- **An agent that stops working waits on you, like an unread message** (David, 7 December 2026, restoring "blue is unread" below after the 5 December rule was read as stuck-only: "whenever the agent stops working, it tells me"): done with a turn, stuck on a question or a permission, it is blue, counts in `waiting on you`, notifies and is ⇧⌘U's, everywhere its dot shows (row, sidebar, Go to, the palette's search, its pane). Its turn over is read once its pane is on screen in the active window, and goes quiet; a question or a permission stays until you answer. Its card says `done` and its age while unread.
- ~~**Blue is an agent stuck on you**~~ (David, 5 December 2026, with `atelier-board-calm`; superseded 7 December): only an agent asking a question or a permission was blue; a turn over lit no dot.
- ~~**Blue is unread.**~~ (as it was) A turn over is blue until you have seen it: its pane shown in the space on screen, the window active. Seen, the agent goes quiet, like a message read: its pane header keeps the hollow ring and says `done`, and nothing else shows it (no row dot, no sidebar dot, not in the status bar's count, not ⇧⌘U's). A turn that ends while you watch is seen as it ends. An agent stuck on you (a question, a permission) stays blue until you answer, seen or not. Its next turn over is unread again. A resumed agent comes back quiet if its last turn was seen (the space file keeps `seen`), else blue.
- **One rule for every task, in every column:** a row's dot is its agents' (lime working, blue stuck on you), else violet while its column's hooks run, else coral while a check failed in its column (its card says which, in place of its age as what it is doing is, so a narrow column cuts neither (David, 8 December 2026: `m5-4 · 2… · × merge into main failed`); §9 Checks: a hook failed after the task landed), else quiet (the hollow ring; solid grey in the last column, `done`). An agent at it says so first: fixing a failure, the dot is lime. The same dot in Go to and search. **While its hooks run, a task's dot breathes violet** (David, 9 December 2026, with moves landing at once, §9; §16: violet means automation): from the first hook starting to the last one ending (or failing, or cancelled), whatever moved it (you, an agent, a pull), on the curve lime breathes (one motion for "something is at work"; a blink would read as an alarm), still when macOS reduces motion. Its card says the hook and for how long, as it says `testing 16s`: `merge into main 4s`, the word in the primary tone, drawn again each second while it runs (it replaces `checks running`). A confirmation waiting on you is not automating: no hook runs until you answer, and the dot is as it was. A retry goes violet again, then quiet or coral. Not the sidebar (its dots are agents', one per agent) and not the status bar's line (it counts agents). A task in review is not blue for being there. **A task arriving in a column whose hooks are gone is no longer failed there** (David, 9 December 2026: M5.4 stayed coral in done after its hook was taken out): an arrival that runs no hooks replaces what an earlier one in that column left. **A title is two lines at most, the second cut with `…`** (David, 8 December 2026: the second ran on and was clipped mid-letter at the row's edge). A pane with an agent never lists the agent's own program (`pi --session ...`) as its task's running command.
- **An agent lives as long as the command it runs in.** When its shell is back at its prompt (`/exit`, ⌃D, shell integration's end of command), the agent is gone: its dot, its count and its header go, and it is not resumed on the next launch. The pane stays, a shell, and the next agent started in it is heard.
- **`atl status` is a fast, silent no-op** (exit 0, no file written) when `TASK_ID` is unset or the app isn't running. The Claude Code hooks are global, so it runs in every Claude session on the machine, inside Atelier or not.
- A task can have several agents; its meta line says so (`2 agents, 1 needs permission`). The sidebar shows one dot per live agent.
- The status bar always says it for the current vault: **"3 agents working · 4 waiting on you"** (§4 Several vaults).
- As built (M3.2): every pane gets `ATELIER_PANE`, so `atl status` in it names its pane; it never exits non-zero (a hook that exits 2 blocks Claude Code), says what is wrong on stderr, and waits at most 200 ms on a stuck app. A report for a pane not open is refused, and a pane that closes takes its agent with it, so no dot outlives what lit it. A task is lime while any of its agents works, else blue while any waits; its meta line says `thinking`, `needs you`, `done`, or `2 agents, 1 needs you`, then how long ago (the mockup's "needs permission" waits for the hook's own words, M3.3). A command running in a pane (shell integration) is in its header and its task's row, `cargo test · 4m`, `quiet 1m` after a minute without output; on the row, an agent waiting on you is said first. The sidebar shows a dot per agent (at most 8), working first; the status bar's blue half and ⇧⌘U go to the task waiting longest, its waiting pane focused. Breathing dots hold still when macOS reduces motion.

### Away from the window (`atelier-notifications`)
- Native macOS banners, never a window of ours, and **only for what waits on you**: an agent needs permission (Open task), asks a question (Answer), or its turn is over unread (`pi finished`, Open task). ~~Ready for review~~ is removed (David, 6 December 2026): only another flavour of a turn over. Working, done or idle never notify. Amended (David, 4 December 2026): an agent whose turn is over and that you have not seen notifies in any column (`pi finished`, Open task), as blue is unread everywhere and the Dock badge counts it.
- The title says what you need to do; the second line is `board · task`; the body is the agent's own words. One action, the one that opens the right place.
- Grouped per task, so a busy task stacks instead of flooding; changes within 10 seconds merge into one banner; nothing while you are looking at that task in Atelier.
- No sound by default; Settings › Notifications can turn on a soft one.
- The Dock icon stays as it is; its badge counts what needs your eye in the current vault (an agent stuck on you, and since 6 December 2026 an agent whose turn is over and not yet seen, as banners have told both since 4 December; David: "whenever there's something done or needs an eye, I want to know"), and can be turned off. Banners come only from the current vault (§4 Several vaults).
- Plan and blockers: `docs/plans/notifications.md`.
- As built (M5.6, `core::notify`, through GPUI's notifications, no new crate): one banner per task, its most urgent: an agent asking permission (`Claude Code needs permission`, `Allow cargo test board::drag?`, the command it asked to run), a question (`pi has a question`, its own words), an agent's turn over that you have not seen, in any column (`pi finished`, `its turn is over · +3`). Its tag is the task, so a task's banner replaces itself rather than stacking; its changes post at most once in 10 s, the latest words; it is taken down once nothing waits there or you look at the task (its space or sign-off on screen, the window in front), and never told again for the same wait. Its one button, or a click on it, brings the window forward on the pane that waits, or the sign-off. GPUI has no subtitle, so `board · task` is the body's first line. Only the shown vault's; switching takes the other's down. The Dock's badge is the status bar's blue count, nothing at none. Needs the app opened as a bundle (`cargo xtask bundle`, `docs/plans/dev-bundle.md`); the bare binary posts nothing. Not yet: the badge's off switch and the soft sound (Settings › Notifications, not drawn), and macOS's thread grouping.

---

## 8. Commands in panes: Decided

- **Capture sources:**
  1. Terminal-level shell integration via **OSC 133** semantic prompt marks → command text, cwd, exit code, timing, pane id. Atelier reads the marks from the terminal stream, the same way for every shell; each shell's hooks only print them. Bash and zsh first; fish later (a fish user gets a working shell without command tracking until then). Injected without editing the user's rc files: `docs/plans/shell-integration.md`.
  2. **Agent hooks** (e.g. Claude Code `PostToolUse` for Bash calls) → structured agent commands.
- **What runs is shown, never kept** (David, 5 December 2026; revamp item 3). A command running in a pane is in the pane's header and on its task's card (`cargo test · 4m`, `testing 16s`, `quiet 1m`), and an agent's `run` is told how it ended; once it ends, nothing of it stays. There is no command log, no `## Commands`, no distilling: the task file is the record (§3), and a check's result will live in app state (revamp item 7). A command's output is never stored. Removed: `.atelier/log/` (a log an earlier Atelier wrote stays on disk, unread), `core::command_log`, `distil`, `redact`, and the agents' hooks' test counts.

---

## 9. Review: Decided

Atelier gives building blocks, not a process (David, 5 December 2026; `docs/plans/simplify-revamp.md`). The sign-off screen is gone (revamp item 3): review is made of what every task already has, its file (`## Spec`, and the agent's `## Implementation`, §3), its diff, its column's hooks, and moving it on.

- An agent that finishes moves its task to **review** (MCP `update_task`), or you drag it there. Its dot follows the one rule of every task (§7); away from the window, its turn over is a banner as anywhere (`Claude Code finished`).
- **Moving a task on is the sign-off** (revamp item 6, `atelier-move-confirm`, `atelier-check-failed`). A drag, the task menu, ⌥← → and the task file's `status:` move it; most of the time its agent does (`update_task`). ~~**⌘↵** in a task's space moves it to the next column (the footer's `move to done ⌘↵`)~~: removed (David, 6 December 2026: the agent sets the status; the footer's link was noise); ⌘↵ there only retries a hook that failed. **A task goes where you put it; its column's hooks run after** (David, 9 December 2026: one rule for every move, `atelier-task-states`): the `status:` line is written at once (surgically) and the card is in its new column in the frame you let go; then its column's hooks (§11) run, hook by hook, its dot violet meanwhile (§7). ~~Its column's hooks run first, and the move is written only once they all passed~~: a card sat in its old column for as long as a `git push` or `cargo test` took. A hook is no longer a gate (tests passing before a task may enter review): it never was for an agent's move, which is most moves.
  - **Every hook is asked about until you trust it** (David, 5 December 2026): before it runs, a confirmation (`Moved to done`, the task's title and id, `hook 2 of 3 · from board.yml`, the hook's name and command, what a failure does: `If it fails, the task stays in done and the rest don't run.`, `Don't ask again for this hook`, Cancel, Run ⌘↵). Trusting is per hook: its board, its column and its command exactly, kept on this Mac (`.atelier/hooks-trusted.json`); a hook whose command changes, or one a pull brings, is asked about again. Cancel leaves the task where it moved, the rest not run (`1 of 2 checks ran`). One confirmation at a time; the moves waiting their turn. A confirmation for a move you made here (a drag, a menu, ⌥← →) takes the keys; one an agent or a file caused comes up without them (an Enter meant for a terminal never answers it), and a click in it gives them (6 December 2026). ~~**A move you made is written only if the task is still where you moved it from**~~ (6 December 2026): gone with hooks running first (9 December 2026), there is nothing to overtake. A task moved again while its hooks run waits its turn, its column's hooks after them; moved again where the move under way goes, it is the same move, its hooks run once.
  - **Whatever moved it, its hooks run** (David): a task moved anywhere (you, an agent, `atl`, an editor, a pull) has moved already; its column's hooks run after it, asked about the same way.
  - **A hook that fails leaves the task where it moved, coral** (`atelier-check-failed`): `In done: cargo test failed  nothing else ran`, a coral dot, in its space's footer, `× cargo test failed` on its card, the rest not run. Its output opens as a tab beside the agent (a coral dot on it; `exit 101 · 6.2s`; `send to <agent> ⌘L`, which types what failed and its output into the agent's pane, as one paste). `retry ⌘↵` runs again from the hook that failed (those before it ran: a push does not run twice). ~~`move anyway` writes the move, the rest not run~~: gone (9 December 2026), the task is there already. The output goes with the move: never saved with the layout, never reopened.
- **Moving into done is the push button** for code: the `done` hooks merge, push and open the PRs.
- **Checks** (revamp item 7, `atelier-review`, `atelier-board`): a task's column's hooks as they last ran, each a line: `✓ cargo test · 41 passed` (its tool's counts, read from the end of its output, `core::results`), `× cargo test · 1 failed` in coral, `git push · not run`, `cargo test · running`, `· waiting`. At the top of its diff pane, with `ran when the task landed in review · 6m ago` at the right. On its card while it is in that column: `pane-layout · +184 −22 · ✓ 2 checks · 6m`, a failure after the meta line in coral (`× cargo test failed`), the hook running and for how long (`merge into main 4s`, §7, its dot violet), or `1 of 2 checks ran` (cancelled). Never in the task's file (they change on every run): kept on this Mac (`.atelier/checks/<task>.json`), read as the vault opens (a run Atelier quit in the middle of reads as not run past where it was, never running for ever), trashed with the task; a column without hooks leaves the last ones as they were. ~~A card in review also says what its agent did~~ (the first sentence of `## Implementation`): removed (David, 6 December 2026). What an agent writes is the task file's, read there; Atelier reads no convention out of it.
- **Review is a layout** (revamp item 4, David, 5 December 2026: `board.yml`, shared with the board): `layouts:` maps a column to `review` (the task file over the agent at the left, the diff at the right, `atelier-review`), `agent-task` (the agent at the left, the task file at the right, as a space first opens) or `none`; none unless `layouts:` says (David, 6 December 2026: a column named review is a name, nothing more; whether layouts stay is to be seen in real work). A task landing in such a column, whoever moved it, arranges its space (unless Settings › Boards › Open the column's layout when a task arrives is off, item 12b): at once if it is open, else when it next opens (`arrange` in its space file, done once). Nothing closes: the panes it has go in their places, the rest as tabs of the agent's pane, what it lacks (the task file, the diff, a shell) opened; the window stays where it is. A column's `···` menu sets it (Layout for tasks here ▸: review, agent + task, none), written surgically; a rename keeps it, a delete takes it; a name that is no layout, or a column the board has not, is said. Not yet: the task file in preview (revamp item 9), and the setting to turn it off (Settings › Boards, item 12).
- **The diff is a pane** (revamp item 5, `atelier-review`; it replaces M5.8's place of its own, its file list, split view and folds): ⇧⌘G or the command `Diff` opens it as a tab of the focused pane, or shows it where it is: one diff a space, saved with its layout and back with it. Its tab says `diff · task/pane-layout ← main`. A section per changed file: its header (`▾ src/space/layout.rs   +7 −1`, a click opening or closing it), then its hunks, each under git's `@@` line naming where it is (`@@ fn split`), its lines with one number (the new side's, a removed line's old one), `+` / `−`, on the diff tints; what a file cannot show it says (an image, binary, too many lines past 20,000, a rename alone). New files never added are wholly added. At the end `5 files · +196 −25 on the branch`. It follows the worktree as the agent works: read again, off the UI thread, each time the task's files settle after a change, an edit that keeps the line counts too (6 December 2026).
  - **Since you looked** (David, 5 December 2026: purely git, simple; revamp 5b), the default, or `whole branch` (the toggle at its header's right): `viewed ☐` on a file marks it viewed as it is now, keeping the commit of its worktree as it is (`git stash create`, which changes nothing; `HEAD` when nothing is uncommitted) and its contents' hash (`git hash-object`), in the vault's own state (`.atelier/looked/<task>.json`, this Mac's, so per person; never in a repo, never synced). The same hash now: `viewed ☑`, closed, `no change since you looked`. Another: open again, showing `git diff <commit> -- <file>`, only the agent's later rounds, `+7 −1 since you looked`; a file git did not have then, or a commit git has since lost, shows whole. A file never viewed shows whole. Deleting the task trashes its marks with its layout.
  - **What folds** (revamp 5c, `core::review`): files come by path, as git lists them. ~~The agent's order~~ (a "Read in this order" list in `## Implementation` putting its files first, `1 of 3`) is removed (David, 6 December 2026): users work as they like, and a list an agent writes is theirs to read. Tests (`tests/`, `__tests__/`, `*_test.*`, `*.test.*`, `*_spec.*`, `test_*.py`) and generated files (lockfiles, `*.min.js`, `dist/`, and what `.gitattributes` marks `linguist-generated`) come closed, saying why (`+8 −4 · folded: tests`), with no `viewed` to mark; a click opens them. Settings › Boards turns either off (revamp item 12).
  - **Talking to the agent** (revamp 5d, `atelier-review-comment`; it replaces Send back): a click selects a line, a shift-click runs the selection to another of the same file, each with a 2 px blue rule; ⌘L (`Send selection to agent`) opens a note under them, `›` and its field, then `pastes into <the agent's tab> with src/space/layout.rs:44–45`, `↵ send` and `cancel` (Escape too). ↵ types the file and lines, then the note, into the pane of the space's agent that last said something, and sends it, as you would; Atelier only types into the terminal, so any agent takes it. With no agent in the space, it says so and keeps the note. Read off the UI thread, its repos from the task's file each time, read again as the task's code moves; only the rows in view laid out. A window left on a task's changes reopens on its space.
- Removed with the screen (`atelier-sign-off`, `atelier-sign-off-failed`): Sign off (⌘↵) and Send back (⇧⌘↵), the board's `review and sign off ↵`, the status bar's `3 to review` (David: it says agents, not columns), and the `Sign-off stopped` banner. A window left on a sign-off reopens on its task's space.

---

## 10. MCP server: Decided

Agents manipulate everything through MCP; they run commands **in visible panes**, not background processes.

Minimum tool surface:
- Boards: `list_boards`, `create_board`
- Tasks: `list_tasks`, `get_task` (its path, fields, and each section of its file by its own heading, as `atl task show --json`), `create_task`, `update_task` (frontmatter/status/board: `board` moves it there with its copies, branch and agents, keeping its column when that board has it, else its first, as a drop on a board does, §6). `append_log` and `add_decision` went with the work log (revamp item 3); the agent rewrites `## Implementation` in the file itself, as the server's instructions ask.
- Spaces/panes: `open_space`, `open_pane` (split dir, cwd), `run` (send command to pane), `read_pane` (scrollback), `wait_for_exit` (uses OSC 133 to return the exit code), `close_pane`
- **An agent names the pane it opens** (David, 9 December 2026): `open_pane` and `run` take a `name` (`Snyk token`), set as ⌘R sets one, so you both say what it is for, not `pane 3`. **Settings › Agents › Agents open panes** (on): off, `run`, `open_pane` and `wait_for_exit` are not offered to an agent's next session (its `atl mcp` reads the setting as it starts) and the app refuses them from one already running, in words that say to run it in its own shell, as pi and Claude Code do alone.
- **A task an agent creates works in the repos it names, else in those of the task it works in** (David, 7 December 2026: agents' tasks had no repos): `create_task`'s `repos`, `atl task new --repo` (as often as needed); from a task's pane naming none, that task's `repos:`; elsewhere, none. They are listed in `repos.yml`, as the new task sheet's are. **The agent is shown what to set** (David, 7 December 2026): `create_task` says opening a task makes its repos' copies on `task/<id>`, so its repos are those the work happens in and its id names the work; its `repos` lists the vault's (`repos.yml`); a repo named as any remote says it becomes its address (`git@github.com:acme/web.git` is `github.com/acme/web`), what names no repo is left out and said; and the answer says what the task got, its repos and branch, or, in a vault that has repos, that it works in none and how to give it some. **Its title is concise but precise, 40 characters at most** (`TITLE_MOST`, what a card's two lines and a Go to row show whole): the tools say so, and a longer one is kept and said back to be shortened.
- **`atl open <file> [--line n]` and MCP `open_file` show a file in a tab beside the pane that asks** (David, 7 December 2026: "so the agent could open these when asked"): the reader, as a ⌘-click opens it (markdown previews with ⌘E), the keyboard left where it was, as for every agent's request; a path read from where it runs; a file not there refused, and outside a task's pane, said. `open_file` is trusted (it only shows).
- **`atl send <text>` types a message into a task's agent and sends it, as ⌘L does** (David, 10 December 2026: a review hook asks the agent that did the work for its quality check, in its own pane, where you watch it and answer it): the task is `TASK_ID`, so it runs in a task's pane or a column's hook (handed, as a pane is, the `atl` beside the app on its `PATH` and the app's `ATELIER_SOCKET`); its words joined as `echo` joins them; to the space's agent that last said something; silent when sent, and failing, so a hook goes coral, when the app is not running, the task's space is not open, or no agent is in it. Atelier only types, so any agent takes it (`atl send /quality-check` is a Claude Code command). No MCP tool: an agent talking to itself has no use for it.
- **A move's answer says what its hooks do** (David, 10 December 2026: an agent moved its task to done, said "nothing is pushed", and only learned when asked that the column's hooks had merged and pushed it): `update_task` changing a status and `atl task move` answer, after the move, one line naming the new column's hooks in order (each by its `name`, else its command's first line), read from its `board.yml` (else this Mac's `hooks.yml`) at that moment, never a list kept in Atelier, and whether they run: `done's hooks run now, in order: bring main in, check, push` (trusted, or Settings › Boards' confirm off); `done's hooks run once the person confirms them in Atelier, in order: ...`; with some trusted, `...; push waits for the person to confirm it in Atelier`; `no hooks run for review`; `no hooks run for a move to another board` (§6). Nothing when the task stayed in its column. The answer says what will run, never waits for it (`core::moving::hooks_said`). The server's instructions say once that a move's answer names its hooks. How they end is not said there: that is `hook-news-next-turn`'s. There is no per-Mac switch turning a board's hooks off, so no sentence for one.
- **An agent reads its task's other terminals** (David, 7 December 2026: "something's broken, check the terminal"): `read_pane` without a pane reads the other terminal of its space, said first (`pane 2 · bash start.sh`), or, with several, says which there are and what runs in each, to name one; with none, that there is none.

Rules:
- File-only operations (tasks, boards) work **without the app running**; they act on files directly.
- Live operations (panes, run, read) need the app; they go over a **local socket** to the running app: `~/Library/Application Support/Atelier/atelier.sock`, one request per connection, a line of versioned JSON each way (`docs/plans/socket-and-protocol.md`). Every pane gets `ATELIER_SOCKET`, the socket of the app that owns it; a second app open at once listens beside the first rather than taking its place.
- The server is served by **`atl mcp`** (the `mcp` crate is a library), so there is one binary to install and one line in an agent's MCP config. It speaks MCP's stdio transport (newline-delimited JSON-RPC) with our own code over core's JSON, not `rmcp` (David, M3.4): no async runtime or serialization crates for a handful of methods, and it is checked against the real Claude Code and Codex.
- MCP server and CLI share the same core crate and the same socket protocol.
- **No tool call waits longer than 60 seconds.** `run` returns at once; `wait_for_exit` waits at most 60 seconds, then returns `still running · 2m 14s` with the last output line, so the agent gets its turn back and can answer you. A run you stopped returns `stopped by the user after 2m 14s`, so the agent knows it was your call, not a failure.
- The server's instructions say what its tools do and to use `run` for anything that may take more than a few seconds, so long work lands in a pane you can see (§6 Space); never a way to work (David, 6 December 2026: what to write and when is the task file's, through its template).
- As built (M3.4): the file tools are each one `core::actions::Action`, the same `atl` runs, answered with what `atl --json` says; the vault is read on each call, so what the app or a person changed is seen. A failure an agent can act on is a tool result marked `isError`, in words. In a task's pane, `task` defaults to the pane's own (`TASK_ID`), and `update_task` moves a task to review as to any column (it once needed a `summary` for the work log, revamp item 3). Checked against the real agents: Claude Code 2.1.336 created a task and moved its pane's own to review; Codex 0.173 did the same through its own MCP client, given `env_vars = ["TASK_ID"]` (Codex starts MCP servers with a filtered environment) and asking approval for each tool call until trusted. Both first probe a newer `server/discover` (MCP `2026-07-28`), then fall back to `initialize`, which is what Atelier speaks for now.
- As built (M3.5, `docs/plans/live-tools.md`, `atelier-space-run`): the six live tools act in the agent's own task space, from its pane (`ATELIER_PANE`), over the socket of the app that owns it. `run` types the command into a new pane of your login shell in the agent's folder, so its end and exit code are the shell's own (OSC 133); `wait_for_exit` holds its connection at most 60 seconds and is answered from the UI, never blocking it; `read_pane` reads up to 1000 lines; `open_pane` never takes focus; `close_pane` never closes the agent's own pane; `open_space` starts a space off screen without moving you. A run's pane shows after 10 seconds, ticking whole seconds, and settles as drawn. Runs need Atelier's shell integration (zsh, bash).

---

## 11. Automation and extensibility: Decided

- **Lifecycle hooks** per board in `board.yml`, with app-level defaults. Triggered on task events (status change, open, close). Run once per repo of the task.

  ```yaml
  # board.yml
  columns: [backlog, todo, in-progress, review, done]
  hooks:
    on_status:
      in-progress: ["git worktree add …", "npm run dev"]
      done: ["cargo test", "gh pr create --fill", "git worktree remove"]   # run in order when a task lands here, stop at the first failure
  layouts:                 # how a task's space is laid out when it lands in a column (§9)
    review: review         # review, agent-task or none
  ```

- As built (M3.7, `docs/plans/lifecycle-hooks.md`): a task entering a column runs that column's hooks, whoever moved it, in your login shell with the task's environment and `REPO`, once per repo in its worktree (made first, as opening the task makes it), hook by hook, stopping at the first failure, each stopped with all it started past 10 minutes (a hook is a command that finishes: a server belongs in a pane). Only the last 40 lines of a hook's output are kept. A failure is said in the status bar; passing hooks say nothing. Since revamp item 6 (§9): every move runs its column's hooks, after it is written (9 December 2026; until then a move made here ran them before); each hook asked about until trusted; the first failure stopping the rest, the task coral where it moved. A task going to another board runs no column's hooks, however it went (David to confirm, 9 December 2026: filing a task is not moving its work on, and a hand move never ran them). A board that says nothing for a column uses the app's `hooks.yml` (Atelier's folder, by hand); `[]` says none. Not yet: hooks on opening or closing a task.
- **In every open vault, shown or not** (the item 10 follow-up, 6 December 2026): a task landing in a column of a vault no window has shown yet makes that vault's workspace behind the window, on the place it last had, and its hooks run there as anywhere. One that asks first waits until you show its vault, then asks: a confirmation never comes up over another vault, nor takes its keys.

- **No plugin system in v1.** The extension surface is **MCP + CLI (`atl`) + hooks**. Revisit a plugin API only after seeing what users build.
- **The loop is Atelier's; the rest is hooks** (David, 4 December 2026). Atelier builds what the loop needs (agents working visibly, their dots, moving a task on) and what a hook cannot do: a task's worktrees made before its panes open, the vault's commits and sync, what runs in a pane read from the terminal, the agents' states. Anything a team does its own way (opening PRs, a commit trailer, removing worktrees, posting to a chat, deploying) is a column's hook, one line of `board.yml`, never a feature. A hook runs to completion, so what lives on (a dev server) belongs in a pane. Every proposal asks first: the loop, or a hook?

---

## 12. Git and sync: Decided

### Board data (the vault)
- **The app owns git for boards** (not the MCP).
- Auto-commits on meaningful events (status change), **debounced**, with structured messages.
- Agent-originated edits get an agent author and a `Task-Id: <id>` trailer.
- Background pull/push on an interval and on window focus. You never push or pull by hand.
- ~~Custom git merge driver for frontmatter~~: waits for multiplayer (David, 4 December 2026). Atelier is a solo product that uses git with good defaults; working together is what git gives as a by-product. A clash keeps yours, said (below). The driver's plan (`docs/plans/merge-driver.md`) and the resolve sheet (`atelier-sync-resolve`) are kept for when multiplayer comes.
- As built (M4.1, `docs/plans/auto-commit.md`): what is committed is what changed under `boards/`, whoever changed it (Atelier, `atl`, an agent, a hand edit, while the app was closed too), never a write's temp file and nothing else of the vault; once the vault has held still 5 s, or 60 s into a burst that never does; on quit too. A commit's subject is its line, or its lines joined within 72 characters, else `N tasks: ...`; its body a line per file, read from the file before and after (`pane-layout: review → done · commands`, `drag-cards: created in todo`, `fix-auth: deleted`, `fix-auth: moved to board c`, `board b: board.yml`); a `Task-Id:` trailer per task. **An agent's edits** made through its MCP tools are their own commit, authored by its harness's name (`Claude Code`) with your git email; `atl` in a terminal cannot be told from you, so its edits are yours. A commit that fails is said in the status bar and waits for the next try.

### Code (worktrees)
- Git happens in the terminal, where you or the agent commit as usual. Atelier **only reads it**: branch, ahead/behind, diff stats, on the card and in the status bar (per repo when a task has several).
- Code commits carry `Task-Id:` trailers → traceability code ↔ task.
- Pushing and opening the PR are the `done` hook's job when a task lands in done.
- As built (M4.4): a task's card says what its worktrees changed since their branch left the default branch, summed, committed or not (`pane-layout · +184 −22 · done 6m ago`), nothing while they changed nothing; its space's status bar says each worktree's branch and how it stands (`task/drag-cards · 2 ahead · 1 behind main`, zeros left out; `api: ...` per repo when there are several). Read off the UI thread at launch, then again from file events, never polled: the work folder (an edit in a worktree) and each known clone's `.git` (a `task/<id>` branch moving reads that task; another ref or `packed-refs` moving, the base, reads them all), once the files have held still 0.5 s or 5 s into a burst (an agent's build). A clone linked meanwhile (a task's space finding or cloning its repo) is followed from then, by every open vault; a worktree git cannot read shows nothing on its card (its diff says why).

### In the interface: no git panel
- **"The sync you don't see is the good sync."** The status bar speaks only when something is off (`atelier-sync-states`):

| State | Status bar | Notes |
|---|---|---|
| in sync | nothing | Nothing to say, so nothing is shown. |
| syncing | `pushing 2 changes…` | Only while it takes longer than a second. |
| offline | `3 changes not pushed · offline` | Work carries on; commits wait locally. |
| pulled | `pulled 2 changes · 1 task assigned to you` | A teammate's changes arrived. Fades after 10s. |
| clash | `drag-cards.md: you and Sam changed the same lines; yours kept` | As built (M4.3): grey, said until you have seen it. The mockup's blue `conflict in … · resolve` waits for multiplayer. |
| code, in a space | `task/drag-cards · 2 ahead · 1 behind main` | The task's worktree, read from git. |

- "Sync now" in the ⇧⌘P command palette for the rare time you want it at once.
- As built (M4.2, `docs/plans/sync.md`): the vault syncs at launch, on window focus (at most once in 30 s), every 5 minutes and after each auto-commit; one git job at a time, commit first, so a merge never meets an uncommitted card. It fetches, merges (a fast-forward, else a merge commit `sync: merged N changes from origin`, never a rebase) and pushes, never prompting; a push refused because the remote moved pulls again once. A vault with no remote says nothing. "Changes" are commits. Offline is git's words naming the network (no such host, unreachable, timed out, refused), with nothing said when nothing waits; anything else is `sync failed: <git's first line>` in coral. `pulled 2 changes` stays until the window has been in front 10 s, even through the follow-up job its own writes wake (that job, committing nothing, does not sync again); `1 task assigned to you` (a task whose `assignee:` the pull made you: you as a task you start is assigned to (§3), your git name, or your email's name) is a link to it. **A clash keeps yours** (M4.3): the merge is done again keeping your side of the lines you both changed (`-X ours`) and taking everything else; a task deleted on one side as the other changed it is kept, changed. It is said in grey (`drag-cards.md: you and Sam changed the same lines; yours kept`, `export-md.md: Sam deleted it as you changed it; kept`, `(and 2 more files)`) until the window has been in front 10 s, and their version stays in the vault's history (`git log --full-history`). Syncing never stops on a clash; only something git cannot merge at all is aborted and said as `conflict in <file>`, the vault left as it was. "Sync now" waits for the palette (M5.1); quitting commits but does not push (the next launch does).

### Team sync
- **Free:** the board vault is a shared git repo; tasks with `assignee: <me>` surface with a badge after a pull.
- **Paid (later):** hosted relay with instant fan-out, field-level frontmatter merge, notifications, web/mobile triage, GitHub Issues/Linear import, remote agent runs. Per seat.

---

## 13. Tech stack: Decided

- **Language:** Rust, one Cargo workspace:

  ```
  crates/
    core/       # boards, tasks, frontmatter, git, logs, socket protocol, no UI deps
    terminal/   # the terminal session: PTY, emulation (alacritty_terminal), key encoding, rows to draw; no UI deps
    cli/    # `atl` binary, its own small argument parser, depends on core
    mcp/    # MCP server (our own JSON-RPC) as a library, served by `atl mcp`; depends on core
    app/    # GPUI desktop app, depends on core
  ```

- **UI:** GPUI (Zed's framework, Apache-2.0) + `gpui-base`. **Pin one version**; upgrade deliberately. Keep all non-UI logic out of `app/`. (GPUI over Tauri.)
- **The pin** (2 December 2026, M0.1), exact `=` versions in the workspace `Cargo.toml`, upgraded together:
  - `gpui-pre =0.3.15` (as `gpui`) and `gpui-pre-platform =0.3.15` (as `gpui_platform`, features `font-kit`, `runtime_shaders`): the weekly crates.io snapshot of Zed, this one `zed@a36d485`, published by the gpui-kit maintainer. Chosen over crates.io `gpui 0.2.2` (stale, nothing current builds on it) and over a Zed git rev (gpui-kit pins `gpui-pre`, so a git rev would mean two GPUIs). If the snapshots stop, the fallback is the same Zed commit as a git dependency.
  - `gpui-base =0.12.0`, not `gpui-component`: the same maintainers' unstyled layer (input, focus, virtual list, resizable splits, sheet, popover, reduce motion). The behaviour is theirs, every pixel is ours (§16). `gpui-component` can join on the same pin if a styled piece ever earns its place.
  - Rust `1.100.1` in `rust-toolchain.toml`: `gpui-pre` needs a recent stable.
- **Terminal:** `alacritty_terminal` for emulation and for PTYs (its own `tty` layer and reader thread; no `portable-pty`), rendered by a custom GPUI view. It lives in its own crate so `atl` and the MCP server never compile it. (libghostty-vt is a possible later swap via C FFI.)
- **Git:** shell out to the `git` CLI (respects user config and SSH keys, simple worktrees). Not libgit2.
- **No Xcode:** build GPUI with the `runtime_shaders` feature (Command Line Tools only).
- **Platforms:** macOS first; Linux later from the same codebase (GPUI supports Wayland/X11).
- **Formatting:** `rustfmt` from day one, configured wide in `rustfmt.toml`, enforced in CI. The formatter owns layout, so a diff only ever shows a real change.

### Licensing caution
Zed's terminal view and markdown preview are **GPL**. Reference only; write our own. GPUI itself is Apache-2.0. cmux is GPL too: don't copy code.

---

## 14. Distribution: Decided

- Outside the Mac App Store (its sandbox is incompatible with a terminal).
- Apple Developer ID signing + notarization via **`rcodesign`** (no Xcode). Hardened runtime.
- Package `.app`/`.dmg` with `cargo-packager` (or `cargo-bundle`); ship via direct download + Homebrew cask.

- **A panic leaves a report** (6 December 2026, before the first trial): the message, where, the version and a backtrace, in `crashes/` in Atelier's folder, the newest 10 kept. The next launch says `Atelier hit a bug last time · show report` in the status bar, in coral, once; the click shows the report in Finder. Only Rust panics: a crash of the system's own (a GPU driver) leaves macOS's own report. Nothing is sent anywhere.

### Open
- [ ] Auto-update for a Rust app (cargo-packager's updater vs. Sparkle via FFI)

---

## 15. Business model: Direction

- Free: solo use + self-served git sync.
- Paid: team sync relay and related services (§12). Pricing TBD.

---

## 16. Visual system: Decided

From `mockups/atelier-type-and-colour.html`. Dark first, Monom's palette, Rams' restraint.

### Colour

| Role | Hex |
|---|---|
| ground | `#0E0F13` |
| hairline | `#1D1E24` |
| primary text | `#E6E6EA` |
| secondary text | `#8B8D98` |
| agent | `#C9FF3B` |
| you | `#7C9CFF` |
| failed | `#FF7A6B` |
| automation | `#AE88BA` |
| diff + | `#131C16` |
| diff − | `#1E1517` |

**Violet means automation** (David, 6 December 2026, `atelier-setup`): what your files run for you (`repos.yml`'s setup, and hooks where their output shows, and a task's dot while its column's hooks run, `atelier-task-states`, 9 December 2026), never anything else. It is the terminal palette's own muted magenta, clear of lime, blue and coral; it marks the lines Atelier writes into a terminal (`core::ink`, which the theme reads, so `atl` and the app agree).

The two diff tints are the only filled grounds (revamp item 5, `atelier-type-and-colour`): barely there. A removed line's text is `#A9ABB4`, a hunk's `@@` line `#111217`.

Greys also used in the mockups: `#5C5F6B` (idle ring), `#4A4C55` (done dot), `#2A2B32`, `#1A1B21`, `#16171C`. Link hover `#A3B8FF`.

**Syntax colour** (`atelier-file-reader-syntax`, David, 9 December 2026), for the files Atelier asks you to edit, YAML and markdown, in a file's text and the task file's: tone does most of the work, and the two colours it adds are the terminal palette's own (§16 Terminal), never lime, blue, coral or violet.

| Kind | Drawn |
|---|---|
| marks (`:`, `-`, `[ ]`, `,`, `\|`, anchors and tags; `#`, `**`, backticks, fences, `---`, a link's address), comments, a markdown file's front matter | secondary `#8B8D98` |
| a YAML key, a heading, strong | primary `#E6E6EA`; a heading and strong in the second weight |
| a YAML value written plain (numbers and `true` too) | `#B8BAC2`, the palette's white, a step under a key |
| text taken literally: a quoted string, inline and fenced code | `#74AEAE`, the palette's cyan |
| a link's text | blue `#7C9CFF`: ⌘-click opens it (§6) |
| emphasis | italic, as its preview |

Our own readers in `core::highlight`, a line at a time, no grammar: an edit reads again only its lines, and those after while what they start in (a fence, a block scalar, a comment) changed. A file of more than 20,000 lines stays one tone, so it still opens at once.

### Type
**One family · two sizes · two weights · two tones.** JetBrains Mono, bundled with the app (OFL), never assumed installed. Its italic faces, at both weights, are bundled too, for what a terminal's program draws in italic (David, 9 December 2026: pi's markdown, `*already*`); Atelier's own UI never uses italic.

| Size · weight | Used for |
|---|---|
| 14 · 400 | task titles, boards, body |
| 12 · 600 | task titles on cards |
| 12 · 400 | meta, terminals, status bar |

### Rules
- Tone first. Size only when tone is not enough.
- Lime only where an agent is working.
- Blue only where you can act.
- Coral is for failure, danger and destructive actions (David, 4 December 2026): what failed, and a menu item that removes or deletes (Delete task, Delete column, Remove from Atelier…), whose title turns coral under the pointer. Text and dots, never fills.
- A hairline before a box. Space before a hairline.
- Spacing in 4 · 8 · 16 · 24 · 32 · 48.
- One solid blue button per screen, its main action: the new task sheet's **Create and open**, the delete dialog's **Stop agents and delete** (David, M2.7).
- Selected text is washed in `#2A2B32`, a neutral grey: blue stays for what you can act on.
- **Escape is never printed** (revamp item 12e): it still closes and cancels everything, but a palette (go to, commands, search) and a sheet (new task, clone a vault) close with a × at their top right, and a dialog's way out is a plain **Cancel**; an inline flow (the note composer, changing a shortcut) says a quiet **cancel**.

### Terminal
- 12 px text on 20 px rows (the mockup's 1.7 line height, rounded so every row sits on whole pixels), 16 px padding.
- The cursor is a blue block where you type (`#7C9CFF`), blinking every 1.1 s; still when macOS reduces motion.
- **A character made to fill its cell is drawn the cell's size, not taken from a font** (David, 7 December 2026, `docs/plans/cell-glyphs.md`: Powerlevel10k's arrows stopped short of their segments in a row 1.7 times the text): powerline separators (`U+E0B0` to `U+E0BF`), box drawing (`U+2500` to `U+257F`) and blocks (`U+2580` to `U+259F`), as Ghostty and kitty draw them; lines on whole pixels across, out to the cell's edges along, so they join from cell to cell and row to row. A light line is `BOX_LINE` thick, heavy twice it. A column's edge rarely falls on a whole pixel (David, 7 December 2026: a dark hairline between a segment and its arrow): a filled shape reaching its cell's side goes one device pixel past it, over its neighbour of the same colour, and backgrounds side by side meet on a pixel's edge, so no ground shows between them.
- Selecting: drag for characters, double-click for a word, triple-click for a line; Shift takes the mouse back from a program that asked for it. Selected text is washed in `#2A2B32`. **A selection let go of is copied** (David, 9 December 2026: as pi does), in a terminal and in a markdown preview, everything that is read and not edited (a file's editor keeps ⌘C): the pane's header says `copied` in grey at its right for a moment (`COPIED_SAID`); a click that selects nothing leaves the clipboard as it was; ⌘C still copies. **A program that asks for the kitty keyboard protocol has it** (`CSI > 1 u`, as pi, Claude Code and Codex ask; David, 7 December 2026: Shift-Enter in pi sent its message instead of a new line): Escape, and Enter, Tab, Backspace and Control combinations with a modifier, are sent as `CSI key ; modifier u`, so Shift-Enter is not Enter; unmodified Enter, Tab and Backspace stay as xterm's, and everything else as it was. Asked, it says only the flag it honours (disambiguate, 1). A shell's prompt takes the protocol back (every mode popped), so a program killed before undoing it never leaves Ctrl-C dead at the prompt. ⌘C copies without a final newline, so pasting a copied line into a shell never runs it; ⌘V pastes bracketed when the program asks, with any escape byte removed so a paste cannot break out of its brackets. **⌘V pastes copied files as their paths, and an image as the path of a file holding it** (David, 7 December 2026: images could not reach pi): quoted as a shell reads them, a space after; the image saved off the UI thread in the system's temporary folder (`atelier-pasted/`, named by its content), as a PNG when it is a format agents do not read (TIFF, BMP), so any agent at the prompt opens it. A save that fails is said in the status bar.
- A program's bell never notifies (only waiting does, §7). Nothing shows while you look at the pane that rang; when its task is out of view, its task row's meta line says `bell`.
- ⌃⌘= and ⌃⌘- step the terminal text by 1 px in this window, from 8 to 32 px, rows keeping their proportion on whole pixels; ⌃⌘0 returns to the Theme setting. ⌘K clears the pane, screen and scrollback, keeping the prompt you are typing on, multi-line prompts included: at a prompt drawn by Atelier's shell integration, the shell redraws it whole on a key only Atelier sends (the integration binds it in every keymap; Ctrl-L is not bound in bash's vi mode), and the history its clear pushes is emptied after; elsewhere, a prompt over ssh included, the cursor's line is kept. In a full-screen program it does nothing. ⇧⌘K clears the screen and keeps the scrollback.
- The wheel scrolls history (10,000 lines); typing returns to the live screen. In a full-screen program it sends arrow keys, or mouse reports when the program asked for the mouse.
- Programs' 16 colours are a muted set made for the ground, none of them lime, blue or coral, so program output never borrows the meaning of an agent working, your move, or a failure. The values live in the theme module.
- **A pane draws images** (David, 6 December 2026, `docs/plans/terminal-images.md`): the Kitty graphics protocol as pi sends it, PNG sent in the command, placed (`a=T`, `a=p`), queried and deleted, so an agent reading a screenshot shows it where it works. pi is told through `PI_IMAGE_PROTOCOL=kitty` in a pane, never changed; `CSI 16 t` answers the cell's size in device pixels. Each image holds its place in the grid as a placeholder at the start of each of its rows, so it scrolls, clears and leaves with its text; it is drawn over its cells, decoded once off the UI thread, a pane keeping at most 64 MB of PNG, 4,096 placements and 64 MB decoded. Copy, `read_pane` and ⌘-click read its cells as blanks. One that cannot be decoded says `image could not be shown`. Raw pixels, compression, files and the protocol's own placeholders are not taken; a program asking is told so. Launched from another terminal, Atelier drops that terminal's variables at start, so a program in a pane never mistakes it for one.

### Logotype
- The word `atelier`, lowercase, JetBrains Mono. No mark in the UI; the brand's wordmark and the app icon are in §2.

### Open
- [ ] ~~The light theme's palette~~: not for now (David, 6 December 2026: dark only). Kept for when it comes: A candidate: paper `#F2F1EC`, ink `#1D1D1B`, grey `#8C8B86`, rule `#DDDBD4`, agent `#7FA800`, you `#3A5BD9` (from `~/mockups/atelier-brand/quiet.html`).

---

## 17. Build order

Refined into one-conversation TDD milestones in `docs/plans/execution-plan.md`, which is the working checklist.

**Phase 0: Foundations**
- [ ] Cargo workspace skeleton; pin GPUI; `runtime_shaders` build verified without Xcode
- [ ] `core`: task file parse/write (frontmatter round-trip), board discovery in the vault, `board.yml`

**Phase 1: Terminal space**
- [ ] GPUI window with one terminal pane (`alacritty_terminal` + `portable-pty`)
- [ ] Pane splitting; layout serialize/restore to `.atelier/spaces/`
- [ ] OSC 133 parsing → command boundaries + exit codes

**Phase 2: Boards**
- [ ] Sidebar + kanban with drag-and-drop status changes
- [ ] Open task → space; markdown pane (edit + preview toggle)
- [ ] Task folder with a worktree per repo; remote-URL → local-clone config; env vars in panes

**Phase 3: Agents**
- [ ] Local socket server in the app (background thread → channel to UI)
- [ ] `atl` CLI over core + socket, incl. `atl status working | waiting | done` for agent hooks
- [ ] Settings → Agents: connect Claude Code (writes its hooks to `~/.claude/settings.json`), pi, Codex
- [ ] MCP server exposing §10 (our own JSON-RPC over stdio, not `rmcp`: David, M3.4)
- [x] ~~Local command log + agent hooks; summary and Commands list at sign-off~~: built (M3.6, M3.8), then removed by the revamp (item 3)

**Phase 4: Git and hooks**
- [ ] Debounced auto-commit, `Task-Id` trailers, background pull/push, sync states in the status bar
- [ ] Frontmatter merge driver
- [ ] Lifecycle hooks from `board.yml`

**Phase 5: Ship**
- [ ] Signing/notarization with `rcodesign`, DMG, Homebrew cask, auto-update
- [ ] Domain, landing page, brand assets

---

## 18. Screens still to design

Drawn so far: board (+ app and column menus, the vault switcher, adding and removing a vault), space (+ a long run, `atelier-space-run`), new task, go to, search, commands, sync states, task states, notifications, settings (agents, shortcuts, theme), first run, type and colour.

Still to draw:
1. ~~**Board settings** (Settings → Boards)~~: Settings › Boards is this Mac's switches (`atelier-settings-boards`, revamp item 12); a board's columns, hooks and layouts stay its `board.yml`, opened from a column's menu (Edit board.yml…).
2. ~~**New board**~~: drawn and built (`atelier-new-board`, the `+` menu, ⇧⌘B; 6 December 2026).
3. ~~**Markdown preview**~~: drawn in `atelier-review`, built (revamp item 9a, §6 Markdown pane).
4. ~~**The full work log**~~: gone with the work log (revamp item 3).
5. **The diff** (a pane of a task's space, ⇧⌘G; revamp item 5). The brief (David, 4 December 2026; M5.8): a view of its own, read only (no staging, reverting or committing: not a git panel, §6), side by side against where the task's branch left the default branch, committed, uncommitted and untracked work alike. Two scopes: every file the task changed, their list beside, or one file. Like the file reader it lives two ways: a tab in a space, following the worktree live as an agent works, and a place from sign-off (`board / task title / changes`, ⌘[ back to it), where `open diff` opens every file, a file's row that file, and a key opens it (not ⌘D, split right). To draw: the two sides and how a removal lines up with what replaced it, the change inside a line, the file list, a window too narrow for two sides (one column then), a long line, a large or generated file (a lockfile) folded, a binary or renamed file, and the tones of added and removed lines (§16 keeps lime for agents and coral for failure).
6. ~~**Empty board**, and **no agents connected**~~: drawn and built, 6 December 2026 (`atelier-empty-first-run`, `atelier-empty-board`; the status bar).
7. ~~**Away from the window:** the macOS notification and Dock badge when an agent starts waiting.~~ Drawn: `atelier-notifications` (§7).
8. **Settings → General.** With a row for your GitHub username (§3 Starting a task assigns it to you), until then the `"username"` line of `settings.json`.
9. ~~**Light theme.**~~ Not for now (David, 6 December 2026): dark only.
10. **Settings → Shortcuts, the full list.** The mockup draws 21 of the defaults (revamp item 12d); §6 has more, in the same four groups.
11. ~~**Find in a terminal pane**~~: drawn and built (`atelier-find`, 6 December 2026).
12. **The file reader** (§6 Space, ⌘-click). Drawn and built (M2.6): `atelier-file-reader`; editable since tabs (M1.8, `atelier-tabs`). Quitting never loses an edit not saved (David, 4 December 2026): it is kept as a draft per Mac (`drafts/` in Atelier's folder: your text and what the file held under it) and comes back, unsaved, the next time the file opens, as a space's tabs do at launch; a file changed meanwhile is said as an agent's change under your edit is. ⌘W twice still lets it go. The brief as it was: read-only (agents edit, you read), a pane beside the clicked one that ⌘W closes, line numbers, opens at a given line, follows the file live as an agent changes it. Markdown rendered, with ⇧⌘V for its source. Opening is instant whatever the size: only visible lines are laid out. A binary or unreadable file says so and offers Finder. Syntax colour: **YAML and markdown, the files Atelier asks you to edit, are coloured** (§16, `atelier-file-reader-syntax`, 10 December 2026), by our own small readers, no grammar. Open: code in general (scripts, Rust), which costs a highlighter and its grammars.
13. **The task menu** (§6 Board, right-click), and the confirmation when deleting a task with live agents. The column menu is the pattern. Drawn: `atelier-task-menu`, `atelier-task-delete`, `atelier-task-delete-failed`; built (M2.7, `docs/plans/task-menu.md`), with a selected task on the board.
14. **Tabs in a pane** (§6 Space): the strip with two or more tabs, each with its dot, name and close; the focused tab; a tab being dragged and where it would land. With one tab it stays the pane header of `atelier-space`.
15. ~~**A task's PRs**~~: not needed (David, 4 December 2026): PRs are a done hook, never shown by Atelier (§5, §11).

---

## 19. Prior art

- **cmux** (manaflow-ai/cmux): Ghostty-based terminal for agents; reference for notifications, agent hooks, socket/CLI design. GPL, don't copy code.
- **Backlog.md:** markdown-native kanban in git; reference for task file conventions.
- **Zed:** reference for GPUI patterns, terminal rendering, workspace/pane serialization (GPL parts: reference only).
- **npm `kanban`:** gives each card its own terminal + worktree. Study it for scope and gaps.

---

## 20. Mockups

All in this folder. Each HTML file has a matching PNG in `screenshots/`. The HTML loads JetBrains Mono from Google Fonts; avatars are in `mockups/avatars/`.

| File | Screen |
|---|---|
| `atelier-board` | the board: the vault switcher, sidebar with live dots, four columns, task rows, status bar |
| `atelier-vault-menu` | the vault switcher open: each vault's agents, Add vault, Show in Finder |
| `atelier-vault-add` | adding a vault: clone, open folder, or new |
| `atelier-vault-remove-menu` | a vault's right-click menu: switch to, show in Finder, rename, remove |
| `atelier-vault-remove` | removing a vault: what stays, the agents stopped, changes not pushed |
| `atelier-board-app-menu` | app menu |
| `atelier-board-column-menu` | column `···` menu, incl. "when a task lands here" hooks |
| ~~`atelier-board-views-menu`~~ | removed (revamp item 11) |
| ~~`atelier-new-view`~~ | removed (revamp item 11) |
| `atelier-new-task` | new task sheet |
| `atelier-new-board`, `-taken` | new board sheet, and a name taken |
| `atelier-empty-first-run`, `atelier-empty-board` | a board with no task: the vault's first, and another |
| `atelier-empty-vault` | a vault with no board |
| `atelier-new-hover`, `atelier-new-menu` | the title bar's `+`, under the pointer and its menu |
| `atelier-go-to` | ⌘P go to |
| `atelier-search` | ⇧⌘F search the vault |
| `atelier-commands` | ⇧⌘P commands |
| `atelier-space` | a space: panes of tabs, agents, the task's markdown, a shell, a file |
| `atelier-space-run` | a long run popped into view beside its agent |
| `atelier-tabs` | tabs in a pane: the strip, its menu, dragging |
| `atelier-file-reader` | a file opened with ⌘-click |
| `atelier-file-reader-syntax` | YAML and markdown in colour: `board.yml` and a task file |
| `atelier-task-menu` | a task row's right-click menu |
| `atelier-task-delete` | deleting a task with live agents |
| `atelier-move-to-board` | a task dragged onto another board in the sidebar, let go, and refused |
| `atelier-task-delete-failed` | a delete that could not finish |
| ~~`atelier-sign-off`~~ | removed (revamp item 3) |
| ~~`atelier-sign-off-failed`~~ | removed (revamp item 3) |
| `atelier-sync-states` | the status bar's six sync states |
| `atelier-task-states` | the five dots (revamp item 8) |
| `atelier-notifications` | macOS banners for what waits on you, light and dark, and their rules |
| `atelier-notification-desktop` | a banner while you are in another app, with the Dock |
| `atelier-settings-agents` | connecting Claude Code, pi, Codex, any CLI agent |
| `atelier-agents-none` | Settings › Agents with no agent found: their docs, Look again |
| `atelier-find` | find in a terminal pane, the second of three found |
| `atelier-done-timeline`, `atelier-done-range` | a board's done tasks by day, and its range menu |
| `atelier-tip-rules` | shortcut hints, and their rules |
| `atelier-setup` | a new task's first pane: its setup, what its copies lack |
| `atelier-settings-boards` | how moves, agents and the diff go: hooks confirmed, layouts, `## Implementation`, folds |
| `atelier-settings-shortcuts` | shortcuts, our keys; changing one (press keys, cancel) |
| `atelier-settings-theme` | theme |
| `atelier-first-run` | choosing or cloning the vault |
| `atelier-type-and-colour` | the type and colour sheet |

Earlier explorations, superseded by the above: `~/mockups/control-center/kanban.html` (first interactive prototype), `~/mockups/atelier-brand/quiet.html` and `directions.html` (brand directions).
