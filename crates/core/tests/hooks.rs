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
fn a_command_of_several_lines_runs_as_one_script() {
    let dir = TempDir::new();
    let board = "hooks:\n  on_status:\n    done:\n      - |\n        n=0\n        for i in 1 2 3; do\n          n=$((n + i))\n        done\n        echo \"$n\"\n        exit 4\n      - touch never\n";
    let config = atelier_core::board::BoardConfig::from_raw(board).unwrap();
    let done = atelier_core::hooks::hooks_for(&config, None, "done");
    let ran = run_all(steps(&done, &here(&dir)), &runner(Duration::from_secs(10)), |_| {});
    assert_eq!((ran[0].outcome.clone(), ran[0].tail.as_str()), (Outcome::Failed(Some(4)), "6"), "its variables shared");
    assert_eq!(ran[1].outcome, Outcome::NotRun);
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
        found_in: None,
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
fn a_column_s_hooks_are_prepared_in_the_task_s_folder_then_run_one_by_one() {
    use atelier_core::hooks::prepare;
    let dir = TempDir::new();
    let vault = dir.0.join("vault");
    fs::create_dir_all(&vault).unwrap();
    let config = "columns: [todo, doing, done]\nhooks:\n  on_status:\n    doing: [\"pwd > $ATELIER_VAULT/ran-in; echo $TASK_ID $BOARD >> $ATELIER_VAULT/ran-in\"]\n    done:\n      - name: tests\n        cmd: touch $ATELIER_VAULT/first\n      - touch $ATELIER_VAULT/second\n      - exit 4\n";
    let doing = prepare(&vault, &machine(&dir), &run("doing", config));
    assert_eq!((doing.hooks.len(), doing.trouble.as_deref()), (1, None));
    let ran = doing.run_hook(0);
    assert!(ran.iter().all(|ran| ran.outcome == Outcome::Ok), "{ran:?}");
    let written = fs::read_to_string(vault.join("ran-in")).unwrap();
    let folder = dir.0.join("work/b/fix-auth").canonicalize().unwrap();
    assert_eq!(written, format!("{}\nfix-auth b\n", folder.display()), "in its folder, made, with its environment");
    let done = prepare(&vault, &machine(&dir), &run("done", config));
    let titles: Vec<String> = done.hooks.iter().map(|hook| hook.title()).collect();
    assert_eq!(titles, ["tests", "touch $ATELIER_VAULT/second", "exit 4"]);
    assert_eq!(done.run_hook(0).len(), 1);
    assert!(vault.join("first").exists() && !vault.join("second").exists(), "only the hook asked for runs");
    assert_eq!(done.run_hook(2)[0].outcome, Outcome::Failed(Some(4)));
    // This Mac's defaults, for a column the board says nothing of.
    fs::write(dir.0.join("hooks.yml"), "hooks:\n  on_status:\n    todo: [\"touch $ATELIER_VAULT/default-ran\"]\n")
        .unwrap();
    let todo = prepare(&vault, &machine(&dir), &run("todo", config));
    assert!(todo.run_hook(0).iter().all(|ran| ran.outcome == Outcome::Ok));
    assert!(vault.join("default-ran").exists());
    // Unreadable defaults: said, and the board's own still run.
    fs::write(dir.0.join("hooks.yml"), "hooks: [").unwrap();
    let said = prepare(&vault, &machine(&dir), &run("doing", config));
    assert!(said.trouble.is_some_and(|why| why.contains("default hooks")) && said.hooks.len() == 1);
}

#[test]
fn a_hook_with_no_shell_to_run_in_never_passes() {
    use atelier_core::hooks::prepare;
    let dir = TempDir::new();
    let vault = dir.0.join("vault");
    fs::create_dir_all(&vault).unwrap();
    let mut machine = machine(&dir);
    machine.hooks_shell = Vec::new();
    let config = "columns: [todo, done]\nhooks:\n  on_status:\n    done: [\"true\"]\n";
    let done = prepare(&vault, &machine, &run("done", config));
    let ran = done.run_hook(0);
    assert!(
        matches!(ran.as_slice(), [only] if matches!(only.outcome, Outcome::NotStarted(_))),
        "it could not start, never ok: {ran:?}"
    );
}
