//! Since you looked, in a real worktree: a file marked viewed, then changed, committed or not.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use atelier_core::diff::Kind;
use atelier_core::looked::{self, Since};
use atelier_core::task::TaskId;
use common::TempDir;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(["-c", "init.defaultBranch=main"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// The lines added in what changed since you looked at `file`.
fn added(since: &Since) -> Vec<String> {
    let Since::Changed(Some(diff)) = since else { panic!("no diff since: {since:?}") };
    diff.hunks.iter().flat_map(|h| &h.lines).filter(|l| l.kind == Kind::Added).map(|l| l.text.clone()).collect()
}

#[test]
fn a_file_viewed_shows_only_what_changed_since_committed_or_not() {
    let dir = TempDir::new();
    let repo = dir.0.join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("a.rs"), "one\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    git(&repo, &["checkout", "-q", "-b", "task/t"]);
    // The agent's first round, not committed: you look at it.
    fs::write(repo.join("a.rs"), "one\ntwo\n").unwrap();
    fs::write(repo.join("new.rs"), "fresh\n").unwrap();
    let a = looked::mark(&repo, "a.rs").unwrap();
    let new = looked::mark(&repo, "new.rs").unwrap();
    // Looking changes nothing: no stash kept, the files as they were.
    let stashes = Command::new("git").arg("-C").arg(&repo).args(["stash", "list"]).output().unwrap();
    assert!(stashes.stdout.is_empty());
    assert_eq!(fs::read_to_string(repo.join("a.rs")).unwrap(), "one\ntwo\n");
    let unchanged = looked::since(&repo, &[("a.rs", Some(&a)), ("new.rs", Some(&new)), ("b.rs", None)]);
    assert_eq!(unchanged, [Since::Unchanged, Since::Unchanged, Since::Never]);
    // Its second round: committed, then more not committed.
    git(&repo, &["commit", "-q", "-am", "two"]);
    fs::write(repo.join("a.rs"), "one\ntwo\nthree\n").unwrap();
    fs::write(repo.join("new.rs"), "fresh\nagain\n").unwrap();
    let changed = looked::since(&repo, &[("a.rs", Some(&a)), ("new.rs", Some(&new))]);
    assert_eq!(added(&changed[0]), ["three"], "only what came after you looked");
    assert_eq!(changed[1], Since::Changed(None), "git did not have it then: all of it again");
    // Deleted since: changed; looked at gone and still gone: as you looked.
    let removed = looked::mark(&repo, "removed.rs").unwrap();
    fs::remove_file(repo.join("a.rs")).unwrap();
    let gone = looked::since(&repo, &[("a.rs", Some(&a)), ("removed.rs", Some(&removed))]);
    assert!(matches!(gone[0], Since::Changed(_)), "{:?}", gone[0]);
    assert_eq!(gone[1], Since::Unchanged);
    fs::write(repo.join("a.rs"), "one\ntwo\nthree\n").unwrap();
    // A commit git no longer has: all of it again, never an error.
    let lost = looked::Mark { at: "0".repeat(40), blob: a.blob.clone() };
    assert_eq!(looked::since(&repo, &[("a.rs", Some(&lost))]), [Since::Changed(None)]);
}

#[test]
fn marks_are_kept_per_task_in_the_vault_s_own_state() {
    let dir = TempDir::new();
    let task = TaskId::parse("pane-layout").unwrap();
    assert!(looked::load(&dir.0, &task).unwrap().is_empty(), "none yet");
    let mark = looked::Mark { at: "abc".into(), blob: "def".into() };
    looked::set(&dir.0, &task, "src/a.rs", Some(mark.clone())).unwrap();
    looked::set(&dir.0, &task, "src/b.rs", Some(mark.clone())).unwrap();
    looked::set(&dir.0, &task, "src/b.rs", None).unwrap();
    assert_eq!(looked::load(&dir.0, &task).unwrap().into_iter().collect::<Vec<_>>(), [("src/a.rs".into(), mark)]);
    assert!(dir.0.join(".atelier/looked/pane-layout.json").is_file());
    assert_eq!(fs::read_to_string(dir.0.join(".atelier/.gitignore")).unwrap(), "*\n", "never in the vault's git");
}
