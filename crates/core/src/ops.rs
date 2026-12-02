//! What `atl` and the MCP server do to a vault on disk: create boards and tasks, move and edit
//! tasks. Each operation checks its request against the vault, then writes through the surgical
//! editor or creates a file atomically. One place, so the CLI and agents behave the same.

use std::path::{Path, PathBuf};
use std::{fmt, io};

use crate::board::BoardConfig;
use crate::fs::write_new;
use crate::task::{EditError, FileError, Task, TaskId, Value, is_slug};
use crate::vault::{Board, Vault};

#[derive(Debug)]
pub enum OpError {
    /// The request does not fit the vault: an unknown board, a status that is not a column, ...
    Invalid(String),
    Io(io::Error),
    File(FileError),
}

impl fmt::Display for OpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpError::Invalid(why) => f.write_str(why),
            OpError::Io(e) => write!(f, "{e}"),
            OpError::File(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for OpError {}

/// A task to create.
#[derive(Clone, Debug, Default)]
pub struct NewTask<'a> {
    pub board: &'a str,
    pub title: &'a str,
    /// The column it starts in; the board's first column if `None`.
    pub status: Option<&'a str>,
    /// Its id; suggested from the title if `None` (§3).
    pub id: Option<&'a str>,
    pub spec: &'a str,
    /// `YYYY-MM-DD`.
    pub created: &'a str,
}

/// One change to a task.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Title(String),
    Field(String, Value),
    Decision { date: String, text: String },
}

pub fn task_path(root: &Path, board: &str, id: &TaskId) -> PathBuf {
    root.join("boards").join(board).join(format!("{id}.md"))
}

/// Creates a board folder with its `board.yml`. Creates the vault folder too if it is not there.
/// Returns the `board.yml` path and the columns written to it.
pub fn create_board(
    root: &Path,
    vault: &Vault,
    name: &str,
    columns: Option<&[String]>,
) -> Result<(PathBuf, Vec<String>), OpError> {
    if !is_slug(name) {
        return Err(OpError::Invalid(format!(
            "`{name}` is not a valid board name: use lowercase letters, digits and single hyphens"
        )));
    }
    let folder = root.join("boards").join(name);
    if vault.board(name).is_some() || folder.exists() {
        return Err(OpError::Invalid(format!("board `{name}` already exists")));
    }
    let columns = columns.map_or_else(|| BoardConfig::default().columns, <[String]>::to_vec);
    let raw = format!("columns: {}\n", Value::List(columns).to_inline());
    let config = BoardConfig::from_raw(&raw).map_err(|e| OpError::Invalid(e.message))?;
    std::fs::create_dir_all(&folder).map_err(OpError::Io)?;
    let path = folder.join("board.yml");
    write_new(&path, raw.as_bytes()).map_err(OpError::Io)?;
    Ok((path, config.columns))
}

/// Creates a task file. Returns its id and path.
pub fn create_task(root: &Path, vault: &Vault, new: &NewTask<'_>) -> Result<(TaskId, PathBuf), OpError> {
    let board =
        vault.board(new.board).ok_or_else(|| OpError::Invalid(format!("no board `{}` in this vault", new.board)))?;
    let status = new.status.unwrap_or(&board.config().columns[0]);
    check_column(board, status)?;
    let id = match new.id {
        Some(raw) => {
            let id = TaskId::parse(raw).map_err(|e| OpError::Invalid(e.to_string()))?;
            if vault.is_taken(id.as_str()) {
                let boards: Vec<&str> = vault.boards().filter(|b| b.task(&id).is_some()).map(|b| b.name()).collect();
                return Err(OpError::Invalid(format!("`{id}` is already a task in {}", boards.join(", "))));
            }
            id
        }
        None => TaskId::suggest(new.title, |id| {
            vault.is_taken(id) || TaskId::parse(id).is_ok_and(|id| task_path(root, board.name(), &id).exists())
        }),
    };
    let contents = Task::template(new.title, status, new.created, new.spec).map_err(edit_refused)?;
    let path = task_path(root, board.name(), &id);
    write_new(&path, contents.as_bytes()).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => {
            OpError::Invalid(format!("a file `{id}.md` is already in board `{}`", board.name()))
        }
        _ => OpError::Io(e),
    })?;
    Ok((id, path))
}

/// Moves a task to another column of its board.
pub fn move_task(root: &Path, vault: &Vault, reference: &str, status: &str) -> Result<Task, OpError> {
    edit_task(root, vault, reference, &[Edit::Field("status".into(), Value::Text(status.into()))])
}

/// Applies `edits` to a task in one write: all of them, or none if one is refused.
pub fn edit_task(root: &Path, vault: &Vault, reference: &str, edits: &[Edit]) -> Result<Task, OpError> {
    let (board, summary) = vault.resolve(reference).map_err(|e| OpError::Invalid(format!("`{reference}`: {e}")))?;
    for edit in edits {
        if let Edit::Field(key, value) = edit
            && key == "status"
        {
            match value {
                Value::Text(status) => check_column(board, status)?,
                Value::List(_) => return Err(OpError::Invalid("a status is one column name, not a list".into())),
            }
        }
    }
    let path = task_path(root, board.name(), &summary.id);
    Task::edit_file(&path, |task| {
        for edit in edits {
            match edit {
                Edit::Title(title) => task.set_title(title)?,
                Edit::Field(key, value) => task.set_field(key, value.clone())?,
                Edit::Decision { date, text } => task.append_decision(date, text)?,
            }
        }
        Ok(())
    })
    .map_err(OpError::File)
}

fn check_column(board: &Board, status: &str) -> Result<(), OpError> {
    let columns = &board.config().columns;
    if columns.iter().any(|c| c == status) {
        return Ok(());
    }
    Err(OpError::Invalid(format!("`{status}` is not a column of board `{}`: {}", board.name(), columns.join(", "))))
}

fn edit_refused(e: EditError) -> OpError {
    OpError::Invalid(e.to_string())
}
