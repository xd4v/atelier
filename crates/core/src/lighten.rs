//! Keeping task folders light (`docs/plans/light-task-folders.md`): once a day, the copy of a done
//! task whose work is on its repo's default branch goes; its branch stays, and opening the task
//! makes the copy again.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use crate::git;
use crate::task::TaskId;
use crate::vault::{Board, TaskSummary, Vault};

/// The first pass, this long after a vault's workspace is made: launch has settled, the space you
/// had open has started (so it is busy).
pub const FIRST_AFTER: Duration = Duration::from_secs(60);

/// Then a pass this often: housekeeping, not following a change (a PR merged elsewhere raises no
/// event here), so a clock, and a copy going hours later costs nothing.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// The branches `copy`'s work lands on: its repo's default branch, local and `origin/`'s, as
/// `origin/HEAD` names it, else `main` or `master`. Never `HEAD`: in a copy it is the task's own.
fn bases(copy: &Path) -> Vec<String> {
    let has = |name: &str| git::run(copy, &["show-ref", "--verify", "--quiet", name]).is_ok();
    let names = match git::run(copy, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]) {
        Ok(remote) => vec![remote.strip_prefix("origin/").unwrap_or(&remote).to_string()],
        Err(_) => vec!["main".to_string(), "master".to_string()],
    };
    let mut bases = Vec::new();
    for name in names {
        if has(&format!("refs/heads/{name}")) {
            bases.push(name.clone());
        }
        if has(&format!("refs/remotes/origin/{name}")) {
            bases.push(format!("origin/{name}"));
        }
    }
    bases
}

/// Whether `branch`, checked out in `copy`, has landed on its repo's default branch, however it
/// was merged: a merge or a fast-forward, a rebase, or a squash. A miss keeps a copy; none takes
/// one wrongly. Git: off the UI thread.
pub fn landed(copy: &Path, branch: &str) -> Result<bool, String> {
    for base in bases(copy) {
        if git::run(copy, &["merge-base", "--is-ancestor", branch, &base]).is_ok()
            || rebased(copy, branch, &base)?
            || squashed(copy, branch, &base)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether each of `branch`'s commits has its equal on `base` (`git cherry`: every line `-`).
fn rebased(copy: &Path, branch: &str, base: &str) -> Result<bool, String> {
    let said = git::run(copy, &["cherry", base, branch])?;
    Ok(!said.is_empty() && said.lines().all(|line| line.starts_with('-')))
}

/// How many of the base's latest commits a squash is looked for in.
const SQUASH_LOOKS_BACK: usize = 1_000;

/// How many files a squash is looked for in by name, at most.
const MOST_FILES_NAMED: usize = 1_000;

/// Whether `branch`'s whole change, from where it left `base`, is one commit on `base` since: its
/// patch id among theirs, read only for the files it changed (a squash merge).
fn squashed(copy: &Path, branch: &str, base: &str) -> Result<bool, String> {
    // No commit in common (an orphan branch): nothing of it can be on the base. Git says so by
    // its exit alone, so this is no error to say.
    let Ok(from) = git::run(copy, &["merge-base", base, branch]) else { return Ok(false) };
    let plain = ["--no-color", "--no-ext-diff", "--no-renames"];
    let files = git::run(copy, &[["diff", "--name-only", "-z"].as_slice(), &plain, &[&from, branch]].concat())?;
    let files: Vec<String> =
        files.split('\0').filter(|file| !file.is_empty()).map(|file| format!(":(literal){file}")).collect();
    if files.is_empty() {
        return Ok(false);
    }
    let change = git::run_untrimmed(copy, &[["diff"].as_slice(), &plain, &[&from, branch]].concat())?;
    let Some(id) = patch_ids(copy, change)?.into_iter().next() else { return Ok(false) };
    let (range, most) = (format!("{from}..{base}"), format!("--max-count={SQUASH_LOOKS_BACK}"));
    let mut log = [["log", "-p", "--no-merges"].as_slice(), &plain, &[&most, &range]].concat();
    // Its files named, when they fit on a command line; else every file's change is read.
    if files.len() <= MOST_FILES_NAMED {
        log.push("--");
        log.extend(files.iter().map(String::as_str));
    }
    let since = git::run_untrimmed(copy, &log)?;
    Ok(patch_ids(copy, since)?.contains(&id))
}

/// The patch id of each change in `patches` (`git diff` or `git log -p` output), in order.
fn patch_ids(copy: &Path, patches: String) -> Result<Vec<String>, String> {
    let said = git::run_given(copy, &["patch-id", "--stable"], patches.into_bytes())?;
    Ok(said.lines().filter_map(|line| line.split(' ').next()).map(String::from).collect())
}

/// What lightening a copy came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It went, and this many bytes of disk with it.
    Freed(u64),
    /// It stayed, and why.
    Kept(Kept),
}

/// Why a done task's copy stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// It is not on its task's branch (another, or none): what it holds may be on no branch.
    OffBranch,
    /// It holds work not committed, untracked files too.
    Uncommitted,
    /// Its branch's work is not on the default branch.
    NotLanded,
}

