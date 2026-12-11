//! What `oyez` and the MCP server say of a vault: aligned text for people, JSON for scripts and
//! agents (`oyez --json`, every MCP tool).

use std::path::Path;

use crate::json::Json;
use crate::task::{Task, TaskId};
use crate::vault::{Board, TaskSummary, Vault};

pub fn boards(vault: &Vault, json: bool) -> String {
    if json {
        let boards = vault.boards().map(|board| {
            let columns = column_counts(board)
                .into_iter()
                .map(|(name, count)| Json::object([("name", Json::str(name)), ("tasks", Json::Int(count as i64))]));
            Json::object([
                ("name", Json::str(board.name())),
                ("tasks", Json::Int(board.tasks().count() as i64)),
                ("columns", Json::Array(columns.collect())),
            ])
        });
        return format!("{}\n", Json::Array(boards.collect()));
    }
    if vault.boards().next().is_none() {
        return "no boards yet: oyez board new <name>\n".to_string();
    }
    let rows: Vec<(String, String, String)> = vault
        .boards()
        .map(|board| {
            let count = board.tasks().count();
            let columns: Vec<String> =
                column_counts(board).into_iter().map(|(name, count)| format!("{name} {count}")).collect();
            (board.name().to_string(), crate::words::count(count, "task"), columns.join(" · "))
        })
        .collect();
    let name_width = rows.iter().map(|r| r.0.len()).max().unwrap_or(0);
    let count_width = rows.iter().map(|r| r.1.len()).max().unwrap_or(0);
    rows.iter().map(|(name, count, columns)| format!("{name:name_width$}  {count:count_width$}  {columns}\n")).collect()
}

/// A column's name and the tasks shown in it.
type Column<'a> = (&'a str, Vec<&'a TaskSummary>);

/// The tasks of every board, or of one; `None` if that board does not exist.
pub fn tasks(vault: &Vault, board: Option<&str>, status: Option<&str>, json: bool) -> Option<String> {
    let boards: Vec<&Board> = match board {
        Some(name) => vec![vault.board(name)?],
        None => vault.boards().collect(),
    };
    // Every board's columns in order, each with its tasks, filtered by status.
    let listing: Vec<(&Board, Vec<Column>)> = boards
        .into_iter()
        .map(|board| {
            let columns = board
                .shown_columns()
                .into_iter()
                .filter(|column| status.is_none_or(|s| s == *column))
                .map(|column| (column, board.tasks().filter(|t| board.column_of(t) == column).collect()))
                .collect();
            (board, columns)
        })
        .collect();

    if json {
        let records = listing.iter().flat_map(|(board, columns)| {
            columns.iter().flat_map(move |(column, tasks)| {
                tasks.iter().map(move |task| {
                    Json::object([
                        ("id", Json::str(task.id.as_str())),
                        ("board", Json::str(board.name())),
                        ("column", Json::str(*column)),
                        ("status", Json::opt_str(task.status.as_deref())),
                        ("title", Json::opt_str(task.title.as_deref())),
                        ("assignee", Json::opt_str(task.assignee.as_deref())),
                        ("tags", Json::strs(task.tags.iter().map(String::as_str))),
                    ])
                })
            })
        });
        return Some(format!("{}\n", Json::Array(records.collect())));
    }

    let id_width = listing
        .iter()
        .flat_map(|(_, columns)| columns.iter().flat_map(|(_, tasks)| tasks.iter().map(|t| t.id.as_str().len())))
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for (board, columns) in &listing {
        out.push_str(&format!("{}\n", board.name()));
        for (column, tasks) in columns {
            out.push_str(&format!("  {column} {}\n", tasks.len()));
            for task in tasks {
                let title = task.title.as_deref().unwrap_or("(no title)");
                let line = format!("    {:id_width$}  {title}", task.id.as_str());
                match &task.assignee {
                    Some(who) => out.push_str(&format!("{line}  {who}\n")),
                    None => out.push_str(&format!("{line}\n")),
                }
            }
        }
    }
    Some(out)
}

pub fn task(board: &str, id: &TaskId, path: &Path, task: &Task, json: bool) -> String {
    if !json {
        return task.to_raw().to_string();
    }
    format!("{}\n", task_json(board, id, path, task))
}

/// A task file's path, alone on its line: `claude "$(oyez task path)"`.
pub fn task_path(path: &Path, json: bool) -> String {
    if json {
        return format!("{}\n", Json::object([("path", Json::str(path.to_string_lossy()))]));
    }
    format!("{}\n", path.display())
}

/// One section's text as written, its blank lines at the end dropped: a hook's
/// `--body "$(oyez task section Implementation)"`.
pub fn section(name: &str, text: &str, json: bool) -> String {
    let text = text.trim_end();
    if json {
        return format!("{}\n", Json::object([("section", Json::str(name)), ("text", Json::str(text))]));
    }
    if text.is_empty() { String::new() } else { format!("{text}\n") }
}

