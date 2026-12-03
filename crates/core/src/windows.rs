//! Where each window was: a board, or a task's space (decisions.md §6 Space, restore on
//! relaunch). Relaunching reopens them; agents resume only when a space opens. Saved in
//! `.atelier/windows.json` once the app opens boards (M2.1).

use crate::json::Json;
use crate::space_file::SpaceFileError;
use crate::task::{TaskId, is_slug};

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// A board, by name.
    Board(String),
    /// A task's space.
    Space(TaskId),
}

/// Every open window's location, front window first.
pub fn to_json(windows: &[Location]) -> Json {
    let entry = |location: &Location| match location {
        Location::Board(name) => Json::object([("board", Json::str(name))]),
        Location::Space(task) => Json::object([("space", Json::str(task.as_str()))]),
    };
    Json::object([("schema", Json::Int(SCHEMA)), ("windows", Json::Array(windows.iter().map(entry).collect()))])
}

/// The locations read back; an entry this version cannot read is skipped, never fatal: the worst
/// case is a window that opens on the default board.
pub fn from_json(json: &Json) -> Result<Vec<Location>, SpaceFileError> {
    let schema = json
        .get("schema")
        .and_then(Json::as_i64)
        .ok_or_else(|| SpaceFileError::Invalid("not a list of windows: no schema version".into()))?;
    if schema > SCHEMA {
        return Err(SpaceFileError::Newer(schema));
    }
    let entry = |entry: &Json| {
        if let Some(name) = entry.get("board").and_then(Json::as_str).filter(|name| is_slug(name)) {
            return Some(Location::Board(name.to_string()));
        }
        entry.get("space").and_then(Json::as_str).and_then(|id| TaskId::parse(id).ok()).map(Location::Space)
    };
    Ok(json.get("windows").and_then(Json::as_array).unwrap_or_default().iter().filter_map(entry).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Location> {
        vec![Location::Space(TaskId::parse("fix-auth").unwrap()), Location::Board("atelier".into())]
    }

    #[test]
    fn locations_round_trip_in_order() {
        let text = to_json(&sample()).to_string();
        assert_eq!(text, r#"{"schema":1,"windows":[{"space":"fix-auth"},{"board":"atelier"}]}"#);
        assert_eq!(from_json(&Json::parse(&text).unwrap()).unwrap(), sample());
    }

    #[test]
    fn unreadable_entries_are_skipped_and_newer_files_refused() {
        let read = |text: &str| from_json(&Json::parse(text).unwrap());
        let mixed = r#"{"schema":1,"windows":[{"space":"Not An Id"},{"view":"x"},7,{"board":"atelier"}]}"#;
        assert_eq!(read(mixed).unwrap(), vec![Location::Board("atelier".into())]);
        assert!(matches!(read(r#"{"schema":2,"windows":[]}"#), Err(SpaceFileError::Newer(2))));
        assert!(matches!(read(r#"{"windows":[]}"#), Err(SpaceFileError::Invalid(_))));
    }
}
