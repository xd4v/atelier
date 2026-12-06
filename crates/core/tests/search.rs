//! Search reading a real vault: every task's file.

mod common;

use atelier_core::search::{cards, read, search};
use atelier_core::vault::Vault;
use common::TempDir;

#[test]
fn a_vault_is_read_with_its_columns() {
    let dir = TempDir::new();
    dir.file("boards/infra/board.yml", "columns: [todo, review, done]\n");
    dir.file("boards/infra/stale.md", "---\nstatus: done\n---\n# Clean up stale worktrees\n");
    dir.file("boards/web/board.yml", "columns: [todo, done]\n");
    dir.file("boards/web/landing.md", "---\nstatus: todo\n---\n# Landing page\n\n## Spec\n\nNo worktree needed.\n");
    let vault = Vault::load(&dir.0).unwrap();

    let docs = read(&dir.0, &cards(&vault));
    let results = search(&docs, "worktree");
    let found: Vec<(&str, &str, bool)> =
        results.found.iter().map(|f| (f.card.board.as_str(), f.card.column.as_str(), f.card.done)).collect();
    assert_eq!(found, [("web", "todo", false), ("infra", "done", true)], "done, last of its board's columns, last");
    let landing: Vec<(String, &str)> =
        results.found[0].lines.iter().map(|line| (line.at.label(), line.text.as_str())).collect();
    assert_eq!(landing, [("spec :8".to_string(), "No worktree needed.")]);
}
