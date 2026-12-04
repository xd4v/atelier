//! The commit a folder's repository is at, read from its files (`git::head`), against what git
//! itself says.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use atelier_core::git::head;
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
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn repo(dir: &TempDir) -> std::path::PathBuf {
    let repo = dir.0.join("repo");
    fs::create_dir_all(repo.join("src/deep")).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("a"), "a").unwrap();
    git(&repo, &["add", "a"]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    repo
}

#[test]
fn a_folder_s_commit_is_read_from_its_repository_s_files() {
    let dir = TempDir::new();
    let repo = repo(&dir);
    let sha = git(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(head(&repo).as_deref(), Some(sha.as_str()));
    assert_eq!(head(&repo.join("src/deep")).as_deref(), Some(sha.as_str()), "from a folder within it");
    // Packed away, as git does in time.
    git(&repo, &["pack-refs", "--all"]);
    assert_eq!(head(&repo).as_deref(), Some(sha.as_str()), "a packed ref");
    // Detached.
    fs::write(repo.join("a"), "b").unwrap();
    git(&repo, &["commit", "-q", "-am", "two"]);
    git(&repo, &["checkout", "-q", &sha]);
    assert_eq!(head(&repo).as_deref(), Some(sha.as_str()), "a detached HEAD");
}

#[test]
fn a_worktree_s_commit_is_its_own() {
    let dir = TempDir::new();
    let repo = repo(&dir);
    let tree = dir.0.join("tree");
    git(&repo, &["worktree", "add", "-q", "-b", "task/x", tree.to_str().unwrap()]);
    fs::write(tree.join("b"), "b").unwrap();
    git(&tree, &["add", "b"]);
    git(&tree, &["commit", "-q", "-m", "in the worktree"]);
    assert_eq!(head(&tree).as_deref(), Some(git(&tree, &["rev-parse", "HEAD"]).as_str()));
    assert_ne!(head(&tree), head(&repo));
}

#[test]
fn a_worktree_s_branch_is_read_from_its_files() {
    let dir = TempDir::new();
    let repo = repo(&dir);
    let tree = dir.0.join("tree");
    git(&repo, &["worktree", "add", "-q", "-b", "task/x", tree.to_str().unwrap()]);
    assert_eq!(atelier_core::git::branch(&tree.join("deep/er")).as_deref(), Some("task/x"), "from a folder within it");
    git(&tree, &["checkout", "-q", "--detach"]);
    assert_eq!(atelier_core::git::branch(&tree), None, "detached");
    assert_eq!(atelier_core::git::branch(&dir.0.join("nowhere")), None);
}

#[test]
fn no_commit_is_none() {
    let dir = TempDir::new();
    let empty = dir.0.join("empty");
    fs::create_dir_all(&empty).unwrap();
    git(&empty, &["init", "-q"]);
    assert_eq!(head(&empty), None, "no commit yet");
    assert_eq!(head(&dir.0.join("nowhere")), None);
    let outside = std::env::temp_dir().join(format!("atelier-no-git-{}", std::process::id()));
    fs::create_dir_all(&outside).unwrap();
    // The temp folder is in no repository (unless yours is in one).
    if Command::new("git")
        .arg("-C")
        .arg(&outside)
        .args(["rev-parse", "HEAD"])
        .output()
        .is_ok_and(|o| !o.status.success())
    {
        assert_eq!(head(&outside), None);
    }
}
