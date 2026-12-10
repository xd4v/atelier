//! Lightening task folders on real repos (`docs/plans/light-task-folders.md`): which copies have
//! landed, which stay, and what taking one away removes and keeps.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use atelier_core::lighten;
use common::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A clone with one commit on `main`, which ignores `target/`.
fn clone(root: &Path) -> PathBuf {
    let dir = root.join("src/api");
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    std::fs::write(dir.join("README"), "api\none\ntwo\nthree\nfour\nfive\nsix\nseven\n").unwrap();
    std::fs::write(dir.join(".gitignore"), "target/\n").unwrap();
    git(&dir, &["add", "README", ".gitignore"]);
    git(&dir, &["commit", "-q", "-m", "first"]);
    dir
}

/// A copy of `clone` on `task/fix-auth` under `work/core/fix-auth/api`.
fn copy(clone: &Path, work: &Path) -> PathBuf {
    let copy = work.join("core/fix-auth/api");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    git(clone, &["worktree", "add", "-q", "-b", "task/fix-auth", copy.to_str().unwrap(), "main"]);
    copy
}

/// Commits `file` holding `text` where `dir` is.
fn commit(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", file]);
}

const BRANCH: &str = "task/fix-auth";

#[test]
fn a_branch_merged_or_fast_forwarded_has_landed_and_one_not_merged_has_not() {
    let dir = TempDir::new();
    let api = clone(&dir.0);
    let copy = copy(&api, &dir.0.join("work"));
    commit(&copy, "auth.rs", "fn auth() {}\n");
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(false), "its work is only on its branch");
    git(&api, &["merge", "-q", "--ff-only", BRANCH]);
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(true), "fast-forwarded");

    commit(&copy, "more.rs", "fn more() {}\n");
    commit(&api, "other.rs", "fn other() {}\n");
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(false));
    git(&api, &["merge", "-q", "--no-edit", BRANCH]);
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(true), "merged");
}

#[test]
fn a_branch_rebased_onto_the_default_branch_has_landed() {
    let dir = TempDir::new();
    let api = clone(&dir.0);
    let copy = copy(&api, &dir.0.join("work"));
    commit(&copy, "auth.rs", "fn auth() {}\n");
    commit(&copy, "login.rs", "fn login() {}\n");
    commit(&api, "other.rs", "fn other() {}\n");
    // As GitHub's "rebase and merge": the branch's commits made again on main, new ids.
    git(&api, &["cherry-pick", "main..task/fix-auth"]);
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(true));
    commit(&copy, "late.rs", "fn late() {}\n");
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(false), "a commit made after it landed is only there");
}

#[test]
fn a_branch_squashed_onto_the_default_branch_has_landed() {
    let dir = TempDir::new();
    let api = clone(&dir.0);
    let copy = copy(&api, &dir.0.join("work"));
    commit(&copy, "auth.rs", "fn auth() {}\n");
    commit(&copy, "auth.rs", "fn auth() { check() }\n");
    std::fs::write(copy.join("README"), "api\none\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n").unwrap();
    git(&copy, &["commit", "-q", "-am", "readme"]);
    commit(&api, "other.rs", "fn other() {}\n");
    // As GitHub's "squash and merge": the branch's whole change, one commit on main.
    git(&api, &["merge", "-q", "--squash", BRANCH]);
    git(&api, &["commit", "-q", "-m", "fix auth (#12)"]);
    commit(&api, "after.rs", "fn after() {}\n");
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(true));
}

#[test]
fn a_squash_that_took_only_part_of_the_branch_has_not_landed() {
    let dir = TempDir::new();
    let api = clone(&dir.0);
    let copy = copy(&api, &dir.0.join("work"));
    commit(&copy, "auth.rs", "fn auth() {}\n");
    git(&api, &["merge", "-q", "--squash", BRANCH]);
    git(&api, &["commit", "-q", "-m", "fix auth (#12)"]);
    commit(&copy, "auth.rs", "fn auth() { check() }\n");
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(false));
}

