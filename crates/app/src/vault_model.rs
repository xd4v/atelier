//! The vault as the app holds it: loaded once, then kept up to date file by file as the watcher
//! reports changes (decisions.md §6 Board). Reading files happens on the background executor; the
//! UI thread only applies what was read.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use atelier_core::checks::Checks;
use atelier_core::moving::Crossings;
use atelier_core::task::{Task as TaskFile, TaskId};
use atelier_core::task_names::TaskNames;
use atelier_core::vault::{Change, Problem, Refresh, Vault, refresh_for, task_file_at, task_path};
use atelier_core::you::{Assigned, UNKNOWN};
use atelier_terminal::wakeup::Wakeup;
use gpui::{AppContext, Context, Entity, EventEmitter, SharedString, Task};

use crate::agents_model::AgentsModel;
use crate::watch::{Event, Watcher};

/// A board changed (its name), or the whole vault was read again (`None`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultChanged(pub Option<String>);

/// The vault's `repos.yml` changed on disk: nothing on screen shows it, but it is committed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReposChanged;

impl EventEmitter<ReposChanged> for VaultModel {}

/// A task's checks changed, on a board (its name), or every task's were read (`None`): what its
/// cards say, not its files, so nothing is committed for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecksChanged(pub Option<String>);

impl EventEmitter<ChecksChanged> for VaultModel {}

pub struct VaultModel {
    root: PathBuf,
    vault: Vault,
    trouble: Option<SharedString>,
    /// The last move or rename that could not be written; the next one written clears it. Kept
    /// apart, so reading the vault again never hides it.
    move_trouble: Option<SharedString>,
    problems: Option<SharedString>,
    /// Why a task just started here has no assignee (you are not known), and whether that was said
    /// this launch: it is said once.
    unassigned: Option<SharedString>,
    said_unassigned: bool,
    /// Moves being written, by file.
    moves: HashMap<PathBuf, Pending>,
    /// Files changed by someone else while a move was being written: read again after it.
    read_after_move: HashSet<PathBuf>,
    /// The number of the last read applied, by file; and of the last whole reload.
    applied: HashMap<PathBuf, u64>,
    reloaded: u64,
    /// Tasks said gone (`TaskRemoved`), each once; one written again is no longer.
    said_gone: HashSet<TaskId>,
    /// Tasks seen leaving a board or new on one, to tell those that crossed (`BoardMoved`).
    crossings: Crossings,
    /// Who you are, for the tasks you start here and the ones a pull assigns you: found once a
    /// launch, off the UI thread.
    you: Arc<atelier_core::you::Finder>,
    /// The agents in this vault's panes (decisions.md §7): a vault's own, as its tasks are, so an
    /// agent is found by vault, then task, then pane (§4 Several vaults).
    agents: Entity<AgentsModel>,
    /// Each task's checks as they last ran (revamp item 7), this Mac's: read as the vault opens.
    checks: HashMap<TaskId, Checks>,
    /// Checks that could not be read as the vault opened, and the last that could not be kept
    /// (said until one is).
    checks_unread: Option<SharedString>,
    checks_unkept: Option<SharedString>,
    /// The names its tasks are written by, taken when first asked after a task came or went.
    task_names: std::cell::OnceCell<Arc<TaskNames>>,
    /// What could not be read for want of open files, read again after a while (`read_again_soon`),
    /// and how many times it has been so far.
    read_again: Option<Task<()>>,
    read_again_tries: u32,
    _watcher: Option<Watcher>,
    _follow: Option<Task<()>>,
}

/// What the background read of a batch of changes found.
pub(crate) enum Update {
    Files {
        changes: Vec<Read>,
    },
    /// The whole vault read again, numbered as a read: anything read before it is older.
    Reload(std::io::Result<Vault>, u64),
}

impl EventEmitter<VaultChanged> for VaultModel {}

/// A task landed in a column, its file saying so, whoever moved it (you, `atl`, an agent, an
/// editor, a pull): that column's hooks run (decisions.md §11).
#[derive(Clone, Debug)]
pub struct Entered {
    pub board: String,
    pub task: TaskId,
    /// The column it came from: where a hook that fails takes it back to, and what its agent is
    /// told it left (`news`).
    pub from: String,
    pub status: String,
    /// Moved in this app (a drag, a menu, ⌥← →), not seen in its file: its hooks' confirmation
    /// takes the keys.
    pub here: bool,
}

impl EventEmitter<Entered> for VaultModel {}

/// A move being written: the status it should end at, the column it came from, and whether it
/// is said (`Entered`) once written.
struct Pending {
    status: String,
    from: String,
    quiet: bool,
}

/// A task went to another board, its file moved there (a drop, `atl`, an agent, Finder, a pull):
/// its folder and its open space follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardMoved {
    pub task: TaskId,
    pub from: String,
    pub to: String,
}

impl EventEmitter<BoardMoved> for VaultModel {}

/// A task's file is gone (deleted, by Atelier or anyone): not a file that cannot be read, which
/// keeps its task's space, nor one moved to another board, which keeps its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRemoved(pub TaskId);

impl EventEmitter<TaskRemoved> for VaultModel {}

impl VaultModel {
    /// Holds `vault`, loaded from `root`, and follows its files from now on.
    pub fn new(root: PathBuf, vault: Vault, cx: &mut Context<Self>) -> VaultModel {
        // Events name real paths: compared against the real root.
        let root = root.canonicalize().unwrap_or(root);
        // The watcher's queue drops events here and signals; however many come before the UI
        // looks, they are read as one batch.
        let pending = Arc::new(Mutex::new(Vec::new()));
        let wakeup = Wakeup::new();
        let watcher = Watcher::new(&root, {
            let (pending, wakeup, root) = (pending.clone(), wakeup.clone(), root.clone());
            move |events| {
                gather(&mut pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), events, &root);
                wakeup.signal();
            }
        });
        let (watcher, trouble) = match watcher {
            Ok(watcher) => (Some(watcher), None),
            Err(e) => (None, Some(format!("the board does not follow its files: {e}").into())),
        };
        let follow = watcher.is_some().then(|| {
            let root = root.clone();
            cx.spawn(async move |this, cx| {
                while wakeup.wait().await {
                    let events = std::mem::take(&mut *pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
                    let repos = events.iter().any(|event| refresh_for(&root, &event.path, false) == Refresh::Repos);
                    let root = root.clone();
                    let update = cx.background_executor().spawn(async move { read(&root, events) }).await;
                    let applied = this.update(cx, |model, cx| {
                        model.apply(update, cx);
                        if repos {
                            cx.emit(ReposChanged);
                        }
                    });
                    if applied.is_err() {
                        return;
                    }
                }
            })
        });
        let problems = problems_note(&vault.problems()).map(SharedString::from);
        let you = Arc::new(atelier_core::you::Finder::here(&root, false));
        let mut model = VaultModel {
            you,
            root,
            vault,
            trouble,
            move_trouble: None,
            problems,
            unassigned: None,
            said_unassigned: false,
            moves: HashMap::new(),
            read_after_move: HashSet::new(),
            applied: HashMap::new(),
            reloaded: 0,
            said_gone: HashSet::new(),
            crossings: Crossings::default(),
            agents: cx.new(|_| AgentsModel::default()),
            checks: HashMap::new(),
            checks_unread: None,
            checks_unkept: None,
            task_names: Default::default(),
            read_again: None,
            read_again_tries: 0,
            _watcher: watcher,
            _follow: follow,
        }
        .reading_checks(cx);
        // Read at launch as the system ran short: read again too.
        model.read_again_soon(cx);
        model
    }

