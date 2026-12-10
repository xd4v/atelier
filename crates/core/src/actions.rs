//! What `atl` and the MCP server do to a vault, named: one action, run one way, so a person at the
//! command line and an agent over MCP get the same vault and the same answers.

use std::io;
use std::path::{Path, PathBuf};

use crate::ops::{self, Edit, NewTask};
use crate::output;
use crate::task::{Task, TaskId, Value};
use crate::vault::Vault;

/// One thing to do to a vault.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    BoardList,
    BoardNew {
        name: String,
        columns: Option<Vec<String>>,
    },
    TaskList {
        board: Option<String>,
        status: Option<String>,
    },
    TaskNew {
        title: String,
        board: String,
        status: Option<String>,
        id: Option<String>,
        spec: Option<String>,
        /// The repos it works in, by address; `None`: those of the task `from` names.
        repos: Option<Vec<String>>,
        /// The task it is created from (`here`, resolved by the caller), if any.
        from: Option<String>,
    },
    /// `None`: the one `here` says, resolved by the caller, which knows where it runs; so too
    /// for its path and its sections.
    TaskShow {
        task: Option<String>,
    },
    TaskPath {
        task: Option<String>,
    },
    /// One `## <name>` section of a task, as written.
    TaskSection {
        name: String,
        task: Option<String>,
    },
    /// To a column of its board, to another board, or both; one of them is given.
    TaskMove {
        task: String,
        status: Option<String>,
        board: Option<String>,
    },
    /// Its changes in one write; with a board, moved there first (its status the move's).
    TaskEdit {
        task: String,
        edits: Vec<Change>,
        board: Option<String>,
    },
}

/// The task `atl` means when none is named: its pane's (`TASK_ID`), else the branch checked out
/// where it runs, when it is a task's (`task/<id>`).
/// What a task command says when it names none and runs outside a task.
const NAME_A_TASK: &str = "name a task (an id, board/id or task/<id>), or run this in a task's pane or worktree";

pub fn here(task_id: Option<&str>, branch: Option<&str>) -> Option<String> {
    let pane = task_id.filter(|id| !id.is_empty()).map(String::from);
    pane.or_else(|| branch.filter(|branch| branch.starts_with("task/")).map(String::from))
}

/// One change to a task, as asked: its value still to be read.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Title(String),
    /// `key=value`; the value is read by `Value::parse_inline`.
    Set(String, String),
    /// A field and its value, already read (an agent's JSON).
    Field(String, Value),
}

/// What an action said: its answer, and the files of the vault it could not use (never silent,
/// never mixed into the answer).
#[derive(Debug)]
pub struct Done {
    pub out: String,
    pub problems: Option<String>,
    /// The file of the vault it wrote, if it wrote one.
    pub wrote: Option<std::path::PathBuf>,
}

