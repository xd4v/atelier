//! The vault's auto-commit (decisions.md §12, `docs/plans/auto-commit.md`): what changed under
//! `boards/` (and `repos.yml`) found by git, said in a structured message, its agents' edits authored by them.
//! Pure here but for `pending` and `commit`, which run git (never prompting): off the UI thread.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::time::Duration;

use crate::git;
use crate::task::{Task, TaskId};

/// How long the vault holds still after a change before it is committed.
pub const COMMIT_SETTLE: Duration = Duration::from_secs(5);
/// The longest a burst that never settles waits for its commit.
pub const COMMIT_MAX_WAIT: Duration = Duration::from_secs(60);
/// What is committed: the boards, nothing else of the vault.
pub const BOARDS: &str = "boards";
/// And how each repo's copy is set up, which reaches every Mac as the boards do.
pub const REPOS: &str = crate::repos_file::FILE;
/// A write's temp file (`crate::fs::write_atomic`): never staged.
pub const TEMP_SUFFIX: &str = ".atelier-tmp";

/// How long to wait yet before committing, `since_first` the first change of a burst and
/// `since_last` its last: zero when due.
pub fn wait(since_first: Duration, since_last: Duration) -> Duration {
    crate::burst::wait(COMMIT_SETTLE, COMMIT_MAX_WAIT, since_first, since_last)
}

/// A file that changed, as `git status` says: its path in the vault, and where it came from when
/// it was renamed (a task moved to another board).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub path: String,
    pub from: Option<String>,
}

/// `git status --porcelain -z` (v1): each entry `XY path\0`, a rename's `XY new\0old\0`. Temp files
/// are left out.
pub fn parse_status(text: &str) -> Vec<Changed> {
    let mut fields = text.split('\0').filter(|field| !field.is_empty());
    let mut changed = Vec::new();
    while let Some(entry) = fields.next() {
        let (Some(codes), Some(path)) = (entry.get(..2), entry.get(3..)) else { continue };
        let from = codes.contains(['R', 'C']).then(|| fields.next()).flatten().map(String::from);
        if !path.ends_with(TEMP_SUFFIX) {
            changed.push(Changed { path: path.to_string(), from });
        }
    }
    changed
}

/// What a commit says of one file: the task it is (for the trailer), and its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub task: Option<TaskId>,
    pub words: String,
}

/// The line for `path` (relative to the vault), `before` as it was committed and `after` as it is
/// (`None`: not there): `pane-layout: review → done`, `drag-cards: created in todo`,
/// `fix-auth: deleted`, `fix-auth: title · decisions`, `board atelier: board.yml`. `from`: where
/// a task came from when it moved to another board.
pub fn describe(path: &str, from: Option<&str>, before: Option<&str>, after: Option<&str>) -> Line {
    let parts: Vec<&str> = path.split('/').collect();
    let (board, file) = match parts[..] {
        [BOARDS, board, file] => (board, file),
        _ => return Line { task: None, words: path.to_string() },
    };
    if file == "board.yml" {
        return Line { task: None, words: format!("board {board}: board.yml") };
    }
    let Some(task) = file.strip_suffix(".md").and_then(|stem| TaskId::parse(stem).ok()) else {
        return Line { task: None, words: path.to_string() };
    };
    let read = |raw: Option<&str>| raw.map(Task::from_raw);
    let (old, new) = (read(before), read(after));
    let what = match (before, after) {
        (None, Some(_)) => match new.as_ref().and_then(Task::status) {
            Some(status) => format!("created in {status}"),
            None => "created".into(),
        },
        (_, None) => "deleted".into(),
        _ if from.is_some_and(|from| from != path) => format!("moved to board {board}"),
        _ => match (old, new) {
            (Some(old), Some(new)) => changes(&old, &new).unwrap_or_else(|| "edited".into()),
            _ => "edited".into(),
        },
    };
    Line { task: Some(task.clone()), words: format!("{task}: {what}") }
}

