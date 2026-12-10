//! The tools an agent can call: each one an `Action` on the vault, its answer the JSON `atl --json`
//! gives.

use std::path::Path;

use atelier_core::actions::{self, Action, Change};
use atelier_core::json::Json;
use atelier_core::task::Value;

use crate::INVALID_PARAMS;
use crate::live::{self, App};

/// A tool: its name, what it does, and what it takes (name, JSON type, what it is, required).
pub(crate) struct Tool {
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    pub(crate) takes: &'static [(&'static str, &'static str, &'static str, bool)],
}

/// The task a tool acts on: in an Atelier pane, the pane's own when none is named.
pub(crate) const TASK: (&str, &str, &str, bool) =
    ("task", "string", "The task's id (`fix-auth`) or board/id; defaults to this Atelier pane's task.", false);

const TOOLS: [Tool; 6] = [
    Tool { name: "list_boards", description: "The boards, their columns and how many tasks each holds.", takes: &[] },
    Tool {
        name: "create_board",
        description: "Creates a board.",
        takes: &[
            ("name", "string", "Its name, a slug (`web`).", true),
            ("columns", "array", "Its columns in order; todo, ongoing, review, done if omitted.", false),
        ],
    },
    Tool {
        name: "list_tasks",
        description: "The tasks of every board, or of one, by column.",
        takes: &[("board", "string", "Only this board.", false), ("status", "string", "Only this column.", false)],
    },
    Tool {
        name: "get_task",
        description: "A task: its file's path, its fields, and each section of its file by its heading.",
        takes: &[TASK],
    },
    Tool {
        name: "create_task",
        description: "Creates a task on a board. Set its repos to those the work happens in: opening it makes their \
                      copies, on its branch task/<id>, so give it an id that names the work (made from the title \
                      if omitted).",
        takes: &[
            ("board", "string", "Its board.", true),
            (
                "title",
                "string",
                "What it is, concise but precise: 40 characters at most, or it is cut where it shows.",
                true,
            ),
            ("spec", "string", "What it asks, in markdown.", false),
            (
                "repos",
                "array",
                "The repos it works in, by address (github.com/owner/name); those of the task you work in if \
                 omitted.",
                // The vault's repos are added to this when listed (`list`).
                false,
            ),
            ("status", "string", "Its column; the board's first if omitted.", false),
            ("id", "string", "Its id, a slug; made from the title if omitted.", false),
        ],
    },
    Tool {
        name: "update_task",
        description: "Changes a task in one write: its title, fields, status, board. Its status is yours to \
                      move as its work moves.",
        takes: &[
            TASK,
            ("status", "string", "Its new column.", false),
            (
                "board",
                "string",
                "Its new board: its file, copies, branch and agents go with it; it keeps its column if the board \
                 has one of that name, else lands in its first.",
                false,
            ),
            ("title", "string", "Its new title, concise but precise: 40 characters at most.", false),
            ("fields", "object", "Front matter fields to set: a string, or a list of strings.", false),
        ],
    },
];

/// Every tool: the vault's, then the live ones, which need the app.
fn every() -> impl Iterator<Item = &'static Tool> {
    TOOLS.iter().chain(live::TOOLS.iter())
}

/// Every tool, with what it takes; a task's `repos` with the vault's `known` ones, to pick from.
pub(crate) fn list(known: &[String], panes: bool) -> Json {
    let offered = every().filter(|tool| panes || !live::PANES.contains(&tool.name));
    let tools = offered.map(|tool| {
        let properties = tool.takes.iter().map(|(name, kind, description, _)| {
            let description = match (tool.name, *name, known) {
                ("create_task", "repos", [_, ..]) => format!("{description} This vault's: {}.", known.join(", ")),
                _ => description.to_string(),
            };
            let mut schema = vec![("type", Json::str(*kind)), ("description", Json::str(description))];
            if *kind == "array" {
                schema.push(("items", Json::object([("type", Json::str("string"))])));
            }
            (*name, Json::object(schema))
        });
        let required = tool.takes.iter().filter(|taken| taken.3).map(|taken| taken.0);
        Json::object([
            ("name", Json::str(tool.name)),
            ("description", Json::str(tool.description)),
            (
                "inputSchema",
                Json::object([
                    ("type", Json::str("object")),
                    ("properties", Json::object(properties)),
                    ("required", Json::strs(required)),
                ]),
            ),
        ])
    });
    Json::object([("tools", Json::Array(tools.collect()))])
}

