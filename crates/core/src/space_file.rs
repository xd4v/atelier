//! A space saved to disk (`.atelier/spaces/<task-id>.json`, decisions.md §6 Space): its panes,
//! splits and ratios, the focus, each pane's name, folder and agent session. Versioned JSON, so a
//! later change can migrate, and a file from a newer Atelier is refused rather than overwritten.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::json::Json;
use crate::space::{Axis, Layout, Node, PaneId, Preset, Split, SplitId, Tabs};
use crate::state::{self, STATE_DIR, StateFileError};
use crate::task::TaskId;

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 2;

/// An agent's session in a pane, to resume it (M3.3): what its hook said to type to bring it
/// back, filled with its session (`claude --resume 5f1c`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSession {
    /// `claude`, `pi`, ..., when its hook says.
    pub harness: Option<String>,
    pub resume: String,
    /// Its last turn was over and seen: it comes back quiet, not waiting on you.
    pub seen: bool,
}

/// What a pane keeps between launches; scrollback is never saved (size and secrets).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedPane {
    pub cwd: Option<PathBuf>,
    pub agent: Option<AgentSession>,
    /// The task's markdown, not a terminal.
    pub task_file: bool,
    /// The file reader, showing this file, not a terminal.
    pub file: Option<PathBuf>,
    /// The task's diff (revamp item 5), not a terminal.
    pub diff: bool,
    /// A markdown file, the task file's or another's, showing its preview.
    pub preview: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedSpace {
    pub layout: Layout,
    pub panes: BTreeMap<PaneId, SavedPane>,
    /// A column's layout to arrange it in when it next opens: its task landed there meanwhile.
    pub arrange: Option<Preset>,
}

impl SavedSpace {
    /// Its panes' folders and files under `from` put under `to`: whether any was.
    pub fn folder_moved(&mut self, from: &Path, to: &Path) -> bool {
        let mut moved = false;
        let paths = self.panes.values_mut().flat_map(|pane| [&mut pane.cwd, &mut pane.file]);
        for path in paths.flatten() {
            if let Ok(inside) = path.strip_prefix(from) {
                *path = to.join(inside);
                moved = true;
            }
        }
        moved
    }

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
                let mut said = vec![("resume", Json::str(&agent.resume))];
                if let Some(harness) = &agent.harness {
                    said.push(("harness", Json::str(harness)));
                }
                if agent.seen {
                    said.push(("seen", Json::Bool(true)));
                }
                fields.push(("agent".into(), Json::object(said)));
            }
            if saved.task_file {
                fields.push(("task_file".into(), Json::Bool(true)));
            }
            if let Some(file) = &saved.file {
                fields.push(("file".into(), Json::str(file.to_string_lossy())));
            }
            if saved.preview {
                fields.push(("preview".into(), Json::Bool(true)));
            }
            if saved.diff {
                fields.push(("diff".into(), Json::Bool(true)));
            }
            Json::Object(fields)
        });
        let mut fields = vec![
            ("schema", Json::Int(SCHEMA)),
            ("focused", Json::Int(self.layout.focused().0 as i64)),
            ("root", node_json(self.layout.root())),
            ("panes", Json::Array(panes.collect())),
        ];
        if let Some(preset) = self.arrange {
            fields.push(("arrange", Json::str(preset.name())));
        }
        Json::object(fields)
    }

    pub fn from_json(json: &Json) -> Result<SavedSpace, StateFileError> {
        let invalid = |why: &str| StateFileError::Invalid(format!("not a saved space: {why}"));
        let schema = json.get("schema").and_then(Json::as_i64).ok_or_else(|| invalid("no schema version"))?;
        if schema > SCHEMA {
            return Err(StateFileError::Newer(schema));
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
            // One saved before its hook said how to resume it (a session, no command) resumes
            // nothing: its pane comes back a shell.
            let agent = entry.get("agent").and_then(|agent| {
                Some(AgentSession {
                    harness: agent.get("harness").and_then(Json::as_str).map(String::from),
                    resume: agent.get("resume")?.as_str()?.to_string(),
                    seen: agent.get("seen") == Some(&Json::Bool(true)),
                })
            });
            let cwd = entry.get("cwd").and_then(Json::as_str).map(PathBuf::from);
            let task_file = entry.get("task_file") == Some(&Json::Bool(true));
            let file = entry.get("file").and_then(Json::as_str).map(PathBuf::from);
            let diff = entry.get("diff") == Some(&Json::Bool(true));
            if cwd.is_some() || agent.is_some() || task_file || file.is_some() || diff {
                // Only a file's pane previews: the task file, or a markdown file.
                let preview = (task_file || file.is_some()) && entry.get("preview") == Some(&Json::Bool(true));
                panes.insert(id, SavedPane { cwd, agent, task_file, file, diff, preview });
            }
        }
        let layout = Layout::restore(root, focused, names).map_err(|why| invalid(&why))?;
        panes.retain(|pane, _| layout.tabs().contains(pane));
        let arrange = json.get("arrange").and_then(Json::as_str).and_then(Preset::parse);
        Ok(SavedSpace { layout, panes, arrange })
    }
}

