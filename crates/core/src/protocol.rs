//! What `atl` and the MCP server say to the running app over its socket (decisions.md §10,
//! `docs/plans/socket-and-protocol.md`): one request per connection, a line of JSON each way.
//!
//! `v` is the protocol's version. A new kind of request does not change it: an app that does not
//! know a kind answers `unknown`, and the client says to update Atelier. Unknown fields are
//! ignored both ways. Only changing what an existing field means bumps it.

use std::fmt;
use std::path::PathBuf;

use crate::agents::{Detail, Report};
use crate::json::Json;
use crate::space::PaneId;
use crate::task::TaskId;

/// The version this Atelier speaks.
pub const VERSION: i64 = 1;

/// The longest request line read, and the longest answer: past them, refused.
pub const MAX_REQUEST: usize = 1024 * 1024;
pub const MAX_RESPONSE: usize = 8 * 1024 * 1024;

/// What a client asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Is the app there? Answered `Pong`.
    Ping,
    /// An agent's state (`atl status`), from the pane it runs in, and what its hook said of it.
    /// Answered `Noted`.
    Status { task: TaskId, pane: PaneId, report: Report, detail: Detail },
    /// Runs `command` (MCP `run`): in `pane` if given, else in a new pane beside the agent's own
    /// (`caller`), named `name` if given (as ⌘R names it); shown at once when `now` (something the
    /// person types into), else once it has run `runs::SHOW_AFTER`. Answered `Pane`, at once.
    Run { task: TaskId, caller: Option<PaneId>, pane: Option<PaneId>, command: String, name: Option<String>, now: bool },
    /// Waits for what runs in `pane` to end, at most `seconds` (MCP `wait_for_exit`). Answered
    /// `Said`: how it ended, or that it goes on.
    WaitForExit { task: TaskId, pane: PaneId, seconds: u64 },
    /// A pane's last `lines` lines, scrollback included (MCP `read_pane`). Answered `Said`. No
    /// `pane`: the caller's task's other pane, or, with several, which there are.
    ReadPane { task: TaskId, caller: Option<PaneId>, pane: Option<PaneId>, lines: u64 },
    /// A shell pane beside the agent's own, right or `down`, named `name` if given (MCP
    /// `open_pane`). Answered `Pane`.
    OpenPane { task: TaskId, caller: Option<PaneId>, down: bool, cwd: Option<String>, name: Option<String> },
    /// Closes `pane`, never the agent's own (MCP `close_pane`). Answered `Said`.
    ClosePane { task: TaskId, caller: Option<PaneId>, pane: PaneId },
    /// Starts a task's space if it is not running (MCP `open_space`). Answered `Said`: its panes.
    OpenSpace { task: TaskId },
    /// Opens the file at `path` (absolute) in a tab beside `caller`, at `line` if given, the
    /// keyboard left where it was (`atl open`, MCP `open_file`). Answered `Said`.
    OpenFile { task: TaskId, caller: Option<PaneId>, path: String, line: Option<u64> },
    /// Types `text` into the pane of the task's agent that last said something, and sends it, as
    /// ⌘L does (`atl send`, from you or a column's hook). Answered `Said`: who got it.
    Send { task: TaskId, text: String },
    /// An agent wrote `path` of the vault (relative to it) through its MCP tools, from `pane` of
    /// `task`: its edit, to be committed under its name (decisions.md §12). Answered `Noted`.
    Wrote { task: TaskId, pane: PaneId, path: String },
}

/// What the app answers when it can.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Pong {
        version: String,
        pid: u32,
    },
    Noted,
    /// The pane a request opened.
    Pane {
        pane: PaneId,
    },
    /// What the app tells the agent, in words.
    Said {
        text: String,
    },
}

