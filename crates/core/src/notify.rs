//! Away from the window (decisions.md §7, `mockups/atelier-notifications.html`,
//! `docs/plans/notifications.md`): which macOS banners say what waits on you, and when each is
//! posted, replaced or withdrawn. Pure: the app posts what this decides.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant, SystemTime};

use crate::agents::{Agents, Harness, Report};
use crate::board_view;
use crate::space::PaneId;
use crate::task::TaskId;
use crate::vault::Vault;

/// A task's banner changes within this long merge into one: posted once it has passed.
pub const MERGE: Duration = Duration::from_secs(10);

/// What a banner is about, most urgent first: one task shows its most urgent only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A sign-off you started stopped on a hook.
    Stopped,
    /// An agent asks to run something.
    Permission,
    /// An agent asks you something.
    Question,
    /// An agent finished the task and put it in review.
    SignOff,
    /// An agent's turn is over elsewhere: yours to look (David, 4 December 2026).
    Finished,
}

/// A banner's one button, the one that opens the right place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    OpenTask,
    Answer,
    Review,
}

impl Action {
    /// Its id, which a click on it says back.
    pub fn id(self) -> &'static str {
        match self {
            Action::OpenTask => "open-task",
            Action::Answer => "answer",
            Action::Review => "review",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::OpenTask => "Open task",
            Action::Answer => "Answer",
            Action::Review => "Review",
        }
    }
}

/// One task's banner: what it says, and since when that has been so (a new one is told again).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub task: TaskId,
    pub kind: Kind,
    pub since: SystemTime,
    /// The pane that waits, for its button to land on.
    pub pane: Option<PaneId>,
    /// What you need to do: `Claude Code needs permission`.
    pub title: String,
    /// `board · task`.
    pub place: String,
    /// The agent's own words, or what happened.
    pub body: String,
}

impl Banner {
    pub fn action(&self) -> Action {
        match self.kind {
            Kind::Stopped | Kind::Permission | Kind::Finished => Action::OpenTask,
            Kind::Question => Action::Answer,
            Kind::SignOff => Action::Review,
        }
    }
}

/// A sign-off that stopped on a hook: its task, what stopped it (`cargo test failed`), and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub task: TaskId,
    pub said: String,
    pub since: SystemTime,
}

/// What waits on you in `vault`, one banner per task, its most urgent: a sign-off stopped, an
/// agent asking permission, then a question, then a task an agent finished into review, then an
/// agent's turn over elsewhere; of these last two, only what you have not seen yet. Working, seen
/// or idle never notify. `card` says a task's code (`+184 −22`).
pub fn banners(
    vault: &Vault,
    agents: &Agents,
    stopped: &[Stopped],
    card: impl Fn(&TaskId) -> Option<String>,
) -> Vec<Banner> {
    let mut banners: BTreeMap<TaskId, Banner> = BTreeMap::new();
    // The most urgent kind; of two alike, the one waiting longest.
    let mut offer = |banner: Banner| {
        let better = |kept: &Banner| (banner.kind, banner.since) < (kept.kind, kept.since);
        if banners.get(&banner.task).is_none_or(better) {
            banners.insert(banner.task.clone(), banner);
        }
    };
    let found = |task: &TaskId| {
        let (board, summary) = vault.find(task).ok()?;
        Some((format!("{} \u{b7} {task}", board.name()), board.column_of(summary).to_string()))
    };
    for (task, pane, agent) in agents.each() {
        let Some((place, column)) = found(task) else { continue };
        let who = who(agent.harness.as_deref());
        let (kind, title, body) = match agent.report {
            Report::NeedsYou if agent.asks_permission() => {
                let asked = agent.asked.as_ref().map(|command| format!("Allow {command}?"));
                let body = asked.or_else(|| agent.message.clone()).unwrap_or_else(|| "it waits for your answer".into());
                (Kind::Permission, format!("{who} needs permission"), body)
            }
            Report::NeedsYou => {
                let body = agent.message.clone().unwrap_or_else(|| "it waits on you".into());
                (Kind::Question, format!("{who} has a question"), body)
            }
            Report::Done if !agent.seen && board_view::to_sign(&column) => {
                let finished = format!("{who} finished");
                let body = card(task).map_or(finished.clone(), |code| format!("{finished} \u{b7} {code}"));
                (Kind::SignOff, "Ready to sign off".into(), body)
            }
            Report::Done if !agent.seen => {
                let over = "its turn is over".to_string();
                let body = card(task).map_or(over.clone(), |code| format!("{over} \u{b7} {code}"));
                (Kind::Finished, format!("{who} finished"), body)
            }
            Report::Working | Report::Done => continue,
        };
        offer(Banner { task: task.clone(), kind, since: agent.since, pane: Some(pane), title, place, body });
    }
    for stopped in stopped {
        let Some((place, _)) = found(&stopped.task) else { continue };
        offer(Banner {
            task: stopped.task.clone(),
            kind: Kind::Stopped,
            since: stopped.since,
            pane: None,
            title: "Sign-off stopped".into(),
            place,
            body: format!("{} \u{b7} nothing was pushed", stopped.said),
        });
    }
    banners.into_values().collect()
}

