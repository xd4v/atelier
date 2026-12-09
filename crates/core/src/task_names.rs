//! A task named in text (decisions.md §6: ⌘-click a task's id): the three ways a task is written,
//! `board/id` (as MCP and `atl` say it), `task/<id>` (its branch) and a bare `id`, read against
//! the vault in memory. A snapshot, so text read off the UI thread (a preview, a pane's row) asks
//! it without the vault.

use std::collections::HashMap;

use crate::task::TaskId;
use crate::vault::Vault;

/// Every name a task of a vault is written by, and the tasks each names (with their boards).
#[derive(Clone, Debug, Default)]
pub struct TaskNames {
    names: HashMap<String, Vec<(String, TaskId)>>,
}

impl TaskNames {
    /// The names of `vault`'s tasks: a walk of the vault, so taken once per change of it.
    pub fn of(vault: &Vault) -> TaskNames {
        let mut names: HashMap<String, Vec<(String, TaskId)>> = HashMap::new();
        for board in vault.boards() {
            for task in board.tasks() {
                let name = task.id.name();
                for written in [format!("{}/{name}", board.name()), task.id.branch(), name.to_string()] {
                    let tasks = names.entry(written).or_default();
                    if !tasks.iter().any(|(_, id)| *id == task.id) {
                        tasks.push((board.name().to_string(), task.id.clone()));
                    }
                }
            }
        }
        TaskNames { names }
    }

    /// The task `text` names, read from `board` (the board shown, or a space's task's): a bare id
    /// on several boards is the one on `board`, else none.
    pub fn find(&self, text: &str, board: Option<&str>) -> Option<TaskId> {
        match self.names.get(text)?.as_slice() {
            [(_, id)] => Some(id.clone()),
            several => several.iter().find(|(on, _)| Some(on.as_str()) == board).map(|(_, id)| id.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> Vault {
        Vault::from_raw([
            ("boards/atelier/fix-auth.md", "# Fix auth\n"),
            ("boards/atelier/README.md", "# Atelier's\n"),
            ("boards/web/README.md", "# Web's\n"),
            ("boards/web/m5-4.md", "# M5.4\n"),
        ])
    }

    fn found(text: &str, board: Option<&str>) -> Option<String> {
        TaskNames::of(&vault()).find(text, board).map(|id| id.to_string())
    }

    #[test]
    fn a_task_is_found_by_its_board_and_id_its_branch_or_its_id() {
        assert_eq!(found("atelier/fix-auth", None).as_deref(), Some("fix-auth"));
        assert_eq!(found("task/fix-auth", None).as_deref(), Some("fix-auth"));
        assert_eq!(found("fix-auth", None).as_deref(), Some("fix-auth"));
        assert_eq!(found("m5-4", Some("atelier")).as_deref(), Some("m5-4"), "from any board, the one there is");
    }

    #[test]
    fn a_word_that_is_no_task_is_nothing() {
        assert_eq!(found("staff", None), None);
        assert_eq!(found("web/fix-auth", None), None, "a wrong board is nothing");
        assert_eq!(found("task/staff", None), None);
        assert_eq!(found("", None), None);
    }

    #[test]
    fn an_id_on_several_boards_is_the_current_board_s_else_nothing() {
        assert_eq!(found("README", Some("web")).as_deref(), Some("web/README"));
        assert_eq!(found("README", Some("atelier")).as_deref(), Some("atelier/README"));
        assert_eq!(found("README", None), None, "no board to say which");
        assert_eq!(found("README", Some("infra")), None);
        assert_eq!(found("web/README", None).as_deref(), Some("web/README"), "its board says which");
    }
}
