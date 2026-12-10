//! What `atl` and the MCP server do to a vault on disk: create boards and tasks, move and edit
//! tasks. Each operation checks its request against the vault, then writes through the surgical
//! editor or creates a file atomically. One place, so the CLI and agents behave the same.

use std::path::{Path, PathBuf};
use std::{fmt, io};

use crate::board::BoardConfig;
use crate::fs::write_new;
use crate::space::Preset;
use crate::task::{EditError, FileError, InvalidId, Task, TaskId, Value, is_slug};
use crate::vault::{Board, Change, Vault};
use crate::you::{Assigned, Finder};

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
    /// The repos it works in (`repos:`), none if empty.
    pub repos: &'a [&'a str],
    /// What it starts as: the vault's `template.md`, else `template::DEFAULT`.
    pub template: &'a str,
}

/// One change to a task.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Title(String),
    Field(String, Value),
}

pub fn task_path(root: &Path, board: &str, id: &TaskId) -> PathBuf {
    root.join(crate::vault::task_path(board, id))
}

/// Renames column `from` of `board` to `to` everywhere it is written: the `status:` line of each
/// task in it, then `board.yml` (its column and its hooks). A task that cannot be written stops it
/// and the tasks already renamed are put back, so a column is never half renamed. Returns how many
/// tasks it took with it.
pub fn rename_column(root: &Path, board: &Board, from: &str, to: &str) -> Result<usize, OpError> {
    let (path, raw) = board_file(root, board)?;
    // Refused before any task is touched.
    let renamed = crate::board::rename_column(&raw, from, to).map_err(edit_error)?;
    let to = to.trim();
    let tasks: Vec<&TaskId> =
        board.tasks().filter(|task| task.status.as_deref() == Some(from)).map(|task| &task.id).collect();
    // Each file as it was (read under its lock) and as written, to be put back exactly.
    let mut done: Vec<(&TaskId, String, String)> = Vec::new();
    let put_back = |done: &[(&TaskId, String, String)]| {
        for (id, was, written) in done {
            let file = task_path(root, board.name(), id);
            // Changed since by someone else: only its status goes back. One that cannot be put
            // back at all is past the error already said.
            let _ = match std::fs::read_to_string(&file) {
                Ok(now) if now == *written => crate::fs::write_atomic(&file, was.as_bytes()).map_err(FileError::Io),
                _ => Task::edit_file(&file, |task| task.set_status(from)).map(drop),
            };
        }
    };
    for id in &tasks {
        let mut was = String::new();
        let renaming = Task::edit_file(&task_path(root, board.name(), id), |task| {
            was = task.to_raw().to_string();
            task.set_status(to)
        });
        match renaming {
            Ok(task) => done.push((id, was, task.to_raw().to_string())),
            Err(e) => {
                put_back(&done);
                return Err(OpError::Invalid(format!("`{id}` could not be renamed with its column, nothing was: {e}")));
            }
        }
    }
    if let Err(e) = crate::fs::write_atomic(&path, renamed.as_bytes()) {
        put_back(&done);
        return Err(OpError::Io(e));
    }
    Ok(tasks.len())
}

/// Deletes column `name` of `board`, and its hooks, from `board.yml`: only once no task is in it.
pub fn delete_column(root: &Path, board: &Board, name: &str) -> Result<(), OpError> {
    let (path, raw) = board_file(root, board)?;
    let count = board.tasks().filter(|task| board.column_of(task) == name).count();
    if count > 0 {
        let tasks = crate::words::count(count, "task");
        return Err(OpError::Invalid(format!("`{name}` has {tasks}: move them first")));
    }
    let deleted = crate::board::delete_column(&raw, name).map_err(edit_error)?;
    crate::fs::write_atomic(&path, deleted.as_bytes()).map_err(OpError::Io)
}

