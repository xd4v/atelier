//! Check results (revamp item 7): a task's column's hooks as they last ran, each a line
//! (`✓ cargo test · 41 passed`, `× cargo test · 1 failed`, `git push · not run`), on its card and
//! at the top of its diff (`atelier-review`, `atelier-check-failed`). Never in the task's file:
//! they change on every run. Kept in the vault's own state (`.atelier/checks/<task>.json`),
//! this Mac's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::hooks::{Outcome, Ran};
use crate::json::Json;
use crate::state::{self, STATE_DIR, StateFileError};
use crate::task::TaskId;

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 1;

/// How a hook stands in its run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Its turn has not come.
    Waiting,
    Running,
    Passed,
    Failed,
    /// One before it failed, or you cancelled.
    NotRun,
}

/// A hook, as its line says it: its name, how it stands, and what its tool said of a test run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub title: String,
    pub state: State,
    /// `41 passed`, `40 passed, 1 failed`.
    pub said: Option<String>,
}

impl Check {
    /// Of a failed test run, what failed: `1 failed` of `40 passed, 1 failed`.
    pub fn failed_said(&self) -> Option<&str> {
        self.said.as_deref().map(|said| said.rsplit(", ").next().unwrap_or(said))
    }
}

/// What a card says of its checks (`atelier-task-states`, `atelier-board`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Card {
    /// After its code, quiet: `✓ 2 checks`, `1 of 2 checks ran`.
    Said(String),
    /// A hook running, and since when: said as what the task is doing (`push 3s`), its dot violet.
    Running { hook: String, since: SystemTime },
    /// One failed: in coral (`× cargo test failed`), its dot coral.
    Failed(String),
}

/// A task's column's hooks as they last ran: the column, when it landed there, each hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checks {
    pub column: String,
    pub at: SystemTime,
    pub checks: Vec<Check>,
    /// When the hook running now started: this run's, never kept.
    pub since: Option<SystemTime>,
    /// The column a failed move took the task back to, whose card says the failure.
    pub back_in: Option<String>,
}

impl Checks {
    /// A run starting: each hook waiting its turn.
    pub fn started(column: &str, at: SystemTime, titles: &[String]) -> Checks {
        let check = |title: &String| Check { title: title.clone(), state: State::Waiting, said: None };
        let checks = titles.iter().map(check).collect();
        Checks { column: column.to_string(), at, checks, since: None, back_in: None }
    }

    /// Hook `at` runs now, since `since`.
    pub fn running(&mut self, at: usize, since: SystemTime) {
        if let Some(check) = self.checks.get_mut(at) {
            check.state = State::Running;
            self.since = Some(since);
        }
    }

    /// Hook `at` ran, in every place it runs: failed if any did; what its tool said kept (a
    /// failed run's, else the first that said).
    pub fn ran(&mut self, at: usize, ran: &[Ran]) {
        let Some(check) = self.checks.get_mut(at) else { return };
        self.since = None;
        let failed = ran.iter().find(|ran| !matches!(ran.outcome, Outcome::Ok | Outcome::NotRun));
        check.state = if failed.is_some() { State::Failed } else { State::Passed };
        let said = |ran: &Ran| crate::results::summary(&ran.tail);
        check.said = match failed {
            Some(failed) => said(failed),
            None => ran.iter().find_map(said),
        };
    }

    /// Retried from hook `at`: it and those after it wait their turn again, the task moved to
    /// their column again.
    pub fn retrying(&mut self, at: usize) {
        self.back_in = None;
        for check in self.checks.iter_mut().skip(at) {
            (check.state, check.said) = (State::Waiting, None);
        }
    }

    /// The run stopped (a failure, a cancel): what had not run, not run.
    pub fn stopped(&mut self) {
        self.since = None;
        for check in self.checks.iter_mut().filter(|check| matches!(check.state, State::Waiting | State::Running)) {
            check.state = State::NotRun;
        }
    }

    /// A hook failed and the task went back to `column`.
    pub fn went_back(&mut self, column: &str) {
        self.back_in = Some(column.to_string());
    }