/// Why a request was not done, for a person to read (`atl` and the MCP server pass it on).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: Code,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// A newer protocol than this app speaks.
    Version,
    /// A kind of request this app does not know: it is older than the client.
    Unknown,
    /// Not a request: bad JSON, a missing field.
    Malformed,
    /// Longer than `MAX_REQUEST`.
    TooLong,
    /// Too many requests at once; try again.
    Busy,
    /// The request was understood and could not be done.
    Failed,
}

/// The answer: done, or refused and why.
pub type Response = Result<Reply, Refusal>;

/// A request, and the vault it comes from: its pane's `ATELIER_VAULT` (decisions.md §4 Several
/// vaults). An agent is that vault's, its task and pane that vault's; a request naming none (from
/// an `atl` before several vaults) is the one vault's when only one is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub vault: Option<PathBuf>,
    pub request: Request,
}

impl From<Request> for Sent {
    /// A request naming no vault: a ping, a request from an `atl` before several vaults.
    fn from(request: Request) -> Sent {
        Sent { vault: None, request }
    }
}

impl Sent {
    /// The line to send: the request's, its vault one more field.
    pub fn to_line(&self) -> String {
        let mut fields = self.request.fields();
        if let Some(vault) = &self.vault {
            fields.push(("vault", Json::str(vault.to_string_lossy())));
        }
        format!("{}\n", Json::object(fields))
    }

    /// What a line asks, and from which vault.
    pub fn from_line(line: &str) -> Result<Sent, Refusal> {
        let json = Request::parse(line)?;
        let vault = json.get("vault").and_then(Json::as_str).map(PathBuf::from);
        Ok(Sent { vault, request: Request::from_json(&json)? })
    }
}

impl Request {
    /// The request as a line to send, its newline included.
    pub fn to_line(&self) -> String {
        format!("{}\n", Json::object(self.fields()))
    }

    fn fields(&self) -> Vec<(&'static str, Json)> {
        let mut fields = vec![("v", Json::Int(VERSION))];
        match self {
            Request::Ping => fields.push(("kind", Json::str("ping"))),
            Request::Status { task, pane, report, detail } => {
                fields.extend([
                    ("kind", Json::str("status")),
                    ("task", Json::str(task.as_str())),
                    ("pane", Json::Int(pane.0 as i64)),
                    ("report", Json::str(report.as_str())),
                ]);
                // What was not said is not written.
                for (key, value) in detail_fields(detail) {
                    if let Some(value) = value {
                        fields.push((key, Json::str(value)));
                    }
                }
                fields.extend(detail.exit.map(|exit| ("exit", Json::Int(i64::from(exit)))));
                let duration = detail.duration_ms.and_then(|ms| i64::try_from(ms).ok());
                fields.extend(duration.map(|ms| ("duration_ms", Json::Int(ms))));
                // A turn's start, answered with its task's news: an app before it answers `noted`.
                fields.extend(detail.turn.then_some(("turn", Json::Bool(true))));
            }
            Request::Run { task, caller, pane, command, name, now } => {
                fields.extend([("kind", Json::str("run")), ("task", Json::str(task.as_str()))]);
                fields.extend(caller.map(|caller| ("caller", pane_json(caller))));
                fields.extend(pane.map(|pane| ("pane", pane_json(pane))));
                fields.push(("command", Json::str(command)));
                fields.extend(name.as_deref().map(|name| ("name", Json::str(name))));
                fields.extend(now.then_some(("now", Json::Bool(true))));
            }
            Request::WaitForExit { task, pane, seconds } => fields.extend([
                ("kind", Json::str("wait_for_exit")),
                ("task", Json::str(task.as_str())),
                ("pane", pane_json(*pane)),
                ("seconds", Json::Int(i64::try_from(*seconds).unwrap_or(i64::MAX))),
            ]),
            Request::ReadPane { task, caller, pane, lines } => {
                fields.extend([("kind", Json::str("read_pane")), ("task", Json::str(task.as_str()))]);
                fields.extend(caller.map(|caller| ("caller", pane_json(caller))));
                fields.extend(pane.map(|pane| ("pane", pane_json(pane))));
                fields.extend([("lines", Json::Int(i64::try_from(*lines).unwrap_or(i64::MAX)))]);
            }
            Request::OpenPane { task, caller, down, cwd, name } => {
                fields.extend([("kind", Json::str("open_pane")), ("task", Json::str(task.as_str()))]);
                fields.extend(caller.map(|caller| ("caller", pane_json(caller))));
                fields.push(("down", Json::Bool(*down)));
                fields.extend(cwd.as_deref().map(|cwd| ("cwd", Json::str(cwd))));
                fields.extend(name.as_deref().map(|name| ("name", Json::str(name))));
            }
            Request::ClosePane { task, caller, pane } => {
                fields.extend([("kind", Json::str("close_pane")), ("task", Json::str(task.as_str()))]);
                fields.extend(caller.map(|caller| ("caller", pane_json(caller))));
                fields.push(("pane", pane_json(*pane)));
            }
            Request::OpenSpace { task } => {
                fields.extend([("kind", Json::str("open_space")), ("task", Json::str(task.as_str()))]);
            }
            Request::Wrote { task, pane, path } => {
                fields.extend([("kind", Json::str("wrote")), ("task", Json::str(task.as_str()))]);
                fields.extend([("pane", pane_json(*pane)), ("path", Json::str(path))]);
            }
            Request::OpenFile { task, caller, path, line } => {
                fields.extend([("kind", Json::str("open_file")), ("task", Json::str(task.as_str()))]);
                fields.extend(caller.map(|caller| ("caller", pane_json(caller))));
                fields.extend([("path", Json::str(path))]);
                fields.extend(line.map(|line| ("line", Json::Int(i64::try_from(line).unwrap_or(i64::MAX)))));
            }
            Request::Send { task, text } => {
                fields.extend([("kind", Json::str("send")), ("task", Json::str(task.as_str()))]);
                fields.push(("text", Json::str(text)));
            }
        }
        fields
    }