pub fn created_board(name: &str, columns: &[String], path: &Path, json: bool) -> String {
    if json {
        let fields = [
            ("name", Json::str(name)),
            ("path", Json::str(path.to_string_lossy())),
            ("columns", Json::strs(columns.iter().map(String::as_str))),
        ];
        return format!("{}\n", Json::object(fields));
    }
    format!("created board {name}: {}\n", columns.join(" · "))
}

/// The most characters a task's title reads whole in: on a board card's two lines, and in a Go to
/// row beside its board and column (David, 7 December 2026). Agents are told; longer is cut.
pub const TITLE_MOST: usize = 40;

/// What to say of a title longer than `TITLE_MOST`: it is kept, and cut where it shows.
pub fn long_title(title: &str) -> Option<String> {
    let count = title.trim().chars().count();
    (count > TITLE_MOST).then(|| {
        format!(
            "its title is {count} characters: past {TITLE_MOST} it is cut on the board and in Go to, so a shorter one, \
             concise but precise, reads whole"
        )
    })
}

/// What to say of task `id` made in no repo, in a vault that has repos (`code`): opening it makes
/// no copy, and how to give it its repos. A vault without code never hears it.
pub fn in_no_repo(id: &TaskId, repos: &[&str], code: bool) -> Option<String> {
    (repos.is_empty() && code).then(|| {
        format!(
            "it works in no repo, so opening it makes no copy: set its repos with update_task (fields: repos) or \
             oyez task edit {id} --set repos=[github.com/owner/name]"
        )
    })
}

/// A task made: where, the repos it works in and its branch, and anything to say of it.
pub fn created_task(
    board: &str,
    id: &TaskId,
    status: &str,
    path: &Path,
    repos: &[&str],
    note: Option<&str>,
    json: bool,
) -> String {
    let branch = id.branch();
    if json {
        let fields = [
            ("id", Json::str(id.as_str())),
            ("board", Json::str(board)),
            ("status", Json::str(status)),
            ("path", Json::str(path.to_string_lossy())),
            ("repos", Json::strs(repos.iter().copied())),
            ("branch", Json::str(&branch)),
        ];
        let note = note.map(|note| ("note", Json::str(note)));
        return format!("{}\n", Json::object(fields.into_iter().chain(note)));
    }
    let works = match repos {
        [] => String::new(),
        repos => format!("works in {} on {branch}\n", repos.join(", ")),
    };
    let note = note.map(|note| format!("{note}\n")).unwrap_or_default();
    format!("created {id} in {board} ({status}): {}\n{works}{note}", path.display())
}

/// After a move or an edit: one line for people, the task's new state for scripts.
pub fn changed(verb: &str, board: &str, id: &TaskId, path: &Path, task: &Task, json: bool) -> String {
    changed_saying(verb, board, id, path, task, None, json)
}

/// `changed`, and something to say of it (`note`, as when a task is created).
pub fn changed_saying(
    verb: &str,
    board: &str,
    id: &TaskId,
    path: &Path,
    task: &Task,
    note: Option<&str>,
    json: bool,
) -> String {
    if json {
        let mut said = task_json(board, id, path, task);
        if let (Json::Object(fields), Some(note)) = (&mut said, note) {
            fields.push(("note".to_string(), Json::str(note)));
        }
        return format!("{said}\n");
    }
    let note = note.map(|note| format!("{note}\n")).unwrap_or_default();
    format!("{verb} {id} ({board}, {})\n{note}", task.status().unwrap_or("no status"))
}

/// The files the vault could not use, for stderr: never silent, never mixed into stdout.
pub fn problems(vault: &Vault) -> Option<String> {
    let problems = vault.problems();
    if problems.is_empty() {
        return None;
    }
    let verb = if problems.len() == 1 { "needs" } else { "need" };
    let mut out = format!("oyez: {} {verb} attention:\n", crate::words::count(problems.len(), "file"));
    for problem in problems {
        out.push_str(&format!("  {}: {}\n", problem.path.display(), problem.message));
    }
    Some(out)
}

fn task_json(board: &str, id: &TaskId, path: &Path, task: &Task) -> Json {
    // Every section by its own heading, in the file's order: a template's, whatever it names.
    let sections = Json::Object(task.sections().map(|(name, text)| (name.to_string(), Json::str(text))).collect());
    Json::object([
        ("id", Json::str(id.as_str())),
        ("board", Json::str(board)),
        ("path", Json::str(path.to_string_lossy())),
        ("title", Json::opt_str(task.title())),
        ("status", Json::opt_str(task.status())),
        ("assignee", Json::opt_str(task.assignee())),
        ("tags", Json::strs(task.tags())),
        ("repos", Json::strs(task.repos())),
        ("branch", Json::opt_str(task.branch())),
        ("created", Json::opt_str(task.created())),
        ("sections", sections),
    ])
}