fn node_json(node: &Node) -> Json {
    match node {
        Node::Pane(pane) => Json::object([
            ("tabs", Json::Array(pane.tabs().iter().map(|tab| Json::Int(tab.0 as i64)).collect())),
            ("shown", Json::Int(pane.shown().0 as i64)),
        ]),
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
    // A pane before tabs (schema 1): one tab.
    if let Some(pane) = id("pane") {
        return Ok(Node::Pane(Tabs::one(PaneId(pane))));
    }
    if let Some(tabs) = json.get("tabs").and_then(Json::as_array) {
        let tabs: Option<Vec<PaneId>> =
            tabs.iter().map(|tab| tab.as_i64().filter(|id| *id >= 0).map(|id| PaneId(id as u64))).collect();
        let shown = id("shown").map(PaneId).ok_or("a pane that shows none of its tabs")?;
        return Tabs::new(tabs.ok_or("a tab that is not an id")?, shown)
            .map(Node::Pane)
            .ok_or_else(|| "a pane that shows a tab it does not hold".into());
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

/// Where a task's space is saved.
pub fn path(vault: &Path, task: &TaskId) -> PathBuf {
    vault.join(STATE_DIR).join(relative(task))
}

fn relative(task: &TaskId) -> PathBuf {
    Path::new("spaces").join(format!("{task}.json"))
}

/// The saved space, or `None` if there is none yet.
pub fn load(vault: &Path, task: &TaskId) -> Result<Option<SavedSpace>, StateFileError> {
    let text = match fs::read_to_string(path(vault, task)) {
        Ok(text) => text,
        // Nothing there, or a file where the state folder would be: no saved space.
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => return Ok(None),
        Err(e) => return Err(StateFileError::Io(e)),
    };
    let json = Json::parse(&text).map_err(StateFileError::Json)?;
    SavedSpace::from_json(&json).map(Some)
}

/// Saves a space atomically, creating the state folder and its `.gitignore` as needed.
pub fn save(vault: &Path, task: &TaskId, space: &SavedSpace) -> Result<(), StateFileError> {
    let path = state::prepare(vault, &relative(task)).map_err(StateFileError::Io)?;
    crate::fs::write_atomic(&path, format!("{}\n", space.to_json()).as_bytes()).map_err(StateFileError::Io)
}

/// The saved space as it reopens: every pane given a folder that is there, its saved one or
/// `fallback`; with nothing saved, one pane in `fallback`. Disk work (the file, a look at each
/// folder), so off the UI thread.
pub fn load_to_reopen(vault: &Path, task: &TaskId, fallback: &Path) -> Result<SavedSpace, StateFileError> {
    let mut space = load(vault, task)?.unwrap_or_else(fresh);
    for pane in space.layout.tabs() {
        let saved = space.panes.entry(pane).or_default();
        // The task file, the file reader and the diff show no folder.
        if !saved.task_file && saved.file.is_none() && !saved.diff {
            saved.cwd = Some(reopen_in(saved.cwd.as_deref(), Path::is_dir, fallback));
        }
    }
    Ok(space)
}

/// Asks that `task`'s space be arranged as `preset` when it next opens (its task landed in a
/// column with that layout while it was closed); a space never opened is written fresh. Disk:
/// off the UI thread.
pub fn arrange_on_open(vault: &Path, task: &TaskId, preset: Preset) -> Result<(), StateFileError> {
    let mut space = load(vault, task)?.unwrap_or_else(fresh);
    space.arrange = Some(preset);
    save(vault, task, &space)
}

/// A task's saved space, its folder moved from `from` to `to` (to another board): what its panes
/// had there, there now. A space never opened has nothing to follow. Disk: off the UI thread.
pub fn folder_moved(vault: &Path, task: &TaskId, from: &Path, to: &Path) -> Result<(), StateFileError> {
    let Some(mut space) = load(vault, task)? else { return Ok(()) };
    if space.folder_moved(from, to) {
        save(vault, task, &space)?;
    }
    Ok(())
}

/// A task's space the first time it opens: a shell, and the task file beside it.
pub fn fresh() -> SavedSpace {
    let mut layout = Layout::default();
    let task_file = layout.split(Axis::Row);
    layout.focus(PaneId(0));
    let pane = SavedPane { task_file: true, ..SavedPane::default() };
    SavedSpace { layout, panes: BTreeMap::from([(task_file, pane)]), arrange: None }
}

/// Where a pane reopens: its saved folder if it is still there, else `fallback`.
fn reopen_in(saved: Option<&Path>, exists: impl Fn(&Path) -> bool, fallback: &Path) -> PathBuf {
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
        panes.insert(
            PaneId(0),
            SavedPane {
                cwd: Some("/work/api".into()),
                agent: None,
                task_file: false,
                file: None,
                diff: false,
                preview: false,
            },
        );
        panes.insert(
            below,
            SavedPane {
                cwd: Some("/work/web".into()),
                agent: Some(AgentSession {
                    harness: Some("claude".into()),
                    resume: "CLAUDE_CONFIG_DIR=/Users/me/.claude-personal claude --resume abc123".into(),
                    seen: true,
                }),
                task_file: false,
                diff: false,
                file: None,
                preview: false,
            },
        );
        SavedSpace { layout, panes, arrange: None }
    }

    #[test]
    fn a_space_round_trips_through_json_text() {
        let space = sample();
        let text = space.to_json().to_string();
        let back = SavedSpace::from_json(&Json::parse(&text).unwrap()).unwrap();
        assert_eq!(back, space);
    }

    #[test]
    fn a_space_with_tabs_round_trips_and_one_from_before_tabs_reads_as_one_tab_a_pane() {
        let mut space = sample();
        let shell = space.layout.new_tab();
        let shown = space.layout.new_tab();
        space.layout.focus(shown);
        space.panes.insert(shell, SavedPane { cwd: Some("/work/api".into()), ..SavedPane::default() });
        let back = SavedSpace::from_json(&Json::parse(&space.to_json().to_string()).unwrap()).unwrap();
        assert_eq!(back, space);
        assert_eq!(back.layout.pane_of(shell).unwrap().tabs().len(), 3);
        // As M1.5 wrote it: every pane one tab, with its folder and agent.
        let before = r#"{"schema":1,"focused":2,"root":{"split":1,"axis":"row","ratio":0.4,"first":{"pane":0},"second":{"pane":2}},"panes":[{"id":2,"cwd":"/w"}]}"#;
        let read = SavedSpace::from_json(&Json::parse(before).unwrap()).unwrap();
        assert_eq!((read.layout.tabs(), read.layout.shown()), (vec![PaneId(0), PaneId(2)], vec![PaneId(0), PaneId(2)]));
        assert_eq!((read.layout.focused(), read.panes[&PaneId(2)].cwd.as_deref()), (PaneId(2), Some(Path::new("/w"))));
        let lost = r#"{"schema":2,"focused":0,"root":{"tabs":[0,1],"shown":5},"panes":[]}"#;
        assert!(matches!(SavedSpace::from_json(&Json::parse(lost).unwrap()), Err(StateFileError::Invalid(_))));
    }

    #[test]
    fn the_schema_version_is_written_first() {
        let text = sample().to_json().to_string();
        assert!(text.starts_with("{\"schema\":2,"), "{text}");
    }

    #[test]
    fn a_newer_file_is_refused() {
        let mut json = sample().to_json();
        if let Json::Object(fields) = &mut json {
            fields[0].1 = Json::Int(SCHEMA + 1);
        }
        assert!(matches!(SavedSpace::from_json(&json), Err(StateFileError::Newer(3))));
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
        assert!(matches!(read(twice), Err(StateFileError::Invalid(_))));
        assert!(matches!(read(r#"{"schema":1}"#), Err(StateFileError::Invalid(_))));
        assert!(matches!(read(r#"{"focused":0}"#), Err(StateFileError::Invalid(_))));
    }

    #[test]
    fn a_fresh_space_is_a_shell_and_the_task_file() {
        let space = fresh();
        let panes = space.layout.tabs();
        assert_eq!(panes.len(), 2);
        assert!(!space.panes.get(&panes[0]).is_some_and(|p| p.task_file), "a shell on the left");
        assert!(space.panes[&panes[1]].task_file, "the task file on the right");
        match space.layout.root() {
            Node::Split(split) => assert_eq!((split.axis, split.ratio), (Axis::Row, 0.5)),
            Node::Pane(_) => panic!("side by side"),
        }
    }

    #[test]
    fn the_task_file_pane_is_remembered() {
        let mut space = sample();
        let pane = space.layout.tabs()[0];
        space.panes.entry(pane).or_default().task_file = true;
        let back = SavedSpace::from_json(&Json::parse(&space.to_json().to_string()).unwrap()).unwrap();
        assert!(back.panes[&pane].task_file);
    }

    #[test]
    fn a_layout_to_arrange_on_open_is_remembered_until_done() {
        let mut space = sample();
        space.arrange = Some(Preset::Review);
        let json = space.to_json().to_string();
        assert!(json.contains(r#""arrange":"review""#), "{json}");
        assert_eq!(SavedSpace::from_json(&Json::parse(&json).unwrap()).unwrap().arrange, Some(Preset::Review));
        space.arrange = None;
        let back = SavedSpace::from_json(&Json::parse(&space.to_json().to_string()).unwrap()).unwrap();
        assert_eq!(back.arrange, None, "none said, none");
    }

    #[test]
    fn the_diff_pane_is_remembered_and_needs_no_folder() {
        let mut space = sample();
        let pane = space.layout.tabs()[0];
        space.panes.insert(pane, SavedPane { diff: true, ..SavedPane::default() });
        let back = SavedSpace::from_json(&Json::parse(&space.to_json().to_string()).unwrap()).unwrap();
        assert!(back.panes[&pane].diff);
        assert!(!back.panes.values().any(|saved| saved.diff && saved.task_file));
    }

    #[test]
    fn a_markdown_file_s_preview_is_remembered() {
        let mut space = sample();
        let pane = space.layout.tabs()[0];
        space.panes.insert(pane, SavedPane { task_file: true, preview: true, ..SavedPane::default() });
        let json = space.to_json().to_string();
        let back = SavedSpace::from_json(&Json::parse(&json).unwrap()).unwrap();
        assert!(back.panes[&pane].task_file && back.panes[&pane].preview);
        space.panes.insert(pane, SavedPane { task_file: true, ..SavedPane::default() });
        assert!(!space.to_json().to_string().contains("preview"), "editing, as by default: nothing written");
        // A markdown file's, as well.
        let notes = Some(PathBuf::from("/w/notes.md"));
        space.panes.insert(pane, SavedPane { file: notes, preview: true, ..SavedPane::default() });
        let back = SavedSpace::from_json(&Json::parse(&space.to_json().to_string()).unwrap()).unwrap();
        assert!(back.panes[&pane].preview, "a file's preview");
    }

    #[test]
    fn a_session_comes_back_by_the_command_its_hook_said_one_saved_before_by_none() {
        let back = SavedSpace::from_json(&Json::parse(&sample().to_json().to_string()).unwrap()).unwrap();
        let agent = back.panes.values().find_map(|pane| pane.agent.clone()).expect("its agent");
        assert_eq!(agent.resume, "CLAUDE_CONFIG_DIR=/Users/me/.claude-personal claude --resume abc123");
        assert_eq!(agent.harness.as_deref(), Some("claude"));
        let before = r#"{"schema":2,"focused":0,"root":{"pane":0},"panes":[{"id":0,"agent":{"harness":"claude","session":"abc"}}]}"#;
        let before = SavedSpace::from_json(&Json::parse(before).unwrap()).unwrap();
        let agent = before.panes.get(&PaneId(0)).and_then(|pane| pane.agent.clone());
        assert_eq!(agent, None, "a session with no command: its pane a shell");
    }

    #[test]
    fn the_file_reader_pane_is_remembered() {
        let mut space = sample();
        let pane = space.layout.tabs()[0];
        space.panes.entry(pane).or_default().file = Some("/work/api/src/main.rs".into());
        let back = SavedSpace::from_json(&Json::parse(&space.to_json().to_string()).unwrap()).unwrap();
        assert_eq!(back.panes[&pane].file.as_deref(), Some(Path::new("/work/api/src/main.rs")));
    }

    #[test]
    fn a_pane_reopens_where_it_was_or_falls_back() {
        let fallback = Path::new("/home/task");
        assert_eq!(reopen_in(Some(Path::new("/work/api")), |_| true, fallback), PathBuf::from("/work/api"));
        assert_eq!(reopen_in(Some(Path::new("/gone")), |_| false, fallback), PathBuf::from("/home/task"));
        assert_eq!(reopen_in(None, |_| true, fallback), PathBuf::from("/home/task"));
    }
}
