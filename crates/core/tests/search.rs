//! Search reading a real vault: every task's file, and your log's commands for the tasks that have
//! one.

mod common;

use std::time::{Duration, SystemTime};

use atelier_core::command_log::{Entry, Source, append};
use atelier_core::search::{At, cards, read, search};
use atelier_core::space::PaneId;
use atelier_core::task::TaskId;
use atelier_core::vault::Vault;
use common::TempDir;

fn ran(command: &str, seconds: u64) -> Entry {
    Entry {
        at: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
        pane: PaneId(0),
        source: Source::Shell,
        command: command.into(),
        cwd: None,
        exit: Some(0),
        duration: Duration::from_millis(5),
        sha_before: None,
        sha_after: None,
        result: None,
    }
}

#[test]
fn a_vault_is_read_with_its_columns_and_your_log() {
    let dir = TempDir::new();
    dir.file("boards/infra/board.yml", "columns: [todo, review, done]\n");
    dir.file("boards/infra/stale.md", "---\nstatus: done\n---\n# Clean up stale worktrees\n");
    dir.file("boards/web/board.yml", "columns: [todo, done]\n");
    dir.file("boards/web/landing.md", "---\nstatus: todo\n---\n# Landing page\n\n## Spec\n\nNo worktree needed.\n");
    let landing = TaskId::parse("landing").unwrap();
    append(&dir.0, &landing, &ran("git worktree list", 1)).unwrap();
    append(&dir.0, &landing, &ran("git worktree prune", 2)).unwrap();
    let vault = Vault::load(&dir.0).unwrap();

    let docs = read(&dir.0, &cards(&vault));
    let results = search(&docs, "worktree");
    let found: Vec<(&str, &str, bool)> =
        results.found.iter().map(|f| (f.card.board.as_str(), f.card.column.as_str(), f.card.done)).collect();
    assert_eq!(found, [("web", "todo", false), ("infra", "done", true)], "done, last of its board's columns, last");
    let landing: Vec<(At, &str)> = results.found[0].lines.iter().map(|line| (line.at, line.text.as_str())).collect();
    assert_eq!(
        landing,
        [(At::Body(8), "No worktree needed."), (At::Log, "git worktree prune"), (At::Log, "git worktree list")],
        "your log's commands, the latest first"
    );
}
