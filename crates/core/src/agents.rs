//! Agents as they report themselves (decisions.md §7): one state per pane, rolled up to its task,
//! its board and the app. A state never moves a card; it only lights dots.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::date;
use crate::json::Json;
use crate::space::PaneId;
use crate::task::TaskId;

/// An agent Atelier knows by name: how it is called, where its config lives, how it resumes.
/// Everything that differs between agents is said here, once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Harness {
    Claude,
    Pi,
    Codex,
}

impl Harness {
    pub const ALL: [Harness; 3] = [Harness::Claude, Harness::Pi, Harness::Codex];

    /// Its name in `atl status --harness` and in a space file.
    pub fn name(self) -> &'static str {
        match self {
            Harness::Claude => "claude",
            Harness::Pi => "pi",
            Harness::Codex => "codex",
        }
    }

    pub fn parse(name: &str) -> Option<Harness> {
        Harness::ALL.into_iter().find(|harness| harness.name() == name)
    }

    /// How it is named on screen: a pane's header, Settings.
    pub fn title(self) -> &'static str {
        match self {
            Harness::Claude => "Claude Code",
            Harness::Pi => "pi",
            Harness::Codex => "Codex",
        }
    }

    /// The variable that names its profile, its config folder.
    pub fn profile_var(self) -> &'static str {
        match self {
            Harness::Claude => "CLAUDE_CONFIG_DIR",
            Harness::Pi => "PI_CODING_AGENT_DIR",
            Harness::Codex => "CODEX_HOME",
        }
    }

    /// Its config folder when nothing says otherwise; its other profiles sit beside it, named
    /// after it (`~/.claude-personal`).
    pub fn default_folder(self, home: &Path) -> PathBuf {
        match self {
            Harness::Claude => home.join(".claude"),
            Harness::Pi => home.join(".pi/agent"),
            Harness::Codex => home.join(".codex"),
        }
    }

    /// The command that starts it on `prompt`, typed into a shell.
    pub fn start(self, prompt: &str) -> String {
        format!("{} {prompt}", self.name())
    }

    /// The command that resumes one of its conversations, typed into a shell.
    pub fn resume(self, session: &str) -> String {
        let session = crate::quote::shell_word(session);
        match self {
            Harness::Claude => format!("claude --resume {session}"),
            Harness::Pi => format!("pi --session {session}"),
            Harness::Codex => format!("codex resume {session}"),
        }
    }
}

/// What an agent Atelier starts is told, as one double-quoted shell word: its task file's path
/// (`atl task path`, run in the pane), and, if `ask`, to rewrite the file's `## Implementation`
/// when it stops (decisions.md §3).
pub fn start_prompt(ask: bool) -> String {
    const PATH: &str = "$(atl task path)";
    match ask {
        true => format!(
            "\"Your task is in {PATH}. When you stop, rewrite its ## Implementation section: what the work \
             does now, ending with a Read in this order list of files.\""
        ),
        false => format!("\"{PATH}\""),
    }
}

/// What an agent said last (`atl status working | waiting | done`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    Working,
    /// Stuck on you: a permission, a question.
    NeedsYou,
    /// Its turn is over: yours to look.
    Done,
}

impl Report {
    /// The word `atl status` takes.
    pub fn parse(word: &str) -> Option<Report> {
        [Report::Working, Report::NeedsYou, Report::Done].into_iter().find(|report| report.as_str() == word)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Report::Working => "working",
            Report::NeedsYou => "waiting",
            Report::Done => "done",
        }
    }

    /// How a pane header says it.
    pub fn words(self) -> &'static str {
        match self {
            Report::Working => "thinking",
            Report::NeedsYou => "needs you",
            Report::Done => "done",
        }
    }
}

/// What an agent's hook said with its state: which agent, its session and profile (to resume it),
/// its own words, and the command it runs in its own shell. Each optional.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detail {
    /// `claude`, `pi`, `codex`.
    pub harness: Option<String>,
    pub session: Option<String>,
    /// Its config folder, when not the default (`CLAUDE_CONFIG_DIR`, `PI_CODING_AGENT_DIR`,
    /// `CODEX_HOME`).
    pub profile: Option<String>,
    pub message: Option<String>,
    pub command: Option<String>,
    /// Where it works (its shell tool's folder).
    pub cwd: Option<String>,
    /// How the command it ran ended, when it says (`PostToolUse`, `PostToolUseFailure`).
    pub exit: Option<i32>,
    /// How long the command it ran took, when it says.
    pub duration_ms: Option<u64>,
    /// The command that ended (`PostToolUse`), so commands run at once each end as their own.
    pub ended: Option<String>,
    /// What its tool said of a test run it ended (`41 passed`), read from the payload's output:
    /// only the counts travel, never the output.
    pub result: Option<String>,
}

/// An agent's own command that ended: what the command log keeps of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub line: String,
    pub cwd: Option<String>,
    /// `None` when the agent did not say.
    pub exit: Option<i32>,
    pub duration: Duration,
    /// What its tool said of a test run (`41 passed`).
    pub result: Option<String>,
}

/// What a report did: whether anything shown changed, the command it started (with where), and
/// the commands it ended, for the command log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reported {
    pub changed: bool,
    pub started: Option<Option<String>>,
    pub finished: Vec<Finished>,
}

/// The most of an agent's commands followed at once: past it, the oldest ends, said unknown.
pub const MAX_RUNNING: usize = 8;

/// What an agent's hook payload (the JSON Claude Code and Codex send on stdin) says: its
/// session, its message (`Notification`), and the command a shell tool runs (`PreToolUse`).
pub fn from_payload(payload: &Json) -> Detail {
    let said = |key: &str| payload.get(key).and_then(Json::as_str).map(String::from);
    // Only a shell runs a command the agent runs: another tool's `command` argument (an MCP
    // server's, Atelier's own `run`) is not one.
    let shell = said("tool_name").is_none_or(|tool| SHELL_TOOLS.contains(&tool.as_str()));
    let input = payload.get("tool_input").filter(|_| shell);
    let command = input.and_then(|input| match input.get("command").or_else(|| input.get("cmd"))? {
        Json::Str(line) => Some(line.clone()),
        // An argv: the script a shell is handed with `-c` / `-lc` is the command; else its words.
        Json::Array(argv) => {
            let words: Vec<&str> = argv.iter().filter_map(Json::as_str).collect();
            let script = words.iter().position(|word| matches!(*word, "-c" | "-lc")).and_then(|at| words.get(at + 1));
            Some(script.map_or_else(|| words.join(" "), |script| script.to_string()))
        }
        _ => None,
    });
    // A permission prompt says so even when its agent's payload has no words (Codex).
    let asked = said("hook_event_name").as_deref() == Some("PermissionRequest");
    let message = said("message").or_else(|| asked.then(|| "needs your permission".into()));
    // An end says which command ended, how and in how long; a tool that runs none (an edit)
    // ends none.
    let event = said("hook_event_name");
    let ended = command.clone().filter(|_| matches!(event.as_deref(), Some("PostToolUse" | "PostToolUseFailure")));
    let said_of_command = |value: Option<i64>| value.filter(|_| command.is_some());
    // What a test run that ended said of itself, from its output: only its counts are kept.
    let result = ended.as_ref().and_then(|_| crate::results::summary(&output_of(payload)));
    Detail {
        result,
        session: said("session_id"),
        message,
        cwd: said("cwd"),
        exit: exit_of(payload).filter(|_| command.is_some()),
        duration_ms: said_of_command(payload.get("duration_ms").and_then(Json::as_i64))
            .and_then(|ms| u64::try_from(ms).ok()),
        ended,
        command,
        ..Detail::default()
    }
}