/// The longest taking a copy away may take: its build output can be a hundred thousand files on a
/// slow disk, and git stopped half way would leave a copy git no longer reads.
const REMOVE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Takes `copy` away when it is on `branch`, holds nothing not committed and has landed: the
/// copy whole (`git worktree remove`, which checks it again), then its task folder if that left it
/// empty. Its branch stays. Git and the disk: off the UI thread.
pub fn lighten(copy: &Path, branch: &str) -> Result<Outcome, String> {
    if git::branch(copy).as_deref() != Some(branch) {
        return Ok(Outcome::Kept(Kept::OffBranch));
    }
    if !git::run(copy, &["status", "--porcelain", "--ignore-submodules=none"])?.is_empty() {
        return Ok(Outcome::Kept(Kept::Uncommitted));
    }
    if !landed(copy, branch)? {
        return Ok(Outcome::Kept(Kept::NotLanded));
    }
    let common = git::run(copy, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let freed = size(copy);
    let remove = ["worktree", "remove", &copy.to_string_lossy()];
    git::run_waiting(Path::new(&common), &remove, REMOVE_TIMEOUT)?;
    // Its task folder, when the copy was all it held: a folder holding anything else stays.
    if let Some(folder) = copy.parent() {
        let _ = std::fs::remove_dir(folder);
    }
    Ok(Outcome::Freed(freed))
}

/// The disk `path` takes, what is under it counted, links not followed.
fn size(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let mut total = 0;
    let mut left = vec![path.to_path_buf()];
    while let Some(path) = left.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        // Blocks, not length: what giving it back frees.
        total += meta.blocks() * 512;
        if meta.is_dir() {
            left.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|entry| entry.path()));
        }
    }
    total
}

/// The task folders whose copies are being taken away, as `(work, task's folder name)`, and the
/// signal that one was let go.
static CLAIMED: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());
static LET_GO: Condvar = Condvar::new();

/// A task's copies being taken away: making or moving its folder (`wait_for`) waits until it is
/// let go (dropped). Taken on the UI thread, where spaces open and moves start, before the work
/// goes off it, so one that starts after never finds a copy half gone.
#[derive(Debug)]
pub struct Claim {
    key: (PathBuf, String),
}

/// Claims `task`'s copies under `work`; `None` when another pass has them.
pub fn claim(work: &Path, task: &TaskId) -> Option<Claim> {
    let key = (work.to_path_buf(), task.name().to_string());
    let mut claimed = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    if claimed.contains(&key) {
        return None;
    }
    claimed.push(key.clone());
    Some(Claim { key })
}

impl Drop for Claim {
    fn drop(&mut self) {
        CLAIMED.lock().unwrap_or_else(|e| e.into_inner()).retain(|key| *key != self.key);
        LET_GO.notify_all();
    }
}

