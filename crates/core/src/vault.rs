//! The vault: every board and a summary of every task, kept current one file at a time
//! (decisions.md §4).
//!
//! Loading and updating share one path: each file is parsed on its own (in parallel when loading
//! from disk), then inserted. A file Atelier cannot read becomes a problem reported on that file;
//! it never stops its board from loading.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::{fmt, fs, io};

use crate::board::BoardConfig;
use crate::task::{Task, TaskId};

/// What a board shows of a task: read once, updated when its file changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskSummary {
    pub id: TaskId,
    pub title: Option<String>,
    pub status: Option<String>,
    pub assignee: Option<String>,
    pub tags: Vec<String>,
    /// The repos it works in (`repos:`), as written.
    pub repos: Vec<String>,
    /// When its file last changed, as the disk says; `None` for a vault built from text.
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    name: String,
    config: BoardConfig,
    tasks: BTreeMap<TaskId, TaskSummary>,
}

/// A file Atelier could not use, by its path relative to the vault root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub path: PathBuf,
    pub message: String,
}

/// A change to one file or folder. Paths are relative to the vault root (`boards/core/fix-auth.md`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A file's contents, and when it last changed if the disk said.
    Written {
        path: PathBuf,
        contents: String,
        modified: Option<SystemTime>,
    },
    Removed {
        path: PathBuf,
    },
    /// A file, or a board's folder, there but not read: what was last read of it stays, and
    /// `why` is said. `again` when the system ran short (`Too many open files`): read again soon,
    /// not only when it next changes.
    Unread {
        path: PathBuf,
        why: String,
        again: bool,
    },
}

impl Change {
    /// `path` (a file or a board's folder) could not be read for `error`.
    pub fn unread(path: &Path, error: &io::Error) -> Change {
        let (why, again) = unread_reason(path, error);
        Change::Unread { path: path.to_path_buf(), why, again }
    }

    /// The file or folder it is about, relative to the vault root.
    pub fn path(&self) -> &Path {
        let (Change::Written { path, .. } | Change::Removed { path } | Change::Unread { path, .. }) = self;
        path
    }
}

/// What a change on disk means for the vault, from its path alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// Not the vault's: `.atelier/`, `.git/`, a file outside `boards/`.
    Ignore,
    /// One file in a board, relative to the vault root: read it again (or drop it if gone).
    File(PathBuf),
    /// A board folder came, went or was renamed, or the system lost track: load the vault again.
    Reload,
    /// The vault's `repos.yml` (`crate::repos_file`): versioned like a board's file, read where it
    /// is used.
    Repos,
}

/// What the change at `path` (absolute, under `root`) means for the vault; `rescan` when the
/// system lost track below it.
pub fn refresh_for(root: &Path, path: &Path, rescan: bool) -> Refresh {
    let Ok(relative) = path.strip_prefix(root) else { return Refresh::Ignore };
    let depth = relative.components().count();
    let in_boards = relative.starts_with("boards");
    match depth {
        0 if rescan => Refresh::Reload,
        1 if relative == Path::new(crate::repos_file::FILE) => Refresh::Repos,
        _ if !in_boards => Refresh::Ignore,
        _ if rescan => Refresh::Reload,
        1 | 2 => Refresh::Reload,
        3 => Refresh::File(relative.to_path_buf()),
        _ => Refresh::Ignore,
    }
}

/// Why an id names no single task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindError {
    Missing,
    /// The id is in several boards (a file copied by hand); name it `board/id`.
    Ambiguous(Vec<String>),
}

impl fmt::Display for FindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FindError::Missing => write!(f, "no task has this id"),
            FindError::Ambiguous(boards) => {
                write!(f, "this id is in several boards ({}): use board/id", boards.join(", "))
            }
        }
    }
}

impl std::error::Error for FindError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vault {
    boards: BTreeMap<String, Board>,
    /// The boards each id is in: one, as `qualify` keeps it.
    ids: HashMap<TaskId, BTreeSet<String>>,
    /// The boards each file name is in: what `qualify` reads, so a change costs its name's boards,
    /// never a walk of the vault.
    names: HashMap<String, BTreeSet<String>>,
    /// Files that could not be read, and why.
    problems: BTreeMap<PathBuf, String>,
    /// Files and board folders there but not read, shown as last read: whether to read them again
    /// soon (the system ran short), else when they next change.
    unread: BTreeMap<PathBuf, bool>,
}

/// Where the vault lives: `ATELIER_VAULT` if set (a leading `~/` is the home folder), otherwise
/// `~/Atelier`.
pub fn default_root(override_root: Option<&str>, home: Option<&Path>) -> Option<PathBuf> {
    match override_root.filter(|root| !root.is_empty()) {
        Some("~") => home.map(Path::to_path_buf),
        Some(root) => match root.strip_prefix("~/") {
            Some(rest) => home.map(|home| home.join(rest)),
            None => Some(PathBuf::from(root)),
        },
        None => home.map(|home| home.join("Atelier")),
    }
}

/// Whether `root` holds a vault: a `boards` folder, not just any folder by that name (on a
/// case-insensitive disk, `~/Atelier` is also a code repo called `~/atelier`).
pub fn is_vault(root: &Path) -> bool {
    root.join("boards").is_dir()
}

/// What a path in the vault is.
enum Kind<'a> {
    Board(&'a str),
    Config(&'a str),
    /// A task file: its board and its file name without `.md`.
    Task(&'a str, &'a str),
    Other,
}

fn kind(path: &Path) -> Kind<'_> {
    let parts: Option<Vec<&str>> = path.components().map(|c| c.as_os_str().to_str()).collect();
    let visible = |name: &str| !name.starts_with('.');
    match parts.as_deref() {
        Some(["boards", board]) if visible(board) => Kind::Board(board),
        Some(["boards", board, "board.yml"]) if visible(board) => Kind::Config(board),
        Some(["boards", board, file]) if visible(board) && visible(file) => match file.strip_suffix(".md") {
            Some(stem) => Kind::Task(board, stem),
            None => Kind::Other,
        },
        _ => Kind::Other,
    }
}

/// The board and the name a task file is known by, from its path in the vault
/// (`boards/<board>/<name>.md`); `None` for any other path.
pub fn task_file_at(path: &Path) -> Option<(&str, &str)> {
    match kind(path) {
        Kind::Task(board, name) => Some((board, name)),
        _ => None,
    }
}

