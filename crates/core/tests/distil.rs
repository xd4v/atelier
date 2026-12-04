//! Distilling a whole session's log, read as the log writes it (decisions.md §8): a lookalike of
//! an agent's session on a Rust task, its noise and its retries, a migration and a push. The
//! dogfood vault had no log yet to record one from.

use atelier_core::command_log::Entry;
use atelier_core::distil::{counts, distil, section};

const SESSION: &str = include_str!("fixtures/pane-layout-session.jsonl");

#[test]
fn a_session_distils_to_what_mattered() {
    let entries: Vec<Entry> = SESSION.lines().map(|line| Entry::from_line(line).expect("a log line")).collect();
    assert_eq!(entries.len(), 14);
    let expected = "\
- `cargo test -p atelier-core space::layout` \u{b7} ok
- `cargo clippy --all-targets -- -D warnings` \u{b7} ok
- `cargo test` \u{b7} ok
- `sqlx migrate run` \u{b7} ok
- `codex exec \"check the migration\"` \u{b7} ran
- `git push -u origin task/pane-layout` \u{b7} ok";
    assert_eq!(section(&distil(&entries)), expected);
    assert_eq!(counts(&entries), "14 commands \u{b7} 2 agents \u{b7} 35m");
}
