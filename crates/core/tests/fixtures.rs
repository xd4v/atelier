//! The fixture corpus: task files shaped like real ones, hand-edited, odd and broken. Every valid
//! file must round-trip byte for byte and take every edit touching only its own lines; every
//! invalid one must be reported with the right line.

use std::fs;
use std::path::PathBuf;

use atelier_core::task::{Task, Value};

fn fixtures(kind: &str) -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(kind);
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), fs::read_to_string(&p).unwrap()))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no fixtures in {}", dir.display());
    files
}

fn valid() -> Vec<(String, Task, String)> {
    fixtures("valid")
        .into_iter()
        .map(|(name, raw)| {
            let task = Task::from_raw(&raw);
            (name, task, raw)
        })
        .collect()
}

/// Lines of `after` not in `before`, and lines of `before` not in `after`, by position.
fn line_changes(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let before: Vec<&str> = before.split_inclusive('\n').collect();
    let after: Vec<&str> = after.split_inclusive('\n').collect();
    let common_start = before.iter().zip(&after).take_while(|(a, b)| a == b).count();
    let common_end =
        before[common_start..].iter().rev().zip(after[common_start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let removed = before[common_start..before.len() - common_end].iter().map(|s| s.to_string()).collect();
    let added = after[common_start..after.len() - common_end].iter().map(|s| s.to_string()).collect();
    (removed, added)
}

#[test]
fn every_valid_file_round_trips_byte_for_byte() {
    for (name, task, raw) in valid() {
        assert_eq!(task.to_raw(), raw, "{name}");
    }
}

#[test]
fn a_status_change_is_one_line() {
    // Long enough to push any trailing comment right: still one line.
    for (name, mut task, raw) in valid() {
        task.set_status("waiting-on-review-from-the-team").unwrap_or_else(|e| panic!("{name}: {e}"));
        let (removed, added) = line_changes(&raw, task.to_raw());
        assert_eq!(added.len(), 1, "{name}: {added:?}");
        assert!(
            added[0].starts_with("status:") && added[0].contains("waiting-on-review-from-the-team"),
            "{name}: {added:?}"
        );
        assert!(removed.len() <= 1, "{name}: {removed:?}");
    }
}

#[test]
fn changing_a_status_back_restores_the_file() {
    // Holds while the value fits before its trailing comment; a longer one moves the comment, and
    // the file is the only memory of where it was.
    for (name, mut task, raw) in valid() {
        let Some(original) = task.status().map(str::to_string) else { continue };
        task.set_status("done").unwrap();
        task.set_status(&original).unwrap();
        assert_eq!(task.to_raw(), raw, "{name}");
    }
}

#[test]
fn new_lines_use_the_file_s_line_ending() {
    for (name, mut task, raw) in valid() {
        task.set_title("A new title").unwrap_or_else(|e| panic!("{name}: {e}"));
        task.set_field("reviewer", Value::Text("marie".into())).unwrap();
        let crlf = raw.starts_with("---\r\n") || raw.starts_with("\u{feff}---\r\n");
        let (_, added) = line_changes(&raw, task.to_raw());
        for line in added.iter().filter(|l| l.ends_with('\n')) {
            assert_eq!(line.ends_with("\r\n"), crlf, "{name}: {line:?}");
        }
    }
}

#[test]
fn a_title_edit_succeeds_and_leaves_the_frontmatter_alone() {
    for (name, task, raw) in valid() {
        let frontmatter_end = raw.match_indices("---").nth(1).map(|(i, _)| i).unwrap();
        let mut edited = task.clone();
        edited.set_title("A new title").unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(&edited.to_raw()[..frontmatter_end], &raw[..frontmatter_end], "{name}");
        assert_eq!(edited.status(), task.status(), "{name}");
    }
}

#[test]
fn every_file_atelier_once_refused_reads_as_a_task_with_what_it_can_read() {
    // (file, its status, its title): a key that does not read is ignored, the rest kept; no
    // closed block at the top is no frontmatter.
    let expected = [
        ("anchor.md", None, None),
        ("duplicate-key.md", Some("todo"), None),
        ("multi-line-string.md", None, None),
        ("nested-map.md", Some("todo"), None),
        ("never-closed.md", None, Some("Title")),
        ("no-frontmatter.md", None, Some("Just a note")),
        ("tab-indent.md", None, None),
    ];
    let files = fixtures("forgiven");
    assert_eq!(files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), expected.map(|(n, _, _)| n));
    for ((name, raw), (_, status, title)) in files.iter().zip(expected) {
        let task = Task::from_raw(raw);
        assert_eq!((task.status(), task.title()), (status, title), "{name}");
    }
}