/// Calls a tool: its result (a failure the agent can act on is a result too, `isError`), or a
/// JSON-RPC error for a tool that does not exist.
pub(crate) fn call(
    params: Option<&Json>,
    root: &Path,
    today: &str,
    here: Option<&str>,
    app: Option<&App>,
    panes: bool,
) -> Result<Json, (i64, String)> {
    let name = params.and_then(|params| params.get("name")).and_then(Json::as_str).unwrap_or_default();
    if !panes && live::PANES.contains(&name) {
        return Err((INVALID_PARAMS, format!("`{name}` is off: {}", atelier_core::settings::PANES_OFF)));
    }
    let Some(tool) = every().find(|tool| tool.name == name) else {
        return Err((INVALID_PARAMS, format!("no tool `{name}`")));
    };
    let empty = Json::Object(Vec::new());
    let arguments = params.and_then(|params| params.get("arguments")).unwrap_or(&empty);
    let done = taken(tool, arguments).and_then(|()| match live::TOOLS.iter().any(|live| live.name == name) {
        true => live::call(name, arguments, here, app).map(|said| (said, None)),
        false => {
            action(name, arguments, here).and_then(|action| actions::perform(root, action, true, today)).map(|done| {
                if let Some(wrote) = &done.wrote {
                    crate::live::wrote(app, here, root, wrote);
                }
                (done.out, done.problems)
            })
        }
    });
    Ok(match done {
        Ok((out, problems)) => {
            let mut content = vec![text(out.trim_end())];
            content.extend(problems.map(|problems| text(problems.trim_end())));
            Json::object([("content", Json::Array(content)), ("isError", Json::Bool(false))])
        }
        Err(why) => Json::object([("content", Json::Array(vec![text(&why)])), ("isError", Json::Bool(true))]),
    })
}

fn text(text: &str) -> Json {
    Json::object([("type", Json::str("text")), ("text", Json::str(text))])
}

/// Whether every argument is one `tool` takes: a misspelt one is refused, never dropped, or the
/// agent would think it was done.
fn taken(tool: &Tool, arguments: &Json) -> Result<(), String> {
    let Json::Object(given) = arguments else { return Err("arguments are an object".into()) };
    let takes: Vec<&str> = tool.takes.iter().map(|taken| taken.0).collect();
    match given.iter().find(|(key, _)| !takes.contains(&key.as_str())) {
        Some((key, _)) if takes.is_empty() => Err(format!("`{key}`: {} takes nothing", tool.name)),
        Some((key, _)) => Err(format!("`{key}` is not something {} takes: {}", tool.name, takes.join(", "))),
        None => Ok(()),
    }
}

/// A text argument: `None` if not given (or null), refused if given as anything but a string.
pub(crate) fn arg(arguments: &Json, key: &str) -> Result<Option<String>, String> {
    match arguments.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Str(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("`{key}` is a string")),
    }
}

/// The action a tool call asks for, or why it cannot be one.
fn action(name: &str, arguments: &Json, here: Option<&str>) -> Result<Action, String> {
    let optional = |key: &str| arg(arguments, key);
    let required = |key: &str| optional(key)?.ok_or_else(|| format!("`{key}` is required"));
    let task = || {
        optional("task")?
            .or_else(|| here.map(String::from))
            .ok_or_else(|| "name the `task`: outside an Atelier pane there is none of its own".to_string())
    };
    match name {
        "list_boards" => Ok(Action::BoardList),
        "create_board" => {
            let columns = match arguments.get("columns") {
                None => None,
                Some(columns) => Some(strings(columns).ok_or("`columns` is a list of strings")?),
            };
            Ok(Action::BoardNew { name: required("name")?, columns })
        }
        "list_tasks" => Ok(Action::TaskList { board: optional("board")?, status: optional("status")? }),
        "get_task" => Ok(Action::TaskShow { task: Some(task()?) }),
        "create_task" => Ok(Action::TaskNew {
            board: required("board")?,
            title: required("title")?,
            status: optional("status")?,
            id: optional("id")?,
            spec: optional("spec")?,
            repos: match arguments.get("repos") {
                None | Some(Json::Null) => None,
                Some(repos) => Some(strings(repos).ok_or("`repos` is a list of strings")?),
            },
            from: here.map(String::from),
        }),
        "update_task" => update(arguments, task()?),
        _ => unreachable!("checked against TOOLS"),
    }
}

/// `update_task`: its changes in one write.
fn update(arguments: &Json, task: String) -> Result<Action, String> {
    let mut edits = Vec::new();
    if let Some(title) = arg(arguments, "title")? {
        edits.push(Change::Title(title));
    }
    if let Some(fields) = arguments.get("fields") {
        let Json::Object(fields) = fields else { return Err("`fields` is an object of fields to set".into()) };
        for (key, value) in fields {
            let value = match value {
                Json::Str(text) => Value::Text(text.clone()),
                list => Value::List(strings(list).ok_or_else(|| format!("`{key}` is a string or a list of strings"))?),
            };
            edits.push(Change::Field(key.clone(), value));
        }
    }
    if let Some(status) = arg(arguments, "status")? {
        edits.push(Change::Field("status".into(), Value::Text(status)));
    }
    let board = arg(arguments, "board")?;
    if edits.is_empty() && board.is_none() {
        return Err("nothing to update: give a status, title, fields or board".into());
    }
    Ok(Action::TaskEdit { task, edits, board })
}

fn strings(list: &Json) -> Option<Vec<String>> {
    list.as_array()?.iter().map(|item| item.as_str().map(String::from)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_is_told_how_long_a_title_reads_whole() {
        let most = format!("{} characters at most", atelier_core::output::TITLE_MOST);
        for name in ["create_task", "update_task"] {
            let tool = TOOLS.iter().find(|tool| tool.name == name).unwrap();
            let title = tool.takes.iter().find(|(key, ..)| *key == "title").unwrap();
            assert!(title.2.contains(&most), "{name}: {}", title.2);
        }
    }
}