/// One file, parsed on its own so loading can parse many in parallel.
enum Parsed {
    Config {
        board: String,
        config: Result<BoardConfig, String>,
    },
    Task {
        board: String,
        path: PathBuf,
        stem: String,
        task: Result<TaskSummary, String>,
    },
    /// There, but not read (`Change::Unread`).
    Unread {
        path: PathBuf,
        why: String,
        again: bool,
    },
    Other,
}

fn parse(path: &Path, contents: &str) -> Parsed {
    match kind(path) {
        Kind::Config(board) => Parsed::Config {
            board: board.to_string(),
            config: BoardConfig::from_raw(contents).map_err(|e| format!("{e}; the board uses the default columns")),
        },
        Kind::Task(board, stem) => {
            let task = TaskId::parse(stem)
                .map_err(|_| {
                    "a task's file name is its id: lowercase letters, digits and single hyphens, like `fix-auth.md`"
                        .to_string()
                })
                .map(|id| TaskSummary::new(id, &Task::from_raw(contents)));
            Parsed::Task { board: board.to_string(), path: path.to_path_buf(), stem: stem.to_string(), task }
        }
        Kind::Board(_) | Kind::Other => Parsed::Other,
    }
}

/// A parsed task given the time its file last changed.
fn dated(mut parsed: Parsed, modified: Option<SystemTime>) -> Parsed {
    if let Parsed::Task { task: Ok(summary), .. } = &mut parsed {
        summary.modified = modified;
    }
    parsed
}

/// Reads and parses `files` (relative to `root`) on every core, in their given order. The time a
/// file last changed comes from the open file, at no extra lookup by path.
fn parse_in_parallel(root: &Path, files: &[PathBuf]) -> Vec<Parsed> {
    let read = |path: &PathBuf| {
        let read = fs::File::open(root.join(path)).and_then(|mut file| {
            let mut contents = String::new();
            io::Read::read_to_string(&mut file, &mut contents)?;
            Ok((contents, file.metadata().and_then(|m| m.modified()).ok()))
        });
        match read {
            Ok((contents, modified)) => dated(parse(path, &contents), modified),
            Err(e) => unreadable(path, &e),
        }
    };
    in_parallel(files, read)
}

/// `each` of `items`, in order, on as many threads as the Mac has (a few dozen items stay on one):
/// reading thousands of small files is waiting on the disk, not on one core.
pub(crate) fn in_parallel<T: Sync, R: Send>(items: &[T], each: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let chunk = items.len().div_ceil(threads).max(64);
    let each = &each;
    std::thread::scope(|scope| {
        let workers: Vec<_> =
            items.chunks(chunk).map(|chunk| scope.spawn(move || chunk.iter().map(each).collect::<Vec<_>>())).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("reading a file never panics")).collect()
    })
}

/// A file that exists but cannot be read as text.
fn unreadable(path: &Path, error: &io::Error) -> Parsed {
    let (why, again) = unread_reason(path, error);
    Parsed::Unread { path: path.to_path_buf(), why, again }
}

/// Why `path` (a file or a board's folder) could not be read, as the status bar says it, and
/// whether to read it again soon: when the system ran short of open files, which passes.
fn unread_reason(path: &Path, error: &io::Error) -> (String, bool) {
    let what = match kind(path) {
        Kind::Board(_) => "this board's folder",
        _ if path == Path::new(BOARDS) => "the boards folder",
        _ => "this file",
    };
    (format!("cannot read {what}: {error}"), ran_short(error))
}

/// `EMFILE` and `ENFILE`, the same numbers on macOS and Linux: too many files open, in this
/// process or in the system.
fn ran_short(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(23 | 24))
}

impl TaskSummary {
    fn new(id: TaskId, task: &Task) -> TaskSummary {
        TaskSummary {
            id,
            title: task.title().map(str::to_string),
            status: task.status().map(str::to_string),
            assignee: task.assignee().map(str::to_string),
            tags: task.tags().into_iter().map(str::to_string).collect(),
            repos: task.repos().into_iter().map(str::to_string).collect(),
            modified: None,
        }
    }
}

impl Vault {
    /// A vault from files given as (path relative to the vault root, contents).
    pub fn from_raw<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vault {
        let mut vault = Vault::default();
        for (path, contents) in files {
            vault.insert(parse(Path::new(path), contents));
        }
        vault
    }

    /// Reads the vault at `root` from disk, parsing files in parallel. Fails only when `root` is
    /// not there; every file it cannot use becomes a problem.
    pub fn load(root: &Path) -> io::Result<Vault> {
        let mut vault = Vault::default();
        let boards = match fs::read_dir(root.join(BOARDS)) {
            Ok(boards) => boards,
            Err(e) if e.kind() == io::ErrorKind::NotFound && root.is_dir() => return Ok(vault),
            // The system ran short: read again soon, every board kept meanwhile (`keep_unread`).
            Err(e) if ran_short(&e) => {
                vault.apply(Change::unread(Path::new(BOARDS), &e));
                return Ok(vault);
            }
            Err(e) => return Err(e),
        };

        let mut files = Vec::new();
        for entry in boards {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else { continue };
            let relative = Path::new("boards").join(&name);
            if !matches!(kind(&relative), Kind::Board(_)) || !entry.path().is_dir() {
                continue;
            }
            vault.board_mut(&name);
            match fs::read_dir(entry.path()) {
                Ok(entries) => {
                    for file in entries {
                        let file = match file {
                            Ok(file) => file,
                            Err(e) => {
                                let why = format!("cannot list every file here: {e}");
                                vault.mark_unread(relative.clone(), why, ran_short(&e));
                                continue;
                            }
                        };
                        let Ok(file_name) = file.file_name().into_string() else { continue };
                        let path = relative.join(file_name);
                        // The listing already knows the type; only a symlink needs a look at its target.
                        let is_file =
                            file.file_type().is_ok_and(|t| t.is_file() || (t.is_symlink() && file.path().is_file()));
                        if !matches!(kind(&path), Kind::Other) && is_file {
                            files.push(path);
                        }
                    }
                }
                Err(e) => {
                    vault.apply(Change::unread(&relative, &e));
                }
            }
        }

        for parsed in parse_in_parallel(root, &files) {
            vault.insert(parsed);
        }
        Ok(vault)
    }

    /// Moves a task to `status` in memory, as of `modified`: what the screen shows the moment a
    /// move is asked, before its file is written. Returns its board.
    pub fn set_status(&mut self, id: &TaskId, status: &str, modified: SystemTime) -> Option<String> {
        let board = self.find(id).ok()?.0.name().to_string();
        let task = self.boards.get_mut(&board)?.tasks.get_mut(id)?;
        task.status = Some(status.to_string());
        task.modified = Some(modified);
        Some(board)
    }