    /// The task landed in a column by a move: no longer back where a failure took it. Whether
    /// that changed them.
    pub fn landed(&mut self) -> bool {
        self.back_in.take().is_some()
    }

    /// What a card in `column` says of them: `✓ 2 checks`, `× cargo test failed`, the hook
    /// running; nothing for a run of another column (but the one a failure took the task back
    /// to), or of none, or while none runs yet (one waiting on its confirmation).
    pub fn card(&self, column: &str) -> Option<Card> {
        let theirs = self.column == column || self.back_in.as_deref() == Some(column);
        if !theirs || self.checks.is_empty() {
            return None;
        }
        if let Some(failed) = self.checks.iter().find(|check| check.state == State::Failed) {
            return Some(Card::Failed(format!("\u{d7} {} failed", failed.title)));
        }
        if let Some(running) = self.checks.iter().find(|check| check.state == State::Running) {
            let since = self.since.unwrap_or(self.at);
            return Some(Card::Running { hook: running.title.clone(), since });
        }
        if self.checks.iter().any(|check| check.state == State::Waiting) {
            return None;
        }
        let (passed, all) =
            (self.checks.iter().filter(|check| check.state == State::Passed).count(), self.checks.len());
        Some(Card::Said(match passed == all {
            true => format!("\u{2713} {}", crate::words::count(all, "check")),
            false => format!("{passed} of {all} checks ran"),
        }))
    }

    /// Each hook's line, and whether it is a failure: `✓ cargo test · 41 passed`,
    /// `× cargo test · 1 failed`, `git push · not run`.
    pub fn lines(&self) -> Vec<(String, bool)> {
        self.checks
            .iter()
            .map(|check| {
                let said = check.said.as_deref();
                match check.state {
                    State::Waiting => (format!("{} \u{b7} waiting", check.title), false),
                    State::Running => (format!("{} \u{b7} running", check.title), false),
                    State::NotRun => (format!("{} \u{b7} not run", check.title), false),
                    State::Passed => (with(format!("\u{2713} {}", check.title), said), false),
                    State::Failed => (with(format!("\u{d7} {}", check.title), check.failed_said()), true),
                }
            })
            .collect()
    }

    /// When they ran, at the line's right: `ran when the task landed in review · 6m ago`.
    pub fn when_words(&self, now: SystemTime) -> String {
        let ago = crate::date::ago(now.duration_since(self.at).unwrap_or_default());
        format!("ran when the task landed in {} \u{b7} {ago}", self.column)
    }

    pub fn to_json(&self) -> Json {
        let checks = self.checks.iter().map(|check| {
            let mut fields = vec![("title", Json::str(&check.title)), ("state", Json::str(state_name(check.state)))];
            fields.extend(check.said.as_deref().map(|said| ("said", Json::str(said))));
            Json::object(fields)
        });
        let at = self.at.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
        Json::object([
            ("schema", Json::Int(SCHEMA)),
            ("column", Json::str(&self.column)),
            ("at", Json::Int(i64::try_from(at).unwrap_or(i64::MAX))),
            ("checks", Json::Array(checks.collect())),
            ("back_in", self.back_in.as_deref().map_or(Json::Null, Json::str)),
        ])
    }

    pub fn from_json(json: &Json) -> Result<Checks, StateFileError> {
        let invalid = |why: &str| StateFileError::Invalid(format!("not a task's checks: {why}"));
        let schema = json.get("schema").and_then(Json::as_i64).ok_or_else(|| invalid("no schema version"))?;
        if schema > SCHEMA {
            return Err(StateFileError::Newer(schema));
        }
        let column = json.get("column").and_then(Json::as_str).ok_or_else(|| invalid("no column"))?.to_string();
        let at = json
            .get("at")
            .and_then(Json::as_i64)
            .and_then(|at| u64::try_from(at).ok())
            .ok_or_else(|| invalid("no time"))?;
        let check = |entry: &Json| {
            let state = entry.get("state").and_then(Json::as_str).and_then(state_named)?;
            let said = entry.get("said").and_then(Json::as_str).map(String::from);
            Some(Check { title: entry.get("title")?.as_str()?.to_string(), state, said })
        };
        let checks = json.get("checks").and_then(Json::as_array).unwrap_or_default().iter().filter_map(check).collect();
        let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(at);
        let back_in = json.get("back_in").and_then(Json::as_str).map(String::from);
        Ok(Checks { column, at, checks, since: None, back_in })
    }
}

