//! The MCP server (decisions.md §10), a library served by `atl mcp` so there is one binary to
//! install. It speaks MCP's stdio transport, a JSON-RPC message per line, with core's own JSON
//! (no SDK: a handful of methods), and turns each tool call into the same `core::actions::Action`
//! `atl` runs: an agent and a person get the same vault and the same answers.

mod live;
mod tools;

use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;

use atelier_core::json::Json;

/// The MCP versions it speaks, newest first: what it answers with when an agent asks for one it
/// does not know. Tools work alike in each.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What the agent is told of the server when it starts: what its tools do, never a way to work
/// (David, 6 December 2026). What to write and when is the task file's to say (its template).
/// That the status is the agent's to keep true is a permission, not a way (David, 9 December
/// 2026: an agent should feel it can move its task). The part said whether agents open panes or not.
macro_rules! about_tasks {
    () => {
        "Atelier keeps tasks as markdown files on boards, one column each. Use these tools to read and \
         change them (get_task gives a task's file, update_task its fields, column and board); in an Atelier \
         pane, `task` defaults to the pane's own task. A task's status is yours to keep true: move it as \
         its work moves, without asking. A move sets off its new column's hooks (a merge, a push), and \
         its answer names them: whether they run now or wait for the person to confirm them. One that \
         fails moves the task back where it came from. How they end, and any move the person makes, \
         reach you as your next turn starts. "
    };
}

const INSTRUCTIONS: &str = concat!(
    about_tasks!(),
    "For anything that may take more than a few seconds (builds, tests, servers), use run: it runs in a \
     pane the person can see, and wait_for_exit tells you how it ended."
);

/// The same, when agents do not open panes here (Settings › Agents).
const INSTRUCTIONS_WITHOUT_PANES: &str =
    concat!(about_tasks!(), "Run commands in your own shell: the person turned off agents opening panes here.");

/// JSON-RPC's error codes.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
pub(crate) const INVALID_PARAMS: i64 = -32602;

/// The longest message it reads: far above any tool's arguments, so a runaway sender is cut off.
pub const MAX_LINE: usize = 4 * 1024 * 1024;

/// Answers each message on `input` on `output`, a line each, until `input` ends.
pub fn serve(mut input: impl BufRead, mut output: impl Write, server: &mut Server) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let answer = if line.len() > MAX_LINE && !line.ends_with(b"\n") {
            // The rest of it is dropped, and the next line read as the next message.
            input.skip_until(b'\n')?;
            Some(error(Json::Null, INVALID_REQUEST, "a message longer than Atelier reads (4 MiB)").to_string())
        } else {
            let text = String::from_utf8_lossy(&line);
            if text.trim().is_empty() {
                continue;
            }
            server.answer(&text)
        };
        if let Some(answer) = answer {
            output.write_all(answer.as_bytes())?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

/// Answers an agent's messages about the vault at `root`.
pub struct Server {
    root: PathBuf,
    /// `YYYY-MM-DD`, the day a task is created.
    today: Box<dyn Fn() -> String>,
    /// The task of the pane the agent runs in (`TASK_ID`): a tool's `task` when it names none.
    here: Option<String>,
    /// The running app, for the live tools.
    app: Option<live::App>,
    /// Whether agents open panes here (Settings › Agents): off, `run`, `open_pane` and
    /// `wait_for_exit` are not offered.
    panes: bool,
}

impl Server {
    pub fn new(root: PathBuf, today: impl Fn() -> String + 'static, here: Option<String>) -> Server {
        Server { root, today: Box::new(today), here, app: None, panes: true }
    }

    /// Agents do not open panes here (Settings › Agents): they run commands in their own shell.
    pub fn without_panes(self) -> Server {
        Server { panes: false, ..self }
    }

    /// Reaches the running app at `socket`, for the live tools, from the agent's `pane`.
    pub fn with_app(self, socket: PathBuf, pane: Option<atelier_core::space::PaneId>) -> Server {
        // Its requests name the vault it serves: the app finds the agent there (several vaults).
        let vault = self.root.clone();
        Server { app: Some(live::App { socket, pane, vault }), ..self }
    }

    /// Answers one line from the agent: the line to send back, none for a notification.
    pub fn answer(&mut self, line: &str) -> Option<String> {
        let reply = match Json::parse(line.trim()) {
            Ok(message) => self.reply(&message)?,
            Err(e) => error(Json::Null, PARSE_ERROR, &format!("not JSON: {e}")),
        };
        Some(reply.to_string())
    }

    fn reply(&mut self, message: &Json) -> Option<Json> {
        if !matches!(message, Json::Object(_)) {
            return Some(error(Json::Null, INVALID_REQUEST, "one JSON-RPC message per line, an object"));
        }
        let id = message.get("id").cloned();
        let Some(method) = message.get("method").and_then(Json::as_str) else {
            // A response to a request it never made is not answered; a request without a method is.
            let response = message.get("result").or_else(|| message.get("error")).is_some();
            return id.filter(|_| !response).map(|id| error(id, INVALID_REQUEST, "a request names its method"));
        };
        // A notification (no id): nothing to answer.
        let id = id?;
        let params = message.get("params");
        Some(match method {
            "initialize" => ok(id, hello(params, self.panes)),
            "ping" => ok(id, Json::Object(Vec::new())),
            "tools/list" => {
                // Read when asked, so a repo added meanwhile is offered; unreadable, none are.
                let known = atelier_core::repos_file::load(&self.root).map(|repos| repos.repos).unwrap_or_default();
                let known: Vec<String> = known.into_iter().map(|(repo, _)| repo).collect();
                ok(id, tools::list(&known, self.panes))
            }
            "tools/call" => {
                let today = (self.today)();
                match tools::call(params, &self.root, &today, self.here.as_deref(), self.app.as_ref(), self.panes) {
                    Ok(result) => ok(id, result),
                    Err((code, why)) => error(id, code, &why),
                }
            }
            other => error(id, METHOD_NOT_FOUND, &format!("Atelier does not do `{other}`")),
        })
    }
}

/// The answer to `initialize`: the version the agent asked for if it is one it speaks, else its
/// newest; its tools; its name; how to use it, panes or not.
fn hello(params: Option<&Json>, panes: bool) -> Json {
    let asked = params.and_then(|params| params.get("protocolVersion")).and_then(Json::as_str);
    let version = asked.filter(|asked| VERSIONS.contains(asked)).unwrap_or(VERSIONS[0]);
    Json::object([
        ("protocolVersion", Json::str(version)),
        ("capabilities", Json::object([("tools", Json::Object(Vec::new()))])),
        (
            "serverInfo",
            Json::object([("name", Json::str("atelier")), ("version", Json::str(env!("CARGO_PKG_VERSION")))]),
        ),
        ("instructions", Json::str(if panes { INSTRUCTIONS } else { INSTRUCTIONS_WITHOUT_PANES })),
    ])
}

fn ok(id: Json, result: Json) -> Json {
    Json::object([("jsonrpc", Json::str("2.0")), ("id", id), ("result", result)])
}

fn error(id: Json, code: i64, message: &str) -> Json {
    let error = Json::object([("code", Json::Int(code)), ("message", Json::str(message))]);
    Json::object([("jsonrpc", Json::str("2.0")), ("id", id), ("error", error)])
}
