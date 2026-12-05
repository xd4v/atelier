//! Lifecycle hooks (decisions.md §11, `docs/plans/lifecycle-hooks.md`): the commands a board runs
//! when a task lands in a column, once per repo of the task, hook by hook, stopping at the first
//! failure. Each runs to its end or its timeout; only the tail of its output is kept.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::board::{BoardConfig, Hook};
use crate::machine::Machine;
use crate::task::TaskId;
use crate::task_folder;

/// The longest a hook runs before it is stopped, and fails: a hook is a command that finishes.
pub const TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// What is kept of a hook's output: its last lines, within so many bytes.
pub const TAIL_LINES: usize = 40;
pub const TAIL_BYTES: usize = 16 * 1024;

/// Where a hook runs: a repo's worktree (`REPO` its name), or the task's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub dir: PathBuf,
    pub repo: Option<String>,
}

/// One hook, in one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub command: String,
    /// What `board.yml` names it (`merge into main`), when it does.
    pub name: Option<String>,
    pub place: Place,
}

/// How a hook went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    /// Its exit code; `None` when a signal ended it.
    Failed(Option<i32>),
    TimedOut,
    /// It could not start, and why.
    NotStarted(String),
    /// An earlier one failed.
    NotRun,
}

/// A hook run: how it went, how long it took, the tail of its output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    pub step: Step,
    pub outcome: Outcome,
    pub duration: Duration,
    pub tail: String,
}

/// How hooks run: a shell and what it is given before the command (`-l -c`), the task's
/// environment, and the timeout.
#[derive(Clone, Debug)]
pub struct Runner {
    pub shell: PathBuf,
    pub shell_args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
}

/// The hooks a column runs: its board's, when the board says (`[]` is saying none), else the
/// app's defaults'.
pub fn hooks_for(board: &BoardConfig, defaults: Option<&BoardConfig>, status: &str) -> Vec<Hook> {
    let said = |config: &BoardConfig| {
        config.on_status.iter().find(|(column, _)| column == status).map(|(_, hooks)| hooks.clone())
    };
    said(board).or_else(|| defaults.and_then(said)).unwrap_or_default()
}

/// Where a task's hooks run: each repo's worktree, by the task folder's plan; the task's folder
/// when it has none. A repo with no clone on this Mac has no worktree, so no place.
pub fn places(plan: &crate::task_folder::Plan) -> Vec<Place> {
    let worktrees = plan.worktrees.iter().map(|worktree| Place {
        dir: worktree.path.clone(),
        repo: worktree.path.file_name().map(|name| name.to_string_lossy().into_owned()),
    });
    let places: Vec<Place> = worktrees.collect();
    if places.is_empty() { vec![Place { dir: plan.dir.clone(), repo: None }] } else { places }
}

/// The steps for `hooks` in `places`: hook by hook, each in every place, so every repo's tests
/// run before any repo's push.
pub fn steps(hooks: &[Hook], places: &[Place]) -> Vec<Step> {
    hooks
        .iter()
        .flat_map(|hook| {
            places.iter().map(|place| Step { command: hook.cmd.clone(), name: hook.name.clone(), place: place.clone() })
        })
        .collect()
}

/// The last `TAIL_LINES` lines of `output`, within `TAIL_BYTES`, as text.
pub fn tail(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let lines: Vec<&str> = text.trim_end_matches('\n').lines().collect();
    let mut kept = lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n");
    if kept.len() > TAIL_BYTES {
        let cut = (kept.len() - TAIL_BYTES..kept.len()).find(|at| kept.is_char_boundary(*at)).unwrap_or(kept.len());
        kept.drain(..cut);
    }
    kept
}

/// Runs `steps` in order, `told` after each, stopping at the first that does not go ok: the rest
/// are said not run.
pub fn run_all(steps: Vec<Step>, runner: &Runner, mut told: impl FnMut(&Ran)) -> Vec<Ran> {
    let mut ran: Vec<Ran> = Vec::with_capacity(steps.len());
    for step in steps {
        if ran.iter().any(|done| done.outcome != Outcome::Ok) {
            ran.push(Ran { step, outcome: Outcome::NotRun, duration: Duration::ZERO, tail: String::new() });
            continue;
        }
        let done = run_one(step, runner);
        told(&done);
        ran.push(done);
    }
    ran
}

