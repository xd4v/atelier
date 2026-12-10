//! The MCP server over a real vault on disk: what an agent sends, what it gets back.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use atelier_core::json::Json;
use atelier_mcp::Server;

/// A vault with a board `core` (todo, doing, review, done) and one task, removed when dropped.
struct Vault(PathBuf);

impl Vault {
    fn new() -> Vault {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "atelier-mcp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("boards/core")).unwrap();
        fs::write(dir.join("boards/core/board.yml"), "columns: [todo, doing, review, done]\n").unwrap();
        fs::write(dir.join("boards/core/fix-auth.md"), "---\nstatus: doing\n---\n\n# Fix auth\n\n## Spec\nRefresh.\n")
            .unwrap();
        Vault(dir)
    }

    fn server(&self, here: Option<&str>) -> Server {
        Server::new(self.0.clone(), || "2026-12-03".to_string(), here.map(String::from))
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Sends `message` and reads the answer.
fn ask(server: &mut Server, message: &str) -> Json {
    let answer = server.answer(message).unwrap_or_else(|| panic!("no answer to {message}"));
    assert!(!answer.contains('\n'), "one line: {answer}");
    Json::parse(&answer).unwrap()
}

#[test]
fn it_introduces_itself_in_the_version_the_agent_speaks() {
    let vault = Vault::new();
    let mut server = vault.server(None);
    let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"2.1.336"}}}"#;
    let answer = ask(&mut server, hello);
    assert_eq!(answer.get("jsonrpc").and_then(Json::as_str), Some("2.0"));
    assert_eq!(answer.get("id"), Some(&Json::Int(1)));
    let result = answer.get("result").expect("a result");
    assert_eq!(result.get("protocolVersion").and_then(Json::as_str), Some("2025-06-18"));
    assert!(result.get("capabilities").and_then(|c| c.get("tools")).is_some(), "it has tools");
    assert_eq!(result.get("serverInfo").and_then(|i| i.get("name")).and_then(Json::as_str), Some("atelier"));
    let instructions = result.get("instructions").and_then(Json::as_str).unwrap_or_default();
    assert!(instructions.contains("update_task") && instructions.contains("run"), "{instructions}");
    // Its status is the agent's to keep true as the work goes, without asking (David, 9 December
    // 2026): which column when is the template's to say.
    assert!(instructions.contains("without asking"), "{instructions}");
    // A move sets off its column's hooks, which its answer names (David, 10 December 2026).
    assert!(instructions.contains("its answer names them"), "{instructions}");
    // What its tools do, never a way to work: what to write and when is the task file's to say.
    for workflow in ["## Implementation", "Read in this order", "review", "work log"] {
        assert!(!instructions.contains(workflow), "{workflow}: {instructions}");
    }
    // A version it does not know: it answers with its own latest, the agent decides.
    let unknown = hello.replace("2025-06-18", "1999-01-01");
    let answer = ask(&mut server, &unknown);
    let version = answer.get("result").and_then(|r| r.get("protocolVersion")).and_then(Json::as_str).unwrap();
    assert_ne!(version, "1999-01-01");
}