/// A finished command's output as its hook gave it: Codex's `tool_response` text, Claude Code's
/// `stdout` and `stderr`, a failure's `error`.
fn output_of(payload: &Json) -> String {
    let response = payload.get("tool_response");
    let parts = [
        response.and_then(Json::as_str),
        response.and_then(|response| response.get("stdout")).and_then(Json::as_str),
        response.and_then(|response| response.get("output")).and_then(Json::as_str),
        response.and_then(|response| response.get("stderr")).and_then(Json::as_str),
        payload.get("error").and_then(Json::as_str),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join("\n")
}

/// The names agents give their shell tool in their hooks' payloads (Claude Code and Codex: `Bash`).
const SHELL_TOOLS: [&str; 6] = ["Bash", "bash", "shell", "exec_command", "shell_command", "local_shell"];

/// How a finished command ended, as Claude Code says it: `PostToolUse` is one that succeeded
/// (unless you stopped it), `PostToolUseFailure` says `Exit code N`. Codex says neither.
fn exit_of(payload: &Json) -> Option<i32> {
    match payload.get("hook_event_name").and_then(Json::as_str)? {
        "PostToolUse" => {
            let response = payload.get("tool_response")?;
            let stopped = response.get("interrupted") == Some(&Json::Bool(true));
            (matches!(response, Json::Object(_)) && !stopped).then_some(0)
        }
        "PostToolUseFailure" => {
            let said = payload.get("error").and_then(Json::as_str)?;
            said.strip_prefix("Exit code ")?.split(|c: char| !c.is_ascii_digit() && c != '-').next()?.parse().ok()
        }
        _ => None,
    }
}

/// The notifications that wait on you (Claude Code's `notification_type`): a permission, a
/// question. Its others are not a wait: `idle_prompt` reminds you of a turn already done,
/// `elicitation_complete` is an answer given, `auth_success` a login.
const WAITS: [&str; 5] = [
    "permission_prompt",
    "worker_permission_prompt",
    "elicitation_dialog",
    "elicitation_url_dialog",
    "agent_needs_input",
];

/// Whether what a hook sent waits on you: anything but a notification of a kind that does not.
pub fn waits_on_you(payload: &Json) -> bool {
    match payload.get("notification_type").and_then(Json::as_str) {
        Some(kind) => WAITS.contains(&kind),
        None => true,
    }
}

/// A command starts for `agent`, the latest of its running ones; past `MAX_RUNNING`, the oldest
/// ends, how unknown.
fn start(agent: &mut Agent, line: String, at: SystemTime) -> Option<Finished> {
    agent.commands.push((line, at));
    let dropped = (agent.commands.len() > MAX_RUNNING).then(|| {
        let (line, started) = agent.commands.remove(0);
        Finished { line, cwd: agent.cwd.clone(), exit: None, duration: since(started, at), result: None }
    });
    agent.command = agent.commands.last().cloned();
    dropped
}

fn since(started: SystemTime, at: SystemTime) -> Duration {
    at.duration_since(started).unwrap_or_default()
}

/// A lit dot: an agent working (lime), or one waiting on you (blue).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lit {
    Working,
    Waiting,
}

/// One agent: what it said, and since when it has been saying it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub report: Report,
    pub since: SystemTime,
    /// Which agent, and its session and profile, to resume it: kept from whichever report said.
    pub harness: Option<String>,
    pub session: Option<String>,
    pub profile: Option<String>,
    /// What it said while it waits on you, for that wait only.
    pub message: Option<String>,
    /// The command it runs in its own shell, and since when, until its next report.
    pub command: Option<(String, SystemTime)>,
    /// The command it asks permission to run, while it asks.
    pub asked: Option<String>,
    /// Where it works, as it last said.
    pub cwd: Option<String>,
    /// Its commands running now, oldest first, each since when: several at once when it runs
    /// them in parallel. `command` is the latest.
    pub commands: Vec<(String, SystemTime)>,
    /// Whether you have seen what it last said: its pane on screen since.
    pub seen: bool,
}

impl Agent {
    /// How its pane header says what it is doing: `thinking`, `needs permission`, `needs you`,
    /// `done`.
    pub fn words(&self) -> &'static str {
        match self.report {
            Report::NeedsYou if self.asks_permission() => "needs permission",
            report => report.words(),
        }
    }

    /// Whether what it waits on is a permission, as its own words say.
    pub fn asks_permission(&self) -> bool {
        self.report == Report::NeedsYou && self.message.as_deref().is_some_and(|message| message.contains("permission"))
    }

    /// Its dot: lime while it works, blue while it is stuck on you (a permission, a question) until
    /// you answer. Its turn over lights nothing (David, 5 December 2026): its banner and its card's
    /// words say it, until you have seen it.
    pub fn lit(&self) -> Option<Lit> {
        match self.report {
            Report::Working => Some(Lit::Working),
            Report::NeedsYou => Some(Lit::Waiting),
            Report::Done => None,
        }
    }

    /// Whether its card says it: it works or waits on you, or its turn is over and not seen yet.
    pub fn shows(&self) -> bool {
        self.lit().is_some() || !self.seen
    }

    /// Whether it waits on you (blue).
    pub fn waits(&self) -> bool {
        self.lit() == Some(Lit::Waiting)
    }

    /// Its command, as a running one is said.
    fn running(&self) -> Option<Running> {
        let (line, started) = self.command.clone()?;
        Some(Running { line: Some(line), started, quiet_since: None })
    }
}

/// A task's agents, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaskAgents {
    pub working: usize,
    pub needs_you: usize,
    /// Of those that need you, the ones asking a permission.
    pub asks_permission: usize,
    pub done: usize,
    /// When what the task shows last changed: the newest of its agents' states.
    pub since: Option<SystemTime>,
}

impl TaskAgents {
    /// The task's dot: lime while any agent works, else blue while any is stuck on you; unlit
    /// otherwise.
    pub fn lit(&self) -> Option<Lit> {
        match () {
            _ if self.working > 0 => Some(Lit::Working),
            _ if self.needs_you > 0 => Some(Lit::Waiting),
            _ => None,
        }
    }

    /// What its meta line says of its agents: `thinking`, `needs you`, `done`, or for several
    /// `2 agents, 1 needs you`.
    pub fn words(&self) -> Option<String> {
        let count = self.working + self.needs_you + self.done;
        if count == 1 {
            let words = match () {
                _ if self.working == 1 => Report::Working.words(),
                _ if self.asks_permission == 1 => "needs permission",
                _ if self.needs_you == 1 => Report::NeedsYou.words(),
                _ => Report::Done.words(),
            };
            return Some(words.to_string());
        }
        // Several: what most needs you, said first.
        let detail = match () {
            _ if self.asks_permission == 1 && self.needs_you == 1 => Some("1 needs permission".to_string()),
            _ if self.needs_you == 1 => Some("1 needs you".to_string()),
            _ if self.needs_you > 1 => Some(format!("{} need you", self.needs_you)),
            _ if self.done > 0 => Some(format!("{} done", self.done)),
            _ => None,
        };
        (count > 1).then(|| match detail {
            Some(detail) => format!("{count} agents, {detail}"),
            None => format!("{count} agents"),
        })
    }
}

