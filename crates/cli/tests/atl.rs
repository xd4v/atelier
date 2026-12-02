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
