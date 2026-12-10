//! What happened to a task since its agent's last turn (`hook-news-next-turn`): its moves and how
//! their hooks went, kept per task in the app's memory and said once to each of its agents as its
//! next turn starts, without a word typed into its pane. Pure: the app tells it what happens, and
//! `atl status` asks it at a turn's start.

use std::collections::{HashMap, VecDeque};

use crate::checks::{Check, Checks, State};
use crate::json::Json;
use crate::space::PaneId;
use crate::task::TaskId;

/// The most moves kept for a task: past it, the oldest goes, whether or not an agent heard it.
pub const MAX_MOVES: usize = 20;
/// The longest a move's line is said, in characters: past it, cut.
pub const MAX_LINE: usize = 400;

/// Each task's news, for the agents in its panes.
#[derive(Debug, Default)]
pub struct News {
    tasks: HashMap<TaskId, Kept>,
}

/// A task's moves not yet heard by all its agents, and how far each agent has heard.
#[derive(Debug, Default)]
struct Kept {
    /// In the order they were made, oldest first.
    moves: VecDeque<Move>,
    /// The number the next change takes.
    next: u64,
    /// Where the task's last turn heard up to: a new agent hears from there.
    last_turn: u64,
    /// Where each agent that started a turn heard up to, by its pane.
    panes: HashMap<PaneId, u64>,
}

/// A move, and its hooks as they stand.
#[derive(Debug)]
struct Move {
    /// When it last changed: made, or its hooks moved on.
    changed: u64,
    from: Option<String>,
    to: String,
    /// Made in Atelier's window; else by a file (an agent, `atl`, a pull, an editor): not said.
    by_person: bool,
    hooks: Vec<Check>,
    /// The column a failed hook took the task back to.
    back: Option<String>,
    /// Where the output of the hook that failed can be read (`pane 7 of your space, read_pane
    /// reads it`): never stored, never pasted.
    output: Option<String>,
}

impl News {
    /// Task `task` moved to the column `to` (from `from`, when known).
    pub fn moved(&mut self, task: &TaskId, from: Option<&str>, to: &str, by_person: bool) {
        let kept = self.tasks.entry(task.clone()).or_default();
        let (from, to) = (from.map(String::from), to.to_string());
        let changed = kept.take_seq();
        kept.moves.push_back(Move { changed, from, to, by_person, hooks: Vec::new(), back: None, output: None });
        if kept.moves.len() > MAX_MOVES {
            kept.moves.pop_front();
        }
    }

    /// A task's hooks as they stand now, for its latest move to their column: a change, heard at
    /// the next turn, and where a failure took the task back to. What failed gone (a retry), its
    /// output goes with it.
    pub fn checks(&mut self, task: &TaskId, checks: &Checks) {
        self.change(task, &checks.column, |moved| {
            moved.hooks = checks.checks.clone();
            moved.back = checks.back_in.clone();
            if !moved.hooks.iter().any(|hook| hook.state == State::Failed) {
                moved.output = None;
            }
        });
    }

    /// Where the output of the hook that failed for a task's latest move to `column` is.
    pub fn output(&mut self, task: &TaskId, column: &str, place: &str) {
        self.change(task, column, |moved| moved.output = Some(place.to_string()));
    }

    /// The task's latest move to `column`, changed: news again for every agent.
    fn change(&mut self, task: &TaskId, column: &str, change: impl FnOnce(&mut Move)) {
        let Some(kept) = self.tasks.get_mut(task) else { return };
        let changed = kept.take_seq();
        let Some(moved) = kept.moves.iter_mut().rev().find(|moved| moved.to == column) else { return };
        change(moved);
        moved.changed = changed;
    }

    /// The agent in `pane` starts a turn: what changed for its task since its last (a new agent:
    /// since the task's last turn), said once; `None` when nothing did.
    pub fn turn(&mut self, task: &TaskId, pane: PaneId) -> Option<String> {
        let kept = self.tasks.entry(task.clone()).or_default();
        let from = kept.panes.get(&pane).copied().unwrap_or(kept.last_turn);
        let lines: Vec<String> =
            kept.moves.iter().filter(|moved| moved.changed >= from).map(|moved| cut(moved.line())).collect();
        kept.panes.insert(pane, kept.next);
        kept.last_turn = kept.next;
        kept.clear();
        match lines.as_slice() {
            [] => None,
            [one] => Some(format!("{HEADING} {one}")),
            all => Some(format!("{HEADING}\n{}", all.join("\n"))),
        }
    }

