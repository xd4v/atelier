//! The fixture corpus: task files shaped like real ones, hand-edited, odd and broken. Every valid
//! file must round-trip byte for byte and take every edit touching only its own lines; every
//! invalid one must be reported with the right line.

use std::fs;
use std::path::PathBuf;

use atelier_core::task::{EditError, Section, Task, Value};

type Edit = Box<dyn Fn(&mut Task) -> Result<(), EditError>>;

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
            let task = Task::from_raw(&raw).unwrap_or_else(|e| panic!("{name}: {e}"));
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
        task.append_decision("2026-12-02", "kept").unwrap_or_else(|e| panic!("{name}: {e}"));
        task.set_field("assignee", Value::Text("marie".into())).unwrap();
        let crlf = raw.starts_with("---\r\n") || raw.starts_with("\u{feff}---\r\n");
        let (_, added) = line_changes(&raw, task.to_raw());
        for line in added.iter().filter(|l| l.ends_with('\n')) {
            assert_eq!(line.ends_with("\r\n"), crlf, "{name}: {line:?}");
        }
    }
}

#[test]
fn every_body_edit_succeeds_and_leaves_the_frontmatter_alone() {
    for (name, task, raw) in valid() {
        let frontmatter_end = raw.match_indices("---").nth(1).map(|(i, _)| i).unwrap();
        let edits: [(&str, Edit); 4] = [
            ("decision", Box::new(|t| t.append_decision("2026-12-02", "a new decision"))),
            ("commands", Box::new(|t| t.write_section(Section::Commands, "- `cargo test` · ok · 43 passed"))),
            ("work log", Box::new(|t| t.write_section(Section::WorkLog, "Did the thing."))),
            ("title", Box::new(|t| t.set_title("A new title"))),
        ];
        for (what, edit) in edits {
            let mut edited = task.clone();
            edit(&mut edited).unwrap_or_else(|e| panic!("{name}, {what}: {e}"));
            assert_eq!(&edited.to_raw()[..frontmatter_end], &raw[..frontmatter_end], "{name}, {what}");
            assert_eq!(edited.status(), task.status(), "{name}, {what}");
        }
    }
}

#[test]
fn every_invalid_file_is_reported_on_the_right_line() {
    let expected = [
        ("anchor.md", 2),
        ("duplicate-key.md", 4),
        ("multi-line-string.md", 2),
        ("nested-map.md", 4),
        ("never-closed.md", 1),
        ("no-frontmatter.md", 1),
        ("tab-indent.md", 3),
    ];
    let files = fixtures("invalid");
    assert_eq!(files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), expected.map(|(n, _)| n));
    for ((name, raw), (_, line)) in files.iter().zip(expected) {
        let error = Task::from_raw(raw).expect_err(name);
        assert_eq!(error.line, line, "{name}: {error}");
    }
}
