//! Search the vault (⇧⌘F; decisions.md §6, `mockups/atelier-search.html`): the phrase you type,
//! found in every task's title, body and commands (its `## Commands` list, and the commands your
//! own log has that the list does not, §8), each line it is on said with where it is
//! (`body :8`, `cmd :41`). Go to (⌘P) finds a task by its name; this finds it by what is written.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::time::SystemTime;

use crate::command_log;
use crate::distil;
use crate::task::{Task, TaskId};
use crate::vault::{self, Vault};

/// The most tasks shown, and lines shown for each; the footer counts all of them.
pub const MAX_TASKS: usize = 6;
pub const MAX_LINES: usize = 3;
/// The last commands of a task's log searched.
pub const LOG_ENTRIES: usize = 500;
/// A line whose match ends past this many characters starts a little before it, cut with `…`;
const SHOWN: usize = 72;
const BEFORE: usize = 20;
/// and no line shown is longer than this.
const MAX_CHARS: usize = 200;

/// Where a task sits: its board and column, done or not, and when its file last changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub id: TaskId,
    pub board: String,
    pub column: String,
    pub done: bool,
    pub modified: Option<SystemTime>,
}

/// Where in a task a line is: its title, a line of its file (counted from 1), or your log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Title,
    Body(usize),
    Command(usize),
    Log,
}

impl At {
    /// As a result says it: `title`, `body :8`, `cmd :41`, `log`.
    pub fn label(self) -> String {
        match self {
            At::Title => "title".into(),
            At::Body(line) => format!("body :{line}"),
            At::Command(line) => format!("cmd :{line}"),
            At::Log => "log".into(),
        }
    }
}

/// A task as search reads it: where it sits, and the lines it can be found by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
    pub card: Card,
    title: Option<String>,
    lines: Vec<(At, String)>,
}

impl Doc {
    /// `text` is its file; `ran` the commands your log has for it, latest first.
    pub fn new(card: Card, text: &str, ran: &[String]) -> Doc {
        let task = Task::from_raw(text).ok();
        let title = task.as_ref().and_then(Task::title).map(String::from);
        let parts = task.as_ref().map(Task::parts);
        let within = |range: &Option<Range<usize>>, at: usize| range.as_ref().is_some_and(|range| range.contains(&at));
        let mut lines = Vec::new();
        // The commands the list has, as they count: your log's are said only when it does not.
        let mut listed = HashSet::new();
        let mut start = 0;
        for (number, line) in text.split_inclusive('\n').enumerate() {
            let at = start;
            start += line.len();
            let number = number + 1;
            let line = line.trim_end_matches(['\n', '\r']);
            let Some(parts) = &parts else {
                // Not a task file Atelier can read: every line is its text.
                lines.extend(Some(plain(line)).filter(|shown| !shown.is_empty()).map(|s| (At::Body(number), s.into())));
                continue;
            };
            if at < parts.body_start || parts.headings.iter().any(|heading| heading.start == at) {
                continue;
            }
            if parts.title.as_ref().is_some_and(|title| title.start == at) {
                lines.extend(title.clone().map(|title| (At::Title, title)));
            } else if within(&parts.commands, at) {
                let command = command_of(line);
                if !command.is_empty() {
                    listed.insert(distil::key(command));
                    lines.push((At::Command(number), command.to_string()));
                }
            } else if !plain(line).is_empty() && !crate::task::lone_comment(line) {
                lines.push((At::Body(number), plain(line).to_string()));
            }
        }
        for command in ran {
            let key = distil::key(command);
            if !key.is_empty() && listed.insert(key.clone()) {
                lines.push((At::Log, key));
            }
        }
        Doc { card, title, lines }
    }
}

