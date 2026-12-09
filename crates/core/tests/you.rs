//! Who you are, read from real git repos (`atelier_core::you`): your setting, the repo's
//! `user.name`, the SSH greeting of its remote's host (ssh itself a stand-in), and the edit that
//! assigns a task you start.

mod common;

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

use atelier_core::machine::Machine;
use atelier_core::task::{Task, TaskId};
use atelier_core::you::{self, Assigned, Finder};
use common::TempDir;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A repo whose `user.name` is `name`, reached at `remote`.
fn repo(dir: &Path, name: &str, remote: Option<&str>) {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    git(dir, &["config", "user.name", name]);
    if let Some(remote) = remote {
        git(dir, &["remote", "add", "origin", remote]);
    }
}

fn machine(dir: &TempDir) -> Machine {
    Machine {
        work: dir.0.join("work"),
        clones: dir.0.join("support/repos.json"),
        hooks_shell: vec!["/bin/sh".into(), "-c".into()],
        hook_defaults: dir.0.join("support/hooks.yml"),
        found_in: None,
    }
}

/// What ssh was asked, each time.
type Asked = Arc<Mutex<Vec<Vec<String>>>>;

/// ssh as a stand-in: what it was asked, and what it answers.
fn ssh(answer: &'static str) -> (Asked, Box<you::Ssh>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let runner = {
        let asked = asked.clone();
        move |args: &[String]| {
            asked.lock().unwrap().push(args.to_vec());
            Some(answer.to_string())
        }
    };
    (asked, Box::new(runner))
}

const GITHUB: &str = "Hi xd4v! You've successfully authenticated, but GitHub does not provide shell access.\n";

#[test]
fn a_git_name_that_is_a_username_is_you_and_ssh_is_not_asked() {
    let dir = TempDir::new();
    repo(&dir.0.join("vault"), "xd4v", Some("git@github.com-xd4v:xd4v/vault.git"));
    let (asked, runner) = ssh(GITHUB);
    let finder = Finder::new(&dir.0.join("vault"), machine(&dir), None, runner, false);
    assert_eq!(finder.in_dir(&dir.0.join("vault")).as_deref(), Some("xd4v"));
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn a_git_name_that_is_not_one_asks_the_remote_s_own_host_alias_once() {
    let dir = TempDir::new();
    let vault = dir.0.join("vault");
    repo(&vault, "David Baussart", Some("git@github.com-xd4v:xd4v/vault.git"));
    let (asked, runner) = ssh(GITHUB);
    let finder = Finder::new(&vault, machine(&dir), None, runner, false);
    assert_eq!(finder.in_dir(&vault).as_deref(), Some("xd4v"));
    assert_eq!(finder.in_dir(&vault).as_deref(), Some("xd4v"));
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "once per host per launch");
    assert_eq!(asked[0].last().map(String::as_str), Some("git@github.com-xd4v"), "its alias, as git reaches it");
    assert!(asked[0].iter().any(|arg| arg == "BatchMode=yes"), "never prompting: {:?}", asked[0]);
}

