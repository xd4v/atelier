//! Where each window was: a board, or a task's space (decisions.md §6 Space, restore on
//! relaunch). Relaunching reopens them; agents resume only when a space opens. Saved in
//! `.atelier/windows.json`.

use crate::json::Json;
use std::io;
use std::path::Path;

use crate::state::{self, STATE_DIR, StateFileError};
use crate::task::{TaskId, is_slug};

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// A board, by name.
    Board(String),
    /// A task's space.
    Space(TaskId),
    /// A board's `board.yml`, edited in Atelier's own editor (§6 Board, Edit board.yml…).
    BoardFile(String),
    /// A task's changes (`atelier-diff-all`), or one file of them (`atelier-diff-file`).
    Changes(TaskId, Option<String>),
}

impl Location {
    /// Whether it is opened from a board, its board behind it: a task's space or changes, a
    /// board's file.
    pub fn behind_a_board(&self) -> bool {
        !matches!(self, Location::Board(_))
    }

    /// The task a space or a task's changes are of.
    pub fn task(&self) -> Option<&TaskId> {
        match self {
            Location::Board(_) | Location::BoardFile(_) => None,
            Location::Space(task) | Location::Changes(task, _) => Some(task),
        }
    }
}

/// Every open window's location, front window first.
pub fn to_json(windows: &[Location]) -> Json {
    let entry = |location: &Location| match location {
        Location::Board(name) => Json::object([("board", Json::str(name))]),
        Location::Space(task) => Json::object([("space", Json::str(task.as_str()))]),
        Location::BoardFile(name) => Json::object([("board_file", Json::str(name))]),
        Location::Changes(task, None) => Json::object([("changes", Json::str(task.as_str()))]),
        Location::Changes(task, Some(file)) => {
            Json::object([("changes", Json::str(task.as_str())), ("file", Json::str(file))])
        }
    };
    Json::object([("schema", Json::Int(SCHEMA)), ("windows", Json::Array(windows.iter().map(entry).collect()))])
}

/// The locations read back; an entry this version cannot read is skipped, never fatal: the worst
/// case is a window that opens on the default board.
pub fn from_json(json: &Json) -> Result<Vec<Location>, StateFileError> {
    let schema = json
        .get("schema")
        .and_then(Json::as_i64)
        .ok_or_else(|| StateFileError::Invalid("not a list of windows: no schema version".into()))?;
    if schema > SCHEMA {
        return Err(StateFileError::Newer(schema));
    }
    let entry = |entry: &Json| {
        let board = |key: &str| entry.get(key).and_then(Json::as_str).filter(|name| is_slug(name)).map(String::from);
        if let Some(name) = board("board") {
            return Some(Location::Board(name));
        }
        if let Some(name) = board("board_file") {
            return Some(Location::BoardFile(name));
        }
        let task = |key: &str| entry.get(key).and_then(Json::as_str).and_then(|id| TaskId::parse(id).ok());
        let file = entry.get("file").and_then(Json::as_str).map(String::from);
        // A sign-off, from before there was none (the revamp's item 3): its task's space.
        task("space")
            .or_else(|| task("sign_off"))
            .map(Location::Space)
            .or_else(|| task("changes").map(|task| Location::Changes(task, file)))
    };
    Ok(json.get("windows").and_then(Json::as_array).unwrap_or_default().iter().filter_map(entry).collect())
}

/// The windows saved, front first; none when nothing was saved yet.
pub fn load(vault: &Path) -> Result<Vec<Location>, StateFileError> {
    let text = match std::fs::read_to_string(vault.join(STATE_DIR).join(FILE)) {
        Ok(text) => text,
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => return Ok(Vec::new()),
        Err(e) => return Err(StateFileError::Io(e)),
    };
    from_json(&Json::parse(&text).map_err(StateFileError::Json)?)
}

/// Saves every window's location, atomically.
pub fn save(vault: &Path, windows: &[Location]) -> Result<(), StateFileError> {
    let path = state::prepare(vault, Path::new(FILE)).map_err(StateFileError::Io)?;
    crate::fs::write_atomic(&path, format!("{}\n", to_json(windows)).as_bytes()).map_err(StateFileError::Io)
}

const FILE: &str = "windows.json";

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Location> {
        let task = TaskId::parse("fix-auth").unwrap();
        vec![
            Location::Space(task.clone()),
            Location::Board("atelier".into()),
            Location::BoardFile("atelier".into()),
            Location::Changes(task.clone(), None),
            Location::Changes(task, Some("crates/app/src/workspace.rs".into())),
        ]
    }

    #[test]
    fn a_window_left_on_a_sign_off_reopens_on_its_task_s_space() {
        let saved = Json::parse(r#"{"schema":1,"windows":[{"sign_off":"fix-auth"}]}"#).unwrap();
        assert_eq!(from_json(&saved).unwrap(), [Location::Space(TaskId::parse("fix-auth").unwrap())]);
    }

    #[test]
    fn locations_round_trip_in_order() {
        let text = to_json(&sample()).to_string();
        assert_eq!(
            text,
            r#"{"schema":1,"windows":[{"space":"fix-auth"},{"board":"atelier"},{"board_file":"atelier"},{"changes":"fix-auth"},{"changes":"fix-auth","file":"crates/app/src/workspace.rs"}]}"#
        );
        assert_eq!(from_json(&Json::parse(&text).unwrap()).unwrap(), sample());
    }

    #[test]
    fn unreadable_entries_are_skipped_and_newer_files_refused() {
        let read = |text: &str| from_json(&Json::parse(text).unwrap());
        let mixed = r#"{"schema":1,"windows":[{"space":"Not An Id"},{"view":"x"},7,{"board":"atelier"}]}"#;
        assert_eq!(read(mixed).unwrap(), vec![Location::Board("atelier".into())]);
        assert!(matches!(read(r#"{"schema":2,"windows":[]}"#), Err(StateFileError::Newer(2))));
        assert!(matches!(read(r#"{"windows":[]}"#), Err(StateFileError::Invalid(_))));
    }
}
