//! A board's `board.yml`: its columns and lifecycle hooks (decisions.md §4, §11).

use std::ops::Range;

use crate::space::Preset;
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
    /// Each column's layout as `layouts:` says it (`None`: none); not said at all, the defaults.
    pub layouts: Option<Vec<(String, Option<Preset>)>>,
    /// Layouts named that are none, each with its line and why: said, read as none.
    pub bad_layouts: Vec<(usize, String)>,
}

impl Default for BoardConfig {
    /// A board with no `board.yml`, or none that says otherwise.
    fn default() -> BoardConfig {
        BoardConfig {
            // `ongoing`, not `in-progress`: shorter (David, 9 December 2026).
            columns: ["todo", "ongoing", "review", "done"].map(String::from).to_vec(),
            on_status: Vec::new(),
            unknown_hooks: Vec::new(),
            bad_hooks: Vec::new(),
            layouts: None,
            bad_layouts: Vec::new(),
        }
    }
}

impl BoardConfig {
    /// The layout a task landing in `column` is arranged in, if `layouts:` gives it one: none by
    /// default (David, 6 December 2026).
    pub fn layout_of(&self, column: &str) -> Option<Preset> {
        let layouts = self.layouts.as_deref().unwrap_or_default();
        layouts.iter().find(|(named, _)| named == column).and_then(|(_, layout)| *layout)
    }

    /// Every column's layout as `layouts:` would write it.
    fn layouts_said(&self) -> Vec<(String, Option<Preset>)> {
        self.layouts.clone().unwrap_or_default()
    }

    /// The last column: where a task is done, its dot quiet (§7, §9).
    pub fn done(&self) -> Option<&str> {
        self.columns.last().map(String::as_str)
    }