    /// Gives a task `title` in memory: what the screen shows the moment a rename is asked, before
    /// its file is written. Returns its board.
    pub fn set_title(&mut self, id: &TaskId, title: &str) -> Option<String> {
        let board = self.find(id).ok()?.0.name().to_string();
        self.boards.get_mut(&board)?.tasks.get_mut(id)?.title = Some(title.to_string());
        Some(board)
    }

    /// Updates the vault for one changed file or folder, without a rescan. Returns the board that
    /// changed, if any.
    pub fn apply(&mut self, change: Change) -> Option<String> {
        let path = change.path();
        debug_assert!(path.is_relative(), "vault changes are relative to its root: {}", path.display());
        match change {
            Change::Written { path, contents, modified } => self.insert(dated(parse(&path, &contents), modified)),
            Change::Removed { path } => self.remove(&path),
            Change::Unread { path, why, again } => self.mark_unread(path, why, again),
        }
    }

    /// What could not be read because the system ran short: to read again soon.
    pub fn to_read_again(&self) -> Vec<&Path> {
        self.unread.iter().filter(|(_, again)| **again).map(|(path, _)| path.as_path()).collect()
    }

    /// After a whole read, gives each file and board folder it could not read what `before` had of
    /// it: a read that failed never empties a board.
    pub fn keep_unread(&mut self, before: &Vault) {
        if self.unread.contains_key(Path::new(BOARDS)) {
            for board in before.boards.values() {
                if !self.boards.contains_key(&board.name) {
                    self.boards.insert(board.name.clone(), Board { tasks: BTreeMap::new(), ..board.clone() });
                    for task in board.tasks.values() {
                        self.put_task(&board.name, task.id.name(), task.clone());
                    }
                }
            }
        }
        let unread: Vec<PathBuf> = self.unread.keys().cloned().collect();
        for path in unread {
            match kind(&path) {
                Kind::Board(board) => {
                    let Some(was) = before.boards.get(board) else { continue };
                    if self.board_mut(board).config == BoardConfig::default() {
                        self.board_mut(board).config = was.config.clone();
                    }
                    for task in was.tasks.values() {
                        if self.boards.get(board).and_then(|b| b.task_named(task.id.name())).is_none() {
                            self.put_task(board, task.id.name(), task.clone());
                        }
                    }
                }
                Kind::Task(board, stem) => {
                    let was = before.boards.get(board).and_then(|b| b.task_named(stem));
                    if let Some(task) =
                        was.filter(|_| self.boards.get(board).and_then(|b| b.task_named(stem)).is_none())
                    {
                        self.put_task(board, stem, task.clone());
                    }
                }
                Kind::Config(board) => {
                    if let Some(was) = before.boards.get(board) {
                        self.board_mut(board).config = was.config.clone();
                    }
                }
                Kind::Other => {}
            }
        }
    }

    /// Says `path` (a file or a board's folder) was not read, keeping what was last read of it.
    fn mark_unread(&mut self, path: PathBuf, why: String, again: bool) -> Option<String> {
        let board = match kind(&path) {
            Kind::Board(board) | Kind::Config(board) | Kind::Task(board, _) => Some(board.to_string()),
            Kind::Other if path == Path::new(BOARDS) => None,
            Kind::Other => return None,
        };
        if let Some(board) = &board {
            self.board_mut(board);
        }
        self.problems.insert(path.clone(), why);
        self.unread.insert(path, again);
        board
    }

    /// Puts a task read elsewhere on `board`, under its file name `stem`.
    fn put_task(&mut self, board: &str, stem: &str, task: TaskSummary) {
        self.ids.entry(task.id.clone()).or_default().insert(board.to_string());
        self.names.entry(stem.to_string()).or_default().insert(board.to_string());
        self.board_mut(board).tasks.insert(task.id.clone(), task);
        self.qualify(stem);
    }

    /// Makes one file (`path`, relative to the root) what it is in `from`: its task or its absence,
    /// a board's columns, its problem. For a reload that must not undo what was read after it
    /// began. Returns its board.
    pub fn keep(&mut self, from: &Vault, path: &Path) -> Option<String> {
        match from.problems.get(path) {
            Some(message) => self.problems.insert(path.to_path_buf(), message.clone()),
            None => self.problems.remove(path),
        };
        match from.unread.get(path) {
            Some(again) => self.unread.insert(path.to_path_buf(), *again),
            None => self.unread.remove(path),
        };
        match kind(path) {
            Kind::Task(board, stem) => {
                self.forget_task(board, stem);
                let task = from.boards.get(board).and_then(|b| b.task_named(stem));
                if let Some(task) = task {
                    self.put_task(board, stem, task.clone());
                } else if from.problems.contains_key(path) {
                    self.board_mut(board);
                }
                Some(board.to_string())
            }
            Kind::Config(board) => {
                let config = from.boards.get(board).map(|b| b.config.clone()).unwrap_or_default();
                self.board_mut(board).config = config;
                Some(board.to_string())
            }
            Kind::Board(_) | Kind::Other => None,
        }
    }

    fn insert(&mut self, parsed: Parsed) -> Option<String> {
        match parsed {
            Parsed::Config { board, config } => {
                let path = config_path(&board);
                self.unread.remove(&path);
                let config = match config {
                    Ok(config) => {
                        self.problems.remove(&path);
                        config
                    }
                    Err(message) => {
                        self.problems.insert(path, message);
                        BoardConfig::default()
                    }
                };
                self.board_mut(&board).config = config;
                Some(board)
            }
            Parsed::Task { board, path, stem, task } => {
                self.forget_task(&board, &stem);
                self.unread.remove(&path);
                match task {
                    Ok(summary) => {
                        self.problems.remove(&path);
                        self.put_task(&board, &stem, summary);
                    }
                    Err(message) => {
                        self.problems.insert(path, message);
                        self.board_mut(&board);
                    }
                }
                Some(board)
            }
            Parsed::Unread { path, why, again } => self.mark_unread(path, why, again),
            Parsed::Other => None,
        }
    }