/// After this long without output, a running command is said to be quiet (decisions.md §6 Space).
pub const QUIET_AFTER: Duration = Duration::from_secs(60);

/// The most of a command line a label shows.
pub const MAX_COMMAND_CHARS: usize = 32;

/// A command running in a pane: its line, when it started, and since when it has been quiet (no
/// output for `QUIET_AFTER`), while it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub line: Option<String>,
    pub started: SystemTime,
    pub quiet_since: Option<SystemTime>,
}

/// Since when a command is quiet, given its last output: only once `QUIET_AFTER` has passed.
pub fn quiet_since(last_output: SystemTime, now: SystemTime) -> Option<SystemTime> {
    (now.duration_since(last_output).unwrap_or_default() >= QUIET_AFTER).then_some(last_output)
}

/// How long until a running command's label next reads differently: its count ticks, or it goes
/// quiet. What a pane header waits for to draw again, rather than drawing every frame.
pub fn until_label_changes(started: SystemTime, last_output: SystemTime, now: SystemTime) -> Duration {
    let since = |then: SystemTime| now.duration_since(then).unwrap_or_default();
    // The next tick of a count `date::short` gives: in seconds, minutes, hours, days.
    let tick = |elapsed: Duration| {
        let unit = match elapsed.as_secs() {
            0..60 => 1,
            60..3600 => 60,
            3600..86_400 => 3600,
            _ => 86_400,
        };
        Duration::from_secs(unit - elapsed.as_secs() % unit)
    };
    let quiet = since(last_output);
    match quiet >= QUIET_AFTER {
        true => tick(quiet),
        false => tick(since(started)).min(QUIET_AFTER - quiet),
    }
}

impl Running {
    /// How a pane header or a task row says it: `cargo test · 4m`, or `cargo test · quiet 1m` once
    /// nothing has come out for a minute.
    pub fn label(&self, now: SystemTime) -> String {
        let line = self.line.as_deref().map(str::trim).filter(|line| !line.is_empty()).unwrap_or("a command");
        let line = match line.char_indices().nth(MAX_COMMAND_CHARS) {
            Some((cut, _)) => format!("{} \u{2026}", line[..cut].trim_end()),
            None => line.to_string(),
        };
        let since = |then: SystemTime| now.duration_since(then).unwrap_or_default();
        match self.quiet_since {
            Some(quiet) => format!("{line} \u{b7} quiet {}", date::short(since(quiet))),
            None => format!("{line} \u{b7} {}", date::short(since(self.started))),
        }
    }
}

/// Every agent the app has heard from, by the pane it runs in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agents {
    panes: BTreeMap<(TaskId, PaneId), Agent>,
    /// What runs in each pane now, agent or not.
    running: BTreeMap<(TaskId, PaneId), Running>,
}

impl Agents {
    /// An agent's report; its `since` moves only when what it says changes. Whether anything did.
    pub fn report(&mut self, task: &TaskId, pane: PaneId, report: Report, at: SystemTime) -> bool {
        self.report_with(task, pane, report, Detail::default(), at).changed
    }

    /// An agent's report with what its hook said: who it is (kept until said otherwise), why it
    /// waits, what it runs. Whether anything shown changed.
    pub fn report_with(
        &mut self,
        task: &TaskId,
        pane: PaneId,
        report: Report,
        detail: Detail,
        at: SystemTime,
    ) -> Reported {
        let key = (task.clone(), pane);
        let before = self.panes.get(&key);
        let mut agent = before.cloned().unwrap_or(Agent {
            report,
            since: at,
            harness: None,
            session: None,
            profile: None,
            message: None,
            command: None,
            asked: None,
            cwd: None,
            commands: Vec::new(),
            seen: false,
        });
        let mut reported = Reported::default();
        if agent.report != report {
            (agent.report, agent.since, agent.seen) = (report, at, false);
        }
        agent.harness = detail.harness.clone().or(agent.harness);
        agent.session = detail.session.clone().or(agent.session);
        agent.profile = detail.profile.clone().or(agent.profile);
        agent.cwd = detail.cwd.clone().or(agent.cwd);
        agent.message = detail.message.clone().filter(|_| report == Report::NeedsYou);
        // What ended: the command the end names, else (an end naming none, an older hook) the latest.
        let named =
            detail.ended.as_ref().and_then(|line| agent.commands.iter().position(|(running, _)| running == line));
        let unnamed = detail.ended.is_none()
            && detail.command.is_none()
            && (detail.exit.is_some() || detail.duration_ms.is_some());
        let ended = named.or_else(|| agent.commands.len().checked_sub(1).filter(|_| unnamed));
        if let Some(at_index) = ended {
            let (line, started) = agent.commands.remove(at_index);
            let duration = detail.duration_ms.map_or_else(|| since(started, at), Duration::from_millis);
            let result = detail.result.clone();
            reported.finished.push(Finished { line, cwd: agent.cwd.clone(), exit: detail.exit, duration, result });
        }
        match report {
            Report::Working => {
                if let Some(line) =
                    detail.command.filter(|line| !agent.commands.iter().any(|(running, _)| running == line))
                {
                    reported.finished.extend(start(&mut agent, line, at));
                    reported.started = Some(agent.cwd.clone());
                }
                agent.asked = None;
            }
            // What it ran when it stopped to ask has not run: kept as what an answer lets it run
            // (said again, it is kept).
            Report::NeedsYou => {
                let ran = agent.commands.pop().map(|(line, _)| line);
                agent.asked = ran.or(agent.asked.take());
            }
            // Its turn is over: what never said it ended ended with it, how unknown.
            Report::Done => {
                for (line, started) in agent.commands.drain(..) {
                    reported.finished.push(Finished {
                        line,
                        cwd: agent.cwd.clone(),
                        exit: None,
                        duration: since(started, at),
                        result: None,
                    });
                }
                agent.asked = None;
            }
        }
        agent.command = agent.commands.last().cloned();
        reported.changed = before != Some(&agent);
        self.panes.insert(key, agent);
        reported
    }

    /// You answered an agent's permission prompt (Enter in its pane): it works again, running what
    /// it asked to, from now. No agent says so until its tool ends. Whether that changed anything.
    pub fn answered(&mut self, task: &TaskId, pane: PaneId, at: SystemTime) -> Reported {
        let Some(agent) = self.panes.get_mut(&(task.clone(), pane)) else { return Reported::default() };
        if agent.report != Report::NeedsYou || !agent.asks_permission() {
            return Reported::default();
        }
        (agent.report, agent.since, agent.message) = (Report::Working, at, None);
        let mut reported = Reported { changed: true, ..Reported::default() };
        if let Some(line) = agent.asked.take() {
            reported.finished.extend(start(agent, line, at));
            reported.started = Some(agent.cwd.clone());
        }
        reported
    }

