//! Agents as they report themselves (decisions.md §7): one state per pane, rolled up to its task,
//! its board and the app. A state never moves a card; it only lights dots.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use crate::date;
use crate::space::PaneId;
use crate::task::TaskId;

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

/// A lit dot: an agent working (lime), or one waiting on you (blue).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lit {
    Working,
    Waiting,
}

/// One agent: what it said, and since when it has been saying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Agent {
    pub report: Report,
    pub since: SystemTime,
}

/// A task's agents, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaskAgents {
    pub working: usize,
    pub needs_you: usize,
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
            let report = match () {
                _ if self.working == 1 => Report::Working,
                _ if self.needs_you == 1 => Report::NeedsYou,
                _ => Report::Done,
            };
            return Some(report.words().to_string());
        }
        // Several: what most needs you, said first.
        let detail = match () {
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
        match self.panes.get_mut(&(task.clone(), pane)) {
            Some(agent) if agent.report == report => false,
            Some(agent) => {
                *agent = Agent { report, since: at };
                true
            }
            None => {
                self.panes.insert((task.clone(), pane), Agent { report, since: at });
                true
            }
        }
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
    pub fn running(&self, task: &TaskId) -> Option<&Running> {
        let range = (task.clone(), PaneId(0))..=(task.clone(), PaneId(u64::MAX));
        self.running.range(range).map(|(_, running)| running).max_by_key(|running| running.started)
    }

    pub fn of_pane(&self, task: &TaskId, pane: PaneId) -> Option<Agent> {
        self.panes.get(&(task.clone(), pane)).copied()
    }

    /// A task's agents: a range of the map, never a walk of all of it.
    fn task_range<'a>(&'a self, task: &TaskId) -> impl Iterator<Item = (PaneId, Agent)> + 'a {
        let range = (task.clone(), PaneId(0))..=(task.clone(), PaneId(u64::MAX));
        self.panes.range(range).map(|((_, pane), agent)| (*pane, *agent))
    }

    pub fn of_task(&self, task: &TaskId) -> TaskAgents {
        let mut counted = TaskAgents::default();
        for (_, agent) in self.task_range(task) {
            match agent.report {
                Report::Working => counted.working += 1,
                Report::NeedsYou => counted.needs_you += 1,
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
        assert_eq!(agents.of_pane(&task("a"), PaneId(0)), Some(Agent { report: Report::Working, since: at(10) }));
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
        assert_eq!(agents.running(&task("a")), Some(&run(20)));
        agents.set_running(&task("a"), PaneId(1), None);
        assert_eq!(agents.running(&task("a")), Some(&run(10)));
        agents.forget(&task("a"), PaneId(0));
        assert_eq!(agents.running(&task("a")), None, "a pane that goes takes its command");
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
