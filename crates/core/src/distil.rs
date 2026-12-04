//! Distilling a task's command log into its `## Commands` (decisions.md §8, `docs/plans/sign-off.md`
//! section 3): the commands that mattered, each once with how its last run ended, effects every
//! time, in the order the work went. Pure: the rules every task file carries.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime};

use crate::command_log::{Entry, Source};

/// The most lines `## Commands` holds.
pub const MAX_LINES: usize = 12;

/// Programs that look, move or edit: they say nothing about the work.
const NOISE: &[&str] = &[
    "cd", "ls", "ll", "la", "pwd", "cat", "less", "more", "head", "tail", "bat", "grep", "rg", "ag", "fd", "find",
    "tree", "file", "wc", "which", "type", "echo", "printf", "clear", "reset", "history", "man", "open", "code", "vim",
    "nvim", "vi", "nano", "emacs", "true",
];

/// Git's own looking and bookkeeping: what was committed shows in the changes, not here.
const GIT_NOISE: &[&str] = &[
    "status", "diff", "log", "show", "branch", "fetch", "blame", "reflog", "stash", "add", "commit", "checkout",
    "switch", "restore",
];

/// Words that make a command an effect, kept every time it ran: it changed something.
const EFFECTS: &[&str] = &["migrate", "deploy", "publish", "release", "apply"];

/// One line of `## Commands`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub command: String,
    /// `None`: nobody said how it ended.
    pub exit: Option<i32>,
    /// What its tool said of it (`41 passed`), when it said.
    pub result: Option<String>,
    pub ended: SystemTime,
}

/// A command as it counts: whitespace collapsed, a leading `cd <dir> &&` dropped.
pub fn key(command: &str) -> String {
    let collapsed = command.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut parts: Vec<&str> = collapsed.split("&&").map(str::trim).collect();
    while parts.len() > 1 && program(parts[0]) == Some("cd") {
        parts.remove(0);
    }
    parts.join(" && ")
}

/// The program a command runs: its first word, past `sudo`, `time` and `NAME=value` settings.
pub fn program(command: &str) -> Option<&str> {
    words(command).next()
}

/// A command's words from its program on, past `sudo`, `time` and `NAME=value` settings.
fn words(command: &str) -> impl Iterator<Item = &str> {
    let setting = |word: &str| {
        word.split_once('=')
            .is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    };
    command.split_whitespace().skip_while(move |word| matches!(*word, "sudo" | "time") || setting(word))
}

/// What a git command does: its first word after `git` that is not an option.
fn git_subcommand(command: &str) -> Option<&str> {
    let mut words = words(command);
    (words.next() == Some("git")).then(|| words.find(|word| !word.starts_with('-'))).flatten()
}

/// Whether a command only looks, moves or edits.
pub fn is_noise(command: &str) -> bool {
    let command = key(command);
    match program(&command) {
        Some("git") => git_subcommand(&command).is_some_and(|sub| GIT_NOISE.contains(&sub)),
        Some(program) => NOISE.contains(&program),
        None => true,
    }
}

/// Whether a command changed something beyond the code: a migration, a deploy, a publish, a push.
pub fn is_effect(command: &str) -> bool {
    if git_subcommand(command) == Some("push") {
        return true;
    }
    // Its words, options aside (`--release` is how a build is made, not a release), split on
    // what joins them (`deploy:prod`, `db-migrate`).
    let parts = words(command).filter(|word| !word.starts_with('-'));
    parts
        .flat_map(|word| word.split(|c: char| !c.is_ascii_alphanumeric()))
        .any(|part| EFFECTS.iter().any(|effect| part.eq_ignore_ascii_case(effect)))
}

/// The log's commands that mattered, each once with its last run (effects every run), oldest
/// first, at most `MAX_LINES` (the oldest that are not effects go first).
pub fn distil(entries: &[Entry]) -> Vec<Line> {
    let mut lines: Vec<(Line, bool)> = Vec::new();
    let mut last: HashMap<String, usize> = HashMap::new();
    for entry in entries {
        let command = key(&entry.command);
        if is_noise(&command) {
            continue;
        }
        let line = Line { command: command.clone(), exit: entry.exit, result: entry.result.clone(), ended: entry.at };
        let effect = is_effect(&command);
        match last.get(&command).filter(|_| !effect) {
            Some(&at) => lines[at] = (line, false),
            None => {
                if !effect {
                    last.insert(command, lines.len());
                }
                lines.push((line, effect));
            }
        }
    }
    lines.sort_by_key(|(line, _)| line.ended);
    // Over the bound: the oldest that are not effects go first, then the oldest.
    while lines.len() > MAX_LINES {
        let oldest = lines.iter().position(|(_, effect)| !effect).unwrap_or(0);
        lines.remove(oldest);
    }
    lines.into_iter().map(|(line, _)| line).collect()
}

