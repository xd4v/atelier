//! Each task's code, read only (decisions.md §12 Code): its worktrees' branches, ahead and behind,
//! and what they changed, for its card and its space's status bar; and what each task's branch
//! brought to its repos, kept as it reads (`core::kept`), for a task whose branch landed or whose
//! worktree is gone. Read off the UI thread at launch, then again from file events (the task
//! folders, the clones' refs), never polled.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atelier_core::code_state::{self, Affected, RepoCode};
use atelier_core::kept;
use atelier_core::task::TaskId;
use atelier_core::task_folder;
use atelier_terminal::wakeup::Wakeup;
use gpui::{Context, SharedString, Task};

use crate::watch::Watcher;

pub struct CodeModel {
    work: PathBuf,
    /// The work folder as given, and this Mac's clones list: what following starts from.
    wanted: PathBuf,
    clones: PathBuf,
    /// The vault, whose `.atelier/kept/` holds what each task brought.
    vault: PathBuf,
    /// Tasks done, each one's board and repos: those with nothing kept are looked for in git once
    /// what is kept is read (`kept::backfill`).
    done: Vec<(String, TaskId, Vec<String>)>,
    code: HashMap<TaskId, Vec<RepoCode>>,
    kept: HashMap<TaskId, Vec<kept::Range>>,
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
    /// Why what a task brought was not kept as its code was last read: gone once one is.
    unkept: Option<SharedString>,
    /// Why what tasks brought was not read at launch, or not found in git: said until next launch.
    unread: Option<SharedString>,
    _timer: Option<Task<()>>,
    _follow: Option<Task<()>>,
    _watchers: Vec<Watcher>,
}