/// Sets the layout of `board`'s column `column` (`None`: none) in its `board.yml`.
pub fn set_layout(root: &Path, board: &Board, column: &str, layout: Option<Preset>) -> Result<(), OpError> {
    let (path, raw) = board_file(root, board)?;
    let set = crate::board::set_layout(&raw, column, layout).map_err(edit_error)?;
    crate::fs::write_atomic(&path, set.as_bytes()).map_err(OpError::Io)
}

/// `board`'s `board.yml`, to be edited by hand: a board on the defaults gets them written first, so
/// there is a file to open, saying what the board already does.
pub fn board_file_to_edit(root: &Path, board: &Board) -> Result<PathBuf, OpError> {
    let path = root.join(crate::vault::config_path(board.name()));
    if path.exists() {
        return Ok(path);
    }
    let raw = format!("columns: {}\n", Value::List(board.config().columns.clone()).to_inline());
    match write_new(&path, raw.as_bytes()) {
        // Written meanwhile, by hand or by another: that one is edited.
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(OpError::Io(e)),
        _ => Ok(path),
    }
}

/// A board's `board.yml`: its path and its text, empty when the board is on the defaults.
fn board_file(root: &Path, board: &Board) -> Result<(PathBuf, String), OpError> {
    let path = root.join(crate::vault::config_path(board.name()));
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(OpError::Io(e)),
    };
    Ok((path, raw))
}

fn edit_error(e: EditError) -> OpError {
    match e {
        EditError::Invalid(why) => OpError::Invalid(why),
        unverified => OpError::File(FileError::Edit(unverified)),
    }
}

/// Creates a board folder with its `board.yml`. Creates the vault folder too if it is not there.
/// Returns the `board.yml` path and the columns written to it.
pub fn create_board(
    root: &Path,
    vault: &Vault,
    name: &str,
    columns: Option<&[String]>,
) -> Result<(PathBuf, Vec<String>), OpError> {
    let ready = check_board(root, vault, name, columns.unwrap_or_default())?;
    let path = write_board(&ready)?;
    Ok((path, ready.columns))
}

/// A new board checked against the vault and ready to write: its folder, its `board.yml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadyBoard {
    pub name: String,
    pub folder: PathBuf,
    pub columns: Vec<String>,
    pub raw: String,
}

/// The columns a comma list names, in order, each trimmed; none for an empty list.
pub fn columns_from(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|column| !column.is_empty()).map(String::from).collect()
}

/// Checks a new board against the vault without writing anything; no `columns`, the default.
pub fn check_board(root: &Path, vault: &Vault, name: &str, columns: &[String]) -> Result<ReadyBoard, OpError> {
    check_board_name(root, vault, name)?;
    let columns = if columns.is_empty() { BoardConfig::default().columns } else { columns.to_vec() };
    let raw = format!("columns: {}\n", Value::List(columns).to_inline());
    let config = BoardConfig::from_raw(&raw).map_err(|e| OpError::Invalid(e.message))?;
    Ok(ReadyBoard { name: name.to_string(), folder: root.join("boards").join(name), columns: config.columns, raw })
}

/// Whether a board may be named `name`: lowercase letters, digits and single hyphens, and no board
/// of the vault's, read or not yet, has it.
fn check_board_name(root: &Path, vault: &Vault, name: &str) -> Result<(), OpError> {
    if !is_slug(name) {
        return Err(OpError::Invalid(format!(
            "`{name}` is not a valid board name: use lowercase letters, digits and single hyphens"
        )));
    }
    if vault.board(name).is_some() || root.join("boards").join(name).exists() {
        return Err(OpError::Invalid(format!("board `{name}` already exists")));
    }
    Ok(())
}

/// Writes a checked board, never over a folder already there (one the vault has not read yet).
pub fn write_board(ready: &ReadyBoard) -> Result<PathBuf, OpError> {
    if ready.folder.exists() {
        return Err(OpError::Invalid(format!("board `{}` already exists", ready.name)));
    }
    std::fs::create_dir_all(&ready.folder).map_err(OpError::Io)?;
    let path = ready.folder.join("board.yml");
    write_new(&path, ready.raw.as_bytes()).map_err(OpError::Io)?;
    Ok(path)
}