    fn remove(&mut self, path: &Path) -> Option<String> {
        match kind(path) {
            Kind::Board(name) => {
                let board = self.boards.remove(name)?;
                for id in board.tasks.keys() {
                    self.forget_id(id, name);
                    self.forget_name(id.name(), name);
                    self.qualify(id.name());
                }
                self.problems.retain(|problem, _| !problem.starts_with(path));
                self.unread.retain(|unread, _| !unread.starts_with(path));
                Some(board.name)
            }
            Kind::Config(name) => {
                self.problems.remove(path);
                self.unread.remove(path);
                let board = self.boards.get_mut(name)?;
                board.config = BoardConfig::default();
                Some(board.name.clone())
            }
            Kind::Task(name, stem) => {
                self.problems.remove(path);
                self.unread.remove(path);
                self.boards.contains_key(name).then(|| {
                    self.forget_task(name, stem);
                    name.to_string()
                })
            }
            Kind::Other => None,
        }
    }

    fn board_mut(&mut self, name: &str) -> &mut Board {
        self.boards.entry(name.to_string()).or_insert_with(|| Board {
            name: name.to_string(),
            config: BoardConfig::default(),
            tasks: BTreeMap::new(),
        })
    }

    /// Drops the task a board holds under a file name, if any.
    fn forget_task(&mut self, board: &str, stem: &str) {
        let Some(id) = self.boards.get(board).and_then(|b| b.key_of(stem)) else { return };
        if self.boards.get_mut(board).and_then(|b| b.tasks.remove(&id)).is_some() {
            self.forget_id(&id, board);
            self.forget_name(stem, board);
            self.qualify(stem);
        }
    }

    fn forget_name(&mut self, name: &str, board: &str) {
        if let Some(boards) = self.names.get_mut(name) {
            boards.remove(board);
            if boards.is_empty() {
                self.names.remove(name);
            }
        }
    }

    /// Gives the tasks named `name` their ids: the name while one board has it, the board and the
    /// name (`infra/README`) while several do, so an id always names one task.
    fn qualify(&mut self, name: &str) {
        let boards = self.names.get(name).into_iter().flatten();
        let holders: Vec<(String, TaskId)> =
            boards.filter_map(|board| Some((board.clone(), self.boards.get(board)?.key_of(name)?))).collect();
        let shared = holders.len() > 1;
        for (board, old) in holders {
            let wanted = if shared { format!("{board}/{name}") } else { name.to_string() };
            let Ok(new) = TaskId::parse(&wanted) else { continue };
            if new == old {
                continue;
            }
            let tasks = &mut self.boards.get_mut(&board).expect("a board just listed").tasks;
            if let Some(mut task) = tasks.remove(&old) {
                task.id = new.clone();
                tasks.insert(new.clone(), task);
            }
            self.forget_id(&old, &board);
            self.ids.entry(new).or_default().insert(board);
        }
    }

    fn forget_id(&mut self, id: &TaskId, board: &str) {
        if let Some(boards) = self.ids.get_mut(id) {
            boards.remove(board);
            if boards.is_empty() {
                self.ids.remove(id);
            }
        }
    }

    pub fn boards(&self) -> impl Iterator<Item = &Board> {
        self.boards.values()
    }

    /// The task a file holds (`boards/<board>/<id>.md`, relative to the vault), and the column it
    /// shows in: what a change to that file may have moved.
    pub fn column_at(&self, path: &Path) -> Option<(&Board, TaskId, String)> {
        let (board, name) = task_file_at(path)?;
        let board = self.board(board)?;
        let task = board.task_named(name)?;
        let column = board.column_of(task).to_string();
        Some((board, task.id.clone(), column))
    }

    pub fn board(&self, name: &str) -> Option<&Board> {
        self.boards.get(name)
    }

    /// The one task with this id, across every board.
    pub fn find(&self, id: &TaskId) -> Result<(&Board, &TaskSummary), FindError> {
        let boards = self.ids.get(id).ok_or(FindError::Missing)?;
        if boards.len() > 1 {
            return Err(FindError::Ambiguous(boards.iter().cloned().collect()));
        }
        let board = boards.iter().next().and_then(|name| self.boards.get(name)).ok_or(FindError::Missing)?;
        let task = board.tasks.get(id).ok_or(FindError::Missing)?;
        Ok((board, task))
    }

    /// The board a task is on.
    pub fn board_of(&self, id: &TaskId) -> Option<&str> {
        self.find(id).ok().map(|(board, _)| board.name())
    }

    /// The task a reference names: `id`, `board/id` when an id is in several boards, or a task's
    /// branch, `task/<id>`.
    pub fn resolve(&self, reference: &str) -> Result<(&Board, &TaskSummary), FindError> {
        // Its id (`README`, or `infra/README` for a name on several boards).
        if let Some(found) = TaskId::parse(reference).ok().and_then(|id| self.find(&id).ok()) {
            return Ok(found);
        }
        let tasks = || self.boards.values().flat_map(|b| b.tasks.values().map(move |t| (b, t)));
        let Some((board, name)) = reference.split_once('/') else {
            // A name several boards have: which one is said.
            let boards: Vec<String> = self.names.get(reference).into_iter().flatten().cloned().collect();
            return Err(if boards.len() > 1 { FindError::Ambiguous(boards) } else { FindError::Missing });
        };
        // A board and a name: the task of that name on that board.
        if let Some(board) = self.boards.get(board) {
            return board.task_named(name).map(|task| (board, task)).ok_or(FindError::Missing);
        }
        // A task's branch, `task/<id>`, its name cleaned up for git (`task/my-notes`).
        let mut branched = tasks().filter(|_| board == "task");
        branched.find(|(_, task)| task.id.branch() == reference).ok_or(FindError::Missing)
    }

    /// Whether an id is used anywhere in the vault: new ids must not be (§3).
    pub fn is_taken(&self, id: &str) -> bool {
        TaskId::parse(id).is_ok_and(|id| self.ids.contains_key(&id))
    }

    /// Every file Atelier could not use, and why, in path order. Walks every task: for the status
    /// bar and `atl`, not for a frame.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = self.problems.clone();
        let mut add = |path: PathBuf, message: String| {
            problems.entry(path).and_modify(|m| *m = format!("{m}; {message}")).or_insert(message);
        };
        for board in self.boards.values() {
            let columns = &board.config.columns;
            for (line, why) in board.config.bad_hooks.iter().chain(&board.config.bad_layouts) {
                add(config_path(&board.name), format!("line {line}: {why}"));
            }
            let laid = board.config.layouts.iter().flatten().map(|(column, _)| column);
            for column in laid.filter(|column| !columns.contains(column)) {
                add(
                    config_path(&board.name),
                    format!("a layout for `{column}` is never used: `{column}` is not a column of this board"),
                );
            }
            for (key, line) in &board.config.unknown_hooks {
                add(
                    config_path(&board.name),
                    format!("line {line}: `{key}` is not a hook Atelier runs (it knows `on_status`)"),
                );
            }
            for (status, _) in board.config.on_status.iter().filter(|(s, _)| !columns.contains(s)) {
                add(
                    config_path(&board.name),
                    format!("hooks for `{status}` never run: `{status}` is not a column of this board"),
                );
            }
        }
        problems.into_iter().map(|(path, message)| Problem { path, message }).collect()
    }
}