/// Does `action` to the vault at `root`, today being `today` (`YYYY-MM-DD`): its answer as text,
/// or JSON if `json`.
pub fn perform(root: &Path, action: Action, json: bool, today: &str) -> Result<Done, String> {
    let vault = match Vault::load(root) {
        Ok(vault) => vault,
        // `board new` makes the first board of a new vault.
        Err(e) if e.kind() == io::ErrorKind::NotFound && matches!(action, Action::BoardNew { .. }) => Vault::default(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(format!(
                "no vault at {}: create a board with `atl board new <name>`, or set ATELIER_VAULT",
                root.display()
            ));
        }
        Err(e) => return Err(format!("cannot read the vault at {}: {e}", root.display())),
    };
    let problems = output::problems(&vault);
    let mut wrote = None;
    let out = match action {
        Action::BoardList => output::boards(&vault, json),
        Action::BoardNew { name, columns } => {
            let (path, columns) =
                ops::create_board(root, &vault, &name, columns.as_deref()).map_err(|e| e.to_string())?;
            wrote = Some(path.clone());
            output::created_board(&name, &columns, &path, json)
        }
        Action::TaskList { board, status } => output::tasks(&vault, board.as_deref(), status.as_deref(), json)
            .ok_or_else(|| format!("no board `{}` in this vault", board.unwrap_or_default()))?,
        Action::TaskNew { title, board, status, id, spec, repos, from } => {
            // Named, else the repos of the task it is created from: a follow-up works where its
            // source did. A source that cannot be read gives none.
            // Named as any remote says it: by its address; what names no repo is left out, and said.
            let mut not_repos = Vec::new();
            let repos: Vec<String> = match repos {
                Some(named) => named
                    .iter()
                    .filter(|repo| !repo.trim().is_empty())
                    .filter_map(|repo| {
                        let address = crate::task_folder::normalize(repo);
                        if address.is_none() {
                            not_repos.push(format!("`{}`", repo.trim()));
                        }
                        address
                    })
                    .collect(),
                None => {
                    let source =
                        locate(root, &vault, from.as_deref()).ok().and_then(|(_, _, path)| Task::load(&path).ok());
                    source.map(|task| task.repos().into_iter().map(String::from).collect()).unwrap_or_default()
                }
            };
            // One repo however often, and in whatever form, it is named.
            let mut repos: Vec<&str> = repos.iter().map(String::as_str).collect();
            let mut seen = std::collections::HashSet::new();
            repos.retain(|repo| seen.insert(*repo));
            // Whether the vault has repos at all: else a task in none is as it should be.
            let has_code = crate::repos_file::load(root).is_ok_and(|known| !known.repos.is_empty());
            let template = crate::template::load(root)
                .map_err(|e| format!("{} could not be read: {e}", crate::template::FILE))?
                .unwrap_or_else(|| crate::template::DEFAULT.to_string());
            let new = NewTask {
                template: &template,
                board: &board,
                title: &title,
                status: status.as_deref(),
                id: id.as_deref(),
                spec: spec.as_deref().unwrap_or_default(),
                created: today,
                repos: &repos,
            };
            let (id, path) = ops::create_task(root, &vault, &new).map_err(|e| e.to_string())?;
            wrote = Some(path.clone());
            let task = Task::load(&path).map_err(|e| e.to_string())?;
            // Its repos are the vault's to know, as the new task sheet's are (repos.yml).
            let unlisted = repos.iter().find_map(|repo| crate::repos_file::add_repo(root, repo).err());
            let unlisted = unlisted.map(|why| format!("its repos could not be listed in repos.yml: {why}"));
            let not_repos = (!not_repos.is_empty()).then(|| {
                format!("{} named no repo (an address, github.com/owner/name): left out", not_repos.join(", "))
            });
            let notes: Vec<String> = output::long_title(&title)
                .into_iter()
                .chain(not_repos)
                .chain(output::in_no_repo(&id, &repos, has_code))
                .chain(unlisted)
                .collect();
            let note = (!notes.is_empty()).then(|| notes.join("\n"));
            let status = task.status().unwrap_or_default();
            output::created_task(&board, &id, status, &path, &repos, note.as_deref(), json)
        }
        Action::TaskShow { task } => {
            let (board, id, path) = locate(root, &vault, task.as_deref())?;
            output::task(&board, &id, &path, &load(&path)?, json)
        }
        Action::TaskPath { task } => output::task_path(&locate(root, &vault, task.as_deref())?.2, json),
        Action::TaskSection { name, task } => {
            let (_, _, path) = locate(root, &vault, task.as_deref())?;
            let loaded = load(&path)?;
            let text =
                loaded.section_named(&name).ok_or_else(|| format!("no `## {}` in {}", name.trim(), path.display()))?;
            output::section(name.trim(), text, json)
        }
        Action::TaskMove { task, status, board: None } => {
            let (board, id, path) = locate(root, &vault, Some(&task))?;
            let status = status.ok_or("name the column to move it to")?;
            let was = column_of(&vault, &task);
            let (moved, assigned) = ops::move_task(root, &vault, &task, &status, &crate::you::Finder::here(root, true))
                .map_err(|e| e.to_string())?;
            wrote = Some(path.clone());
            let hooks = hooks_note(root, &vault, &board, was, &moved);
            let notes: Vec<&str> = unassigned(&assigned).into_iter().chain(hooks.as_deref()).collect();
            let note = (!notes.is_empty()).then(|| notes.join("\n"));
            output::changed_saying("moved", &board, &id, &path, &moved, note.as_deref(), json)
        }
        Action::TaskMove { task, status, board: Some(board) } => {
            let was = column_of(&vault, &task);
            let (moved, id) = to_board(root, &vault, &task, &board, status.as_deref(), &[])?;
            wrote = Some(moved.path.clone());
            let hooks = moved_note(root, &vault, &moved, was);
            let notes = unassigned(&moved.assigned).into_iter().chain(moved.trouble.as_deref());
            let notes: Vec<&str> = notes.chain(hooks.as_deref()).collect();
            let note = (!notes.is_empty()).then(|| notes.join("\n"));
            output::changed_saying("moved", &moved.to, &id, &moved.path, &moved.task, note.as_deref(), json)
        }
        Action::TaskEdit { task, edits, board } => {
            let (board_now, id, path) = locate(root, &vault, Some(&task))?;
            let edits = edits
                .into_iter()
                .map(|edit| match edit {
                    Change::Title(title) => Ok(Edit::Title(title)),
                    Change::Set(key, value) => Value::parse_inline(&value)
                        .map(|value| Edit::Field(key.clone(), value))
                        .map_err(|e| format!("--set {key}: {}", e.message)),
                    Change::Field(key, value) => Ok(Edit::Field(key, value)),
                })
                .collect::<Result<Vec<_>, String>>()?;
            let long = edits.iter().find_map(|edit| match edit {
                Edit::Title(title) => output::long_title(title),
                _ => None,
            });
            match board {
                None => {
                    let you = crate::you::Finder::here(root, true);
                    let was = column_of(&vault, &task);
                    let (edited, assigned) =
                        ops::edit_task(root, &vault, &task, &edits, &you).map_err(|e| e.to_string())?;
                    wrote = Some(path.clone());
                    let hooks = hooks_note(root, &vault, &board_now, was, &edited);
                    let notes = long.as_deref().into_iter().chain(unassigned(&assigned));
                    let notes: Vec<&str> = notes.chain(hooks.as_deref()).collect();
                    let note = (!notes.is_empty()).then(|| notes.join("\n"));
                    output::changed_saying("edited", &board_now, &id, &path, &edited, note.as_deref(), json)
                }
                Some(board) => {
                    // Its status is where it lands; the rest, written with it in one write.
                    let (status, rest): (Vec<Edit>, Vec<Edit>) =
                        edits.into_iter().partition(|edit| matches!(edit, Edit::Field(key, _) if key == "status"));
                    let status = match status.last() {
                        Some(Edit::Field(_, Value::Text(status))) => Some(status.as_str()),
                        Some(_) => return Err("a status is one column name, not a list".into()),
                        None => None,
                    };
                    let was = column_of(&vault, &task);
                    let (moved, id) = to_board(root, &vault, &task, &board, status, &rest)?;
                    wrote = Some(moved.path.clone());
                    let hooks = moved_note(root, &vault, &moved, was);
                    let notes = long.as_deref().into_iter().chain(unassigned(&moved.assigned));
                    let notes: Vec<&str> = notes.chain(moved.trouble.as_deref()).chain(hooks.as_deref()).collect();
                    let note = (!notes.is_empty()).then(|| notes.join("\n"));
                    output::changed_saying("moved", &moved.to, &id, &moved.path, &moved.task, note.as_deref(), json)
                }
            }
        }
    };
    Ok(Done { out, problems, wrote })
}