impl CodeModel {
    /// Follows the worktrees under `work`, and the refs of the clones in `clones` (repos.json); keeps
    /// what each task brought in `vault`, looking in git for what the tasks `done` brought before.
    pub fn new(
        work: PathBuf,
        clones: PathBuf,
        vault: PathBuf,
        done: Vec<(String, TaskId, Vec<String>)>,
        cx: &mut Context<Self>,
    ) -> CodeModel {
        let model = CodeModel {
            work: PathBuf::new(),
            wanted: work,
            clones,
            vault,
            done,
            code: HashMap::new(),
            kept: HashMap::new(),
            moves: HashMap::new(),
            folders: HashMap::new(),
            dirty: HashSet::new(),
            all: false,
            burst: None,
            reading: false,
            trouble: None,
            unkept: None,
            unread: None,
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
        let (work, clones, vault) = (self.wanted.clone(), self.clones.clone(), self.vault.clone());
        let found = cx.background_executor().spawn(async move {
            let kept = kept::load_all(&vault);
            let made = std::fs::create_dir_all(&work);
            let work = work.canonicalize().unwrap_or(work);
            let gits: Vec<PathBuf> = task_folder::load_clones(&clones)
                .unwrap_or_default()
                .into_values()
                .map(|clone| clone.join(".git"))
                .filter(|git| git.is_dir())
                .filter_map(|git| git.canonicalize().ok())
                .collect();
            (made.err(), work, gits, kept)
        });
        cx.spawn(async move |this, cx| {
            let (unmade, work, gits, (kept, unread)) = found.await;
            let _ = this.update(cx, |model, cx| {
                // Read before any code is, so a range kept is never counted again.
                model.kept = kept.into_iter().collect();
                model.unread = unread.into_iter().next().map(SharedString::from);
                model.follow(unmade, work, gits, cx);
                model.backfill(cx);
            });
        })
        .detach();
    }

    /// The tasks done with nothing kept: what they brought, looked for in git, once a launch.
    fn backfill(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<_> = std::mem::take(&mut self.done)
            .into_iter()
            .filter(|(_, task, repos)| !repos.is_empty() && !self.kept.contains_key(task))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let (vault, work, clones) = (self.vault.clone(), self.wanted.clone(), self.clones.clone());
        let looking = cx.background_executor().spawn(async move {
            let clones = task_folder::load_clones(&clones).unwrap_or_default();
            kept::backfill(&vault, &work, &clones, &wanted)
        });
        cx.spawn(async move |this, cx| {
            let (found, said) = looking.await;
            let _ = this.update(cx, |model, cx| {
                for (task, ranges) in found {
                    // Kept meanwhile as its code was read: that one is newer.
                    model.kept.entry(task).or_insert(ranges);
                }
                if let Some(said) = said.into_iter().next() {
                    model.unread = Some(format!("what done tasks brought is not all found: {said}").into());
                }
                cx.notify();
            });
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
        let (work, vault) = (self.work.clone(), self.vault.clone());
        // Read because their files moved: they moved, whatever the counts say after.
        let touched: HashSet<TaskId> = dirty.iter().map(|(task, _)| task.clone()).collect();
        // What is kept of the tasks read, to keep anew only what moved.
        let kept_before: HashMap<TaskId, Vec<kept::Range>> = match all {
            true => self.kept.clone(),
            false => touched.iter().filter_map(|task| Some((task.clone(), self.kept.get(task)?.clone()))).collect(),
        };
        let reading = cx.background_executor().spawn(async move {
            let folders = all.then(|| code_state::task_folders(&work));
            let read = folders.as_ref().map_or(dirty.as_slice(), Vec::as_slice);
            let code: Vec<(TaskId, Vec<RepoCode>)> =
                read.iter().map(|(task, folder)| (task.clone(), code_state::read_task(folder))).collect();
            let (mut kept_now, mut unkept) = (Vec::new(), None);
            for (task, code) in &code {
                let before = kept_before.get(task).map_or(&[][..], Vec::as_slice);
                match kept::record(&vault, task, code, before) {
                    Ok(Some(ranges)) => kept_now.push((task.clone(), ranges)),
                    Ok(None) => {}
                    Err(why) => unkept = Some(format!("what {task} brought is not kept: {why}")),
                }
            }
            (folders, code, kept_now, unkept)
        });
        cx.spawn(async move |this, cx| {
            let (folders, code, kept_now, unkept) = reading.await;
            let _ = this.update(cx, |model, cx| {
                model.reading = false;
                let mut changed = !kept_now.is_empty() || unkept.is_some();
                // Kept again without trouble: what was said no longer holds.
                if unkept.is_some() || !kept_now.is_empty() {
                    model.unkept = unkept.map(SharedString::from);
                }
                model.kept.extend(kept_now);
                if let Some(folders) = folders {
                    model.folders = folders.into_iter().collect();
                    model.code.retain(|task, _| model.folders.contains_key(task));
                    model.moves.retain(|task, _| model.folders.contains_key(task));
                }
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

    /// Why tasks' code is not followed, or what they brought not kept, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone().or_else(|| self.unkept.clone()).or_else(|| self.unread.clone())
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

    /// A task deleted: what is known of its code goes with it, so a task made again with its id
    /// starts with nothing.
    pub fn forget(&mut self, task: &TaskId, cx: &mut Context<Self>) {
        let known = self.kept.remove(task).is_some() | self.code.remove(task).is_some();
        if known {
            cx.notify();
        }
    }

    /// What a task's branch brought to each of its repos, as kept.
    pub fn kept(&self, task: &TaskId) -> &[kept::Range] {
        self.kept.get(task).map_or(&[], Vec::as_slice)
    }

    /// The card's and the timeline row's words for a task's code (`+184 −22`): its live work while
    /// it has any, else what it brought.
    pub fn words(&self, task: &TaskId) -> Option<String> {
        kept::words(self.of(task), self.kept(task))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Run, TempDir, write};
    use atelier_core::code_state::status_words;
    use gpui::{AppContext, TestAppContext};
    use std::path::Path;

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
            .run();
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

    /// Runs what the files told set off, through the burst's wait: read again.
    fn settle(cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.executor().advance_clock(code_state::CODE_SETTLE);
        cx.run_until_parked();
    }

    /// `git commit` in `dir`, its branch's ref moved in `clone`'s git folder: its watcher told.
    fn commit(dir: &Path, clone: &Path, branch: &str, args: &[&str]) {
        git(dir, args);
        crate::watch::changed(&clone.join(".git/refs/heads").join(branch));
    }

    #[gpui::test]
    fn what_a_task_brought_stays_on_its_card_once_it_lands_and_its_worktree_goes(cx: &mut TestAppContext) {
        let (dir, clone, work, tree) = worktree();
        let vault = dir.0.join("vault");
        let model = cx.new(|cx| CodeModel::new(work.clone(), dir.0.join("repos.json"), vault.clone(), vec![], cx));
        let task = TaskId::parse("drag-cards").unwrap();
        let card = |cx: &mut TestAppContext| model.read_with(cx, |model, _| model.words(&task));
        settle(cx);
        write(tree.join("a.rs"), "two\n");
        commit(&tree, &clone, "task/drag-cards", &["commit", "-q", "-am", "two"]);
        settle(cx);
        assert_eq!(card(cx).as_deref(), Some("+1 \u{2212}1"), "ahead");
        assert!(atelier_core::kept::path(&vault, &task).is_file(), "kept");
        // Landed: main fast-forwarded to it, nothing ahead any more.
        commit(&clone, &clone, "main", &["merge", "-q", "--ff-only", "task/drag-cards"]);
        settle(cx);
        assert_eq!(model.read_with(cx, |model, _| model.of(&task)[0].changes.commits), 0);
        assert_eq!(card(cx).as_deref(), Some("+1 \u{2212}1"), "what it brought");
        // Its worktree gone.
        git(&clone, &["worktree", "remove", tree.to_str().unwrap()]);
        crate::watch::changed(&tree);
        settle(cx);
        assert!(model.read_with(cx, |model, _| model.of(&task).is_empty()));
        assert_eq!(card(cx).as_deref(), Some("+1 \u{2212}1"), "still");
        // Deleted: nothing of it stays for a task made again with its id.
        model.update(cx, |model, cx| model.forget(&task, cx));
        assert_eq!(card(cx), None);
    }

    #[gpui::test]
    fn a_kept_diff_not_read_at_launch_stays_said_while_others_are_kept(cx: &mut TestAppContext) {
        let (dir, clone, work, tree) = worktree();
        let vault = dir.0.join("vault");
        let broken = atelier_core::kept::path(&vault, &TaskId::parse("other").unwrap());
        std::fs::create_dir_all(broken.parent().unwrap()).unwrap();
        std::fs::write(&broken, "{").unwrap();
        let model = cx.new(|cx| CodeModel::new(work, dir.0.join("repos.json"), vault, vec![], cx));
        let said = |cx: &mut TestAppContext| model.read_with(cx, |model, _| model.trouble()).map(|s| s.to_string());
        settle(cx);
        assert!(said(cx).is_some_and(|said| said.contains("other")), "{:?}", said(cx));
        write(tree.join("a.rs"), "two\n");
        commit(&tree, &clone, "task/drag-cards", &["commit", "-q", "-am", "two"]);
        settle(cx);
        assert!(model.read_with(cx, |model, _| !model.kept(&TaskId::parse("drag-cards").unwrap()).is_empty()));
        assert!(said(cx).is_some_and(|said| said.contains("other")), "still unread: {:?}", said(cx));
    }

    #[gpui::test]
    fn what_a_task_done_before_brought_is_found_in_git_at_launch(cx: &mut TestAppContext) {
        let (dir, clone, work, tree) = worktree();
        write(tree.join("a.rs"), "two\nthree\n");
        git(&tree, &["commit", "-q", "-am", "two"]);
        git(&clone, &["merge", "-q", "--ff-only", "task/drag-cards"]);
        git(&clone, &["worktree", "remove", tree.to_str().unwrap()]);
        let task = TaskId::parse("drag-cards").unwrap();
        let done = vec![("b".to_string(), task.clone(), vec!["github.com/o/api".to_string()])];
        let model = cx.new(|cx| CodeModel::new(work, dir.0.join("repos.json"), dir.0.join("vault"), done, cx));
        settle(cx);
        assert_eq!(model.read_with(cx, |model, _| model.words(&task)).as_deref(), Some("+2 \u{2212}1"));
    }

    #[gpui::test]
    fn a_work_folder_that_cannot_be_followed_is_said(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        std::fs::write(dir.0.join("a-file"), "not a folder").unwrap();
        let work = dir.0.join("a-file/work");
        let model = cx.new(|cx| CodeModel::new(work, dir.0.join("repos.json"), dir.0.join("vault"), vec![], cx));
        settle(cx);
        let said = model.read_with(cx, |model, _| model.trouble()).unwrap();
        assert!(said.contains("code is not followed"), "{said}");
    }

    #[gpui::test]
    fn an_edit_keeping_the_counts_still_moves_the_task(cx: &mut TestAppContext) {
        let (dir, _clone, work, tree) = worktree();
        let model = cx.new(|cx| CodeModel::new(work, dir.0.join("repos.json"), dir.0.join("vault"), vec![], cx));
        let task = TaskId::parse("drag-cards").unwrap();
        let card = |cx: &mut TestAppContext| model.read_with(cx, |model, _| model.words(&task));
        settle(cx);
        write(tree.join("a.rs"), "two\n");
        settle(cx);
        assert!(card(cx).is_some(), "the first edit read");
        let before = model.read_with(cx, |model, _| model.moved(&task));
        write(tree.join("a.rs"), "three\n");
        settle(cx);
        assert!(model.read_with(cx, |model, _| model.moved(&task)) > before, "read again");
        assert_eq!(card(cx).as_deref(), Some("+1 \u{2212}1"), "its counts as they were");
    }

    #[gpui::test]
    fn a_clone_linked_after_launch_is_followed_from_then(cx: &mut TestAppContext) {
        let (dir, clone, work, _tree) = worktree();
        let clones = dir.0.join("repos.json");
        std::fs::remove_file(&clones).unwrap();
        let model = cx.new(|cx| CodeModel::new(work, clones.clone(), dir.0.join("vault"), vec![], cx));
        let task = TaskId::parse("drag-cards").unwrap();
        let words = |cx: &mut TestAppContext| model.read_with(cx, |model, _| status_words(model.of(&task)));
        settle(cx);
        assert_eq!(words(cx), ["task/drag-cards"]);
        // Linked now, as a task's space links a clone it finds or makes.
        let known = [("github.com/o/api".to_string(), clone.clone())].into();
        atelier_core::task_folder::save_clones(&clones, &known).unwrap();
        model.update(cx, |model, cx| model.clones_changed(cx));
        cx.run_until_parked();
        std::fs::write(clone.join("c.rs"), "main's\n").unwrap();
        git(&clone, &["add", "."]);
        commit(&clone, &clone, "main", &["commit", "-q", "-m", "main moves"]);
        settle(cx);
        assert_eq!(words(cx), ["task/drag-cards \u{b7} 1 behind main"]);
    }

    #[gpui::test]
    fn a_commit_in_a_worktree_and_main_moving_show_without_a_refresh(cx: &mut TestAppContext) {
        let (dir, clone, work, tree) = worktree();
        let clones = dir.0.join("repos.json");
        let model = cx.new(|cx| CodeModel::new(work, clones, dir.0.join("vault"), vec![], cx));
        let task = TaskId::parse("drag-cards").unwrap();
        let words = |cx: &mut TestAppContext| model.read_with(cx, |model, _| status_words(model.of(&task)));
        let card = |cx: &mut TestAppContext| model.read_with(cx, |model, _| model.words(&task));
        settle(cx);
        assert_eq!(words(cx), ["task/drag-cards"], "read at launch");
        write(tree.join("a.rs"), "one\ntwo\n");
        settle(cx);
        assert_eq!(card(cx).as_deref(), Some("+1"), "an edit not committed yet counts");
        commit(&tree, &clone, "task/drag-cards", &["commit", "-q", "-am", "two"]);
        settle(cx);
        assert_eq!(words(cx), ["task/drag-cards \u{b7} 1 ahead"]);
        std::fs::write(clone.join("c.rs"), "main's\n").unwrap();
        git(&clone, &["add", "."]);
        commit(&clone, &clone, "main", &["commit", "-q", "-m", "main moves"]);
        settle(cx);
        assert_eq!(words(cx), ["task/drag-cards \u{b7} 1 ahead \u{b7} 1 behind main"]);
    }
}
