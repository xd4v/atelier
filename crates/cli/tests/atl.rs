//! `atl` end to end: the real binary against a vault in a temp folder.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A vault folder under the system temp dir, removed when dropped.
struct Vault(PathBuf);

impl Vault {
    fn new() -> Vault {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        Vault(std::env::temp_dir().join(format!("atl-test-{}-{n}", std::process::id())))
    }

    /// Runs `atl` with this vault: (exit code, stdout, stderr).
    fn atl(&self, args: &[&str]) -> (i32, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_atl")).args(args).env("ATELIER_VAULT", &self.0).output().unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (out.status.code().unwrap(), text(out.stdout), text(out.stderr))
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, out, err) = self.atl(args);
        assert_eq!(code, 0, "atl {args:?}: {err}");
        out
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_board_and_a_task_from_start_to_finish() {
    let vault = Vault::new();
    assert_eq!(
        vault.ok(&["board", "new", "core", "--columns", "todo,doing,done"]),
        "created board core: todo · doing · done\n"
    );
    let created =
        vault.ok(&["task", "new", "Undo", "for", "task", "moves", "--board", "core", "--spec", "Moves can be undone."]);
    assert!(created.starts_with("created undo-task-moves in core (todo): "), "{created}");

    assert_eq!(vault.ok(&["task", "move", "undo-task-moves", "doing"]), "moved undo-task-moves (core, doing)\n");
    vault.ok(&[
        "task",
        "edit",
        "core/undo-task-moves",
        "--set",
        "assignee=david",
        "--set",
        "tags=[ux, undo]",
        "--decision",
        "per session",
    ]);
    assert_eq!(
        vault.ok(&["task", "list"]),
        "core\n  todo 0\n  doing 1\n    undo-task-moves  Undo for task moves  david\n  done 0\n"
    );

    let shown = vault.ok(&["task", "show", "undo-task-moves"]);
    assert!(shown.starts_with("---\nstatus: doing\ncreated: "), "{shown}");
    assert!(
        shown.contains(
            "assignee: david\ntags: [ux, undo]\n---\n\n# Undo for task moves\n\n## Spec\nMoves can be undone.\n"
        ),
        "{shown}"
    );
    assert!(shown.contains(": per session\n"), "{shown}");

    let json = vault.ok(&["--json", "task", "show", "undo-task-moves"]);
    assert!(json.starts_with(r#"{"id":"undo-task-moves","board":"core","path":""#), "{json}");
    assert_eq!(vault.ok(&["board", "list", "--json"]).lines().count(), 1);
}

#[test]
fn failures_say_why_with_the_right_exit_code() {
    let vault = Vault::new();
    let (code, _, err) = vault.atl(&["task", "list"]);
    assert_eq!(code, 1);
    assert!(err.contains("no vault at") && err.contains("atl board new"), "{err}");

    vault.ok(&["board", "new", "core"]);
    let (code, _, err) = vault.atl(&["task", "move", "missing", "done"]);
    assert_eq!((code, err.contains("`missing`")), (1, true), "{err}");
    let (code, _, err) = vault.atl(&["task", "new", "No board"]);
    assert_eq!((code, err.contains("--board")), (2, true), "{err}");
    let (code, _, err) = vault.atl(&["task", "new", "T", "--board", "core", "--status", "blocked"]);
    assert_eq!((code, err.contains("todo, in-progress, review, done")), (1, true), "{err}");
}

#[test]
fn problems_go_to_stderr_and_stdout_stays_clean() {
    let vault = Vault::new();
    vault.ok(&["board", "new", "core"]);
    fs::write(vault.0.join("boards/core/broken.md"), "not a task\n").unwrap();
    let (code, out, err) = vault.atl(&["--json", "board", "list"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("[{\"name\":\"core\""), "{out}");
    assert!(err.contains("boards/core/broken.md: line 1"), "{err}");
}

#[test]
fn the_vault_flag_wins_over_the_environment() {
    let (env_vault, flag_vault) = (Vault::new(), Vault::new());
    let flag = flag_vault.0.to_string_lossy().into_owned();
    env_vault.ok(&["--vault", &flag, "board", "new", "flagged"]);
    assert!(flag_vault.0.join("boards/flagged/board.yml").exists());
    assert!(!env_vault.0.exists());
}

#[test]
fn help_needs_no_vault() {
    let (code, out, _) = Vault::new().atl(&["help"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("atl: boards and tasks"));
}

/// Runs `atl status <args>` as an agent's hook would, with only `env` of Atelier's variables set:
/// (exit code, stdout, stderr, how long it took).
fn status(env: &[(&str, &str)], args: &[&str]) -> (i32, String, String, std::time::Duration) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_atl"));
    command.arg("status").args(args);
    for name in ["TASK_ID", "ATELIER_PANE", "ATELIER_SOCKET"] {
        command.env_remove(name);
    }
    command.envs(env.iter().copied());
    let start = std::time::Instant::now();
    let out = command.output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (out.status.code().unwrap(), text(out.stdout), text(out.stderr), start.elapsed())
}

/// A short folder for a socket (its path must fit in 104 bytes).
fn socket_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/atl-cli-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn status_is_silent_and_succeeds_without_a_task_or_an_app() {
    // Outside Atelier: the hooks are global, so this runs in every agent session on the Mac.
    // The first process a test starts pays a one-off cost of its own (about 200 ms here), not
    // atl's: measured from the second, which is what every hook after the first sees.
    status(&[], &["working"]);
    let (code, out, err, took) = status(&[], &["working"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
    assert!(took < std::time::Duration::from_millis(200), "{took:?}");
    let dir = socket_dir("none");
    let socket = dir.join("atelier.sock");
    let env = [("TASK_ID", "fix-auth"), ("ATELIER_PANE", "2"), ("ATELIER_SOCKET", socket.to_str().unwrap())];
    let (code, out, err, took) = status(&env, &["done"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""), "no app");
    assert!(took < std::time::Duration::from_millis(200), "{took:?}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn status_never_fails_a_hook_but_says_what_is_wrong() {
    let env = [("TASK_ID", "fix-auth"), ("ATELIER_PANE", "2")];
    let (code, _, err, _) = status(&env, &["napping"]);
    assert_eq!(code, 0, "a hook that fails can block an agent");
    assert!(err.contains("working, waiting or done"), "{err}");
    let (code, _, err, _) = status(&env, &[]);
    assert_eq!(code, 0);
    assert!(err.contains("working, waiting or done"), "{err}");
}

#[test]
fn status_reaches_the_app_that_owns_the_pane() {
    use atelier_core::agents::Report;
    use atelier_core::protocol::{Code, Refusal, Reply, Request};
    use atelier_core::socket;
    use atelier_core::space::PaneId;
    use atelier_core::task::TaskId;

    let dir = socket_dir("app");
    let path = dir.join("atelier.sock");
    let listener = socket::listen(&path).unwrap();
    let app = std::thread::spawn(move || {
        let mut heard = Vec::new();
        for answer in [Ok(Reply::Noted), Err(Refusal::new(Code::Failed, "no pane 2 in fix-auth"))] {
            let mut stream = listener.accept().unwrap();
            heard.push(socket::read_request(&mut stream).unwrap());
            socket::answer(&mut stream, &answer).unwrap();
        }
        heard
    });
    let env = [("TASK_ID", "fix-auth"), ("ATELIER_PANE", "2"), ("ATELIER_SOCKET", path.to_str().unwrap())];
    let (code, out, err, _) = status(&env, &["waiting"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
    let (code, _, err, _) = status(&env, &["done"]);
    assert_eq!(code, 0);
    assert!(err.contains("no pane 2 in fix-auth"), "a refusal is said: {err}");
    let task = TaskId::parse("fix-auth").unwrap();
    assert_eq!(
        app.join().unwrap(),
        [
            Request::Status { task: task.clone(), pane: PaneId(2), report: Report::NeedsYou },
            Request::Status { task, pane: PaneId(2), report: Report::Done },
        ]
    );
    let _ = fs::remove_dir_all(dir);
}
