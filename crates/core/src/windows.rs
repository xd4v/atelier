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
    /// A board's done timeline (`atelier-done-timeline`).
    Done(String),
    /// The vault's `repos.yml`, edited in Atelier's own editor (Edit repos.yml), opened from the
    /// board named, which stays behind it.
    ReposFile(String),
}

impl Location {
    /// Whether it is opened from a board, its board behind it: a task's space, a board's file.
    pub fn behind_a_board(&self) -> bool {
        !matches!(self, Location::Board(_))
    }

    /// The task a space is of.
    pub fn task(&self) -> Option<&TaskId> {
        match self {
            Location::Board(_) | Location::BoardFile(_) | Location::Done(_) | Location::ReposFile(_) => None,
            Location::Space(task) => Some(task),
        }
    }
}

/// Every open window's location, front window first.
pub fn to_json(windows: &[Location]) -> Json {
    let entry = |location: &Location| match location {
        Location::Board(name) => Json::object([("board", Json::str(name))]),
        Location::Space(task) => Json::object([("space", Json::str(task.as_str()))]),
        Location::BoardFile(name) => Json::object([("board_file", Json::str(name))]),
        Location::Done(name) => Json::object([("done", Json::str(name))]),
        Location::ReposFile(name) => Json::object([("repos_file", Json::str(name))]),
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
        if let Some(name) = board("done") {
            return Some(Location::Done(name));
        }
        if let Some(name) = board("repos_file") {
            return Some(Location::ReposFile(name));
        }
        let task = |key: &str| entry.get(key).and_then(Json::as_str).and_then(|id| TaskId::parse(id).ok());
        // A sign-off or a task's changes, from before they were none (revamp items 3 and 5): its
        // task's space, where its diff is a pane.
        task("space").or_else(|| task("sign_off")).or_else(|| task("changes")).map(Location::Space)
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
            Location::Space(task),
            Location::Board("atelier".into()),
            Location::BoardFile("atelier".into()),
            Location::Done("atelier".into()),
            Location::ReposFile("atelier".into()),
        ]
    }

    #[test]
    fn a_window_left_on_a_sign_off_or_a_task_s_changes_reopens_on_its_task_s_space() {
        let saved = Json::parse(
            r#"{"schema":1,"windows":[{"sign_off":"fix-auth"},{"changes":"fix-auth","file":"a.rs"},{"changes":"fix-auth"}]}"#,
        )
        .unwrap();
        let space = Location::Space(TaskId::parse("fix-auth").unwrap());
        assert_eq!(from_json(&saved).unwrap(), [space.clone(), space.clone(), space], "the diff is a pane of it now");
    }

    #[test]
    fn locations_round_trip_in_order() {
        let text = to_json(&sample()).to_string();
        assert_eq!(
            text,
            r#"{"schema":1,"windows":[{"space":"fix-auth"},{"board":"atelier"},{"board_file":"atelier"},{"done":"atelier"},{"repos_file":"atelier"}]}"#
        );
        assert_eq!(from_json(&Json::parse(&text).unwrap()).unwrap(), sample());
    }

    #[test]
    fn unreadable_entries_are_skipped_and_newer_files_refused() {
        let read = |text: &str| from_json(&Json::parse(text).unwrap());
        let mixed = r#"{"schema":1,"windows":[{"space":".hidden"},{"view":"x"},7,{"board":"atelier"}]}"#;
        assert_eq!(read(mixed).unwrap(), vec![Location::Board("atelier".into())]);
        assert!(matches!(read(r#"{"schema":2,"windows":[]}"#), Err(StateFileError::Newer(2))));
        assert!(matches!(read(r#"{"windows":[]}"#), Err(StateFileError::Invalid(_))));
    }
}