impl Board {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn config(&self) -> &BoardConfig {
        &self.config
    }

    pub fn tasks(&self) -> impl Iterator<Item = &TaskSummary> {
        self.tasks.values()
    }

    pub fn task(&self, id: &TaskId) -> Option<&TaskSummary> {
        self.tasks.get(id)
    }

    /// The column a task shows in: its status, or the first column when it has none or one this
    /// board does not have.
    /// The id its task named `name` (its file, without `.md`) has: the name, or its board and the
    /// name while another board has one too.
    fn key_of(&self, name: &str) -> Option<TaskId> {
        let plain = TaskId::parse(name).ok().filter(|id| self.tasks.contains_key(id));
        plain.or_else(|| TaskId::parse(&format!("{}/{name}", self.name)).ok().filter(|id| self.tasks.contains_key(id)))
    }

    /// Its task whose file is `name`.md.
    pub fn task_named(&self, name: &str) -> Option<&TaskSummary> {
        self.tasks.get(&self.key_of(name)?)
    }

    /// The column a task is in: the one its status names, else `no status`.
    pub fn column_of(&self, task: &TaskSummary) -> &str {
        let named = task.status.as_deref().and_then(|s| self.config.columns.iter().find(|c| *c == s));
        named.map_or(NO_STATUS, String::as_str)
    }

    /// Its columns as shown: `no status` first while a task is in it, then `board.yml`'s.
    pub fn shown_columns(&self) -> Vec<&str> {
        let any = self.tasks().any(|task| self.column_of(task) == NO_STATUS);
        let columns = self.config.columns.iter().map(String::as_str);
        any.then_some(NO_STATUS).into_iter().chain(columns).collect()
    }
}

/// The column of a task whose status is none of its board's columns, or that has none: shown first
/// on its board while it holds a task; cards leave it, none is put in it.
pub const NO_STATUS: &str = "no status";

/// The folder of a vault's boards, relative to its root.
const BOARDS: &str = "boards";

/// Where a board's `board.yml` is, relative to the vault root.
pub fn config_path(board: &str) -> PathBuf {
    Path::new("boards").join(board).join("board.yml")
}

