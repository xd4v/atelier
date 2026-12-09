//! A task: one markdown file in a board folder (decisions.md §3).
//!
//! A `Task` keeps the file's exact text. Reading it gives typed fields; every edit rewrites only
//! the lines it owns, then reads the result back and refuses the edit if anything else changed.

mod body;
pub(crate) mod frontmatter;
mod id;

use std::ops::Range;
use std::path::Path;
use std::{fmt, io};

pub use frontmatter::{ParseError, Value};
pub use id::{InvalidId, TaskId, is_slug};

use crate::fs::write_atomic;
use body::Body;
use frontmatter::Frontmatter;

/// Where a task file's parts are, as byte ranges of its text: its body's start, its `# title`
/// line, and each section's `##` line.
pub(crate) struct Parts {
    pub body_start: usize,
    pub title: Option<Range<usize>>,
    pub headings: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    raw: String,
    frontmatter: Frontmatter,
    body: Body,
}

/// An edit Atelier refused: the request was not valid, or the result would have changed more
/// than the edit owns. The file is left untouched either way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    Invalid(String),
    Unverified(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::Invalid(why) => write!(f, "{why}"),
            EditError::Unverified(why) => write!(f, "edit refused, it would have changed more than it should: {why}"),
        }
    }
}

impl std::error::Error for EditError {}