/// What changed between two versions of a task: its status (`review → done`), its title, its
/// other fields by name, its sections by name. `None` when nothing can be named.
fn changes(old: &Task, new: &Task) -> Option<String> {
    let mut said = Vec::new();
    if old.status() != new.status() {
        let status = |task: &Task| task.status().unwrap_or(crate::vault::NO_STATUS).to_string();
        said.push(format!("{} \u{2192} {}", status(old), status(new)));
    }
    if old.title() != new.title() {
        said.push("title".into());
    }
    let mut keys: BTreeSet<&str> = old.fields().map(|(key, _)| key).collect();
    keys.extend(new.fields().map(|(key, _)| key));
    // In the order the new file has them, then those it lost.
    let mut ordered: Vec<&str> = new.fields().map(|(key, _)| key).collect();
    ordered.extend(old.fields().map(|(key, _)| key).filter(|key| new.field(key).is_none()));
    for key in ordered.into_iter().filter(|key| keys.contains(key) && *key != "status") {
        if old.field(key) != new.field(key) {
            said.push(key.to_string());
        }
    }
    // Every section either has, by name, in the order the new file has them, then those it lost; a
    // blank line moved is not an edit.
    let mut names: Vec<&str> = new.sections().map(|(name, _)| name).collect();
    names.extend(old.sections().map(|(name, _)| name).filter(|name| new.section_named(name).is_none()));
    for name in names {
        if old.section_named(name).map(str::trim_end) != new.section_named(name).map(str::trim_end) {
            said.push(name.to_lowercase());
        }
    }
    (!said.is_empty()).then(|| said.join(" \u{b7} "))
}

/// The commit's message: its subject, a line per file, a `Task-Id:` trailer per task.
pub fn message(lines: &[Line]) -> String {
    const SUBJECT: usize = 72;
    let joined = lines.iter().map(|line| line.words.as_str()).collect::<Vec<_>>().join("; ");
    let subject = if lines.len() == 1 || joined.chars().count() <= SUBJECT {
        joined
    } else {
        let tasks: Vec<String> =
            lines.iter().filter_map(|line| line.task.as_ref()).map(|task| task.to_string()).collect();
        let mut subject = format!("{} tasks: ", tasks.len());
        let mut named = 0;
        for task in &tasks {
            if subject.chars().count() + task.len() + ", \u{2026}".chars().count() > SUBJECT {
                break;
            }
            subject.push_str(task);
            subject.push_str(", ");
            named += 1;
        }
        if named < tasks.len() {
            subject.push('\u{2026}');
        } else {
            subject.truncate(subject.trim_end_matches(", ").len());
        }
        subject
    };
    let mut message = format!("{subject}\n");
    if lines.len() > 1 {
        message.push('\n');
        for line in lines {
            message.push_str(&line.words);
            message.push('\n');
        }
    }
    let mut tasks: Vec<&TaskId> = Vec::new();
    for task in lines.iter().filter_map(|line| line.task.as_ref()) {
        if !tasks.contains(&task) {
            tasks.push(task);
        }
    }
    if !tasks.is_empty() {
        message.push('\n');
        for task in tasks {
            message.push_str(&format!("Task-Id: {task}\n"));
        }
    }
    message
}

/// The changes split by author: an agent's files (`agents`: path to its harness's name) apart,
/// each harness its own commit, then yours (`None`). Each group in path order.
pub fn group(changed: &[Changed], agents: &HashMap<String, String>) -> Vec<(Option<String>, Vec<Changed>)> {
    let mut groups: Vec<(Option<String>, Vec<Changed>)> = Vec::new();
    let mut sorted = changed.to_vec();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    for change in sorted {
        let author = agents.get(&change.path).cloned();
        match groups.iter_mut().find(|(who, _)| *who == author) {
            Some((_, files)) => files.push(change),
            None => groups.push((author, vec![change])),
        }
    }
    // The agents' first, by name; yours last.
    groups.sort_by(|(a, _), (b, _)| (a.is_none(), a).cmp(&(b.is_none(), b)));
    groups
}

