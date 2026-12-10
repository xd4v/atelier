//! A vault on a real disk: loading every board in parallel, and what it skips or reports.

mod common;

use std::fs;

use atelier_core::vault::{Change, Vault, is_vault};
use common::TempDir;

const TASK: &str = "---\nstatus: todo\n---\n\n# A task\n";

#[test]
fn loads_every_board_including_empty_ones() {
    let dir = TempDir::new();
    dir.file("boards/core/board.yml", "columns: [todo, done]\n");
    dir.file("boards/core/undo-task-moves.md", TASK);
    dir.file("boards/core/drag-cards.md", TASK);
    dir.file("boards/website/landing-page.md", TASK);
    fs::create_dir_all(dir.0.join("boards/empty")).unwrap();

    let vault = Vault::load(&dir.0).unwrap();
    let boards: Vec<_> = vault.boards().map(|b| (b.name().to_string(), b.tasks().count())).collect();
    assert_eq!(boards, [("core".into(), 2), ("empty".into(), 0), ("website".into(), 1)]);
    assert_eq!(vault.board("core").unwrap().config().columns, ["todo", "done"]);
}

#[test]
fn loading_from_disk_matches_building_from_the_same_files() {
    let files = [
        ("boards/a/board.yml", "columns: [x, y]\n"),
        ("boards/a/one.md", TASK),
        ("boards/a/broken.md", "nope\n"),
        ("boards/b/one.md", TASK),
        ("boards/b/notes.txt", "skip"),
    ];
    let dir = TempDir::new();
    for (path, contents) in files {
        dir.file(path, contents);
    }
    // The same files, each with the time the disk gives it.
    let mut expected = Vault::default();
    for (path, contents) in files {
        let modified = fs::metadata(dir.0.join(path)).unwrap().modified().ok();
        expected.apply(Change::Written { path: path.into(), contents: contents.into(), modified });
    }
    assert_eq!(Vault::load(&dir.0).unwrap(), expected);
}

#[test]
fn an_unreadable_file_is_a_problem_not_a_failure() {
    let dir = TempDir::new();
    dir.file("boards/b/fine.md", TASK);
    fs::write(dir.0.join("boards/b/binary.md"), [0xff, 0xfe, 0x00]).unwrap();
    fs::create_dir_all(dir.0.join("boards/b/sub")).unwrap();
    dir.file("boards/b/sub/deep.md", TASK);

    let vault = Vault::load(&dir.0).unwrap();
    assert_eq!(vault.board("b").unwrap().tasks().count(), 1);
    let problems = vault.problems();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].path.to_string_lossy(), "boards/b/binary.md");
}

#[test]
fn a_board_whose_folder_cannot_be_read_again_keeps_its_tasks_and_says_why() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    dir.file("boards/b/board.yml", "columns: [todo, done]\n");
    dir.file("boards/b/one.md", TASK);
    dir.file("boards/b/two.md", TASK);
    let before = Vault::load(&dir.0).unwrap();
    let folder = dir.0.join("boards/b");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
    let again = Vault::load(&dir.0);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    let mut again = again.unwrap();
    again.keep_unread(&before);
    let board = again.board("b").unwrap();
    assert_eq!(board.tasks().count(), 2, "never an empty board");
    assert_eq!(board.config().columns, ["todo", "done"]);
    let problems = again.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].path.to_string_lossy(), "boards/b");
    assert!(problems[0].message.starts_with("cannot read this board's folder: "), "{}", problems[0].message);
    assert!(again.to_read_again().is_empty(), "not allowed is not running short: read when it changes");
}

#[test]
fn a_task_knows_when_its_file_last_changed() {
    let dir = TempDir::new();
    let path = dir.file("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n");
    let on_disk = fs::metadata(&path).unwrap().modified().unwrap();
    let vault = Vault::load(&dir.0).unwrap();
    let task = vault.board("b").unwrap().tasks().next().unwrap();
    assert_eq!(task.modified, Some(on_disk));

    let mut vault = vault;
    let later = on_disk + std::time::Duration::from_secs(60);
    let change = Change::Written {
        path: "boards/b/fix-auth.md".into(),
        contents: "---\nstatus: todo\n---\n# Fixed\n".into(),
        modified: Some(later),
    };
    vault.apply(change);
    assert_eq!(vault.board("b").unwrap().tasks().next().unwrap().modified, Some(later), "a change brings its time");
}

#[test]
fn a_vault_is_a_folder_with_boards() {
    let dir = TempDir::new();
    dir.file("Cargo.toml", "");
    assert!(!is_vault(&dir.0), "a code repo is not a vault");
    assert!(!is_vault(&dir.0.join("missing")));
    fs::create_dir(dir.0.join("boards")).unwrap();
    assert!(is_vault(&dir.0));
}

#[test]
fn a_vault_without_boards_is_empty_and_a_missing_vault_is_an_error() {
    let dir = TempDir::new();
    assert_eq!(Vault::load(&dir.0).unwrap().boards().count(), 0);
    assert!(Vault::load(&dir.0.join("nowhere")).is_err());
}