/// A board name from what was typed, read as kindly as can be: `Engine Room` is `engine-room`;
/// lowercase, a space or an underscore a hyphen, what a name cannot hold left out.
pub fn board_name_from(typed: &str) -> String {
    let mut name = String::new();
    for c in typed.trim().chars().map(|c| c.to_ascii_lowercase()) {
        match c {
            'a'..='z' | '0'..='9' => name.push(c),
            ' ' | '_' | '-' if !name.is_empty() && !name.ends_with('-') => name.push('-'),
            _ => {}
        }
    }
    name.trim_end_matches('-').to_string()
}

/// Renames board `from` to `to`: its folder, with its tasks and `board.yml`. `to` is checked as a
/// new board's name is. The changes it made, as the vault takes them: the old folder removed, each
/// file written in the new, so a board moves on screen before the watcher says so.
pub fn rename_board(root: &Path, vault: &Vault, from: &str, to: &str) -> Result<Vec<Change>, OpError> {
    if vault.board(from).is_none() {
        return Err(OpError::Invalid(format!("no board `{from}` in this vault")));
    }
    if from == to {
        return Ok(Vec::new());
    }
    check_board_name(root, vault, to)?;
    let boards = root.join("boards");
    std::fs::rename(boards.join(from), boards.join(to)).map_err(OpError::Io)?;
    // What the vault reads of a board: its tasks' files and its `board.yml`.
    let read = std::fs::read_dir(boards.join(to)).map_err(OpError::Io)?;
    let mut changes = vec![Change::Removed { path: Path::new("boards").join(from) }];
    for entry in read.flatten() {
        let name = entry.file_name();
        let path = Path::new(&name);
        let taken = path.extension().is_some_and(|ext| ext == "md") || path == Path::new("board.yml");
        if !taken || !entry.path().is_file() {
            continue;
        }
        let new = Path::new("boards").join(to).join(&name);
        // One that cannot be read now is left for the watcher, which reads it again.
        if let Ok(contents) = std::fs::read_to_string(entry.path()) {
            let modified = entry.metadata().and_then(|meta| meta.modified()).ok();
            changes.push(Change::Written { path: new, contents, modified });
        }
    }
    Ok(changes)
}

/// Creates a task file. Returns its id and path.
pub fn create_task(root: &Path, vault: &Vault, new: &NewTask<'_>) -> Result<(TaskId, PathBuf), OpError> {
    let ready = check_task(root, vault, new)?;
    write_task(&ready)?;
    Ok((ready.id, ready.path))
}

/// The id a new task titled `title` would get in `board` (§3), for showing before it is made.
pub fn suggest_id(root: &Path, vault: &Vault, board: &str, title: &str) -> TaskId {
    TaskId::suggest(title, |id| {
        vault.is_taken(id) || TaskId::parse(id).is_ok_and(|id| task_path(root, board, &id).exists())
    })
}

/// Makes a new vault at `root` (decisions.md §6 First run): its `boards/` with a first board of
/// the default columns, and a git repository. Only in a folder that is missing or empty: any other
/// folder is refused (on a case-insensitive disk `~/Atelier` can be a code repo), and a vault
/// already there is left as it is.
pub fn create_vault(root: &Path, first_board: &str) -> Result<(), OpError> {
    if crate::vault::is_vault(root) {
        return Ok(());
    }
    refuse_unless_empty(root)?;
    create_board(root, &Vault::default(), first_board, None)?;
    crate::git::run(root, &["init", "--quiet"])
        .map_err(|why| OpError::Invalid(format!("the vault is made, but git: {why}")))?;
    Ok(())
}

