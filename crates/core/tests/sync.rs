//! The vault's sync against a real remote: a bare repository and two clones of it, each state of
//! the status bar reproduced (`docs/plans/sync.md`).

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::process::Command;

use atelier_core::sync::{Clash, ClashKind, Outcome, Phase, run, unpushed};
use atelier_core::you::Finder;
use common::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// Git's identity for a clone, as you would set it.
fn identify(dir: &Path, name: &str, email: &str) {
    git(dir, &["config", "user.name", name]);
    git(dir, &["config", "user.email", email]);
    git(dir, &["config", "commit.gpgsign", "false"]);
}

/// A remote and two clones of it: David's, which made the vault, and Sam's.
fn team() -> (TempDir, TempDir, TempDir) {
    let (remote, david, sam) = (TempDir::new(), TempDir::new(), TempDir::new());
    git(&remote.0, &["init", "-q", "--bare"]);
    git(&david.0, &["init", "-q"]);
    identify(&david.0, "David", "david@example.com");
    fs::create_dir_all(david.0.join("boards/b")).unwrap();
    fs::write(david.0.join("boards/b/board.yml"), "columns: [todo, doing, done]\n").unwrap();
    fs::write(david.0.join("boards/b/old.md"), "---\nstatus: todo\n---\n# Old\n").unwrap();
    git(&david.0, &["add", "boards"]);
    git(&david.0, &["commit", "-q", "-m", "first"]);
    git(&david.0, &["remote", "add", "origin", remote.0.to_str().unwrap()]);
    git(&david.0, &["push", "-q", "-u", "origin", "main"]);
    let out = Command::new("git").arg("clone").arg("-q").arg(&remote.0).arg(&sam.0).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    identify(&sam.0, "Sam Doe", "sam@example.com");
    (remote, david, sam)
}

fn commit(dir: &Path, path: &str, text: &str) {
    let file = dir.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
    git(dir, &["add", path]);
    git(dir, &["commit", "-q", "-m", path]);
}

fn synced(pushed: usize, pulled: usize) -> Outcome {
    Outcome::Synced { pushed, pulled, assigned: vec![], clashed: vec![] }
}