    pub fn from_raw(raw: &str) -> Result<BoardConfig, ParseError> {
        let lines: Vec<_> = lines_from(raw, 0).enumerate().map(|(i, line)| (i + 1, line)).collect();
        let mut config = BoardConfig::default();
        for entry in yaml::parse_config(&lines)? {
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
                                    let commands = hooks_of(status.value, &mut config.bad_hooks)
                                        .ok_or_else(|| error(status.line, "a status's hooks are a list of commands"))?;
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
                ("layouts", Node::Map(columns)) => {
                    let mut layouts = Vec::new();
                    for column in columns {
                        let layout = match column.value {
                            Node::Text(name) if name.is_empty() || name == "none" => None,
                            Node::Text(name) => Preset::parse(&name).or_else(|| {
                                let why = format!("`{name}` is no layout: review, agent-task or none");
                                config.bad_layouts.push((column.line, why));
                                None
                            }),
                            _ => return Err(error(column.line, "a column's layout is one name, like `review`")),
                        };
                        layouts.push((column.key, layout));
                    }
                    config.layouts = Some(layouts);
                }
                ("layouts", Node::Text(text)) if text.is_empty() => config.layouts = Some(Vec::new()),
                ("layouts", _) => return Err(error(entry.line, "`layouts` maps a column to its layout")),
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

impl Hook {
    /// How it is said, on one line: its name, else its command, its first line and `…` when it
    /// has more.
    pub fn title(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        let mut lines = self.cmd.lines().map(str::trim_end).filter(|line| !line.trim().is_empty());
        let first = lines.next().unwrap_or_default();
        if lines.next().is_some() { format!("{first} \u{2026}") } else { first.to_string() }
    }

    /// Its command as written, less its last line breaks (a `|` block ends with one): what is
    /// shown of it, every line.
    pub fn written(&self) -> &str {
        self.cmd.trim_end_matches(['\n', '\r'])
    }
}

/// A list of hooks as written (`[a, b]`, one command, or `- ` items, plain or as keys); the ones
/// that cannot run kept in `bad`. None when it is keys, not a list.
pub(crate) fn hooks_of(value: Node, bad: &mut Vec<(usize, String)>) -> Option<Vec<Hook>> {
    let plain = |cmd: String| Hook { name: None, cmd };
    Some(match value {
        Node::List(commands) => commands.into_iter().map(plain).collect(),
        Node::Text(command) if command.is_empty() => Vec::new(),
        Node::Text(command) => vec![plain(command)],
        Node::Items(items) => items
            .into_iter()
            .filter_map(|item| match item {
                Item::Text(cmd) => Some(plain(cmd)),
                Item::Map(keys) => hook_of(&keys, bad),
            })
            .collect(),
        Node::Map(_) => return None,
    })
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
        text = rename_key(&text, &status, from, to, "hooks")?;
    }
    let top = yaml::parse_config(&numbered(&text)).map_err(|e| invalid(&e))?;
    if let Some(layout) = under(&top, "layouts").into_iter().find(|entry| entry.key == from) {
        text = rename_key(&text, &layout, from, to, "layout")?;
    }
    let on_status = config.on_status.iter().map(|(status, hooks)| (renamed(status), hooks.clone())).collect();
    let layouts = config
        .layouts
        .as_ref()
        .map(|layouts| layouts.iter().map(|(column, layout)| (renamed(column), *layout)).collect::<Vec<_>>());
    let text = verified(text, &BoardConfig { columns, on_status, layouts, ..config.clone() })?;
    // A board on the defaults renaming its `review`: its layout said, so it keeps it.
    match (&config.layouts, config.layout_of(from)) {
        (None, Some(layout)) => set_layout(&text, to, Some(layout)),
        _ => Ok(text),
    }
}

/// `text` with the key of `entry` (`from`, plain or in quotes) written `to`; one written any other
/// way is left to a hand in board.yml.
fn rename_key(text: &str, entry: &Entry, from: &str, to: &str, what: &str) -> Result<String, EditError> {
    let line = lines_from(text, entry.span.start).next().expect("an entry has its key line");
    let indent = line.content.len() - line.content.trim_start().len();
    let written = &line.content[indent..];
    let length = [from.to_string(), format!("\"{from}\""), format!("'{from}'")]
        .into_iter()
        .find(|key| written.starts_with(key.as_str()) && written[key.len()..].starts_with(':'))
        .map(|key| key.len())
        .ok_or_else(|| {
            EditError::Invalid(format!("the {what} of `{from}` is written in a way Atelier does not edit"))
        })?;
    let key = line.start + indent;
    Ok(splice(text, key..key + length, &frontmatter::scalar_text(to, false)))
}

/// `raw` (a `board.yml`) with `column`'s layout set to `layout` (`None`: none), in its line under
/// `layouts:`, or a line added there; a board that says none gets `layouts:` with the defaults it
/// had, so they stay.
pub fn set_layout(raw: &str, column: &str, layout: Option<Preset>) -> Result<String, EditError> {
    let config = read(raw)?;
    known(&config, column)?;
    let mut layouts = config.layouts_said();
    match layouts.iter_mut().find(|(named, _)| named == column) {
        Some(said) => said.1 = layout,
        None => layouts.push((column.to_string(), layout)),
    }
    let text = with_layouts(raw, &config, &layouts)?;
    verified(text, &BoardConfig { layouts: Some(layouts), ..config.clone() })
}

/// The name a layout is written by.
fn layout_name(layout: Option<Preset>) -> &'static str {
    layout.map_or("none", Preset::name)
}

/// `raw` with `layouts:` saying `layouts`: each column's line changed only if its value is another,
/// a line added for a column not there yet, the block written last for a board without one.
fn with_layouts(raw: &str, config: &BoardConfig, layouts: &[(String, Option<Preset>)]) -> Result<String, EditError> {
    let eol = line_ending(raw);
    let top = yaml::parse_config(&numbered(raw)).map_err(|e| invalid(&e))?;
    let line = |column: &str, layout: Option<Preset>, indent: &str| {
        format!("{indent}{}: {}{eol}", frontmatter::scalar_text(column, false), layout_name(layout))
    };
    let Some(block) = top.iter().find(|entry| entry.key == "layouts") else {
        let joined = if raw.is_empty() || raw.ends_with('\n') { "" } else { eol };
        let lines: String = layouts.iter().map(|(column, layout)| line(column, *layout, "  ")).collect();
        return Ok(format!("{raw}{joined}layouts:{eol}{lines}"));
    };
    let said = config.layouts.clone().unwrap_or_default();
    let mut added = String::new();
    let entries = under(&top, "layouts");
    let indent = entries
        .first()
        .and_then(|entry| lines_from(raw, entry.span.start).next())
        .map(|line| line.content[..line.content.len() - line.content.trim_start().len()].to_string())
        .unwrap_or_else(|| "  ".into());
    for (column, layout) in layouts {
        if !entries.iter().any(|entry| entry.key == *column) {
            added.push_str(&line(column, *layout, &indent));
        }
    }
    // New lines at the block's end first: the lines before it stay where they were read.
    let end = entries.last().map_or(block.span.end, |entry| entry.span.end);
    let mut text = splice(raw, end..end, &added);
    // Then each line whose value changes, from the last, so the spans before it hold.
    for entry in entries.iter().rev() {
        let wanted = layouts.iter().find(|(column, _)| *column == entry.key).map(|(_, layout)| *layout);
        let had = said.iter().find(|(column, _)| *column == entry.key).map(|(_, layout)| *layout);
        if let Some(layout) = wanted.filter(|wanted| Some(*wanted) != had) {
            let value = Value::Text(layout_name(layout).into());
            text = frontmatter::replace(&text, &entry.key, &entry.span, &entry.layout, &value);
        }
    }
    Ok(text)
}

/// `raw` (a `board.yml`) without column `name`: its entry in `columns:` and its hooks. The last
/// column is where a task is done (§9): it is never deleted, nor a board's only one.
pub fn delete_column(raw: &str, name: &str) -> Result<String, EditError> {
    let config = read(raw)?;
    known(&config, name)?;
    if config.done() == Some(name) {
        return Err(EditError::Invalid(format!("`{name}` is where a task is done: it stays")));
    }
    let columns: Vec<String> = config.columns.iter().filter(|column| *column != name).cloned().collect();
    let text = with_columns(raw, &columns)?;
    // Its hooks go; so do `on_status` and `hooks` once they would hold nothing, as an empty one
    // does not read as none.
    let top = yaml::parse_config(&numbered(&text)).map_err(|e| invalid(&e))?;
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
    // Its layout's line goes too (`layouts:` stays, even empty: it still says).
    let top = yaml::parse_config(&numbered(&text)).map_err(|e| invalid(&e))?;
    let text = match under(&top, "layouts").into_iter().find(|entry| entry.key == name) {
        Some(entry) => splice(&text, entry.span, ""),
        None => text,
    };
    let on_status = config.on_status.iter().filter(|(status, _)| status != name).cloned().collect();
    let layouts = config
        .layouts
        .as_ref()
        .map(|layouts| layouts.iter().filter(|(column, _)| column != name).cloned().collect::<Vec<_>>());
    verified(text, &BoardConfig { columns, on_status, layouts, ..config.clone() })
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
    let top = yaml::parse_config(&numbered(raw)).map_err(|e| invalid(&e))?;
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
    let top = yaml::parse_config(&numbered(text)).map_err(|e| invalid(&e))?;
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
    fn a_column_s_layout_is_what_board_yml_says_none_by_default() {
        let defaults = BoardConfig::from_raw("columns: [todo, review, done]\n").unwrap();
        assert_eq!(defaults.layout_of("review"), None, "a column named review is a name, nothing more");
        assert_eq!(defaults.layout_of("todo"), None);
        let said = BoardConfig::from_raw(
            "columns: [todo, doing, review, done]\nlayouts:\n  doing: agent-task\n  review: none\n  done: big\n",
        )
        .unwrap();
        assert_eq!(said.layout_of("doing"), Some(Preset::AgentTask));
        assert_eq!(said.layout_of("review"), None, "none, said");
        assert_eq!(said.layout_of("todo"), None, "a board that says, says for every column");
        assert_eq!(said.layout_of("done"), None);
        assert_eq!(said.bad_layouts, [(5, "`big` is no layout: review, agent-task or none".to_string())]);
    }

    #[test]
    fn a_column_s_layout_is_written_in_its_place_and_nothing_else() {
        // A board with none: only the one set is written.
        let first = set_layout("columns: [todo, doing, review]   # ours\n", "doing", Some(Preset::AgentTask)).unwrap();
        assert_eq!(first, "columns: [todo, doing, review]   # ours\nlayouts:\n  doing: agent-task\n");
        let set = set_layout(&first, "review", Some(Preset::Review)).unwrap();
        let changed = set_layout(&set, "review", None).unwrap();
        assert_eq!(changed, set.replace("  review: review", "  review: none"), "only its line");
        let added = set_layout(&changed, "todo", Some(Preset::Review)).unwrap();
        assert!(added.ends_with("  doing: agent-task\n  review: none\n  todo: review\n"), "{added}");
        assert_eq!(BoardConfig::from_raw(&added).unwrap().layout_of("todo"), Some(Preset::Review));
        assert!(set_layout(&set, "nowhere", None).is_err(), "a column the board does not have");
        // Renamed, a column keeps its layout; deleted, its layout goes.
        let renamed = rename_column(&set, "review", "qa").unwrap();
        assert_eq!(BoardConfig::from_raw(&renamed).unwrap().layout_of("qa"), Some(Preset::Review));
        let on_defaults = rename_column("columns: [todo, review, done]\n", "review", "qa").unwrap();
        assert_eq!(BoardConfig::from_raw(&on_defaults).unwrap().layout_of("qa"), None, "{on_defaults}");
        let deleted = delete_column(&set, "doing").unwrap();
        assert!(!deleted.contains("doing"), "{deleted}");
    }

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
            "# defaults\ncolumns: [next, ongoing, review, done]\n",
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
    fn a_hook_s_command_may_be_several_lines_kept_whatever_the_board_s_edits() {
        let raw = "columns: [todo, review, done]\nhooks:\n  on_status:\n    review:\n      - |\n        cargo test\n        cargo clippy\n    done:\n      - name: land\n        cmd: |\n          for i in 1 2 3; do\n            git merge --ff-only \"$TASK_BRANCH\" && exit 0\n\n            # main moved on\n          done\n          exit 1\n      - git push\n";
        let config = BoardConfig::from_raw(raw).unwrap();
        assert_eq!(cmds(hooks_for(&config, None, "review")), ["cargo test\ncargo clippy\n"]);
        let script =
            "for i in 1 2 3; do\n  git merge --ff-only \"$TASK_BRANCH\" && exit 0\n\n  # main moved on\ndone\nexit 1\n";
        assert_eq!(cmds(hooks_for(&config, None, "done")), [script, "git push"]);
        let block = &raw[raw.find("        cmd: |").unwrap()..];
        let renamed = rename_column(raw, "done", "shipped").unwrap();
        assert!(renamed.ends_with(&format!("    shipped:\n      - name: land\n{block}")), "{renamed}");
        let laid_out = set_layout(raw, "review", Some(Preset::Review)).unwrap();
        assert!(laid_out.starts_with(raw), "{laid_out}");
        let deleted = delete_column(raw, "review").unwrap();
        assert!(deleted.ends_with(&raw[raw.find("    done:").unwrap()..]), "{deleted}");
        assert!(!deleted.contains("cargo clippy"), "its own block goes with it");
    }

    #[test]
    fn a_hook_is_said_by_its_name_else_its_command_s_first_line() {
        let hook = |name: Option<&str>, cmd: &str| Hook { name: name.map(String::from), cmd: cmd.into() };
        assert_eq!(hook(Some("land"), "for i in 1 2 3; do\n  x\ndone\n").title(), "land");
        assert_eq!(hook(None, "git push").title(), "git push");
        assert_eq!(hook(None, "cargo test\n").title(), "cargo test", "a block of one line");
        assert_eq!(hook(None, "\nm=main  \nfor i in 1 2 3; do\n").title(), "m=main \u{2026}", "more lines");
    }

    #[test]
    fn a_hook_s_command_is_shown_as_written_less_its_last_line_breaks() {
        let hook = |cmd: &str| Hook { name: None, cmd: cmd.into() };
        assert_eq!(hook("git push").written(), "git push");
        assert_eq!(hook("for i in 1; do\n  x\ndone\n\n").written(), "for i in 1; do\n  x\ndone");
        assert_eq!(hook("x\r\n").written(), "x");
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
