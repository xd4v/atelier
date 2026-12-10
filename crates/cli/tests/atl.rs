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
        // Never in a task: not the pane's these tests run in, nor the branch of the checkout; task
        // folders in the vault's `work/`, never this Mac's own.
        let out = Command::new(env!("CARGO_BIN_EXE_atl"))
            .args(args)
            .env("ATELIER_VAULT", &self.0)
            .env_remove("TASK_ID")
            .env_remove("ATELIER_WORK")
            .current_dir(std::env::temp_dir())
            .output()
            .unwrap();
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
fn an_agent_in_a_task_s_pane_moves_its_task_to_review_over_mcp() {
    use std::io::Write;
    use std::process::Stdio;
    let vault = Vault::new();
    vault.ok(&["board", "new", "core", "--columns", "todo,doing,review,done"]);
    vault.ok(&["task", "new", "Fix auth", "--board", "core", "--status", "doing"]);
    let mut server = Command::new(env!("CARGO_BIN_EXE_atl"))
        .args(["mcp", "--vault"])
        .arg(&vault.0)
        .env("TASK_ID", "fix-auth")
        // Never this Mac's real settings.
        .env("HOME", vault.0.join("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let messages = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"update_task","arguments":{"status":"review"}}}"#,
    ];
    let mut stdin = server.stdin.take().unwrap();
    for message in messages {
        writeln!(stdin, "{message}").unwrap();
    }
    drop(stdin);
    let out = server.wait_with_output().unwrap();
    assert!(out.status.success());
    let lines: Vec<&str> = std::str::from_utf8(&out.stdout).unwrap().lines().collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("\"serverInfo\""), "{}", lines[0]);
    assert!(lines[1].contains("\"isError\":false"), "{}", lines[1]);
    let task = fs::read_to_string(vault.0.join("boards/core/fix-auth.md")).unwrap();
    assert!(task.contains("status: review"), "{task}");
}