/// Refuses a folder that holds anything: a new vault never mixes with other files.
fn refuse_unless_empty(root: &Path) -> Result<(), OpError> {
    match std::fs::read_dir(root) {
        Ok(entries) => match entries.into_iter().next() {
            Some(_) => {
                Err(OpError::Invalid(format!("{} is not empty: a vault needs a folder of its own", root.display())))
            }
            None => Ok(()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(OpError::Io(e)),
    }
}

/// Clones the vault at `remote` into `root` (join a team), which must be missing or empty; what
/// is cloned must be a vault.
pub fn clone_vault(remote: &str, root: &Path) -> Result<(), OpError> {
    refuse_unless_empty(root)?;
    let existed = root.exists();
    let parent = root.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(parent).map_err(OpError::Io)?;
    let target = root.to_string_lossy().into_owned();
    // `--`: the remote is a URL, never an option.
    crate::git::run_waiting(parent, &["clone", "--quiet", "--", remote, &target], crate::task_folder::CLONE_TIMEOUT)
        .map_err(|why| OpError::Invalid(format!("could not clone {remote}: {why}")))?;
    if !crate::vault::is_vault(root) {
        let why = format!("{remote} is not a vault: it has no boards/ folder");
        // Everything in `root` is the clone (it was missing or empty): take it away, so trying
        // again can go there; a folder you chose stays, empty.
        let removed =
            std::fs::remove_dir_all(root).and_then(|()| if existed { std::fs::create_dir(root) } else { Ok(()) });
        return Err(OpError::Invalid(match removed {
            Ok(()) => why,
            Err(e) => format!("{why}, and its clone at {} could not be removed: {e}", root.display()),
        }));
    }
    Ok(())
}

/// A new task checked against the vault and ready to write: its id, its file and what goes in it.
/// Checking needs the vault (the UI thread holds it); writing does not (off the UI thread).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    pub id: TaskId,
    pub path: PathBuf,
    pub contents: String,
}

/// Checks a new task against the vault without writing anything.
pub fn check_task(root: &Path, vault: &Vault, new: &NewTask<'_>) -> Result<Ready, OpError> {
    let board =
        vault.board(new.board).ok_or_else(|| OpError::Invalid(format!("no board `{}` in this vault", new.board)))?;
    let status = new.status.unwrap_or(&board.config().columns[0]);
    check_column(board, status)?;
    let id = match new.id {
        Some(raw) => {
            let id = TaskId::parse(raw).map_err(|e| OpError::Invalid(e.to_string()))?;
            // `infra/README` is how the vault tells two files apart, not a file's name.
            if id.name() != id.as_str() {
                return Err(OpError::Invalid(InvalidId(raw.to_string()).to_string()));
            }
            if vault.is_taken(id.as_str()) {
                let boards: Vec<&str> = vault.boards().filter(|b| b.task(&id).is_some()).map(|b| b.name()).collect();
                return Err(OpError::Invalid(format!("`{id}` is already a task in {}", boards.join(", "))));
            }
            id
        }
        None => suggest_id(root, vault, board.name(), new.title),
    };
    let mut contents = Task::template(new.template, new.title, status, new.created, new.spec).map_err(edit_refused)?;
    if !new.repos.is_empty() {
        let mut task = Task::from_raw(&contents);
        let repos = new.repos.iter().map(|repo| repo.to_string()).collect();
        task.set_field("repos", Value::List(repos)).map_err(edit_refused)?;
        contents = task.to_raw().to_string();
    }
    Ok(Ready { path: task_path(root, board.name(), &id), id, contents })
}

/// Writes a checked task, never over a file already there.
pub fn write_task(ready: &Ready) -> Result<(), OpError> {
    write_new(&ready.path, ready.contents.as_bytes()).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => OpError::Invalid(format!(
            "a file `{}.md` is already in {}",
            ready.id,
            ready.path.parent().map(|p| p.display().to_string()).unwrap_or_default()
        )),
        _ => OpError::Io(e),
    })
}

/// Moves a task to another column of its board: started with no assignee, yours (`you`).
pub fn move_task(
    root: &Path,
    vault: &Vault,
    reference: &str,
    status: &str,
    you: &Finder,
) -> Result<(Task, Assigned), OpError> {
    edit_task(root, vault, reference, &[Edit::Field("status".into(), Value::Text(status.into()))], you)
}