/// Reading or editing a task file on disk failed.
#[derive(Debug)]
pub enum FileError {
    Io(io::Error),
    Edit(EditError),
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileError::Io(e) => write!(f, "{e}"),
            FileError::Edit(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FileError {}

/// Whether `line` is a comment alone (`<!-- … -->`, the template's hint): no text of the task, so
/// drawn quiet and never found by search. One inside a line is the line's.
pub fn lone_comment(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("<!--") && line.ends_with("-->")
}

impl Task {
    /// A task, from any file: what its frontmatter and body say, read forgivingly; a file with
    /// none says nothing but its text (CLAUDE.md "One sentence per concept").
    pub fn from_raw(raw: &str) -> Task {
        let frontmatter = frontmatter::parse(raw);
        let body = body::parse(raw, frontmatter.body_start);
        Task { raw: raw.to_string(), frontmatter, body }
    }

    /// The contents of a new task file: its status and creation date, then `template` with its
    /// title and spec (`crate::template`, decisions.md §3).
    pub fn template(template: &str, title: &str, status: &str, created: &str, spec: &str) -> Result<String, EditError> {
        let title = folded(title, "a title")?;
        let status = one_line(status, "a status")?.to_string();
        if !is_date(created) {
            return Err(EditError::Invalid(format!("`{created}` is not a date: use YYYY-MM-DD")));
        }
        let body = crate::template::body(template, &title, spec);
        let mut task = Task::from_raw(&body);
        // Its own frontmatter (default tags, ...) kept, the status and date set in it; else theirs.
        if task.frontmatter.closing.is_none() {
            let status = Value::Text(status).to_inline();
            return Ok(format!("---\nstatus: {status}\ncreated: {created}\n---\n\n{body}"));
        }
        task.set_field("status", Value::Text(status))?;
        task.set_field("created", Value::Text(created.to_string()))?;
        Ok(task.to_raw().to_string())
    }

    pub fn load(path: &Path) -> Result<Task, FileError> {
        let raw = std::fs::read_to_string(path).map_err(FileError::Io)?;
        Ok(Task::from_raw(&raw))
    }

    /// Edits the file at `path`: reads it fresh from disk, applies `edit`, and writes it back
    /// atomically right away, so a change made by someone else since Atelier last read it is never
    /// lost. Atelier's writers hold a lock across the read and the write, so two of its edits never
    /// overwrite each other. Nothing is written when the edit fails or changes nothing.
    pub fn edit_file(path: &Path, edit: impl FnOnce(&mut Task) -> Result<(), EditError>) -> Result<Task, FileError> {
        let _lock = crate::fs::lock(path).map_err(FileError::Io)?;
        let before = Task::load(path)?;
        let mut task = before.clone();
        edit(&mut task).map_err(FileError::Edit)?;
        if task.raw != before.raw {
            write_atomic(path, task.raw.as_bytes()).map_err(FileError::Io)?;
        }
        Ok(task)
    }

    /// Where its parts are in its text.
    pub(crate) fn parts(&self) -> Parts {
        Parts {
            body_start: self.frontmatter.body_start,
            title: self.body.title.as_ref().map(|title| title.line.clone()),
            headings: self.body.sections.iter().map(|span| span.heading.clone()).collect(),
        }
    }

    /// The file's exact text.
    pub fn to_raw(&self) -> &str {
        &self.raw
    }

    pub fn title(&self) -> Option<&str> {
        self.body.title.as_ref().map(|t| t.text.as_str()).filter(|t| !t.is_empty())
    }

    /// Every frontmatter field, in the file's order.
    pub fn fields(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.frontmatter.entries.iter().map(|entry| (entry.key.as_str(), &entry.value))
    }

    /// A frontmatter value as written, for keys Atelier has no accessor for.
    pub fn field(&self, key: &str) -> Option<&Value> {
        self.frontmatter.get(key).map(|e| &e.value)
    }

    pub fn status(&self) -> Option<&str> {
        self.text("status")
    }

    pub fn assignee(&self) -> Option<&str> {
        self.text("assignee")
    }

    pub fn branch(&self) -> Option<&str> {
        self.text("branch")
    }

    pub fn created(&self) -> Option<&str> {
        self.text("created")
    }

    pub fn tags(&self) -> Vec<&str> {
        self.list("tags")
    }

    pub fn repos(&self) -> Vec<&str> {
        self.list("repos")
    }

    pub fn agent_sessions(&self) -> Vec<&str> {
        self.list("agent_sessions")
    }

    /// The text under any `## <name>` heading, its name in any case, as written: what
    /// `atl task section` prints (a PR's body from `## Implementation`).
    pub fn section_named(&self, name: &str) -> Option<&str> {
        self.body.named(name).map(|s| &self.raw[s.content.clone()])
    }

    /// Its sections in the file's order, by name, each with its text as written.
    pub fn sections(&self) -> impl Iterator<Item = (&str, &str)> {
        self.body.sections.iter().map(|s| (s.name.trim(), &self.raw[s.content.clone()]))
    }

    pub fn set_status(&mut self, status: &str) -> Result<(), EditError> {
        let status = one_line(status, "a status")?;
        self.set_field("status", Value::Text(status.to_string()))
    }

    pub fn set_field(&mut self, key: &str, value: Value) -> Result<(), EditError> {
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return Err(EditError::Invalid(format!("`{key}` is not a valid key: use letters, digits, `_` and `-`")));
        }
        let new_raw = frontmatter::set(&self.raw, &self.frontmatter, key, &value);
        self.commit(new_raw, Change::Field(key), |task| task.field(key) == Some(&value))
    }

    pub fn set_title(&mut self, title: &str) -> Result<(), EditError> {
        let title = folded(title, "a title")?;
        let new_raw = body::set_title(&self.raw, self.frontmatter.body_start, &self.body, &title);
        self.commit(new_raw, Change::Title, |task| task.title() == Some(title.as_str()))
    }

    /// Accepts `new_raw` only if, read back, it changed nothing but `change`, and `target_ok`
    /// confirms the changed part says what the edit meant.
    fn commit(
        &mut self,
        new_raw: String,
        change: Change<'_>,
        target_ok: impl FnOnce(&Task) -> bool,
    ) -> Result<(), EditError> {
        let unverified = |why: &str| Err(EditError::Unverified(why.to_string()));
        let new = Task::from_raw(&new_raw);
        match change {
            Change::Field(key) => {
                if self.body_text() != new.body_text() {
                    return unverified("the body changed");
                }
                let others = |task: &Task| {
                    task.frontmatter
                        .entries
                        .iter()
                        .filter(|e| e.key != key)
                        .map(|e| (e.key.clone(), e.value.clone()))
                        .collect::<Vec<_>>()
                };
                if others(self) != others(&new) {
                    return unverified("another frontmatter key changed");
                }
            }
            Change::Title => {
                if self.frontmatter_text() != new.frontmatter_text() {
                    return unverified("the frontmatter changed");
                }
                if self.sections_text() != new.sections_text() {
                    return unverified("a section changed");
                }
            }
        }
        if !target_ok(&new) {
            return unverified("the result does not read back as intended");
        }
        *self = new;
        Ok(())
    }

    fn text(&self, key: &str) -> Option<&str> {
        match self.field(key)? {
            Value::Text(text) if !text.is_empty() => Some(text),
            _ => None,
        }
    }

    fn list(&self, key: &str) -> Vec<&str> {
        match self.field(key) {
            Some(Value::List(items)) => items.iter().map(String::as_str).collect(),
            Some(Value::Text(text)) if !text.is_empty() => vec![text],
            _ => Vec::new(),
        }
    }

    fn frontmatter_text(&self) -> &str {
        &self.raw[..self.frontmatter.body_start]
    }

    pub(crate) fn body_text(&self) -> &str {
        &self.raw[self.frontmatter.body_start..]
    }

    /// Every section by name and content. Trailing blank lines do not count.
    fn sections_text(&self) -> Vec<(&str, &str)> {
        self.body.sections.iter().map(|s| (s.name.as_str(), self.raw[s.content.clone()].trim_end())).collect()
    }
}

/// `text` trimmed, refused if empty or if it spans lines.
fn one_line<'a>(text: &'a str, what: &str) -> Result<&'a str, EditError> {
    let text = text.trim();
    if text.is_empty() || text.contains(['\n', '\r']) {
        return Err(EditError::Invalid(format!("{what} is one non-empty line")));
    }
    Ok(text)
}