#[test]
fn the_default_branch_is_origin_s_too_and_never_the_copy_s_own_head() {
    let dir = TempDir::new();
    let api = clone(&dir.0);
    let remote = dir.0.join("remote.git");
    git(&dir.0, &["clone", "-q", "--bare", api.to_str().unwrap(), remote.to_str().unwrap()]);
    git(&api, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&api, &["fetch", "-q", "origin"]);
    git(&api, &["remote", "set-head", "origin", "main"]);
    let copy = copy(&api, &dir.0.join("work"));
    commit(&copy, "auth.rs", "fn auth() {}\n");
    git(&copy, &["push", "-q", "origin", BRANCH]);
    // Merged on the remote, as a PR is; fetched, the clone's own main left behind.
    git(&remote, &["update-ref", "refs/heads/main", BRANCH]);
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(false), "not fetched: not known here");
    git(&api, &["fetch", "-q", "origin"]);
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(true));

    // A repo whose default branch is none Atelier knows: nothing has landed, a branch with no
    // work of its own neither.
    let other = TempDir::new();
    let trunk = clone(&other.0);
    git(&trunk, &["branch", "-q", "-m", "main", "trunk"]);
    let copy = other.0.join("work/core/fix-auth/api");
    git(&trunk, &["worktree", "add", "-q", "-b", BRANCH, copy.to_str().unwrap(), "trunk"]);
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(false));
}

/// A landed copy with build output in `target/`: `bytes` of it.
fn landed_copy(dir: &Path, bytes: usize) -> (PathBuf, PathBuf) {
    let api = clone(dir);
    let copy = copy(&api, &dir.join("work"));
    commit(&copy, "auth.rs", "fn auth() {}\n");
    git(&api, &["merge", "-q", "--ff-only", BRANCH]);
    std::fs::create_dir_all(copy.join("target/debug")).unwrap();
    std::fs::write(copy.join("target/debug/app"), vec![7u8; bytes]).unwrap();
    (api, copy)
}

#[test]
fn a_landed_copy_goes_whole_and_its_branch_stays() {
    let dir = TempDir::new();
    let (api, copy) = landed_copy(&dir.0, 3 * 1024 * 1024);
    let before = (git(&api, &["rev-parse", "--abbrev-ref", "HEAD"]), git(&api, &["status", "--porcelain"]));
    let Ok(lighten::Outcome::Freed(freed)) = lighten::lighten(&copy, BRANCH) else { panic!("it went") };
    assert!(freed >= 3 * 1024 * 1024, "its build output counted: {freed}");
    assert!(!copy.exists(), "the copy is gone");
    assert!(!copy.parent().unwrap().exists(), "its task folder, empty, too");
    assert!(!git(&api, &["worktree", "list"]).contains("fix-auth"), "git forgot it");
    assert_eq!(git(&api, &["rev-parse", "--verify", "--quiet", BRANCH]).len(), 40, "its branch stays");
    let after = (git(&api, &["rev-parse", "--abbrev-ref", "HEAD"]), git(&api, &["status", "--porcelain"]));
    assert_eq!(after, before, "the clone's own checkout is untouched");
}

#[test]
fn a_copy_with_work_not_committed_or_off_its_branch_or_not_landed_stays() {
    let dir = TempDir::new();
    let (_, copy) = landed_copy(&dir.0, 10);
    std::fs::write(copy.join("notes.txt"), "mine\n").unwrap();
    assert_eq!(lighten::lighten(&copy, BRANCH), Ok(lighten::Outcome::Kept(lighten::Kept::Uncommitted)), "untracked");
    std::fs::remove_file(copy.join("notes.txt")).unwrap();
    std::fs::write(copy.join("auth.rs"), "fn auth() { changed() }\n").unwrap();
    assert_eq!(lighten::lighten(&copy, BRANCH), Ok(lighten::Outcome::Kept(lighten::Kept::Uncommitted)), "modified");
    git(&copy, &["checkout", "-q", "--", "auth.rs"]);
    git(&copy, &["checkout", "-q", "--detach"]);
    assert_eq!(lighten::lighten(&copy, BRANCH), Ok(lighten::Outcome::Kept(lighten::Kept::OffBranch)));
    git(&copy, &["checkout", "-q", BRANCH]);
    commit(&copy, "late.rs", "fn late() {}\n");
    assert_eq!(lighten::lighten(&copy, BRANCH), Ok(lighten::Outcome::Kept(lighten::Kept::NotLanded)));
    assert!(copy.join("target/debug/app").exists(), "nothing of it touched");
}