#[test]
fn a_notification_gets_no_answer_and_ping_gets_an_empty_one() {
    let vault = Vault::new();
    let mut server = vault.server(None);
    assert_eq!(server.answer(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#), None);
    assert_eq!(server.answer(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}}"#), None);
    let pong = ask(&mut server, r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#);
    assert_eq!(pong.get("id").and_then(Json::as_str), Some("p"), "its id, a string too");
    assert_eq!(pong.get("result"), Some(&Json::Object(Vec::new())));
}

#[test]
fn what_it_cannot_read_or_does_not_know_is_a_json_rpc_error() {
    let vault = Vault::new();
    let mut server = vault.server(None);
    let code = |answer: &Json| answer.get("error").and_then(|e| e.get("code")).and_then(Json::as_i64);
    let garbled = ask(&mut server, "{not json");
    assert_eq!((code(&garbled), garbled.get("id")), (Some(-32700), Some(&Json::Null)));
    assert_eq!(code(&ask(&mut server, r#"{"jsonrpc":"2.0","id":2}"#)), Some(-32600), "no method");
    assert_eq!(code(&ask(&mut server, r#"[1,2]"#)), Some(-32600), "no batches");
    assert_eq!(code(&ask(&mut server, r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#)), Some(-32601));
    // A response the agent sends (to a request we never make) is not answered.
    assert_eq!(server.answer(r#"{"jsonrpc":"2.0","id":9,"result":{}}"#), None);
}

/// Calls `tool` with `arguments` (a JSON object): whether it failed, and what it said.
fn call(server: &mut Server, tool: &str, arguments: &str) -> (bool, String) {
    let message = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{{"name":"{tool}","arguments":{arguments}}}}}"#
    );
    let answer = ask(server, &message);
    let result = answer.get("result").unwrap_or_else(|| panic!("a result: {}", answer));
    let failed = result.get("isError") == Some(&Json::Bool(true));
    let text = result.get("content").and_then(Json::as_array).and_then(|content| content.first());
    assert_eq!(text.and_then(|t| t.get("type")).and_then(Json::as_str), Some("text"));
    (failed, text.and_then(|t| t.get("text")).and_then(Json::as_str).unwrap_or_default().to_string())
}

#[test]
fn it_lists_the_file_tools_each_with_what_it_takes() {
    let vault = Vault::new();
    let mut server = vault.server(None);
    let answer = ask(&mut server, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    let tools = answer.get("result").and_then(|r| r.get("tools")).and_then(Json::as_array).unwrap().to_vec();
    let names: Vec<&str> = tools.iter().filter_map(|t| t.get("name").and_then(Json::as_str)).collect();
    assert_eq!(
        names,
        [
            "list_boards",
            "create_board",
            "list_tasks",
            "get_task",
            "create_task",
            "update_task",
            "run",
            "wait_for_exit",
            "read_pane",
            "open_pane",
            "close_pane",
            "open_space",
            "open_file"
        ]
    );
    for tool in &tools {
        assert!(tool.get("description").and_then(Json::as_str).is_some_and(|d| !d.is_empty()));
        let schema = tool.get("inputSchema").unwrap();
        assert_eq!(schema.get("type").and_then(Json::as_str), Some("object"), "{tool}");
        assert!(matches!(schema.get("properties"), Some(Json::Object(_))), "{tool}");
    }
}

#[test]
fn it_reads_the_boards_and_their_tasks() {
    let vault = Vault::new();
    let mut server = vault.server(None);
    let (failed, boards) = call(&mut server, "list_boards", "{}");
    assert!(!failed);
    assert_eq!(Json::parse(&boards).unwrap().as_array().unwrap()[0].get("name").and_then(Json::as_str), Some("core"));
    let (_, tasks) = call(&mut server, "list_tasks", r#"{"board":"core","status":"doing"}"#);
    assert!(tasks.contains("fix-auth"), "{tasks}");
    let (_, task) = call(&mut server, "get_task", r#"{"task":"fix-auth"}"#);
    let task = Json::parse(&task).unwrap();
    let spec = task.get("sections").and_then(|sections| sections.get("Spec")).and_then(Json::as_str);
    assert_eq!(spec.map(str::trim), Some("Refresh."));
    // In a task's pane, `task` is that one.
    let mut here = vault.server(Some("fix-auth"));
    let (_, task) = call(&mut here, "get_task", "{}");
    assert!(task.contains("\"title\":\"Fix auth\""), "{task}");
}

#[test]
fn it_creates_boards_and_tasks() {
    let vault = Vault::new();
    let mut server = vault.server(None);
    let (failed, board) = call(&mut server, "create_board", r#"{"name":"web","columns":["todo","done"]}"#);
    assert!(!failed, "{board}");
    assert_eq!(vault.read("boards/web/board.yml").trim(), "columns: [todo, done]");
    let (failed, created) =
        call(&mut server, "create_task", r#"{"board":"core","title":"Undo moves","spec":"One step back."}"#);
    assert!(!failed, "{created}");
    assert_eq!(Json::parse(&created).unwrap().get("id").and_then(Json::as_str), Some("undo-moves"));
    let file = vault.read("boards/core/undo-moves.md");
    assert!(
        file.contains("# Undo moves") && file.contains("One step back.") && file.contains("created: 2026-12-03"),
        "{file}"
    );
}

#[test]
fn a_task_an_agent_creates_works_in_the_repos_it_names_else_those_of_its_own_task() {
    let vault = Vault::new();
    let with_repo = "---\nstatus: doing\nrepos: [github.com/acme/api]\n---\n\n# Fix auth\n";
    fs::write(vault.0.join("boards/core/fix-auth.md"), with_repo).unwrap();
    let mut server = vault.server(Some("fix-auth"));
    let (failed, said) = call(&mut server, "create_task", r#"{"board":"core","title":"Follow up"}"#);
    assert!(!failed, "{said}");
    assert!(vault.read("boards/core/follow-up.md").contains("repos: [github.com/acme/api]"), "its own task's");
    let named = r#"{"board":"core","title":"Marketing site","repos":["github.com/acme/web"]}"#;
    let (failed, said) = call(&mut server, "create_task", named);
    assert!(!failed, "{said}");
    assert!(vault.read("boards/core/marketing-site.md").contains("repos: [github.com/acme/web]"), "those it names");
    let listed = vault.read("repos.yml");
    assert!(listed.contains("github.com/acme/api") && listed.contains("github.com/acme/web"), "{listed}");
    // Outside a task's pane, naming none: none.
    let mut outside = vault.server(None);
    let (failed, said) = call(&mut outside, "create_task", r#"{"board":"core","title":"Loose"}"#);
    assert!(!failed, "{said}");
    assert!(!vault.read("boards/core/loose.md").contains("repos:"));
}

#[test]
fn an_agent_is_shown_the_vault_s_repos_and_told_what_its_task_got() {
    let vault = Vault::new();
    fs::write(vault.0.join("repos.yml"), "github.com/acme/api:\n").unwrap();
    let mut server = vault.server(None);
    let answer = ask(&mut server, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    let tools = answer.get("result").and_then(|r| r.get("tools")).and_then(Json::as_array).unwrap().to_vec();
    let create = tools.iter().find(|t| t.get("name").and_then(Json::as_str) == Some("create_task")).unwrap();
    let said = |path: &[&str]| path.iter().try_fold(create, |at, key| at.get(key)).and_then(Json::as_str).unwrap();
    let description = said(&["description"]);
    assert!(description.contains("repos") && description.contains("task/<id>"), "{description}");
    let repos = said(&["inputSchema", "properties", "repos", "description"]);
    assert!(repos.contains("github.com/acme/api"), "the vault's, to pick from: {repos}");

    // Named as a remote says it: its address. Not an address: left out, and said.
    let named = r#"{"board":"core","title":"Site","repos":["git@github.com:acme/web.git","data"]}"#;
    let (failed, created) = call(&mut server, "create_task", named);
    assert!(!failed, "{created}");
    let created = Json::parse(&created).unwrap();
    assert_eq!(created.get("repos"), Some(&Json::strs(["github.com/acme/web"])));
    assert_eq!(created.get("branch").and_then(Json::as_str), Some("task/site"));
    let note = created.get("note").and_then(Json::as_str).unwrap_or_default();
    assert!(note.contains("`data`") && note.contains("github.com/owner/name"), "{note}");
    assert!(vault.read("boards/core/site.md").contains("repos: [github.com/acme/web]"));

    // In no repo: said, with how to give it one.
    let (_, created) = call(&mut server, "create_task", r#"{"board":"core","title":"Loose"}"#);
    let note = Json::parse(&created).unwrap().get("note").and_then(Json::as_str).unwrap_or_default().to_string();
    assert!(note.contains("no repo") && note.contains("update_task"), "{note}");
}

#[test]
fn a_title_too_long_to_read_whole_is_said_when_it_is_changed_too() {
    let vault = Vault::new();
    let mut server = vault.server(Some("fix-auth"));
    let long = r#"{"title":"Fix the refresh race in the token store, every client"}"#;
    let (failed, said) = call(&mut server, "update_task", long);
    assert!(!failed, "{said}");
    let note = Json::parse(&said).unwrap().get("note").and_then(Json::as_str).unwrap_or_default().to_string();
    assert!(note.contains("characters"), "{said}");
    let (_, said) = call(&mut server, "update_task", r#"{"title":"Fix the refresh race"}"#);
    assert!(Json::parse(&said).unwrap().get("note").is_none(), "{said}");
}

#[test]
fn a_move_says_what_its_column_s_hooks_do_as_atl_says_it() {
    let vault = Vault::new();
    let board = "columns: [todo, doing, review, done]\nhooks:\n  on_status:\n    done:\n      - name: push\n        cmd: git push\n      - cargo test\n    review: []\n";
    fs::write(vault.0.join("boards/core/board.yml"), board).unwrap();
    // Trusted, so they run now whatever this Mac's Settings say.
    let trusted = r#"{"schema":1,"trusted":[{"board":"core","column":"done","cmd":"git push"},{"board":"core","column":"done","cmd":"cargo test"}]}"#;
    fs::create_dir_all(vault.0.join(".atelier")).unwrap();
    fs::write(vault.0.join(".atelier/hooks-trusted.json"), trusted).unwrap();
    let mut server = vault.server(Some("fix-auth"));
    let note = |said: &str| Json::parse(said).unwrap().get("note").and_then(Json::as_str).map(String::from);
    let (failed, said) = call(&mut server, "update_task", r#"{"status":"done"}"#);
    assert!(!failed, "{said}");
    let now = "done's hooks run now, in order: push, cargo test; if one fails, the task goes back to doing. How \
               they end reaches your next turn.";
    assert_eq!(note(&said).as_deref(), Some(now));
    let (_, said) = call(&mut server, "update_task", r#"{"status":"review"}"#);
    assert_eq!(note(&said).as_deref(), Some("no hooks run for review"));
    let (_, said) = call(&mut server, "update_task", r#"{"title":"Fix the refresh race"}"#);
    assert_eq!(note(&said), None, "not moved");
}

#[test]
fn it_updates_a_task_and_moves_it_to_review_as_any_column() {
    let vault = Vault::new();
    let mut server = vault.server(Some("fix-auth"));
    let (failed, _) = call(
        &mut server,
        "update_task",
        r#"{"title":"Fix the refresh race","fields":{"tags":["auth","race"],"assignee":"claude"}}"#,
    );
    assert!(!failed);
    let file = vault.read("boards/core/fix-auth.md");
    assert!(
        file.contains("# Fix the refresh race")
            && file.contains("tags: [auth, race]")
            && file.contains("assignee: claude"),
        "{file}"
    );
    // To review, as any move.
    let (failed, why) = call(&mut server, "update_task", r#"{"status":"review"}"#);
    assert!(!failed, "{why}");
    let file = vault.read("boards/core/fix-auth.md");
    assert!(file.contains("status: review") && !file.contains("## Work log"), "{file}");
}

#[test]
fn an_agent_moves_its_task_to_another_board_as_the_board_s_drop_does() {
    let vault = Vault::new();
    fs::create_dir_all(vault.0.join("boards/web")).unwrap();
    fs::write(vault.0.join("boards/web/board.yml"), "columns: [todo, review, done]\n").unwrap();
    let mut server = vault.server(Some("fix-auth"));
    let (failed, said) = call(&mut server, "update_task", r#"{"board":"web","title":"Fix the refresh race"}"#);
    assert!(!failed, "{said}");
    assert!(!vault.0.join("boards/core/fix-auth.md").exists());
    let file = vault.read("boards/web/fix-auth.md");
    assert_eq!(file, "---\nstatus: todo\n---\n\n# Fix the refresh race\n\n## Spec\nRefresh.\n", "web has no doing");
    let said = Json::parse(&said).unwrap();
    assert_eq!(said.get("board").and_then(Json::as_str), Some("web"), "{said}");
    // Its own task still, wherever it is; a column asked for is the new board's.
    let (failed, why) = call(&mut server, "update_task", r#"{"board":"core","status":"done"}"#);
    assert!(!failed, "{why}");
    assert!(vault.read("boards/core/fix-auth.md").contains("status: done"));
    let (failed, why) = call(&mut server, "update_task", r#"{"board":"web","status":"doing"}"#);
    assert!(failed && why.contains("todo, review, done"), "{why}");
    let (failed, why) = call(&mut server, "update_task", r#"{"board":"nope"}"#);
    assert!(failed && why.contains("nope"), "{why}");
}

#[test]
fn a_tool_that_fails_says_why_to_the_agent() {
    let vault = Vault::new();
    let mut server = vault.server(None);
    let (failed, why) = call(&mut server, "get_task", r#"{"task":"nope"}"#);
    assert!(failed && why.contains("nope"), "{why}");
    let (failed, why) = call(&mut server, "get_task", "{}");
    assert!(failed && why.contains("task"), "outside a task's pane, it must be named: {why}");
    let (failed, why) = call(&mut server, "update_task", r#"{"task":"fix-auth","status":"shipped"}"#);
    assert!(failed && why.contains("shipped"), "{why}");
    let (failed, why) = call(&mut server, "create_task", r#"{"board":"core"}"#);
    assert!(failed && why.contains("title"), "{why}");
    // A misspelt or mistyped argument is refused, never dropped: the agent would think it was done.
    let before = vault.read("boards/core/fix-auth.md");
    let (failed, why) = call(&mut server, "update_task", r#"{"task":"fix-auth","title":"X","stauts":"review"}"#);
    assert!(failed && why.contains("stauts") && why.contains("status"), "{why}");
    let (failed, why) = call(&mut server, "update_task", r#"{"task":"fix-auth","title":"X","status":5}"#);
    assert!(failed && why.contains("`status`"), "{why}");
    assert_eq!(vault.read("boards/core/fix-auth.md"), before, "nothing written");
    let unknown =
        ask(&mut server, r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"rm_rf","arguments":{}}}"#);
    assert_eq!(unknown.get("error").and_then(|e| e.get("code")).and_then(Json::as_i64), Some(-32602));
}

#[test]
fn it_serves_a_line_each_way_and_a_line_too_long_does_not_stop_it() {
    let vault = Vault::new();
    let mut server = vault.server(None);
    let too_long = format!("{{\"pad\":\"{}\"}}", "x".repeat(atelier_mcp::MAX_LINE));
    let input = format!(
        "{}\n{}\n\n{}\n{}\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        too_long,
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#
    );
    let mut output = Vec::new();
    atelier_mcp::serve(std::io::Cursor::new(input), &mut output, &mut server).unwrap();
    let lines: Vec<Json> = String::from_utf8(output).unwrap().lines().map(|line| Json::parse(line).unwrap()).collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0].get("id"), Some(&Json::Int(1)));
    assert_eq!(lines[1].get("error").and_then(|e| e.get("code")).and_then(Json::as_i64), Some(-32600), "too long");
    assert_eq!(lines[2].get("id"), Some(&Json::Int(2)), "and on with the next");
}

/// A stand-in for the running app on a socket of its own: hears each request, answers it from
/// `answers` in turn, and gives back what it heard once a ping says the test is done.
fn fake_app(
    name: &str,
    answers: Vec<atelier_core::protocol::Response>,
) -> (PathBuf, std::thread::JoinHandle<Vec<atelier_core::protocol::Request>>) {
    use atelier_core::protocol::Request;
    use atelier_core::socket;
    let dir = PathBuf::from(format!("/tmp/atl-mcp-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.sock");
    let listener = socket::listen(&path).unwrap();
    let heard = std::thread::spawn(move || {
        let mut answers = answers.into_iter();
        let mut heard = Vec::new();
        loop {
            let mut stream = listener.accept().unwrap();
            let sent = socket::read_request(&mut stream).unwrap();
            let request = sent.request;
            if request == Request::Ping {
                socket::answer(&mut stream, &Ok(atelier_core::protocol::Reply::Noted)).unwrap();
                return heard;
            }
            assert!(sent.vault.is_some(), "every request names the vault it serves: {request:?}");
            socket::answer(&mut stream, &answers.next().expect("an answer for each request")).unwrap();
            heard.push(request);
        }
    });
    (path, heard)
}

fn done(path: &std::path::Path) {
    let _ = atelier_core::socket::call(
        path,
        &atelier_core::protocol::Request::Ping.into(),
        std::time::Duration::from_secs(2),
    );
}

#[test]
fn what_an_agent_writes_is_told_to_the_app_to_commit_under_its_name() {
    use atelier_core::protocol::{Reply, Request};
    use atelier_core::space::PaneId;
    use atelier_core::task::TaskId;
    let vault = Vault::new();
    let (path, heard) = fake_app("wrote", vec![Ok(Reply::Noted)]);
    let mut server = vault.server(Some("fix-auth")).with_app(path.clone(), Some(PaneId(2)));
    let (failed, said) = call(&mut server, "update_task", r#"{"status":"todo"}"#);
    assert!(!failed, "{said}");
    // Reading writes nothing, and says nothing.
    let (failed, _) = call(&mut server, "get_task", "{}");
    assert!(!failed);
    done(&path);
    let task = TaskId::parse("fix-auth").unwrap();
    assert_eq!(
        heard.join().unwrap(),
        [Request::Wrote { task, pane: PaneId(2), path: "boards/core/fix-auth.md".into() }]
    );
}

#[test]
fn an_agent_runs_a_command_beside_its_pane_and_waits_for_it() {
    use atelier_core::protocol::{Reply, Request};
    use atelier_core::space::PaneId;
    use atelier_core::task::TaskId;
    let vault = Vault::new();
    let (path, heard) = fake_app(
        "run",
        vec![
            Ok(Reply::Pane { pane: PaneId(3) }),
            Ok(Reply::Said { text: "still running \u{b7} 1m 00s".into() }),
            Ok(Reply::Said { text: "test drag ... ok".into() }),
            Ok(Reply::Said { text: "pane 1 \u{b7} bash start.sh\nTraceback".into() }),
        ],
    );
    let mut server = vault.server(Some("fix-auth")).with_app(path.clone(), Some(PaneId(0)));
    let (failed, said) = call(&mut server, "run", r#"{"command":"cargo test","name":"tests","show_now":true}"#);
    assert!(!failed && said.contains("pane 3") && said.contains("wait_for_exit"), "{said}");
    let (failed, said) = call(&mut server, "wait_for_exit", r#"{"pane":3}"#);
    assert!(!failed && said.starts_with("still running"), "{said}");
    let (_, said) = call(&mut server, "read_pane", r#"{"pane":3,"lines":20}"#);
    assert_eq!(said, "test drag ... ok");
    // "Check the terminal": no pane named, the app picks the other one.
    let (failed, said) = call(&mut server, "read_pane", "{}");
    assert!(!failed && said.ends_with("Traceback"), "{said}");
    done(&path);
    let task = TaskId::parse("fix-auth").unwrap();
    assert_eq!(
        heard.join().unwrap(),
        [
            Request::Run {
                task: task.clone(),
                caller: Some(PaneId(0)),
                pane: None,
                command: "cargo test".into(),
                name: Some("tests".into()),
                now: true,
            },
            Request::WaitForExit { task: task.clone(), pane: PaneId(3), seconds: 60 },
            Request::ReadPane { task: task.clone(), caller: Some(PaneId(0)), pane: Some(PaneId(3)), lines: 20 },
            Request::ReadPane { task, caller: Some(PaneId(0)), pane: None, lines: 100 },
        ],
        "its own pane and task, a minute at most, as asked"
    );
}

#[test]
fn with_agents_panes_off_an_agent_has_no_tool_to_open_one() {
    // Settings › Agents (David, 9 December 2026): it runs commands in its own shell instead.
    let vault = Vault::new();
    let mut server = vault.server(Some("fix-auth")).without_panes();
    let answer = ask(&mut server, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    let tools = answer.get("result").and_then(|r| r.get("tools")).and_then(Json::as_array).unwrap().to_vec();
    let names: Vec<&str> = tools.iter().filter_map(|t| t.get("name").and_then(Json::as_str)).collect();
    for gone in ["run", "open_pane", "wait_for_exit"] {
        assert!(!names.contains(&gone), "{gone}: {names:?}");
    }
    assert!(names.contains(&"read_pane") && names.contains(&"open_file"), "the rest stay: {names:?}");
    let hello = r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#;
    let instructions = ask(&mut server, hello)
        .get("result")
        .and_then(|r| r.get("instructions"))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string();
    assert!(!instructions.contains("use run"), "{instructions}");
    assert!(instructions.contains("own shell"), "{instructions}");
    // Called anyway (a session from before): said why.
    let call = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"run","arguments":{"command":"ls"}}}"#;
    let said = ask(&mut server, call).to_string();
    assert!(said.contains("Settings") && said.contains("own shell"), "{said}");
}

#[test]
fn the_other_live_tools_name_their_pane_and_the_space() {
    use atelier_core::protocol::{Code, Refusal, Reply, Request};
    use atelier_core::space::PaneId;
    use atelier_core::task::TaskId;
    let vault = Vault::new();
    let (path, heard) = fake_app(
        "panes",
        vec![
            Ok(Reply::Pane { pane: PaneId(5) }),
            Err(Refusal::new(Code::Failed, "pane 0 is your own")),
            Ok(Reply::Said { text: "pane 0 \u{b7} Claude Code".into() }),
        ],
    );
    let mut server = vault.server(Some("fix-auth")).with_app(path.clone(), Some(PaneId(0)));
    let (failed, said) = call(&mut server, "open_pane", r#"{"direction":"down","cwd":"/tmp","name":"Snyk token"}"#);
    assert!(!failed && said.contains("pane 5"), "{said}");
    let (failed, said) = call(&mut server, "close_pane", r#"{"pane":0}"#);
    assert!(failed && said.contains("your own"), "a refusal reaches the agent in words: {said}");
    let (_, said) = call(&mut server, "open_space", "{}");
    assert!(said.contains("Claude Code"));
    // Waiting longer than a minute is a minute: its turn comes back to it.
    let (failed, said) = call(&mut server, "wait_for_exit", r#"{"pane":5,"seconds":600}"#);
    assert!(failed && said.contains("60"), "{said}");
    done(&path);
    let task = TaskId::parse("fix-auth").unwrap();
    assert_eq!(
        heard.join().unwrap(),
        [
            Request::OpenPane {
                task: task.clone(),
                caller: Some(PaneId(0)),
                down: true,
                cwd: Some("/tmp".into()),
                name: Some("Snyk token".into()),
            },
            Request::ClosePane { task: task.clone(), caller: Some(PaneId(0)), pane: PaneId(0) },
            Request::OpenSpace { task },
        ]
    );
}

#[test]
fn the_live_tools_need_the_app_and_a_pane_and_say_so() {
    let vault = Vault::new();
    let nowhere = PathBuf::from(format!("/tmp/atl-mcp-{}-none.sock", std::process::id()));
    let mut server = vault.server(Some("fix-auth")).with_app(nowhere, None);
    let (failed, said) = call(&mut server, "run", r#"{"command":"ls"}"#);
    assert!(failed && said.contains("Atelier is not running"), "{said}");
    let mut outside = vault.server(None);
    let (failed, said) = call(&mut outside, "run", r#"{"command":"ls"}"#);
    assert!(failed && said.contains("Atelier pane"), "{said}");
}

#[test]
fn every_tool_is_either_trusted_or_asks_and_none_is_both() {
    use atelier_core::connect::server::{ASKS, TRUSTED};
    let vault = Vault::new();
    let mut server = vault.server(None);
    let answer = ask(&mut server, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    let tools = answer.get("result").and_then(|r| r.get("tools")).and_then(Json::as_array).unwrap().to_vec();
    let mut names: Vec<&str> = tools.iter().filter_map(|t| t.get("name").and_then(Json::as_str)).collect();
    let mut said: Vec<&str> = TRUSTED.iter().chain(ASKS.iter()).copied().collect();
    names.sort();
    said.sort();
    assert_eq!(names, said, "connect's trust names exactly the server's tools");
}

#[test]
fn an_agent_opens_a_file_beside_its_pane() {
    use atelier_core::protocol::{Reply, Request};
    use atelier_core::space::PaneId;
    let vault = Vault::new();
    let (path, heard) = fake_app("open", vec![Ok(Reply::Said { text: "opened".into() })]);
    let mut server = vault.server(Some("fix-auth")).with_app(path.clone(), Some(PaneId(0)));
    let file = vault.0.join("boards/core/fix-auth.md");
    let (failed, said) = call(&mut server, "open_file", &format!(r#"{{"path":"{}","line":4}}"#, file.display()));
    assert!(!failed && said == "opened", "{said}");
    done(&path);
    let task = atelier_core::task::TaskId::parse("fix-auth").unwrap();
    let opened =
        Request::OpenFile { task, caller: Some(PaneId(0)), path: file.to_string_lossy().into_owned(), line: Some(4) };
    assert_eq!(heard.join().unwrap(), [opened]);
}
