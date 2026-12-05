//! Moving a task on (revamp item 6, `mockups/atelier-move-confirm.html`,
//! `atelier-check-failed.html`): the column it goes to, and what is said while its hooks run and
//! when one stops it. Pure: the app runs the hooks.

use crate::board::Hook;
use crate::hooks::{Outcome, Ran, TIMEOUT};

/// What running a hook came to: the run that stops the move, or `None` when every place passed.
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

/// The column after `current` in `columns`: where ⌘↵ moves a task; none from the last.
pub fn next_column<'a>(columns: &'a [String], current: &str) -> Option<&'a str> {
    if current == crate::vault::NO_STATUS {
        return columns.first().map(String::as_str);
    }
    let at = columns.iter().position(|column| column == current)?;
    columns.get(at + 1).map(String::as_str)
}

/// What stopped a move, as said: the hook and how (`cargo test failed`), and where it was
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

/// What a failure left, after its words: a move made here, `still in review`; one that had
/// already happened (an agent's, a pull's), nothing of where; then what ran besides it.
pub fn left_words(from: Option<&str>, ran_before: usize) -> String {
    let after = if ran_before == 0 { "nothing else ran" } else { "nothing after it ran" };
    match from {
        Some(from) => format!("still in {from} \u{b7} {after}"),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::{Place, Step};
    use std::time::Duration;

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
    fn a_task_moves_on_to_the_next_column_and_not_past_the_last() {
        let columns = ["todo", "doing", "review", "done"].map(String::from);
        assert_eq!(next_column(&columns, "review"), Some("done"));
        assert_eq!(next_column(&columns, "todo"), Some("doing"));
        assert_eq!(next_column(&columns, "done"), None, "done is the last");
        assert_eq!(next_column(&columns, crate::vault::NO_STATUS), Some("todo"), "out of no status: the first");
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
        assert_eq!(left_words(Some("review"), 0), "still in review \u{b7} nothing else ran");
        assert_eq!(left_words(Some("review"), 2), "still in review \u{b7} nothing after it ran");
        assert_eq!(left_words(None, 0), "nothing else ran", "moved already: nothing of where");
    }

    #[test]
    fn a_hook_s_foot_says_how_it_ended_and_how_long_it_took() {
        assert_eq!(ended_words(&ran(Outcome::Failed(Some(101)), None, 6_200)), "exit 101 \u{b7} 6.2s");
        assert_eq!(ended_words(&ran(Outcome::Failed(None), None, 64_000)), "stopped by a signal \u{b7} 1m 04s");
        assert_eq!(ended_words(&ran(Outcome::TimedOut, None, 600_000)), "stopped after 10 minutes");
        assert_eq!(ended_words(&ran(Outcome::Ok, None, 900)), "ok \u{b7} 0.9s");
    }
}
