//! A task's changes read from a real repo and worktree: committed on its branch and not yet.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use atelier_core::changes::{FileChange, read};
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
fn a_worktree_s_commits_and_files_since_its_branch_left_main() {
    let dir = TempDir::new();
    let repo = dir.0.join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("a.rs"), "one\ntwo\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "base"]);
    let worktree = dir.0.join("work/x");
    git(&repo, &["worktree", "add", "-q", "-b", "task/x", worktree.to_str().unwrap()]);
    fs::write(worktree.join("a.rs"), "one\n2\nthree\n").unwrap();
    git(&worktree, &["commit", "-q", "-am", "edit"]);
    fs::write(worktree.join("b.rs"), "new\n").unwrap();
    git(&worktree, &["add", "b.rs"]);
    git(&worktree, &["commit", "-q", "-m", "add"]);
    // main moves on meanwhile: its commits are not the task's.
    fs::write(repo.join("c.rs"), "main's\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "main"]);

    let changes = read(&worktree).unwrap();
    assert_eq!((changes.branch.as_str(), changes.commits, changes.uncommitted), ("task/x", 2, false));
    let said = |dir: &Path, args: &[&str]| atelier_core::git::run(dir, args).unwrap();
    assert_eq!(changes.fork, said(&repo, &["rev-parse", "main~1"]), "where it left main");
    assert_eq!(changes.tip, said(&worktree, &["rev-parse", "HEAD"]), "its last commit");
    assert_eq!((changes.behind, changes.base.as_str()), (1, "main"), "main's commit since: one behind");
    let file =
        |path: &str, added, removed| FileChange { path: path.into(), added: Some(added), removed: Some(removed) };
    assert_eq!(changes.files, [file("a.rs", 2, 1), file("b.rs", 1, 0)]);

    // Work not committed yet counts, and is said.
    fs::write(worktree.join("b.rs"), "new\nmore\n").unwrap();
    let changes = read(&worktree).unwrap();
    assert!(changes.uncommitted);
    assert_eq!(changes.files[1], file("b.rs", 2, 0));
    assert!(read(&dir.0).is_err(), "not a repo: said");
}

#[test]
fn a_new_file_never_added_counts_as_wholly_added() {
    let dir = TempDir::new();
    let repo = dir.0.join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "base"]);
    let worktree = dir.0.join("work/x");
    git(&repo, &["worktree", "add", "-q", "-b", "task/x", worktree.to_str().unwrap()]);
    // An agent wrote these and never ran git add.
    fs::create_dir_all(worktree.join("src")).unwrap();
    fs::write(worktree.join("src/new.rs"), "one\ntwo\nthree").unwrap();
    fs::write(worktree.join("logo.png"), [0x89, b'P', b'N', b'G', 0, 1, 2]).unwrap();
    fs::create_dir_all(worktree.join("target")).unwrap();
    fs::write(worktree.join("target/build.o"), "ignored\n").unwrap();

    let changes = read(&worktree).unwrap();
    assert!(changes.uncommitted);
    assert_eq!(
        changes.files,
        [
            FileChange { path: "logo.png".into(), added: None, removed: None },
            FileChange { path: "src/new.rs".into(), added: Some(3), removed: Some(0) },
        ],
        "each wholly added, a binary one as binary, an ignored one not at all"
    );
    assert_eq!(changes.totals(), (3, 0));
}