/// Moves a task to `board` (`ops::move_to_board`) with `edits`, its folder in this Mac's work
/// folder: the move, and its id as the vault reads it there.
fn to_board(
    root: &Path,
    vault: &Vault,
    task: &str,
    board: &str,
    status: Option<&str>,
    edits: &[Edit],
) -> Result<(ops::MovedToBoard, TaskId), String> {
    let work = crate::machine::Machine::here(root).work;
    let you = crate::you::Finder::here(root, true);
    let moved = ops::move_to_board(root, vault, &work, task, board, status, edits, &you).map_err(|e| e.to_string())?;
    let name = vault.resolve(task).map_err(|e| e.to_string())?.1.id.name().to_string();
    // A name another board has too reads with its board (`web/README`).
    let shared = vault.boards().any(|other| other.name() != moved.from && other.task_named(&name).is_some());
    let id = if shared { format!("{}/{name}", moved.to) } else { name };
    Ok((moved, TaskId::parse(&id).map_err(|e| e.to_string())?))
}

/// The column the task `task` names is in, before it moves.
fn column_of<'a>(vault: &'a Vault, task: &str) -> Option<&'a str> {
    vault.resolve(task).ok().map(|(board, summary)| board.column_of(summary))
}

/// What a move to another column of `board` sets off (`moving::hooks_said`), read as the app
/// will read it: the board's hooks for the column, else this Mac's defaults; the hooks trusted
/// in the vault; whether Atelier asks first (Settings › Boards). Nothing when it did not
/// change column, as the app then runs nothing. Defaults or trust that cannot be read are taken
/// as the app takes them (none; nothing trusted) and said after, as the app says them.
fn hooks_note(root: &Path, vault: &Vault, board: &str, was: Option<&str>, moved: &Task) -> Option<String> {
    let board = vault.board(board)?;
    let column = moved.status().filter(|status| board.config().columns.iter().any(|column| column == status))?;
    if was == Some(column) {
        return None;
    }
    let machine = crate::machine::Machine::here(root);
    let (hooks, defaults_unread) = crate::hooks::column_hooks(&machine.hook_defaults, board.config(), column);
    let (trust, trust_unread) = match crate::hook_trust::load(root) {
        Ok(trust) => (trust, None),
        Err(why) => (Default::default(), Some(crate::hook_trust::unread(&why))),
    };
    // Unreadable, the Settings' defaults, as the app takes them.
    let settings = std::env::home_dir().map(|home| crate::settings::file(&home));
    let settings = settings.and_then(|path| crate::settings::load(&path).ok()).unwrap_or_default();
    let confirm = settings.boards.confirm_hooks;
    let said = crate::moving::hooks_said(board.name(), column, was, &hooks, &trust, confirm);
    let lines: Vec<String> = std::iter::once(said).chain(defaults_unread).chain(trust_unread).collect();
    Some(lines.join("\n"))
}