/// Each column of a board with how many tasks show in it.
fn column_counts(board: &Board) -> Vec<(&str, usize)> {
    let count = |column: &str| board.tasks().filter(|task| board.column_of(task) == column).count();
    board.shown_columns().into_iter().map(|column| (column, count(column))).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_title_past_the_most_is_kept_and_said_cut() {
        use super::*;
        assert_eq!(long_title("Fix Usage report: created_channel column"), None, "40: whole");
        let long = "Fix the Usage report broken by dim_item.created_channel";
        let said = long_title(long).unwrap();
        assert!(said.contains("55 characters") && said.contains("40"), "{said}");
        let id = TaskId::parse("usage").unwrap();
        let path = Path::new("/v/usage.md");
        let text = created_task("tasks", &id, "todo", path, &["github.com/a/b"], Some(&said), false);
        assert!(text.starts_with("created usage in tasks (todo)") && text.trim_end().ends_with(&said), "{text}");
        assert!(text.contains("works in github.com/a/b on task/usage"), "{text}");
        let json = created_task("tasks", &id, "todo", path, &[], Some(&said), true);
        assert!(json.contains("\"note\""), "{json}");
        assert!(!created_task("tasks", &id, "todo", path, &[], None, true).contains("note"));
    }

    use super::*;

    fn vault() -> Vault {
        Vault::from_raw([
            ("boards/monom-core/board.yml", "columns: [todo, in-progress, done]\n"),
            (
                "boards/monom-core/undo-task-moves.md",
                "---\nstatus: todo\nassignee: david\n---\n\n# Undo for task moves\n",
            ),
            ("boards/monom-core/drag.md", "---\nstatus: in-progress\ntags: [ui]\n---\n\n# Drag cards\n"),
            ("boards/web/landing.md", "---\n---\n"),
        ])
    }

    #[test]
    fn boards_line_up_with_counts_per_column() {
        assert_eq!(
            boards(&vault(), false),
            "monom-core  2 tasks  todo 1 · in-progress 1 · done 0\nweb         1 task   no status 1 · todo 0 · ongoing 0 · review 0 · done 0\n"
        );
        assert_eq!(boards(&Vault::default(), false), "no boards yet: oyez board new <name>\n");
    }

    #[test]
    fn boards_as_json() {
        let json = boards(&vault(), true);
        assert!(json.starts_with(r#"[{"name":"monom-core","tasks":2,"columns":[{"name":"todo","tasks":1},"#), "{json}");
        assert!(json.ends_with("]\n"));
    }

    #[test]
    fn tasks_grouped_by_board_and_column() {
        assert_eq!(
            tasks(&vault(), None, None, false).unwrap(),
            "monom-core\n  todo 1\n    undo-task-moves  Undo for task moves  david\n  in-progress 1\n    drag             Drag cards\n  done 0\nweb\n  no status 1\n    landing          (no title)\n  todo 0\n  ongoing 0\n  review 0\n  done 0\n"
        );
        assert_eq!(tasks(&vault(), Some("web"), Some("done"), false).unwrap(), "web\n  done 0\n");
        assert_eq!(tasks(&vault(), Some("nope"), None, false), None);
    }

    #[test]
    fn tasks_as_json_are_flat_records() {
        assert_eq!(
            tasks(&vault(), Some("monom-core"), Some("in-progress"), true).unwrap(),
            "[{\"id\":\"drag\",\"board\":\"monom-core\",\"column\":\"in-progress\",\"status\":\"in-progress\",\"title\":\"Drag cards\",\"assignee\":null,\"tags\":[\"ui\"]}]\n"
        );
    }

    #[test]
    fn a_task_shows_as_its_file_or_as_json() {
        let raw = "---\nstatus: todo\n---\n\n# T\n\n## Spec\nDo it.\n\n## Context\nDone.\n";
        let task = Task::from_raw(raw);
        let id = TaskId::parse("t").unwrap();
        assert_eq!(task_out(&task, &id, false), raw);
        let json = task_out(&task, &id, true);
        assert!(
            json.starts_with(r#"{"id":"t","board":"b","path":"/v/boards/b/t.md","title":"T","status":"todo","#),
            "{json}"
        );
        assert!(
            json.ends_with("\"sections\":{\"Spec\":\"Do it.\\n\\n\",\"Context\":\"Done.\\n\"}}\n"),
            "every section, by its own name, in the file's order: {json}"
        );
    }

    fn task_out(task: &Task, id: &TaskId, json: bool) -> String {
        super::task("b", id, Path::new("/v/boards/b/t.md"), task, json)
    }

    #[test]
    fn problems_go_to_stderr_with_their_file() {
        let vault = Vault::from_raw([("boards/b/board.yml", "columns: [a, a]\n")]);
        let text = problems(&vault).unwrap();
        assert!(text.starts_with("oyez: 1 file needs attention:\n  boards/b/board.yml: "), "{text}");
        assert_eq!(problems(&Vault::default()), None);
    }
}
