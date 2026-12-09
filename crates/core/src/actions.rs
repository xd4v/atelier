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
        Action::TaskMove { task, status } => {
            let (board, id, path) = locate(root, &vault, Some(&task))?;
            let (moved, assigned) = ops::move_task(root, &vault, &task, &status, &crate::you::Finder::here(root, true))
                .map_err(|e| e.to_string())?;
            wrote = Some(path.clone());
            output::changed_saying("moved", &board, &id, &path, &moved, unassigned(&assigned), json)
        }
        Action::TaskEdit { task, edits } => {
            let (board, id, path) = locate(root, &vault, Some(&task))?;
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
            let (edited, assigned) = ops::edit_task(root, &vault, &task, &edits, &crate::you::Finder::here(root, true))
                .map_err(|e| e.to_string())?;
            wrote = Some(path.clone());
            let long = edits.iter().find_map(|edit| match edit {
                Edit::Title(title) => output::long_title(title),
                _ => None,
            });
            let notes: Vec<&str> = long.as_deref().into_iter().chain(unassigned(&assigned)).collect();
            let note = (!notes.is_empty()).then(|| notes.join("\n"));
            output::changed_saying("edited", &board, &id, &path, &edited, note.as_deref(), json)
        }
    };
    Ok(Done { out, problems, wrote })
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
