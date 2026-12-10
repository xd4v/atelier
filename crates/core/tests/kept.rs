//! What a task brought to its repo, kept as a range of real git commits: while its branch is
//! ahead, through `bring main in`, landed on main, its worktree gone, its commits let go; and found
//! again from git for tasks done before it was kept.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use atelier_core::code_state::read_task;
use atelier_core::kept::{self, Range};
use atelier_core::task::TaskId;
use common::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A clone with a first commit on main, a vault beside it, and the work folder for tasks.
struct Repo {
    _dir: TempDir,
    clone: PathBuf,
    vault: PathBuf,
    work: PathBuf,
}

fn repo() -> Repo {
    let dir = TempDir::new();
    let clone = dir.0.join("code/api");
    fs::create_dir_all(&clone).unwrap();
    git(&clone, &["init", "-q"]);
    fs::write(clone.join("a.rs"), "one\ntwo\n").unwrap();
    git(&clone, &["add", "."]);
    git(&clone, &["commit", "-q", "-m", "base"]);
    let vault = dir.0.join("vault");
    fs::create_dir_all(&vault).unwrap();
    let (clone, vault) = (clone.canonicalize().unwrap(), vault.canonicalize().unwrap());
    let work = vault.join("work");
    Repo { _dir: dir, clone, vault, work }
}

impl Repo {
    /// The task's worktree, on its branch, in its task folder.
    fn worktree(&self, task: &str) -> PathBuf {
        let tree = self.work.join("b").join(task).join("api");
        fs::create_dir_all(tree.parent().unwrap()).unwrap();
        git(&self.clone, &["worktree", "add", "-q", "-b", &format!("task/{task}"), tree.to_str().unwrap()]);
        tree
    }

    /// A commit of `file` holding `text`, in `dir`.
    fn commit(&self, dir: &Path, file: &str, text: &str) {
        fs::write(dir.join(file), text).unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-q", "-m", file]);
    }

    fn task_folder(&self, task: &str) -> PathBuf {
        self.work.join("b").join(task)
    }
}

fn id(task: &str) -> TaskId {
    TaskId::parse(task).unwrap()
}

fn paths(files: &[atelier_core::diff::FileDiff]) -> Vec<&str> {
    files.iter().map(|file| file.path.as_str()).collect()
}

#[test]
fn a_branch_keeps_its_range_through_main_brought_in_its_landing_and_its_worktree_going() {
    let repo = repo();
    let tree = repo.worktree("x");
    repo.commit(&tree, "a.rs", "one\n2\nthree\n");
    repo.commit(&tree, "b.rs", "new\n");

    // Two commits ahead: kept, counted, written.
    let code = read_task(&repo.task_folder("x"));
    let ranges = kept::record(&repo.vault, &id("x"), &code, &[]).unwrap().expect("kept");
    let fork = git(&repo.clone, &["rev-parse", "main"]);
    let tip = git(&tree, &["rev-parse", "HEAD"]);
    assert_eq!(ranges, [Range { repo: "api".into(), git: repo.clone.join(".git"), fork, tip, added: 3, removed: 1 }]);
    assert_eq!(kept::load(&repo.vault, &id("x")).unwrap(), ranges, "written");
    assert_eq!(kept::record(&repo.vault, &id("x"), &code, &ranges).unwrap(), None, "the same range: counted once");

    // Main moves on and is brought in: the fork moves, the range stays the task's own lines.
    repo.commit(&repo.clone, "c.rs", "main's\n");
    git(&tree, &["merge", "-q", "--no-edit", "main"]);
    let code = read_task(&repo.task_folder("x"));
    let ranges = kept::record(&repo.vault, &id("x"), &code, &ranges).unwrap().expect("kept anew");
    assert_eq!(ranges[0].fork, git(&repo.clone, &["rev-parse", "main"]));
    assert_eq!((ranges[0].added, ranges[0].removed), (3, 1), "main's c.rs is not the task's");

    // Landed by a fast-forward: no longer ahead, nothing kept anew, its range is its code.
    git(&repo.clone, &["merge", "-q", "--ff-only", "task/x"]);
    let code = read_task(&repo.task_folder("x"));
    assert_eq!(code[0].changes.commits, 0);
    assert_eq!(kept::record(&repo.vault, &id("x"), &code, &ranges).unwrap(), None, "frozen");
    assert_eq!(kept::words(&code, &ranges).as_deref(), Some("+3 \u{2212}1"));
    let range = &ranges[0];
    let diff = atelier_core::diff::read_range(&range.git, &range.fork, &range.tip, 20_000).unwrap();
    assert_eq!(paths(&diff), ["a.rs", "b.rs"], "the task's diff, whole");

    // Its worktree gone: the same.
    git(&repo.clone, &["worktree", "remove", tree.to_str().unwrap()]);
    let all = kept::load_all(&repo.vault).0;
    assert_eq!(all.get(&id("x")), Some(&ranges), "read back with every task's");
    assert_eq!(kept::words(&[], &ranges).as_deref(), Some("+3 \u{2212}1"));
    let diff = atelier_core::diff::read_range(&range.git, &range.fork, &range.tip, 20_000).unwrap();
    assert_eq!(paths(&diff), ["a.rs", "b.rs"]);
    assert!(!kept::gone(range), "its commits are on main");
}