/// What waits to be committed under the vault's boards, each file with its line. `Err` with why
/// when the vault is not a repository, or git fails.
pub fn pending(vault: &Path) -> Result<Vec<(Changed, Line)>, String> {
    if git::run(vault, &["rev-parse", "--is-inside-work-tree"]).is_err() {
        return Err("the vault is not a git repository: its changes are not versioned".into());
    }
    let status =
        git::run_untrimmed(vault, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--", BOARDS, REPOS])?;
    let changed = parse_status(&status);
    // Each file as last committed, all in one git process however many changed.
    let specs: Vec<String> =
        changed.iter().map(|changed| format!("HEAD:{}", changed.from.as_deref().unwrap_or(&changed.path))).collect();
    let committed = git::show_many(vault, &specs)?;
    Ok(changed
        .into_iter()
        .zip(committed)
        .map(|(changed, before)| {
            let after = std::fs::read_to_string(vault.join(&changed.path)).ok();
            let line = describe(&changed.path, changed.from.as_deref(), before.as_deref(), after.as_deref());
            (changed, line)
        })
        .collect())
}

/// Commits `changes`: an agent's files (`agents`: path to its harness's name) its own commit,
/// authored by it with your email, then yours. Stops at the first that fails.
pub fn commit_all(vault: &Path, changes: &[(Changed, Line)], agents: &HashMap<String, String>) -> Result<(), String> {
    let changed: Vec<Changed> = changes.iter().map(|(changed, _)| changed.clone()).collect();
    let line_of = |changed: &Changed| changes.iter().find(|(c, _)| c == changed).map(|(_, line)| line.clone());
    for (author, files) in group(&changed, agents) {
        // A renamed file's old path goes too: its removal is part of the move.
        let mut paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        paths.extend(files.iter().filter_map(|file| file.from.as_deref()));
        let mut add = vec!["add", "-A", "--"];
        add.extend(&paths);
        git::run(vault, &add)?;
        let lines: Vec<Line> = files.iter().filter_map(line_of).collect();
        let message = message(&lines);
        let author = match author {
            Some(name) => {
                let email = git::run(vault, &["config", "user.email"]).unwrap_or_default();
                Some(format!("{name} <{email}>"))
            }
            None => None,
        };
        let mut commit = vec!["commit", "--quiet", "-m", &message];
        let author_flag = author.map(|author| format!("--author={author}"));
        commit.extend(author_flag.as_deref());
        commit.push("--");
        commit.extend(&paths);
        git::run(vault, &commit)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_is_committed_once_it_settles_or_has_waited_long_enough() {
        let s = Duration::from_secs;
        assert_eq!(wait(s(1), s(1)), s(4), "settling");
        assert_eq!(wait(s(30), s(5)), Duration::ZERO, "settled");
        assert_eq!(wait(s(58), s(1)), s(2), "the longest wait is near");
        assert_eq!(wait(s(60), s(0)), Duration::ZERO, "a burst that never settles");
    }

    #[test]
    fn git_status_is_read_renames_and_all_temp_files_left_out() {
        let text = " M boards/b/fix-auth.md\0?? boards/b/new.md\0 D boards/b/gone.md\0R  boards/c/moved.md\0boards/b/moved.md\0?? boards/b/.fix-auth.md.42-1.atelier-tmp\0";
        let changed = |path: &str, from: Option<&str>| Changed { path: path.into(), from: from.map(String::from) };
        assert_eq!(
            parse_status(text),
            [
                changed("boards/b/fix-auth.md", None),
                changed("boards/b/new.md", None),
                changed("boards/b/gone.md", None),
                changed("boards/c/moved.md", Some("boards/b/moved.md")),
            ]
        );
        assert!(parse_status("").is_empty());
    }

    const BEFORE: &str =
        "---\nstatus: review\nassignee: david\n---\n\n# Persist pane layout\n\n## Implementation\nIt saves.\n";

    fn id(name: &str) -> Option<TaskId> {
        TaskId::parse(name).ok()
    }

    #[test]
    fn a_task_s_line_says_what_happened_to_it() {
        let path = "boards/b/pane-layout.md";
        let moved = BEFORE.replace("status: review", "status: done");
        let line = |before: Option<&str>, after: Option<&str>| describe(path, None, before, after);
        assert_eq!(
            line(Some(BEFORE), Some(&moved)),
            Line { task: id("pane-layout"), words: "pane-layout: review \u{2192} done".into() }
        );
        assert_eq!(line(None, Some(BEFORE)).words, "pane-layout: created in review");
        assert_eq!(line(Some(BEFORE), None).words, "pane-layout: deleted");
        let asked = format!("{}\n## Open questions\n- Why?\n", moved);
        assert_eq!(
            line(Some(BEFORE), Some(&asked)).words,
            "pane-layout: review \u{2192} done \u{b7} open questions",
            "any section, by its name"
        );
        let edited = BEFORE
            .replace("# Persist pane layout", "# Persist the layout")
            .replace("assignee: david", "assignee: marie");
        assert_eq!(line(Some(BEFORE), Some(&edited)).words, "pane-layout: title \u{b7} assignee");
        let rewritten = BEFORE.replace("It saves.", "It saves on every change.");
        assert_eq!(line(Some(BEFORE), Some(&rewritten)).words, "pane-layout: implementation");
        let gone = BEFORE.replace("## Implementation\nIt saves.\n", "");
        assert_eq!(line(Some(BEFORE), Some(&gone)).words, "pane-layout: implementation", "one taken out too");
        assert_eq!(line(Some(BEFORE), Some(BEFORE)).words, "pane-layout: edited", "nothing to name");
        assert_eq!(
            line(Some(BEFORE), Some("---\nstatus: [\n")).words,
            "pane-layout: review \u{2192} no status \u{b7} title \u{b7} assignee \u{b7} implementation",
            "its frontmatter gone: what it says no more"
        );
    }

    #[test]
    fn other_files_of_the_boards_say_themselves() {
        assert_eq!(
            describe("boards/atelier/board.yml", None, Some("a"), Some("b")),
            Line { task: None, words: "board atelier: board.yml".into() }
        );
        assert_eq!(describe("boards/atelier/notes.txt", None, None, Some("x")).words, "boards/atelier/notes.txt");
        let moved = describe("boards/c/fix-auth.md", Some("boards/b/fix-auth.md"), Some(BEFORE), Some(BEFORE));
        assert_eq!(moved, Line { task: id("fix-auth"), words: "fix-auth: moved to board c".into() });
    }

    #[test]
    fn the_message_has_a_subject_a_line_per_file_and_a_trailer_per_task() {
        let line = |task: &str, words: &str| Line { task: id(task), words: words.into() };
        let one = message(&[line("pane-layout", "pane-layout: review \u{2192} done")]);
        assert_eq!(one, "pane-layout: review \u{2192} done\n\nTask-Id: pane-layout\n");
        let two = message(&[line("a", "a: todo \u{2192} doing"), line("b", "b: created in todo")]);
        assert_eq!(
            two,
            "a: todo \u{2192} doing; b: created in todo\n\na: todo \u{2192} doing\nb: created in todo\n\nTask-Id: a\nTask-Id: b\n"
        );
        let many: Vec<Line> =
            (0..20).map(|n| line(&format!("task-{n}"), &format!("task-{n}: todo \u{2192} doing"))).collect();
        let subject = message(&many).lines().next().unwrap().to_string();
        assert!(subject.starts_with("20 tasks: task-0, task-1, ") && subject.ends_with(", \u{2026}"), "{subject}");
        assert!(subject.chars().count() <= 72, "as many as fit: {subject}");
        let board = message(&[Line { task: None, words: "board b: board.yml".into() }]);
        assert_eq!(board, "board b: board.yml\n", "no task, no trailer");
    }

    #[test]
    fn an_agent_s_files_are_committed_apart_by_their_harness() {
        let changed = |path: &str| Changed { path: path.into(), from: None };
        let all = [changed("boards/b/a.md"), changed("boards/b/b.md"), changed("boards/b/c.md")];
        let agents = HashMap::from([("boards/b/b.md".to_string(), "Claude Code".to_string())]);
        assert_eq!(
            group(&all, &agents),
            [
                (Some("Claude Code".to_string()), vec![changed("boards/b/b.md")]),
                (None, vec![changed("boards/b/a.md"), changed("boards/b/c.md")]),
            ]
        );
        assert_eq!(group(&all[..1], &HashMap::new()), [(None, vec![changed("boards/b/a.md")])]);
        assert!(group(&[], &agents).is_empty());
    }
}