/// A change to the banners shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Post(Banner),
    Withdraw(TaskId),
}

/// What is shown, and what you have been told: a banner is posted once for what it says, never
/// again once you have looked at its task, and a task's changes post at most once per `MERGE`.
#[derive(Debug, Default)]
pub struct Notifier {
    shown: BTreeMap<TaskId, (Banner, Instant)>,
    told: BTreeSet<(TaskId, Kind, SystemTime)>,
    /// Tasks whose change waits for `MERGE` to pass since their last post.
    held: BTreeSet<TaskId>,
}

impl Notifier {
    /// The banners `wanted` now, while you look at `looking` (its space or sign-off on screen,
    /// the window in front): what to post and withdraw.
    pub fn update(&mut self, wanted: Vec<Banner>, looking: Option<&TaskId>, now: Instant) -> Vec<Change> {
        let wanted: BTreeMap<TaskId, Banner> = wanted.into_iter().map(|banner| (banner.task.clone(), banner)).collect();
        let mut changes = Vec::new();
        // Nothing waits there any more: withdrawn, and forgotten.
        let gone: Vec<TaskId> = self.shown.keys().filter(|task| !wanted.contains_key(*task)).cloned().collect();
        for task in gone {
            self.shown.remove(&task);
            changes.push(Change::Withdraw(task));
        }
        self.held.retain(|task| wanted.contains_key(task));
        self.told.retain(|(task, _, _)| wanted.contains_key(task));
        for (task, banner) in wanted {
            let key = (task.clone(), banner.kind, banner.since);
            if looking == Some(&task) {
                // Seen where it waits: told, and taken down.
                self.told.insert(key);
                self.held.remove(&task);
                if self.shown.remove(&task).is_some() {
                    changes.push(Change::Withdraw(task));
                }
                continue;
            }
            let shown = self.shown.get(&task);
            if shown.is_some_and(|(kept, _)| *kept == banner) {
                continue;
            }
            // Told before and taken down since (you looked): not again.
            if shown.is_none() && self.told.contains(&key) {
                continue;
            }
            match shown {
                Some((_, posted)) if now < *posted + MERGE => {
                    self.held.insert(task);
                }
                _ => {
                    self.told.insert(key);
                    self.held.remove(&task);
                    self.shown.insert(task, (banner.clone(), now));
                    changes.push(Change::Post(banner));
                }
            }
        }
        changes
    }

    /// Every banner shown, as last posted.
    pub fn shown(&self) -> impl Iterator<Item = &Banner> {
        self.shown.values().map(|(banner, _)| banner)
    }

    /// The banner shown for `task`, as last posted.
    pub fn banner(&self, task: &TaskId) -> Option<&Banner> {
        self.shown.get(task).map(|(banner, _)| banner)
    }

    /// When a held change is due: `update` again then.
    pub fn due(&self) -> Option<Instant> {
        self.held.iter().filter_map(|task| self.shown.get(task)).map(|(_, posted)| *posted + MERGE).min()
    }
}

