//! Each task's code, read only (decisions.md §12 Code): its worktrees' branches, ahead and behind,
//! and what they changed, for its card and its space's status bar. Read off the UI thread at
//! launch, then again from file events (the task folders, the clones' refs), never polled.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atelier_core::code_state::{self, Affected, RepoCode};
use atelier_core::task::TaskId;
use atelier_core::task_folder;
use atelier_core::watch::Watcher;
use atelier_terminal::wakeup::Wakeup;
use gpui::{Context, SharedString, Task};

pub struct CodeModel {
    work: PathBuf,
    /// The work folder as given, and this Mac's clones list: what following starts from.
    wanted: PathBuf,
    clones: PathBuf,
    code: HashMap<TaskId, Vec<RepoCode>>,
    /// Reads of each task after its files moved (`moved`).
    moves: HashMap<TaskId, u64>,
    /// Each task's folder holding worktrees, as last found.
    folders: HashMap<TaskId, PathBuf>,
    /// What waits to be read: these tasks, or every task folder found again (`all`).
    dirty: HashSet<TaskId>,
    all: bool,
    /// The first and last event of the burst waiting, and whether a read is running.
    burst: Option<(Instant, Instant)>,
    reading: bool,
    trouble: Option<SharedString>,
    _timer: Option<Task<()>>,
    _follow: Option<Task<()>>,
    _watchers: Vec<Watcher>,
}

impl CodeModel {
    /// Follows the worktrees under `work`, and the refs of the clones in `clones` (repos.json).
    pub fn new(work: PathBuf, clones: PathBuf, cx: &mut Context<Self>) -> CodeModel {
        let model = CodeModel {
            work: PathBuf::new(),
            wanted: work,
            clones,
            code: HashMap::new(),
            moves: HashMap::new(),
            folders: HashMap::new(),
            dirty: HashSet::new(),
            all: false,
            burst: None,
            reading: false,
            trouble: None,
            _timer: None,
            _follow: None,
            _watchers: Vec::new(),
        };
        model.start(cx);
        model
    }

    /// This Mac's clones changed (one linked): their git folders followed from now.
    pub fn clones_changed(&mut self, cx: &mut Context<Self>) {
        self.start(cx);
    }

    /// The disk first, off the UI thread: the work folder made (watched from launch, even before
    /// its first task folder), the real paths file events name, the clones known; then followed.
    fn start(&self, cx: &mut Context<Self>) {
        let (work, clones) = (self.wanted.clone(), self.clones.clone());
        let found = cx.background_executor().spawn(async move {
            let made = std::fs::create_dir_all(&work);
            let work = work.canonicalize().unwrap_or(work);
            let gits: Vec<PathBuf> = task_folder::load_clones(&clones)
                .unwrap_or_default()
                .into_values()
                .map(|clone| clone.join(".git"))
                .filter(|git| git.is_dir())
                .filter_map(|git| git.canonicalize().ok())
                .collect();
            (made.err(), work, gits)
        });
        cx.spawn(async move |this, cx| {
            let (unmade, work, gits) = found.await;
            let _ = this.update(cx, |model, cx| model.follow(unmade, work, gits, cx));
        })
        .detach();
    }

    /// Follows the work folder and the clones' git folders, then reads every task's code.
    fn follow(&mut self, unmade: Option<std::io::Error>, work: PathBuf, gits: Vec<PathBuf>, cx: &mut Context<Self>) {
        // Events are told apart on the watcher's thread; the UI hears of those that matter, each
        // once a batch, however many came (an agent's build): bounded by the tasks.
        let pending = Arc::new(Mutex::new(HashSet::new()));
        let woken = Wakeup::new();
        let watch = |root: &PathBuf| {
            let (pending, woken, work, gits) = (pending.clone(), woken.clone(), work.clone(), gits.clone());
            Watcher::new(root, move |events| {
                let affected = events.iter().map(|event| match event.rescan {
                    // The system lost track below it: everything is read again.
                    true => Affected::All,
                    false => code_state::affected(&event.path, &work, &gits),
                });
                let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
                let before = pending.len();
                pending.extend(affected.filter(|affected| *affected != Affected::Nothing));
                if pending.len() > before {
                    woken.signal();
                }
            })
            .map_err(|e| format!("{}: {e}", root.display()))
        };
        let (watchers, failed): (Vec<_>, Vec<_>) =
            std::iter::once(&work).chain(&gits).map(watch).partition(Result::is_ok);
        let why = unmade.map(|e| format!("{}: {e}", work.display())).or(failed.into_iter().find_map(Result::err));
        self.trouble = why.map(|why| format!("tasks' code is not followed: {why}").into());
        self._watchers = watchers.into_iter().flatten().collect();
        self._follow = Some(cx.spawn(async move |this, cx| {
            while woken.wait().await {
                let affected = std::mem::take(&mut *pending.lock().unwrap_or_else(|e| e.into_inner()));
                if this.update(cx, |model, cx| model.touched(affected, cx)).is_err() {
                    return;
                }
            }
        }));
        self.work = work;
        self.all = true;
        self.read(cx);
        cx.notify();
    }