/// A title typed in place of `shown` (renamed in place): folded to one line, as it would be
/// written; nothing to write if it is empty or the same.
pub fn retitled(shown: &str, typed: &str) -> Option<String> {
    folded(typed, "a title").ok().filter(|title| title != shown)
}

/// `text` with every run of whitespace, line breaks included, folded into one space.
fn folded(text: &str, what: &str) -> Result<String, EditError> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err(EditError::Invalid(format!("{what} cannot be empty")));
    }
    Ok(text)
}

/// A real calendar date written `YYYY-MM-DD`.
fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| if i == 4 || i == 7 { *b == b'-' } else { b.is_ascii_digit() });
    if !shaped {
        return false;
    }
    let number = |range: std::ops::Range<usize>| text[range].parse::<u32>().unwrap_or(0);
    let (year, month, day) = (number(0..4), number(5..7), number(8..10));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// The one part of a file an edit may change.
#[derive(Clone, Copy, Debug)]
enum Change<'a> {
    Field(&'a str),
    Title,
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = "---
status: in-progress          # columns are defined per board
tags: [auth, backend]
assignee: david
repos: [github.com/org/api, github.com/org/web]   # zero, one or several
branch: task/fix-auth
agent_sessions: [claude:abc123]
created: 2026-12-01
---

# Fix token refresh race

## Spec
Requirements.

## Decisions
- 2026-12-01: chose X over Y

## Commands
- `cargo test` · ok · 41 passed
";

    fn task() -> Task {
        Task::from_raw(EXAMPLE)
    }

    /// The lines that differ between two texts with the same number of lines.
    fn changed_lines(before: &str, after: &str) -> Vec<String> {
        assert_eq!(before.lines().count(), after.lines().count(), "{after}");
        before.lines().zip(after.lines()).filter(|(a, b)| a != b).map(|(_, b)| b.to_string()).collect()
    }

    #[test]
    fn a_template_reads_back_as_what_was_asked() {
        let raw = Task::template(
            crate::template::DEFAULT,
            "  Undo for\ntask moves ",
            "todo",
            "2026-12-02",
            "Moves can be undone.\n",
        )
        .unwrap();
        assert_eq!(
            raw,
            "---\nstatus: todo\ncreated: 2026-12-02\n---\n\n# Undo for task moves\n\n## Spec\nMoves can be undone.\n\n\
             ## Implementation\n<!-- the agent moves the task as its work goes, without asking: to ongoing when it starts the work, to review with its summary of the work here (rewritten each time), to done when the person says it is merged -->\n\n\
             ## Open questions\n"
        );
        let task = Task::from_raw(&raw);
        assert_eq!(
            (task.title(), task.status(), task.created()),
            (Some("Undo for task moves"), Some("todo"), Some("2026-12-02"))
        );

        let bare = Task::template(crate::template::DEFAULT, "T", "no", "2026-12-02", "").unwrap();
        assert!(
            bare.starts_with("---\nstatus: \"no\"\ncreated: 2026-12-02\n---\n\n# T\n\n## Spec\n\n## Implementation\n"),
            "{bare}"
        );
        assert!(!bare.contains("## Decisions"), "Decisions is yours to add to your own template");
        assert!(Task::template(crate::template::DEFAULT, " ", "todo", "2026-12-02", "").is_err());
        assert!(Task::template(crate::template::DEFAULT, "T", "todo", "02/12/2026", "").is_err());
        // A template's own frontmatter is kept, its status and date set in it.
        let tagged = Task::template("---\ntags: [ux]\n---\n\n# {title}\n", "T", "todo", "2026-12-02", "").unwrap();
        assert_eq!(tagged, "---\ntags: [ux]\nstatus: todo\ncreated: 2026-12-02\n---\n\n# T\n");
    }

    #[test]
    fn any_section_is_found_by_its_name_in_any_case() {
        let raw = "---\n---\n# T\n\n## Spec\nDo it.\n\n##  Open Questions \n- why?\n\n```\n## Fenced\n```\n";
        let task = Task::from_raw(raw);
        assert_eq!(task.section_named("open questions"), Some("- why?\n\n```\n## Fenced\n```\n"));
        assert_eq!(task.section_named("Spec"), Some("Do it.\n\n"));
        assert_eq!(task.section_named("Fenced"), None, "a heading in a fence is text");
        assert_eq!(task.section_named("Implementation"), None);
    }

    #[test]
    fn reads_the_spec_example() {
        let task = task();
        assert_eq!(task.title(), Some("Fix token refresh race"));
        assert_eq!(task.status(), Some("in-progress"));
        assert_eq!(task.assignee(), Some("david"));
        assert_eq!(task.branch(), Some("task/fix-auth"));
        assert_eq!(task.created(), Some("2026-12-01"));
        assert_eq!(task.tags(), ["auth", "backend"]);
        assert_eq!(task.repos(), ["github.com/org/api", "github.com/org/web"]);
        assert_eq!(task.agent_sessions(), ["claude:abc123"]);
        assert_eq!(task.section_named("Spec"), Some("Requirements.\n\n"));
        let names: Vec<&str> = task.sections().map(|(name, _)| name).collect();
        assert_eq!(names, ["Spec", "Decisions", "Commands"]);
        assert_eq!(task.to_raw(), EXAMPLE);
    }

    #[test]
    fn missing_and_empty_fields_read_as_absent() {
        let task = Task::from_raw("---\nassignee:\ntags: solo\n---\n");
        assert_eq!((task.status(), task.assignee(), task.title()), (None, None, None));
        assert_eq!(task.tags(), ["solo"]);
        assert_eq!(task.repos(), Vec::<&str>::new());
    }

    #[test]
    fn a_status_change_is_one_line() {
        let mut task = task();
        task.set_status("review").unwrap();
        assert_eq!(task.status(), Some("review"));
        assert_eq!(
            changed_lines(EXAMPLE, task.to_raw()),
            ["status: review               # columns are defined per board"]
        );
        task.set_status("in-progress").unwrap();
        assert_eq!(task.to_raw(), EXAMPLE);
    }

    #[test]
    fn set_field_keeps_unknown_keys_and_adds_new_ones_last() {
        let mut task = Task::from_raw("---\nmine: [x]\nstatus: todo\n---\n");
        task.set_field("assignee", Value::Text("marie".into())).unwrap();
        assert_eq!(task.to_raw(), "---\nmine: [x]\nstatus: todo\nassignee: marie\n---\n");
        assert_eq!(task.field("mine"), Some(&Value::List(vec!["x".into()])));
    }

    #[test]
    fn invalid_edits_are_refused_and_change_nothing() {
        let mut task = task();
        for result in [
            task.set_status(""),
            task.set_status("in progress\nnow"),
            task.set_field("bad key", Value::Text("x".into())),
            task.set_title("  "),
        ] {
            assert!(matches!(result, Err(EditError::Invalid(_))), "{result:?}");
        }
        assert_eq!(task.to_raw(), EXAMPLE);
    }

    #[test]
    fn a_task_is_created_on_a_real_calendar_day() {
        for date in ["2 Dec", "2026-13-01", "2026-12-32", "2026-00-10", "2026-02-29"] {
            assert!(Task::template(crate::template::DEFAULT, "T", "todo", date, "").is_err(), "{date}");
        }
        assert!(Task::template(crate::template::DEFAULT, "T", "todo", "2028-02-29", "").is_ok(), "a leap day");
    }

    #[test]
    fn set_title_rewrites_the_heading() {
        let mut task = task();
        task.set_title("Fix the refresh race").unwrap();
        assert_eq!(task.title(), Some("Fix the refresh race"));
        assert_eq!(changed_lines(EXAMPLE, task.to_raw()), ["# Fix the refresh race"]);
    }

    #[test]
    fn a_title_typed_over_the_shown_one_is_kept_folded_unless_empty_or_the_same() {
        assert_eq!(retitled("Fix auth", "  Fix the\n refresh race ").as_deref(), Some("Fix the refresh race"));
        assert_eq!(retitled("Fix auth", " Fix  auth "), None, "the same, once folded");
        assert_eq!(retitled("Fix auth", " \t"), None, "emptied: the title stays");
    }

    #[test]
    fn an_edit_that_would_touch_more_is_refused() {
        let mut task = task();
        let tampered =
            EXAMPLE.replace("status: in-progress", "status: review").replace("assignee: david", "assignee: marie");
        let result = task.commit(tampered, Change::Field("status"), |_| true);
        assert!(matches!(result, Err(EditError::Unverified(_))), "{result:?}");
        assert_eq!(task.to_raw(), EXAMPLE);

        let tampered = EXAMPLE.replace("# Fix token refresh race", "# Fixed").replace("Requirements.", "Changed.");
        let result = task.commit(tampered, Change::Title, |_| true);
        assert!(matches!(result, Err(EditError::Unverified(_))), "a title edit that touches a section: {result:?}");
    }
}