/// `words`, then `· said` if there is something said.
fn with(words: String, said: Option<&str>) -> String {
    match said {
        Some(said) => format!("{words} \u{b7} {said}"),
        None => words,
    }
}

const STATES: [(State, &str); 5] = [
    (State::Waiting, "waiting"),
    (State::Running, "running"),
    (State::Passed, "passed"),
    (State::Failed, "failed"),
    (State::NotRun, "not run"),
];

fn state_name(state: State) -> &'static str {
    STATES.iter().find(|(known, _)| *known == state).map_or("not run", |(_, name)| name)
}

fn state_named(name: &str) -> Option<State> {
    STATES.iter().find(|(_, known)| *known == name).map(|(state, _)| *state)
}

/// Where a task's checks are kept.
pub fn path(vault: &Path, task: &TaskId) -> PathBuf {
    vault.join(STATE_DIR).join(relative(task))
}

fn relative(task: &TaskId) -> PathBuf {
    Path::new("checks").join(format!("{task}.json"))
}

/// Keeps a task's checks, atomically.
pub fn save(vault: &Path, task: &TaskId, checks: &Checks) -> Result<(), StateFileError> {
    let path = state::prepare(vault, &relative(task)).map_err(StateFileError::Io)?;
    crate::fs::write_atomic(&path, format!("{}\n", checks.to_json()).as_bytes()).map_err(StateFileError::Io)
}