/// What a move by board sets off: on its own board, its column's hooks; to another, none.
fn moved_note(root: &Path, vault: &Vault, moved: &ops::MovedToBoard, was: Option<&str>) -> Option<String> {
    match moved.from == moved.to {
        true => hooks_note(root, vault, &moved.to, was, &moved.task),
        false => Some("no hooks run for a move to another board".into()),
    }
}

/// The task `task` names (an id, `board/id` or `task/<id>`): its board, its id and its file; or
/// why not, `None` naming none.
fn locate(root: &Path, vault: &Vault, task: Option<&str>) -> Result<(String, TaskId, PathBuf), String> {
    let task = task.ok_or(NAME_A_TASK)?;
    let (board, summary) = vault.resolve(task).map_err(|e| format!("`{task}`: {e}"))?;
    Ok((board.name().to_string(), summary.id.clone(), ops::task_path(root, board.name(), &summary.id)))
}

/// What a task started with no assignee says when you are not known: why it has none.
fn unassigned(assigned: &crate::you::Assigned) -> Option<&'static str> {
    (*assigned == crate::you::Assigned::Unknown).then_some(crate::you::UNKNOWN)
}

/// A task's file, read; one that cannot be is said with its path.
fn load(path: &Path) -> Result<Task, String> {
    Task::load(path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_task_named_it_is_the_pane_s_else_the_branch_s() {
        assert_eq!(here(Some("drag-cards"), Some("task/other")).as_deref(), Some("drag-cards"), "the pane's first");
        assert_eq!(here(None, Some("task/drag-cards")).as_deref(), Some("task/drag-cards"), "a task's branch");
        assert_eq!(here(Some(""), Some("task/drag-cards")).as_deref(), Some("task/drag-cards"), "an empty TASK_ID");
        assert_eq!(here(None, Some("main")), None, "a branch of no task");
        assert_eq!(here(None, None), None);
    }
}
