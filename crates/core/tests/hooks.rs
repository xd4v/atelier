//! The hooks runner on real processes: `/bin/sh -c` stands in for your login shell.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use atelier_core::hooks::{Outcome, Place, Runner, Step, run_all, steps};
use common::TempDir;

fn runner(timeout: Duration) -> Runner {
    Runner {
        shell: "/bin/sh".into(),
        shell_args: vec!["-c".into()],
        env: vec![("TASK_ID".into(), "fix-auth".into())],
        timeout,
    }
}

fn here(dir: &TempDir) -> Vec<Place> {
    vec![Place { dir: dir.0.clone(), repo: None }]
}

fn hooks(commands: &[&str]) -> Vec<atelier_core::board::Hook> {
    commands.iter().map(|c| atelier_core::board::Hook { name: None, cmd: c.to_string() }).collect()
}

#[test]
fn hooks_run_in_order_with_the_task_s_environment_and_their_tail_kept() {
    let dir = TempDir::new();
    let mut told = Vec::new();
    let ran = run_all(
        steps(&hooks(&["echo one", "echo \"task $TASK_ID\""]), &here(&dir)),
        &runner(Duration::from_secs(10)),
        |ran| told.push(ran.step.command.clone()),
    );
    assert_eq!(ran.iter().map(|r| r.outcome.clone()).collect::<Vec<_>>(), [Outcome::Ok, Outcome::Ok]);
    assert_eq!((ran[0].tail.as_str(), ran[1].tail.as_str()), ("one", "task fix-auth"));
    assert_eq!(told, ["echo one", "echo \"task $TASK_ID\""], "told as each ends");
}

#[test]
fn the_first_failure_stops_the_rest() {
    let dir = TempDir::new();
    let ran = run_all(
        steps(&hooks(&["echo a", "echo broke >&2; exit 3", "touch never"]), &here(&dir)),
        &runner(Duration::from_secs(10)),
        |_| {},
    );
    let outcomes: Vec<Outcome> = ran.iter().map(|r| r.outcome.clone()).collect();
    assert_eq!(outcomes, [Outcome::Ok, Outcome::Failed(Some(3)), Outcome::NotRun]);
    assert_eq!(ran[1].tail, "broke", "its error output too");
    assert!(!dir.0.join("never").exists());
}

#[test]
fn a_hook_that_hangs_is_stopped_with_all_it_started() {
    let dir = TempDir::new();
    let pid = dir.0.join("pid");
    let hang = format!("sleep 30 & echo $! > '{}'; wait", pid.display());
    let started = Instant::now();
    let ran = run_all(steps(&hooks(&[&hang, "touch after"]), &here(&dir)), &runner(Duration::from_millis(500)), |_| {});
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    assert_eq!((ran[0].outcome.clone(), ran[1].outcome.clone()), (Outcome::TimedOut, Outcome::NotRun));
    let sleeper: i32 = fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
    // SAFETY: a signal 0 only asks whether the process is there.
    let alive = (0..50).all(|_| {
        std::thread::sleep(Duration::from_millis(20));
        unsafe { libc_kill(sleeper, 0) == 0 }
    });
    assert!(!alive, "the job it started went with it");
}

unsafe extern "C" {
    #[link_name = "kill"]
    fn libc_kill(pid: i32, signal: i32) -> i32;
}

#[test]
fn several_repos_each_run_every_hook_in_their_own_worktree() {
    let dir = TempDir::new();
    let (api, web) = (dir.0.join("api"), dir.0.join("web"));
    fs::create_dir_all(&api).unwrap();
    fs::create_dir_all(&web).unwrap();
    let places = vec![
        Place { dir: api.clone(), repo: Some("api".into()) },
        Place { dir: web.clone(), repo: Some("web".into()) },
    ];
    let ran = run_all(steps(&hooks(&["pwd", "echo $REPO"]), &places), &runner(Duration::from_secs(10)), |_| {});
    let tails: Vec<String> = ran.iter().map(|r| r.tail.clone()).collect();
    let real = |path: &PathBuf| path.canonicalize().unwrap().display().to_string();
    assert_eq!(tails, [real(&api), real(&web), "api".into(), "web".into()]);
}

#[test]
fn a_hook_whose_place_is_gone_says_it_could_not_start() {
    let missing = vec![Place { dir: "/nowhere/at/all".into(), repo: Some("api".into()) }];
    let ran = run_all(steps(&hooks(&["true", "true"]), &missing), &runner(Duration::from_secs(10)), |_| {});
    assert!(
        matches!(&ran[0].outcome, Outcome::NotStarted(why) if why.contains("/nowhere/at/all")),
        "{:?}",
        ran[0].outcome
    );
    assert_eq!(ran[1].outcome, Outcome::NotRun);
    let _ = Step { command: String::new(), name: None, place: missing[0].clone() };
}

/// This Mac, all of it in `dir`: its task folders, its clones (none), `/bin/sh` for hooks, and its
/// default hooks.
fn machine(dir: &TempDir) -> atelier_core::machine::Machine {
    atelier_core::machine::Machine {
        work: dir.0.join("work"),
        clones: dir.0.join("repos.json"),
        hooks_shell: vec!["/bin/sh".into(), "-c".into()],
        hook_defaults: dir.0.join("hooks.yml"),
    }
}

fn run(column: &str, config: &str) -> atelier_core::hooks::Run {
    atelier_core::hooks::Run {
        board: "b".into(),
        task: atelier_core::task::TaskId::parse("fix-auth").unwrap(),
        status: column.into(),
        config: atelier_core::board::BoardConfig::from_raw(config).unwrap(),
        repos: Vec::new(),
    }
}

#[test]
fn a_column_s_hooks_run_in_the_task_s_folder_made_for_them_and_a_failure_is_said() {
    let dir = TempDir::new();
    let vault = dir.0.join("vault");
    fs::create_dir_all(&vault).unwrap();
    let config = "columns: [todo, doing, done]\nhooks:\n  on_status:\n    doing: [\"pwd > $ATELIER_VAULT/ran-in; echo $TASK_ID $BOARD >> $ATELIER_VAULT/ran-in\"]\n    done: [\"exit 4\"]\n";
    let said = atelier_core::hooks::run_for_status(&vault, &machine(&dir), &run("doing", config));
    assert_eq!(said, None, "passed: nothing to say");
    let ran = fs::read_to_string(vault.join("ran-in")).unwrap();
    let folder = dir.0.join("work/b/fix-auth").canonicalize().unwrap();
    assert_eq!(ran, format!("{}\nfix-auth b\n", folder.display()), "in its folder, made, with its environment");
    let failed = atelier_core::hooks::run_for_status(&vault, &machine(&dir), &run("done", config));
    assert_eq!(failed.as_deref(), Some("fix-auth \u{b7} done: exit 4 failed \u{b7} exit 4"));
    // This Mac's defaults, for a column the board says nothing of.
    fs::write(dir.0.join("hooks.yml"), "hooks:\n  on_status:\n    todo: [\"touch $ATELIER_VAULT/default-ran\"]\n")
        .unwrap();
    assert_eq!(atelier_core::hooks::run_for_status(&vault, &machine(&dir), &run("todo", config)), None);
    assert!(vault.join("default-ran").exists());
}