/// A task moved to another board: where from and to, its file there, and what is left to say.
#[derive(Debug)]
pub struct MovedToBoard {
    pub from: String,
    pub to: String,
    pub path: PathBuf,
    pub task: Task,
    /// The files it changed, as the vault takes them: its old file removed, its new one written.
    pub changes: Vec<Change>,
    /// What could not follow it (its folder, its space's), said; the move stands.
    pub trouble: Option<String>,
    /// Started by the move with no assignee: yours, in the same write.
    pub assigned: Assigned,
}

/// Moves a task to `board`, whoever asks (a drop, `atl`, an agent): its file as written, its
/// `status:` line alone rewritten when it must be; then its folder under `work`, its copies told
/// where they went, and its saved space with it. It keeps its column when `board` has it, else
/// lands in its first, unless `status` names one of `board`'s. Never over another task's file.
/// `edits` (its other changes, not its status) are made in the same write, or nothing moves.
/// On its board already, only its column and `edits`, if any. Started by it with no assignee, it
/// is yours (`you`), as any move. Git: off the UI thread.
#[allow(clippy::too_many_arguments)]
pub fn move_to_board(
    root: &Path,
    vault: &Vault,
    work: &Path,
    reference: &str,
    board: &str,
    status: Option<&str>,
    edits: &[Edit],
    you: &Finder,
) -> Result<MovedToBoard, OpError> {
    let (from, summary) = vault.resolve(reference).map_err(|e| OpError::Invalid(format!("`{reference}`: {e}")))?;
    if from.name() == board {
        let path = task_path(root, board, &summary.id);
        let column = status.map(|status| Edit::Field("status".into(), Value::Text(status.into())));
        let all: Vec<Edit> = column.into_iter().chain(edits.iter().cloned()).collect();
        let (task, assigned) = match all.is_empty() {
            true => (Task::load(&path).map_err(OpError::File)?, Assigned::Kept),
            false => edit_task(root, vault, reference, &all, you)?,
        };
        let (from, to) = (board.to_string(), board.to_string());
        return Ok(MovedToBoard { from, to, path, task, changes: Vec::new(), trouble: None, assigned });
    }
    let planned = check_board_move(root, vault, reference, board, status)?;
    let me = |task: &Task| you.of(&planned.to, &planned.id, task);
    let mut moved = write_board_move(&planned, edits, &me)?;
    moved.trouble = follow_folder(root, work, &moved.from, &moved.to, &summary.id).err();
    Ok(moved)
}

/// A move to another board checked against the vault, ready to write: the task, where it is and
/// where it goes, and the column it lands in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardMove {
    pub id: TaskId,
    pub from: String,
    pub to: String,
    pub status: String,
    old: PathBuf,
    new: PathBuf,
}

/// Checks a move to another board without writing anything: checking needs the vault (the UI
/// thread holds it), writing (`write_board_move`) does not.
pub fn check_board_move(
    root: &Path,
    vault: &Vault,
    reference: &str,
    board: &str,
    status: Option<&str>,
) -> Result<BoardMove, OpError> {
    let (from, summary) = vault.resolve(reference).map_err(|e| OpError::Invalid(format!("`{reference}`: {e}")))?;
    let to = vault.board(board).ok_or_else(|| OpError::Invalid(format!("no board `{board}` in this vault")))?;
    if from.name() == to.name() {
        return Err(OpError::Invalid(format!("`{}` is on board `{board}` already", summary.id)));
    }
    let columns = &to.config().columns;
    let landing = match status {
        Some(status) => {
            check_column(to, status)?;
            status
        }
        None => summary.status.as_deref().filter(|own| columns.iter().any(|c| c == own)).unwrap_or(&columns[0]),
    };
    Ok(BoardMove {
        id: summary.id.clone(),
        from: from.name().to_string(),
        to: to.name().to_string(),
        status: landing.to_string(),
        old: task_path(root, from.name(), &summary.id),
        new: task_path(root, to.name(), &summary.id),
    })
}