    /// A request as read from a line; a refusal to send back if it is not one this app takes.
    pub fn from_line(line: &str) -> Result<Request, Refusal> {
        Request::from_json(&Request::parse(line)?)
    }

    /// A line as JSON, or why it is not.
    fn parse(line: &str) -> Result<Json, Refusal> {
        Json::parse(line.trim_end())
            .map_err(|e| Refusal::new(Code::Malformed, format!("not a request Atelier understands: {e}")))
    }

    fn from_json(json: &Json) -> Result<Request, Refusal> {
        let malformed = |why: &str| Refusal::new(Code::Malformed, format!("not a request Atelier understands: {why}"));
        let version = json.get("v").and_then(Json::as_i64).ok_or_else(|| malformed("no version"))?;
        if version > VERSION {
            return Err(Refusal::new(
                Code::Version,
                format!("this Atelier speaks version {VERSION} of its protocol, not {version}: update Atelier"),
            ));
        }
        let text = |key: &str| json.get(key).and_then(Json::as_str).ok_or_else(|| malformed(&format!("no {key}")));
        let task = || TaskId::parse(text("task")?).map_err(|e| malformed(&e.to_string()));
        let number = |key: &str| json.get(key).and_then(Json::as_i64).and_then(|n| u64::try_from(n).ok());
        let pane = |key: &str| number(key).map(PaneId).ok_or_else(|| malformed(&format!("no {key}")));
        match json.get("kind").and_then(Json::as_str).ok_or_else(|| malformed("no kind"))? {
            "ping" => Ok(Request::Ping),
            "run" => Ok(Request::Run {
                task: task()?,
                caller: pane("caller").ok(),
                pane: pane("pane").ok(),
                command: text("command")?.to_string(),
                name: json.get("name").and_then(Json::as_str).map(String::from),
                now: json.get("now") == Some(&Json::Bool(true)),
            }),
            "wait_for_exit" => Ok(Request::WaitForExit {
                task: task()?,
                pane: pane("pane")?,
                seconds: number("seconds").ok_or_else(|| malformed("no seconds"))?,
            }),
            "read_pane" => Ok(Request::ReadPane {
                task: task()?,
                caller: pane("caller").ok(),
                pane: match json.get("pane") {
                    None | Some(Json::Null) => None,
                    Some(_) => Some(pane("pane")?),
                },
                lines: number("lines").ok_or_else(|| malformed("no lines"))?,
            }),
            "open_pane" => Ok(Request::OpenPane {
                task: task()?,
                caller: pane("caller").ok(),
                down: json.get("down") == Some(&Json::Bool(true)),
                cwd: json.get("cwd").and_then(Json::as_str).map(String::from),
                name: json.get("name").and_then(Json::as_str).map(String::from),
            }),
            "close_pane" => Ok(Request::ClosePane { task: task()?, caller: pane("caller").ok(), pane: pane("pane")? }),
            "open_space" => Ok(Request::OpenSpace { task: task()? }),
            "open_file" => Ok(Request::OpenFile {
                task: task()?,
                caller: pane("caller").ok(),
                path: text("path")?.to_string(),
                line: number("line"),
            }),
            "send" => Ok(Request::Send { task: task()?, text: text("text")?.to_string() }),
            "wrote" => Ok(Request::Wrote { task: task()?, pane: pane("pane")?, path: text("path")?.to_string() }),
            "status" => {
                let task = TaskId::parse(text("task")?).map_err(|e| malformed(&e.to_string()))?;
                let pane = json.get("pane").and_then(Json::as_i64).and_then(|pane| u64::try_from(pane).ok());
                let pane = PaneId(pane.ok_or_else(|| malformed("no pane"))?);
                let word = text("report")?;
                let report = Report::parse(word)
                    .ok_or_else(|| malformed(&format!("`{word}` is not a state: working, waiting or done")))?;
                let said = |key: &str| json.get(key).and_then(Json::as_str).map(String::from);
                let detail = Detail {
                    harness: said("harness"),
                    session: said("session"),
                    resume: said("resume"),
                    message: said("message"),
                    command: said("command"),
                    ended: said("ended"),
                    exit: json.get("exit").and_then(Json::as_i64).and_then(|exit| i32::try_from(exit).ok()),
                    duration_ms: json.get("duration_ms").and_then(Json::as_i64).and_then(|ms| u64::try_from(ms).ok()),
                    turn: json.get("turn") == Some(&Json::Bool(true)),
                };
                Ok(Request::Status { task, pane, report, detail })
            }
            kind => Err(Refusal::new(Code::Unknown, format!("this Atelier does not know `{kind}`: update Atelier"))),
        }
    }
}