/// The most of a hook's output held while it runs, from which its tail is taken.
const HELD: usize = 4 * TAIL_BYTES;

/// How long a hook's output is waited for once it has exited: a job it left holding its output
/// does not hold the hooks up.
const OUTPUT_WAIT: Duration = Duration::from_secs(1);

/// Runs one hook to its end, or stops it (its whole process group) at the runner's timeout.
pub fn run_one(step: Step, runner: &Runner) -> Ran {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex, mpsc};
    let started = std::time::Instant::now();
    let done = |step, outcome, tail| Ran { step, outcome, duration: started.elapsed(), tail };
    let dir = &step.place.dir;
    if !dir.is_dir() {
        let why = format!("{} is not there", dir.display());
        return done(step, Outcome::NotStarted(why), String::new());
    }
    let mut command = Command::new(&runner.shell);
    command
        .args(&runner.shell_args)
        .arg(&step.command)
        .current_dir(dir)
        .envs(runner.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A group of its own: stopping it stops all it started.
        .process_group(0);
    if let Some(repo) = &step.place.repo {
        command.env("REPO", repo);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            let why = format!("cannot start {} in {}: {e}", runner.shell.display(), dir.display());
            return done(step, Outcome::NotStarted(why), String::new());
        }
    };
    // Its output and its errors, as they come, the last of them held.
    let held = Arc::new(Mutex::new(std::collections::VecDeque::<u8>::new()));
    let (read_all, readers_done) = mpsc::channel();
    let pipes: Vec<Box<dyn Read + Send>> = [
        child.stdout.take().map(|out| Box::new(out) as Box<dyn Read + Send>),
        child.stderr.take().map(|err| Box::new(err) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    let readers = pipes.len();
    for mut pipe in pipes {
        let (held, read_all) = (held.clone(), read_all.clone());
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(read @ 1..) = pipe.read(&mut chunk) {
                let mut held = held.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                held.extend(&chunk[..read]);
                let over = held.len().saturating_sub(HELD);
                held.drain(..over);
            }
            let _ = read_all.send(());
        });
    }
    let group = child.id();
    let (exited, exit) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = exited.send(child.wait());
    });
    let outcome = match exit.recv_timeout(runner.timeout) {
        Ok(Ok(status)) if status.success() => Outcome::Ok,
        Ok(Ok(status)) => Outcome::Failed(status.code()),
        Ok(Err(_)) => Outcome::Failed(None),
        Err(_) => {
            stop_group(group);
            let _ = exit.recv();
            Outcome::TimedOut
        }
    };
    // What it left running in its group goes with it, so its output ends.
    stop_group(group);
    let deadline = std::time::Instant::now() + OUTPUT_WAIT;
    for _ in 0..readers {
        if readers_done.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())).is_err() {
            break;
        }
    }
    let output: Vec<u8> = held.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().copied().collect();
    done(step, outcome, tail(&output))
}

/// Stops a process group at once; one already gone is nothing to stop.
fn stop_group(group: u32) {
    const SIGKILL: i32 = 9;
    unsafe extern "C" {
        fn killpg(group: i32, signal: i32) -> i32;
    }
    if let Ok(group) = i32::try_from(group) {
        // SAFETY: a signal to the process group this runner made for the hook.
        unsafe { killpg(group, SIGKILL) };
    }
}

/// The app's default hooks (`hooks.yml` in Atelier's folder, the same `hooks:` block as a
/// board's): none when there is no such file.
pub fn load_defaults(path: &std::path::Path) -> Result<Option<BoardConfig>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    BoardConfig::from_raw(&text).map(Some).map_err(|e| format!("{}: {e}", path.display()))
}

