//! What `atl` and the MCP server say to the running app over its socket (decisions.md §10,
//! `docs/plans/socket-and-protocol.md`): one request per connection, a line of JSON each way.
//!
//! `v` is the protocol's version. A new kind of request does not change it: an app that does not
//! know a kind answers `unknown`, and the client says to update Atelier. Unknown fields are
//! ignored both ways. Only changing what an existing field means bumps it.

use std::fmt;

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
}

/// What the app answers when it can.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Pong { version: String, pid: u32 },
    Noted,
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

impl Request {
    /// The request as a line to send, its newline included.
    pub fn to_line(&self) -> String {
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
            }
        }
        format!("{}\n", Json::object(fields))
    }

    /// A request as read from a line; a refusal to send back if it is not one this app takes.
    pub fn from_line(line: &str) -> Result<Request, Refusal> {
        let malformed = |why: &str| Refusal::new(Code::Malformed, format!("not a request Atelier understands: {why}"));
        let json = Json::parse(line.trim_end()).map_err(|e| malformed(&e.to_string()))?;
        let version = json.get("v").and_then(Json::as_i64).ok_or_else(|| malformed("no version"))?;
        if version > VERSION {
            return Err(Refusal::new(
                Code::Version,
                format!("this Atelier speaks version {VERSION} of its protocol, not {version}: update Atelier"),
            ));
        }
        let text = |key: &str| json.get(key).and_then(Json::as_str).ok_or_else(|| malformed(&format!("no {key}")));
        match json.get("kind").and_then(Json::as_str).ok_or_else(|| malformed("no kind"))? {
            "ping" => Ok(Request::Ping),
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
                    profile: said("profile"),
                    message: said("message"),
                    command: said("command"),
                };
                Ok(Request::Status { task, pane, report, detail })
            }
            kind => Err(Refusal::new(Code::Unknown, format!("this Atelier does not know `{kind}`: update Atelier"))),
        }
    }
}

/// A status's details by the names the protocol writes them under.
fn detail_fields(detail: &Detail) -> [(&'static str, Option<&str>); 5] {
    [
        ("harness", detail.harness.as_deref()),
        ("session", detail.session.as_deref()),
        ("profile", detail.profile.as_deref()),
        ("message", detail.message.as_deref()),
        ("command", detail.command.as_deref()),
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
        _ => Err(garbled("an answer of a kind it does not know")),
    }
}

impl Refusal {
    pub fn new(code: Code, message: impl Into<String>) -> Refusal {
        Refusal { code, message: message.into() }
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
    fn a_request_is_one_line_and_reads_back() {
        let line = Request::Ping.to_line();
        assert_eq!(line, "{\"v\":1,\"kind\":\"ping\"}\n");
        assert_eq!(Request::from_line(&line), Ok(Request::Ping));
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
            code("{\"v\":1,\"kind\":\"status\",\"task\":\"Bad Id\",\"pane\":3,\"report\":\"done\"}"),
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
            profile: Some("/Users/me/.claude-personal".into()),
            message: Some("Claude needs your permission to use Bash".into()),
            command: Some("cargo test".into()),
        };
        let status = Request::Status { task: task.clone(), pane: PaneId(3), report: Report::Working, detail };
        assert_eq!(Request::from_line(&status.to_line()), Ok(status));
        let bare = Request::Status { task, pane: PaneId(3), report: Report::Done, detail: Detail::default() };
        assert!(!bare.to_line().contains("harness"), "nothing said, nothing written: {}", bare.to_line());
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
