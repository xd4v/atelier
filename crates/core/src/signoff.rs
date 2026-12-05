//! Sign-off (decisions.md §9, `atelier-sign-off`, `docs/plans/sign-off.md`): what its screen says
//! of a task, its hooks as they run, and the one write that signs it. Pure.

use std::time::Duration;

use crate::hooks::{Outcome, Step};
use crate::task::{EditError, Section, Task};

/// The task's summary: its work log's last entry, as the agent wrote it moving it to review.
pub fn summary(task: &Task) -> Option<String> {
    let log = task.section(Section::WorkLog)?;
    log.lines().rev().find(|line| !line.trim().is_empty()).map(undated)
}

/// A section's line without its bullet and its date: `- 2026-12-02: text` is `text`.
fn undated(line: &str) -> String {
    let line = line.trim();
    let line = line.strip_prefix("- ").unwrap_or(line);
    let dated = line.get(..10).is_some_and(|date| {
        date.bytes().enumerate().all(|(at, b)| if at == 4 || at == 7 { b == b'-' } else { b.is_ascii_digit() })
    });
    match dated.then(|| line[10..].strip_prefix(": ")).flatten() {
        Some(rest) => rest.to_string(),
        None => line.to_string(),
    }
}

/// The task's decisions, each without its date.
pub fn decisions(task: &Task) -> Vec<String> {
    let section = task.section(Section::Decisions).unwrap_or_default();
    section.lines().filter(|line| !line.trim().is_empty()).map(undated).collect()
}

/// What the header says after `Ready to sign off`: `review · Claude Code finished 6m ago`, the
/// agent named by its harness when one finished, `ago` how long since.
pub fn ready_words(harness: Option<&str>, ago: Option<Duration>) -> String {
    let when = ago.map(crate::date::ago);
    let who = harness.map(|name| crate::agents::Harness::parse(name).map_or(name, |known| known.title()));
    let said = match (who, when) {
        (Some(who), Some(when)) => Some(format!("{who} finished {when}")),
        (Some(who), None) => Some(format!("{who} finished")),
        (None, when) => when,
    };
    said.map_or_else(|| "review".to_string(), |said| format!("review \u{b7} {said}"))
}

/// A hook on the screen: planned, running, or how it went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookState {
    Planned,
    Running(Duration),
    Ran(Outcome, Duration),
}

/// What a hook's row says at its right (a planned one shows its number instead):
/// `running · 4s`, `ok · 2.1s`, `failed · exit 101 · 6.2s`, `not run`.
pub fn hook_words(state: &HookState) -> String {
    let took = |duration: &Duration| crate::date::clock(*duration);
    match state {
        HookState::Planned => String::new(),
        HookState::Running(elapsed) => format!("running \u{b7} {}", crate::date::short(*elapsed)),
        HookState::Ran(Outcome::Ok, duration) => format!("ok \u{b7} {}", took(duration)),
        HookState::Ran(Outcome::Failed(Some(exit)), duration) => {
            format!("failed \u{b7} exit {exit} \u{b7} {}", took(duration))
        }
        HookState::Ran(Outcome::Failed(None), duration) => format!("failed \u{b7} {}", took(duration)),
        HookState::Ran(Outcome::TimedOut, _) => {
            format!("stopped after {} minutes", crate::hooks::TIMEOUT.as_secs() / 60)
        }
        HookState::Ran(Outcome::NotStarted(why), _) => format!("could not start: {why}"),
        HookState::Ran(Outcome::NotRun, _) => "not run".into(),
    }
}

/// A hook's name on its row: its command, and its repo when the task has several.
pub fn hook_label(step: &Step, several: bool) -> String {
    match (&step.place.repo, several) {
        (Some(repo), true) => format!("{} \u{b7} {repo}", step.command),
        _ => step.command.clone(),
    }
}

/// A changed file's folder and name, as its row says them: the folder in the secondary tone
/// (`crates/app/src/`), the name in the primary (`new_task.rs`).
pub fn file_parts(path: &str) -> (&str, &str) {
    let at = path.rfind('/').map_or(0, |at| at + 1);
    path.split_at(at)
}

