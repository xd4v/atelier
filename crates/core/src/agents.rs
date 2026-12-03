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

    /// Whether it waits on you (blue): stuck, or its turn over.
    pub fn waits(self) -> bool {
        self != Report::Working
    }

    /// The dot it lights.
    pub fn lit(self) -> Lit {
        if self.waits() { Lit::Waiting } else { Lit::Working }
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
}

/// What an agent's hook payload (the JSON Claude Code and Codex send on stdin) says: its
/// session, its message (`Notification`), and the command a shell tool runs (`PreToolUse`).
pub fn from_payload(payload: &Json) -> Detail {
    let said = |key: &str| payload.get(key).and_then(Json::as_str).map(String::from);
    let input = payload.get("tool_input");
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
    Detail { harness: None, session: said("session_id"), profile: None, message, command }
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
    /// The task's dot: lime while any agent works, else blue while any waits; unlit with none.
    pub fn lit(&self) -> Option<Lit> {
        match () {
            _ if self.working > 0 => Some(Lit::Working),
            _ if self.needs_you + self.done > 0 => Some(Lit::Waiting),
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
        self.report_with(task, pane, report, Detail::default(), at)
    }

    /// An agent's report with what its hook said: who it is (kept until said otherwise), why it
    /// waits, what it runs. Whether anything shown changed.
    pub fn report_with(&mut self, task: &TaskId, pane: PaneId, report: Report, detail: Detail, at: SystemTime) -> bool {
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
        });
        // What it ran when it stopped to ask: what an answer lets it run (said again, it is kept).
        let ran = agent.command.as_ref().map(|(line, _)| line.clone());
        agent.asked = (report == Report::NeedsYou).then(|| ran.or(agent.asked.take())).flatten();
        if agent.report != report {
            (agent.report, agent.since) = (report, at);
        }
        agent.harness = detail.harness.or(agent.harness);
        agent.session = detail.session.or(agent.session);
        agent.profile = detail.profile.or(agent.profile);
        agent.message = detail.message.filter(|_| report == Report::NeedsYou);
        agent.command = match (detail.command, agent.command) {
            // The same command still running keeps its start.
            (Some(line), Some((same, started))) if line == same => Some((same, started)),
            (Some(line), _) if report == Report::Working => Some((line, at)),
            _ => None,
        };
        let changed = before != Some(&agent);
        self.panes.insert(key, agent);
        changed
    }

    /// You answered an agent's permission prompt (Enter in its pane): it works again, running what
    /// it asked to, from now. No agent says so until its tool ends. Whether that changed anything.
    pub fn answered(&mut self, task: &TaskId, pane: PaneId, at: SystemTime) -> bool {
        let Some(agent) = self.panes.get_mut(&(task.clone(), pane)) else { return false };
        if agent.report != Report::NeedsYou || !agent.asks_permission() {
            return false;
        }
        (agent.report, agent.since, agent.message) = (Report::Working, at, None);
        agent.command = agent.asked.take().map(|line| (line, at));
        true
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

    /// The task's command running now: of its panes', the one started last.
    pub fn running(&self, task: &TaskId) -> Option<Running> {
        let range = (task.clone(), PaneId(0))..=(task.clone(), PaneId(u64::MAX));
        let shells = self.running.range(range).map(|(_, running)| running.clone());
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
    fn task_range<'a>(&'a self, task: &TaskId) -> impl Iterator<Item = (PaneId, &'a Agent)> + 'a {
        let range = (task.clone(), PaneId(0))..=(task.clone(), PaneId(u64::MAX));
        self.panes.range(range).map(|((_, pane), agent)| (*pane, agent))
    }

    pub fn of_task(&self, task: &TaskId) -> TaskAgents {
        let mut counted = TaskAgents::default();
        for (_, agent) in self.task_range(task) {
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
            if let Some(key) = group(task) {
                dots.entry(key).or_default().push(agent.report.lit());
            }
        }
        for lits in dots.values_mut() {
            lits.sort();
        }
        dots
    }

    /// App-wide: agents working, and agents waiting on you.
    pub fn counts(&self) -> (usize, usize) {
        let waiting = self.panes.values().filter(|agent| agent.report.waits()).count();
        (self.panes.len() - waiting, waiting)
    }

    /// The task to go to next for what waits on you (⇧⌘U), and its pane that has waited longest:
    /// tasks by how long their longest-waiting agent has waited, longest first; from `current`,
    /// the one after it, round to the first.
    pub fn next_waiting(&self, current: Option<&TaskId>) -> Option<(TaskId, PaneId)> {
        // Each task once, by its longest-waiting agent: (since, task, pane).
        let mut longest: BTreeMap<&TaskId, (SystemTime, PaneId)> = BTreeMap::new();
        for ((task, pane), agent) in &self.panes {
            if agent.report.waits() {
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
        };
        assert_eq!(agent.words(), "needs permission");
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
        assert!(agents.report_with(&t, pane, Report::Working, who, at(1)));
        let runs = Detail { command: Some("cargo test".into()), ..Detail::default() };
        assert!(agents.report_with(&t, pane, Report::Working, runs, at(2)), "a command starting is a change");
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
        assert_eq!(dots["main"], [Lit::Working, Lit::Waiting, Lit::Waiting], "working first");
        assert_eq!(dots["other"], [Lit::Working]);
        assert_eq!(agents.dots_by(|_| None::<&str>).len(), 0, "a task on no board shows nowhere");
        assert_eq!(Report::Done.lit(), Lit::Waiting);
        assert_eq!(Report::Working.lit(), Lit::Working);
        assert_eq!(agents.counts(), (2, 2), "2 working, 2 waiting on you");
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
        assert!(agents.answered(&a, pane, at(15)));
        let agent = agents.of_pane(&a, pane).unwrap();
        assert_eq!(agent.report, Report::Working);
        assert_eq!(agent.command, Some(("cargo test".to_string(), at(15))), "running from the answer");
        assert!(!agents.answered(&a, pane, at(16)), "once");
        // Enter anywhere else answers nothing: a question, a turn done, an agent working.
        agents.report_with(&a, pane, Report::NeedsYou, said(None, Some("Claude has a question")), at(20));
        assert!(!agents.answered(&a, pane, at(21)));
        agents.report(&a, pane, Report::Done, at(30));
        assert!(!agents.answered(&a, pane, at(31)));
        assert!(!agents.answered(&task("none"), pane, at(31)));
        // Asked for an edit, not a command: working, with nothing running.
        agents.report_with(&a, pane, Report::NeedsYou, said(None, Some("needs your permission")), at(40));
        assert!(agents.answered(&a, pane, at(41)));
        assert_eq!(agents.of_pane(&a, pane).unwrap().command, None);
    }

    #[test]
    fn the_next_waiting_is_the_longest_waiting_and_goes_round() {
        let mut agents = Agents::default();
        assert_eq!(agents.next_waiting(None), None);
        agents.report(&task("recent"), PaneId(3), Report::Done, at(300));
        agents.report(&task("oldest"), PaneId(1), Report::NeedsYou, at(100));
        agents.report(&task("oldest"), PaneId(2), Report::Done, at(50));
        agents.report(&task("middle"), PaneId(0), Report::Done, at(200));
        agents.report(&task("busy"), PaneId(0), Report::Working, at(10));
        let next = |current: Option<&str>| agents.next_waiting(current.map(task).as_ref());
        assert_eq!(next(None), Some((task("oldest"), PaneId(2))), "its pane that waited longest");
        assert_eq!(next(Some("oldest")), Some((task("middle"), PaneId(0))));
        assert_eq!(next(Some("middle")), Some((task("recent"), PaneId(3))));
        assert_eq!(next(Some("recent")), Some((task("oldest"), PaneId(2))), "round to the first");
        assert_eq!(next(Some("busy")), Some((task("oldest"), PaneId(2))), "from a task not waiting: the first");
    }
}
