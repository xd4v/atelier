//! The vault as the app holds it: loaded once, then kept up to date file by file as the watcher
//! reports changes (decisions.md §6 Board). Reading files happens on the background executor; the
//! UI thread only applies what was read.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use atelier_core::task::{Task as TaskFile, TaskId};
use atelier_core::vault::{Change, Problem, Refresh, Vault, refresh_for, task_path};
use atelier_core::watch::{Event, Watcher};
use atelier_terminal::wakeup::Wakeup;
use gpui::{Context, EventEmitter, SharedString, Task};

/// A board changed (its name), or the whole vault was read again (`None`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultChanged(pub Option<String>);

pub struct VaultModel {
    root: PathBuf,
    vault: Vault,
    trouble: Option<SharedString>,
    /// The last move that could not be written; the next one written clears it. Kept apart, so
    /// reading the vault again never hides it.
    move_trouble: Option<SharedString>,
    problems: Option<SharedString>,
    /// Moves being written, by file: the status each should end at.
    moves: HashMap<PathBuf, String>,
    /// Files changed by someone else while a move was being written: read again after it.
    read_after_move: HashSet<PathBuf>,
    /// The number of the last read applied, by file; and of the last whole reload.
    applied: HashMap<PathBuf, u64>,
    reloaded: u64,
    _watcher: Option<Watcher>,
    _follow: Option<Task<()>>,
}

/// What the background read of a batch of changes found.
pub(crate) enum Update {
    Files {
        changes: Vec<Read>,
        unreadable: Vec<String>,
    },
    /// The whole vault read again, numbered as a read: anything read before it is older.
    Reload(std::io::Result<Vault>, u64),
}

impl EventEmitter<VaultChanged> for VaultModel {}

/// A task landed in a column, its file saying so, whoever moved it (you, `atl`, an agent, an
/// editor): that column's hooks run (decisions.md §11).
pub struct Entered {
    pub board: String,
    pub task: TaskId,
    pub status: String,
}

