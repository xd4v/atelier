//! Task files on a real disk: loading, editing in place, atomic writes.

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use common::TempDir;

use atelier_core::fs::{remove_if_unchanged, write_atomic, write_if_unchanged};
use atelier_core::task::{EditError, FileError, Task};

const TASK: &str = "---\nstatus: todo\n---\n\n# Undo for task moves\n";

#[test]
fn write_atomic_replaces_the_file_and_leaves_nothing_behind() {
    let dir = TempDir::new();
    let path = dir.file("undo-task-moves.md", "old");
    write_atomic(&path, b"new").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    assert_eq!(dir.names(), ["undo-task-moves.md"]);
}

#[test]
fn write_if_unchanged_writes_only_over_what_was_read() {
    let dir = TempDir::new();
    let path = dir.file("settings.json", "as read");
    assert!(write_if_unchanged(&path, Some("as read"), b"ours").unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "ours");
    // Someone else wrote meanwhile: theirs is kept, and the caller is told.
    fs::write(&path, "theirs").unwrap();
    assert!(!write_if_unchanged(&path, Some("ours"), b"again").unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");
    let missing = dir.0.join("missing.json");
    assert!(write_if_unchanged(&missing, None, b"new").unwrap(), "none read, none there");
    assert!(!write_if_unchanged(&missing, None, b"over").unwrap(), "one appeared");
}

#[test]
fn remove_if_unchanged_removes_only_what_was_read() {
    let dir = TempDir::new();
    let path = dir.file("atelier.ts", "ours");
    fs::write(&path, "theirs").unwrap();
    assert!(!remove_if_unchanged(&path, "ours").unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs", "kept");
    assert!(remove_if_unchanged(&path, "theirs").unwrap());
    assert!(!path.exists());
    assert!(remove_if_unchanged(&path, "gone").unwrap(), "already gone is gone");
}

#[test]
fn write_atomic_creates_a_new_file() {
    let dir = TempDir::new();
    write_atomic(&dir.0.join("new.md"), b"hello").unwrap();
    assert_eq!(fs::read_to_string(dir.0.join("new.md")).unwrap(), "hello");
}

#[cfg(unix)]
#[test]
fn write_atomic_keeps_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    let path = dir.file("t.md", "old");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    write_atomic(&path, b"new").unwrap();
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640);
}

#[test]
fn write_atomic_fails_cleanly_into_a_missing_folder() {
    let dir = TempDir::new();
    assert!(write_atomic(&dir.0.join("nope").join("t.md"), b"x").is_err());
    assert_eq!(dir.names(), Vec::<String>::new());
}

#[test]
fn load_reads_any_file_and_reports_only_one_it_cannot_open() {
    let dir = TempDir::new();
    assert_eq!(Task::load(&dir.file("ok.md", TASK)).unwrap().title(), Some("Undo for task moves"));
    let notes = Task::load(&dir.file("notes.md", "# Notes\nno frontmatter\n")).unwrap();
    assert_eq!((notes.title(), notes.status()), (Some("Notes"), None), "a task with nothing but its text");
    assert!(matches!(Task::load(&dir.0.join("missing.md")), Err(FileError::Io(_))));
}

#[test]
fn edit_file_reads_fresh_so_an_outside_change_survives() {
    let dir = TempDir::new();
    let path = dir.file("t.md", TASK);
    let stale = Task::load(&path).unwrap();
    // An agent edits the file after Atelier read it.
    fs::write(&path, TASK.replace("# Undo for task moves\n", "# Undo for task moves\n\n## Spec\nBy the agent.\n"))
        .unwrap();

    let edited = Task::edit_file(&path, |task| task.set_status("in-progress")).unwrap();
    assert_ne!(edited, stale);
    let on_disk = fs::read_to_string(&path).unwrap();
    assert_eq!(on_disk, "---\nstatus: in-progress\n---\n\n# Undo for task moves\n\n## Spec\nBy the agent.\n");
    assert_eq!(edited.to_raw(), on_disk);
}

#[test]
fn a_refused_or_empty_edit_does_not_touch_the_file() {
    let dir = TempDir::new();
    let path = dir.file("t.md", TASK);
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    fs::File::options().write(true).open(&path).unwrap().set_modified(long_ago).unwrap();
    let modified = |p: &Path| fs::metadata(p).unwrap().modified().unwrap();

    assert!(matches!(Task::edit_file(&path, |task| task.set_status("")), Err(FileError::Edit(EditError::Invalid(_)))));
    Task::edit_file(&path, |task| task.set_status("todo")).unwrap();
    assert_eq!(modified(&path), long_ago);
    assert_eq!(fs::read_to_string(&path).unwrap(), TASK);
}

#[test]
fn concurrent_edits_of_one_file_never_lose_each_other() {
    // Two writers (the app moving a card, an agent's MCP call) editing the same file at once.
    let dir = TempDir::new();
    let path = dir.file("t.md", TASK);
    let rounds = 40;
    std::thread::scope(|scope| {
        for writer in ["a", "b"] {
            let path = &path;
            scope.spawn(move || {
                for round in 0..rounds {
                    Task::edit_file(path, |task| {
                        task.set_field(&format!("{writer}{round}"), atelier_core::task::Value::Text("x".into()))
                    })
                    .unwrap();
                }
            });
        }
    });
    let task = Task::load(&path).unwrap();
    let missing: Vec<String> = ["a", "b"]
        .iter()
        .flat_map(|w| (0..rounds).map(move |r| format!("{w}{r}")))
        .filter(|key| task.field(key).is_none())
        .collect();
    assert!(missing.is_empty(), "lost edits: {missing:?}");
}