#[test]
fn what_a_host_said_is_kept_for_a_command_and_asked_again_once_a_launch() {
    let dir = TempDir::new();
    let vault = dir.0.join("vault");
    repo(&vault, "David Baussart", Some("git@github.com-xd4v:xd4v/vault.git"));
    let finder = |answer: &'static str, trust_kept: bool| {
        let (asked, runner) = ssh(answer);
        (asked, Finder::new(&vault, machine(&dir), None, runner, trust_kept))
    };
    let denied = "git@github.com: Permission denied (publickey).";
    let (_, app) = finder(GITHUB, false);
    assert_eq!(app.in_dir(&vault).as_deref(), Some("xd4v"));
    let (asked, atl) = finder(denied, true);
    assert_eq!(atl.in_dir(&vault).as_deref(), Some("xd4v"), "kept in .atelier/");
    assert!(asked.lock().unwrap().is_empty(), "a command asks no host that was");
    let (asked, app) = finder("Hi david-w! You've successfully authenticated, but", false);
    assert_eq!(app.in_dir(&vault).as_deref(), Some("david-w"), "the app asks again");
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(finder(denied, true).1.in_dir(&vault).as_deref(), Some("david-w"), "and keeps what it heard");
    let (asked, app) = finder(denied, false);
    assert_eq!(app.in_dir(&vault).as_deref(), Some("david-w"), "greeted by nobody now: what was kept");
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn your_setting_wins_and_nothing_known_is_nobody() {
    let dir = TempDir::new();
    let vault = dir.0.join("vault");
    repo(&vault, "xd4v", Some("https://github.com/xd4v/vault.git"));
    let settings = dir.file("support/settings.json", r#"{"schema":2,"username":"david-w"}"#);
    let (_, runner) = ssh(GITHUB);
    let finder = Finder::new(&vault, machine(&dir), Some(settings), runner, false);
    assert_eq!(finder.in_dir(&vault).as_deref(), Some("david-w"));
    git(&vault, &["config", "user.name", "David Baussart"]);
    let (asked, runner) = ssh(GITHUB);
    let finder = Finder::new(&vault, machine(&dir), None, runner, false);
    assert_eq!(finder.in_dir(&vault), None, "an HTTPS remote is not asked over SSH");
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn a_task_is_read_in_its_repo_s_clone_else_in_the_vault() {
    let dir = TempDir::new();
    let vault = dir.0.join("vault");
    repo(&vault, "David Baussart", None);
    repo(&dir.0.join("api"), "xd4v", None);
    let machine = machine(&dir);
    let clones = [("github.com/org/api".to_string(), dir.0.join("api"))].into_iter().collect();
    atelier_core::task_folder::save_clones(&machine.clones, &clones).unwrap();
    let (_, runner) = ssh("");
    let finder = Finder::new(&vault, machine, None, runner, false);
    let id = TaskId::parse("fix-auth").unwrap();
    let task = Task::from_raw("---\nstatus: ongoing\nrepos: [github.com/org/api]\n---\n");
    assert_eq!(finder.of("b", &id, &task).as_deref(), Some("xd4v"));
    let task = Task::from_raw("---\nstatus: ongoing\n---\n");
    assert_eq!(finder.of("b", &id, &task), None, "the vault's name is no username");
}

#[test]
fn a_task_with_its_own_copy_is_read_there_before_its_clone() {
    let dir = TempDir::new();
    let vault = dir.0.join("vault");
    repo(&vault, "David Baussart", None);
    repo(&dir.0.join("api"), "xd4v", None);
    let machine = machine(&dir);
    let clones = [("github.com/org/api".to_string(), dir.0.join("api"))].into_iter().collect();
    atelier_core::task_folder::save_clones(&machine.clones, &clones).unwrap();
    let id = TaskId::parse("fix-auth").unwrap();
    let task = Task::from_raw("---\nstatus: ongoing\nrepos: [github.com/org/api]\n---\n");
    let plan = atelier_core::task_folder::plan(&machine.work, "b", &id, &task.repos(), &clones);
    let copy = plan.worktrees[0].path.clone();
    let (_, runner) = ssh("");
    let finder = Finder::new(&vault, machine, None, runner, false);
    assert_eq!(finder.repo_of("b", &id, &task), dir.0.join("api"), "no copy yet: its clone");
    repo(&copy, "xd4v-work", None);
    assert_eq!(finder.repo_of("b", &id, &task), copy);
    assert_eq!(finder.of("b", &id, &task).as_deref(), Some("xd4v-work"), "its copy's own name");
}

#[test]
fn a_write_that_starts_a_task_assigns_it_byte_for_byte_and_asks_who_you_are_only_then() {
    let dir = TempDir::new();
    let raw = "---\nstatus: todo\ntags: [a]   # kept\n---\n\n# Fix auth\n\nBody.\n";
    let path = dir.file("boards/b/fix-auth.md", raw);
    let asked = std::cell::Cell::new(0);
    let you = |_: &Task| {
        asked.set(asked.get() + 1);
        Some("xd4v".to_string())
    };
    let (_, assigned) = you::edit_file(&path, |task| task.set_status("review"), &you).unwrap();
    assert_eq!((assigned, asked.get()), (Assigned::Kept, 0));
    let (task, assigned) = you::edit_file(&path, |task| task.set_status("ongoing"), &you).unwrap();
    assert_eq!(assigned, Assigned::You("xd4v".into()));
    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(written, "---\nstatus: ongoing\ntags: [a]   # kept\nassignee: xd4v\n---\n\n# Fix auth\n\nBody.\n");
    assert_eq!(task.to_raw(), written);
    assert_eq!(asked.get(), 1);
    let nobody = |_: &Task| None;
    std::fs::write(&path, raw).unwrap();
    let (_, assigned) = you::edit_file(&path, |task| task.set_status("in-progress"), &nobody).unwrap();
    assert_eq!(assigned, Assigned::Unknown);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw.replace("todo", "in-progress"), "moved all the same");
}