/// Returns once nothing is taking `task`'s copies under `work` away: at once, nearly always. Blocks
/// meanwhile: off the UI thread.
pub fn wait_for(work: &Path, task: &TaskId) {
    let key = (work.to_path_buf(), task.name().to_string());
    let claimed = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    let _free = LET_GO.wait_while(claimed, |claimed| claimed.contains(&key)).unwrap_or_else(|e| e.into_inner());
}

/// What a pass came to, said in the status bar once it ends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The tasks a copy of which went, and how many copies went.
    pub tasks: usize,
    pub copies: usize,
    pub freed: u64,
    /// Each copy that should have gone and could not: its task and why.
    pub failed: Vec<(TaskId, String)>,
}

impl Report {
    /// Counts what lightening `task`'s copies came to.
    pub fn add(&mut self, task: &TaskId, outcomes: &[Result<Outcome, String>]) {
        let mut went = false;
        for outcome in outcomes {
            match outcome {
                Ok(Outcome::Freed(bytes)) => {
                    (went, self.copies, self.freed) = (true, self.copies + 1, self.freed + bytes);
                }
                Ok(Outcome::Kept(_)) => {}
                Err(why) => self.failed.push((task.clone(), why.clone())),
            }
        }
        self.tasks += usize::from(went);
    }

    /// The status bar's words, and what failed, in coral after them; `None` when nothing went and
    /// nothing failed: a pass that freed nothing says nothing.
    pub fn said(&self) -> Option<(String, Option<String>)> {
        let failed = self.failed.first().map(|(task, why)| {
            let more = match self.failed.len() - 1 {
                0 => String::new(),
                more => format!(" (and {more} more)"),
            };
            format!("{}'s copy stayed: {why}{more}", task.name())
        });
        let whose = match (self.tasks, self.copies) {
            (0, _) => return failed.map(|failed| ("no disk freed".to_string(), Some(failed))),
            (1, 1) => "a merged task's copy".to_string(),
            (1, _) => "a merged task's copies".to_string(),
            (tasks, _) => format!("{tasks} merged tasks' copies"),
        };
        Some((format!("freed {} from {whose}", bytes_words(self.freed)), failed))
    }
}

/// Bytes as Finder says them, in thousands: `320 MB`, `4.1 GB`, `47 GB`.
pub fn bytes_words(bytes: u64) -> String {
    const MB: u64 = 1_000_000;
    const GB: u64 = 1_000_000_000;
    match bytes {
        0 => "0 MB".to_string(),
        // Something freed is never said as nothing.
        bytes if bytes < GB => format!("{} MB", ((bytes + MB / 2) / MB).clamp(1, 999)),
        bytes if bytes < 10 * GB - GB / 20 => format!("{:.1} GB", bytes as f64 / GB as f64),
        bytes => thousands((bytes + GB / 2) / GB) + " GB",
    }
}

/// A whole number with its thousands apart: `2,300`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut said = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            said.push(',');
        }
        said.push(digit);
    }
    said
}

/// Lightens each copy of `task` in its folder on `board` under `work` (a folder whose `.git` is a
/// file); a folder a move left as a link holds none. Git and the disk: off the UI thread.
pub fn lighten_task(work: &Path, board: &str, task: &TaskId) -> Vec<Result<Outcome, String>> {
    let folder = crate::task_folder::dir(work, board, task);
    if !folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Vec::new();
    }
    let mut copies: Vec<PathBuf> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join(".git").is_file())
        .collect();
    copies.sort();
    copies.iter().map(|copy| lighten(copy, &task.branch())).collect()
}

/// The tasks whose copies a pass looks at, by board: those in their board's last column, but for
/// `busy`'s (a space open or starting, a move's hooks, a folder following its task).
pub fn done_tasks(vault: &Vault, busy: &HashSet<TaskId>) -> Vec<(String, TaskId)> {
    let mut done = Vec::new();
    for board in vault.boards() {
        let tasks = board.tasks().filter(|task| in_last_column(board, task) && !busy.contains(&task.id));
        done.extend(tasks.map(|task| (board.name().to_string(), task.id.clone())));
    }
    done
}