    /// Files changed: what they concern is read once they hold still.
    fn touched(&mut self, affected: HashSet<Affected>, cx: &mut Context<Self>) {
        for affected in affected {
            match affected {
                Affected::Task(task) if self.folders.contains_key(&task) => {
                    self.dirty.insert(task);
                }
                // A clone's base moving: its tasks only.
                Affected::Clone(git) => {
                    let tasks = self.code.iter().map(|(task, code)| (task, code.as_slice()));
                    self.dirty.extend(code_state::of_clone(tasks, &git));
                }
                // A task folder new since, or the system lost track: every task, found again.
                Affected::Task(_) | Affected::All => self.all = true,
                Affected::Nothing => {}
            }
        }
        let now = cx.background_executor().now();
        let first = self.burst.map_or(now, |(first, _)| first);
        self.burst = Some((first, now));
        self.arm(cx);
    }

    fn arm(&mut self, cx: &mut Context<Self>) {
        let Some((first, last)) = self.burst else { return };
        let now = cx.background_executor().now();
        let wait = code_state::wait(now.saturating_duration_since(first), now.saturating_duration_since(last));
        self._timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |model, cx| model.due(cx));
        }));
    }

    fn due(&mut self, cx: &mut Context<Self>) {
        let Some((first, last)) = self.burst else { return };
        let now = cx.background_executor().now();
        if code_state::wait(now.saturating_duration_since(first), now.saturating_duration_since(last)) > Duration::ZERO
        {
            return self.arm(cx);
        }
        self.read(cx);
    }

    /// Reads what waits, off the UI thread; one read at a time, what comes meanwhile after it.
    fn read(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            return;
        }
        self.burst = None;
        let all = std::mem::take(&mut self.all);
        let dirty: Vec<(TaskId, PathBuf)> = std::mem::take(&mut self.dirty)
            .into_iter()
            .filter_map(|task| self.folders.get(&task).map(|folder| (task, folder.clone())))
            .collect();
        if !all && dirty.is_empty() {
            return;
        }
        self.reading = true;
        let work = self.work.clone();
        // Read because their files moved: they moved, whatever the counts say after.
        let touched: HashSet<TaskId> = dirty.iter().map(|(task, _)| task.clone()).collect();
        let reading = cx.background_executor().spawn(async move {
            let folders = all.then(|| code_state::task_folders(&work));
            let read = folders.as_ref().map_or(dirty.as_slice(), Vec::as_slice);
            let code: Vec<(TaskId, Vec<RepoCode>)> =
                read.iter().map(|(task, folder)| (task.clone(), code_state::read_task(folder))).collect();
            (folders, code)
        });
        cx.spawn(async move |this, cx| {
            let (folders, code) = reading.await;
            let _ = this.update(cx, |model, cx| {
                model.reading = false;
                if let Some(folders) = folders {
                    model.folders = folders.into_iter().collect();
                    model.code.retain(|task, _| model.folders.contains_key(task));
                    model.moves.retain(|task, _| model.folders.contains_key(task));
                }
                let mut changed = false;
                for (task, read) in code {
                    if touched.contains(&task) || model.code.get(&task) != Some(&read) {
                        changed = true;
                        *model.moves.entry(task.clone()).or_default() += 1;
                    }
                    model.code.insert(task, read);
                }
                if changed {
                    cx.notify();
                }
                // What came while it read.
                if model.all || !model.dirty.is_empty() {
                    model.read(cx);
                }
            });
        })
        .detach();
    }

    /// Why tasks' code is not followed, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone()
    }

    /// How many times `task`'s code was read after its files moved: what follows its whole text
    /// (a diff) reads again when this does, an edit keeping its counts too.
    pub fn moved(&self, task: &TaskId) -> u64 {
        self.moves.get(task).copied().unwrap_or(0)
    }

    /// A task's worktrees, by repo name.
    pub fn of(&self, task: &TaskId) -> &[RepoCode] {
        self.code.get(task).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use atelier_core::code_state::{card_words, status_words};
    use gpui::{AppContext, TestAppContext};
    use std::path::Path;
    use std::time::Duration;

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
                "-c",
                "user.name=D",
                "-c",
                "user.email=d@x",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// A clone known to this Mac (repos.json), and a task's worktree of it under the work folder.
    fn worktree() -> (TempDir, PathBuf, PathBuf, PathBuf) {
        let dir = TempDir::new();
        let clone = dir.0.join("code/api");
        std::fs::create_dir_all(&clone).unwrap();
        git(&clone, &["init", "-q"]);
        std::fs::write(clone.join("a.rs"), "one\n").unwrap();
        git(&clone, &["add", "."]);
        git(&clone, &["commit", "-q", "-m", "base"]);
        let work = dir.0.join("vault/work");
        let tree = work.join("b/drag-cards/api");
        std::fs::create_dir_all(tree.parent().unwrap()).unwrap();
        git(&clone, &["worktree", "add", "-q", "-b", "task/drag-cards", tree.to_str().unwrap()]);
        let clones = dir.0.join("repos.json");
        let known = [("github.com/o/api".to_string(), clone.clone())].into();
        atelier_core::task_folder::save_clones(&clones, &known).unwrap();
        (dir, clone, work, tree)
    }

    fn until(cx: &mut TestAppContext, done: impl Fn(&mut TestAppContext) -> bool) -> bool {
        (0..400).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
            done(cx)
        })
    }

    #[gpui::test]
    fn a_work_folder_that_cannot_be_followed_is_said(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = TempDir::new();
        std::fs::write(dir.0.join("a-file"), "not a folder").unwrap();
        let work = dir.0.join("a-file/work");
        let model = cx.new(|cx| CodeModel::new(work, dir.0.join("repos.json"), cx));
        assert!(until(cx, |cx| model.read_with(cx, |model, _| model.trouble().is_some())));
        let said = model.read_with(cx, |model, _| model.trouble()).unwrap();
        assert!(said.contains("code is not followed"), "{said}");
    }

    #[gpui::test]
    fn an_edit_keeping_the_counts_still_moves_the_task(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (dir, _clone, work, tree) = worktree();
        let model = cx.new(|cx| CodeModel::new(work, dir.0.join("repos.json"), cx));
        let task = TaskId::parse("drag-cards").unwrap();
        let card = |cx: &mut TestAppContext| model.read_with(cx, |model, _| card_words(model.of(&task)));
        std::fs::write(tree.join("a.rs"), "two\n").unwrap();
        assert!(until(cx, |cx| card(cx).is_some()), "the first edit read");
        let before = model.read_with(cx, |model, _| model.moved(&task));
        std::fs::write(tree.join("a.rs"), "three\n").unwrap();
        assert!(until(cx, |cx| model.read_with(cx, |model, _| model.moved(&task)) > before), "read again");
        assert_eq!(card(cx).as_deref(), Some("+1 \u{2212}1"), "its counts as they were");
    }

    #[gpui::test]
    fn a_clone_linked_after_launch_is_followed_from_then(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (dir, clone, work, _tree) = worktree();
        let clones = dir.0.join("repos.json");
        std::fs::remove_file(&clones).unwrap();
        let model = cx.new(|cx| CodeModel::new(work, clones.clone(), cx));
        let task = TaskId::parse("drag-cards").unwrap();
        let words = |cx: &mut TestAppContext| model.read_with(cx, |model, _| status_words(model.of(&task)));
        assert!(until(cx, |cx| words(cx) == ["task/drag-cards"]), "{:?}", words(cx));
        // Linked now, as a task's space links a clone it finds or makes.
        let known = [("github.com/o/api".to_string(), clone.clone())].into();
        atelier_core::task_folder::save_clones(&clones, &known).unwrap();
        model.update(cx, |model, cx| model.clones_changed(cx));
        cx.run_until_parked();
        std::fs::write(clone.join("c.rs"), "main's\n").unwrap();
        git(&clone, &["add", "."]);
        git(&clone, &["commit", "-q", "-m", "main moves"]);
        assert!(until(cx, |cx| words(cx) == ["task/drag-cards \u{b7} 1 behind main"]), "{:?}", words(cx));
    }

    #[gpui::test]
    fn a_commit_in_a_worktree_and_main_moving_show_without_a_refresh(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (dir, clone, work, tree) = worktree();
        let clones = dir.0.join("repos.json");
        let model = cx.new(|cx| CodeModel::new(work, clones, cx));
        let task = TaskId::parse("drag-cards").unwrap();
        let words = |cx: &mut TestAppContext| model.read_with(cx, |model, _| status_words(model.of(&task)));
        let card = |cx: &mut TestAppContext| model.read_with(cx, |model, _| card_words(model.of(&task)));
        assert!(until(cx, |cx| words(cx) == ["task/drag-cards"]), "read at launch: {:?}", words(cx));
        std::fs::write(tree.join("a.rs"), "one\ntwo\n").unwrap();
        assert!(until(cx, |cx| card(cx).as_deref() == Some("+1")), "an edit not committed yet counts");
        git(&tree, &["commit", "-q", "-am", "two"]);
        assert!(until(cx, |cx| words(cx) == ["task/drag-cards \u{b7} 1 ahead"]), "{:?}", words(cx));
        std::fs::write(clone.join("c.rs"), "main's\n").unwrap();
        git(&clone, &["add", "."]);
        git(&clone, &["commit", "-q", "-m", "main moves"]);
        assert!(
            until(cx, |cx| words(cx) == ["task/drag-cards \u{b7} 1 ahead \u{b7} 1 behind main"]),
            "{:?}",
            words(cx)
        );
    }
}