/// What a changed file's row says at its right: its counts (`+12 −1`), `image` for a picture
/// git counts as binary, `binary` for anything else it does.
pub fn file_words(file: &crate::changes::FileChange) -> String {
    const PICTURES: [&str; 9] = ["png", "jpg", "jpeg", "gif", "webp", "ico", "bmp", "tiff", "heic"];
    if file.added.is_none() || file.removed.is_none() {
        let extension = file.path.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase());
        let picture = extension.is_some_and(|extension| PICTURES.contains(&extension.as_str()));
        return if picture { "image".into() } else { "binary".into() };
    }
    crate::changes::counts_words(file.added, file.removed)
}

/// A hook's line, numbered as it runs: `1 · merge into main` (its name), else its command, and
/// its repo among several.
pub fn hook_title(step: &Step, number: usize, several: bool) -> String {
    let said = step.name.as_deref().unwrap_or(&step.command);
    match (&step.place.repo, several) {
        (Some(repo), true) => format!("{number} \u{b7} {said} \u{b7} {repo}"),
        _ => format!("{number} \u{b7} {said}"),
    }
}

/// The hook that stopped the sign-off, if one did: where Retry hooks starts again.
pub fn stopped_at(states: &[HookState]) -> Option<usize> {
    states.iter().position(
        |state| matches!(state, HookState::Ran(outcome, _) if !matches!(outcome, Outcome::Ok | Outcome::NotRun)),
    )
}

/// What the header says when a hook stopped the sign-off: `cargo test failed`.
pub fn stopped_words(label: &str, outcome: &Outcome) -> String {
    match outcome {
        Outcome::TimedOut => format!("{label} was stopped after {} minutes", crate::hooks::TIMEOUT.as_secs() / 60),
        Outcome::NotStarted(_) => format!("{label} could not start"),
        _ => format!("{label} failed"),
    }
}