    /// You are looking at `panes` of `task`: a turn over in one of them is seen, and goes quiet.
    /// What stops to ask you stays until you answer. Whether anything shown changed.
    pub fn look(&mut self, task: &TaskId, panes: &[PaneId]) -> bool {
        let mut changed = false;
        for pane in panes {
            if let Some(agent) = self.panes.get_mut(&(task.clone(), *pane))
                && agent.report == Report::Done
                && !agent.seen
            {
                agent.seen = true;
                changed = true;
            }
        }
        changed
    }

    /// A pane closed, or its program ended: its agent goes. Whether there was one.
    pub fn forget(&mut self, task: &TaskId, pane: PaneId) -> bool {
        let ran = self.running.remove(&(task.clone(), pane)).is_some();
        self.panes.remove(&(task.clone(), pane)).is_some() || ran
    }

    /// What runs in a pane now (`None`: nothing). Whether that changed.
    pub fn set_running(&mut self, task: &TaskId, pane: PaneId, running: Option<Running>) -> bool {
        let key = (task.clone(), pane);
        match running {
            Some(running) if self.running.get(&key) == Some(&running) => false,
            Some(running) => {
                self.running.insert(key, running);
                true
            }
            None => self.running.remove(&key).is_some(),
        }
    }

    /// The task's command running now: of its panes', the one started last. What a pane with an
    /// agent runs at its prompt is the agent itself (`pi`), not a command: only what it runs is.
    pub fn running(&self, task: &TaskId) -> Option<Running> {
        let range = (task.clone(), PaneId(0))..=(task.clone(), PaneId(u64::MAX));
        let shells = self
            .running
            .range(range)
            .filter(|(pane, _)| !self.panes.contains_key(*pane))
            .map(|(_, running)| running.clone());
        let agents = self.task_range(task).filter_map(|(_, agent)| agent.running());
        shells.chain(agents).max_by_key(|running| running.started)
    }

    /// The command an agent runs in its own shell, in its pane.
    pub fn agent_running(&self, task: &TaskId, pane: PaneId) -> Option<Running> {
        self.of_pane(task, pane)?.running()
    }

    pub fn of_pane(&self, task: &TaskId, pane: PaneId) -> Option<&Agent> {
        self.panes.get(&(task.clone(), pane))
    }

    /// A task's agents: a range of the map, never a walk of all of it.
    /// Every agent heard from, by its task and pane, in task order.
    pub fn each(&self) -> impl Iterator<Item = (&TaskId, PaneId, &Agent)> {
        self.panes.iter().map(|((task, pane), agent)| (task, *pane, agent))
    }