fn pane_json(pane: PaneId) -> Json {
    Json::Int(i64::try_from(pane.0).unwrap_or(i64::MAX))
}

/// A status's details by the names the protocol writes them under.
fn detail_fields(detail: &Detail) -> [(&'static str, Option<&str>); 6] {
    [
        ("harness", detail.harness.as_deref()),
        ("session", detail.session.as_deref()),
        ("resume", detail.resume.as_deref()),
        ("message", detail.message.as_deref()),
        ("command", detail.command.as_deref()),
        ("ended", detail.ended.as_deref()),
    ]
}

/// An answer as a line to send, its newline included.
pub fn response_line(response: &Response) -> String {
    let body = match response {
        Ok(Reply::Noted) => ("ok", Json::object([("kind", Json::str("noted"))])),
        Ok(Reply::Pong { version, pid }) => (
            "ok",
            Json::object([
                ("kind", Json::str("pong")),
                ("version", Json::str(version)),
                ("pid", Json::Int(i64::from(*pid))),
            ]),
        ),
        Ok(Reply::Pane { pane }) => ("ok", Json::object([("kind", Json::str("pane")), ("pane", pane_json(*pane))])),
        Ok(Reply::Said { text }) => ("ok", Json::object([("kind", Json::str("said")), ("text", Json::str(text))])),
        Err(refusal) => (
            "error",
            Json::object([("code", Json::str(refusal.code.as_str())), ("message", Json::str(&refusal.message))]),
        ),
    };
    format!("{}\n", Json::object([("v", Json::Int(VERSION)), body]))
}

/// An answer as read from a line.
pub fn response_from_line(line: &str) -> Result<Response, String> {
    let garbled = |why: &str| format!("Atelier's answer could not be read ({why}): update atl or Atelier");
    let json = Json::parse(line.trim_end()).map_err(|e| garbled(&e.to_string()))?;
    if let Some(error) = json.get("error") {
        let code = error.get("code").and_then(Json::as_str).and_then(Code::parse).ok_or_else(|| garbled("its code"))?;
        let message = error.get("message").and_then(Json::as_str).unwrap_or_default();
        return Ok(Err(Refusal::new(code, message)));
    }
    let ok = json.get("ok").ok_or_else(|| garbled("neither ok nor error"))?;
    match ok.get("kind").and_then(Json::as_str) {
        Some("pong") => {
            let version = ok.get("version").and_then(Json::as_str).ok_or_else(|| garbled("no version"))?;
            let pid = ok.get("pid").and_then(Json::as_i64).and_then(|pid| u32::try_from(pid).ok());
            Ok(Ok(Reply::Pong { version: version.to_string(), pid: pid.ok_or_else(|| garbled("no pid"))? }))
        }
        Some("noted") => Ok(Ok(Reply::Noted)),
        Some("pane") => {
            let pane = ok.get("pane").and_then(Json::as_i64).and_then(|pane| u64::try_from(pane).ok());
            Ok(Ok(Reply::Pane { pane: PaneId(pane.ok_or_else(|| garbled("no pane"))?) }))
        }
        Some("said") => {
            let text = ok.get("text").and_then(Json::as_str).ok_or_else(|| garbled("no text"))?;
            Ok(Ok(Reply::Said { text: text.to_string() }))
        }
        _ => Err(garbled("an answer of a kind it does not know")),
    }
}

impl Refusal {
    pub fn new(code: Code, message: impl Into<String>) -> Refusal {
        Refusal { code, message: message.into() }
    }

    /// Understood, and could not be done: why, in words a person (or an agent) acts on.
    pub fn failed(message: impl Into<String>) -> Refusal {
        Refusal::new(Code::Failed, message)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Code {
    fn as_str(self) -> &'static str {
        match self {
            Code::Version => "version",
            Code::Unknown => "unknown",
            Code::Malformed => "malformed",
            Code::TooLong => "too_long",
            Code::Busy => "busy",
            Code::Failed => "failed",
        }
    }

    fn parse(text: &str) -> Option<Code> {
        [Code::Version, Code::Unknown, Code::Malformed, Code::TooLong, Code::Busy, Code::Failed]
            .into_iter()
            .find(|code| code.as_str() == text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_its_vault_and_one_from_before_names_none() {
        let task = TaskId::parse("fix-auth").unwrap();
        let sent = Sent { vault: Some("/Users/me/vault".into()), request: Request::OpenSpace { task } };
        let line = sent.to_line();
        assert!(line.contains("\"vault\":\"/Users/me/vault\""), "{line}");
        assert_eq!(Sent::from_line(&line), Ok(sent));
        let before = Request::Ping.to_line();
        assert_eq!(Sent::from_line(&before), Ok(Sent { vault: None, request: Request::Ping }));
        assert_eq!(Sent { vault: None, request: Request::Ping }.to_line(), before, "nothing said, nothing written");
    }

    #[test]
    fn a_request_is_one_line_and_reads_back() {
        let line = Request::Ping.to_line();
        assert_eq!(line, "{\"v\":1,\"kind\":\"ping\"}\n");
        assert_eq!(Request::from_line(&line), Ok(Request::Ping));
    }

    #[test]
    fn the_live_tools_are_requests_that_read_back() {
        let task = || TaskId::parse("fix-auth").unwrap();
        let requests = [
            Request::Run {
                task: task(),
                caller: Some(PaneId(0)),
                pane: None,
                command: "cargo test\n# \"x\"".into(),
                name: Some("Snyk token".into()),
                now: true,
            },
            Request::Run {
                task: task(),
                caller: None,
                pane: Some(PaneId(4)),
                command: "ls".into(),
                name: None,
                now: false,
            },
            Request::WaitForExit { task: task(), pane: PaneId(3), seconds: 60 },
            Request::ReadPane { task: task(), caller: None, pane: Some(PaneId(3)), lines: 100 },
            Request::ReadPane { task: task(), caller: Some(PaneId(0)), pane: None, lines: 100 },
            Request::OpenPane {
                task: task(),
                caller: Some(PaneId(0)),
                down: true,
                cwd: Some("/tmp/a b".into()),
                name: Some("server".into()),
            },
            Request::OpenPane { task: task(), caller: None, down: false, cwd: None, name: None },
            Request::ClosePane { task: task(), caller: Some(PaneId(0)), pane: PaneId(3) },
            Request::OpenSpace { task: task() },
            Request::Wrote { task: task(), pane: PaneId(2), path: "boards/core/fix-auth.md".into() },
            Request::OpenFile {
                task: task(),
                caller: Some(PaneId(0)),
                path: "/w/docs/sitemap.md".into(),
                line: Some(12),
            },
            Request::OpenFile { task: task(), caller: None, path: "/w/a b.yml".into(), line: None },
            Request::Send { task: task(), text: "/quality-check and \"x\"\nthen more".into() },
        ];
        for request in requests {
            let line = request.to_line();
            assert_eq!(line.matches('\n').count(), 1, "{line:?}");
            assert_eq!(Request::from_line(&line), Ok(request));
        }
        let no_text = r#"{"v":1,"kind":"send","task":"fix-auth"}"#;
        assert_eq!(Request::from_line(no_text).unwrap_err().code, Code::Malformed);
        let no_pane = r#"{"v":1,"kind":"wait_for_exit","task":"fix-auth","seconds":5}"#;
        assert_eq!(Request::from_line(no_pane).unwrap_err().code, Code::Malformed);
        // A pane read may name none, never a garbled one: that is refused, not read as none.
        let garbled = r#"{"v":1,"kind":"read_pane","task":"fix-auth","pane":"x","lines":5}"#;
        assert_eq!(Request::from_line(garbled).unwrap_err().code, Code::Malformed);
        for reply in [Reply::Pane { pane: PaneId(3) }, Reply::Said { text: "ok \u{b7} exit 0\nlast".into() }] {
            assert_eq!(response_from_line(&response_line(&Ok(reply.clone()))), Ok(Ok(reply)));
        }
    }

    #[test]
    fn an_answer_is_one_line_and_reads_back() {
        let pong: Response = Ok(Reply::Pong { version: "0.1.0".into(), pid: 4242 });
        let line = response_line(&pong);
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1, "{line:?}");
        assert_eq!(response_from_line(&line), Ok(pong));

        let refused: Response = Err(Refusal::new(Code::Busy, "Atelier is busy:\ntry again"));
        let line = response_line(&refused);
        assert_eq!(line.matches('\n').count(), 1, "a message's newline is escaped: {line:?}");
        assert_eq!(response_from_line(&line), Ok(refused));
    }

    #[test]
    fn an_agent_s_status_is_a_request_and_noted_its_answer() {
        let status = Request::Status {
            task: TaskId::parse("fix-auth").unwrap(),
            pane: PaneId(3),
            report: Report::NeedsYou,
            detail: Detail::default(),
        };
        let line = status.to_line();
        assert_eq!(line, "{\"v\":1,\"kind\":\"status\",\"task\":\"fix-auth\",\"pane\":3,\"report\":\"waiting\"}\n");
        assert_eq!(Request::from_line(&line), Ok(status));
        assert_eq!(response_from_line(&response_line(&Ok(Reply::Noted))), Ok(Ok(Reply::Noted)));
        let code = |line: &str| Request::from_line(line).unwrap_err().code;
        assert_eq!(
            code("{\"v\":1,\"kind\":\"status\",\"task\":\".hidden\",\"pane\":3,\"report\":\"done\"}"),
            Code::Malformed
        );
        assert_eq!(
            code("{\"v\":1,\"kind\":\"status\",\"task\":\"a\",\"pane\":3,\"report\":\"napping\"}"),
            Code::Malformed
        );
        assert_eq!(
            code("{\"v\":1,\"kind\":\"status\",\"task\":\"a\",\"report\":\"done\"}"),
            Code::Malformed,
            "no pane"
        );
    }

    #[test]
    fn a_status_carries_what_the_agent_s_hook_said_and_only_that() {
        let task = TaskId::parse("fix-auth").unwrap();
        let detail = Detail {
            harness: Some("claude".into()),
            session: Some("5f1c".into()),
            resume: Some("claude --resume {session}".into()),
            message: Some("Claude needs your permission to use Bash".into()),
            command: Some("cargo test".into()),
            exit: Some(101),
            duration_ms: Some(72_514),
            ended: Some("cargo test".into()),
            turn: false,
        };
        let status = Request::Status { task: task.clone(), pane: PaneId(3), report: Report::Working, detail };
        assert_eq!(Request::from_line(&status.to_line()), Ok(status));
        let turn = Detail { turn: true, ..Detail::default() };
        let starts = Request::Status { task: task.clone(), pane: PaneId(3), report: Report::Working, detail: turn };
        assert!(starts.to_line().contains("\"turn\":true"), "{}", starts.to_line());
        assert_eq!(Request::from_line(&starts.to_line()), Ok(starts));
        let bare = Request::Status { task, pane: PaneId(3), report: Report::Done, detail: Detail::default() };
        assert!(!bare.to_line().contains("harness"), "nothing said, nothing written: {}", bare.to_line());
        assert!(!bare.to_line().contains("turn"), "not a turn's start, not written: {}", bare.to_line());
    }

    #[test]
    fn what_is_not_a_request_this_app_takes_is_refused_with_why() {
        let code = |line: &str| Request::from_line(line).unwrap_err().code;
        assert_eq!(code("not json"), Code::Malformed);
        assert_eq!(code("{\"kind\":\"ping\"}"), Code::Malformed, "no version");
        assert_eq!(code("{\"v\":1}"), Code::Malformed, "no kind");
        assert_eq!(code("{\"v\":2,\"kind\":\"ping\"}"), Code::Version);
        let unknown = Request::from_line("{\"v\":1,\"kind\":\"teleport\"}").unwrap_err();
        assert_eq!(unknown.code, Code::Unknown);
        assert!(unknown.message.contains("update Atelier"), "{}", unknown.message);
        assert_eq!(Request::from_line("{\"v\":1,\"kind\":\"ping\",\"later\":true}"), Ok(Request::Ping), "extra fields");
    }

    #[test]
    fn an_answer_from_a_newer_app_or_garbled_is_an_error() {
        assert!(response_from_line("{\"v\":1,\"ok\":{\"kind\":\"pong\",\"version\":\"x\"}}").is_err(), "no pid");
        assert!(response_from_line("{\"v\":1,\"ok\":{\"kind\":\"later\"}}").is_err());
        assert!(response_from_line("{\"v\":1,\"error\":{\"code\":\"new\",\"message\":\"m\"}}").is_err());
        assert!(response_from_line("garbage").is_err());
    }
}
