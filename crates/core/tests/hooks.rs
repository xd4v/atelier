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

fn hooks(commands: &[&str]) -> Vec<String> {
    commands.iter().map(|c| c.to_string()).collect()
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
    let _ = Step { command: String::new(), place: missing[0].clone() };
}