/// A line without its markdown: a list's or a quote's marker, a heading's `#`s.
fn plain(line: &str) -> &str {
    let mut line = line.trim();
    for marker in ["- [ ] ", "- [x] ", "- [X] ", "- ", "* ", "+ ", "> "] {
        if let Some(rest) = line.strip_prefix(marker) {
            line = rest.trim_start();
            break;
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with(". ") {
        line = line[digits + 2..].trim_start();
    }
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
    if hashes > 0 && line[hashes..].starts_with(' ') {
        line = line[hashes..].trim_start();
    }
    line
}

/// A `## Commands` line's command: ``- `cargo test` · ok`` is `cargo test`.
fn command_of(line: &str) -> &str {
    let line = plain(line);
    line.strip_prefix('`').and_then(|rest| rest.split_once('`')).map_or(line, |(command, _)| command)
}

/// Where `needle` (lowercase) is in `text`, letters in any case, each once.
fn marks(text: &str, needle: &[u8]) -> Vec<Range<usize>> {
    let (text, mut marks, mut at) = (text.as_bytes(), Vec::new(), 0);
    while at + needle.len() <= text.len() {
        // A match never starts inside a character: the needle's first byte is never a
        // continuation byte, and the text's are never matched by it.
        if text[at].to_ascii_lowercase() == needle[0] && text[at..at + needle.len()].eq_ignore_ascii_case(needle) {
            marks.push(at..at + needle.len());
            at += needle.len();
        } else {
            at += 1;
        }
    }
    marks
}

/// Whether `needle` (lowercase) is in `text`, letters in any case.
fn has(text: &str, needle: &[u8]) -> bool {
    text.as_bytes()
        .windows(needle.len())
        .any(|window| window[0].to_ascii_lowercase() == needle[0] && window.eq_ignore_ascii_case(needle))
}

/// A line as shown: one whose match is far in starts a little before it, and none is too long.
fn snippet(text: &str, marks: Vec<Range<usize>>) -> Line {
    let (mut text, mut marks) = (text.to_string(), marks);
    if let Some(first) = marks.first().cloned()
        && text[..first.end].chars().count() > SHOWN
    {
        let keep = text[..first.start].chars().count().saturating_sub(BEFORE);
        let cut = text.char_indices().nth(keep).map_or(first.start, |(at, _)| at);
        let ellipsis = '\u{2026}';
        let shift = |at: usize| at - cut + ellipsis.len_utf8();
        text = format!("{ellipsis}{}", &text[cut..]);
        marks = marks.into_iter().map(|mark| shift(mark.start)..shift(mark.end)).collect();
    }
    if let Some((end, _)) = text.char_indices().nth(MAX_CHARS) {
        text.truncate(end);
        marks.retain(|mark| mark.end <= end);
    }
    Line { at: At::Body(0), text, marks }
}

/// A line found: where it is, its text as shown, and where the phrase is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub at: At,
    pub text: String,
    pub marks: Vec<Range<usize>>,
}

/// A task found, with its first lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub card: Card,
    /// Its title, else its id.
    pub name: String,
    pub lines: Vec<Line>,
}

/// What a search found: the first tasks, and how many lines, tasks and boards in all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    pub found: Vec<Found>,
    pub matches: usize,
    pub tasks: usize,
    pub boards: usize,
}

/// The tasks that have `query` (trimmed, letters in any case), unfinished ones first, the latest
/// changed first.
pub fn search(docs: &[Doc], query: &str) -> Results {
    let needle = query.trim().to_ascii_lowercase().into_bytes();
    if needle.is_empty() {
        return Results::default();
    }
    // Counted first, every task; the lines made only for the few shown.
    let mut hit: Vec<(&Doc, usize)> = docs
        .iter()
        .map(|doc| (doc, doc.lines.iter().filter(|(_, text)| has(text, &needle)).count()))
        .filter(|(_, count)| *count > 0)
        .collect();
    let boards: HashSet<&str> = hit.iter().map(|(doc, _)| doc.card.board.as_str()).collect();
    let (matches, tasks, boards) = (hit.iter().map(|(_, count)| count).sum(), hit.len(), boards.len());
    hit.sort_by_key(|(doc, _)| (doc.card.done, Reverse(doc.card.modified), &doc.card.id));
    let found = hit
        .into_iter()
        .take(MAX_TASKS)
        .map(|(doc, _)| Found {
            card: doc.card.clone(),
            name: doc.title.clone().unwrap_or_else(|| doc.card.id.to_string()),
            lines: doc
                .lines
                .iter()
                .filter(|(_, text)| has(text, &needle))
                .take(MAX_LINES)
                .map(|(at, text)| Line { at: *at, ..snippet(text, marks(text, &needle)) })
                .collect(),
        })
        .collect();
    Results { found, matches, tasks, boards }
}