/// Writes a checked move's file to its new board, `edits` made in the same write, and, started by
/// it with no assignee, `you` (`you::just_started`); its folder and its space follow apart
/// (`follow_folder`), as they do a move made any other way. Disk: off the UI thread.
pub fn write_board_move(
    planned: &BoardMove,
    edits: &[Edit],
    you: &dyn Fn(&Task) -> Option<String>,
) -> Result<MovedToBoard, OpError> {
    let BoardMove { id, from, to, status, old, new } = planned;
    let raw = std::fs::read_to_string(old).map_err(OpError::Io)?;
    let mut task = Task::from_raw(&raw);
    let was = task.status().map(String::from);
    if task.status() != Some(status) {
        task.set_status(status).map_err(edit_error)?;
    }
    apply(&mut task, edits).map_err(edit_error)?;
    let assigned = match crate::you::just_started(was.as_deref(), &task) {
        true => {
            let me = you(&task);
            crate::you::assign(&mut task, me).map_err(edit_error)?
        }
        false => Assigned::Kept,
    };
    write_new(new, task.to_raw().as_bytes()).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => {
            OpError::Invalid(format!("board `{to}` already has a task `{}`: nothing moved", id.name()))
        }
        _ => OpError::Io(e),
    })?;
    if let Err(e) = std::fs::remove_file(old) {
        // Never on two boards: the copy written goes back; one that will not is said.
        let said = match std::fs::remove_file(new) {
            Ok(()) => format!("{} could not leave {from}: {e}: nothing moved", id.name()),
            Err(back) => format!(
                "{} could not leave {from}: {e}; its copy on {to} could not be taken back ({back}): it is on both",
                id.name()
            ),
        };
        return Err(OpError::Io(io::Error::new(e.kind(), said)));
    }
    let relative = |board: &str| crate::vault::task_path(board, id);
    let changes = vec![
        Change::Removed { path: relative(from) },
        Change::Written {
            path: relative(to),
            contents: task.to_raw().to_string(),
            modified: Some(std::time::SystemTime::now()),
        },
    ];
    Ok(MovedToBoard { from: from.clone(), to: to.clone(), path: new.clone(), task, changes, trouble: None, assigned })
}

/// A task's folder under `work` moved from board `from`'s to `to`'s, and its saved space with it:
/// what could not be, said. Git: off the UI thread.
pub fn follow_folder(root: &Path, work: &Path, from: &str, to: &str, id: &TaskId) -> Result<(), String> {
    let moved = crate::task_folder::move_task(work, from, to, id)
        .map_err(|why| format!("its folder stayed on {from}: {why}"))?;
    if !moved {
        return Ok(());
    }
    // Its panes' folders as the system says them (`/private/var`), or as Atelier was given them.
    let real = work.canonicalize().ok().filter(|real| real != work);
    for work in std::iter::once(work).chain(real.as_deref()) {
        let (old, new) = (crate::task_folder::dir(work, from, id), crate::task_folder::dir(work, to, id));
        crate::space_file::folder_moved(root, id, &old, &new)
            .map_err(|why| format!("its space reopens in its task folder: {why}"))?;
    }
    Ok(())
}

/// Applies `edits` to a task in one write: all of them, or none if one is refused. One that starts
/// it, with no assignee, makes it yours in the same write (`you::edit_file`).
pub fn edit_task(
    root: &Path,
    vault: &Vault,
    reference: &str,
    edits: &[Edit],
    you: &Finder,
) -> Result<(Task, Assigned), OpError> {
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
    // Started by this edit with no assignee: yours, in the same write.
    let me = |task: &Task| you.of(board.name(), &summary.id, task);
    crate::you::edit_file(&path, |task| apply(task, edits), &me).map_err(OpError::File)
}

/// `edits` made to `task` in memory: all of them, or the first refused.
fn apply(task: &mut Task, edits: &[Edit]) -> Result<(), EditError> {
    for edit in edits {
        match edit {
            Edit::Title(title) => task.set_title(title)?,
            Edit::Field(key, value) => task.set_field(key, value.clone())?,
        }
    }
    Ok(())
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
