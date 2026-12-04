//! A board's `board.yml`: its columns and lifecycle hooks (decisions.md §4, §11).

use crate::text::lines_from;
use crate::yaml::{self, Node, ParseError, error};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardConfig {
    /// Column names, in order. A task's `status` names one of them.
    pub columns: Vec<String>,
    /// Commands to run when a task lands in a status, in order (`hooks.on_status`).
    pub on_status: Vec<(String, Vec<String>)>,
}

impl Default for BoardConfig {
    /// A board with no `board.yml`, or none that says otherwise.
    fn default() -> BoardConfig {
        BoardConfig {
            columns: ["todo", "in-progress", "review", "done"].map(String::from).to_vec(),
            on_status: Vec::new(),
        }
    }
}

impl BoardConfig {
    /// The last column: where a task signed off is done, its dot quiet (§7, §9).
    pub fn done(&self) -> Option<&str> {
        self.columns.last().map(String::as_str)
    }

    pub fn from_raw(raw: &str) -> Result<BoardConfig, ParseError> {
        let lines: Vec<_> = lines_from(raw, 0).enumerate().map(|(i, line)| (i + 1, line)).collect();
        let mut config = BoardConfig::default();
        for entry in yaml::parse_block(&lines)? {
            match (entry.key.as_str(), entry.value) {
                ("columns", Node::List(columns)) => {
                    if columns.is_empty() {
                        return Err(error(entry.line, "a board needs at least one column"));
                    }
                    for (i, column) in columns.iter().enumerate() {
                        if column.trim().is_empty() || column.contains(['\n', '\r']) {
                            return Err(error(entry.line, "a column name is one non-empty line"));
                        }
                        if columns[..i].contains(column) {
                            return Err(error(entry.line, &format!("column `{column}` appears twice")));
                        }
                    }
                    config.columns = columns;
                }
                ("columns", _) => return Err(error(entry.line, "`columns` is a list, like `[todo, done]`")),
                ("hooks", Node::Map(hooks)) => {
                    for hook in hooks {
                        match (hook.key.as_str(), hook.value) {
                            ("on_status", Node::Map(statuses)) => {
                                for status in statuses {
                                    let commands = match status.value {
                                        Node::List(commands) => commands,
                                        Node::Text(command) if command.is_empty() => Vec::new(),
                                        Node::Text(command) => vec![command],
                                        Node::Map(_) => {
                                            return Err(error(status.line, "a status's hooks are a list of commands"));
                                        }
                                    };
                                    config.on_status.push((status.key, commands));
                                }
                            }
                            ("on_status", _) => {
                                return Err(error(hook.line, "`on_status` maps a status to its commands"));
                            }
                            _ => {}
                        }
                    }
                }
                ("hooks", _) => return Err(error(entry.line, "`hooks` holds keys like `on_status`")),
                _ => {}
            }
        }
        Ok(config)
    }

    /// The hooks for a status, in the order they run.
    pub fn hooks_for(&self, status: &str) -> &[String] {
        self.on_status.iter().find(|(s, _)| s == status).map_or(&[], |(_, hooks)| hooks.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_columns_and_hooks() {
        let raw = "# the board\ncolumns: [backlog, todo, in-progress, review, done]\nhooks:\n  on_status:\n    in-progress: [\"git worktree add ...\", \"npm run dev\"]\n    done:\n      - cargo test\n      - gh pr create --fill\n";
        let config = BoardConfig::from_raw(raw).unwrap();
        assert_eq!(config.columns, ["backlog", "todo", "in-progress", "review", "done"]);
        assert_eq!(config.hooks_for("in-progress"), ["git worktree add ...", "npm run dev"]);
        assert_eq!(config.hooks_for("done"), ["cargo test", "gh pr create --fill"]);
        assert!(config.hooks_for("todo").is_empty());
        assert_eq!(config.done(), Some("done"), "the last column, whatever its name");
        let renamed = BoardConfig::from_raw("columns: [todo, shipped]\n").unwrap();
        assert_eq!(renamed.done(), Some("shipped"));
    }

    #[test]
    fn a_single_hook_may_be_written_as_text() {
        let config = BoardConfig::from_raw("hooks:\n  on_status:\n    done: cargo test\n").unwrap();
        assert_eq!(config.hooks_for("done"), ["cargo test"]);
    }

    #[test]
    fn an_empty_file_or_no_columns_gives_the_defaults() {
        assert_eq!(BoardConfig::from_raw("").unwrap(), BoardConfig::default());
        assert_eq!(BoardConfig::from_raw("# nothing yet\n").unwrap().columns, BoardConfig::default().columns);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let config = BoardConfig::from_raw("columns: [a, b]\nlater: [x]\nhooks:\n  on_open: x\n").unwrap();
        assert_eq!(config.columns, ["a", "b"]);
    }

    #[test]
    fn reports_a_malformed_board_with_its_line() {
        let line = |raw: &str| BoardConfig::from_raw(raw).unwrap_err().line;
        assert_eq!(line("columns: todo\n"), 1); // not a list
        assert_eq!(line("columns: [todo, todo]\n"), 1); // twice
        assert_eq!(line("columns: [\"\"]\n"), 1); // empty name
        assert_eq!(line("columns: []\n"), 1); // no columns at all
        assert_eq!(line("hooks: x\n"), 1);
        assert_eq!(line("hooks:\n  on_status: [a]\n"), 2);
        assert_eq!(line("hooks:\n  on_status:\n    done:\n      nested: x\n"), 3);
        assert_eq!(line("columns: [a\n"), 1); // the reader's own errors come through
    }
}
