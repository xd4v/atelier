//! A board's `board.yml`: its columns and lifecycle hooks (decisions.md §4, §11).

use std::ops::Range;

use crate::task::EditError;
use crate::task::frontmatter::{self, Value};
use crate::text::{line_ending, lines_from, splice};
use crate::yaml::{self, Entry, Item, Node, ParseError, error};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardConfig {
    /// Column names, in order. A task's `status` names one of them.
    pub columns: Vec<String>,
    /// The hooks to run when a task lands in a status, in order (`hooks.on_status`).
    pub on_status: Vec<(String, Vec<Hook>)>,
    /// Keys under `hooks:` Atelier does not run (`on_open`), each with its line: said, never
    /// refused, so a board keeps its columns whatever its hooks say.
    pub unknown_hooks: Vec<(String, usize)>,
    /// Hooks that cannot run (a `name` with no `cmd`), each with its line and why: said, the
    /// others kept.
    pub bad_hooks: Vec<(usize, String)>,
}

impl Default for BoardConfig {
    /// A board with no `board.yml`, or none that says otherwise.
    fn default() -> BoardConfig {
        BoardConfig {
            columns: ["todo", "in-progress", "review", "done"].map(String::from).to_vec(),
            on_status: Vec::new(),
            unknown_hooks: Vec::new(),
            bad_hooks: Vec::new(),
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
                                    let plain = |cmd: String| Hook { name: None, cmd };
                                    let commands = match status.value {
                                        Node::List(commands) => commands.into_iter().map(plain).collect(),
                                        Node::Text(command) if command.is_empty() => Vec::new(),
                                        Node::Text(command) => vec![plain(command)],
                                        Node::Items(items) => items
                                            .into_iter()
                                            .filter_map(|item| match item {
                                                Item::Text(cmd) => Some(plain(cmd)),
                                                Item::Map(keys) => hook_of(&keys, &mut config.bad_hooks),
                                            })
                                            .collect(),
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
                            (unknown, _) => config.unknown_hooks.push((unknown.to_string(), hook.line)),
                        }
                    }
                }
                ("hooks", _) => return Err(error(entry.line, "`hooks` holds keys like `on_status`")),
                _ => {}
            }
        }
        Ok(config)
    }
}

/// A hook: the command it runs, and a name to say it by (`merge into main`), when it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    pub name: Option<String>,
    pub cmd: String,
}

/// A hook written as keys: `cmd`, and a `name` to say it by. One with no `cmd`, or a key it does
/// not know, is kept in `bad` with its line and why, and left out.
fn hook_of(keys: &[Entry], bad: &mut Vec<(usize, String)>) -> Option<Hook> {
    let text = |key: &str| match keys.iter().find(|entry| entry.key == key).map(|entry| &entry.value) {
        Some(Node::Text(text)) if !text.trim().is_empty() => Some(text.clone()),
        _ => None,
    };
    let line = keys.first().map_or(0, |entry| entry.line);
    if let Some(odd) = keys.iter().find(|entry| !matches!(entry.key.as_str(), "name" | "cmd")) {
        bad.push((odd.line, format!("`{}` is not part of a hook (it has `name` and `cmd`)", odd.key)));
        return None;
    }
    let name = text("name");
    match text("cmd") {
        Some(cmd) => Some(Hook { name, cmd }),
        None => {
            let said = name.map_or("a hook".to_string(), |name| format!("a hook named `{name}`"));
            bad.push((line, format!("{said} has no `cmd` to run")));
            None
        }
    }
}

/// `raw` (a `board.yml`) with column `from` named `to`, where its name is written: its entry in
/// `columns:` and its key under `hooks.on_status`. Nothing else changes; a name another column has,
/// or one that is empty or not one line, is refused.
pub fn rename_column(raw: &str, from: &str, to: &str) -> Result<String, EditError> {
    let config = read(raw)?;
    let to = to.trim();
    known(&config, from)?;
    if to.is_empty() || to.contains(['\n', '\r']) {
        return Err(EditError::Invalid("a column's name is one line, not empty".into()));
    }
    if config.columns.iter().any(|column| column == to) {
        return Err(EditError::Invalid(format!("this board already has a column `{to}`")));
    }
    let renamed = |name: &String| if name == from { to.to_string() } else { name.clone() };
    let columns: Vec<String> = config.columns.iter().map(renamed).collect();
    let mut text = with_columns(raw, &columns)?;
    if let Some(status) = statuses(&text)?.into_iter().find(|status| status.key == from) {
        let line = lines_from(&text, status.span.start).next().expect("an entry has its key line");
        let indent = line.content.len() - line.content.trim_start().len();
        let written = &line.content[indent..];
        // The key as written: plain, or in quotes; anything else is left to a hand in board.yml.
        let length = [from.to_string(), format!("\"{from}\""), format!("'{from}'")]
            .into_iter()
            .find(|key| written.starts_with(key.as_str()) && written[key.len()..].starts_with(':'))
            .map(|key| key.len())
            .ok_or_else(|| {
                EditError::Invalid(format!("the hooks of `{from}` are written in a way Atelier does not edit"))
            })?;
        let key = line.start + indent;
        text = splice(&text, key..key + length, &frontmatter::scalar_text(to, false));
    }
    let on_status = config.on_status.iter().map(|(status, hooks)| (renamed(status), hooks.clone())).collect();
    verified(text, &BoardConfig { columns, on_status, ..config.clone() })
}

