//! The watcher on a real folder.

mod common;

use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use atelier_core::watch::{Event, Watcher};
use common::TempDir;

/// Every path reported until `done` holds, for up to five seconds.
fn until(events: &mpsc::Receiver<Vec<Event>>, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = Vec::new();
    while !done(&seen) {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(batch) => seen.extend(batch),
            Err(_) => break,
        }
    }
    seen
}

#[test]
fn writes_and_removals_under_the_folder_are_reported_until_it_is_dropped() {
    let dir = TempDir::new();
    let root = dir.0.canonicalize().unwrap();
    fs::create_dir_all(root.join("boards/b")).unwrap();
    let (send, events) = mpsc::channel();
    let watcher = Watcher::new(&dir.0, move |batch| {
        let _ = send.send(batch);
    })
    .unwrap();

    let task = root.join("boards/b/fix-auth.md");
    fs::write(&task, "# Fix auth\n").unwrap();
    let seen = until(&events, |seen| seen.iter().any(|e| e.path == task));
    assert!(seen.iter().any(|e| e.path == task), "a write: {seen:?}");

    fs::remove_file(&task).unwrap();
    let seen = until(&events, |seen| seen.iter().any(|e| e.path == task));
    assert!(seen.iter().any(|e| e.path == task), "a removal: {seen:?}");

    drop(watcher);
    while events.try_recv().is_ok() {}
    fs::write(root.join("boards/b/later.md"), "# Later\n").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(events.try_recv().is_err(), "nothing after the watcher is gone");
}

#[test]
fn a_folder_that_is_not_there_is_an_error() {
    let dir = TempDir::new();
    assert!(Watcher::new(&dir.0.join("missing"), |_| {}).is_err());
}
