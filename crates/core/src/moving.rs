//! Moving a task on (revamp item 6, `mockups/atelier-move-confirm.html`,
//! `atelier-check-failed.html`): what is said of its column's hooks, which run once it has moved,
//! when one fails; and a task crossing from one board to another. Pure: the app runs the hooks.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::board::Hook;
use crate::hooks::{Outcome, Ran, TIMEOUT};

/// How far apart a task's file going from one board and coming on another may be seen and still
/// be one move: a watcher's batches, not a person deleting a task and making another.
pub const SETTLE: Duration = Duration::from_secs(2);

/// Tasks crossing from one board to another (a file moved in Finder, by `mv`, a pull, an agent):
/// a file gone from one board's folder and one of its name new on another's, in either order,
/// within `SETTLE`. By name, as a task's folder is; bounded by what is seen within `SETTLE`.
#[derive(Debug, Default)]
pub struct Crossings {
    left: HashMap<String, (String, Instant)>,
    arrived: HashMap<String, (String, Instant)>,
    pruned: Option<Instant>,
}

impl Crossings {
    /// Task `name`'s file gone from `board`: the board it went to, if it is new there already.
    pub fn left(&mut self, name: &str, board: &str, now: Instant) -> Option<String> {
        self.prune(now);
        Self::cross(&mut self.arrived, &mut self.left, name, board, now)
    }

    /// Task `name`'s file new on `board`: the board it came from, if it is gone from there already.
    pub fn arrived(&mut self, name: &str, board: &str, now: Instant) -> Option<String> {
        self.prune(now);
        Self::cross(&mut self.left, &mut self.arrived, name, board, now)
    }

    /// The other side of a crossing seen in `other`, taken; else this side kept in `this`.
    fn cross(
        other: &mut HashMap<String, (String, Instant)>,
        this: &mut HashMap<String, (String, Instant)>,
        name: &str,
        board: &str,
        now: Instant,
    ) -> Option<String> {
        match other.remove(name) {
            Some((there, seen)) if there != board && now.saturating_duration_since(seen) <= SETTLE => Some(there),
            _ => {
                this.insert(name.to_string(), (board.to_string(), now));
                None
            }
        }
    }

    /// What is too old to cross forgotten, at most once a `SETTLE`: a pull's burst of thousands
    /// costs one pass, not one per file.
    fn prune(&mut self, now: Instant) {
        if self.pruned.is_some_and(|pruned| now.saturating_duration_since(pruned) <= SETTLE) {
            return;
        }
        self.pruned = Some(now);
        let recent = |(_, seen): &mut (String, Instant)| now.saturating_duration_since(*seen) <= SETTLE;
        self.left.retain(|_, seen| recent(seen));
        self.arrived.retain(|_, seen| recent(seen));
    }
}

/// What running a hook came to: the run that failed, or `None` when every place passed.
/// Nothing back (its thread died, it ran nowhere) never passes.
pub fn stopped_by(hook: &Hook, ran: Option<Vec<Ran>>) -> Option<Ran> {
    match ran {
        Some(ran) if !ran.is_empty() => {
            ran.into_iter().find(|ran| !matches!(ran.outcome, Outcome::Ok | Outcome::NotRun))
        }
        Some(_) => Some(crate::hooks::not_started(hook, "it ran nowhere")),
        None => Some(crate::hooks::not_started(hook, "its run stopped short: Atelier has a bug")),
    }
}

/// What failed, as said: the hook and how (`cargo test failed`), and where it was
/// among several repos (`cargo test failed in api`).
pub fn failed_words(title: &str, ran: &Ran) -> String {
    let how = match &ran.outcome {
        Outcome::TimedOut => format!("{title} was stopped after {} minutes", TIMEOUT.as_secs() / 60),
        Outcome::NotStarted(why) => format!("{title} could not start: {why}"),
        _ => format!("{title} failed"),
    };
    match (&ran.outcome, &ran.step.place.repo) {
        (Outcome::Failed(_), Some(repo)) => format!("{how} in {repo}"),
        _ => how,
    }
}