/// `raw` (a `board.yml`) without column `name`: its entry in `columns:` and its hooks. The last
/// column is where a task is done and signed off (§9): it is never deleted, nor a board's only one.
pub fn delete_column(raw: &str, name: &str) -> Result<String, EditError> {
    let config = read(raw)?;
    known(&config, name)?;
    if config.done() == Some(name) {
        return Err(EditError::Invalid(format!("`{name}` is where a task is done and signed off: it stays")));
    }
    let columns: Vec<String> = config.columns.iter().filter(|column| *column != name).cloned().collect();
    let text = with_columns(raw, &columns)?;
    // Its hooks go; so do `on_status` and `hooks` once they would hold nothing, as an empty one
    // does not read as none.
    let top = yaml::parse_block(&numbered(&text)).map_err(|e| invalid(&e))?;
    let hooks = under(&top, "hooks");
    let statuses = under(&hooks, "on_status");
    let gone: Option<Range<usize>> = match statuses.iter().find(|status| status.key == name) {
        None => None,
        Some(status) if statuses.len() > 1 => Some(status.span.clone()),
        Some(_) if hooks.len() > 1 => hooks.iter().find(|entry| entry.key == "on_status").map(|e| e.span.clone()),
        Some(_) => top.iter().find(|entry| entry.key == "hooks").map(|e| e.span.clone()),
    };
    let text = match gone {
        Some(span) => splice(&text, span, ""),
        None => text,
    };
    let on_status = config.on_status.iter().filter(|(status, _)| status != name).cloned().collect();
    verified(text, &BoardConfig { columns, on_status, ..config.clone() })
}

/// `raw` read as a board, or why it cannot be edited.
fn read(raw: &str) -> Result<BoardConfig, EditError> {
    BoardConfig::from_raw(raw).map_err(|e| invalid(&e))
}

fn invalid(e: &ParseError) -> EditError {
    EditError::Invalid(format!("board.yml cannot be read: {e}"))
}

fn known(config: &BoardConfig, column: &str) -> Result<(), EditError> {
    match config.columns.iter().any(|known| known == column) {
        true => Ok(()),
        false => Err(EditError::Invalid(format!("this board has no column `{column}`"))),
    }
}

fn numbered(text: &str) -> Vec<(usize, crate::text::Line<'_>)> {
    lines_from(text, 0).enumerate().map(|(i, line)| (i + 1, line)).collect()
}

/// `raw` with `columns:` saying `columns`, in its own layout; a board on the defaults gets it last.
fn with_columns(raw: &str, columns: &[String]) -> Result<String, EditError> {
    let value = Value::List(columns.to_vec());
    let top = yaml::parse_block(&numbered(raw)).map_err(|e| invalid(&e))?;
    Ok(match top.iter().find(|entry| entry.key == "columns") {
        Some(entry) => frontmatter::replace(raw, "columns", &entry.span, &entry.layout, &value),
        None => {
            let eol = line_ending(raw);
            let joined = if raw.is_empty() || raw.ends_with('\n') { "" } else { eol };
            format!("{raw}{joined}columns: {}{eol}", frontmatter::inline(&value))
        }
    })
}

/// The statuses under `hooks.on_status` in `text`, each with where it is written.
fn statuses(text: &str) -> Result<Vec<Entry>, EditError> {
    let top = yaml::parse_block(&numbered(text)).map_err(|e| invalid(&e))?;
    Ok(under(&under(&top, "hooks"), "on_status"))
}

/// The keys nested under `key` in `entries`; none when it holds no keys.
fn under(entries: &[Entry], key: &str) -> Vec<Entry> {
    match entries.iter().find(|entry| entry.key == key).map(|entry| &entry.value) {
        Some(Node::Map(nested)) => nested.clone(),
        _ => Vec::new(),
    }
}