/// Where a task's file is, relative to the vault root: `boards/<board>/<id>.md`.
pub fn task_path(board: &str, id: &TaskId) -> PathBuf {
    Path::new("boards").join(board).join(format!("{}.md", id.name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> TaskId {
        TaskId::parse(s).unwrap()
    }

    #[test]
    fn a_task_file_is_known_by_its_path_alone() {
        assert_eq!(task_file_at(Path::new("boards/web/fix.md")), Some(("web", "fix")));
        assert_eq!(task_file_at(Path::new("boards/web/board.yml")), None);
        assert_eq!(task_file_at(Path::new("boards/web/notes/fix.md")), None, "not a board's own");
        assert_eq!(task_file_at(Path::new("boards/web/.fix.md")), None, "hidden, as the vault reads it");
        assert_eq!(task_file_at(Path::new("work/web/fix.md")), None);
    }

    fn task(title: &str, status: &str) -> String {
        format!("---\nstatus: {status}\nassignee: david\ntags: [a]\n---\n\n# {title}\n")
    }

    fn written(path: &str, contents: &str) -> Change {
        Change::Written { path: path.into(), contents: contents.into(), modified: None }
    }

    fn problem_paths(vault: &Vault) -> Vec<String> {
        vault.problems().into_iter().map(|p| p.path.to_string_lossy().into_owned()).collect()
    }

    fn sample() -> Vault {
        let undo = task("Undo for task moves", "todo");
        let drag = task("Drag cards", "in-progress");
        let landing = task("Landing page", "todo");
        Vault::from_raw([
            ("boards/monom-core/board.yml", "columns: [todo, in-progress, done]\n"),
            ("boards/monom-core/undo-task-moves.md", undo.as_str()),
            ("boards/monom-core/drag-cards.md", drag.as_str()),
            ("boards/website/landing-page.md", landing.as_str()),
        ])
    }

    #[test]
    fn a_task_file_says_which_task_it_is_and_its_column() {
        let vault = Vault::from_raw([
            ("boards/b/board.yml", "columns: [todo, doing, done]\n"),
            ("boards/b/fix-auth.md", "---\nstatus: doing\n---\n# Fix\n"),
        ]);
        let (board, id, column) = vault.column_at(Path::new("boards/b/fix-auth.md")).expect("a task");
        assert_eq!((board.name(), id.as_str(), column.as_str()), ("b", "fix-auth", "doing"));
        assert!(vault.column_at(Path::new("boards/b/board.yml")).is_none());
        assert!(vault.column_at(Path::new("boards/b/gone.md")).is_none());
        assert!(vault.column_at(Path::new("README.md")).is_none());
    }

    #[test]
    fn a_task_knows_its_repos() {
        let vault =
            Vault::from_raw([("boards/b/x.md", "---\nrepos:\n  - github.com/org/api\n  - github.com/org/web\n---\n")]);
        let (_, task) = vault.find(&id("x")).unwrap();
        assert_eq!(task.repos, ["github.com/org/api", "github.com/org/web"]);
    }

    #[test]
    fn a_task_is_on_one_board() {
        let vault = sample();
        assert_eq!(vault.board_of(&id("landing-page")), Some("website"));
        assert_eq!(vault.board_of(&id("nowhere")), None);
    }

    #[test]
    fn a_task_moves_in_memory_before_its_file_is_written() {
        let mut vault = sample();
        let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(9);
        assert_eq!(vault.set_status(&id("undo-task-moves"), "done", now), Some("monom-core".to_string()));
        let (_, task) = vault.find(&id("undo-task-moves")).unwrap();
        assert_eq!((task.status.as_deref(), task.modified), (Some("done"), Some(now)));
        assert_eq!(vault.set_status(&id("nowhere"), "done", now), None, "no such task");
    }

    #[test]
    fn a_task_is_retitled_in_memory_before_its_file_is_written() {
        let mut vault = sample();
        assert_eq!(vault.set_title(&id("undo-task-moves"), "Undo a move"), Some("monom-core".to_string()));
        let (_, task) = vault.find(&id("undo-task-moves")).unwrap();
        assert_eq!(task.title.as_deref(), Some("Undo a move"));
        assert_eq!(vault.set_title(&id("nowhere"), "Anything"), None, "no such task");
    }

    #[test]
    fn one_file_is_kept_from_another_vault_and_nothing_else() {
        // `newer` knows more about some files than `vault`, read from disk a moment earlier.
        let mut vault = sample();
        let mut newer = sample();
        newer.apply(written("boards/monom-core/undo-task-moves.md", &task("Undo", "done")));
        newer.apply(written("boards/monom-core/drag-cards.md", &task("Drag", "done")));
        newer.apply(Change::Removed { path: "boards/website/landing-page.md".into() });
        newer.apply(written("boards/monom-core/board.yml", "columns: [todo, done]\n"));
        newer.apply(written("boards/new/board.yml", "columns: [a, a]\n"));

        assert_eq!(vault.keep(&newer, Path::new("boards/monom-core/undo-task-moves.md")), Some("monom-core".into()));
        let status = |vault: &Vault, task: &str| vault.find(&id(task)).ok().and_then(|(_, t)| t.status.clone());
        assert_eq!(status(&vault, "undo-task-moves").as_deref(), Some("done"));
        assert_eq!(status(&vault, "drag-cards").as_deref(), Some("in-progress"), "only the file named");

        assert_eq!(vault.keep(&newer, Path::new("boards/website/landing-page.md")), Some("website".into()));
        assert!(vault.find(&id("landing-page")).is_err(), "gone there, gone here");

        vault.keep(&newer, Path::new("boards/monom-core/board.yml"));
        assert_eq!(vault.board("monom-core").unwrap().config().columns, ["todo", "done"]);

        vault.keep(&newer, Path::new("boards/new/board.yml"));
        assert!(problem_paths(&vault).contains(&"boards/new/board.yml".into()), "a problem comes with its file");
        assert_eq!(vault.keep(&newer, Path::new("notes.txt")), None);
    }

    #[test]
    fn a_file_that_cannot_be_read_keeps_what_was_last_read_of_it_until_it_can() {
        let mut vault = sample();
        let path = Path::new("boards/monom-core/drag-cards.md");
        let short = io::Error::from_raw_os_error(24);
        assert_eq!(vault.apply(Change::unread(path, &short)).as_deref(), Some("monom-core"));
        let (_, kept) = vault.find(&id("drag-cards")).expect("still on its board");
        assert_eq!(kept.title.as_deref(), Some("Drag cards"), "as last read");
        assert_eq!(problem_paths(&vault), ["boards/monom-core/drag-cards.md"], "and said");
        assert_eq!(vault.to_read_again(), [path], "the system ran short: read again soon");

        vault.apply(written("boards/monom-core/drag-cards.md", &task("Drag", "done")));
        assert_eq!(vault.find(&id("drag-cards")).unwrap().1.status.as_deref(), Some("done"));
        assert!(vault.problems().is_empty() && vault.to_read_again().is_empty(), "read: nothing to say");

        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        vault.apply(Change::unread(path, &denied));
        assert!(vault.is_taken("drag-cards"), "kept");
        assert!(vault.to_read_again().is_empty(), "read again when it changes, not before");
        vault.apply(Change::unread(Path::new("boards/new/fresh.md"), &short));
        assert!(vault.board("new").is_some_and(|b| b.tasks().count() == 0), "nothing read yet, nothing shown");
    }

    #[test]
    fn a_board_whose_folder_cannot_be_read_keeps_its_tasks_as_last_read() {
        let before = sample();
        // Read again whole, the board's folder could not be listed.
        let landing = task("Landing page", "todo");
        let mut again = Vault::from_raw([("boards/website/landing-page.md", landing.as_str())]);
        again.apply(Change::unread(Path::new("boards/monom-core"), &io::Error::from_raw_os_error(24)));
        assert_eq!(again.board("monom-core").unwrap().tasks().count(), 0, "read alone, nothing is there");
        again.keep_unread(&before);
        let core = again.board("monom-core").unwrap();
        assert_eq!(core.tasks().count(), 2, "its tasks, as last read");
        assert_eq!(core.config().columns, ["todo", "in-progress", "done"], "and its columns");
        assert!(again.is_taken("drag-cards"));
        assert_eq!(problem_paths(&again), ["boards/monom-core"], "said");
        assert_eq!(again.to_read_again(), [Path::new("boards/monom-core")]);
        let mut read = Vault::from_raw([("boards/website/board.yml", "columns: [a]\n")]);
        read.keep_unread(&before);
        assert!(!read.is_taken("drag-cards"), "nothing unread, nothing kept: gone is gone");
    }

    #[test]
    fn a_vault_whose_boards_folder_cannot_be_read_keeps_every_board_as_last_read() {
        let before = sample();
        let mut again = Vault::default();
        again.apply(Change::unread(Path::new("boards"), &io::Error::from_raw_os_error(24)));
        again.keep_unread(&before);
        assert_eq!(again.boards().count(), 2, "every board");
        assert!(again.is_taken("drag-cards") && again.is_taken("landing-page"));
        assert_eq!(problem_paths(&again), ["boards"]);
        assert_eq!(again.to_read_again(), [Path::new("boards")]);
    }

    #[test]
    fn a_change_on_disk_means_one_file_a_reload_or_nothing() {
        let root = Path::new("/v");
        let refresh = |path: &str| refresh_for(root, Path::new(path), false);
        assert_eq!(refresh("/v/boards/b/fix-auth.md"), Refresh::File("boards/b/fix-auth.md".into()));
        assert_eq!(refresh("/v/boards/b/board.yml"), Refresh::File("boards/b/board.yml".into()));
        assert_eq!(refresh("/v/boards/b"), Refresh::Reload, "a board folder");
        assert_eq!(refresh("/v/boards"), Refresh::Reload);
        assert_eq!(refresh("/v/boards/b/notes/deep.md"), Refresh::Ignore, "boards hold files, not folders");
        assert_eq!(refresh("/v/.atelier/spaces/x.json"), Refresh::Ignore, "our own state");
        assert_eq!(refresh("/v/.git/index"), Refresh::Ignore);
        assert_eq!(refresh("/v/README.md"), Refresh::Ignore);
        assert_eq!(refresh("/v/repos.yml"), Refresh::Repos, "how each repo's copy is set up");
        assert_eq!(refresh("/v/boards/repos.yml"), Refresh::Reload, "not there");
        assert_eq!(refresh("/elsewhere/boards/b/x.md"), Refresh::Ignore);
        assert_eq!(refresh("/v"), Refresh::Ignore, "the root itself changing says nothing");
        assert_eq!(refresh_for(root, Path::new("/v/boards/b/x.md"), true), Refresh::Reload, "lost track");
        assert_eq!(refresh_for(root, Path::new("/v"), true), Refresh::Reload);
    }

    #[test]
    fn lists_boards_and_their_tasks() {
        let vault = sample();
        assert_eq!(vault.boards().map(Board::name).collect::<Vec<_>>(), ["monom-core", "website"]);
        let core = vault.board("monom-core").unwrap();
        assert_eq!(core.config().columns, ["todo", "in-progress", "done"]);
        let undo = core.task(&id("undo-task-moves")).unwrap();
        assert_eq!(undo.title.as_deref(), Some("Undo for task moves"));
        assert_eq!(undo.status.as_deref(), Some("todo"));
        assert_eq!(undo.assignee.as_deref(), Some("david"));
        assert_eq!(undo.tags, ["a"]);
        assert_eq!(vault.board("website").unwrap().config(), &BoardConfig::default());
        assert!(vault.problems().is_empty());
    }

    #[test]
    fn finds_tasks_by_id_across_boards() {
        let vault = sample();
        let (board, task) = vault.find(&id("landing-page")).unwrap();
        assert_eq!((board.name(), task.id.as_str()), ("website", "landing-page"));
        assert_eq!(vault.find(&id("nope")), Err(FindError::Missing));
        assert!(vault.is_taken("drag-cards") && !vault.is_taken("drag"));
    }

    #[test]
    fn resolves_an_id_or_a_board_and_id() {
        let t = task("T", "todo");
        let vault = Vault::from_raw([
            ("boards/a/copied.md", t.as_str()),
            ("boards/b/copied.md", t.as_str()),
            ("boards/a/solo.md", t.as_str()),
        ]);
        assert_eq!(vault.resolve("solo").unwrap().0.name(), "a");
        assert_eq!(vault.resolve("b/copied").unwrap().0.name(), "b");
        assert!(matches!(vault.resolve("copied"), Err(FindError::Ambiguous(_))));
        assert_eq!(vault.resolve("b/solo"), Err(FindError::Missing));
        assert_eq!(vault.resolve(".hidden"), Err(FindError::Missing));
        assert_eq!(vault.resolve("x/y/z"), Err(FindError::Missing));
        assert_eq!(vault.resolve("task/solo").unwrap().1.id.as_str(), "solo", "a branch names its task");
        let named = Vault::from_raw([("boards/a/My notes.md", t.as_str())]);
        assert_eq!(named.resolve("task/my-notes").unwrap().1.id.as_str(), "My notes", "its branch, cleaned up");
        assert_eq!(named.resolve("My notes").unwrap().1.id.as_str(), "My notes");
        let with_task_board = Vault::from_raw([("boards/task/solo.md", t.as_str()), ("boards/a/solo.md", t.as_str())]);
        assert_eq!(with_task_board.resolve("task/solo").unwrap().0.name(), "task", "a board named task first");
    }

    #[test]
    fn every_markdown_file_is_a_task_and_one_with_no_status_is_in_no_status() {
        let good = task("Good", "todo");
        let vault = Vault::from_raw([
            ("boards/b/board.yml", "columns: [todo, todo]\n"),
            ("boards/b/good.md", good.as_str()),
            ("boards/b/notes.md", "no frontmatter\n"),
            ("boards/b/lost.md", "---\nstatus: nowhere\n---\n"),
            ("boards/b/Not An Id.md", good.as_str()),
        ]);
        let board = vault.board("b").unwrap();
        let ids: Vec<&str> = board.tasks().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["Not An Id", "good", "lost", "notes"], "whatever its name");
        let column = |task: &str| board.column_of(board.task(&id(task)).unwrap()).to_string();
        assert_eq!(
            (column("notes"), column("lost"), column("good")),
            (NO_STATUS.into(), NO_STATUS.into(), "todo".into())
        );
        assert_eq!(board.config(), &BoardConfig::default());
        assert_eq!(problem_paths(&vault), ["boards/b/board.yml"], "nothing about the tasks");
    }

    #[test]
    fn ignores_what_is_not_a_board_file() {
        let t = task("T", "todo");
        let vault = Vault::from_raw([
            ("README.md", t.as_str()),
            ("boards/stray.md", t.as_str()),
            ("boards/b/.t.md.123-0.atelier-tmp", t.as_str()),
            ("boards/b/.hidden.md", t.as_str()),
            ("boards/b/notes.txt", "x"),
            ("boards/b/sub/deep.md", t.as_str()),
            ("boards/.git/x.md", t.as_str()),
            ("boards/b/real.md", t.as_str()),
        ]);
        assert_eq!(vault.boards().map(Board::name).collect::<Vec<_>>(), ["b"]);
        assert_eq!(vault.board("b").unwrap().tasks().count(), 1);
        assert!(vault.problems().is_empty());
    }

    #[test]
    fn a_name_on_two_boards_is_told_apart_by_its_board_while_it_is() {
        let t = task("T", "todo");
        let mut vault = Vault::from_raw([
            ("boards/a/README.md", t.as_str()),
            ("boards/b/README.md", t.as_str()),
            ("boards/a/solo.md", t.as_str()),
        ]);
        let ids = |vault: &Vault, board: &str| -> Vec<String> {
            vault.board(board).unwrap().tasks().map(|task| task.id.to_string()).collect()
        };
        assert_eq!(
            (ids(&vault, "a"), ids(&vault, "b")),
            (vec!["a/README".into(), "solo".into()], vec!["b/README".into()])
        );
        assert_eq!(vault.find(&id("a/README")).unwrap().0.name(), "a", "each its own task");
        assert_eq!(vault.resolve("b/README").unwrap().0.name(), "b");
        assert!(matches!(vault.resolve("README"), Err(FindError::Ambiguous(_))), "which one: said");
        assert_eq!(task_path("a", &id("a/README")), Path::new("boards/a/README.md"), "its file, by its name");
        assert!(vault.problems().is_empty(), "nothing to fix");

        vault.apply(written("boards/c/README.md", &t));
        assert_eq!(ids(&vault, "c"), ["c/README"]);
        vault.apply(Change::Removed { path: "boards/b/README.md".into() });
        vault.apply(Change::Removed { path: "boards/c/README.md".into() });
        assert_eq!(ids(&vault, "a"), ["README", "solo"], "alone again: its name");
        assert_eq!(vault.find(&id("README")).unwrap().0.name(), "a");
        let (board, task, _) = vault.column_at(Path::new("boards/a/README.md")).unwrap();
        assert_eq!((board.name(), task.as_str()), ("a", "README"));
    }

    #[test]
    fn apply_updates_one_task() {
        let mut vault = sample();
        let changed = vault.apply(written("boards/monom-core/drag-cards.md", &task("Drag cards", "done")));
        assert_eq!(changed.as_deref(), Some("monom-core"));
        assert_eq!(vault.find(&id("drag-cards")).unwrap().1.status.as_deref(), Some("done"));

        vault.apply(written("boards/website/new-page.md", &task("New page", "todo")));
        assert!(vault.is_taken("new-page"));

        vault.apply(Change::Removed { path: "boards/monom-core/undo-task-moves.md".into() });
        assert!(!vault.is_taken("undo-task-moves"));
        assert_eq!(vault.apply(written("boards/b/notes.txt", "x")), None);
    }

    #[test]
    fn a_task_whose_frontmatter_goes_stays_with_no_status() {
        let mut vault = Vault::from_raw([("boards/b/t.md", "broken\n")]);
        assert!(vault.problems().is_empty());
        vault.apply(written("boards/b/t.md", &task("T", "todo")));
        vault.apply(written("boards/b/t.md", "broken again\n"));
        assert!(vault.is_taken("t"), "never gone");
        let (board, t) = vault.find(&id("t")).unwrap();
        assert_eq!(board.column_of(t), NO_STATUS);
        assert!(vault.problems().is_empty());
    }

    #[test]
    fn apply_reads_a_new_board_yml_and_removing_a_board_removes_everything_in_it() {
        let mut vault = sample();
        vault.apply(written("boards/website/board.yml", "columns: [draft, live]\n"));
        assert_eq!(vault.board("website").unwrap().config().columns, ["draft", "live"]);
        vault.apply(Change::Removed { path: "boards/website/board.yml".into() });
        assert_eq!(vault.board("website").unwrap().config(), &BoardConfig::default());

        vault.apply(written("boards/website/broken.md", "x"));
        assert_eq!(vault.apply(Change::Removed { path: "boards/website".into() }).as_deref(), Some("website"));
        assert!(vault.board("website").is_none());
        assert!(!vault.is_taken("landing-page"));
        assert!(vault.problems().is_empty());
    }

    #[test]
    fn a_task_shows_in_its_status_column_or_in_no_status() {
        let vault = Vault::from_raw([
            ("boards/b/board.yml", "columns: [todo, doing]\n"),
            ("boards/b/a.md", "---\nstatus: doing\n---\n"),
            ("boards/b/b.md", "---\n---\n"),
            ("boards/b/c.md", "---\nstatus: blocked\n---\n"),
        ]);
        let board = vault.board("b").unwrap();
        let column = |task: &str| board.column_of(board.task(&id(task)).unwrap()).to_string();
        assert_eq!((column("a"), column("b"), column("c")), ("doing".into(), NO_STATUS.into(), NO_STATUS.into()));
        assert!(vault.problems().is_empty(), "the column says it: no flag");
        assert_eq!(board.shown_columns(), [NO_STATUS, "todo", "doing"]);
    }

    #[test]
    fn hooks_for_a_status_that_is_not_a_column_are_flagged() {
        let mut vault = Vault::from_raw([(
            "boards/b/board.yml",
            "columns: [todo, done]\nhooks:\n  on_status:\n    done: [cargo test]\n    doen: [gh pr create --fill]\n",
        )]);
        let problems = vault.problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].path, PathBuf::from("boards/b/board.yml"));
        assert!(problems[0].message.contains("`doen`"), "{}", problems[0].message);

        vault.apply(written("boards/b/board.yml", "columns: [todo, done]\nhooks:\n  on_status:\n    done: [x]\n"));
        assert!(vault.problems().is_empty());
    }

    #[test]
    fn a_hook_key_atelier_does_not_run_is_flagged_and_the_board_still_loads() {
        let vault = Vault::from_raw([("boards/b/board.yml", "columns: [todo, done]\nhooks:\n  on_open: [x]\n")]);
        let problems = vault.problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].path, PathBuf::from("boards/b/board.yml"));
        assert_eq!(problems[0].message, "line 3: `on_open` is not a hook Atelier runs (it knows `on_status`)");
        assert_eq!(vault.board("b").unwrap().config().columns, ["todo", "done"], "its columns kept");
        let named = "columns: [todo, done]\nhooks:\n  on_status:\n    done:\n      - name: push\n";
        let vault = Vault::from_raw([("boards/b/board.yml", named)]);
        let said: Vec<String> = vault.problems().into_iter().map(|problem| problem.message).collect();
        assert_eq!(said, ["line 5: a hook named `push` has no `cmd` to run"]);
        let laid = "columns: [todo, review]\nlayouts:\n  review: big\n  qa: review\n";
        let vault = Vault::from_raw([("boards/b/board.yml", laid)]);
        let said: Vec<String> = vault.problems().into_iter().map(|problem| problem.message).collect();
        assert_eq!(
            said,
            ["line 3: `big` is no layout: review, agent-task or none; a layout for `qa` is never used: `qa` is not a \
              column of this board"],
            "a file's problems, said together"
        );
    }

    #[test]
    fn the_default_root_is_atelier_in_home_unless_overridden() {
        let home = Path::new("/Users/d");
        assert_eq!(default_root(None, Some(home)), Some(PathBuf::from("/Users/d/Atelier")));
        assert_eq!(default_root(Some(""), Some(home)), Some(PathBuf::from("/Users/d/Atelier")));
        assert_eq!(default_root(Some("~/vault"), Some(home)), Some(PathBuf::from("/Users/d/vault")));
        assert_eq!(default_root(Some("/data/v"), None), Some(PathBuf::from("/data/v")));
        assert_eq!(default_root(None, None), None);
    }
}