/// Where a move whose hook failed takes the task back to: `from`, the column it came from, while
/// it is still `now_in` the column `to` the move put it in (a move made since wins) and `from` is
/// still one of the board's `columns`.
pub fn back_to<'a>(from: &'a str, to: &str, now_in: Option<&str>, columns: &[String]) -> Option<&'a str> {
    let still_there = now_in == Some(to) && from != to;
    (still_there && columns.iter().any(|column| column == from)).then_some(from)
}

/// What a failure is headed by in the status bar: `Not moved to done:` when it took the task
/// back, else `In done:`, where it stays (moved on since, or nowhere to go back to).
pub fn failed_heading(to: &str, back: bool) -> String {
    match back {
        true => format!("Not moved to {to}:"),
        false => format!("In {to}:"),
    }
}

/// What a failure left, after its words: where the task went back to, then what ran besides it
/// (`back in review · nothing else ran`).
pub fn left_words(back: Option<&str>, ran_before: usize) -> String {
    let after = if ran_before == 0 { "nothing else ran" } else { "nothing after it ran" };
    match back {
        Some(back) => format!("back in {back} \u{b7} {after}"),
        None => after.to_string(),
    }
}

/// How a hook's run ended, at its output's foot: `exit 101 · 6.2s`.
pub fn ended_words(ran: &Ran) -> String {
    let how = match &ran.outcome {
        Outcome::Ok => "ok".to_string(),
        Outcome::Failed(Some(code)) => format!("exit {code}"),
        Outcome::Failed(None) => "stopped by a signal".to_string(),
        Outcome::TimedOut => return format!("stopped after {} minutes", TIMEOUT.as_secs() / 60),
        Outcome::NotStarted(why) => return format!("could not start: {why}"),
        Outcome::NotRun => return "not run".to_string(),
    };
    format!("{how} \u{b7} {}", crate::date::clock(ran.duration))
}