/// `text`, once it reads back as `expected`: an edit never changes more than it says.
fn verified(text: String, expected: &BoardConfig) -> Result<String, EditError> {
    match BoardConfig::from_raw(&text) {
        Ok(config) if config == *expected => Ok(text),
        Ok(_) => Err(EditError::Unverified("board.yml would not read back as the edit says".into())),
        Err(e) => Err(EditError::Unverified(format!("board.yml would not read back: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::hooks_for;

    /// The commands of `hooks`, in order.
    fn cmds(hooks: Vec<Hook>) -> Vec<String> {
        hooks.into_iter().map(|hook| hook.cmd).collect()
    }

    #[test]
    fn reads_columns_and_hooks() {
        let raw = "# the board\ncolumns: [backlog, todo, in-progress, review, done]\nhooks:\n  on_status:\n    in-progress: [\"git worktree add ...\", \"npm run dev\"]\n    done:\n      - cargo test\n      - gh pr create --fill\n";
        let config = BoardConfig::from_raw(raw).unwrap();
        assert_eq!(config.columns, ["backlog", "todo", "in-progress", "review", "done"]);
        assert_eq!(cmds(hooks_for(&config, None, "in-progress")), ["git worktree add ...", "npm run dev"]);
        assert_eq!(cmds(hooks_for(&config, None, "done")), ["cargo test", "gh pr create --fill"]);
        assert!(hooks_for(&config, None, "todo").is_empty());
        assert_eq!(config.done(), Some("done"), "the last column, whatever its name");
        let renamed = BoardConfig::from_raw("columns: [todo, shipped]\n").unwrap();
        assert_eq!(renamed.done(), Some("shipped"));
    }

    const BOARD: &str = "# the board\ncolumns: [todo, in-progress, done]   # ours\nhooks:\n  on_status:\n    in-progress: [npm run dev]\n    done:\n      - cargo test\nlater: x\n";

    #[test]
    fn a_column_renamed_changes_its_name_where_it_is_written_and_nothing_else() {
        let renamed = rename_column(BOARD, "in-progress", "doing").unwrap();
        let columns = format!("columns: [todo, doing, done]{}# ours", " ".repeat(9));
        let expected = format!(
            "# the board\n{columns}\nhooks:\n  on_status:\n    doing: [npm run dev]\n    done:\n      - cargo test\nlater: x\n"
        );
        assert_eq!(renamed, expected, "its comment kept in its place");
        assert_eq!(
            rename_column("columns:\n  - todo\n  - done\n", "done", "shipped").unwrap(),
            "columns:\n  - todo\n  - shipped\n"
        );
        assert_eq!(
            rename_column("# defaults\n", "todo", "next").unwrap(),
            "# defaults\ncolumns: [next, in-progress, review, done]\n",
            "a board on the defaults gets its columns written"
        );
        let spaced = rename_column(BOARD, "todo", "To do: soon").unwrap();
        assert_eq!(BoardConfig::from_raw(&spaced).unwrap().columns[0], "To do: soon", "written so it reads back");
        for refused in ["done", " ", "two\nlines"] {
            assert!(rename_column(BOARD, "todo", refused).is_err(), "{refused:?}");
        }
        assert!(rename_column(BOARD, "review", "x").is_err(), "a column the board does not have");
    }

    #[test]
    fn a_column_deleted_takes_its_hooks_and_nothing_else() {
        let deleted = delete_column(BOARD, "in-progress").unwrap();
        let columns = format!("columns: [todo, done]{}# ours", " ".repeat(16));
        let expected =
            format!("# the board\n{columns}\nhooks:\n  on_status:\n    done:\n      - cargo test\nlater: x\n");
        assert_eq!(deleted, expected);
        assert_eq!(
            delete_column("columns: [a, b, c]\nhooks:\n  on_status:\n    b: x\n", "b").unwrap(),
            "columns: [a, c]\n",
            "its hooks the last: nothing left to say they are none"
        );
        assert_eq!(
            delete_column("columns: [a, b, c]\nhooks:\n  on_open: y\n  on_status:\n    b: x\n", "b").unwrap(),
            "columns: [a, c]\nhooks:\n  on_open: y\n"
        );
        assert!(delete_column(BOARD, "done").is_err(), "the last column: where a task is done");
        assert!(delete_column("columns: [only]\n", "only").is_err());
        assert!(delete_column(BOARD, "review").is_err(), "a column the board does not have");
    }

    #[test]
    fn a_hook_is_a_command_or_a_name_and_its_cmd() {
        let raw = "columns: [todo, done]\nhooks:\n  on_status:\n    done:\n      - name: merge into main\n        cmd: git merge --no-edit \"task/$TASK_ID\"\n      - git push\n      - name: no command\n";
        let config = BoardConfig::from_raw(raw).unwrap();
        let hook = |name: Option<&str>, cmd: &str| Hook { name: name.map(String::from), cmd: cmd.into() };
        assert_eq!(
            hooks_for(&config, None, "done"),
            [hook(Some("merge into main"), "git merge --no-edit \"task/$TASK_ID\""), hook(None, "git push")],
            "both forms in one list, in order; one with no cmd left out"
        );
        assert_eq!(config.bad_hooks, [(8, "a hook named `no command` has no `cmd` to run".to_string())]);
        assert_eq!(config.columns, ["todo", "done"], "the board keeps its columns");
        let renamed = rename_column(raw, "done", "shipped").unwrap();
        assert!(
            renamed.contains("    shipped:\n      - name: merge into main\n        cmd: git merge"),
            "kept as written:\n{renamed}"
        );
    }

    #[test]
    fn a_single_hook_may_be_written_as_text() {
        let config = BoardConfig::from_raw("hooks:\n  on_status:\n    done: cargo test\n").unwrap();
        assert_eq!(cmds(hooks_for(&config, None, "done")), ["cargo test"]);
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