    /// The agent in `pane` is gone (its pane closed): it hears nothing more, and holds nothing.
    pub fn gone(&mut self, task: &TaskId, pane: PaneId) {
        let Some(kept) = self.tasks.get_mut(task) else { return };
        kept.panes.remove(&pane);
        kept.clear();
        if kept.moves.is_empty() && kept.panes.is_empty() {
            self.tasks.remove(task);
        }
    }

    /// How many moves are kept for a task.
    #[cfg(test)]
    fn kept(&self, task: &TaskId) -> usize {
        self.tasks.get(task).map_or(0, |kept| kept.moves.len())
    }
}

/// What starts what is said.
const HEADING: &str = "Since your last turn, in Atelier:";

impl Kept {
    fn take_seq(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    /// What every agent has heard, and the task's last turn too, let go; a move whose hooks may
    /// still end stays, for their ends to be said.
    fn clear(&mut self) {
        let heard = self.panes.values().copied().chain([self.last_turn]).min().unwrap_or(self.last_turn);
        self.moves.retain(|moved| moved.changed >= heard || moved.open());
    }
}

impl Move {
    /// Whether a hook of it may still end: waiting its turn (or its confirmation), running, or
    /// failed (a retry runs it again).
    fn open(&self) -> bool {
        self.hooks.iter().any(|hook| matches!(hook.state, State::Waiting | State::Running | State::Failed))
    }

    /// `your task moved from review to done, by the person; its hooks: check ok (41 passed), push running.`,
    /// then, a failure having taken it back, `; so it went back to review`.
    fn line(&self) -> String {
        let mut line = match &self.from {
            Some(from) => format!("your task moved from {from} to {}", self.to),
            None => format!("your task moved to {}", self.to),
        };
        if self.by_person {
            line.push_str(", by the person");
        }
        if !self.hooks.is_empty() {
            let hooks: Vec<String> = self.hooks.iter().map(|hook| self.hook_words(hook)).collect();
            line.push_str(&format!("; its hooks: {}", hooks.join(", ")));
        }
        if let Some(back) = &self.back {
            line.push_str(&format!("; so it went back to {back}"));
        }
        line.push('.');
        line
    }