impl EventEmitter<Entered> for VaultModel {}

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
                    let root = root.clone();
                    let update = cx.background_executor().spawn(async move { read(&root, events) }).await;
                    if this.update(cx, |model, cx| model.apply(update, cx)).is_err() {
                        return;
                    }
                }
            })
        });
        let problems = problems_note(&vault.problems()).map(SharedString::from);
        VaultModel {
            root,
            vault,
            trouble,
            move_trouble: None,
            problems,
            moves: HashMap::new(),
            read_after_move: HashSet::new(),
            applied: HashMap::new(),
            reloaded: 0,
            _watcher: watcher,
            _follow: follow,
        }
    }

    pub(crate) fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::Files { changes, unreadable } => {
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
                let paths: Vec<PathBuf> = changes.iter().map(|read| read.path().to_path_buf()).collect();
                let mut boards: Vec<String> =
                    changes.into_iter().filter_map(|read| self.vault.apply(read.change)).collect();
                for (path, before) in paths.iter().zip(columns_before) {
                    if let Some((board, task, column)) = self.vault.column_at(path)
                        && before.is_some_and(|before| before != column)
                    {
                        cx.emit(Entered { board: board.name().to_string(), task, status: column });
                    }
                }
                boards.dedup();
                self.trouble = unreadable.first().map(|why| why.clone().into());
                for board in boards {
                    cx.emit(VaultChanged(Some(board)));
                }
            }
            Update::Reload(Ok(vault), seq) => {
                self.reloaded = seq;
                let before = std::mem::replace(&mut self.vault, vault);
                // A file read after the reload began, or a move still being written, is newer
                // than the reload: kept as the screen had it.
                self.applied.retain(|_, read| *read > seq);
                for path in self.applied.keys().chain(self.moves.keys()) {
                    self.vault.keep(&before, path);
                }
                self.trouble = None;
                cx.emit(VaultChanged(None));
            }
            Update::Reload(Err(e), _) => self.trouble = Some(format!("cannot read the vault again: {e}").into()),
        }
        self.problems = problems_note(&self.vault.problems()).map(SharedString::from);
        cx.notify();
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// Moves a task to the column `status` (a drag, ⌥← / ⌥→): on screen at once, then its
    /// `status:` line rewritten off the UI thread. If the write fails, the task goes back to
    /// what its file says and the status bar says why.
    pub fn move_task(&mut self, id: &TaskId, status: &str, cx: &mut Context<Self>) {
        let Ok((board, task)) = self.vault.find(id) else { return };
        if board.column_of(task) == status || !board.config().columns.iter().any(|column| column == status) {
            return;
        }
        let path = task_path(board.name(), id);
        if let Some(board) = self.vault.set_status(id, status, SystemTime::now()) {
            cx.emit(VaultChanged(Some(board)));
            cx.notify();
        }
        // One write in flight per file; a move asked meanwhile waits as the status wanted, so
        // quick moves end where the last one said, written in order.
        let writing = self.moves.contains_key(&path);
        self.moves.insert(path.clone(), status.to_string());
        if !writing {
            self.write_status(id.clone(), path, status.to_string(), cx);
        }
    }

    /// A task just written by Atelier (the new task sheet): on the board at once, before the
    /// watcher says so. `path` is relative to the vault.
    pub fn created(&mut self, path: PathBuf, contents: String, cx: &mut Context<Self>) {
        let change = Change::Written { path, contents, modified: Some(SystemTime::now()) };
        self.apply(Update::Files { changes: vec![Read::now(change)], unreadable: Vec::new() }, cx);
    }

    /// Reads one file again off the UI thread and applies it.
    fn read_again(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let read = cx.background_executor().spawn(async move { read_file(&root, path) });
        cx.spawn(async move |this, cx| {
            let (change, unreadable) = read.await;
            let unreadable = unreadable.into_iter().collect();
            let _ = this.update(cx, |model, cx| model.apply(Update::Files { changes: vec![change], unreadable }, cx));
        })
        .detach();
    }

    /// Writes `status` into the task's file off the UI thread, then writes again if a later move
    /// is waiting; once none is, the file as it now is reaches the screen.
    fn write_status(&mut self, id: TaskId, path: PathBuf, status: String, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let write = cx.background_executor().spawn({
            let (path, status) = (path.clone(), status.clone());
            async move {
                let written = TaskFile::edit_file(&root.join(&path), |task| task.set_status(&status));
                // Whatever happened, the file as it now is: the move, or what was there before it.
                (written.err().map(|e| e.to_string()), read_file(&root, path))
            }
        });
        cx.spawn(async move |this, cx| {
            let (failed, (change, unreadable)) = write.await;
            let _ = this.update(cx, |model, cx| {
                let wanted = model.moves.get(&path).cloned();
                match (failed, wanted) {
                    (None, Some(wanted)) if wanted != status => model.write_status(id, path, wanted, cx),
                    (failed, _) => {
                        model.moves.remove(&path);
                        // Written: the task is in its column now, by its file.
                        if failed.is_none()
                            && let Some((board, _, _)) = model.vault.column_at(&path)
                        {
                            let board = board.name().to_string();
                            cx.emit(Entered { board, task: id.clone(), status: status.clone() });
                        }
                        let unreadable = unreadable.into_iter().collect();
                        model.apply(Update::Files { changes: vec![change], unreadable }, cx);
                        if model.read_after_move.remove(&path) {
                            model.read_again(path.clone(), cx);
                        }
                        model.move_trouble = failed.map(|why| format!("could not move {id}: {why}").into());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// What went wrong following the vault, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.move_trouble.clone().or_else(|| self.trouble.clone())
    }

    /// Files in the vault it cannot read, for the status bar; worked out when the vault changes.
    pub fn problems(&self) -> Option<SharedString> {
        self.problems.clone()
    }
}

/// Events kept for the UI before a burst is read as "read the vault again" instead: replaying
/// this many one by one would cost more than a reload, and the buffer stays bounded.
const MAX_PENDING: usize = 10_000;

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
        let (Change::Written { path, .. } | Change::Removed { path }) = &self.change;
        path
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
            Refresh::Ignore => {}
            Refresh::Reload => {
                let seq = next_read();
                return Update::Reload(Vault::load(root), seq);
            }
            Refresh::File(path) => {
                files.insert(path);
            }
        }
    }
    let mut changes = Vec::new();
    let mut unreadable = Vec::new();
    for path in files {
        let (change, error) = read_file(root, path);
        changes.push(change);
        unreadable.extend(error);
    }
    Update::Files { changes, unreadable }
}

/// One board file as it now is on disk (`path` relative to `root`): its contents and time, or
/// gone; and why, if it is there but cannot be read.
fn read_file(root: &Path, path: PathBuf) -> (Read, Option<String>) {
    let seq = next_read();
    let read = std::fs::File::open(root.join(&path)).and_then(|mut file| {
        let mut contents = String::new();
        std::io::Read::read_to_string(&mut file, &mut contents)?;
        Ok((contents, file.metadata().and_then(|m| m.modified()).ok()))
    });
    match read {
        Ok((contents, modified)) => (Read { change: Change::Written { path, contents, modified }, seq }, None),
        Err(e) => {
            let why =
                (e.kind() != std::io::ErrorKind::NotFound).then(|| format!("cannot read {}: {e}", path.display()));
            (Read { change: Change::Removed { path }, seq }, why)
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use gpui::{AppContext, Entity, TestAppContext};
    use std::time::Duration;

    /// Lets the watcher and the background executor run until `done` holds, for up to five
    /// seconds.
    pub fn settle_until(cx: &mut TestAppContext, done: impl Fn(&mut TestAppContext) -> bool) -> bool {
        for _ in 0..500 {
            cx.run_until_parked();
            if done(cx) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn model(cx: &mut TestAppContext, vault: &TempDir) -> Entity<VaultModel> {
        cx.executor().allow_parking();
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
        let status = std::process::Command::new("mkfifo").arg(dir.0.join("one.md")).status().unwrap();
        assert!(status.success());
        let root = dir.0.clone();
        let reading = std::thread::spawn(move || read_file(&root, "one.md".into()).0);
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

    const TASK: &str = "---\nstatus: todo # where it is\nassignee: david\ntags: [a, b]\n---\n\n# One\n\nBody.\n";

    #[gpui::test]
    fn a_move_shows_at_once_and_changes_one_line_on_disk(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", TASK)]);
        let model = model(cx, &vault);
        let id = TaskId::parse("one").unwrap();
        model.update(cx, |model, cx| model.move_task(&id, "review", cx));
        assert_eq!(status(&model, cx, "one").as_deref(), Some("review"), "before anything is written");
        let file = vault.0.join("boards/b/one.md");
        let written = || std::fs::read_to_string(&file).unwrap();
        assert!(settle_until(cx, |_| written() != TASK), "written");
        let (before, after): (Vec<&str>, String) = (TASK.lines().collect(), written());
        let changed: Vec<(&str, &str)> = before.iter().copied().zip(after.lines()).filter(|(a, b)| a != b).collect();
        assert_eq!(changed, [("status: todo # where it is", "status: review # where it is")]);
        assert_eq!(after.lines().count(), before.len());
        assert_eq!(model.read_with(cx, |model, _| model.trouble()), None);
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
            model.apply(Update::Files { changes: vec![Read::now(change)], unreadable: Vec::new() }, cx);
            model.apply(Update::Reload(reloaded, seq), cx);
        });
        assert_eq!(status(&model, cx, "one").as_deref(), Some("done"));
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
        let back = settle_until(cx, |cx| status(&model, cx, "one").as_deref() == Some("todo"));
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(back, "the task goes back to what its file says");
        let trouble = model.read_with(cx, |model, _| model.trouble()).expect("said");
        assert!(trouble.starts_with("could not move one: "), "{trouble}");
        assert_eq!(std::fs::read_to_string(vault.0.join("boards/b/one.md")).unwrap(), TASK);
    }

    #[gpui::test]
    fn a_file_changed_elsewhere_reaches_the_board(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/one.md", "---\nstatus: todo\n---\n# One\n")]);
        let model = model(cx, &vault);
        // Making the vault a moment ago may still be reported; listen from a quiet start.
        std::thread::sleep(Duration::from_millis(200));
        cx.run_until_parked();
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = heard.clone();
        cx.update(|cx| {
            cx.subscribe(&model, move |_, event: &VaultChanged, _| log.borrow_mut().push(event.clone())).detach()
        });

        vault.write("boards/b/two.md", "---\nstatus: todo\n---\n# Two\n");
        assert!(settle_until(cx, |cx| titles(&model, cx).len() == 2), "{:?}", titles(&model, cx));
        assert!(heard.borrow().contains(&VaultChanged(Some("b".into()))));

        vault.write("boards/b/one.md", "---\nstatus: todo\n---\n# One, renamed\n");
        assert!(settle_until(cx, |cx| titles(&model, cx).contains(&"One, renamed".to_string())));

        std::fs::remove_file(vault.0.join("boards/b/two.md")).unwrap();
        assert!(settle_until(cx, |cx| titles(&model, cx) == ["One, renamed"]), "{:?}", titles(&model, cx));

        vault.write("boards/new/three.md", "---\nstatus: todo\n---\n# Three\n");
        let has_new = |cx: &mut TestAppContext| {
            model.read_with(cx, |m, _| m.vault().board("new").is_some_and(|b| b.tasks().count() == 1))
        };
        assert!(settle_until(cx, has_new), "a new board folder");
    }
}
