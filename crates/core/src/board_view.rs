//! A board as its screen shows it (decisions.md §6 Board, `mockups/atelier-board.html`): columns
//! in `board.yml`'s order, each with its task rows, newest change first. Pure: built from a board
//! and the time now, so the app only draws it.

use std::collections::BTreeSet;
use std::time::SystemTime;

use crate::date;
use crate::task::TaskId;
use crate::vault::Board;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnView {
    pub name: String,
    pub rows: Vec<RowView>,
}

/// How a task's dot reads before agents report (M3.2): queued, your move, or signed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Idle,
    /// In `review`: yours to sign off.
    Waiting,
    /// In the last column: it goes quiet.
    Signed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowView {
    pub id: TaskId,
    /// The `# heading`, or the id when there is none.
    pub title: String,
    pub state: RowState,
    pub assignee: Option<String>,
    /// `<id> · <age>`: what happened last, and when.
    pub meta: String,
}

/// `rang`: tasks whose pane rang the bell while their space was out of view: their meta line says
/// `bell` (decisions.md §16 Terminal).
pub fn columns(board: &Board, now: SystemTime, rang: &BTreeSet<TaskId>) -> Vec<ColumnView> {
    let names = &board.config().columns;
    let mut tasks: Vec<_> = board.tasks().collect();
    // Newest change first; a tie, or no time at all, by id.
    tasks.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.id.cmp(&b.id)));
    let mut columns: Vec<ColumnView> =
        names.iter().map(|name| ColumnView { name: name.clone(), rows: Vec::new() }).collect();
    let last = names.len() - 1;
    for task in tasks {
        let column = board.column_of(task);
        let index = names.iter().position(|name| name == column).unwrap_or(0);
        let state = match () {
            _ if index == last => RowState::Signed,
            _ if column == "review" => RowState::Waiting,
            _ => RowState::Idle,
        };
        let age = task.modified.map(|modified| date::ago(now.duration_since(modified).unwrap_or_default()));
        columns[index].rows.push(RowView {
            id: task.id.clone(),
            title: task.title.clone().unwrap_or_else(|| task.id.to_string()),
            state,
            assignee: task.assignee.clone(),
            meta: {
                let bell = rang.contains(&task.id).then_some("bell");
                let parts: Vec<&str> = [Some(task.id.as_str()), bell, age.as_deref()].into_iter().flatten().collect();
                parts.join(" \u{b7} ")
            },
        });
    }
    columns
}

