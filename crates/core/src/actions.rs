//! What `atl` and the MCP server do to a vault, named: one action, run one way, so a person at the
//! command line and an agent over MCP get the same vault and the same answers.

use std::io;
use std::path::Path;

use crate::ops::{self, Edit, NewTask};
use crate::output;
use crate::task::{Task, Value};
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
    TaskMove {
        task: String,
        status: String,
    },
    TaskEdit {
        task: String,
        edits: Vec<Change>,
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
    Decision(String),
    Log(String),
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
        Action::TaskNew { title, board, status, id, spec } => {
            let new = NewTask {
                board: &board,
                title: &title,
                status: status.as_deref(),
                id: id.as_deref(),
                spec: spec.as_deref().unwrap_or_default(),
                created: today,
                repos: &[],
            };
            let (id, path) = ops::create_task(root, &vault, &new).map_err(|e| e.to_string())?;
            wrote = Some(path.clone());
            let task = Task::load(&path).map_err(|e| e.to_string())?;
            output::created_task(&board, &id, task.status().unwrap_or_default(), &path, json)
        }
        Action::TaskShow { task } => {
            let task = task.ok_or(NAME_A_TASK)?;
            let (board, summary) = vault.resolve(&task).map_err(|e| format!("`{task}`: {e}"))?;
            let path = ops::task_path(root, board.name(), &summary.id);
            let loaded = Task::load(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            output::task(board.name(), &summary.id, &path, &loaded, json)
        }
        Action::TaskPath { task } => {
            let task = task.ok_or(NAME_A_TASK)?;
            let (board, summary) = vault.resolve(&task).map_err(|e| format!("`{task}`: {e}"))?;
            output::task_path(&ops::task_path(root, board.name(), &summary.id), json)
        }
        Action::TaskSection { name, task } => {
            let task = task.ok_or(NAME_A_TASK)?;
            let (board, summary) = vault.resolve(&task).map_err(|e| format!("`{task}`: {e}"))?;
            let path = ops::task_path(root, board.name(), &summary.id);
            let loaded = Task::load(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let text =
                loaded.section_named(&name).ok_or_else(|| format!("no `## {}` in {}", name.trim(), path.display()))?;
            output::section(name.trim(), text, json)
        }
        Action::TaskMove { task, status } => {
            let (board, summary) = vault.resolve(&task).map_err(|e| format!("`{task}`: {e}"))?;
            let moved = ops::move_task(root, &vault, &task, &status).map_err(|e| e.to_string())?;
            let path = ops::task_path(root, board.name(), &summary.id);
            wrote = Some(path.clone());
            output::changed("moved", board.name(), &summary.id, &path, &moved, json)
        }
        Action::TaskEdit { task, edits } => {
            let (board, summary) = vault.resolve(&task).map_err(|e| format!("`{task}`: {e}"))?;
            let edits = edits
                .into_iter()
                .map(|edit| match edit {
                    Change::Title(title) => Ok(Edit::Title(title)),
                    Change::Set(key, value) => Value::parse_inline(&value)
                        .map(|value| Edit::Field(key.clone(), value))
                        .map_err(|e| format!("--set {key}: {}", e.message)),
                    Change::Field(key, value) => Ok(Edit::Field(key, value)),
                    Change::Decision(text) => Ok(Edit::Decision { date: today.to_string(), text }),
                    Change::Log(text) => Ok(Edit::Log { date: today.to_string(), text }),
                })
                .collect::<Result<Vec<_>, String>>()?;
            let edited = ops::edit_task(root, &vault, &task, &edits).map_err(|e| e.to_string())?;
            let path = ops::task_path(root, board.name(), &summary.id);
            wrote = Some(path.clone());
            output::changed("edited", board.name(), &summary.id, &path, &edited, json)
        }
    };
    Ok(Done { out, problems, wrote })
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