/// A line as `## Commands` writes it: ``- `cargo test` · ok · 41 passed``.
pub fn line_text(line: &Line) -> String {
    // Code that holds a backquote is fenced with two.
    let command = match line.command.contains('`') {
        true => format!("`` {} ``", line.command),
        false => format!("`{}`", line.command),
    };
    format!("- {command} \u{b7} {}", outcome(line))
}

/// How a line's run went, as its line and the sign-off screen say it: `ok · 41 passed`,
/// `failed · exit 101`, `ran`.
pub fn outcome(line: &Line) -> String {
    let outcome = match line.exit {
        Some(0) => "ok".to_string(),
        Some(exit) => format!("failed \u{b7} exit {exit}"),
        None => "ran".to_string(),
    };
    let result = line.result.as_ref().map(|result| format!(" \u{b7} {result}")).unwrap_or_default();
    format!("{outcome}{result}")
}

/// The whole `## Commands` section's text, a line each.
pub fn section(lines: &[Line]) -> String {
    lines.iter().map(line_text).collect::<Vec<_>>().join("\n")
}

/// What the whole log says, under the commands: `48 commands · 2 agents · 1h 12m`.
pub fn counts(entries: &[Entry]) -> String {
    let plural = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    let Some(first) = entries.iter().map(|entry| entry.at.checked_sub(entry.duration).unwrap_or(entry.at)).min() else {
        return "no commands".into();
    };
    let last = entries.iter().map(|entry| entry.at).max().unwrap_or(first);
    let agents: HashSet<_> =
        entries.iter().filter(|entry| entry.source == Source::Agent).map(|entry| entry.pane).collect();
    let mut said = vec![plural(entries.len(), "command")];
    if !agents.is_empty() {
        said.push(plural(agents.len(), "agent"));
    }
    said.push(span(last.duration_since(first).unwrap_or_default()));
    said.join(" \u{b7} ")
}