/// Which way a task moves across columns (⌥← / ⌥→).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// The column beside a task's, on `side`; `None` at the board's edge or for no such task.
pub fn beside<'a>(board: &'a Board, id: &TaskId, side: Side) -> Option<&'a str> {
    let columns = &board.config().columns;
    let current = board.column_of(board.task(id)?);
    let index = columns.iter().position(|column| column == current)?;
    let next = match side {
        Side::Left => index.checked_sub(1)?,
        Side::Right => index + 1,
    };
    columns.get(next).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{Change, Vault};
    use std::time::Duration;

    fn board(files: &[(&str, &str, u64)]) -> (Vault, SystemTime) {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut vault = Vault::default();
        for (path, contents, minutes_ago) in files {
            let modified = Some(now - Duration::from_secs(minutes_ago * 60));
            vault.apply(Change::Written { path: path.into(), contents: contents.to_string(), modified });
        }
        (vault, now)
    }

    fn names(column: &ColumnView) -> Vec<&str> {
        column.rows.iter().map(|row| row.id.as_str()).collect()
    }

    #[test]
    fn columns_follow_the_board_and_rows_the_newest_change() {
        let (vault, now) = board(&[
            ("boards/b/board.yml", "columns: [todo, doing, done]\n", 0),
            ("boards/b/old.md", "---\nstatus: todo\n---\n# Old\n", 90),
            ("boards/b/new.md", "---\nstatus: todo\n---\n# New\n", 2),
            ("boards/b/same-a.md", "---\nstatus: doing\n---\n", 5),
            ("boards/b/same-b.md", "---\nstatus: doing\n---\n", 5),
            ("boards/b/lost.md", "---\nstatus: nowhere\n---\n# Lost\n", 1),
        ]);
        let columns = columns(vault.board("b").unwrap(), now, &BTreeSet::new());
        assert_eq!(columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["todo", "doing", "done"]);
        assert_eq!(names(&columns[0]), ["lost", "new", "old"], "a status that is no column: the first one");
        assert_eq!(names(&columns[1]), ["same-a", "same-b"], "a tie goes by id");
        assert!(columns[2].rows.is_empty());
    }

    #[test]
    fn a_row_says_what_it_is_and_when_it_last_changed() {
        let (vault, now) = board(&[
            ("boards/b/fix-auth.md", "---\nstatus: todo\nassignee: david\n---\n# Fix auth\n", 14),
            ("boards/b/untitled.md", "---\nstatus: review\n---\n", 60 * 50),
            ("boards/b/shipped.md", "---\nstatus: done\n---\n# Shipped\n", 3 * 24 * 60),
        ]);
        let columns = columns(vault.board("b").unwrap(), now, &BTreeSet::new());
        let row = |column: usize| columns[column].rows[0].clone();
        let fix = row(0);
        assert_eq!(
            (fix.title.as_str(), fix.state, fix.assignee.as_deref()),
            ("Fix auth", RowState::Idle, Some("david"))
        );
        assert_eq!(fix.meta, "fix-auth \u{b7} 14m ago");
        let untitled = row(2);
        assert_eq!((untitled.title.as_str(), untitled.state), ("untitled", RowState::Waiting), "no heading: the id");
        assert_eq!(untitled.meta, "untitled \u{b7} 2d ago");
        assert_eq!(row(3).state, RowState::Signed, "the last column");
    }

    #[test]
    fn the_column_beside_a_task_stops_at_the_board_s_edges() {
        let (vault, _) = board(&[
            ("boards/b/first.md", "---\nstatus: todo\n---\n", 0),
            ("boards/b/middle.md", "---\nstatus: review\n---\n", 0),
            ("boards/b/lost.md", "---\nstatus: nowhere\n---\n", 0),
        ]);
        let board = vault.board("b").unwrap();
        let id = |s: &str| TaskId::parse(s).unwrap();
        assert_eq!(beside(board, &id("first"), Side::Right), Some("in-progress"));
        assert_eq!(beside(board, &id("first"), Side::Left), None, "the first column");
        assert_eq!(beside(board, &id("middle"), Side::Left), Some("in-progress"));
        assert_eq!(beside(board, &id("middle"), Side::Right), Some("done"));
        assert_eq!(beside(board, &id("lost"), Side::Right), Some("in-progress"), "shown in the first column");
        assert_eq!(beside(board, &id("missing"), Side::Right), None);
    }

    #[test]
    fn a_task_whose_pane_rang_says_bell() {
        let (vault, now) = board(&[("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n", 2)]);
        let rang = BTreeSet::from([TaskId::parse("fix-auth").unwrap()]);
        let shown = columns(vault.board("b").unwrap(), now, &rang);
        assert_eq!(shown[0].rows[0].meta, "fix-auth \u{b7} bell \u{b7} 2m ago");
        let plain = Vault::from_raw([("boards/b/plain.md", "---\nstatus: todo\n---\n")]);
        let rang = BTreeSet::from([TaskId::parse("plain").unwrap()]);
        assert_eq!(columns(plain.board("b").unwrap(), now, &rang)[0].rows[0].meta, "plain \u{b7} bell");
    }

    #[test]
    fn a_task_with_no_time_says_only_its_id() {
        let vault = Vault::from_raw([("boards/b/plain.md", "---\nstatus: todo\n---\n# Plain\n")]);
        let columns = columns(vault.board("b").unwrap(), SystemTime::now(), &BTreeSet::new());
        assert_eq!(columns[0].rows[0].meta, "plain");
    }
}