/// What the status bar says of hooks that failed (`fix-auth · in-progress: cargo build failed ·
/// exit 101 in api`); nothing when they all went ok.
pub fn said(task: &str, status: &str, ran: &[Ran]) -> Option<String> {
    let failed = ran.iter().find(|ran| !matches!(ran.outcome, Outcome::Ok | Outcome::NotRun))?;
    let hook = &failed.step.command;
    let how = match &failed.outcome {
        Outcome::Failed(Some(code)) => format!("{hook} failed \u{b7} exit {code}"),
        Outcome::Failed(None) => format!("{hook} failed"),
        Outcome::TimedOut => format!("{hook} was stopped after {} minutes", TIMEOUT.as_secs() / 60),
        Outcome::NotStarted(why) => format!("{hook} could not start: {why}"),
        Outcome::Ok | Outcome::NotRun => unreachable!("found above"),
    };
    // Where, when it ran in one of several repos.
    let place = match (&failed.outcome, &failed.step.place.repo) {
        (Outcome::Failed(_), Some(repo)) => format!(" in {repo}"),
        _ => String::new(),
    };
    Some(format!("{task} \u{b7} {status}: {how}{place}"))
}

/// A column's hooks to run for a task: what was entered, and what to know off the UI thread.
pub struct Run {
    pub board: String,
    pub task: TaskId,
    pub status: String,
    pub config: BoardConfig,
    pub repos: Vec<String>,
}

