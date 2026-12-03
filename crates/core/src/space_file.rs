//! A space saved to disk (`.atelier/spaces/<task-id>.json`, decisions.md §6 Space): its panes,
//! splits and ratios, the focus, each pane's name, folder and agent session. Versioned JSON, so a
//! later change can migrate, and a file from a newer Atelier is refused rather than overwritten.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use crate::json::{Json, JsonError};
use crate::space::{Axis, Layout, Node, PaneId, Split, SplitId};
use crate::task::TaskId;

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 1;

/// An agent's session in a pane, to resume it (M3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSession {
    /// `claude`, `pi`, ...
    pub harness: String,
    pub session: String,
}

/// What a pane keeps between launches; scrollback is never saved (size and secrets).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedPane {
    pub cwd: Option<PathBuf>,
    pub agent: Option<AgentSession>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedSpace {
    pub layout: Layout,
    pub panes: BTreeMap<PaneId, SavedPane>,
}

#[derive(Debug)]
pub enum SpaceFileError {
    Io(std::io::Error),
    Json(JsonError),
    /// Written by a newer Atelier: left as it is.
    Newer(i64),
    Invalid(String),
}

impl fmt::Display for SpaceFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpaceFileError::Io(e) => write!(f, "{e}"),
            SpaceFileError::Json(e) => write!(f, "{e}"),
            SpaceFileError::Newer(schema) => {
                write!(f, "saved by a newer Atelier (version {schema}, this one reads up to {SCHEMA})")
            }
            SpaceFileError::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for SpaceFileError {}

impl SavedSpace {
    pub fn to_json(&self) -> Json {
        let ids: BTreeSet<PaneId> = self.panes.keys().chain(self.layout.names().keys()).copied().collect();
        let panes = ids.into_iter().map(|pane| {
            let saved = self.panes.get(&pane).cloned().unwrap_or_default();
            let mut fields = vec![("id".to_string(), Json::Int(pane.0 as i64))];
            if let Some(name) = self.layout.name(pane) {
                fields.push(("name".into(), Json::str(name)));
            }
            if let Some(cwd) = &saved.cwd {
                fields.push(("cwd".into(), Json::str(cwd.to_string_lossy())));
            }
            if let Some(agent) = &saved.agent {
                let agent =
                    Json::object([("harness", Json::str(&agent.harness)), ("session", Json::str(&agent.session))]);
                fields.push(("agent".into(), agent));
            }
            Json::Object(fields)
        });
        Json::object([
            ("schema", Json::Int(SCHEMA)),
            ("focused", Json::Int(self.layout.focused().0 as i64)),
            ("root", node_json(self.layout.root())),
            ("panes", Json::Array(panes.collect())),
        ])
    }

    pub fn from_json(json: &Json) -> Result<SavedSpace, SpaceFileError> {
        let invalid = |why: &str| SpaceFileError::Invalid(format!("not a saved space: {why}"));
        let schema = json.get("schema").and_then(Json::as_i64).ok_or_else(|| invalid("no schema version"))?;
        if schema > SCHEMA {
            return Err(SpaceFileError::Newer(schema));
        }
        let root = node(json.get("root").ok_or_else(|| invalid("no panes"))?).map_err(|why| invalid(&why))?;
        let focused = PaneId(json.get("focused").and_then(Json::as_i64).ok_or_else(|| invalid("no focus"))? as u64);
        let mut names = BTreeMap::new();
        let mut panes = BTreeMap::new();
        for entry in json.get("panes").and_then(Json::as_array).unwrap_or_default() {
            let id =
                PaneId(entry.get("id").and_then(Json::as_i64).ok_or_else(|| invalid("a pane without an id"))? as u64);
            if let Some(name) = entry.get("name").and_then(Json::as_str) {
                names.insert(id, name.to_string());
            }
            let agent = entry.get("agent").and_then(|agent| {
                Some(AgentSession {
                    harness: agent.get("harness")?.as_str()?.to_string(),
                    session: agent.get("session")?.as_str()?.to_string(),
                })
            });
            let cwd = entry.get("cwd").and_then(Json::as_str).map(PathBuf::from);
            if cwd.is_some() || agent.is_some() {
                panes.insert(id, SavedPane { cwd, agent });
            }
        }
        let layout = Layout::restore(root, focused, names).map_err(|why| invalid(&why))?;
        panes.retain(|pane, _| layout.panes().contains(pane));
        Ok(SavedSpace { layout, panes })
    }
}

fn node_json(node: &Node) -> Json {
    match node {
        Node::Pane(pane) => Json::object([("pane", Json::Int(pane.0 as i64))]),
        Node::Split(split) => Json::object([
            ("split", Json::Int(split.id.0 as i64)),
            (
                "axis",
                Json::str(match split.axis {
                    Axis::Row => "row",
                    Axis::Column => "column",
                }),
            ),
            ("ratio", Json::Float(f64::from(split.ratio))),
            ("first", node_json(&split.first)),
            ("second", node_json(&split.second)),
        ]),
    }
}

fn node(json: &Json) -> Result<Node, String> {
    let id = |key: &str| json.get(key).and_then(Json::as_i64).filter(|id| *id >= 0).map(|id| id as u64);
    if let Some(pane) = id("pane") {
        return Ok(Node::Pane(PaneId(pane)));
    }
    let split = id("split").ok_or("a node that is neither a pane nor a split")?;
    let axis = match json.get("axis").and_then(Json::as_str) {
        Some("row") => Axis::Row,
        Some("column") => Axis::Column,
        _ => return Err("a split without an axis".into()),
    };
    let ratio = json.get("ratio").and_then(Json::as_f64).ok_or("a split without a ratio")? as f32;
    let first = node(json.get("first").ok_or("a split without its first side")?)?;
    let second = node(json.get("second").ok_or("a split without its second side")?)?;
    Ok(Node::Split(Split { id: SplitId(split), axis, ratio, first: Box::new(first), second: Box::new(second) }))
}