/// How long the work went, coarsely: `30s`, `48m`, `1h 12m`.
fn span(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        _ => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::PaneId;

    const T0: u64 = 1_800_000_000;

    /// An entry that ended `at` seconds in, after running `seconds`.
    fn ran(command: &str, exit: Option<i32>, at: u64, seconds: u64) -> Entry {
        Entry {
            at: SystemTime::UNIX_EPOCH + Duration::from_secs(T0 + at),
            pane: PaneId(1),
            source: Source::Agent,
            command: command.into(),
            cwd: None,
            exit,
            duration: Duration::from_secs(seconds),
            sha_before: None,
            sha_after: None,
            result: None,
        }
    }

    fn commands(lines: &[Line]) -> Vec<String> {
        lines.iter().map(line_text).collect()
    }

    #[test]
    fn a_command_is_its_text_without_a_leading_cd() {
        assert_eq!(key("  cargo   test\t space::layout "), "cargo test space::layout");
        assert_eq!(key("cd crates/core && cargo test"), "cargo test");
        assert_eq!(key("cd ../x&&cd y && make"), "make");
        assert_eq!(key("cd crates"), "cd crates", "a cd alone stays what it is (and is noise)");
    }

    #[test]
    fn the_program_is_past_sudo_time_and_settings() {
        assert_eq!(program("cargo test"), Some("cargo"));
        assert_eq!(program("RUST_LOG=debug  time sudo ./run.sh x"), Some("./run.sh"));
        assert_eq!(program("FOO=1"), None);
        assert_eq!(program(""), None);
    }

    #[test]
    fn looking_moving_and_editing_are_noise_and_effects_are_kept() {
        for noise in ["ls -la", "cat Cargo.toml | head", "rg TODO crates", "git status", "git diff --stat", "vim x.rs"]
        {
            assert!(is_noise(noise), "{noise}");
        }
        for work in ["cargo test", "git push origin task/x", "make", "npm run build", "./gradlew check"] {
            assert!(!is_noise(work), "{work}");
        }
        for effect in ["sqlx migrate run", "npm run deploy:prod", "cargo publish", "terraform apply", "git push"] {
            assert!(is_effect(effect), "{effect}");
        }
        for not in ["cargo test", "git pull", "cargo build --release-x", "applying"] {
            assert!(!is_effect(not), "{not}");
        }
    }

    #[test]
    fn each_command_once_with_its_last_run_in_the_order_the_work_went() {
        let log = [
            ran("cargo test space::layout", Some(101), 10, 6),
            ran("ls crates", Some(0), 11, 0),
            ran("cargo test space::layout", Some(0), 20, 5),
            ran("cargo test", Some(101), 30, 40),
            ran("cd crates/app &&  cargo  clippy", Some(0), 35, 20),
            ran("cargo test", Some(0), 50, 41),
            ran("git status", Some(0), 51, 0),
        ];
        assert_eq!(
            commands(&distil(&log)),
            ["- `cargo test space::layout` \u{b7} ok", "- `cargo clippy` \u{b7} ok", "- `cargo test` \u{b7} ok",],
            "failed then passed reads ok; noise is gone"
        );
    }

    #[test]
    fn a_last_run_that_failed_says_so_and_one_nobody_ended_says_ran() {
        let log =
            [ran("cargo test", Some(0), 10, 4), ran("cargo test", Some(101), 20, 4), ran("pnpm build", None, 30, 9)];
        assert_eq!(
            commands(&distil(&log)),
            ["- `cargo test` \u{b7} failed \u{b7} exit 101", "- `pnpm build` \u{b7} ran"]
        );
    }

    #[test]
    fn effects_are_kept_every_time_they_ran() {
        let log = [
            ran("sqlx migrate run", Some(0), 10, 2),
            ran("cargo test", Some(0), 20, 4),
            ran("sqlx migrate run", Some(0), 30, 2),
            ran("git push origin task/x", Some(0), 40, 3),
        ];
        assert_eq!(
            commands(&distil(&log)),
            [
                "- `sqlx migrate run` \u{b7} ok",
                "- `cargo test` \u{b7} ok",
                "- `sqlx migrate run` \u{b7} ok",
                "- `git push origin task/x` \u{b7} ok",
            ]
        );
    }

    #[test]
    fn a_long_log_keeps_its_effects_and_its_latest_lines() {
        let mut log = vec![ran("sqlx migrate run", Some(0), 1, 1)];
        log.extend((0..20).map(|i| ran(&format!("cargo test case_{i}"), Some(0), 10 + i, 1)));
        let lines = distil(&log);
        assert_eq!(lines.len(), MAX_LINES);
        assert_eq!(line_text(&lines[0]), "- `sqlx migrate run` \u{b7} ok", "an effect stays, first as it ran");
        assert_eq!(line_text(&lines[MAX_LINES - 1]), "- `cargo test case_19` \u{b7} ok");
        assert_eq!(line_text(&lines[1]), "- `cargo test case_9` \u{b7} ok", "the oldest others went");
    }

    #[test]
    fn a_tool_s_result_follows_its_outcome_from_the_run_kept() {
        let failed = Entry { result: Some("40 passed, 1 failed".into()), ..ran("cargo test", Some(101), 1, 1) };
        let passed = Entry { result: Some("41 passed".into()), ..ran("cargo test", Some(0), 2, 1) };
        assert_eq!(commands(&distil(&[failed, passed])), ["- `cargo test` \u{b7} ok \u{b7} 41 passed"]);
    }

    #[test]
    fn the_counts_say_commands_agents_and_the_span_of_the_work() {
        let mut log = vec![ran("cargo test", Some(0), 600, 30), ran("ls", Some(0), 700, 0)];
        log.push(Entry { pane: PaneId(2), ..ran("make", Some(0), 4920, 10) });
        log.push(Entry { pane: PaneId(3), source: Source::Shell, ..ran("make", Some(0), 4930, 10) });
        // From the first start (570 s in) to the last end (4930 s in): 1h 12m.
        assert_eq!(counts(&log), "4 commands \u{b7} 2 agents \u{b7} 1h 12m");
        let yours = Entry { source: Source::Shell, ..ran("make", Some(0), 100, 90) };
        assert_eq!(counts(&[yours]), "1 command \u{b7} 1m", "no agent, none said");
        assert_eq!(counts(&[]), "no commands");
    }
}