    /// Reads every task's checks off the UI thread; those that cannot be read are said.
    fn reading_checks(self, cx: &mut Context<Self>) -> VaultModel {
        let root = self.root.clone();
        let reading = cx.background_executor().spawn(async move { atelier_core::checks::load_all(&root) });
        cx.spawn(async move |this, cx| {
            let (read, said) = reading.await;
            let _ = this.update(cx, |model, cx| {
                // Those set meanwhile are newer.
                for (task, checks) in read {
                    model.checks.entry(task).or_insert(checks);
                }
                model.checks_unread = said.first().map(|said| said.clone().into());
                cx.emit(ChecksChanged(None));
                cx.notify();
            });
        })
        .detach();
        self
    }

    /// A task's checks as they last ran, if they ever did.
    pub fn checks(&self, task: &TaskId) -> Option<&Checks> {
        self.checks.get(task)
    }

    /// A task's checks as they stand now: shown at once, told to its agents' next turns, kept
    /// off the UI thread; checks that cannot be kept are said.
    pub fn set_checks(&mut self, task: &TaskId, checks: Checks, cx: &mut Context<Self>) {
        self.agents.update(cx, |agents, _| agents.news().checks(task, &checks));
        let (root, task, kept) = (self.root.clone(), task.clone(), checks.clone());
        self.checks.insert(task.clone(), checks);
        // Its card says them: its board is drawn again.
        let board = self.vault.board_of(&task).map(String::from);
        cx.emit(ChecksChanged(board));
        cx.notify();
        let keeping = cx.background_executor().spawn(async move { atelier_core::checks::save(&root, &task, &kept) });
        cx.spawn(async move |this, cx| {
            let kept = keeping.await;
            let _ = this.update(cx, |model, cx| {
                let said = kept.err().map(|why| SharedString::from(format!("checks not kept: {why}")));
                if model.checks_unkept != said {
                    model.checks_unkept = said;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::Files { changes } => {
                // A file with a move being written is the move's to report, once written: the
                // watcher would show the columns it passes through on the way.
                let mut changes = changes;
                changes.retain(|read| {
                    let path = read.path();
                    // A read older than one already applied (a watcher's, finishing after a
                    // move's own read) would show the file as it was: dropped.
                    if self.applied.get(path).is_some_and(|&seq| seq > read.seq) || read.seq < self.reloaded {
                        return false;
                    }
                    let ours = self.moves.contains_key(path);
                    if ours {
                        // Someone else may have changed it too: read once the move is written.
                        self.read_after_move.insert(path.to_path_buf());
                    }
                    !ours
                });
                for read in &changes {
                    self.applied.insert(read.path().to_path_buf(), read.seq);
                }
                // Each task's column before its file is read again, to tell one that moved.
                let columns_before: Vec<Option<String>> =
                    changes.iter().map(|read| self.vault.column_at(read.path()).map(|(_, _, column)| column)).collect();
                // A file that held no task (one made, or a board's own) may name one now.
                let new_names = columns_before.iter().any(Option::is_none);
                let paths: Vec<PathBuf> = changes.iter().map(|read| read.path().to_path_buf()).collect();
                let removed: Vec<TaskId> = changes
                    .iter()
                    .filter(|read| matches!(read.change, Change::Removed { .. }))
                    .filter_map(|read| task_of(read.path()))
                    .collect();
                // Back (Put Back from the Trash): it can be said gone again.
                for read in changes.iter().filter(|read| matches!(read.change, Change::Written { .. })) {
                    if let Some(id) = task_of(read.path()) {
                        self.said_gone.remove(&id);
                    }
                }
                let mut boards: Vec<String> =
                    changes.into_iter().filter_map(|read| self.vault.apply(read.change)).collect();
                let now = cx.background_executor().now();
                let mut crossed = Vec::new();
                for (path, before) in paths.iter().zip(columns_before) {
                    let after = self.vault.column_at(path);
                    // A task new on a board, or gone from one: maybe one crossing between two.
                    if let Some((board, name)) = task_file_at(path)
                        && before.is_some() != after.is_some()
                    {
                        let (board, name) = (board.to_string(), name.to_string());
                        crossed.extend(match after.is_some() {
                            true => self.crossings.arrived(&name, &board, now).map(|from| (name, from, board)),
                            false => self.crossings.left(&name, &board, now).map(|to| (name, board, to)),
                        });
                    }
                    if let Some((board, task, column)) = after
                        && let Some(from) = before.filter(|before| *before != column)
                    {
                        let board = board.name().to_string();
                        cx.emit(Entered { board, task, from, status: column, here: false });
                    }
                }
                for (name, from, to) in crossed {
                    // Its id as it reads on its new board.
                    if let Some(task) = self.vault.board(&to).and_then(|board| board.task_named(&name)) {
                        cx.emit(BoardMoved { task: task.id.clone(), from, to });
                    }
                }
                boards.dedup();
                if new_names || !removed.is_empty() {
                    self.task_names.take();
                }
                self.gone_unless_back(removed, cx);
                for board in boards {
                    cx.emit(VaultChanged(Some(board)));
                }
            }
            Update::Reload(Ok(vault), seq) => {
                self.reloaded = seq;
                self.task_names.take();
                let before = std::mem::replace(&mut self.vault, vault);
                // What could not be read this time stays as it was read last.
                self.vault.keep_unread(&before);
                // Read again whole (the watcher lost count): tasks no longer there may be gone.
                let removed = before
                    .boards()
                    .flat_map(|board| board.tasks().map(|task| task.id.clone()))
                    .filter(|id| self.vault.find(id).is_err())
                    .collect();
                self.gone_unless_back(removed, cx);
                // A file read after the reload began, or a move still being written, is newer
                // than the reload: kept as the screen had it.
                self.applied.retain(|_, read| *read > seq);
                for path in self.applied.keys().chain(self.moves.keys()) {
                    self.vault.keep(&before, path);
                }
                // A task in another column than before arrived there, as when its file is read
                // alone: its column's hooks run (one pass, as the reload itself); one on another
                // board than before crossed to it.
                let mut arrived = Vec::new();
                let mut crossed = Vec::new();
                for board in self.vault.boards() {
                    for task in board.tasks() {
                        let Ok((was_on, was)) = before.find(&task.id) else { continue };
                        let column = board.column_of(task);
                        if was_on.name() != board.name() {
                            let (from, to) = (was_on.name().to_string(), board.name().to_string());
                            crossed.push(BoardMoved { task: task.id.clone(), from, to });
                        } else if was_on.column_of(was) != column {
                            arrived.push(Entered {
                                board: board.name().to_string(),
                                task: task.id.clone(),
                                from: was_on.column_of(was).to_string(),
                                status: column.to_string(),
                                here: false,
                            });
                        }
                    }
                }
                for entered in arrived {
                    cx.emit(entered);
                }
                for moved in crossed {
                    cx.emit(moved);
                }
                self.trouble = None;
                cx.emit(VaultChanged(None));
            }
            Update::Reload(Err(e), _) => self.trouble = Some(format!("cannot read the vault again: {e}").into()),
        }
        self.problems = problems_note(&self.vault.problems()).map(SharedString::from);
        self.read_again_soon(cx);
        cx.notify();
    }

    /// Reads again, after a while, what could not be read for want of open files: no change on
    /// disk would wake it. Once at a time, less often each time, until it reads.
    fn read_again_soon(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<PathBuf> = self.vault.to_read_again().into_iter().map(Path::to_path_buf).collect();
        if wanted.is_empty() {
            self.read_again = None;
            self.read_again_tries = 0;
            return;
        }
        if self.read_again.is_some() {
            return;
        }
        let after = read_again_after(self.read_again_tries);
        self.read_again_tries += 1;
        let root = self.root.clone();
        self.read_again = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let events = wanted.iter().map(|path| Event { path: root.join(path), rescan: false }).collect();
            let update = cx.background_executor().spawn(async move { read(&root, events) }).await;
            let _ = this.update(cx, |model, cx| {
                model.read_again = None;
                model.apply(update, cx);
            });
        }));
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// The names its tasks are written by, for text read off the UI thread (⌘-click a task's
    /// id): taken once after a task came or went, when first asked.
    pub fn task_names(&self) -> Arc<TaskNames> {
        self.task_names.get_or_init(|| Arc::new(TaskNames::of(&self.vault))).clone()
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// The agents in this vault's panes.
    pub fn agents(&self) -> &Entity<AgentsModel> {
        &self.agents
    }

    /// Moves a task to the column `status` (a drag, ⌥← / ⌥→): on screen at once, then its
    /// `status:` line rewritten off the UI thread. If the write fails, the task goes back to
    /// what its file says and the status bar says why.
    pub fn move_task(&mut self, id: &TaskId, status: &str, cx: &mut Context<Self>) {
        self.move_to(id, status, false, cx);
    }

    /// Moves a task as `move_task` does, without saying it entered its column (`Entered`), so it
    /// sets nothing off: a failed hook's move back, retry and move anyway.
    pub fn move_task_quietly(&mut self, id: &TaskId, status: &str, cx: &mut Context<Self>) {
        self.move_to(id, status, true, cx);
    }

    fn move_to(&mut self, id: &TaskId, status: &str, quiet: bool, cx: &mut Context<Self>) {
        let Ok((board, task)) = self.vault.find(id) else { return };
        let column = board.column_of(task).to_string();
        if column == status || !board.config().columns.iter().any(|column| column == status) {
            return;
        }
        let path = task_path(board.name(), id);
        if let Some(board) = self.vault.set_status(id, status, SystemTime::now()) {
            cx.emit(VaultChanged(Some(board)));
            cx.notify();
        }
        // One write in flight per file; a move asked meanwhile waits as the status wanted, so
        // quick moves end where the last one said, written in order, from where the first of
        // them that is said took it.
        let writing = self.moves.get(&path);
        let from = match writing {
            Some(pending) if !pending.quiet => pending.from.clone(),
            _ => column,
        };
        let writing = writing.is_some();
        self.moves.insert(path.clone(), Pending { status: status.to_string(), from, quiet });
        if !writing {
            self.write_status(id.clone(), path, status.to_string(), cx);
        }
    }

    /// Files Atelier just changed itself (a board renamed): on screen at once, before the watcher
    /// says so. `changes` are relative to the vault.
    pub fn changed(&mut self, changes: Vec<atelier_core::vault::Change>, cx: &mut Context<Self>) {
        let changes = changes.into_iter().map(Read::now).collect();
        self.apply(Update::Files { changes }, cx);
    }

    /// A task's file Atelier just sent to the Trash: off the board, and said gone, at once.
    /// `path` is relative to the vault.
    pub fn removed(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(id) = task_of(&path) else { return };
        let change = Change::Removed { path };
        self.apply(Update::Files { changes: vec![Read::now(change)] }, cx);
        self.said_gone.insert(id.clone());
        cx.emit(TaskRemoved(id));
    }

    /// Tasks whose files were removed: gone unless they are back (moved to another board) or
    /// only unreadable once `REMOVED_SETTLE` has gone by. Each is said once.
    fn gone_unless_back(&mut self, removed: Vec<TaskId>, cx: &mut Context<Self>) {
        let removed: Vec<TaskId> = removed.into_iter().filter(|id| !self.said_gone.contains(id)).collect();
        if removed.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::theme::motion::REMOVED_SETTLE).await;
            let _ = this.update(cx, |model, cx| {
                for id in removed {
                    let unreadable =
                        model.vault.problems().iter().any(|problem| task_of(&problem.path).as_ref() == Some(&id));
                    if model.vault.find(&id).is_err() && !unreadable && model.said_gone.insert(id.clone()) {
                        cx.emit(TaskRemoved(id));
                    }
                }
            });
        })
        .detach();
    }