/// The footer's count: `7 matches in 4 tasks · 2 boards`.
pub fn counted(results: &Results) -> String {
    let some = crate::words::count;
    match results.matches {
        0 => "no matches".into(),
        1 => format!("1 match in {} \u{b7} {}", some(results.tasks, "task"), some(results.boards, "board")),
        matches => {
            format!("{matches} matches in {} \u{b7} {}", some(results.tasks, "task"), some(results.boards, "board"))
        }
    }
}

/// Where every task of `vault` sits: taken where the vault is, the files read elsewhere.
pub fn cards(vault: &Vault) -> Vec<Card> {
    let mut cards = Vec::new();
    for board in vault.boards() {
        let last = board.config().done();
        for task in board.tasks() {
            let column = board.column_of(task).to_string();
            let done = Some(column.as_str()) == last;
            cards.push(Card { id: task.id.clone(), board: board.name().into(), column, done, modified: task.modified });
        }
    }
    cards
}

/// The tasks at `cards` of the vault at `root` as search reads them: each file, and your log's
/// commands, read in parallel.
pub fn read(root: &Path, cards: &[Card]) -> Vec<Doc> {
    // Only the tasks that have a log are read for one: most have none.
    let logged: HashSet<String> = std::fs::read_dir(root.join(".atelier/log"))
        .map(|logs| logs.filter_map(|log| log.ok()?.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    vault::in_parallel(cards, |card| {
        let path = root.join(vault::task_path(&card.board, &card.id));
        // A file gone since the vault was read is found by nothing.
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let ran: Vec<String> = match logged.contains(&format!("{}.jsonl", card.id)) {
            true => {
                let entries =
                    command_log::read_last(&command_log::path(root, &card.id), LOG_ENTRIES).unwrap_or_default();
                entries.into_iter().rev().map(|entry| entry.command).collect()
            }
            false => Vec::new(),
        };
        Doc::new(card.clone(), &text, &ran)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn card(id: &str, board: &str, column: &str, minutes: u64) -> Card {
        Card {
            id: TaskId::parse(id).unwrap(),
            board: board.into(),
            column: column.into(),
            done: column == "done",
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(minutes * 60)),
        }
    }

    const PANE_LAYOUT: &str = "---\nstatus: review\ntags: [worktree]\n---\n# Persist pane layout per task\n\n## Spec\n\n- Each pane starts in the task's Worktree, not the repo root.\n\n## Commands\n\n- `git worktree add ../wt/pane-layout task/pane-layout` · ran\n- `cargo test` · ok · 41 passed\n";

    fn shown(found: &Found) -> Vec<(String, &str)> {
        found.lines.iter().map(|line| (line.at.label(), line.text.as_str())).collect()
    }

    #[test]
    fn a_comment_alone_on_its_line_is_not_text() {
        let raw = Task::template("Undo moves", "todo", "2026-12-05", "Moves undo. <!-- not alone -->").unwrap();
        let doc = Doc::new(card("undo", "b", "todo", 1), &raw, &[]);
        assert!(search(std::slice::from_ref(&doc), "rewrites").found.is_empty(), "the template's hint");
        assert_eq!(search(std::slice::from_ref(&doc), "not alone").found.len(), 1, "inside a line, it is the line's");
    }

    #[test]
    fn a_task_is_found_by_its_title_body_and_commands_each_line_said_where() {
        let doc = Doc::new(card("pane-layout", "monom-core", "review", 1), PANE_LAYOUT, &[]);
        let results = search(std::slice::from_ref(&doc), "worktree");
        assert_eq!(results.found.len(), 1);
        let found = &results.found[0];
        assert_eq!(found.name, "Persist pane layout per task");
        assert_eq!(
            shown(found),
            [
                ("body :9".to_string(), "Each pane starts in the task's Worktree, not the repo root."),
                ("cmd :13".to_string(), "git worktree add ../wt/pane-layout task/pane-layout"),
            ],
            "its frontmatter is not its text; a list item without its marker, a command without its outcome"
        );
        assert_eq!(found.lines[0].marks, vec![(31..39)], "letters in any case");
        assert_eq!(found.lines[1].marks, vec![(4..12)]);
        let by_title = search(std::slice::from_ref(&doc), "  PANE layout ");
        assert_eq!(shown(&by_title.found[0]), [("title".to_string(), "Persist pane layout per task")]);
        assert_eq!(by_title.found[0].lines[0].marks, vec![(8..19)], "the phrase as typed, trimmed");
        let twice = search(std::slice::from_ref(&doc), "pane-layout");
        assert_eq!(twice.matches, 1, "a line counts once");
        assert_eq!(twice.found[0].lines[0].marks.len(), 2, "each place in it marked");
        assert!(search(std::slice::from_ref(&doc), "spec").found.is_empty(), "a section's heading is not its text");
        assert!(search(std::slice::from_ref(&doc), " ").found.is_empty(), "nothing typed finds nothing");
    }

    #[test]
    fn your_log_adds_the_commands_the_list_does_not_have() {
        let ran = ["cd ~/wt && cargo   test".to_string(), "git worktree prune".to_string()];
        let doc = Doc::new(card("pane-layout", "monom-core", "review", 1), PANE_LAYOUT, &ran);
        let found = &search(std::slice::from_ref(&doc), "worktree").found[0];
        assert_eq!(found.lines.len(), 3);
        assert_eq!((found.lines[2].at, found.lines[2].text.as_str()), (At::Log, "git worktree prune"));
        let cargo = search(std::slice::from_ref(&doc), "cargo");
        assert_eq!(cargo.matches, 1, "a command the list has is said once, as the list says it");
    }

    #[test]
    fn unfinished_tasks_come_first_the_latest_changed_first_and_the_footer_counts_all() {
        let task = |title: &str, lines: usize| {
            let body: String = (0..lines).map(|n| format!("worktree note {n}\n")).collect();
            format!("---\nstatus: todo\n---\n# {title}\n\n## Spec\n\n{body}")
        };
        let docs = [
            Doc::new(card("old", "infra", "todo", 1), &task("Old", 1), &[]),
            Doc::new(card("signed", "monom-core", "done", 9), &task("Signed", 1), &[]),
            Doc::new(card("new", "monom-core", "in-progress", 5), &task("New", 5), &[]),
            Doc::new(card("other", "monom-core", "todo", 7), &task("Other", 0), &[]),
        ];
        let results = search(&docs, "worktree");
        let names: Vec<&str> = results.found.iter().map(|found| found.name.as_str()).collect();
        assert_eq!(names, ["New", "Old", "Signed"]);
        assert_eq!(results.found[0].lines.len(), MAX_LINES, "the first lines, in the file's order");
        assert_eq!(results.found[0].lines[0].at, At::Body(8));
        assert_eq!((results.matches, results.tasks, results.boards), (7, 3, 2));
        assert_eq!(counted(&results), "7 matches in 3 tasks \u{b7} 2 boards");
        let one = Results { matches: 1, tasks: 1, boards: 1, ..Results::default() };
        assert_eq!(counted(&one), "1 match in 1 task \u{b7} 1 board");
        assert_eq!(counted(&Results::default()), "no matches");
    }

    #[test]
    fn a_long_line_is_cut_so_its_match_shows() {
        let long = format!("---\nstatus: todo\n---\n# Long\n\n{} the worktree here\n", "word ".repeat(40));
        let doc = Doc::new(card("long", "infra", "todo", 1), &long, &[]);
        let line = &search(std::slice::from_ref(&doc), "worktree").found[0].lines[0];
        assert!(line.text.starts_with('\u{2026}'), "cut before it: {}", line.text);
        assert_eq!(&line.text[line.marks[0].clone()], "worktree");
        assert!(line.text.chars().count() < 80, "it starts near its match: {}", line.text);
    }
}
