//! The command log on a real disk: appended a line at a time, private, read from its end.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use atelier_core::command_log::{Entry, Source, append, path, read_last};
use atelier_core::space::PaneId;
use atelier_core::task::TaskId;
use common::TempDir;

fn entry(n: u64) -> Entry {
    Entry {
        at: SystemTime::UNIX_EPOCH + Duration::from_secs(n),
        pane: PaneId(0),
        source: Source::Shell,
        command: format!("echo {n}"),
        cwd: Some(PathBuf::from("/work")),
        exit: Some(0),
        duration: Duration::from_millis(n),
        sha_before: None,
        sha_after: None,
        result: None,
    }
}

#[test]
fn a_command_is_appended_as_a_line_in_a_log_only_you_can_read() {
    let dir = TempDir::new();
    let task = TaskId::parse("fix-auth").unwrap();
    let log = path(&dir.0, &task);
    append(&dir.0, &task, &entry(1)).unwrap();
    append(&dir.0, &task, &entry(2)).unwrap();
    assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 2);
    assert_eq!(fs::metadata(&log).unwrap().permissions().mode() & 0o777, 0o600);
    // Never in git, even before anything else of Atelier's is in its folder.
    assert_eq!(fs::read_to_string(dir.0.join(".atelier/.gitignore")).unwrap(), "*\n");
    assert_eq!(read_last(&log, 10).unwrap(), [entry(1), entry(2)], "oldest first");
    assert_eq!(read_last(&log, 1).unwrap(), [entry(2)]);
    assert!(read_last(&dir.0.join("none.jsonl"), 5).unwrap().is_empty(), "no log, no entries");
}

#[test]
fn the_last_lines_are_read_from_the_end_without_reading_the_whole_log() {
    let dir = TempDir::new();
    let log = dir.0.join("log.jsonl");
    // About 10 MB of entries.
    let lines: String = (0..60_000).map(|n| entry(n).to_line()).collect();
    fs::write(&log, &lines).unwrap();
    // A line cut short by a crash mid-write, and one that is not an entry: neither read.
    fs::write(&log, format!("{lines}not an entry\n{{\"ts\":\"2026")).unwrap();
    read_last(&log, 3).unwrap();
    let started = Instant::now();
    let last = read_last(&log, 3).unwrap();
    assert!(started.elapsed() < Duration::from_millis(50), "{:?} for 3 lines of 10 MB", started.elapsed());
    assert_eq!(last, [entry(59_997), entry(59_998), entry(59_999)]);
}