#[test]
fn with_agents_panes_off_in_settings_mcp_offers_no_tool_to_open_one() {
    use std::io::Write;
    use std::process::Stdio;
    let vault = Vault::new();
    vault.ok(&["board", "new", "core"]);
    let home = vault.0.join("home");
    let support = home.join("Library/Application Support/Atelier");
    fs::create_dir_all(&support).unwrap();
    let tools = |settings: &str| {
        fs::write(support.join("settings.json"), settings).unwrap();
        let mut server = Command::new(env!("CARGO_BIN_EXE_atl"))
            .args(["mcp", "--vault"])
            .arg(&vault.0)
            .env("HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = server.stdin.take().unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"tools/list"}}"#).unwrap();
        drop(stdin);
        String::from_utf8(server.wait_with_output().unwrap().stdout).unwrap()
    };
    assert!(tools(r#"{"schema":2}"#).contains(r#""name":"run""#), "on unless said off");
    let off = tools(r#"{"schema":2,"agents":{"open_panes":false}}"#);
    assert!(!off.contains(r#""name":"run""#) && !off.contains(r#""name":"open_pane""#), "{off}");
    assert!(off.contains(r#""name":"read_pane""#), "{off}");
}

#[test]
fn an_empty_atelier_vault_is_no_vault_said() {
    let home = Vault::new();
    fs::create_dir_all(&home.0).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_atl"))
        .args(["board", "list"])
        .env("ATELIER_VAULT", "")
        .env("HOME", &home.0)
        .output()
        .unwrap();
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains(&format!("no vault at {}", home.0.join("Atelier").display())), "{err}");
}

#[test]
fn a_task_made_by_atl_starts_as_the_vault_s_template() {
    let vault = Vault::new();
    vault.ok(&["board", "new", "core"]);
    fs::write(vault.0.join("template.md"), "# {title}\n\n## Context\n{spec}\n\n## Summary\n").unwrap();
    vault.ok(&["task", "new", "Undo", "--board", "core", "--spec", "Moves undo."]);
    let shown = vault.ok(&["task", "show", "undo"]);
    assert!(shown.ends_with("# Undo\n\n## Context\nMoves undo.\n\n## Summary\n"), "{shown}");
}

#[test]
fn a_task_moves_to_another_board_with_its_folder() {
    let vault = Vault::new();
    vault.ok(&["board", "new", "core", "--columns", "todo,doing,done"]);
    vault.ok(&["board", "new", "web", "--columns", "todo,review,done"]);
    vault.ok(&["task", "new", "Undo", "--board", "core", "--id", "undo", "--status", "doing"]);
    fs::create_dir_all(vault.0.join("work/core/undo")).unwrap();
    assert_eq!(
        vault.ok(&["task", "move", "undo", "--board", "web"]),
        "moved undo (web, todo)\nno hooks run for a move to another board\n",
        "web has no doing"
    );
    assert!(vault.0.join("boards/web/undo.md").is_file() && !vault.0.join("boards/core/undo.md").exists());
    assert!(vault.0.join("work/web/undo").is_dir(), "its folder went with it");
    assert_eq!(
        vault.ok(&["task", "move", "undo", "--board", "core", "--status", "done"]),
        "moved undo (core, done)\nno hooks run for a move to another board\n"
    );
    let (code, _, err) = vault.atl(&["task", "move", "undo", "--board", "core", "--status", "review"]);
    assert!(code != 0 && err.contains("todo, doing, done"), "{err}");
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

    assert_eq!(
        vault.ok(&["task", "move", "undo-task-moves", "doing"]),
        "moved undo-task-moves (core, doing)\nno hooks run for doing\n"
    );
    vault.ok(&["task", "edit", "core/undo-task-moves", "--set", "assignee=david", "--set", "tags=[ux, undo]"]);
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

    let json = vault.ok(&["--json", "task", "show", "undo-task-moves"]);
    assert!(json.starts_with(r#"{"id":"undo-task-moves","board":"core","path":""#), "{json}");
    assert_eq!(vault.ok(&["board", "list", "--json"]).lines().count(), 1);
}

#[test]
fn a_task_started_is_yours_and_with_you_unknown_it_moves_and_says_why_it_has_no_assignee() {
    let vault = Vault::new();
    vault.ok(&["board", "new", "core"]);
    vault.ok(&["task", "new", "Fix auth", "--board", "core"]);
    let home = vault.0.join("home");
    // Never this Mac's settings, nor its git name.
    let atl = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_atl"))
            .args(args)
            .env("ATELIER_VAULT", &vault.0)
            .env("HOME", &home)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "atl {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let out = atl(&["task", "move", "fix-auth", "ongoing"]);
    assert!(out.starts_with("moved fix-auth (core, ongoing)\nno assignee set: "), "{out}");
    assert!(out.contains("\"username\""), "where to say who you are: {out}");
    let file = vault.0.join("boards/core/fix-auth.md");
    assert!(!fs::read_to_string(&file).unwrap().contains("assignee"));
    let settings = home.join("Library/Application Support/Atelier/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(&settings, r#"{"schema":2,"username":"xd4v"}"#).unwrap();
    atl(&["task", "move", "fix-auth", "todo"]);
    assert_eq!(
        atl(&["task", "move", "fix-auth", "ongoing"]),
        "moved fix-auth (core, ongoing)\nno hooks run for ongoing\n"
    );
    assert!(fs::read_to_string(&file).unwrap().contains("\nassignee: xd4v\n"));
}

/// A board whose done column has two hooks, one named, and a task in doing.
const HOOKED: &str = "columns: [todo, doing, review, done]\nhooks:\n  on_status:\n    done:\n      - name: push\n        cmd: git push\n      - cargo test\n";

#[test]
fn a_move_says_what_its_column_s_hooks_do() {
    let vault = Vault::new();
    fs::create_dir_all(vault.0.join("boards/core")).unwrap();
    fs::create_dir_all(vault.0.join("boards/web")).unwrap();
    fs::write(vault.0.join("boards/core/board.yml"), HOOKED).unwrap();
    fs::write(vault.0.join("boards/core/fix-auth.md"), "---\nstatus: doing\nassignee: xd4v\n---\n\n# Fix auth\n")
        .unwrap();
    let home = vault.0.join("home");
    // Never this Mac's settings nor its default hooks.
    let atl = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_atl"))
            .args(args)
            .env("ATELIER_VAULT", &vault.0)
            .env("HOME", &home)
            .env_remove("TASK_ID")
            .env_remove("ATELIER_WORK")
            .current_dir(std::env::temp_dir())
            .output()
            .unwrap();
        assert!(out.status.success(), "atl {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        atl(&["task", "move", "fix-auth", "done"]),
        "moved fix-auth (core, done)\ndone's hooks run once the person confirms them in Atelier, in order: push, \
         cargo test; if one fails, the task goes back to doing. How they end reaches your next turn.\n"
    );
    assert_eq!(
        atl(&["task", "move", "fix-auth", "review"]),
        "moved fix-auth (core, review)\nno hooks run for review\n"
    );
    assert_eq!(
        atl(&["task", "move", "fix-auth", "review"]),
        "moved fix-auth (core, review)\n",
        "not moved: nothing runs"
    );
    // Trusted here, they run without asking; so too with asking off.
    let trusted = r#"{"schema":1,"trusted":[{"board":"core","column":"done","cmd":"git push"},{"board":"core","column":"done","cmd":"cargo test"}]}"#;
    fs::create_dir_all(vault.0.join(".atelier")).unwrap();
    fs::write(vault.0.join(".atelier/hooks-trusted.json"), trusted).unwrap();
    let now = "moved fix-auth (core, done)\ndone's hooks run now, in order: push, cargo test; if one fails, the task \
               goes back to review. How they end reaches your next turn.\n";
    assert_eq!(atl(&["task", "move", "fix-auth", "done"]), now);
    fs::remove_file(vault.0.join(".atelier/hooks-trusted.json")).unwrap();
    let settings = home.join("Library/Application Support/Atelier/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(&settings, r#"{"schema":2,"boards":{"confirm_hooks":false}}"#).unwrap();
    atl(&["task", "move", "fix-auth", "review"]);
    assert_eq!(atl(&["task", "move", "fix-auth", "--board", "core", "--status", "done"]), now, "on its board");
    // Going to another board files it: no column's hooks run.
    assert_eq!(
        atl(&["task", "move", "fix-auth", "--board", "web"]),
        "moved fix-auth (web, done)\nno hooks run for a move to another board\n"
    );
}

#[test]
fn a_move_says_what_of_its_hooks_could_not_be_read() {
    let vault = Vault::new();
    fs::create_dir_all(vault.0.join("boards/core")).unwrap();
    fs::write(vault.0.join("boards/core/board.yml"), HOOKED).unwrap();
    fs::write(vault.0.join("boards/core/fix-auth.md"), "---\nstatus: doing\nassignee: xd4v\n---\n\n# Fix auth\n")
        .unwrap();
    fs::create_dir_all(vault.0.join(".atelier")).unwrap();
    fs::write(vault.0.join(".atelier/hooks-trusted.json"), "not json").unwrap();
    let home = vault.0.join("home");
    let support = home.join("Library/Application Support/Atelier");
    fs::create_dir_all(&support).unwrap();
    fs::write(support.join("hooks.yml"), "hooks: [nope\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_atl"))
        .args(["task", "move", "fix-auth", "done"])
        .env("ATELIER_VAULT", &vault.0)
        .env("HOME", &home)
        .env_remove("TASK_ID")
        .output()
        .unwrap();
    let out = String::from_utf8(out.stdout).unwrap();
    // As the app takes them: the board's hooks, each asked about; what could not be read, said.
    assert!(
        out.contains(
            "done's hooks run once the person confirms them in Atelier, in order: push, cargo test; if one fails, \
             the task goes back to doing."
        ),
        "{out}"
    );
    assert!(out.contains("the app's default hooks are not read: "), "{out}");
    assert!(out.contains("the hooks you trusted are not read: "), "{out}");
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
    assert_eq!((code, err.contains("todo, ongoing, review, done")), (1, true), "{err}");
}

#[test]
fn problems_go_to_stderr_and_stdout_stays_clean() {
    let vault = Vault::new();
    vault.ok(&["board", "new", "core"]);
    fs::write(vault.0.join("boards/core/board.yml"), "columns: [a, a]\n").unwrap();
    let (code, out, err) = vault.atl(&["--json", "board", "list"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("[{\"name\":\"core\""), "{out}");
    assert!(err.contains("boards/core/board.yml: "), "{err}");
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

/// Runs `atl status <args>` with `stdin` written to it (or held open, never written, if `None`).
fn status_with_input(env: &[(&str, &str)], args: &[&str], stdin: Option<&str>) -> (i32, std::time::Duration) {
    use std::io::Write;
    use std::process::Stdio;
    let mut command = Command::new(env!("CARGO_BIN_EXE_atl"));
    command.arg("status").args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    for name in ["TASK_ID", "ATELIER_PANE", "ATELIER_SOCKET", "CLAUDE_CONFIG_DIR", "PI_CODING_AGENT_DIR", "CODEX_HOME"]
    {
        command.env_remove(name);
    }
    command.envs(env.iter().copied());
    let start = std::time::Instant::now();
    let mut child = command.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    if let Some(text) = stdin {
        input.write_all(text.as_bytes()).unwrap();
        drop(input);
        let code = child.wait().unwrap().code().unwrap();
        return (code, start.elapsed());
    }
    let code = child.wait().unwrap().code().unwrap();
    drop(input);
    (code, start.elapsed())
}

#[test]
fn status_takes_what_an_agent_s_hook_says_from_its_payload_and_flags() {
    use atelier_core::agents::{Detail, Report};
    use atelier_core::protocol::{Reply, Request};
    use atelier_core::socket;

    let dir = socket_dir("detail");
    let path = dir.join("atelier.sock");
    let listener = socket::listen(&path).unwrap();
    // The app hears until the test's own ping says it has run everything: a call that never
    // comes fails the test rather than hanging it.
    let app = std::thread::spawn(move || {
        let mut heard = Vec::new();
        loop {
            let mut stream = listener.accept().unwrap();
            let sent = socket::read_request(&mut stream).unwrap();
            socket::answer(&mut stream, &Ok(Reply::Noted)).unwrap();
            if sent.request == Request::Ping {
                return heard;
            }
            heard.push(sent);
        }
    });
    let socket_path = path.to_str().unwrap();
    let env = [
        ("TASK_ID", "fix-auth"),
        ("ATELIER_PANE", "2"),
        ("ATELIER_SOCKET", socket_path),
        ("ATELIER_VAULT", "/Users/me/vault"),
    ];
    // Its profile in its environment, which the hook's resume already sets: not said twice.
    let claude = [env[0], env[1], env[2], env[3], ("CLAUDE_CONFIG_DIR", "/Users/me/.claude-personal")];
    let payload = r#"{"session_id":"5f1c","message":"Claude needs your permission to use Bash"}"#;
    let resume = "CLAUDE_CONFIG_DIR=/Users/me/.claude-personal claude --resume {session}";
    let waiting = ["waiting", "--harness", "claude", "--resume", resume];
    assert_eq!(status_with_input(&claude, &waiting, Some(payload)).0, 0);
    // Claude's reminder a minute after a turn already done: nothing new waits, nothing is said.
    let idle = r#"{"session_id":"5f1c","hook_event_name":"Notification","notification_type":"idle_prompt"}"#;
    assert_eq!(status_with_input(&claude, &["waiting", "--harness", "claude"], Some(idle)).0, 0);
    let tool = r#"{"session_id":"5f1c","tool_name":"Bash","tool_input":{"command":"cargo test"}}"#;
    assert_eq!(status_with_input(&env, &["running", "--harness", "claude"], Some(tool)).0, 0);
    // pi's extension says it with flags.
    let pi = ["running", "--harness", "pi", "--session", "01a2", "--command", "echo hi"];
    assert_eq!(status_with_input(&env, &pi, Some("")).0, 0);
    // How its command ended: pi says it with flags, Claude Code in its payload.
    let ended =
        ["working", "--harness", "pi", "--ended", "echo hi", "--exit", "2", "--duration-ms", "1200", "--cwd", "/w"];
    assert_eq!(status_with_input(&env, &ended, Some("")).0, 0);
    let failed = r#"{"hook_event_name":"PostToolUseFailure","cwd":"/c","tool_input":{"command":"cargo test"},"error":"Exit code 101\ntest result: FAILED. 40 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n","duration_ms":913}"#;
    assert_eq!(status_with_input(&env, &["working", "--harness", "claude"], Some(failed)).0, 0);
    // A stdin held open and never written: the hook is not held up.
    let (code, took) = status_with_input(&env, &["done"], None);
    assert_eq!(code, 0);
    assert!(took < std::time::Duration::from_millis(500), "{took:?}");

    let _ = socket::call(&path, &Request::Ping.into(), std::time::Duration::from_secs(2));
    let sent = app.join().unwrap();
    assert_eq!(sent.len(), 6, "{sent:?}");
    assert!(
        sent.iter().all(|sent| sent.vault.as_deref() == Some(std::path::Path::new("/Users/me/vault"))),
        "its pane's vault"
    );
    let heard: Vec<Request> = sent.into_iter().map(|sent| sent.request).collect();
    let detail = |request: &Request| match request {
        Request::Status { report, detail, .. } => (*report, detail.clone()),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        detail(&heard[0]),
        (
            Report::NeedsYou,
            Detail {
                harness: Some("claude".into()),
                session: Some("5f1c".into()),
                resume: Some("CLAUDE_CONFIG_DIR=/Users/me/.claude-personal claude --resume {session}".into()),
                message: Some("Claude needs your permission to use Bash".into()),
                ..Detail::default()
            }
        )
    );
    assert_eq!(detail(&heard[1]).0, Report::Working, "running is working, with its command");
    assert_eq!(detail(&heard[1]).1.command.as_deref(), Some("cargo test"));
    assert_eq!(detail(&heard[2]).1.session.as_deref(), Some("01a2"));
    assert_eq!(detail(&heard[2]).1.command.as_deref(), Some("echo hi"));
    let ended = detail(&heard[3]).1;
    assert_eq!((ended.exit, ended.duration_ms), (Some(2), Some(1200)), "--cwd, an older pi extension's, is let be");
    assert_eq!(ended.ended.as_deref(), Some("echo hi"));
    let failed = detail(&heard[4]).1;
    assert_eq!((failed.exit, failed.duration_ms), (Some(101), Some(913)));
    assert_eq!((failed.ended.as_deref(), failed.command), (Some("cargo test"), None), "which ended, none starting");
    assert_eq!(detail(&heard[5]).0, Report::Done);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn status_resumes_an_agent_in_the_profiles_it_runs_in() {
    use atelier_core::protocol::{Reply, Request};
    use atelier_core::socket;

    let dir = socket_dir("profiles");
    let path = dir.join("atelier.sock");
    let listener = socket::listen(&path).unwrap();
    let app = std::thread::spawn(move || {
        let mut stream = listener.accept().unwrap();
        let sent = socket::read_request(&mut stream).unwrap();
        socket::answer(&mut stream, &Ok(Reply::Noted)).unwrap();
        sent.request
    });
    // pi started as `pi-personal`: its own profile, and the Claude login its bridge runs in.
    let env = [
        ("TASK_ID", "fix-auth"),
        ("ATELIER_PANE", "2"),
        ("ATELIER_SOCKET", path.to_str().unwrap()),
        ("PI_CODING_AGENT_DIR", "/Users/me/.pi/agent-personal"),
        ("CLAUDE_CONFIG_DIR", "/Users/me/.claude-personal"),
    ];
    let resume = "PI_CODING_AGENT_DIR=/Users/me/.pi/agent-personal pi --session {session}";
    let done = ["done", "--harness", "pi", "--session", "01a2", "--resume", resume];
    assert_eq!(status_with_input(&env, &done, Some("")).0, 0);
    let Request::Status { detail, .. } = app.join().unwrap() else { panic!("not a status") };
    assert_eq!(
        detail.resume.as_deref(),
        Some(
            "CLAUDE_CONFIG_DIR=/Users/me/.claude-personal PI_CODING_AGENT_DIR=/Users/me/.pi/agent-personal pi --session {session}"
        )
    );
    let _ = fs::remove_dir_all(dir);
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
            heard.push(socket::read_request(&mut stream).unwrap().request);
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
            Request::Status {
                task: task.clone(),
                pane: PaneId(2),
                report: Report::NeedsYou,
                detail: Default::default()
            },
            Request::Status { task, pane: PaneId(2), report: Report::Done, detail: Default::default() },
        ]
    );
    let _ = fs::remove_dir_all(dir);
}

/// Runs `atl send <args>` as a column's hook would, with only `env` of Atelier's variables set:
/// (exit code, stdout, stderr).
fn send(env: &[(&str, &str)], args: &[&str]) -> (i32, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_atl"));
    command.arg("send").args(args);
    for name in ["TASK_ID", "ATELIER_PANE", "ATELIER_SOCKET", "ATELIER_VAULT"] {
        command.env_remove(name);
    }
    command.envs(env.iter().copied());
    let out = command.output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (out.status.code().unwrap(), text(out.stdout), text(out.stderr))
}

#[test]
fn send_types_into_its_task_s_agent_or_fails_saying_why() {
    use atelier_core::protocol::{Refusal, Reply, Request};
    use atelier_core::socket;
    use atelier_core::task::TaskId;

    let (code, _, err) = send(&[], &["/quality-check"]);
    assert_eq!(code, 1, "outside a task, nothing to send to");
    assert!(err.contains("task's pane or hook"), "{err}");

    let dir = socket_dir("send");
    let path = dir.join("atelier.sock");
    let socket_path = path.to_str().unwrap();
    let env = [("TASK_ID", "fix-auth"), ("ATELIER_SOCKET", socket_path), ("ATELIER_VAULT", "/Users/me/vault")];
    let (code, _, err) = send(&env, &["/quality-check"]);
    assert_eq!(code, 1, "no app");
    assert!(err.contains("Atelier is not running"), "{err}");

    let listener = socket::listen(&path).unwrap();
    let app = std::thread::spawn(move || {
        let mut heard = Vec::new();
        let answers =
            [Ok(Reply::Said { text: "sent to Claude Code".into() }), Err(Refusal::failed("no agent in fix-auth"))];
        for answer in answers {
            let mut stream = listener.accept().unwrap();
            heard.push(socket::read_request(&mut stream).unwrap());
            socket::answer(&mut stream, &answer).unwrap();
        }
        heard
    });
    let (code, out, err) = send(&env, &["/quality-check", "and add your report"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""), "sent, nothing to say");
    let (code, _, err) = send(&env, &["hello"]);
    assert_eq!(code, 1, "a hook that could not send fails");
    assert!(err.contains("no agent in fix-auth"), "{err}");
    let heard = app.join().unwrap();
    let task = TaskId::parse("fix-auth").unwrap();
    assert_eq!(heard[0].request, Request::Send { task, text: "/quality-check and add your report".into() });
    assert_eq!(heard[0].vault.as_deref(), Some(std::path::Path::new("/Users/me/vault")), "its task's vault");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_task_in_no_repo_is_said_only_in_a_vault_that_has_repos() {
    let vault = Vault::new();
    vault.ok(&["board", "new", "notes"]);
    let out = vault.ok(&["task", "new", "Read a book", "--board", "notes"]);
    assert!(!out.contains("no repo"), "a vault without code: {out}");
    fs::write(vault.0.join("repos.yml"), "github.com/acme/api:\n").unwrap();
    let out = vault.ok(&["task", "new", "Fix auth", "--board", "notes"]);
    assert!(out.contains("no repo") && out.contains("atl task edit fix-auth --set repos="), "names the task: {out}");
}

#[test]
fn a_task_made_in_a_task_s_pane_works_in_its_repos_unless_named() {
    let vault = Vault::new();
    vault.ok(&["board", "new", "core"]);
    vault.ok(&["task", "new", "Fix auth", "--board", "core", "--id", "fix", "--repo", "github.com/acme/api"]);
    let in_pane = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_atl"))
            .args(args)
            .env("ATELIER_VAULT", &vault.0)
            .env("TASK_ID", "fix")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    in_pane(&["task", "new", "Follow up", "--board", "core", "--id", "follow"]);
    let follow = fs::read_to_string(vault.0.join("boards/core/follow.md")).unwrap();
    assert!(follow.contains("repos: [github.com/acme/api]"), "{follow}");
    let site = ["task", "new", "Site", "--board", "core", "--id", "site", "--repo", "github.com/acme/web"];
    in_pane(&[&site[..], &["--repo", "git@github.com:acme/web.git"]].concat());
    let site = fs::read_to_string(vault.0.join("boards/core/site.md")).unwrap();
    assert!(site.contains("repos: [github.com/acme/web]\n"), "one repo, however it is named: {site}");
}

#[test]
fn a_task_s_path_and_one_of_its_sections_for_its_agent_and_its_hooks() {
    let vault = Vault::new();
    vault.ok(&["board", "new", "core"]);
    vault.ok(&["task", "new", "Undo", "--board", "core", "--id", "undo", "--spec", "Moves can be undone."]);
    let path = vault.0.join("boards/core/undo.md");
    // The template's own note, whatever it says, replaced by the agent's summary.
    let note = atelier_core::template::DEFAULT.lines().find(|line| line.starts_with("<!--")).unwrap();
    let written = fs::read_to_string(&path)
        .unwrap()
        .replace(note, "Moves undo with ⌘Z.\n\nRead in this order:\n1. `src/undo.rs`");
    fs::write(&path, written).unwrap();

    // In the task's pane, no task named: its own.
    let in_pane = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_atl"))
            .args(args)
            .env("ATELIER_VAULT", &vault.0)
            .env("TASK_ID", "undo")
            .output()
            .unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (out.status.code().unwrap(), text(out.stdout), text(out.stderr))
    };
    assert_eq!(in_pane(&["task", "path"]), (0, format!("{}\n", path.display()), String::new()));
    assert_eq!(
        in_pane(&["task", "section", "implementation"]),
        (0, "Moves undo with ⌘Z.\n\nRead in this order:\n1. `src/undo.rs`\n".into(), String::new()),
        "as written, its blank lines at the end dropped"
    );
    assert_eq!(vault.ok(&["task", "section", "Spec", "core/undo"]), "Moves can be undone.\n", "named");
    let json = vault.ok(&["--json", "task", "path", "undo"]);
    assert_eq!(json, format!("{{\"path\":\"{}\"}}\n", path.display()));

    let (code, out, err) = vault.atl(&["task", "section", "Decisions", "undo"]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(err.contains("no `## Decisions`") && err.contains("undo.md"), "{err}");
    let (code, _, err) = vault.atl(&["task", "path"]);
    assert_eq!(code, 1);
    assert!(err.contains("name a task"), "{err}");
}

/// A world for `atl setup` and `atl link`: a vault whose task `fix` works in `github.com/org/api`,
/// that repo checked out at `code/api` with a `.env` git ignores, and this Mac's home and shell
/// inside it (never the real ones).
struct World {
    root: PathBuf,
}

impl World {
    fn new(repos_yml: &str) -> World {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("atl-setup-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let api = root.join("code/api");
        fs::create_dir_all(&api).unwrap();
        let git = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(&api)
                .args(["-c", "user.name=T", "-c", "user.email=t@e", "-c", "init.defaultBranch=main"])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q"]);
        fs::write(api.join(".gitignore"), ".env\n").unwrap();
        fs::write(api.join(".env"), "KEY=1\n").unwrap();
        git(&["add", ".gitignore"]);
        git(&["commit", "-q", "-m", "first"]);
        let vault = root.join("vault");
        fs::create_dir_all(vault.join("boards/b")).unwrap();
        fs::write(vault.join("boards/b/fix.md"), "---\nstatus: todo\nrepos: [github.com/org/api]\n---\n# Fix\n")
            .unwrap();
        fs::write(vault.join("repos.yml"), repos_yml).unwrap();
        let support = atelier_core::settings::support_dir(&root.join("home"));
        let clones = atelier_core::task_folder::Clones::from([("github.com/org/api".to_string(), api)]);
        atelier_core::task_folder::save_clones(&support.join("repos.json"), &clones).unwrap();
        World { root }
    }

    fn vault(&self) -> PathBuf {
        self.root.join("vault")
    }

    /// The task's copy of the repo.
    fn copy(&self) -> PathBuf {
        self.vault().join("work/b/fix/api")
    }

    /// Runs `atl` in the task's pane, in `dir`: (exit code, stdout, stderr).
    fn atl(&self, dir: &std::path::Path, args: &[&str]) -> (i32, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_atl"))
            .args(args)
            .current_dir(dir)
            .env("ATELIER_VAULT", self.vault())
            .env("TASK_ID", "fix")
            .env("HOME", self.root.join("home"))
            .env("SHELL", "/bin/sh")
            .env_remove("ATELIER_WORK")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (out.status.code().unwrap(), text(out.stdout), text(out.stderr))
    }

    fn trust(&self, cmd: &str) {
        let trusted = atelier_core::hook_trust::Trusted::setup("github.com/org/api", cmd);
        atelier_core::hook_trust::trust(&self.vault(), &trusted).unwrap();
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn setup_runs_each_trusted_command_in_the_copy_and_says_what_it_lacks() {
    let world = World::new("github.com/org/api:\n  setup:\n    - touch set-up\n");
    world.trust("touch set-up");
    let (code, out, err) = world.atl(&world.root, &["setup"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(world.copy().join("set-up").exists(), "run in the copy, made first: {out}{err}");
    assert!(out.contains("\u{258d}") && out.contains("api \u{b7}") && out.contains("touch set-up"), "{out}");
    assert!(out.contains("\u{2713}"), "{out}");
    assert!(out.contains("has files that look like secrets or settings, not in this copy:"), "{out}");
    assert!(out.contains("   .env\n") && out.contains("atl link .env"), "{out}");
    let repos_file = world.vault().join("repos.yml");
    assert!(
        out.contains(&format!("how each repo's copy is set up: {}", repos_file.display())),
        "the file to open: {out}"
    );
    assert!(!out.contains('\x1b'), "read by an agent, not a terminal: words only\n{out:?}");
}

#[test]
fn setup_never_runs_a_command_it_could_not_ask_about() {
    let world = World::new("github.com/org/api:\n  setup:\n    - touch set-up\n");
    let (code, out, err) = world.atl(&world.root, &["setup"]);
    assert_eq!(code, 0, "skipped is no failure: {out}{err}");
    assert!(!world.copy().join("set-up").exists(), "not run");
    assert!(out.contains("skipped"), "{out}");
}

#[test]
fn a_failed_command_fails_setup_and_says_how_to_run_it_again() {
    let world = World::new("github.com/org/api:\n  setup:\n    - exit 4\n");
    world.trust("exit 4");
    let (code, out, _) = world.atl(&world.root, &["setup"]);
    assert_eq!(code, 1);
    assert!(out.contains("\u{d7} exit 4") && out.contains("atl setup"), "{out}");
}

#[test]
fn link_links_a_file_of_your_checkout_into_this_copy_and_every_task_s() {
    let world = World::new("");
    world.atl(&world.root, &["setup"]);
    let (code, out, err) = world.atl(&world.copy(), &["link", ".env"]);
    assert_eq!(code, 0, "{out}{err}");
    let linked = world.copy().join(".env");
    assert_eq!(fs::read_link(&linked).unwrap(), world.root.join("code/api/.env"), "{out}");
    let repos = fs::read_to_string(world.vault().join("repos.yml")).unwrap();
    assert_eq!(repos, "github.com/org/api:\n  setup:\n    - ln -sf \"$MAIN_CHECKOUT/.env\" .env\n");
    let trust = atelier_core::hook_trust::load(&world.vault()).unwrap();
    assert!(trust.trusts_setup("github.com/org/api", "ln -sf \"$MAIN_CHECKOUT/.env\" .env"), "you asked for it");
    assert!(out.contains("\u{258d}"), "{out}");
    let (code, _, err) = world.atl(&world.copy(), &["link", "nope"]);
    assert_eq!(code, 1);
    assert!(err.contains("nope") && err.contains("code/api"), "{err}");
    // A file inside the repo, never a way out of it.
    fs::write(world.root.join("code/outside"), "x").unwrap();
    for out in ["../outside", "/etc/hosts"] {
        let (code, _, err) = world.atl(&world.copy(), &["link", out]);
        assert_eq!(code, 1, "{out}");
        assert!(err.contains("inside the repo"), "{out}: {err}");
    }
    assert!(!world.vault().join("work/b/fix/outside").exists());
}

#[test]
fn open_asks_the_app_to_show_a_file_beside_the_pane_it_runs_in() {
    use atelier_core::protocol::{Reply, Request};
    use atelier_core::socket;
    use atelier_core::space::PaneId;

    let dir = socket_dir("open");
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("docs/plan.md"), "# Plan\n").unwrap();
    let run = |env: &[(&str, &str)], args: &[&str]| {
        let mut atl = Command::new(env!("CARGO_BIN_EXE_atl"));
        atl.args(args).current_dir(&dir).env("HOME", &dir).env_remove("TASK_ID").env_remove("ATELIER_PANE");
        for (key, value) in env {
            atl.env(key, value);
        }
        let out = atl.output().unwrap();
        (out.status.code().unwrap(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let (code, err) = run(&[], &["open", "docs/plan.md"]);
    assert!(code == 1 && err.contains("task's pane"), "outside Atelier: {err}");

    let path = dir.join("atelier.sock");
    let listener = socket::listen(&path).unwrap();
    let app = std::thread::spawn(move || {
        let mut stream = listener.accept().unwrap();
        let sent = socket::read_request(&mut stream).unwrap();
        socket::answer(&mut stream, &Ok(Reply::Said { text: "opened".into() })).unwrap();
        sent.request
    });
    let env = [("TASK_ID", "fix-auth"), ("ATELIER_PANE", "2"), ("ATELIER_SOCKET", path.to_str().unwrap())];
    let (code, err) = run(&env, &["open", "nope.md"]);
    assert!(code == 1 && err.contains("no file"), "{err}");
    let (code, err) = run(&env, &["open", "docs/plan.md", "--line", "3"]);
    assert_eq!(code, 0, "{err}");
    let Request::OpenFile { caller, path: opened, line, .. } = app.join().unwrap() else { panic!("not an open") };
    assert_eq!((caller, line), (Some(PaneId(2)), Some(3)));
    assert_eq!(std::fs::canonicalize(&opened).unwrap(), std::fs::canonicalize(dir.join("docs/plan.md")).unwrap());
    let _ = fs::remove_dir_all(dir);
}

/// Runs `atl status <args>` with `stdin` written to it, as a hook does: (exit code, stdout).
fn status_said(env: &[(&str, &str)], args: &[&str], stdin: &str) -> (i32, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut command = Command::new(env!("CARGO_BIN_EXE_atl"));
    command.arg("status").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    command.env_remove("ATELIER_VAULT").envs(env.iter().copied());
    let mut child = command.spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn a_turn_s_start_prints_its_task_s_news_as_its_harness_reads_it() {
    use atelier_core::json::Json;
    use atelier_core::protocol::{Reply, Request};
    use atelier_core::socket;

    const NEWS: &str = "Since your last turn, in Atelier: your task moved from review to done, by the person.";
    let dir = socket_dir("news");
    let path = dir.join("atelier.sock");
    let listener = socket::listen(&path).unwrap();
    // An app with news for a turn's start (and `noted` for anything else), until the test's ping.
    let app = std::thread::spawn(move || {
        let mut turns = 0;
        loop {
            let mut stream = listener.accept().unwrap();
            let sent = socket::read_request(&mut stream).unwrap();
            let turn = matches!(&sent.request, Request::Status { detail, .. } if detail.turn);
            turns += usize::from(turn);
            let reply = if turn { Reply::Said { text: NEWS.into() } } else { Reply::Noted };
            socket::answer(&mut stream, &Ok(reply)).unwrap();
            if sent.request == Request::Ping {
                return turns;
            }
        }
    });
    let env = [("TASK_ID", "fix-auth"), ("ATELIER_PANE", "2"), ("ATELIER_SOCKET", path.to_str().unwrap())];
    // Claude Code: its prompt, read from the payload; the news as the context its hook adds.
    let prompt = r#"{"session_id":"5f1c","hook_event_name":"UserPromptSubmit","prompt":"is it merged?"}"#;
    let (code, out) = status_said(&env, &["working", "--harness", "claude"], prompt);
    assert_eq!(code, 0);
    let json = Json::parse(&out).unwrap_or_else(|e| panic!("{e}: {out:?}"));
    let context = json.get("hookSpecificOutput").and_then(|output| output.get("additionalContext"));
    assert_eq!(context.and_then(Json::as_str), Some(NEWS), "{out}");
    // The same `working` mid-turn says nothing.
    let tool = r#"{"session_id":"5f1c","hook_event_name":"PostToolUse","tool_name":"Edit"}"#;
    assert_eq!(status_said(&env, &["working", "--harness", "claude"], tool), (0, String::new()));
    // pi's extension says a turn starts with a flag, and hands the text on as it is.
    let (code, out) = status_said(&env, &["working", "--harness", "pi", "--turn", "--session", "01a2"], "");
    assert_eq!((code, out.as_str()), (0, NEWS));

    let _ = socket::call(&path, &Request::Ping.into(), std::time::Duration::from_secs(2));
    assert_eq!(app.join().unwrap(), 2, "two turns started");
    let _ = fs::remove_dir_all(dir);
}
