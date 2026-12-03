//! A vault on a real disk: loading every board in parallel, and what it skips or reports.

mod common;

use std::fs;

use atelier_core::vault::{Vault, is_vault};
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
    assert_eq!(Vault::load(&dir.0).unwrap(), Vault::from_raw(files));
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