/// Whether `task` is still in `board`'s last column, as a pass comes to it: one moved back since
/// the pass began is left.
pub fn is_done(vault: &Vault, board: &str, task: &TaskId) -> bool {
    vault.board(board).is_some_and(|board| board.task(task).is_some_and(|task| in_last_column(board, task)))
}

fn in_last_column(board: &Board, task: &TaskSummary) -> bool {
    board.config().done().is_some_and(|last| task.status.as_deref() == Some(last))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_looks_at_done_tasks_not_busy() {
        let vault = Vault::from_raw([
            ("boards/core/board.yml", "columns: [todo, review, shipped]\n"),
            ("boards/core/landed.md", "---\nstatus: shipped\n---\n"),
            ("boards/core/open.md", "---\nstatus: shipped\n---\n"),
            ("boards/core/review.md", "---\nstatus: review\n---\n"),
            ("boards/core/odd.md", "---\nstatus: done\n---\n"),
            ("boards/web/board.yml", "columns: [todo, done]\n"),
            ("boards/web/page.md", "---\nstatus: done\n---\n"),
            ("boards/web/none.md", "---\ntitle: no status\n---\n"),
        ]);
        let busy = HashSet::from([task("open")]);
        let done = done_tasks(&vault, &busy);
        assert_eq!(done, [("core".to_string(), task("landed")), ("web".to_string(), task("page"))]);
        assert!(is_done(&vault, "core", &task("open")), "busy, but done");
        assert!(!is_done(&vault, "core", &task("review")) && !is_done(&vault, "web", &task("landed")));
        assert!(!is_done(&vault, "gone", &task("page")), "no such board");
    }

    fn task(id: &str) -> TaskId {
        TaskId::parse(id).unwrap()
    }

    #[test]
    fn a_pass_says_what_it_freed_and_what_stayed_that_should_have_gone() {
        let mut report = Report::default();
        report.add(&task("a"), &[Ok(Outcome::Kept(Kept::NotLanded))]);
        assert_eq!(report.said(), None, "nothing went: nothing said");
        report.add(&task("b"), &[Ok(Outcome::Freed(4_120_000_000)), Ok(Outcome::Freed(10_000_000))]);
        assert_eq!(report.said(), Some(("freed 4.1 GB from a merged task's copies".into(), None)));
        report.add(&task("c"), &[Ok(Outcome::Freed(43_000_000_000)), Err("locked".into())]);
        report.add(&task("d"), &[Err("git said no".into())]);
        assert_eq!(
            report.said(),
            Some((
                "freed 47 GB from 2 merged tasks' copies".into(),
                Some("c's copy stayed: locked (and 1 more)".into())
            ))
        );
        let mut failed = Report::default();
        failed.add(&task("d"), &[Err("git said no".into())]);
        assert_eq!(failed.said(), Some(("no disk freed".into(), Some("d's copy stayed: git said no".into()))));
        let mut one = Report::default();
        one.add(&task("e"), &[Ok(Outcome::Freed(800)), Ok(Outcome::Kept(Kept::Uncommitted))]);
        assert_eq!(one.said(), Some(("freed 1 MB from a merged task's copy".into(), None)));
    }

    #[test]
    fn bytes_are_said_as_finder_says_them() {
        assert_eq!(bytes_words(0), "0 MB");
        assert_eq!(bytes_words(1), "1 MB", "something freed is never nothing");
        assert_eq!(bytes_words(320_400_000), "320 MB");
        assert_eq!(bytes_words(999_000_000), "999 MB");
        assert_eq!(bytes_words(1_000_000_000), "1.0 GB");
        assert_eq!(bytes_words(9_960_000_000), "10 GB");
        assert_eq!(bytes_words(47_400_000_000), "47 GB");
        assert_eq!(bytes_words(2_300_000_000_000), "2,300 GB");
    }
}