    fn task_range<'a>(&'a self, task: &TaskId) -> impl Iterator<Item = (PaneId, &'a Agent)> + 'a {
        let range = (task.clone(), PaneId(0))..=(task.clone(), PaneId(u64::MAX));
        self.panes.range(range).map(|((_, pane), agent)| (*pane, agent))
    }

    /// The agents live in a task's panes, by what they say they are (`claude`, `pi`; `None`
    /// when unsaid): what deleting the task would stop.
    pub fn in_task(&self, task: &TaskId) -> Vec<Option<&str>> {
        self.task_range(task).map(|(_, agent)| agent.harness.as_deref()).collect()
    }

    /// The agent that last said something in a task: its pane, what it is (`claude`), and when.
    /// Who finished it, for sign-off.
    pub fn last_in_task(&self, task: &TaskId) -> Option<(PaneId, Option<&str>, SystemTime)> {
        let (pane, agent) = self.task_range(task).max_by_key(|(_, agent)| agent.since)?;
        Some((pane, agent.harness.as_deref(), agent.since))
    }

    /// A task's agents that show: one quiet (its turn over and seen) says nothing on its row.
    pub fn of_task(&self, task: &TaskId) -> TaskAgents {
        let mut counted = TaskAgents::default();
        for (_, agent) in self.task_range(task).filter(|(_, agent)| agent.shows()) {
            match agent.report {
                Report::Working => counted.working += 1,
                Report::NeedsYou => {
                    counted.needs_you += 1;
                    counted.asks_permission += usize::from(agent.asks_permission());
                }
                Report::Done => counted.done += 1,
            }
            counted.since = counted.since.max(Some(agent.since));
        }
        counted
    }

    /// One dot per agent, grouped as `group` says (its task's board), working ones first: every
    /// board's in one pass over the agents.
    pub fn dots_by<K: Ord>(&self, group: impl Fn(&TaskId) -> Option<K>) -> BTreeMap<K, Vec<Lit>> {
        let mut dots: BTreeMap<K, Vec<Lit>> = BTreeMap::new();
        for ((task, _), agent) in &self.panes {
            if let (Some(key), Some(lit)) = (group(task), agent.lit()) {
                dots.entry(key).or_default().push(lit);
            }
        }
        for lits in dots.values_mut() {
            lits.sort();
        }
        dots
    }

    /// App-wide: agents working, and agents waiting on you.
    pub fn counts(&self) -> (usize, usize) {
        let count = |lit| self.panes.values().filter(|agent| agent.lit() == Some(lit)).count();
        (count(Lit::Working), count(Lit::Waiting))
    }

    /// Turns over that you have not seen yet: what the banners told you, its cards say.
    pub fn unseen(&self) -> usize {
        self.panes.values().filter(|agent| agent.report == Report::Done && !agent.seen).count()
    }

    /// The task to go to next for what waits on you (⇧⌘U), and its pane that has waited longest:
    /// tasks by how long their longest-waiting agent has waited, longest first; from `current`,
    /// the one after it, round to the first.
    pub fn next_waiting(&self, current: Option<&TaskId>) -> Option<(TaskId, PaneId)> {
        // Each task once, by its longest-waiting agent: (since, task, pane).
        let mut longest: BTreeMap<&TaskId, (SystemTime, PaneId)> = BTreeMap::new();
        for ((task, pane), agent) in &self.panes {
            if agent.waits() {
                let entry = longest.entry(task).or_insert((agent.since, *pane));
                *entry = (*entry).min((agent.since, *pane));
            }
        }
        let mut order: Vec<(SystemTime, &TaskId, PaneId)> =
            longest.into_iter().map(|(task, (since, pane))| (since, task, pane)).collect();
        order.sort();
        let after = current.and_then(|current| order.iter().position(|(_, task, _)| *task == current));
        let next = after.map_or(0, |at| (at + 1) % order.len());
        order.get(next).map(|(_, task, pane)| ((*task).clone(), *pane))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn task(id: &str) -> TaskId {
        TaskId::parse(id).unwrap()
    }

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn the_last_agent_to_say_something_in_a_task_is_who_finished_it() {
        let mut agents = Agents::default();
        assert_eq!(agents.last_in_task(&task("a")), None);
        let claude = Detail { harness: Some("claude".into()), ..Detail::default() };
        agents.report_with(&task("a"), PaneId(1), Report::Done, claude, at(5));
        agents.report(&task("a"), PaneId(2), Report::Working, at(3));
        agents.report(&task("b"), PaneId(3), Report::Done, at(9));
        assert_eq!(agents.last_in_task(&task("a")), Some((PaneId(1), Some("claude"), at(5))));
    }

    #[test]
    fn a_task_s_live_agents_are_listed_by_harness() {
        let mut agents = Agents::default();
        assert!(agents.in_task(&task("a")).is_empty());
        let claude = Detail { harness: Some("claude".into()), ..Detail::default() };
        agents.report_with(&task("a"), PaneId(1), Report::Working, claude, at(1));
        agents.report(&task("a"), PaneId(2), Report::Done, at(2));
        agents.report(&task("b"), PaneId(3), Report::Working, at(3));
        assert_eq!(agents.in_task(&task("a")), [Some("claude"), None]);
    }

    #[test]
    fn only_a_notification_that_waits_on_you_is_a_wait() {
        // Payloads as Claude Code 2.1.336 and Codex 0.173 sent them (docs/plans/connecting-agents.md).
        let waits = |text: &str| waits_on_you(&Json::parse(text).unwrap());
        assert!(waits(r#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#));
        assert!(waits(r#"{"hook_event_name":"Notification","notification_type":"elicitation_dialog"}"#));
        assert!(waits(r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash"}"#), "a prompt itself");
        assert!(waits(r#"{"hook_event_name":"Notification","message":"older, untyped"}"#));
        // A reminder 60 s after a turn already done, an answer given, a login: nothing new is yours.
        assert!(!waits(r#"{"hook_event_name":"Notification","notification_type":"idle_prompt"}"#));
        assert!(!waits(r#"{"hook_event_name":"Notification","notification_type":"elicitation_complete"}"#));
        assert!(!waits(r#"{"hook_event_name":"Notification","notification_type":"auth_success"}"#));
    }

    #[test]
    fn a_permission_prompt_says_it_needs_permission_in_any_agent() {
        // Codex's PermissionRequest has no message of its own.
        let asked = from_payload(
            &Json::parse(r#"{"session_id":"019a","hook_event_name":"PermissionRequest","tool_name":"exec_command"}"#)
                .unwrap(),
        );
        let agent = Agent {
            report: Report::NeedsYou,
            since: at(0),
            harness: None,
            session: None,
            profile: None,
            message: asked.message,
            command: None,
            asked: None,
            cwd: None,
            commands: Vec::new(),
            seen: false,
        };
        assert_eq!(agent.words(), "needs permission");
    }

    #[test]
    fn a_finished_test_run_says_its_counts_and_nothing_else_of_its_output() {
        let read = |text: &str| from_payload(&Json::parse(text).unwrap());
        let passed = read(
            r#"{"hook_event_name":"PostToolUse","tool_input":{"command":"cargo test"},"tool_response":{"stdout":"running 41 tests\ntest result: ok. 41 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n","stderr":"","interrupted":false}}"#,
        );
        assert_eq!(passed.result.as_deref(), Some("41 passed"));
        let failed = read(
            r#"{"hook_event_name":"PostToolUseFailure","tool_input":{"command":"cargo test"},"error":"Exit code 101\ntest result: FAILED. 40 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n"}"#,
        );
        assert_eq!(failed.result.as_deref(), Some("40 passed, 1 failed"));
        let codex = read(
            r#"{"hook_event_name":"PostToolUse","tool_input":{"command":"pytest"},"tool_response":"=== 3 passed in 0.1s ===\n"}"#,
        );
        assert_eq!(codex.result.as_deref(), Some("3 passed"), "its output as a string");
        let started = read(r#"{"hook_event_name":"PreToolUse","tool_input":{"command":"cargo test"}}"#);
        assert_eq!(started.result, None, "nothing ended yet");
        let build = read(
            r#"{"hook_event_name":"PostToolUse","tool_input":{"command":"cargo build"},"tool_response":{"stdout":"Finished dev\n"}}"#,
        );
        assert_eq!(build.result, None, "no tool's summary, nothing said");
    }

    #[test]
    fn a_finished_command_says_how_it_ended_as_each_agent_tells_it() {
        let read = |text: &str| from_payload(&Json::parse(text).unwrap());
        // Claude Code: PostToolUse is a command that succeeded, PostToolUseFailure one that did not.
        let ok = read(
            r#"{"hook_event_name":"PostToolUse","cwd":"/w","tool_input":{"command":"ls"},"tool_response":{"stdout":"a","interrupted":false},"duration_ms":916}"#,
        );
        assert_eq!((ok.exit, ok.duration_ms, ok.cwd.as_deref()), (Some(0), Some(916), Some("/w")));
        let failed = read(
            r#"{"hook_event_name":"PostToolUseFailure","cwd":"/w","tool_input":{"command":"cargo test"},"error":"Exit code 101\nerror: tests failed","is_interrupt":false,"duration_ms":913}"#,
        );
        assert_eq!(failed.exit, Some(101));
        let stopped = read(
            r#"{"hook_event_name":"PostToolUseFailure","tool_input":{"command":"sleep 9"},"error":"Interrupted","is_interrupt":true}"#,
        );
        assert_eq!(stopped.exit, None, "stopped, not an exit code");
        let interrupted = read(
            r#"{"hook_event_name":"PostToolUse","tool_input":{"command":"sleep 9"},"tool_response":{"interrupted":true}}"#,
        );
        assert_eq!(interrupted.exit, None);
        // Only a shell runs a command: another tool's `command` argument (Atelier's own `run`,
        // which Codex's hooks see too) is not one the agent runs.
        let mcp = read(
            r#"{"hook_event_name":"PreToolUse","tool_name":"mcp__atelier__run","tool_input":{"command":"cargo test"}}"#,
        );
        assert_eq!(mcp.command, None);
        let codex_shell = read(r#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"ls"}}"#);
        assert_eq!(codex_shell.command.as_deref(), Some("ls"));
        // A tool that runs no command (an edit) ends no command.
        let edit = read(
            r#"{"hook_event_name":"PostToolUse","tool_input":{"file_path":"a.rs"},"tool_response":{"ok":true},"duration_ms":3}"#,
        );
        assert_eq!((edit.exit, edit.duration_ms, edit.ended), (None, None, None));
        assert_eq!(ok.ended.as_deref(), Some("ls"), "which command ended");
        // Codex says its output, never its exit code.
        let codex = read(r#"{"hook_event_name":"PostToolUse","cwd":"/w","tool_response":"ls: no such file\n"}"#);
        assert_eq!((codex.exit, codex.duration_ms, codex.cwd.as_deref()), (None, None, Some("/w")));
    }

    /// Reports for an agent in pane 0 of `a`, each at its second: what each started and finished.
    fn reported(reports: &[(Report, Detail)]) -> Vec<Reported> {
        let mut agents = Agents::default();
        reports
            .iter()
            .enumerate()
            .map(|(second, (report, detail))| {
                agents.report_with(&task("a"), PaneId(0), *report, detail.clone(), at(second as u64))
            })
            .collect()
    }

    fn runs(line: &str) -> Detail {
        Detail { command: Some(line.into()), cwd: Some("/w".into()), ..Detail::default() }
    }

    fn ends(line: &str, exit: Option<i32>) -> Detail {
        Detail { ended: Some(line.into()), exit, ..Detail::default() }
    }

    fn finished(reported: &[Reported]) -> Vec<(String, Option<i32>, u64)> {
        reported.iter().flat_map(|r| &r.finished).map(|f| (f.line.clone(), f.exit, f.duration.as_secs())).collect()
    }

    #[test]
    fn an_agent_s_command_ends_once_with_its_own_time_and_exit() {
        let said = reported(&[(Report::Working, runs("cargo test")), (Report::Working, ends("cargo test", Some(0)))]);
        assert_eq!(said[0].started, Some(Some("/w".into())), "started, where");
        assert_eq!(finished(&said), [("cargo test".to_string(), Some(0), 1)]);
        let told = Detail { duration_ms: Some(4_200), ..ends("cargo test", Some(0)) };
        let said = reported(&[(Report::Working, runs("cargo test")), (Report::Working, told)]);
        assert_eq!(said[1].finished[0].duration, Duration::from_millis(4_200), "its own word for how long");
    }

    #[test]
    fn commands_run_at_once_end_each_as_its_own() {
        // As Claude Code runs them: two started, the second ending first.
        let said = reported(&[
            (Report::Working, runs("ls /w")),
            (Report::Working, runs("ls /nope")),
            (Report::Working, ends("ls /nope", Some(1))),
            (Report::Working, ends("ls /w", Some(0))),
        ]);
        assert_eq!(finished(&said), [("ls /nope".to_string(), Some(1), 1), ("ls /w".to_string(), Some(0), 3)]);
    }

    #[test]
    fn a_command_waiting_on_your_permission_has_not_run_until_you_answer() {
        let mut agents = Agents::default();
        let (a, pane) = (task("a"), PaneId(0));
        agents.report_with(&a, pane, Report::Working, runs("rm -r target"), at(20));
        let asks = Detail { message: Some("needs your permission".into()), ..Detail::default() };
        let waiting = agents.report_with(&a, pane, Report::NeedsYou, asks, at(21));
        assert!(waiting.finished.is_empty(), "waiting on you is not its end");
        let answered = agents.answered(&a, pane, at(25));
        assert!(answered.started.is_some(), "it starts when you answer");
        let ended = agents.report_with(&a, pane, Report::Working, ends("rm -r target", None), at(30));
        assert_eq!(finished(&[ended]), [("rm -r target".to_string(), None, 5)], "its time from the answer");
    }

    #[test]
    fn what_never_said_it_ended_ends_with_the_turn_and_an_unnamed_end_ends_the_latest() {
        let said = reported(&[
            (Report::Working, runs("cargo build")),
            (Report::Working, runs("cargo test")),
            // An end that names no command (an older hook): the latest one.
            (Report::Working, Detail { exit: Some(0), ..Detail::default() }),
            (Report::Done, Detail::default()),
        ]);
        assert_eq!(finished(&said), [("cargo test".to_string(), Some(0), 1), ("cargo build".to_string(), None, 3)]);
        // A tool that is not a command (an edit) ending ends nothing.
        let said = reported(&[(Report::Working, runs("cargo test")), (Report::Working, Detail::default())]);
        assert!(finished(&said).is_empty());
        assert_eq!(said[0].started.is_some(), said[0].changed);
    }

    #[test]
    fn a_hook_s_payload_says_its_session_its_words_and_its_command() {
        let read = |text: &str| from_payload(&Json::parse(text).unwrap());
        let claude = read(
            r#"{"session_id":"5f1c","hook_event_name":"Notification","message":"Claude needs your permission to use Bash"}"#,
        );
        assert_eq!(claude.session.as_deref(), Some("5f1c"));
        assert_eq!(claude.message.as_deref(), Some("Claude needs your permission to use Bash"));
        let tool = read(
            r#"{"session_id":"5f1c","tool_name":"Bash","tool_input":{"command":"cargo test","description":"run"}}"#,
        );
        assert_eq!(tool.command.as_deref(), Some("cargo test"));
        let codex =
            read(r#"{"session_id":"019a","tool_name":"shell","tool_input":{"command":["bash","-lc","cargo build"]}}"#);
        assert_eq!(codex.command.as_deref(), Some("cargo build"), "a shell's own -lc");
        let argv = read(r#"{"tool_input":{"command":["git","status","--short"]}}"#);
        assert_eq!(argv.command.as_deref(), Some("git status --short"));
        let exec = read(r#"{"tool_input":{"cmd":"ls -la"}}"#);
        assert_eq!(exec.command.as_deref(), Some("ls -la"));
        let edit = read(r#"{"tool_name":"Edit","tool_input":{"file_path":"/a.rs"}}"#);
        assert_eq!(edit.command, None, "not a shell");
        assert_eq!(read("{}"), Detail::default());
    }

    #[test]
    fn an_agent_starts_on_its_task_s_file_asked_to_write_its_implementation() {
        let asked = start_prompt(true);
        assert_eq!(
            Harness::Claude.start(&asked),
            "claude \"Your task is in $(atl task path). When you stop, rewrite its ## Implementation section: \
             what the work does now, ending with a Read in this order list of files.\""
        );
        assert_eq!(Harness::Pi.start(&start_prompt(false)), "pi \"$(atl task path)\"", "as atelier-space draws it");
        assert_eq!(Harness::Codex.start(&start_prompt(false)), "codex \"$(atl task path)\"");
        // One double-quoted word the shell takes as typed: only the path is substituted.
        let inside = &asked[1..asked.len() - 1];
        assert!(asked.starts_with('"') && asked.ends_with('"'));
        assert!(!inside.contains(['"', '`', '\\', '!']), "{inside}");
        assert_eq!(inside.matches('$').count(), 1, "{inside}");
    }

    #[test]
    fn each_agent_is_named_found_and_resumed_its_own_way() {
        for harness in Harness::ALL {
            assert_eq!(Harness::parse(harness.name()), Some(harness));
        }
        assert_eq!(Harness::parse("aider"), None);
        assert_eq!(Harness::Claude.title(), "Claude Code");
        assert_eq!(Harness::Pi.title(), "pi");
        assert_eq!(Harness::Codex.title(), "Codex");
        let home = Path::new("/Users/me");
        assert_eq!(Harness::Claude.default_folder(home), Path::new("/Users/me/.claude"));
        assert_eq!(Harness::Pi.default_folder(home), Path::new("/Users/me/.pi/agent"));
        assert_eq!(Harness::Codex.default_folder(home), Path::new("/Users/me/.codex"));
        assert_eq!(Harness::Claude.resume("a b"), "claude --resume 'a b'");
        assert_eq!(Harness::Pi.resume("s1"), "pi --session s1");
        assert_eq!(Harness::Codex.resume("s1"), "codex resume s1");
        assert_eq!(Harness::Claude.profile_var(), "CLAUDE_CONFIG_DIR");
        assert_eq!(Harness::Pi.profile_var(), "PI_CODING_AGENT_DIR");
        assert_eq!(Harness::Codex.profile_var(), "CODEX_HOME");
    }

    #[test]
    fn an_agent_keeps_who_it_is_says_why_it_waits_and_what_it_runs() {
        let mut agents = Agents::default();
        let (t, pane) = (task("fix-auth"), PaneId(0));
        let who = Detail {
            harness: Some("claude".into()),
            session: Some("5f1c".into()),
            profile: Some("/Users/me/.claude-personal".into()),
            ..Detail::default()
        };
        assert!(agents.report_with(&t, pane, Report::Working, who, at(1)).changed);
        let runs = Detail { command: Some("cargo test".into()), ..Detail::default() };
        assert!(agents.report_with(&t, pane, Report::Working, runs, at(2)).changed, "a command starting is a change");
        let agent = agents.of_pane(&t, pane).unwrap();
        assert_eq!((agent.harness.as_deref(), agent.session.as_deref()), (Some("claude"), Some("5f1c")), "kept");
        assert_eq!(agent.since, at(1), "still working since it began");
        assert_eq!(agent.words(), "thinking");
        let running = Running { line: Some("cargo test".into()), started: at(2), quiet_since: None };
        assert_eq!(agents.running(&t), Some(running.clone()), "its command is its task's");
        assert_eq!(agents.agent_running(&t, pane), Some(running));

        let asks = Detail { message: Some("Claude needs your permission to use Bash".into()), ..Detail::default() };
        agents.report_with(&t, pane, Report::NeedsYou, asks, at(3));
        assert_eq!(agents.of_pane(&t, pane).unwrap().words(), "needs permission");
        assert_eq!(agents.of_task(&t).words().as_deref(), Some("needs permission"));
        assert_eq!(agents.agent_running(&t, pane), None, "its command is over");
        let waits = Detail { message: Some("Claude is waiting for your input".into()), ..Detail::default() };
        agents.report_with(&t, pane, Report::NeedsYou, waits, at(4));
        assert_eq!(agents.of_pane(&t, pane).unwrap().words(), "needs you");
        agents.report_with(
            &t,
            PaneId(1),
            Report::NeedsYou,
            Detail { message: Some("needs your permission".into()), ..Detail::default() },
            at(5),
        );
        assert_eq!(agents.of_task(&t).words().as_deref(), Some("2 agents, 2 need you"));
        agents.report(&t, pane, Report::Done, at(6));
        assert_eq!(agents.of_task(&t).words().as_deref(), Some("2 agents, 1 needs permission"));
        assert_eq!(agents.of_pane(&t, pane).unwrap().message, None, "said for that wait only");
    }

    #[test]
    fn the_words_atl_status_takes() {
        assert_eq!(Report::parse("working"), Some(Report::Working));
        assert_eq!(Report::parse("waiting"), Some(Report::NeedsYou));
        assert_eq!(Report::parse("done"), Some(Report::Done));
        assert_eq!(Report::parse("thinking"), None);
        for report in [Report::Working, Report::NeedsYou, Report::Done] {
            assert_eq!(Report::parse(report.as_str()), Some(report));
        }
    }

    #[test]
    fn an_agent_keeps_since_when_it_has_said_the_same() {
        let mut agents = Agents::default();
        assert!(agents.report(&task("a"), PaneId(0), Report::Working, at(10)));
        assert!(!agents.report(&task("a"), PaneId(0), Report::Working, at(20)), "nothing changed");
        let agent = agents.of_pane(&task("a"), PaneId(0)).unwrap();
        assert_eq!((agent.report, agent.since), (Report::Working, at(10)));
        assert!(agents.report(&task("a"), PaneId(0), Report::Done, at(30)));
        assert_eq!(agents.of_pane(&task("a"), PaneId(0)).unwrap().since, at(30));
        assert!(agents.forget(&task("a"), PaneId(0)));
        assert!(!agents.forget(&task("a"), PaneId(0)));
        assert_eq!(agents.of_pane(&task("a"), PaneId(0)), None);
    }

    #[test]
    fn a_task_is_lime_while_any_agent_works_else_blue_while_any_waits() {
        let mut agents = Agents::default();
        let drag = task("drag-cards");
        assert_eq!(agents.of_task(&drag).lit(), None);
        assert_eq!(agents.of_task(&drag).words(), None);
        agents.report(&drag, PaneId(0), Report::Working, at(10));
        assert_eq!(
            (agents.of_task(&drag).lit(), agents.of_task(&drag).words().as_deref()),
            (Some(Lit::Working), Some("thinking"))
        );
        agents.report(&drag, PaneId(1), Report::NeedsYou, at(20));
        let both = agents.of_task(&drag);
        assert_eq!(both.lit(), Some(Lit::Working), "the mockup's drag-cards: one works, one needs you");
        assert_eq!(both.words().as_deref(), Some("2 agents, 1 needs you"));
        assert_eq!(both.since, Some(at(20)));
        agents.report(&drag, PaneId(0), Report::Done, at(30));
        assert_eq!(agents.of_task(&drag).lit(), Some(Lit::Waiting));
        assert_eq!(agents.of_task(&drag).words().as_deref(), Some("2 agents, 1 needs you"));
        agents.forget(&drag, PaneId(1));
        assert_eq!(agents.of_task(&drag).words().as_deref(), Some("done"));
        agents.report(&drag, PaneId(1), Report::Done, at(40));
        assert_eq!(agents.of_task(&drag).words().as_deref(), Some("2 agents, 2 done"));
        agents.report(&task("other"), PaneId(0), Report::Working, at(50));
        assert_eq!(agents.of_task(&drag).working, 0, "another task's agents are its own");
    }

    #[test]
    fn a_board_shows_a_dot_per_agent_and_the_app_counts_them() {
        let mut agents = Agents::default();
        agents.report(&task("a"), PaneId(0), Report::Done, at(1));
        agents.report(&task("a"), PaneId(1), Report::Working, at(2));
        agents.report(&task("b"), PaneId(0), Report::NeedsYou, at(3));
        agents.report(&task("c"), PaneId(0), Report::Working, at(4));
        let board_of = |id: &TaskId| if id.as_str() == "c" { Some("other") } else { Some("main") };
        let dots = agents.dots_by(board_of);
        assert_eq!(dots["main"], [Lit::Working, Lit::Waiting], "working first; a turn over has no dot");
        assert_eq!(dots["other"], [Lit::Working]);
        assert_eq!(agents.dots_by(|_| None::<&str>).len(), 0, "a task on no board shows nowhere");
        assert_eq!(agents.counts(), (2, 1), "2 working, 1 waiting on you: the one asking");
    }

    #[test]
    fn a_running_command_says_how_long_it_runs_or_how_long_it_has_been_quiet() {
        let running = |line: Option<&str>, started: u64, quiet: Option<u64>| Running {
            line: line.map(String::from),
            started: at(started),
            quiet_since: quiet.map(at),
        };
        assert_eq!(running(Some("cargo test"), 0, None).label(at(240)), "cargo test \u{b7} 4m");
        assert_eq!(running(Some("cargo test"), 0, None).label(at(12)), "cargo test \u{b7} 12s");
        assert_eq!(running(Some("cargo test"), 0, Some(100)).label(at(170)), "cargo test \u{b7} quiet 1m");
        assert_eq!(running(None, 0, None).label(at(3)), "a command \u{b7} 3s", "its line unsaid");
        let long = "cargo test --workspace --locked --all-targets --release";
        assert_eq!(running(Some(long), 0, None).label(at(1)), "cargo test --workspace --locked \u{2026} \u{b7} 1s");
    }

    #[test]
    fn a_command_is_quiet_after_a_minute_without_output() {
        assert_eq!(quiet_since(at(100), at(159)), None);
        assert_eq!(quiet_since(at(100), at(160)), Some(at(100)), "since its last output");
    }

    #[test]
    fn a_label_is_drawn_again_when_it_would_read_differently() {
        let wait = |started, last_output, now| until_label_changes(at(started), at(last_output), at(now)).as_secs();
        assert_eq!(wait(0, 0, 5), 1, "seconds tick each second");
        assert_eq!(wait(0, 200, 230), 10, "minutes each minute: 4m at 240");
        assert_eq!(wait(0, 175, 200), 35, "unless it goes quiet first, at 235");
        assert_eq!(wait(0, 100, 170), 50, "quiet: its own count ticks, 2m at 220");
    }

    #[test]
    fn a_task_s_running_command_is_its_panes_latest() {
        let mut agents = Agents::default();
        let run = |started| Running { line: Some(format!("run {started}")), started: at(started), quiet_since: None };
        assert!(agents.set_running(&task("a"), PaneId(0), Some(run(10))));
        assert!(!agents.set_running(&task("a"), PaneId(0), Some(run(10))), "nothing changed");
        agents.set_running(&task("a"), PaneId(1), Some(run(20)));
        assert_eq!(agents.running(&task("a")), Some(run(20)));
        agents.set_running(&task("a"), PaneId(1), None);
        assert_eq!(agents.running(&task("a")), Some(run(10)));
        agents.forget(&task("a"), PaneId(0));
        assert_eq!(agents.running(&task("a")), None, "a pane that goes takes its command");
    }

    #[test]
    fn an_agent_s_own_program_is_not_its_task_s_running_command() {
        let mut agents = Agents::default();
        let run = |line: &str, started| Running { line: Some(line.into()), started: at(started), quiet_since: None };
        agents.set_running(&task("a"), PaneId(0), Some(run("pi --session s1", 20)));
        agents.report(&task("a"), PaneId(0), Report::Done, at(21));
        assert_eq!(agents.running(&task("a")), None, "pi is the agent, not a command it runs");
        agents.set_running(&task("a"), PaneId(1), Some(run("cargo test", 10)));
        assert_eq!(agents.running(&task("a")), Some(run("cargo test", 10)), "another pane's command is");
    }

    #[test]
    fn answering_a_permission_prompt_is_working_again_on_what_it_asked() {
        let mut agents = Agents::default();
        let (a, pane) = (task("a"), PaneId(0));
        let said = |command: Option<&str>, message: Option<&str>| Detail {
            command: command.map(String::from),
            message: message.map(String::from),
            ..Detail::default()
        };
        agents.report_with(&a, pane, Report::Working, said(Some("cargo test"), None), at(10));
        agents.report_with(&a, pane, Report::NeedsYou, said(None, Some("needs your permission")), at(11));
        assert_eq!(agents.of_pane(&a, pane).unwrap().words(), "needs permission");
        assert!(agents.answered(&a, pane, at(15)).changed);
        let agent = agents.of_pane(&a, pane).unwrap();
        assert_eq!(agent.report, Report::Working);
        assert_eq!(agent.command, Some(("cargo test".to_string(), at(15))), "running from the answer");
        assert!(!agents.answered(&a, pane, at(16)).changed, "once");
        // Enter anywhere else answers nothing: a question, a turn done, an agent working.
        agents.report_with(&a, pane, Report::NeedsYou, said(None, Some("Claude has a question")), at(20));
        assert!(!agents.answered(&a, pane, at(21)).changed);
        agents.report(&a, pane, Report::Done, at(30));
        assert!(!agents.answered(&a, pane, at(31)).changed);
        assert!(!agents.answered(&task("none"), pane, at(31)).changed);
        // Asked for an edit, not a command: working, with nothing running.
        agents.report_with(&a, pane, Report::NeedsYou, said(None, Some("needs your permission")), at(40));
        assert!(agents.answered(&a, pane, at(41)).changed);
        assert_eq!(agents.of_pane(&a, pane).unwrap().command, None);
    }

    #[test]
    fn a_turn_over_is_never_blue_and_is_seen_once_you_look() {
        // David, 5 December 2026: blue is an agent stuck on you; a turn over is said by its banner
        // and its card's words, its dot unlit. Seen still counts, for the banner.
        let mut agents = Agents::default();
        let (a, pane) = (task("a"), PaneId(0));
        agents.report(&a, pane, Report::Done, at(1));
        agents.report(&task("elsewhere"), PaneId(0), Report::Done, at(2));
        let over = agents.of_pane(&a, pane).unwrap();
        assert_eq!((over.lit(), over.words(), over.seen), (None, "done", false), "unlit, said, not seen yet");
        assert_eq!((agents.counts(), agents.unseen()), ((0, 0), 2), "nothing waits on you; two unseen");
        assert_eq!(agents.of_task(&a).words().as_deref(), Some("done"), "its card says it");
        assert!(agents.dots_by(|_| Some(())).is_empty(), "no dot in the sidebar");
        assert_eq!(agents.next_waiting(None), None);
        assert!(!agents.look(&a, &[PaneId(1)]), "another pane: nothing seen");
        assert!(agents.look(&a, &[PaneId(1), pane]));
        assert!(agents.of_pane(&a, pane).unwrap().seen);
        assert_eq!(agents.unseen(), 1);
        assert_eq!(agents.of_task(&a).words(), None, "seen: its card goes quiet");
        assert!(!agents.look(&a, &[pane]), "seen once");
        agents.report(&a, pane, Report::Working, at(4));
        assert_eq!(agents.of_pane(&a, pane).unwrap().lit(), Some(Lit::Working));
        agents.report(&a, pane, Report::Done, at(5));
        assert!(!agents.of_pane(&a, pane).unwrap().seen, "a new turn over: unseen");
    }

    #[test]
    fn what_asks_you_stays_blue_until_answered_seen_or_not() {
        let mut agents = Agents::default();
        let a = task("a");
        agents.report(&a, PaneId(0), Report::NeedsYou, at(1));
        assert!(!agents.look(&a, &[PaneId(0)]));
        assert_eq!(agents.of_pane(&a, PaneId(0)).unwrap().lit(), Some(Lit::Waiting));
        assert_eq!(agents.counts(), (0, 1));
    }

    #[test]
    fn the_next_waiting_is_the_longest_waiting_and_goes_round() {
        let mut agents = Agents::default();
        assert_eq!(agents.next_waiting(None), None);
        agents.report(&task("recent"), PaneId(3), Report::NeedsYou, at(300));
        agents.report(&task("oldest"), PaneId(1), Report::NeedsYou, at(100));
        agents.report(&task("oldest"), PaneId(2), Report::NeedsYou, at(50));
        agents.report(&task("middle"), PaneId(0), Report::NeedsYou, at(200));
        agents.report(&task("busy"), PaneId(0), Report::Working, at(10));
        // A turn over is not waiting on you: ⇧⌘U goes to what asks.
        agents.report(&task("finished"), PaneId(0), Report::Done, at(1));
        let next = |current: Option<&str>| agents.next_waiting(current.map(task).as_ref());
        assert_eq!(next(None), Some((task("oldest"), PaneId(2))), "its pane that waited longest");
        assert_eq!(next(Some("oldest")), Some((task("middle"), PaneId(0))));
        assert_eq!(next(Some("middle")), Some((task("recent"), PaneId(3))));
        assert_eq!(next(Some("recent")), Some((task("oldest"), PaneId(2))), "round to the first");
        assert_eq!(next(Some("busy")), Some((task("oldest"), PaneId(2))), "from a task not waiting: the first");
    }
}