/// What a move an agent or `atl` made sets off, said in its answer (decisions.md §10): the hooks
/// of `column` on `board`, in order, whether they run now or wait for the person
/// (`Trust::asks`, as the app decides it), that one failing takes the task back `from` where it
/// came, and that how they end reaches the agent's next turn.
pub fn hooks_said(
    board: &str,
    column: &str,
    from: Option<&str>,
    hooks: &[Hook],
    trust: &crate::hook_trust::Trust,
    confirm: bool,
) -> String {
    if hooks.is_empty() {
        return format!("no hooks run for {column}");
    }
    // A hook by its name, else its command's first line.
    let title = |hook: &Hook| match hook.title().split_once('\n') {
        Some((first, _)) => format!("{} \u{2026}", first.trim_end()),
        None => hook.title().to_string(),
    };
    let all = hooks.iter().map(title).collect::<Vec<_>>().join(", ");
    let asked: Vec<String> =
        hooks.iter().filter(|hook| trust.asks(confirm, board, column, &hook.cmd)).map(title).collect();
    // How they end is the agent's news at its next turn (`news`).
    let when = match asked.as_slice() {
        [] => format!("{column}'s hooks run now, in order: {all}"),
        _ if asked.len() == hooks.len() => {
            format!("{column}'s hooks run once the person confirms them in Atelier, in order: {all}")
        }
        [one] => format!("{column}'s hooks run in order: {all}; {one} waits for the person to confirm it in Atelier"),
        [several @ .., last] => format!(
            "{column}'s hooks run in order: {all}; {} and {last} wait for the person to confirm them in Atelier",
            several.join(", ")
        ),
    };
    match from {
        Some(from) => {
            format!("{when}; if one fails, the task goes back to {from}. How they end reaches your next turn.")
        }
        None => format!("{when}. How they end reaches your next turn."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hook_trust::Trust;
    use crate::hooks::{Place, Step};
    use std::time::Duration;

    #[test]
    fn a_task_gone_from_one_board_and_new_on_another_crossed_whichever_is_seen_first() {
        let t0 = Instant::now();
        let mut crossings = Crossings::default();
        assert_eq!(crossings.left("fix", "core", t0), None, "gone, for now");
        assert_eq!(crossings.arrived("fix", "web", t0 + Duration::from_millis(500)), Some("core".into()));
        assert_eq!(crossings.arrived("fix", "web", t0), None, "said once");
        assert_eq!(crossings.arrived("ui", "web", t0), None, "new, for now");
        assert_eq!(crossings.left("ui", "core", t0), Some("web".into()), "the new file seen first");
        // On the same board: a file written again, not a crossing.
        crossings.left("same", "core", t0);
        assert_eq!(crossings.arrived("same", "core", t0), None);
        // Too far apart: a task deleted, then another made of its name.
        crossings.left("old", "core", t0);
        assert_eq!(crossings.arrived("old", "web", t0 + SETTLE + Duration::from_millis(1)), None);
    }

    fn ran(outcome: Outcome, repo: Option<&str>, millis: u64) -> Ran {
        let place = Place { dir: "/w".into(), repo: repo.map(String::from) };
        let step = Step { command: "cargo test".into(), name: None, place };
        Ran { step, outcome, duration: Duration::from_millis(millis), tail: String::new() }
    }

    #[test]
    fn a_hook_passes_only_when_every_place_it_ran_in_passed() {
        let hook = Hook { name: Some("tests".into()), cmd: "cargo test".into() };
        assert_eq!(
            stopped_by(&hook, Some(vec![ran(Outcome::Ok, Some("api"), 1), ran(Outcome::Ok, Some("web"), 1)])),
            None
        );
        let failed = ran(Outcome::Failed(Some(1)), Some("web"), 1);
        let ok = ran(Outcome::Ok, Some("api"), 1);
        assert_eq!(stopped_by(&hook, Some(vec![ok, failed.clone()])), Some(failed));
        for nothing in [None, Some(Vec::new())] {
            let said = stopped_by(&hook, nothing).expect("never a pass");
            assert!(matches!(said.outcome, Outcome::NotStarted(_)));
            assert_eq!(said.step.command, "cargo test");
        }
    }

    #[test]
    fn a_failure_says_which_hook_how_and_where() {
        let failed = ran(Outcome::Failed(Some(101)), None, 6_200);
        assert_eq!(failed_words("cargo test", &failed), "cargo test failed");
        assert_eq!(failed_words("tests", &ran(Outcome::Failed(Some(1)), Some("api"), 0)), "tests failed in api");
        assert_eq!(failed_words("deploy", &ran(Outcome::TimedOut, None, 0)), "deploy was stopped after 10 minutes");
        let not_started = ran(Outcome::NotStarted("no folder".into()), None, 0);
        assert_eq!(failed_words("push", &not_started), "push could not start: no folder");
    }

    #[test]
    fn what_a_failure_left_is_said_after_it() {
        assert_eq!(left_words(Some("review"), 0), "back in review \u{b7} nothing else ran");
        assert_eq!(left_words(Some("review"), 2), "back in review \u{b7} nothing after it ran");
        assert_eq!(left_words(None, 0), "nothing else ran", "not moved back: nothing of where");
    }

    #[test]
    fn a_failure_is_headed_by_whether_the_task_went_back() {
        assert_eq!(failed_heading("done", true), "Not moved to done:");
        assert_eq!(failed_heading("done", false), "In done:");
    }

    #[test]
    fn a_failed_move_goes_back_where_it_came_from_only_if_the_task_is_still_where_it_went() {
        let columns = ["todo".to_string(), "review".into(), "done".into()];
        assert_eq!(back_to("review", "done", Some("done"), &columns), Some("review"));
        assert_eq!(back_to("review", "done", Some("todo"), &columns), None, "moved on meanwhile: that wins");
        assert_eq!(back_to("review", "done", None, &columns), None, "gone, or moved on and not yet seen");
        assert_eq!(back_to("qa", "done", Some("done"), &columns), None, "a column no longer there");
        assert_eq!(back_to("done", "done", Some("done"), &columns), None, "nowhere else to go");
    }

    /// What a move to `column` of the board `yaml` says, `trusted` its trusted commands.
    fn said(yaml: &str, column: &str, trusted: &[&str], confirm: bool) -> String {
        let config = crate::board::BoardConfig::from_raw(yaml).unwrap();
        let mut trust = Trust::default();
        for cmd in trusted {
            trust.add("b", column, cmd);
        }
        hooks_said("b", column, None, &crate::hooks::hooks_for(&config, None, column), &trust, confirm)
    }

    const BOARD: &str = "columns: [todo, review, done]\nhooks:\n  on_status:\n    done:\n      - name: bring main in\n        cmd: git merge main\n      - cargo xtask check\n      - name: push\n        cmd: git push\n";

    #[test]
    fn a_move_names_its_column_s_hooks_in_order_and_that_they_run_now() {
        let cmds = ["git merge main", "cargo xtask check", "git push"];
        let now = "done's hooks run now, in order: bring main in, cargo xtask check, push. How they end reaches your \
                   next turn.";
        assert_eq!(said(BOARD, "done", &cmds, true), now, "each trusted");
        assert_eq!(said(BOARD, "done", &[], false), now, "none asked about, with asking off");
    }

    #[test]
    fn a_column_with_no_hooks_says_none_run() {
        assert_eq!(said(BOARD, "review", &[], true), "no hooks run for review");
        assert_eq!(said("hooks:\n  on_status:\n    done: []\n", "done", &[], true), "no hooks run for done");
    }

    #[test]
    fn hooks_not_yet_trusted_wait_for_the_person() {
        assert_eq!(
            said(BOARD, "done", &[], true),
            "done's hooks run once the person confirms them in Atelier, in order: bring main in, cargo xtask check, \
             push. How they end reaches your next turn."
        );
        assert_eq!(
            said(BOARD, "done", &["git merge main"], true),
            "done's hooks run in order: bring main in, cargo xtask check, push; cargo xtask check and push wait for \
             the person to confirm them in Atelier. How they end reaches your next turn."
        );
        assert_eq!(
            said(BOARD, "done", &["git merge main", "cargo xtask check"], true),
            "done's hooks run in order: bring main in, cargo xtask check, push; push waits for the person to \
             confirm it in Atelier. How they end reaches your next turn."
        );
    }

    #[test]
    fn a_move_says_where_a_failing_hook_takes_the_task_back_to() {
        let hooks = [Hook { name: Some("push".into()), cmd: "git push".into() }];
        let said = hooks_said("b", "done", Some("review"), &hooks, &Trust::default(), false);
        assert_eq!(
            said,
            "done's hooks run now, in order: push; if one fails, the task goes back to review. How they end reaches \
             your next turn."
        );
        let none = hooks_said("b", "todo", Some("review"), &[], &Trust::default(), false);
        assert_eq!(none, "no hooks run for todo", "nothing to fail");
    }

    #[test]
    fn a_hook_without_a_name_is_said_by_its_command_on_one_line() {
        let hooks = [Hook { name: None, cmd: "git push &&\n  gh pr create".into() }];
        let said = hooks_said("b", "done", None, &hooks, &Trust::default(), false);
        assert_eq!(said, "done's hooks run now, in order: git push && \u{2026}. How they end reaches your next turn.");
    }

    #[test]
    fn a_hook_s_foot_says_how_it_ended_and_how_long_it_took() {
        assert_eq!(ended_words(&ran(Outcome::Failed(Some(101)), None, 6_200)), "exit 101 \u{b7} 6.2s");
        assert_eq!(ended_words(&ran(Outcome::Failed(None), None, 64_000)), "stopped by a signal \u{b7} 1m 04s");
        assert_eq!(ended_words(&ran(Outcome::TimedOut, None, 600_000)), "stopped after 10 minutes");
        assert_eq!(ended_words(&ran(Outcome::Ok, None, 900)), "ok \u{b7} 0.9s");
    }
}
