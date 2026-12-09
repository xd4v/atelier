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

#[test]
fn any_number_of_folders_are_watched_at_once_each_hearing_its_own() {
    // More than macOS lets a process open streams (about 512): a long day's file tabs, clones and
    // vaults never run out.
    let dir = TempDir::new();
    let root = dir.0.canonicalize().unwrap();
    let mut watchers = Vec::new();
    let mut heard = Vec::new();
    for n in 0..600 {
        let folder = root.join(format!("f{n}"));
        fs::create_dir_all(&folder).unwrap();
        let (send, events) = mpsc::channel();
        let watcher = Watcher::new(&folder, move |batch| {
            let _ = send.send(batch);
        });
        watchers.push(watcher.unwrap_or_else(|e| panic!("folder {n}: {e}")));
        heard.push(events);
    }
    let last = root.join("f599/plan.md");
    fs::write(&last, "# Plan\n").unwrap();
    let seen = until(&heard[599], |seen| seen.iter().any(|e| e.path == last));
    assert!(seen.iter().any(|e| e.path == last), "the last folder's watcher hears it: {seen:?}");
    std::thread::sleep(Duration::from_millis(200));
    // Each hears only what is under its own folder (its own making, replayed, may come).
    for (n, events) in heard[..599].iter().enumerate() {
        let own = root.join(format!("f{n}"));
        let strays: Vec<Event> = events.try_iter().flatten().filter(|e| !e.path.starts_with(&own)).collect();
        assert!(strays.is_empty(), "folder {n} hears another's: {strays:?}");
    }
}

#[test]
fn a_change_is_heard_while_other_folders_start_being_watched() {
    // Each new watcher replaces the stream: what the old one was still gathering is not lost.
    let dir = TempDir::new();
    let root = dir.0.canonicalize().unwrap();
    let watched = root.join("watched");
    fs::create_dir_all(&watched).unwrap();
    let (send, events) = mpsc::channel();
    let _watcher = Watcher::new(&watched, move |batch| {
        let _ = send.send(batch);
    })
    .unwrap();
    let mut others = Vec::new();
    let written: Vec<_> = (0..20).map(|n| watched.join(format!("w{n}.md"))).collect();
    for (n, file) in written.iter().enumerate() {
        fs::write(file, "x\n").unwrap();
        let other = root.join(format!("other{n}"));
        fs::create_dir_all(&other).unwrap();
        others.push(Watcher::new(&other, |_| {}).unwrap());
    }
    let seen = until(&events, |seen| written.iter().all(|file| seen.iter().any(|e| &e.path == file)));
    let missed: Vec<_> = written.iter().filter(|file| !seen.iter().any(|e| &e.path == *file)).collect();
    assert!(missed.is_empty(), "every write heard: missed {missed:?}");
}

#[test]
fn a_new_folder_hears_its_first_change_while_others_are_busy() {
    // Another folder changing all the while: its changes, told first, never hide the new one's.
    let dir = TempDir::new();
    let root = dir.0.canonicalize().unwrap();
    let busy = root.join("busy");
    fs::create_dir_all(&busy).unwrap();
    let _busy_watcher = Watcher::new(&busy, |_| {}).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer = {
        let (stop, busy) = (stop.clone(), busy.clone());
        std::thread::spawn(move || {
            let mut n = 0u64;
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                fs::write(busy.join(format!("b{}.md", n % 50)), n.to_string()).unwrap();
                n += 1;
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let mut missed = Vec::new();
    let mut keep = Vec::new();
    for n in 0..30 {
        let folder = root.join(format!("new{n}"));
        fs::create_dir_all(&folder).unwrap();
        let (send, events) = mpsc::channel();
        keep.push(
            Watcher::new(&folder, move |batch| {
                let _ = send.send(batch);
            })
            .unwrap(),
        );
        let file = folder.join("first.md");
        fs::write(&file, "x\n").unwrap();
        let seen = until(&events, |seen| seen.iter().any(|e| e.path == file));
        if !seen.iter().any(|e| e.path == file) {
            missed.push(n);
        }
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    writer.join().unwrap();
    assert!(missed.is_empty(), "new folders that missed their first change: {missed:?}");
}

#[test]
fn a_folder_hears_only_what_changes_once_it_is_watched() {
    // Found in the quality check, 9 December 2026: a new stream replays from where the last one
    // had delivered, and the new folder heard its own past as changes (a file just opened, read
    // again; a vault just opened, read again).
    let other = TempDir::new();
    let (other_tx, other_rx) = mpsc::channel();
    let _other = Watcher::new(&other.0, move |events| drop(other_tx.send(events))).unwrap();
    fs::write(other.0.join("x.md"), "x").unwrap();
    let heard = until(&other_rx, |seen| seen.iter().any(|event| event.path.ends_with("x.md")));
    assert!(!heard.is_empty(), "the stream runs");
    let dir = TempDir::new();
    fs::write(dir.0.join("before.md"), "before").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let (tx, rx) = mpsc::channel();
    let _watcher = Watcher::new(&dir.0, move |events| drop(tx.send(events))).unwrap();
    fs::write(dir.0.join("after.md"), "after").unwrap();
    let seen = until(&rx, |seen| seen.iter().any(|event| event.path.ends_with("after.md")));
    assert!(seen.iter().any(|event| event.path.ends_with("after.md")), "{seen:?}");
    assert!(!seen.iter().any(|event| event.path.ends_with("before.md")), "not its past: {seen:?}");
}