#[test]
fn a_task_folder_made_while_its_copy_is_taken_away_waits_and_gets_it_whole() {
    use atelier_core::task::TaskId;
    use atelier_core::task_folder;
    let dir = TempDir::new();
    let (api, copy) = landed_copy(&dir.0, 10);
    let clones = dir.0.join("repos.json");
    task_folder::save_clones(&clones, &task_folder::Clones::from([("github.com/org/api".to_string(), api)])).unwrap();
    let vault = dir.0.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let machine = atelier_core::machine::Machine {
        work: dir.0.join("work"),
        clones,
        hooks_shell: vec!["/bin/sh".into(), "-c".into()],
        hook_defaults: dir.0.join("hooks.yml"),
        found_in: None,
    };
    let task = TaskId::parse("fix-auth").unwrap();
    let claim = lighten::claim(&machine.work, &task).expect("nobody else is taking it");
    assert!(lighten::claim(&machine.work, &task).is_none(), "one pass at a time takes a copy");
    // A space opens meanwhile: its folder is made once the copy has gone, never half way.
    let opening = std::thread::spawn({
        let machine = machine.clone();
        let task = task.clone();
        move || task_folder::make(&vault, &machine, "core", &task, &["github.com/org/api".to_string()]).1
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!opening.is_finished(), "it waits for the claim");
    assert!(matches!(lighten::lighten(&copy, BRANCH), Ok(lighten::Outcome::Freed(_))));
    drop(claim);
    let made = opening.join().unwrap();
    assert_eq!(made.errors, Vec::<String>::new());
    assert_eq!(made.added, std::slice::from_ref(&copy), "made again, so its setup runs again");
    assert!(copy.join("auth.rs").exists(), "on its branch, its work there");
}

#[test]
fn a_task_folder_moved_while_its_copy_is_taken_away_waits() {
    use atelier_core::task::TaskId;
    let dir = TempDir::new();
    let work = dir.0.join("work");
    let task = TaskId::parse("moving").unwrap();
    let claim = lighten::claim(&work, &task).unwrap();
    let moving = std::thread::spawn({
        let (work, task) = (work.clone(), task.clone());
        move || atelier_core::task_folder::move_task(&work, "core", "web", &task)
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!moving.is_finished(), "it waits for the claim");
    drop(claim);
    assert_eq!(moving.join().unwrap(), Ok(false), "then moves what there is: nothing here");
}

#[test]
fn a_task_s_copies_are_those_in_its_folder_on_its_board() {
    use atelier_core::task::TaskId;
    let dir = TempDir::new();
    let (_, copy) = landed_copy(&dir.0, 10);
    let work = dir.0.join("work");
    let task = TaskId::parse("fix-auth").unwrap();
    std::fs::create_dir_all(work.join("core/fix-auth/notes")).unwrap();
    // A link a move left on another board: its task's folder seen twice, never lightened there.
    std::fs::create_dir_all(work.join("web")).unwrap();
    std::os::unix::fs::symlink("../core/fix-auth", work.join("web/fix-auth")).unwrap();
    assert_eq!(lighten::lighten_task(&work, "web", &task), Vec::new());
    assert_eq!(lighten::lighten_task(&work, "ideas", &task), Vec::new(), "no folder: nothing");
    let outcomes = lighten::lighten_task(&work, "core", &task);
    assert!(matches!(outcomes[..], [Ok(lighten::Outcome::Freed(_))]), "{outcomes:?}");
    assert!(!copy.exists());
    assert!(work.join("core/fix-auth/notes").is_dir(), "a folder holding anything else stays");
}

#[test]
fn a_branch_sharing_no_history_with_the_default_branch_has_not_landed_and_says_no_error() {
    let dir = TempDir::new();
    let api = clone(&dir.0);
    let copy = dir.0.join("work/core/fix-auth/api");
    git(&api, &["worktree", "add", "-q", "--orphan", "-b", BRANCH, copy.to_str().unwrap()]);
    commit(&copy, "auth.rs", "fn auth() {}\n");
    assert_eq!(lighten::landed(&copy, BRANCH), Ok(false));
    assert_eq!(lighten::lighten(&copy, BRANCH), Ok(lighten::Outcome::Kept(lighten::Kept::NotLanded)));
}