/// Runs `run`'s hooks where the task works, with its environment, in this Mac's login shell:
/// what to say of them, if anything went wrong (decisions.md §11, `docs/plans/lifecycle-hooks.md`).
pub fn run_for_status(root: &Path, machine: &Machine, run: &Run) -> Option<String> {
    let defaults = load_defaults(&machine.hook_defaults);
    let defaults_said = defaults.as_ref().err().map(|why| format!("the app's default hooks are not read: {why}"));
    let list = hooks_for(&run.config, defaults.ok().flatten().as_ref(), &run.status);
    if list.is_empty() {
        return defaults_said;
    }
    // Where the task works, made if it is not yet, as opening its space makes it: its folder, and
    // a worktree per repo this Mac has a clone of.
    let (plan, _, _) = task_folder::make(root, machine, &run.board, &run.task, &run.repos);
    let (shell, shell_args) = machine.hooks_shell.split_first()?;
    let runner = Runner {
        shell: PathBuf::from(shell),
        shell_args: shell_args.to_vec(),
        env: task_folder::env(root, &run.board, &run.task, &plan).into_iter().collect(),
        timeout: TIMEOUT,
    };
    let ran = run_all(steps(&list, &places(&plan)), &runner, |_| {});
    said(run.task.as_str(), &run.status, &ran).or(defaults_said)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The commands of `hooks`, in order.
    fn cmds(hooks: Vec<Hook>) -> Vec<String> {
        hooks.into_iter().map(|hook| hook.cmd).collect()
    }

    fn board(yaml: &str) -> BoardConfig {
        BoardConfig::from_raw(yaml).unwrap()
    }

    #[test]
    fn a_column_runs_its_board_s_hooks_else_the_app_s() {
        let defaults = board("hooks:\n  on_status:\n    in-progress: [\"git fetch\"]\n    review: [\"cargo test\"]\n");
        let own = board(
            "columns: [todo, in-progress, review, done]\nhooks:\n  on_status:\n    in-progress: [\"make\", \"make check\"]\n    review: []\n",
        );
        assert_eq!(cmds(hooks_for(&own, Some(&defaults), "in-progress")), ["make", "make check"]);
        assert!(hooks_for(&own, Some(&defaults), "review").is_empty(), "[] says none");
        assert!(hooks_for(&own, Some(&defaults), "todo").is_empty());
        let silent = board("columns: [todo, in-progress, review, done]\n");
        assert_eq!(cmds(hooks_for(&silent, Some(&defaults), "in-progress")), ["git fetch"], "the app's default");
        assert!(hooks_for(&silent, None, "in-progress").is_empty());
    }

    #[test]
    fn a_failure_is_said_with_its_task_column_hook_and_place() {
        let step = |command: &str, repo: Option<&str>| Step {
            command: command.into(),
            name: None,
            place: Place { dir: "/w/fix-auth".into(), repo: repo.map(String::from) },
        };
        let ran = |command, repo, outcome| Ran {
            step: step(command, repo),
            outcome,
            duration: Duration::from_secs(3),
            tail: String::new(),
        };
        assert_eq!(said("fix-auth", "in-progress", &[ran("make", None, Outcome::Ok)]), None, "all ok: nothing to say");
        let failed = [
            ran("make", Some("api"), Outcome::Ok),
            ran("cargo build", Some("api"), Outcome::Failed(Some(101))),
            ran("x", None, Outcome::NotRun),
        ];
        assert_eq!(
            said("fix-auth", "in-progress", &failed).as_deref(),
            Some("fix-auth \u{b7} in-progress: cargo build failed \u{b7} exit 101 in api")
        );
        let hung = [ran("npm test", None, Outcome::TimedOut)];
        assert_eq!(
            said("fix-auth", "review", &hung).as_deref(),
            Some("fix-auth \u{b7} review: npm test was stopped after 10 minutes")
        );
        let gone = [ran("make", Some("web"), Outcome::NotStarted("/w/web is not there".into()))];
        assert_eq!(
            said("fix-auth", "review", &gone).as_deref(),
            Some("fix-auth \u{b7} review: make could not start: /w/web is not there")
        );
        let killed = [ran("make", None, Outcome::Failed(None))];
        assert_eq!(said("t", "s", &killed).as_deref(), Some("t \u{b7} s: make failed"));
    }

    #[test]
    fn the_app_s_defaults_are_read_from_their_own_file() {
        let dir = std::env::temp_dir().join(format!("atelier-hooks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_defaults(&dir.join("none.yml")), Ok(None));
        std::fs::write(dir.join("hooks.yml"), "hooks:\n  on_status:\n    review: [\"cargo test\"]\n").unwrap();
        let defaults = load_defaults(&dir.join("hooks.yml")).unwrap().expect("read");
        assert_eq!(cmds(hooks_for(&defaults, None, "review")), ["cargo test"]);
        std::fs::write(dir.join("bad.yml"), "hooks: [nope\n").unwrap();
        assert!(load_defaults(&dir.join("bad.yml")).is_err_and(|why| why.contains("bad.yml")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hooks_run_in_each_repo_s_worktree_else_in_the_task_s_folder() {
        use crate::task::TaskId;
        use crate::task_folder::{Clones, plan};
        let task = TaskId::parse("fix-auth").unwrap();
        let mut clones = Clones::new();
        clones.insert("github.com/org/api".into(), "/src/api".into());
        let two = plan(Path::new("/w"), "b", &task, &["github.com/org/api", "github.com/org/web"], &clones);
        let where_: Vec<(PathBuf, Option<String>)> = places(&two).into_iter().map(|p| (p.dir, p.repo)).collect();
        assert_eq!(where_, [(PathBuf::from("/w/b/fix-auth/api"), Some("api".to_string()))], "web has no clone here");
        let none = plan(Path::new("/w"), "b", &task, &[], &clones);
        assert_eq!(places(&none), [Place { dir: "/w/b/fix-auth".into(), repo: None }]);
    }

    #[test]
    fn hooks_run_hook_by_hook_in_every_place() {
        let places = [
            Place { dir: "/w/api".into(), repo: Some("api".into()) },
            Place { dir: "/w/web".into(), repo: Some("web".into()) },
        ];
        let plain = |cmd: &str| Hook { name: None, cmd: cmd.into() };
        let steps = steps(&[plain("cargo test"), plain("gh pr create")], &places);
        let said: Vec<(&str, &str)> =
            steps.iter().map(|s| (s.command.as_str(), s.place.repo.as_deref().unwrap())).collect();
        assert_eq!(
            said,
            [("cargo test", "api"), ("cargo test", "web"), ("gh pr create", "api"), ("gh pr create", "web")]
        );
    }

    #[test]
    fn only_the_tail_of_a_hook_s_output_is_kept() {
        let output: String = (1..=100).map(|n| format!("line {n}\n")).collect();
        let kept = tail(output.as_bytes());
        assert_eq!(kept.lines().count(), TAIL_LINES);
        assert!(kept.starts_with("line 61\n") && kept.ends_with("line 100"), "{kept}");
        let long = format!("{}\nlast", "x".repeat(100_000));
        let kept = tail(long.as_bytes());
        assert!(kept.len() <= TAIL_BYTES && kept.ends_with("last"));
        assert_eq!(tail(b"caf\xc3"), "caf\u{fffd}", "bytes that are not text are said so");
        assert_eq!(tail(b""), "");
    }
}