/// Who Atelier knows you as in the clone at `dir`: its git name, your `username` set or none, ssh
/// never asked.
fn finder(dir: &Path, username: Option<&str>) -> Finder {
    let machine = atelier_core::machine::Machine::here(dir);
    let settings = username.map(|name| {
        let path = dir.join(".atelier/settings.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!(r#"{{"schema":2,"username":"{name}"}}"#)).unwrap();
        path
    });
    Finder::new(dir, machine, settings, Box::new(|_: &[String]| None), true)
}

fn sync(dir: &Path) -> Outcome {
    run(dir, &finder(dir, None), &|_| {})
}

#[test]
fn a_vault_with_no_remote_has_nothing_to_sync() {
    let alone = TempDir::new();
    git(&alone.0, &["init", "-q"]);
    assert_eq!(sync(&alone.0), Outcome::NoRemote);
}

#[test]
fn what_one_clone_pushes_the_other_pulls_and_both_end_in_sync() {
    let (_remote, david, sam) = team();
    commit(&david.0, "boards/b/old.md", "---\nstatus: doing\n---\n# Old\n");
    let phases = RefCell::new(Vec::new());
    assert_eq!(run(&david.0, &finder(&david.0, None), &|phase| phases.borrow_mut().push(phase)), synced(1, 0));
    assert_eq!(*phases.borrow(), [Phase::Pulling, Phase::Pushing(1)]);
    assert_eq!(sync(&david.0), synced(0, 0), "in sync");
    assert_eq!(sync(&sam.0), synced(0, 1));
    assert!(fs::read_to_string(sam.0.join("boards/b/old.md")).unwrap().contains("doing"));
}

#[test]
fn changes_on_both_sides_merge_and_the_merge_is_pushed() {
    let (_remote, david, sam) = team();
    commit(&david.0, "boards/b/old.md", "---\nstatus: doing\n---\n# Old\n");
    assert_eq!(sync(&david.0), synced(1, 0));
    commit(&sam.0, "boards/b/new.md", "---\nstatus: todo\n---\n# New\n");
    assert_eq!(sync(&sam.0), synced(2, 1), "its own commit and the merge");
    assert_eq!(git(&sam.0, &["log", "-1", "--format=%s"]).trim(), "sync: merged 1 change from origin");
    assert_eq!(sync(&david.0), synced(0, 2));
    assert!(david.0.join("boards/b/new.md").exists() && sam.0.join("boards/b/old.md").exists());
}

#[test]
fn a_task_the_pull_assigns_to_you_is_named() {
    let (_remote, david, sam) = team();
    commit(&david.0, "boards/b/old.md", "---\nstatus: todo\nassignee: sam\n---\n# Old\n");
    commit(&david.0, "boards/b/other.md", "---\nstatus: todo\nassignee: david\n---\n# Other\n");
    sync(&david.0);
    assert_eq!(sync(&sam.0), Outcome::Synced { pushed: 0, pulled: 2, assigned: vec!["old".into()], clashed: vec![] });
}

#[test]
fn a_task_the_pull_assigns_to_who_atelier_knows_you_as_is_named() {
    let (_remote, david, sam) = team();
    commit(&david.0, "boards/b/old.md", "---\nstatus: todo\nassignee: sam-gh\n---\n# Old\n");
    commit(&david.0, "boards/b/other.md", "---\nstatus: todo\nassignee: xd4v\n---\n# Other\n");
    sync(&david.0);
    let outcome = run(&sam.0, &finder(&sam.0, Some("sam-gh")), &|_| {});
    assert_eq!(outcome, Outcome::Synced { pushed: 0, pulled: 2, assigned: vec!["old".into()], clashed: vec![] });
}

#[test]
fn a_remote_out_of_reach_is_offline_with_what_waits() {
    let (_remote, david, _sam) = team();
    // Nobody answers on the discard port.
    git(&david.0, &["remote", "set-url", "origin", "http://127.0.0.1:9/vault.git"]);
    commit(&david.0, "boards/b/a.md", "---\nstatus: todo\n---\n");
    commit(&david.0, "boards/b/b.md", "---\nstatus: todo\n---\n");
    assert_eq!(sync(&david.0), Outcome::Offline { waiting: 2 });
    assert_eq!(unpushed(&david.0), 2, "what removing the vault would leave behind");
    let alone = TempDir::new();
    git(&alone.0, &["init", "-q"]);
    assert_eq!(unpushed(&alone.0), 0, "no remote: nothing is pushed, nothing waits to be");
}

#[test]
fn the_same_line_changed_on_both_sides_keeps_yours_takes_the_rest_and_both_end_in_sync() {
    let (_remote, david, sam) = team();
    commit(&david.0, "boards/b/old.md", "---\nstatus: doing\n---\n# Old\n");
    commit(&david.0, "boards/b/other.md", "---\nstatus: todo\n---\n# Other\n");
    sync(&david.0);
    commit(&sam.0, "boards/b/old.md", "---\nstatus: done\n---\n# Old\n");
    let clash = Clash { file: "boards/b/old.md".into(), who: "David".into(), kind: ClashKind::BothChanged };
    assert_eq!(sync(&sam.0), Outcome::Synced { pushed: 2, pulled: 2, assigned: vec![], clashed: vec![clash] });
    assert_eq!(fs::read_to_string(sam.0.join("boards/b/old.md")).unwrap(), "---\nstatus: done\n---\n# Old\n");
    assert!(sam.0.join("boards/b/other.md").exists(), "the rest taken");
    assert!(!sam.0.join(".git/MERGE_HEAD").exists(), "no merge left in progress");
    assert_eq!(git(&sam.0, &["status", "--porcelain"]), "", "nothing half done");
    assert_eq!(sync(&david.0), synced(0, 2));
    assert_eq!(fs::read_to_string(david.0.join("boards/b/old.md")).unwrap(), "---\nstatus: done\n---\n# Old\n");
    let history = git(&sam.0, &["log", "--full-history", "-p", "--format=", "--", "boards/b/old.md"]);
    assert!(history.contains("+status: doing"), "theirs stays in history");
}

#[test]
fn a_task_deleted_on_one_side_and_changed_on_the_other_is_kept() {
    let (_remote, david, sam) = team();
    git(&david.0, &["rm", "-q", "boards/b/old.md"]);
    git(&david.0, &["commit", "-q", "-m", "delete old"]);
    sync(&david.0);
    commit(&sam.0, "boards/b/old.md", "---\nstatus: done\n---\n# Old\n");
    let clash = Clash { file: "boards/b/old.md".into(), who: "David".into(), kind: ClashKind::TheyDeleted };
    assert_eq!(sync(&sam.0), Outcome::Synced { pushed: 2, pulled: 1, assigned: vec![], clashed: vec![clash] });
    assert!(sam.0.join("boards/b/old.md").exists(), "kept, with your change");
    sync(&david.0);
    assert!(david.0.join("boards/b/old.md").exists(), "back for the one who deleted it");
    // And the other way: you deleted it, they changed it.
    git(&sam.0, &["rm", "-q", "boards/b/old.md"]);
    git(&sam.0, &["commit", "-q", "-m", "delete old again"]);
    commit(&david.0, "boards/b/old.md", "---\nstatus: doing\n---\n# Old\n");
    sync(&david.0);
    let clash = Clash { file: "boards/b/old.md".into(), who: "David".into(), kind: ClashKind::YouDeleted };
    assert_eq!(sync(&sam.0), Outcome::Synced { pushed: 2, pulled: 1, assigned: vec![], clashed: vec![clash] });
    assert_eq!(fs::read_to_string(sam.0.join("boards/b/old.md")).unwrap(), "---\nstatus: doing\n---\n# Old\n");
}

#[test]
fn a_refused_push_is_said_in_git_s_words() {
    let (_remote, david, _sam) = team();
    let hook = david.0.join(".git/hooks/pre-push");
    fs::write(&hook, "#!/bin/sh\necho no pushing today >&2\nexit 1\n").unwrap();
    Command::new("chmod").arg("755").arg(&hook).status().unwrap();
    commit(&david.0, "boards/b/a.md", "---\nstatus: todo\n---\n");
    match sync(&david.0) {
        Outcome::Failed { why } => assert!(why.contains("no pushing today"), "{why}"),
        other => panic!("{other:?}"),
    }
}