/// Every task's checks in a vault, by task, as an app that is not running them reads them: a run
/// left half way (the app quit mid-hook) ran no further. One that cannot be read is left out, and
/// said.
pub fn load_all(vault: &Path) -> (BTreeMap<TaskId, Checks>, Vec<String>) {
    let (mut all, mut said) = (BTreeMap::new(), Vec::new());
    let Ok(entries) = std::fs::read_dir(vault.join(STATE_DIR).join("checks")) else { return (all, said) };
    // Each task's file; a name on several boards, in its board's folder (`infra/README.json`).
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = |path: &Path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned());
        // The listing says what each entry is: no look at a file to learn it is one.
        match entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            true => {
                let board = entry.file_name().to_string_lossy().into_owned();
                let inner = std::fs::read_dir(&path).into_iter().flatten().flatten().map(|file| file.path());
                files.extend(inner.filter_map(|file| Some((file.clone(), format!("{board}/{}", name(&file)?)))));
            }
            false => files.extend(name(&path).map(|name| (path, name))),
        }
    }
    for (path, name) in files {
        let Ok(task) = TaskId::parse(&name) else { continue };
        let read = std::fs::read_to_string(&path)
            .map_err(StateFileError::Io)
            .and_then(|text| Json::parse(&text).map_err(StateFileError::Json))
            .and_then(|json| Checks::from_json(&json));
        match read {
            Ok(mut checks) => {
                checks.stopped();
                all.insert(task, checks);
            }
            Err(why) => said.push(format!("{task}'s checks are not read: {why}")),
        }
    }
    (all, said)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::{Place, Step};
    use std::time::Duration;

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn ran(outcome: Outcome, tail: &str) -> Ran {
        let step = Step { command: "x".into(), name: None, place: Place { dir: "/w".into(), repo: None } };
        Ran { step, outcome, duration: Duration::ZERO, tail: tail.into() }
    }

    fn titles(titles: &[&str]) -> Vec<String> {
        titles.iter().map(|title| title.to_string()).collect()
    }

    const PASSED: &str =
        "running 41 tests\ntest result: ok. 41 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n";
    const FAILED: &str = "test result: FAILED. 40 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n";

    #[test]
    fn a_run_goes_hook_by_hook_and_says_each() {
        let mut checks = Checks::started("review", at(0), &titles(&["cargo test", "cargo clippy"]));
        assert_eq!(
            checks.lines(),
            [("cargo test \u{b7} waiting".to_string(), false), ("cargo clippy \u{b7} waiting".into(), false)]
        );
        assert_eq!(checks.card("review"), None, "waiting (on a confirmation): nothing runs, nothing said");
        checks.running(0, at(3));
        assert_eq!(checks.lines()[0], ("cargo test \u{b7} running".into(), false));
        let running = |hook: &str, since| Some(Card::Running { hook: hook.into(), since });
        assert_eq!(checks.card("review"), running("cargo test", at(3)), "the hook running, and since when");
        checks.ran(0, &[ran(Outcome::Ok, PASSED)]);
        assert_eq!(checks.card("review"), None, "between two hooks, nothing runs");
        checks.running(1, at(9));
        assert_eq!(checks.card("review"), running("cargo clippy", at(9)));
        checks.ran(1, &[ran(Outcome::Ok, "Finished\n")]);
        assert_eq!(
            checks.lines(),
            [("\u{2713} cargo test \u{b7} 41 passed".to_string(), false), ("\u{2713} cargo clippy".into(), false)],
            "its tool's counts, and nothing for one without"
        );
        assert_eq!(checks.card("review"), Some(Card::Said("\u{2713} 2 checks".into())));
        assert_eq!(checks.card("done"), None, "of another column: its card says nothing");
    }

    #[test]
    fn a_failure_is_said_in_coral_and_what_did_not_run_as_such() {
        let mut checks = Checks::started("done", at(0), &titles(&["cargo test", "gh pr create", "git push"]));
        checks.running(0, at(1));
        // In two repos: one failed, so it failed.
        checks.ran(0, &[ran(Outcome::Ok, PASSED), ran(Outcome::Failed(Some(101)), FAILED)]);
        checks.stopped();
        assert_eq!(
            checks.lines(),
            [
                ("\u{d7} cargo test \u{b7} 1 failed".to_string(), true),
                ("gh pr create \u{b7} not run".into(), false),
                ("git push \u{b7} not run".into(), false),
            ]
        );
        assert_eq!(checks.card("done"), Some(Card::Failed("\u{d7} cargo test failed".into())));
        assert_eq!(checks.card("review"), None, "where they ran, only");
        let mut cancelled = Checks::started("done", at(0), &titles(&["a", "b"]));
        cancelled.ran(0, &[ran(Outcome::Ok, "")]);
        cancelled.stopped();
        assert_eq!(cancelled.card("done"), Some(Card::Said("1 of 2 checks ran".into())));
        let mut one = Checks::started("done", at(0), &titles(&["a"]));
        one.ran(0, &[ran(Outcome::Ok, "")]);
        assert_eq!(one.card("done"), Some(Card::Said("\u{2713} 1 check".into())));
    }

    #[test]
    fn a_retry_runs_again_from_the_hook_that_failed() {
        let mut checks = Checks::started("done", at(0), &titles(&["build", "test", "push"]));
        checks.ran(0, &[ran(Outcome::Ok, "")]);
        checks.ran(1, &[ran(Outcome::Failed(Some(1)), "")]);
        checks.stopped();
        checks.retrying(1);
        let states: Vec<State> = checks.checks.iter().map(|check| check.state).collect();
        assert_eq!(states, [State::Passed, State::Waiting, State::Waiting]);
        assert_eq!(checks.checks[1].said, None, "what it said before is gone");
        assert_eq!(checks.card("done"), None, "no longer failed, nothing running yet");
        checks.running(1, at(40));
        assert_eq!(checks.card("done"), Some(Card::Running { hook: "test".into(), since: at(40) }));
    }

    #[test]
    fn a_move_a_hook_failed_says_so_on_the_card_of_the_column_it_went_back_to() {
        let mut checks = Checks::started("done", at(0), &titles(&["merge into main", "push"]));
        checks.ran(0, &[ran(Outcome::Failed(Some(1)), "")]);
        checks.stopped();
        checks.went_back("review");
        let failed = Some(Card::Failed("\u{d7} merge into main failed".into()));
        assert_eq!(checks.card("review"), failed, "where it went back to");
        assert_eq!(checks.card("todo"), None);
        let back = Checks::from_json(&Json::parse(&checks.to_json().to_string()).unwrap()).unwrap();
        assert_eq!(back, checks, "kept");
        // Retried: it moves to done again, its card there runs on.
        let mut retried = checks.clone();
        retried.retrying(0);
        assert_eq!(retried.card("review"), None, "no longer back in review");
        retried.running(0, at(9));
        assert_eq!(retried.card("done"), Some(Card::Running { hook: "merge into main".into(), since: at(9) }));
        // Moved on (anywhere, or to done anyway): the failure is said where they ran, only.
        assert!(checks.landed(), "changed, to be kept");
        assert_eq!(checks.card("review"), None);
        assert_eq!(checks.card("done"), failed);
        assert!(!checks.landed(), "once only");
    }

    #[test]
    fn a_run_stopped_mid_hook_runs_no_longer() {
        let mut checks = Checks::started("done", at(0), &titles(&["push"]));
        checks.running(0, at(2));
        checks.stopped();
        assert_eq!(checks.card("done"), Some(Card::Said("0 of 1 checks ran".into())));
    }

    #[test]
    fn when_they_ran_is_said_from_now() {
        let checks = Checks::started("review", at(0), &[]);
        assert_eq!(checks.when_words(at(6 * 60)), "ran when the task landed in review \u{b7} 6m ago");
        assert_eq!(checks.when_words(at(20)), "ran when the task landed in review \u{b7} now");
    }

    #[test]
    fn a_file_from_when_a_stopped_move_stayed_behind_is_read() {
        let old =
            r#"{"schema":1,"column":"done","at":5,"checks":[{"title":"push","state":"failed"}],"stayed_in":"review"}"#;
        let checks = Checks::from_json(&Json::parse(old).unwrap()).unwrap();
        assert_eq!(checks.card("done"), Some(Card::Failed("\u{d7} push failed".into())), "said where they ran");
        assert_eq!(checks.card("review"), None);
    }

    #[test]
    fn checks_round_trip_and_a_newer_file_is_left_alone() {
        let mut checks = Checks::started("review", at(1_796_000_000), &titles(&["cargo test", "lint"]));
        checks.ran(0, &[ran(Outcome::Ok, PASSED)]);
        checks.stopped();
        let back = Checks::from_json(&Json::parse(&checks.to_json().to_string()).unwrap()).unwrap();
        assert_eq!(back, checks);
        let newer = Json::parse(r#"{"schema":2}"#).unwrap();
        assert!(matches!(Checks::from_json(&newer), Err(StateFileError::Newer(2))));
    }

    #[test]
    fn every_task_s_checks_are_kept_in_the_vault_s_own_state() {
        let dir = std::env::temp_dir().join(format!("atl-checks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(load_all(&dir).0.is_empty(), "none yet");
        let task = TaskId::parse("pane-layout").unwrap();
        let checks = Checks::started("review", at(5), &titles(&["cargo test"]));
        save(&dir, &task, &checks).unwrap();
        // A name on two boards: its board's folder.
        let readme = TaskId::parse("infra/README").unwrap();
        save(&dir, &readme, &checks).unwrap();
        std::fs::write(dir.join(".atelier/checks/broken.json"), "{").unwrap();
        let (all, said) = load_all(&dir);
        // Read back by an app that is not running them: a run left half way ran no further.
        let mut interrupted = checks.clone();
        interrupted.stopped();
        assert_eq!(all.get(&task), Some(&interrupted), "never running forever");
        assert_eq!(all[&task].card("review"), Some(Card::Said("0 of 1 checks ran".into())));
        assert!(all.contains_key(&readme), "read from its board's folder");
        assert_eq!(said.len(), 1, "the broken one said: {said:?}");
        assert!(path(&dir, &task).is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