/// Signs the task: its `## Commands` written whole (`commands`, through redaction again) and its
/// status moved to `done`, the board's last column. One edit of the file, written once.
pub fn sign(task: &mut Task, commands: &str, done: &str) -> Result<(), EditError> {
    task.write_section(Section::Commands, &crate::redact::redact(commands))?;
    task.set_status(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::Place;

    const TASK: &str = "---\nstatus: review # nearly\nassignee: david\n---\n\n# Persist pane layout\n\n## Spec\nKeep it.\n\n## Work log\n- 2026-12-02: started, explored the layout code\n- 2026-12-04: Pane layout now saves on every change and comes back when the task is reopened.\n\n## Decisions\n- 2026-12-02: Save on every change, not on close\n- 2026-12-03: Store sizes as ratios, not pixels\nSkip saving scrollback: size and secrets\n\n## Notes\nmine\n";

    fn task() -> Task {
        Task::from_raw(TASK).unwrap()
    }

    #[test]
    fn the_summary_is_the_work_log_s_last_entry_and_decisions_lose_their_dates() {
        assert_eq!(
            summary(&task()).as_deref(),
            Some("Pane layout now saves on every change and comes back when the task is reopened.")
        );
        assert_eq!(
            decisions(&task()),
            [
                "Save on every change, not on close",
                "Store sizes as ratios, not pixels",
                "Skip saving scrollback: size and secrets"
            ]
        );
        let bare = Task::from_raw("---\nstatus: review\n---\n# T\n").unwrap();
        assert_eq!((summary(&bare), decisions(&bare)), (None, Vec::<String>::new()));
    }

    #[test]
    fn the_header_names_who_finished_and_when() {
        let six = Some(Duration::from_secs(6 * 60));
        assert_eq!(ready_words(Some("claude"), six), "review \u{b7} Claude Code finished 6m ago");
        assert_eq!(ready_words(Some("aider"), six), "review \u{b7} aider finished 6m ago");
        assert_eq!(ready_words(None, six), "review \u{b7} 6m ago");
        assert_eq!(ready_words(None, None), "review");
    }

    #[test]
    fn a_hook_s_row_says_how_it_goes() {
        let secs = |s: f64| Duration::from_millis((s * 1000.0).round() as u64);
        assert_eq!(hook_words(&HookState::Planned), "");
        assert_eq!(hook_words(&HookState::Running(secs(4.6))), "running \u{b7} 4s");
        assert_eq!(hook_words(&HookState::Ran(Outcome::Ok, secs(2.15))), "ok \u{b7} 2.1s");
        assert_eq!(
            hook_words(&HookState::Ran(Outcome::Failed(Some(101)), secs(6.2))),
            "failed \u{b7} exit 101 \u{b7} 6.2s"
        );
        assert_eq!(hook_words(&HookState::Ran(Outcome::Failed(None), secs(6.2))), "failed \u{b7} 6.2s");
        assert_eq!(hook_words(&HookState::Ran(Outcome::TimedOut, secs(600.))), "stopped after 10 minutes");
        assert_eq!(
            hook_words(&HookState::Ran(Outcome::NotStarted("no shell".into()), secs(0.))),
            "could not start: no shell"
        );
        assert_eq!(hook_words(&HookState::Ran(Outcome::NotRun, secs(0.))), "not run");
    }

    #[test]
    fn a_changed_file_says_its_folder_its_name_and_what_changed() {
        assert_eq!(file_parts("crates/app/src/new_task.rs"), ("crates/app/src/", "new_task.rs"));
        assert_eq!(file_parts("README.md"), ("", "README.md"));
        let file = |path: &str, added, removed| crate::changes::FileChange { path: path.into(), added, removed };
        assert_eq!(file_words(&file("a.rs", Some(12), Some(1))), "+12 \u{2212}1");
        assert_eq!(file_words(&file("shot.PNG", None, None)), "image");
        assert_eq!(file_words(&file("tool.bin", None, None)), "binary");
    }

    #[test]
    fn a_hook_s_title_is_its_number_and_its_name_else_its_command() {
        let place = Place { dir: "/w/api".into(), repo: Some("api".into()) };
        let named = Step { command: "git push".into(), name: Some("push".into()), place: place.clone() };
        assert_eq!(hook_title(&named, 2, false), "2 \u{b7} push");
        assert_eq!(hook_title(&named, 2, true), "2 \u{b7} push \u{b7} api");
        let plain = Step { name: None, ..named };
        assert_eq!(hook_title(&plain, 1, false), "1 \u{b7} git push");
    }

    #[test]
    fn a_hook_is_named_by_its_command_and_its_repo_among_several() {
        let step = Step {
            command: "cargo test".into(),
            name: None,
            place: Place { dir: "/w/api".into(), repo: Some("api".into()) },
        };
        assert_eq!(hook_label(&step, false), "cargo test");
        assert_eq!(hook_label(&step, true), "cargo test \u{b7} api");
        let folder = Step { place: Place { dir: "/w".into(), repo: None }, ..step };
        assert_eq!(hook_label(&folder, true), "cargo test");
    }

    #[test]
    fn the_hook_that_stopped_it_is_where_retry_starts_and_the_header_says_it() {
        let ok = HookState::Ran(Outcome::Ok, Duration::ZERO);
        let failed = HookState::Ran(Outcome::Failed(Some(101)), Duration::ZERO);
        let not_run = HookState::Ran(Outcome::NotRun, Duration::ZERO);
        assert_eq!(stopped_at(&[ok.clone(), failed, not_run]), Some(1));
        assert_eq!(stopped_at(&[ok.clone(), ok]), None);
        assert_eq!(stopped_at(&[HookState::Planned]), None);
        assert_eq!(stopped_words("cargo test", &Outcome::Failed(Some(101))), "cargo test failed");
        assert_eq!(stopped_words("cargo test", &Outcome::TimedOut), "cargo test was stopped after 10 minutes");
        assert_eq!(stopped_words("gh pr create", &Outcome::NotStarted("no gh".into())), "gh pr create could not start");
    }

    #[test]
    fn signing_writes_the_commands_and_the_status_and_nothing_else() {
        let mut task = task();
        let commands = "- `cargo test` \u{b7} ok \u{b7} 41 passed\n- `export TOKEN=ghp_0123456789abcdefghij0123456789abcdef` \u{b7} ok";
        sign(&mut task, commands, "done").unwrap();
        assert_eq!(task.status(), Some("done"));
        let written = task.section(Section::Commands).unwrap();
        assert!(written.contains("- `cargo test` \u{b7} ok \u{b7} 41 passed"), "{written}");
        assert!(!written.contains("ghp_0123"), "redacted again: {written}");
        // The rest of the file as it was: the status line's comment, the notes, the decisions.
        let raw = task.to_raw();
        // (The comment keeps its column, as every status edit leaves it.)
        assert!(raw.contains("status: done   # nearly") && raw.contains("## Notes\nmine\n"), "{raw}");
        assert!(raw.contains("- 2026-12-03: Store sizes as ratios, not pixels"));
    }
}