    /// A task just written by Atelier (the new task sheet): on the board at once, before the
    /// watcher says so. `path` is relative to the vault.
    pub fn created(&mut self, path: PathBuf, contents: String, cx: &mut Context<Self>) {
        let change = Change::Written { path, contents, modified: Some(SystemTime::now()) };
        self.apply(Update::Files { changes: vec![Read::now(change)] }, cx);
    }

    /// Reads one file again off the UI thread and applies it.
    fn read_again(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let read = cx.background_executor().spawn(async move { read_file(&root, path) });
        cx.spawn(async move |this, cx| {
            let change = read.await;
            let _ = this.update(cx, |model, cx| model.apply(Update::Files { changes: vec![change] }, cx));
        })
        .detach();
    }

    /// Writes `status` into the task's file off the UI thread, then writes again if a later move
    /// is waiting; once none is, the file as it now is reaches the screen.
    fn write_status(&mut self, id: TaskId, path: PathBuf, status: String, cx: &mut Context<Self>) {
        let (root, you) = (self.root.clone(), self.you.clone());
        let write = cx.background_executor().spawn({
            let (id, path, status) = (id.clone(), path.clone(), status.clone());
            async move {
                // `boards/<board>/<id>.md`: started with no assignee, yours in the same write.
                let board = path.parent().and_then(Path::file_name).map(|board| board.to_string_lossy().into_owned());
                let me = |task: &TaskFile| you.of(board.as_deref().unwrap_or_default(), &id, task);
                let written = atelier_core::you::edit_file(&root.join(&path), |task| task.set_status(&status), &me);
                let (failed, unknown) = match written {
                    Ok((_, assigned)) => (None, assigned == Assigned::Unknown),
                    Err(e) => (Some(e.to_string()), false),
                };
                // Whatever happened, the file as it now is: the move, or what was there before it.
                (failed, unknown, read_file(&root, path))
            }
        });
        cx.spawn(async move |this, cx| {
            let (failed, unknown, change) = write.await;
            let _ = this.update(cx, |model, cx| {
                let wanted = model.moves.get(&path).map(|pending| pending.status.clone());
                match (failed, wanted) {
                    (None, Some(wanted)) if wanted != status => model.write_status(id, path, wanted, cx),
                    (failed, _) => {
                        let pending = model.moves.remove(&path);
                        // Written: the task is in its column now, by its file.
                        if failed.is_none()
                            && let Some(Pending { from, quiet: false, .. }) = pending
                            && let Some((board, _, _)) = model.vault.column_at(&path)
                        {
                            let board = board.name().to_string();
                            cx.emit(Entered { board, task: id.clone(), from, status: status.clone(), here: true });
                        }
                        model.apply(Update::Files { changes: vec![change] }, cx);
                        if model.read_after_move.remove(&path) {
                            model.read_again(path.clone(), cx);
                        }
                        model.move_trouble = failed.map(|why| format!("could not move {id}: {why}").into());
                        // Said until the next move is written, once a launch.
                        model.unassigned = (unknown && !model.said_unassigned).then(|| UNKNOWN.into());
                        model.said_unassigned |= unknown;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Renames a task (its title typed in the title bar): on screen at once, then its heading
    /// rewritten off the UI thread. If the write fails, the task goes back to what its file says
    /// and the status bar says why.
    pub fn retitle(&mut self, id: &TaskId, title: &str, cx: &mut Context<Self>) {
        let Ok((board, _)) = self.vault.find(id) else { return };
        let path = task_path(board.name(), id);
        if let Some(board) = self.vault.set_title(id, title) {
            cx.emit(VaultChanged(Some(board)));
            cx.notify();
        }
        let root = self.root.clone();
        let write = cx.background_executor().spawn({
            let title = title.to_string();
            async move {
                let written = TaskFile::edit_file(&root.join(&path), |task| task.set_title(&title));
                // Whatever happened, the file as it now is: the new title, or the one before it.
                (written.err().map(|e| e.to_string()), read_file(&root, path))
            }
        });
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            let (failed, change) = write.await;
            let _ = this.update(cx, |model, cx| {
                model.apply(Update::Files { changes: vec![change] }, cx);
                model.move_trouble = failed.map(|why| format!("could not rename {id}: {why}").into());
                cx.notify();
            });
        })
        .detach();
    }

    /// Who you are, found otherwise: a stand-in in tests.
    #[cfg(test)]
    pub fn set_you(&mut self, you: atelier_core::you::Finder) {
        self.you = Arc::new(you);
    }

    /// Who you are, for this vault.
    pub fn you(&self) -> &Arc<atelier_core::you::Finder> {
        &self.you
    }

    /// Why a task started here has no assignee, said once a launch, for the status bar.
    pub fn unassigned(&self) -> Option<SharedString> {
        self.unassigned.clone()
    }

    /// What went wrong following the vault, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        let checks = || self.checks_unkept.clone().or_else(|| self.checks_unread.clone());
        self.move_trouble.clone().or_else(|| self.trouble.clone()).or_else(checks)
    }

    /// Files in the vault it cannot read, for the status bar; worked out when the vault changes.
    pub fn problems(&self) -> Option<SharedString> {
        self.problems.clone()
    }
}

/// How soon what could not be read for want of open files is read again, the first time; then
/// twice as long each time, up to `READ_AGAIN_AT_MOST`.
const READ_AGAIN_FIRST: Duration = Duration::from_secs(1);
const READ_AGAIN_AT_MOST: Duration = Duration::from_secs(30);

/// How long to wait before reading again, after `tries` that did not read.
fn read_again_after(tries: u32) -> Duration {
    READ_AGAIN_FIRST.saturating_mul(1 << tries.min(16)).min(READ_AGAIN_AT_MOST)
}

/// Events kept for the UI before a burst is read as "read the vault again" instead: replaying
/// this many one by one would cost more than a reload, and the buffer stays bounded.
const MAX_PENDING: usize = 10_000;

/// The task a vault path is the file of (`boards/<board>/<id>.md`), if it is one.
fn task_of(path: &Path) -> Option<TaskId> {
    TaskId::parse(task_file_at(path)?.1).ok()
}

/// Adds `events` to those waiting for the UI; past `MAX_PENDING`, one rescan of `root` stands for
/// them all.
fn gather(pending: &mut Vec<Event>, events: Vec<Event>, root: &Path) {
    let reload = Event { path: root.to_path_buf(), rescan: true };
    if pending.first() == Some(&reload) {
        return;
    }
    if pending.len() + events.len() > MAX_PENDING {
        *pending = vec![reload];
    } else {
        pending.extend(events);
    }
}

/// The status bar's word on files Atelier cannot read (decisions.md §4: reported on the file, never
/// stopping its board): the first one, and how many there are.
fn problems_note(problems: &[Problem]) -> Option<String> {
    let first = problems.first()?;
    let note = format!("cannot read {}: {}", first.path.display(), first.message);
    Some(match problems.len() - 1 {
        0 => note,
        1 => format!("{note} \u{b7} 1 more file"),
        more => format!("{note} \u{b7} {more} more files"),
    })
}

/// A file as read from disk, numbered in the order reads began: a read begun later sees the file at
/// least as new, so one begun earlier and arriving after it is dropped. (Numbered as they finished,
/// a slow read of the file as it was would outrank a quick one of the file as it is.)
pub(crate) struct Read {
    pub change: Change,
    pub seq: u64,
}

impl Read {
    /// A change numbered now: as new as any read so far.
    pub(crate) fn now(change: Change) -> Read {
        Read { change, seq: next_read() }
    }

    fn path(&self) -> &Path {
        self.change.path()
    }
}

/// Reads begun so far, in this process.
static READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The number of a read about to begin: higher than every earlier one.
fn next_read() -> u64 {
    READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
}

/// Reads what a batch of watcher events changed: each board file once, or the whole vault when a
/// board folder moved or the system lost track. Disk work, off the UI thread.
fn read(root: &Path, events: Vec<Event>) -> Update {
    // A set: a burst (a `git pull` of thousands of files) names each file once, at no
    // quadratic cost.
    let mut files = std::collections::BTreeSet::new();
    for event in events {
        match refresh_for(root, &event.path, event.rescan) {
            Refresh::Ignore | Refresh::Repos => {}
            Refresh::Reload => {
                let seq = next_read();
                return Update::Reload(Vault::load(root), seq);
            }
            Refresh::File(path) => {
                files.insert(path);
            }
        }
    }
    Update::Files { changes: files.into_iter().map(|path| read_file(root, path)).collect() }
}

/// One board file as it now is on disk (`path` relative to `root`): its contents and time, gone,
/// or there but not read, and why.
fn read_file(root: &Path, path: PathBuf) -> Read {
    let seq = next_read();
    let read = std::fs::File::open(root.join(&path)).and_then(|mut file| {
        let mut contents = String::new();
        std::io::Read::read_to_string(&mut file, &mut contents)?;
        Ok((contents, file.metadata().and_then(|m| m.modified()).ok()))
    });
    match read {
        Ok((contents, modified)) => Read { change: Change::Written { path, contents, modified }, seq },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Read { change: Change::Removed { path }, seq },
        Err(e) => Read { change: Change::unread(&path, &e), seq },
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::test_support::{Run, TempDir};
    use atelier_core::vault::NO_STATUS;
    use gpui::{AppContext, Entity, TestAppContext};

    /// Runs what the files told set off, and a removal's wait for the file to come back.
    fn settle(cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.executor().advance_clock(crate::theme::motion::REMOVED_SETTLE);
        cx.run_until_parked();
    }

    fn model(cx: &mut TestAppContext, vault: &TempDir) -> Entity<VaultModel> {
        let loaded = Vault::load(&vault.0).unwrap();
        let root = vault.0.clone();
        cx.new(|cx| VaultModel::new(root, loaded, cx))
    }

    fn titles(model: &Entity<VaultModel>, cx: &mut TestAppContext) -> Vec<String> {
        model.read_with(cx, |model, _| {
            model.vault().board("b").map_or(Vec::new(), |board| board.tasks().filter_map(|t| t.title.clone()).collect())
        })
    }

    #[test]
    fn a_burst_too_big_to_replay_becomes_one_reload() {
        let root = Path::new("/v");
        let event = |i: usize| Event { path: root.join(format!("boards/b/{i}.md")), rescan: false };
        let mut pending = Vec::new();
        gather(&mut pending, (0..10).map(event).collect(), root);
        assert_eq!(pending.len(), 10);
        gather(&mut pending, (0..MAX_PENDING).map(event).collect(), root);
        assert_eq!(pending, [Event { path: root.to_path_buf(), rescan: true }]);
        gather(&mut pending, vec![event(1)], root);
        assert_eq!(pending.len(), 1, "once a reload is due, nothing more is kept");
        assert!(matches!(read(root, pending), Update::Reload(..)));
    }

    #[test]
    fn a_read_ranks_from_when_it_began_not_when_it_ended() {
        // A pipe holds the read open until the test writes to it: a read begun before another
        // can end after it, and must still rank below it (a watcher's read of a file as it was,
        // ending after a move's read of the file as it is).
        let dir = TempDir::new();
        let status = std::process::Command::new("mkfifo").arg(dir.0.join("one.md")).run().status;
        assert!(status.success());
        let root = dir.0.clone();
        let reading = std::thread::spawn(move || read_file(&root, "one.md".into()));
        // Opening a pipe to write waits for its reader: from here the read has begun.
        let mut pipe = std::fs::OpenOptions::new().write(true).open(dir.0.join("one.md")).unwrap();
        let later = next_read();
        std::io::Write::write_all(&mut pipe, b"---\nstatus: todo\n---\n").unwrap();
        drop(pipe);
        let read = reading.join().unwrap();
        assert!(read.seq < later, "a read begun earlier ranks {} over {later}", read.seq);
    }

    #[test]
    fn files_that_cannot_be_read_are_said_first_one_first() {
        let problem = |path: &str, message: &str| Problem { path: path.into(), message: message.into() };
        assert_eq!(problems_note(&[]), None);
        assert_eq!(
            problems_note(&[problem("boards/b/x.md", "line 3: a nested map")]).as_deref(),
            Some("cannot read boards/b/x.md: line 3: a nested map")
        );
        let two = [problem("boards/b/x.md", "line 3: a nested map"), problem("boards/b/board.yml", "line 1: oops")];
        assert_eq!(
            problems_note(&two).as_deref(),
            Some("cannot read boards/b/x.md: line 3: a nested map \u{b7} 1 more file")
        );
        let three = [two[0].clone(), two[1].clone(), problem("boards/c/y.md", "z")];
        assert!(problems_note(&three).unwrap().ends_with("2 more files"));
    }

    fn status(model: &Entity<VaultModel>, cx: &mut TestAppContext, id: &str) -> Option<String> {
        model.read_with(cx, |model, _| {
            model.vault().find(&TaskId::parse(id).unwrap()).ok().and_then(|(_, task)| task.status.clone())
        })
    }

    #[gpui::test]
    fn its_task_names_follow_its_tasks(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", "# One\n")]);
        let model = model(cx, &vault);
        let found = |name: &str, cx: &mut TestAppContext| {
            model.read_with(cx, |model, _| model.task_names().find(name, None).map(|id| id.to_string()))
        };
        assert_eq!(found("b/one", cx).as_deref(), Some("one"));
        assert_eq!(found("two", cx), None);
        model.update(cx, |model, cx| model.created("boards/b/two.md".into(), "# Two\n".into(), cx));
        assert_eq!(found("two", cx).as_deref(), Some("two"), "a task just made is named");
        // A task's file written again names nothing new: the names are not walked again.
        let before = model.read_with(cx, |model, _| model.task_names());
        let moved = Change::Written {
            path: "boards/b/one.md".into(),
            contents: "---\nstatus: done\n---\n# One\n".into(),
            modified: None,
        };
        model.update(cx, |model, cx| model.changed(vec![moved], cx));
        assert!(Arc::ptr_eq(&before, &model.read_with(cx, |model, _| model.task_names())), "a status moved");
        model.update(cx, |model, cx| model.removed("boards/b/two.md".into(), cx));
        assert_eq!(found("two", cx), None, "a task gone is no longer named");
    }

    const TASK: &str = "---\nstatus: todo # where it is\nassignee: david\ntags: [a, b]\n---\n\n# One\n\nBody.\n";

    #[gpui::test]
    fn a_vault_s_checks_are_read_as_it_opens_and_kept_as_they_change(cx: &mut TestAppContext) {
        use atelier_core::checks::{self, Checks};
        let vault = TempDir::vault(&[("boards/b/one.md", "---\nstatus: review\n---\n# One\n")]);
        let one = TaskId::parse("one").unwrap();
        let earlier = Checks::started("review", std::time::SystemTime::UNIX_EPOCH, &["cargo test".into()]);
        checks::save(&vault.0, &one, &earlier).unwrap();
        let model = model(cx, &vault);
        let read = crate::test_support::until(|| {
            cx.run_until_parked();
            model.read_with(cx, |model, _| model.checks(&one).is_some())
        });
        assert!(read, "read as it opened");
        let mut now = earlier.clone();
        now.stopped();
        model.update(cx, |model, cx| model.set_checks(&one, now.clone(), cx));
        assert_eq!(model.read_with(cx, |model, _| model.checks(&one).cloned()), Some(now.clone()), "at once");
        let kept = crate::test_support::until(|| {
            cx.run_until_parked();
            checks::load_all(&vault.0).0.get(&one) == Some(&now)
        });
        assert!(kept, "and on disk");
        // One that cannot be kept is said, until one is kept again.
        std::fs::remove_dir_all(vault.0.join(".atelier/checks")).unwrap();
        std::fs::write(vault.0.join(".atelier/checks"), "a file where the folder goes").unwrap();
        model.update(cx, |model, cx| model.set_checks(&one, now.clone(), cx));
        let said = crate::test_support::until(|| {
            cx.run_until_parked();
            model.read_with(cx, |model, _| model.trouble().is_some_and(|said| said.contains("checks not kept")))
        });
        assert!(said, "said");
        std::fs::remove_file(vault.0.join(".atelier/checks")).unwrap();
        model.update(cx, |model, cx| model.set_checks(&one, now.clone(), cx));
        let cleared = crate::test_support::until(|| {
            cx.run_until_parked();
            model.read_with(cx, |model, _| model.trouble().is_none())
        });
        assert!(cleared, "kept again: no longer said");
    }

    #[gpui::test]
    fn a_task_whose_file_goes_is_said_gone_one_broken_or_moved_is_not(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[("boards/b/one.md", TASK), ("boards/b/two.md", TASK), ("boards/b/three.md", TASK)]);
        let model = model(cx, &vault);
        let gone = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = gone.clone();
        cx.update(|cx| {
            cx.subscribe(&model, move |_, said: &TaskRemoved, _| heard.borrow_mut().push(said.0.to_string())).detach()
        });
        // Broken by a hand edit: still a task, in no status, never gone.
        vault.write("boards/b/two.md", "---\nstatus: [\n");
        settle(cx);
        let in_no_status = model.read_with(cx, |model, _| {
            let vault = model.vault();
            vault.find(&TaskId::parse("two").unwrap()).is_ok_and(|(board, task)| board.column_of(task) == NO_STATUS)
        });
        assert!(in_no_status);
        // Moved to another board: removed here, written there.
        vault.rename("boards/b/three.md", "boards/c/three.md");
        settle(cx);
        assert!(gone.borrow().is_empty(), "{:?}", gone.borrow());
        vault.remove("boards/b/one.md");
        cx.run_until_parked();
        assert!(gone.borrow().is_empty(), "not before it has had its while to come back");
        settle(cx);
        assert_eq!(*gone.borrow(), ["one"]);
        // Atelier's own delete: off the board and said at once, before the watcher.
        model.update(cx, |model, cx| model.removed("boards/c/three.md".into(), cx));
        assert_eq!(*gone.borrow(), ["one", "three"]);
        assert!(model.read_with(cx, |model, _| model.vault().find(&TaskId::parse("three").unwrap()).is_err()));
        vault.remove("boards/c/three.md");
        settle(cx);
        assert_eq!(gone.borrow().len(), 2, "said once");
    }

    #[gpui::test]
    fn a_task_whose_file_goes_to_another_board_is_heard_crossing(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK), ("boards/b/two.md", TASK), ("boards/c/board.yml", "")]);
        let model = model(cx, &vault);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let hearing = heard.clone();
        cx.update(|cx| {
            cx.subscribe(&model, move |_, moved: &BoardMoved, _| {
                hearing.borrow_mut().push((moved.task.to_string(), moved.from.clone(), moved.to.clone()))
            })
            .detach()
        });
        // In Finder, by `mv`, by an agent: one rename.
        vault.rename("boards/b/one.md", "boards/c/one.md");
        settle(cx);
        assert_eq!(*heard.borrow(), [("one".to_string(), "b".to_string(), "c".to_string())]);
        // Atelier's own (a drop): the files it changed, at once, heard the same.
        let changes = vec![
            Change::Removed { path: "boards/b/two.md".into() },
            Change::Written { path: "boards/c/two.md".into(), contents: TASK.into(), modified: None },
        ];
        model.update(cx, |model, cx| model.changed(changes, cx));
        assert_eq!(heard.borrow().last(), Some(&("two".to_string(), "b".to_string(), "c".to_string())));
        // Written again where it is, or gone: no crossing.
        heard.borrow_mut().clear();
        vault.write("boards/c/one.md", &TASK.replace("todo", "review"));
        settle(cx);
        assert_eq!(status(&model, cx, "one").as_deref(), Some("review"));
        vault.remove("boards/c/one.md");
        settle(cx);
        assert!(model.read_with(cx, |model, _| model.vault().board_of(&TaskId::parse("one").unwrap()).is_none()));
        assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
    }

    #[gpui::test]
    fn a_move_shows_at_once_and_changes_one_line_on_disk(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let id = TaskId::parse("one").unwrap();
        model.update(cx, |model, cx| model.move_task(&id, "review", cx));
        assert_eq!(status(&model, cx, "one").as_deref(), Some("review"), "before anything is written");
        let file = vault.0.join("boards/b/one.md");
        let written = || std::fs::read_to_string(&file).unwrap();
        settle(cx);
        assert_ne!(written(), TASK, "written");
        let (before, after): (Vec<&str>, String) = (TASK.lines().collect(), written());
        let changed: Vec<(&str, &str)> = before.iter().copied().zip(after.lines()).filter(|(a, b)| a != b).collect();
        assert_eq!(changed, [("status: todo # where it is", "status: review # where it is")]);
        assert_eq!(after.lines().count(), before.len());
        assert_eq!(model.read_with(cx, |model, _| model.trouble()), None);
    }

    #[gpui::test]
    fn a_task_started_here_with_no_assignee_becomes_yours_and_you_unknown_is_said_once(cx: &mut TestAppContext) {
        use atelier_core::you::{Finder, UNKNOWN};
        let task = "---\nstatus: todo\n---\n\n# One\n";
        let vault = TempDir::vault(&[("boards/b/one.md", task), ("boards/b/two.md", task)]);
        // Its git name is no username, whatever this Mac's is.
        for args in [&["init", "-q"][..], &["config", "user.name", "David Baussart"]] {
            assert!(std::process::Command::new("git").arg("-C").arg(&vault.0).args(args).run().status.success());
        }
        let model = model(cx, &vault);
        let finder = |settings: Option<std::path::PathBuf>| {
            let machine = atelier_core::machine::Machine::here(&vault.0);
            Finder::new(&vault.0, machine, settings, Box::new(|_: &[String]| None), false)
        };
        model.update(cx, |model, _| model.set_you(finder(None)));
        let file = |id: &str| std::fs::read_to_string(vault.0.join(format!("boards/b/{id}.md"))).unwrap();
        let unassigned = |cx: &mut TestAppContext| model.read_with(cx, |model, _| model.unassigned());
        model.update(cx, |model, cx| model.move_task(&TaskId::parse("one").unwrap(), "ongoing", cx));
        settle(cx);
        assert!(unassigned(cx).is_some(), "said");
        assert_eq!(file("one"), task.replace("todo", "ongoing"), "moved all the same");
        assert_eq!(unassigned(cx).as_deref(), Some(UNKNOWN));
        model.update(cx, |model, cx| model.move_task(&TaskId::parse("two").unwrap(), "ongoing", cx));
        settle(cx);
        assert!(file("two").contains("ongoing"));
        cx.run_until_parked();
        assert_eq!(unassigned(cx), None, "said once");
        let settings = vault.0.join("support/settings.json");
        vault.write("support/settings.json", r#"{"schema":2,"username":"xd4v"}"#);
        model.update(cx, |model, _| model.set_you(finder(Some(settings))));
        model.update(cx, |model, cx| model.move_task(&TaskId::parse("one").unwrap(), "todo", cx));
        settle(cx);
        assert!(file("one").contains("todo"));
        model.update(cx, |model, cx| model.move_task(&TaskId::parse("one").unwrap(), "ongoing", cx));
        settle(cx);
        assert!(file("one").contains("ongoing"));
        assert_eq!(file("one"), "---\nstatus: ongoing\nassignee: xd4v\n---\n\n# One\n");
        let assignee = model.read_with(cx, |model, _| {
            model.vault().find(&TaskId::parse("one").unwrap()).ok().and_then(|(_, task)| task.assignee.clone())
        });
        assert_eq!(assignee.as_deref(), Some("xd4v"), "on its card");
    }

    #[gpui::test(iterations = 30)]
    fn quick_moves_end_where_the_last_one_said(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let id = TaskId::parse("one").unwrap();
        for status in ["in-progress", "review", "done"] {
            model.update(cx, |model, cx| model.move_task(&id, status, cx));
        }
        cx.run_until_parked();
        let on_disk = std::fs::read_to_string(vault.0.join("boards/b/one.md")).unwrap();
        assert!(on_disk.contains("status: done"), "{on_disk}");
        assert_eq!(status(&model, cx, "one").as_deref(), Some("done"));
    }

    #[gpui::test]
    fn a_reload_never_lands_over_a_newer_read(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        // A reload begins and reads the file as it was; the file changes and is read again,
        // and that read is applied first.
        let seq = next_read();
        let reloaded = Vault::load(&vault.0);
        let done = TASK.replace("status: todo", "status: done");
        let change = Change::Written { path: "boards/b/one.md".into(), contents: done, modified: None };
        model.update(cx, |model, cx| {
            model.apply(Update::Files { changes: vec![Read::now(change)] }, cx);
            model.apply(Update::Reload(reloaded, seq), cx);
        });
        assert_eq!(status(&model, cx, "one").as_deref(), Some("done"));
    }

    #[gpui::test]
    fn a_task_moved_while_the_vault_is_read_again_whole_is_said_to_arrive(cx: &mut TestAppContext) {
        // Found in the quality check, 9 December 2026: the watcher lost count (a burst, a folder
        // moved, its history replayed) and a task that moved ran none of its column's hooks.
        let vault = TempDir::vault(&[("boards/b/one.md", TASK), ("boards/b/two.md", TASK)]);
        let model = model(cx, &vault);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let told = heard.clone();
        cx.update(|cx| {
            cx.subscribe(&model, move |_, entered: &Entered, _| {
                told.borrow_mut().push((entered.task.to_string(), entered.from.clone(), entered.status.clone()))
            })
            .detach()
        });
        std::fs::write(vault.0.join("boards/b/one.md"), TASK.replace("status: todo", "status: done")).unwrap();
        model.update(cx, |model, cx| model.apply(Update::Reload(Vault::load(&vault.0), next_read()), cx));
        assert_eq!(*heard.borrow(), [("one".to_string(), "todo".to_string(), "done".to_string())], "two stayed");
    }

    #[gpui::test]
    fn a_task_arriving_says_where_it_came_from_and_one_moved_quietly_says_nothing(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let told = heard.clone();
        cx.update(|cx| {
            cx.subscribe(&model, move |_, entered: &Entered, _| {
                told.borrow_mut()
                    .push(format!("{} {} -> {} {}", entered.task, entered.from, entered.status, entered.here))
            })
            .detach()
        });
        let id = TaskId::parse("one").unwrap();
        // Moved here.
        model.update(cx, |model, cx| model.move_task(&id, "done", cx));
        cx.run_until_parked();
        assert_eq!(*heard.borrow(), ["one todo -> done true"]);
        // Its file changed elsewhere (an agent, an editor).
        let review = TASK.replace("status: todo", "status: review");
        let change = Change::Written { path: "boards/b/one.md".into(), contents: review.clone(), modified: None };
        std::fs::write(vault.0.join("boards/b/one.md"), &review).unwrap();
        model.update(cx, |model, cx| model.changed(vec![change], cx));
        assert_eq!(heard.borrow().last().map(String::as_str), Some("one done -> review false"));
        // Moved quietly (a failed hook's move back, retry, move anyway): written, nothing set off.
        heard.borrow_mut().clear();
        model.update(cx, |model, cx| model.move_task_quietly(&id, "todo", cx));
        assert_eq!(status(&model, cx, "one").as_deref(), Some("todo"), "at once");
        cx.run_until_parked();
        let written = std::fs::read_to_string(vault.0.join("boards/b/one.md")).unwrap();
        assert!(written.contains("status: todo"), "{written}");
        assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
        // Quiet, then moved by you while it is written: yours is said, from where you took it.
        model.update(cx, |model, cx| {
            model.move_task_quietly(&id, "review", cx);
            model.move_task(&id, "done", cx);
        });
        cx.run_until_parked();
        assert_eq!(*heard.borrow(), ["one review -> done true"]);
    }

    #[gpui::test]
    fn a_task_gone_to_another_board_while_the_vault_is_read_again_whole_is_heard_crossing(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK), ("boards/c/board.yml", "columns: [later]\n")]);
        let model = model(cx, &vault);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (crossed, arrived) = (heard.clone(), heard.clone());
        cx.update(|cx| {
            cx.subscribe(&model, move |_, moved: &BoardMoved, _| crossed.borrow_mut().push(format!("{moved:?}")))
                .detach();
            cx.subscribe(&model, move |_, entered: &Entered, _| arrived.borrow_mut().push(format!("{entered:?}")))
                .detach();
        });
        std::fs::rename(vault.0.join("boards/b/one.md"), vault.0.join("boards/c/one.md")).unwrap();
        model.update(cx, |model, cx| model.apply(Update::Reload(Vault::load(&vault.0), next_read()), cx));
        let moved = BoardMoved { task: TaskId::parse("one").unwrap(), from: "b".into(), to: "c".into() };
        assert_eq!(*heard.borrow(), [format!("{moved:?}")], "filed elsewhere: no column's hooks run");
    }

    #[gpui::test]
    fn a_reload_keeps_a_move_being_written(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let id = TaskId::parse("one").unwrap();
        model.update(cx, |model, cx| {
            model.move_task(&id, "done", cx);
            // Read before the move is written: the file still says todo.
            model.apply(Update::Reload(Vault::load(&vault.0), next_read()), cx);
        });
        assert_eq!(status(&model, cx, "one").as_deref(), Some("done"), "while it is written");
        cx.run_until_parked();
        assert_eq!(status(&model, cx, "one").as_deref(), Some("done"), "once written");
    }

    #[gpui::test]
    fn a_move_that_cannot_be_written_goes_back_and_says_why(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt;
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let folder = vault.0.join("boards/b");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        let id = TaskId::parse("one").unwrap();
        model.update(cx, |model, cx| model.move_task(&id, "done", cx));
        settle(cx);
        let back = status(&model, cx, "one").as_deref() == Some("todo");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(back, "the task goes back to what its file says");
        let trouble = model.read_with(cx, |model, _| model.trouble()).expect("said");
        assert!(trouble.starts_with("could not move one: "), "{trouble}");
        assert_eq!(std::fs::read_to_string(vault.0.join("boards/b/one.md")).unwrap(), TASK);
    }

    #[gpui::test]
    fn a_retitle_shows_at_once_and_changes_one_line_on_disk(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let id = TaskId::parse("one").unwrap();
        model.update(cx, |model, cx| model.retitle(&id, "One, renamed", cx));
        assert_eq!(titles(&model, cx), ["One, renamed"], "before anything is written");
        let file = vault.0.join("boards/b/one.md");
        let written = || std::fs::read_to_string(&file).unwrap();
        settle(cx);
        assert_eq!(written(), TASK.replace("# One\n", "# One, renamed\n"), "written");
        cx.run_until_parked();
        assert_eq!(titles(&model, cx), ["One, renamed"], "once written");
        assert_eq!(model.read_with(cx, |model, _| model.trouble()), None);
    }

    #[gpui::test]
    fn a_retitle_that_cannot_be_written_goes_back_and_says_why(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt;
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let folder = vault.0.join("boards/b");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        let id = TaskId::parse("one").unwrap();
        model.update(cx, |model, cx| model.retitle(&id, "One, renamed", cx));
        settle(cx);
        let back = titles(&model, cx) == ["One"];
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(back, "the task goes back to what its file says");
        let trouble = model.read_with(cx, |model, _| model.trouble()).expect("said");
        assert!(trouble.starts_with("could not rename one: "), "{trouble}");
        assert_eq!(std::fs::read_to_string(vault.0.join("boards/b/one.md")).unwrap(), TASK);
    }

    /// Tasks said gone, as the workspace hears them.
    fn heard_gone(model: &Entity<VaultModel>, cx: &mut TestAppContext) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let told = heard.clone();
        cx.update(|cx| {
            cx.subscribe(model, move |_, gone: &TaskRemoved, _| told.borrow_mut().push(gone.0.to_string())).detach()
        });
        heard
    }

    #[gpui::test]
    fn a_board_whose_folder_cannot_be_read_again_keeps_its_cards_and_says_why(cx: &mut TestAppContext) {
        // David, 10 December 2026: `Too many open files`, and the board drew itself empty.
        use std::os::unix::fs::PermissionsExt;
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let gone = heard_gone(&model, cx);
        let folder = vault.0.join("boards/b");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
        let again = Vault::load(&vault.0);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        model.update(cx, |model, cx| model.apply(Update::Reload(again, next_read()), cx));
        settle(cx);
        assert_eq!(titles(&model, cx), ["One"], "never an empty board");
        let said = model.read_with(cx, |model, _| model.problems()).expect("said");
        assert!(said.starts_with("cannot read boards/b: cannot read this board's folder: "), "{said}");
        assert!(gone.borrow().is_empty(), "not read is not gone: {:?}", gone.borrow());
    }

    #[gpui::test]
    fn a_task_whose_file_cannot_be_read_keeps_its_card_and_says_why(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt;
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let gone = heard_gone(&model, cx);
        let file = vault.0.join("boards/b/one.md");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        let read = read_file(&vault.0, "boards/b/one.md".into());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        model.update(cx, |model, cx| model.apply(Update::Files { changes: vec![read] }, cx));
        settle(cx);
        assert_eq!(titles(&model, cx), ["One"], "as last read");
        let said = model.read_with(cx, |model, _| model.problems()).expect("said");
        assert!(said.starts_with("cannot read boards/b/one.md: cannot read this file: "), "{said}");
        assert!(gone.borrow().is_empty(), "not read is not gone: {:?}", gone.borrow());
    }

    #[gpui::test]
    fn a_file_not_read_for_want_of_open_files_is_read_again_soon(cx: &mut TestAppContext) {
        // On disk it is done; the board last read it in todo, then could not read it.
        let vault = TempDir::vault(&[("boards/b/one.md", &TASK.replace("status: todo", "status: done"))]);
        let shown = Vault::from_raw([("boards/b/one.md", TASK)]);
        let root = vault.0.clone();
        let model = cx.new(|cx| VaultModel::new(root, shown, cx));
        let short = Change::unread(Path::new("boards/b/one.md"), &std::io::Error::from_raw_os_error(24));
        model.update(cx, |model, cx| model.apply(Update::Files { changes: vec![Read::now(short)] }, cx));
        cx.run_until_parked();
        assert_eq!(status(&model, cx, "one").as_deref(), Some("todo"), "as last read, meanwhile");
        cx.executor().advance_clock(READ_AGAIN_AT_MOST);
        cx.run_until_parked();
        assert_eq!(status(&model, cx, "one").as_deref(), Some("done"), "read again, without a change to wake it");
        assert_eq!(model.read_with(cx, |model, _| model.problems()), None, "nothing left to say");
    }

    #[gpui::test]
    fn a_vault_read_at_launch_as_files_ran_short_is_read_again_on_its_own(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        // As `Vault::load` reads it when the system is short of files: `boards/` not listed.
        let mut short = Vault::default();
        short.apply(Change::unread(Path::new("boards"), &std::io::Error::from_raw_os_error(24)));
        let root = vault.0.clone();
        let model = cx.new(|cx| VaultModel::new(root, short, cx));
        assert_eq!(titles(&model, cx), Vec::<String>::new(), "nothing read yet");
        assert!(model.read_with(cx, |model, _| model.problems()).is_some(), "and said");
        cx.executor().advance_clock(READ_AGAIN_AT_MOST);
        cx.run_until_parked();
        assert_eq!(titles(&model, cx), ["One"], "read again, without a change to wake it");
        assert_eq!(model.read_with(cx, |model, _| model.problems()), None);
    }

    #[test]
    fn what_could_not_be_read_is_read_again_sooner_first_then_less_often() {
        assert_eq!(read_again_after(0), READ_AGAIN_FIRST);
        assert_eq!(read_again_after(1), READ_AGAIN_FIRST * 2);
        assert_eq!(read_again_after(30), READ_AGAIN_AT_MOST, "bounded");
    }

    #[gpui::test]
    fn a_file_changed_elsewhere_reaches_the_board(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", "---\nstatus: todo\n---\n# One\n")]);
        let model = model(cx, &vault);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = heard.clone();
        cx.update(|cx| {
            cx.subscribe(&model, move |_, event: &VaultChanged, _| log.borrow_mut().push(event.clone())).detach()
        });

        vault.write("boards/b/two.md", "---\nstatus: todo\n---\n# Two\n");
        settle(cx);
        assert_eq!(titles(&model, cx).len(), 2, "{:?}", titles(&model, cx));
        assert!(heard.borrow().contains(&VaultChanged(Some("b".into()))));

        vault.write("boards/b/one.md", "---\nstatus: todo\n---\n# One, renamed\n");
        settle(cx);
        assert!(titles(&model, cx).contains(&"One, renamed".to_string()));

        vault.remove("boards/b/two.md");
        settle(cx);
        assert_eq!(titles(&model, cx), ["One, renamed"]);

        vault.write("boards/new/three.md", "---\nstatus: todo\n---\n# Three\n");
        let has_new = |cx: &mut TestAppContext| {
            model.read_with(cx, |m, _| m.vault().board("new").is_some_and(|b| b.tasks().count() == 1))
        };
        settle(cx);
        assert!(has_new(cx), "a new board folder");
    }
}