#[test]
fn a_squash_merged_branch_deleted_keeps_its_counts_and_its_diff_is_said_gone() {
    let repo = repo();
    let tree = repo.worktree("y");
    repo.commit(&tree, "b.rs", "one\ntwo\n");
    let code = read_task(&repo.task_folder("y"));
    let ranges = kept::record(&repo.vault, &id("y"), &code, &[]).unwrap().unwrap();
    git(&repo.clone, &["merge", "-q", "--squash", "task/y"]);
    git(&repo.clone, &["commit", "-q", "-m", "y, squashed"]);
    git(&repo.clone, &["worktree", "remove", tree.to_str().unwrap()]);
    git(&repo.clone, &["branch", "-q", "-D", "task/y"]);
    git(&repo.clone, &["reflog", "expire", "--expire=now", "--all"]);
    git(&repo.clone, &["gc", "-q", "--prune=now"]);
    assert!(kept::gone(&ranges[0]), "git let its tip go");
    assert_eq!(kept::words(&[], &ranges).as_deref(), Some("+2"), "its counts kept");
}

#[test]
fn tasks_done_before_find_their_landing_in_the_reflog_or_a_merge_commit_or_their_branch() {
    let repo = repo();
    // Fast-forwarded into main.
    let ff = repo.worktree("ff");
    repo.commit(&ff, "ff.rs", "1\n2\n");
    let ff_tip = git(&ff, &["rev-parse", "HEAD"]);
    let before = git(&repo.clone, &["rev-parse", "main"]);
    git(&repo.clone, &["merge", "-q", "--ff-only", "task/ff"]);
    // Merged with a merge commit.
    let mc = repo.worktree("mc");
    repo.commit(&mc, "mc.rs", "1\n");
    git(&repo.clone, &["merge", "-q", "--no-ff", "--no-edit", "task/mc"]);
    let merge = git(&repo.clone, &["rev-parse", "main"]);
    // Still a branch, never landed, its worktree gone.
    let open = repo.worktree("open");
    repo.commit(&open, "open.rs", "1\n2\n3\n");
    let open_tip = git(&open, &["rev-parse", "HEAD"]);
    for tree in [&ff, &mc, &open] {
        git(&repo.clone, &["worktree", "remove", tree.to_str().unwrap()]);
    }

    let clones = [("github.com/o/api".to_string(), repo.clone.clone())].into();
    let task = |name: &str| ("b".to_string(), id(name), vec!["github.com/o/api".to_string()]);
    let tasks = [task("ff"), task("mc"), task("open"), task("never"), ("b".into(), id("no-repo"), vec![])];
    let (found, said) = kept::backfill(&repo.vault, &repo.work, &clones, &tasks);
    assert_eq!(said, Vec::<String>::new());
    let range = |task: &str| {
        let ranges = found.iter().find(|(id, _)| id.as_str() == task).map(|(_, ranges)| ranges.clone());
        ranges.map(|ranges| (ranges[0].fork.clone(), ranges[0].tip.clone(), ranges[0].added))
    };
    assert_eq!(range("ff"), Some((before, ff_tip, 2)), "main before and after, from the reflog");
    assert_eq!(range("mc"), Some((git(&repo.clone, &["rev-parse", "main^1"]), merge, 1)), "the merge's first parent");
    let fork = git(&repo.clone, &["merge-base", "main", "task/open"]);
    assert_eq!(range("open"), Some((fork, open_tip, 3)), "its branch, as it stands");
    assert_eq!((range("never"), range("no-repo")), (None, None), "nothing ties them to a range");
    assert_eq!(kept::load_all(&repo.vault).0.len(), 3, "kept");

    // The reflog expired: the merge commit still says.
    git(&repo.clone, &["reflog", "expire", "--expire=now", "--all"]);
    let (found, _) = kept::backfill(&repo.vault, &repo.work, &clones, &[task("mc"), task("ff")]);
    assert_eq!(found.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["mc"]);
}