    /// A hook as it stands: `check ok (41 passed)`, `check failed (3 failed; its output: <path>)`.
    fn hook_words(&self, hook: &Check) -> String {
        let said = hook.said.as_deref();
        let (state, said) = match hook.state {
            State::Waiting => ("waiting", None),
            State::Running => ("running", None),
            State::NotRun => ("not run", None),
            State::Passed => ("ok", said.map(String::from)),
            // What failed (`3 failed`), then where its output is.
            State::Failed => {
                let failed = hook.failed_said();
                let output = self.output.as_deref().map(|place| format!("its output: {place}"));
                let both: Vec<&str> = failed.into_iter().chain(output.as_deref()).collect();
                ("failed", (!both.is_empty()).then(|| both.join("; ")))
            }
        };
        match said {
            Some(said) => format!("{} {state} ({said})", hook.title),
            None => format!("{} {state}", hook.title),
        }
    }
}

/// A line cut to `MAX_LINE` characters.
fn cut(line: String) -> String {
    if line.chars().count() <= MAX_LINE {
        return line;
    }
    let kept: String = line.chars().take(MAX_LINE - 2).collect();
    format!("{} \u{2026}", kept.trim_end())
}

/// What `atl status` prints at a turn's start for its harness to read: Claude Code's and Codex's
/// `UserPromptSubmit` hook context (their JSON; a hook naming no harness is theirs), the text
/// itself for pi's extension, which hands it on.
pub fn for_harness(harness: Option<&str>, said: &str) -> String {
    if harness == Some("pi") {
        return said.to_string();
    }
    let output =
        Json::object([("hookEventName", Json::str("UserPromptSubmit")), ("additionalContext", Json::str(said))]);
    Json::object([("hookSpecificOutput", output)]).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn task() -> TaskId {
        TaskId::parse("fix-auth").unwrap()
    }

    fn checks(column: &str, hooks: &[(&str, State, Option<&str>)]) -> Checks {
        let titles: Vec<String> = hooks.iter().map(|(title, _, _)| title.to_string()).collect();
        let mut checks = Checks::started(column, SystemTime::UNIX_EPOCH, &titles);
        for (check, (_, state, said)) in checks.checks.iter_mut().zip(hooks) {
            (check.state, check.said) = (*state, said.map(String::from));
        }
        checks
    }

    #[test]
    fn a_move_and_its_hooks_ends_are_said_on_the_next_turn_once() {
        let mut news = News::default();
        news.moved(&task(), Some("review"), "done", true);
        news.checks(
            &task(),
            &checks("done", &[("check", State::Passed, Some("41 passed")), ("push", State::Passed, None)]),
        );
        assert_eq!(
            news.turn(&task(), PaneId(1)).as_deref(),
            Some(
                "Since your last turn, in Atelier: your task moved from review to done, by the person; \
                 its hooks: check ok (41 passed), push ok."
            )
        );
        assert_eq!(news.turn(&task(), PaneId(1)), None, "a second turn: nothing new");
    }

    #[test]
    fn a_move_made_elsewhere_says_no_one_and_one_with_no_hooks_says_none() {
        let mut news = News::default();
        news.moved(&task(), None, "ongoing", false);
        assert_eq!(
            news.turn(&task(), PaneId(1)).as_deref(),
            Some("Since your last turn, in Atelier: your task moved to ongoing.")
        );
    }

    #[test]
    fn a_hook_still_running_is_said_running_and_its_end_at_the_turn_after() {
        let mut news = News::default();
        news.moved(&task(), Some("review"), "done", true);
        news.checks(
            &task(),
            &checks(
                "done",
                &[("check", State::Passed, None), ("push", State::Running, None), ("install", State::Waiting, None)],
            ),
        );
        let first = news.turn(&task(), PaneId(1)).unwrap();
        assert!(first.ends_with("its hooks: check ok, push running, install waiting."), "{first}");
        news.checks(
            &task(),
            &checks(
                "done",
                &[("check", State::Passed, None), ("push", State::Passed, None), ("install", State::Passed, None)],
            ),
        );
        let second = news.turn(&task(), PaneId(1)).unwrap();
        assert!(
            second.ends_with("from review to done, by the person; its hooks: check ok, push ok, install ok."),
            "{second}"
        );
    }

    #[test]
    fn a_failure_says_what_its_tool_said_and_where_its_output_is_never_the_output() {
        let mut news = News::default();
        news.moved(&task(), Some("review"), "done", false);
        news.checks(
            &task(),
            &checks("done", &[("check", State::Failed, Some("40 passed, 3 failed")), ("push", State::NotRun, None)]),
        );
        news.output(&task(), "done", "pane 7 of your space, read_pane reads it");
        assert_eq!(
            news.turn(&task(), PaneId(1)).as_deref(),
            Some(
                "Since your last turn, in Atelier: your task moved from review to done; its hooks: check failed \
                 (3 failed; its output: pane 7 of your space, read_pane reads it), push not run."
            )
        );
        // Retried: what failed is no longer there, nor its output.
        news.checks(&task(), &checks("done", &[("check", State::Running, None), ("push", State::Waiting, None)]));
        let retried = news.turn(&task(), PaneId(1)).unwrap();
        assert!(retried.ends_with("its hooks: check running, push waiting."), "{retried}");
    }

    #[test]
    fn a_failure_that_took_the_task_back_says_where_and_a_retry_takes_it_away() {
        let mut news = News::default();
        news.moved(&task(), Some("review"), "done", false);
        let mut failed = checks("done", &[("check", State::Failed, None), ("push", State::NotRun, None)]);
        failed.went_back("review");
        news.checks(&task(), &failed);
        assert_eq!(
            news.turn(&task(), PaneId(1)).as_deref(),
            Some(
                "Since your last turn, in Atelier: your task moved from review to done; its hooks: check failed, \
                 push not run; so it went back to review."
            )
        );
        // Retried: moved to done again, no longer back.
        failed.retrying(0);
        news.checks(&task(), &failed);
        let retried = news.turn(&task(), PaneId(1)).unwrap();
        assert!(retried.ends_with("its hooks: check waiting, push waiting."), "{retried}");
    }

    #[test]
    fn several_moves_are_a_line_each_oldest_first() {
        let mut news = News::default();
        news.moved(&task(), Some("todo"), "ongoing", true);
        news.moved(&task(), Some("ongoing"), "review", false);
        news.checks(&task(), &checks("review", &[("check", State::Passed, None)]));
        assert_eq!(
            news.turn(&task(), PaneId(1)).as_deref(),
            Some(
                "Since your last turn, in Atelier:\nyour task moved from todo to ongoing, by the person.\n\
                 your task moved from ongoing to review; its hooks: check ok."
            )
        );
    }

    #[test]
    fn hooks_of_a_column_go_with_its_latest_move_there_and_none_go_nowhere() {
        let mut news = News::default();
        news.checks(&task(), &checks("done", &[("push", State::Passed, None)]));
        assert_eq!(news.turn(&task(), PaneId(1)), None, "no move to go with");
        news.moved(&task(), Some("ongoing"), "review", false);
        news.moved(&task(), Some("review"), "done", false);
        // The move to review's hooks end while the move to done waits its turn.
        news.checks(&task(), &checks("review", &[("check", State::Passed, None)]));
        let said = news.turn(&task(), PaneId(1)).unwrap();
        assert!(said.contains("from ongoing to review; its hooks: check ok."), "{said}");
        assert!(said.ends_with("from review to done."), "in the order they were made: {said}");
    }

    #[test]
    fn each_agent_of_a_task_hears_it_once() {
        let mut news = News::default();
        assert_eq!(news.turn(&task(), PaneId(1)), None);
        assert_eq!(news.turn(&task(), PaneId(2)), None);
        news.moved(&task(), Some("ongoing"), "review", true);
        let one = news.turn(&task(), PaneId(1)).unwrap();
        assert_eq!(news.turn(&task(), PaneId(2)), Some(one), "the other agent hears it too");
        assert_eq!(news.turn(&task(), PaneId(2)), None, "once");
        assert_eq!(news.turn(&TaskId::parse("other").unwrap(), PaneId(1)), None, "another task's: nothing");
    }

    #[test]
    fn a_new_agent_hears_what_came_since_the_task_s_last_turn() {
        let mut news = News::default();
        news.moved(&task(), Some("todo"), "ongoing", true);
        assert!(news.turn(&task(), PaneId(1)).is_some());
        assert_eq!(news.turn(&task(), PaneId(3)), None, "a new agent after that turn: nothing before it");
        news.moved(&task(), Some("ongoing"), "review", true);
        let said = news.turn(&task(), PaneId(4)).unwrap();
        assert!(said.ends_with("your task moved from ongoing to review, by the person."), "{said}");
    }

    #[test]
    fn what_every_agent_heard_is_cleared_and_a_gone_agent_holds_nothing() {
        let mut news = News::default();
        news.turn(&task(), PaneId(1));
        news.turn(&task(), PaneId(2));
        news.moved(&task(), Some("todo"), "ongoing", true);
        news.turn(&task(), PaneId(1));
        assert_eq!(news.kept(&task()), 1, "pane 2 has not heard it");
        news.gone(&task(), PaneId(2));
        assert_eq!(news.kept(&task()), 0, "no one left to hear it");
        news.gone(&task(), PaneId(1));
        assert!(news.tasks.is_empty(), "a task with nothing to say and no agents is forgotten");
    }

    #[test]
    fn the_21st_move_drops_the_oldest_and_a_task_with_no_agent_keeps_no_more() {
        let mut news = News::default();
        for at in 0..=MAX_MOVES {
            news.moved(&task(), Some(&format!("c{at}")), &format!("c{}", at + 1), false);
        }
        assert_eq!(news.kept(&task()), MAX_MOVES, "no agent has connected: kept within the bound");
        let said = news.turn(&task(), PaneId(1)).unwrap();
        assert!(!said.contains("from c0 "), "the oldest dropped: {said}");
        assert!(said.contains("from c1 to c2"), "{said}");
        assert_eq!(said.lines().count(), MAX_MOVES + 1, "a line each, under the first");
    }

    #[test]
    fn a_line_is_cut() {
        let mut news = News::default();
        news.moved(&task(), Some("review"), "done", false);
        let long = "x".repeat(MAX_LINE * 2);
        news.checks(&task(), &checks("done", &[(long.as_str(), State::Passed, None)]));
        let said = news.turn(&task(), PaneId(1)).unwrap();
        let line = said.strip_prefix("Since your last turn, in Atelier: ").unwrap();
        assert!(line.chars().count() <= MAX_LINE && line.ends_with('\u{2026}'), "{line}");
    }

    #[test]
    fn claude_code_and_codex_read_it_as_their_turn_s_context_and_pi_as_text() {
        let said = "Since your last turn, in Atelier: your task moved to \"done\".";
        let json = Json::parse(&for_harness(Some("claude"), said)).unwrap();
        let output = json.get("hookSpecificOutput").unwrap();
        assert_eq!(output.get("hookEventName").and_then(Json::as_str), Some("UserPromptSubmit"));
        assert_eq!(output.get("additionalContext").and_then(Json::as_str), Some(said));
        assert_eq!(for_harness(Some("codex"), said), for_harness(Some("claude"), said));
        assert_eq!(for_harness(None, said), for_harness(Some("claude"), said), "a hook that names none: theirs");
        assert_eq!(for_harness(Some("pi"), said), said, "pi's extension hands it on as is");
    }
}
