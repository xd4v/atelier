//! A task's diff read from a real worktree: committed on its branch, edited since, new files.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use atelier_core::diff::{Kind, Status, read};
use common::TempDir;

fn git(dir: &Path, args: &[&str]) {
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
}

#[test]
fn a_worktree_s_diff_is_its_branch_s_work_committed_or_not_new_files_included() {
    let dir = TempDir::new();
    let repo = dir.0.join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    let lines: String = (1..=30).map(|n| format!("line {n}\n")).collect();
    fs::write(repo.join("a.rs"), &lines).unwrap();
    fs::write(repo.join("big.lock"), "x\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "base"]);
    let worktree = dir.0.join("work/x");
    git(&repo, &["worktree", "add", "-q", "-b", "task/x", worktree.to_str().unwrap()]);
    fs::write(worktree.join("a.rs"), lines.replace("line 10\n", "line ten\n")).unwrap();
    git(&worktree, &["commit", "-q", "-am", "ten"]);
    // Not committed yet, and never added.
    fs::write(worktree.join("a.rs"), lines.replace("line 10\n", "line ten\n").replace("line 25\n", "")).unwrap();
    fs::write(worktree.join("new.rs"), "fn new() {}\n").unwrap();
    fs::write(worktree.join("logo.png"), [0x89, b'P', b'N', b'G', 0, 1]).unwrap();
    let many: String = (0..50).map(|n| format!("{n}\n")).collect();
    fs::write(worktree.join("big.lock"), many).unwrap();

    let files = read(&worktree, 40).unwrap();
    let said: Vec<(&str, &Status, bool, (u64, u64))> =
        files.iter().map(|file| (file.path.as_str(), &file.status, file.large, file.counts())).collect();
    assert!(files.iter().any(|file| file.path == "logo.png" && file.binary && file.hunks.is_empty()), "binary: said");
    let said: Vec<_> = said.into_iter().filter(|(path, ..)| *path != "logo.png").collect();
    assert_eq!(
        said,
        [
            ("a.rs", &Status::Modified, false, (1, 2)),
            ("big.lock", &Status::Modified, true, (50, 1)),
            ("new.rs", &Status::Added, false, (1, 0)),
        ],
        "in path order; a file past the most lines is said, not drawn"
    );
    assert_eq!(files[0].new_lines, Some(29), "its length now, for the last fold");
    let removed: Vec<&str> = files[0]
        .hunks
        .iter()
        .flat_map(|h| &h.lines)
        .filter(|l| l.kind == Kind::Removed)
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(removed, ["line 10", "line 25"]);
    assert!(read(&dir.0, 40).is_err(), "not a repo: said");
}