/// Who an agent is on a banner: its harness's name.
fn who(harness: Option<&str>) -> &'static str {
    harness.and_then(Harness::parse).map_or("An agent", Harness::title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Detail;

    fn id(id: &str) -> TaskId {
        TaskId::parse(id).unwrap()
    }

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn vault() -> Vault {
        Vault::from_raw([
            ("boards/monom-core/board.yml", "columns: [todo, in-progress, review, done]\n"),
            ("boards/monom-core/drag-cards.md", "---\nstatus: in-progress\n---\n# Drag tasks\n"),
            ("boards/monom-core/task-store.md", "---\nstatus: in-progress\n---\n# Task store\n"),
            ("boards/monom-core/pane-layout.md", "---\nstatus: review\n---\n# Pane layout\n"),
            ("boards/monom-core/shortcuts.md", "---\nstatus: in-progress\n---\n# Shortcuts\n"),
            ("boards/monom-core/exit-codes.md", "---\nstatus: review\n---\n# Exit codes\n"),
        ])
    }

    fn detail(harness: &str, message: Option<&str>) -> Detail {
        Detail { harness: Some(harness.into()), message: message.map(String::from), ..Detail::default() }
    }

    fn agents() -> Agents {
        let mut agents = Agents::default();
        let report = |agents: &mut Agents, task: &str, report, detail, when| {
            agents.report_with(&id(task), PaneId(1), report, detail, at(when));
        };
        // Asked to run a command: what it ran when it stopped to ask.
        let running = Detail { command: Some("cargo test board::drag".into()), ..detail("claude", None) };
        report(&mut agents, "drag-cards", Report::Working, running, 1);
        let asks = detail("claude", Some("Claude needs your permission to use Bash"));
        report(&mut agents, "drag-cards", Report::NeedsYou, asks, 2);
        report(&mut agents, "task-store", Report::NeedsYou, detail("pi", Some("SQLite, or keep JSON files?")), 3);
        report(&mut agents, "pane-layout", Report::Done, detail("claude", None), 4);
        // Done, but not in review: its turn is over, nothing to sign.
        report(&mut agents, "shortcuts", Report::Done, detail("codex", None), 5);
        // Finished into review, and already seen.
        report(&mut agents, "exit-codes", Report::Done, detail("claude", None), 6);
        agents.look(&id("exit-codes"), &[PaneId(1)]);
        agents
    }

    fn said(banner: &Banner) -> (&str, &str, &str, &str) {
        (banner.task.as_str(), banner.title.as_str(), banner.place.as_str(), banner.body.as_str())
    }

    #[test]
    fn only_what_waits_on_you_has_a_banner_each_in_its_own_words() {
        let card = |task: &TaskId| (task.as_str() == "pane-layout").then(|| "+184 \u{2212}22".to_string());
        let stopped = [Stopped { task: id("shortcuts"), said: "cargo test failed".into(), since: at(7) }];
        let banners = banners(&vault(), &agents(), &stopped, card);
        let shown: Vec<_> = banners.iter().map(said).collect();
        assert_eq!(
            shown,
            [
                (
                    "drag-cards",
                    "Claude Code needs permission",
                    "monom-core \u{b7} drag-cards",
                    "Allow cargo test board::drag?"
                ),
                (
                    "pane-layout",
                    "Ready to sign off",
                    "monom-core \u{b7} pane-layout",
                    "Claude Code finished \u{b7} +184 \u{2212}22"
                ),
                (
                    "shortcuts",
                    "Sign-off stopped",
                    "monom-core \u{b7} shortcuts",
                    "cargo test failed \u{b7} nothing was pushed"
                ),
                ("task-store", "pi has a question", "monom-core \u{b7} task-store", "SQLite, or keep JSON files?"),
            ],
            "a stopped sign-off before the turn over in it; finished and seen says nothing"
        );
        let actions: Vec<_> = banners.iter().map(Banner::action).collect();
        assert_eq!(actions, [Action::OpenTask, Action::Review, Action::OpenTask, Action::Answer]);
        assert_eq!((banners[0].pane, banners[0].since), (Some(PaneId(1)), at(2)), "where it waits, since when");
    }

    #[test]
    fn a_turn_over_you_have_not_seen_says_so_in_any_column() {
        // David, 4 December 2026: blue is unread in every column, so the banner follows it.
        let banners = banners(&vault(), &agents(), &[], |task| (task.as_str() == "shortcuts").then(|| "+3".into()));
        let shortcuts = banners.iter().find(|banner| banner.task.as_str() == "shortcuts").expect("its banner");
        assert_eq!(
            said(shortcuts),
            ("shortcuts", "Codex finished", "monom-core \u{b7} shortcuts", "its turn is over \u{b7} +3")
        );
        assert_eq!((shortcuts.kind, shortcuts.action()), (Kind::Finished, Action::OpenTask));
        assert!(banners.iter().all(|banner| banner.task.as_str() != "exit-codes"), "seen: nothing");
    }

    #[test]
    fn a_task_shows_its_most_urgent_only() {
        let mut agents = agents();
        // A second agent in drag-cards asks a question too: the permission is more urgent.
        agents.report_with(&id("drag-cards"), PaneId(2), Report::NeedsYou, detail("pi", Some("Which?")), at(9));
        let stopped = [Stopped { task: id("drag-cards"), said: "cargo build failed".into(), since: at(10) }];
        let banners = banners(&vault(), &agents, &stopped, |_| None);
        let drag: Vec<_> = banners.iter().filter(|banner| banner.task.as_str() == "drag-cards").collect();
        assert_eq!(drag.len(), 1);
        assert_eq!(drag[0].kind, Kind::Stopped);
    }

    fn banner(task: &str, kind: Kind, since: u64, body: &str) -> Banner {
        Banner {
            task: id(task),
            kind,
            since: at(since),
            pane: None,
            title: "t".into(),
            place: "p".into(),
            body: body.into(),
        }
    }

    #[test]
    fn a_banner_is_told_once_merged_within_ten_seconds_and_never_again_once_looked_at() {
        let start = Instant::now();
        let after = |seconds: u64| start + Duration::from_secs(seconds);
        let mut notifier = Notifier::default();
        let asks = banner("drag-cards", Kind::Permission, 1, "Allow cargo test?");
        assert_eq!(notifier.update(vec![asks.clone()], None, after(0)), [Change::Post(asks.clone())]);
        assert_eq!(notifier.update(vec![asks.clone()], None, after(1)), [], "the same, not again");
        assert_eq!(notifier.banner(&id("drag-cards")), Some(&asks), "what a click on it is about");
        assert_eq!(notifier.shown().collect::<Vec<_>>(), [&asks]);
        // Its words change 3 s later: held until 10 s after the last post, then the latest posted.
        let again = banner("drag-cards", Kind::Permission, 1, "Allow cargo test --all?");
        assert_eq!(notifier.update(vec![again.clone()], None, after(3)), []);
        assert_eq!(notifier.due(), Some(after(10)));
        assert_eq!(notifier.update(vec![again.clone()], None, after(10)), [Change::Post(again.clone())]);
        assert_eq!(notifier.due(), None);
        // You look at its task: withdrawn, and not told again after you look away.
        assert_eq!(
            notifier.update(vec![again.clone()], Some(&id("drag-cards")), after(30)),
            [Change::Withdraw(id("drag-cards"))]
        );
        assert_eq!(notifier.update(vec![again.clone()], None, after(40)), []);
        // It asks something new (a new since): told again.
        let next = banner("drag-cards", Kind::Question, 50, "Which?");
        assert_eq!(notifier.update(vec![next.clone()], None, after(50)), [Change::Post(next)]);
        // Answered: nothing waits there, withdrawn.
        assert_eq!(notifier.update(Vec::new(), None, after(60)), [Change::Withdraw(id("drag-cards"))]);
        // Looked at before it was ever posted: never posted.
        let seen = banner("task-store", Kind::Question, 70, "SQLite?");
        assert_eq!(notifier.update(vec![seen.clone()], Some(&id("task-store")), after(70)), []);
        assert_eq!(notifier.update(vec![seen], None, after(80)), []);
    }
}