/// The vault's folder of derived, per-machine state (§3): never synced, and ignoring itself in git
/// whatever the vault's own `.gitignore` says.
pub const STATE_DIR: &str = ".atelier";

/// Where a space is saved: its task's id, or `_untitled` (not a valid id, so it never clashes)
/// for the space Atelier opens before tasks do (M2.3).
pub fn path(vault: &Path, task: Option<&TaskId>) -> PathBuf {
    let name = task.map_or("_untitled", TaskId::as_str);
    vault.join(STATE_DIR).join("spaces").join(format!("{name}.json"))
}

/// The saved space, or `None` if there is none yet.
pub fn load(vault: &Path, task: Option<&TaskId>) -> Result<Option<SavedSpace>, SpaceFileError> {
    let text = match fs::read_to_string(path(vault, task)) {
        Ok(text) => text,
        // Nothing there, or a file where the state folder would be: no saved space.
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => return Ok(None),
        Err(e) => return Err(SpaceFileError::Io(e)),
    };
    let json = Json::parse(&text).map_err(SpaceFileError::Json)?;
    SavedSpace::from_json(&json).map(Some)
}

/// Saves a space atomically, creating the state folder and its `.gitignore` as needed.
pub fn save(vault: &Path, task: Option<&TaskId>, space: &SavedSpace) -> Result<(), SpaceFileError> {
    let path = path(vault, task);
    fs::create_dir_all(path.parent().expect("a space file is in a folder")).map_err(SpaceFileError::Io)?;
    match crate::fs::write_new(&vault.join(STATE_DIR).join(".gitignore"), b"*\n") {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(SpaceFileError::Io(e)),
        _ => {}
    }
    crate::fs::write_atomic(&path, format!("{}\n", space.to_json()).as_bytes()).map_err(SpaceFileError::Io)
}

/// Where a pane reopens: its saved folder if it is still there, else `fallback`.
pub fn reopen_in(saved: Option<&Path>, exists: impl Fn(&Path) -> bool, fallback: &Path) -> PathBuf {
    saved.filter(|path| exists(path)).unwrap_or(fallback).to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two panes side by side, the right one split down; names, folders and an agent.
    fn sample() -> SavedSpace {
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        let below = layout.split(Axis::Column);
        if let Node::Split(root) = layout.root() {
            let id = root.id;
            layout.set_ratio(id, 0.3);
        }
        layout.rename(right, "server");
        layout.focus(right);
        let mut panes = BTreeMap::new();
        panes.insert(PaneId(0), SavedPane { cwd: Some("/work/api".into()), agent: None });
        panes.insert(
            below,
            SavedPane {
                cwd: Some("/work/web".into()),
                agent: Some(AgentSession { harness: "claude".into(), session: "abc123".into() }),
            },
        );
        SavedSpace { layout, panes }
    }

    #[test]
    fn a_space_round_trips_through_json_text() {
        let space = sample();
        let text = space.to_json().to_string();
        let back = SavedSpace::from_json(&Json::parse(&text).unwrap()).unwrap();
        assert_eq!(back, space);
    }

    #[test]
    fn the_schema_version_is_written_first() {
        let text = sample().to_json().to_string();
        assert!(text.starts_with("{\"schema\":1,"), "{text}");
    }

    #[test]
    fn a_newer_file_is_refused() {
        let mut json = sample().to_json();
        if let Json::Object(fields) = &mut json {
            fields[0].1 = Json::Int(SCHEMA + 1);
        }
        assert!(matches!(SavedSpace::from_json(&json), Err(SpaceFileError::Newer(2))));
    }

    #[test]
    fn what_can_be_repaired_is_and_what_cannot_is_refused() {
        let read = |text: &str| SavedSpace::from_json(&Json::parse(text).unwrap());
        let split = |ratio: f64| {
            format!(
                r#"{{"schema":1,"focused":9,"root":{{"split":1,"axis":"row","ratio":{ratio},"first":{{"pane":0}},"second":{{"pane":2}}}},"panes":[]}}"#
            )
        };
        let space = read(&split(3.0)).unwrap();
        assert_eq!(space.layout.focused(), PaneId(0), "a missing focus moves to the first pane");
        match space.layout.root() {
            Node::Split(root) => assert_eq!(root.ratio, 1.0 - crate::space::MIN_RATIO),
            Node::Pane(_) => panic!("a split"),
        }
        let twice = r#"{"schema":1,"focused":0,"root":{"split":1,"axis":"row","ratio":0.5,"first":{"pane":0},"second":{"pane":0}},"panes":[]}"#;
        assert!(matches!(read(twice), Err(SpaceFileError::Invalid(_))));
        assert!(matches!(read(r#"{"schema":1}"#), Err(SpaceFileError::Invalid(_))));
        assert!(matches!(read(r#"{"focused":0}"#), Err(SpaceFileError::Invalid(_))));
    }

    #[test]
    fn a_pane_reopens_where_it_was_or_falls_back() {
        let fallback = Path::new("/home/task");
        assert_eq!(reopen_in(Some(Path::new("/work/api")), |_| true, fallback), PathBuf::from("/work/api"));
        assert_eq!(reopen_in(Some(Path::new("/gone")), |_| false, fallback), PathBuf::from("/home/task"));
        assert_eq!(reopen_in(None, |_| true, fallback), PathBuf::from("/home/task"));
    }
}
