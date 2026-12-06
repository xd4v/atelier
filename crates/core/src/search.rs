//! Search the vault (⇧⌘F; decisions.md §6, `mockups/atelier-search.html`): the phrase you type,
//! found in every task's title and task file, each line it is on said with where it is: its
//! section and line (`spec :8`, `impl :3`).
//! Go to (⌘P) finds a task by its name; this finds it by what is written.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use crate::task::{Task, TaskId};
use crate::vault::{self, Vault};

/// The most tasks shown, and lines shown for each; the footer counts all of them.
pub const MAX_TASKS: usize = 6;
pub const MAX_LINES: usize = 3;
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

/// Where in a task a line is: its title, or a line of its file (counted from 1), before any
/// section or in one, named by its heading's first word (`spec`; `impl` for Implementation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    Title,
    Body(usize),
    Section(Arc<str>, usize),
    /// A line a terminal pane of its space shows or showed: its pane, named as its tab is
    /// (`shell`, `pi`), and which place of the phrase in that pane it is, the oldest first.
    Terminal {
        pane: u64,
        name: Arc<str>,
        nth: usize,
    },
}

impl At {
    /// As a result says it: `title`, `body :8`, `spec :8`.
    pub fn label(&self) -> String {
        match self {
            At::Title => "title".into(),
            At::Body(line) => format!("body :{line}"),
            At::Section(name, line) => format!("{name} :{line}"),
            At::Terminal { name, .. } => name.to_string(),
        }
    }
}

/// A section as a line says it: its heading's first word, lowercase; Implementation as `impl`.
fn section_word(heading: &str) -> Arc<str> {
    let word = plain(heading).split_whitespace().next().unwrap_or("").to_lowercase();
    match word.as_str() {
        "implementation" => "impl".into(),
        "" => "section".into(),
        _ => word.into(),
    }
}

/// A task as search reads it: where it sits, and the lines it can be found by: its file's, then
/// its terminal panes'.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
    pub card: Card,
    title: Option<String>,
    lines: Vec<(At, String)>,
    terminals: Vec<Pane>,
}

/// A terminal pane's text as search reads it: its number, its name, and its lines, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pane {
    pub pane: u64,
    pub name: Arc<str>,
    pub lines: Vec<String>,
}

/// What a terminal pane is called in search: its tab's name when you gave it one, else its
/// agent's (`pi`, `Claude Code`), else `shell`.
pub fn pane_name(named: Option<&str>, agent: Option<&str>) -> Arc<str> {
    if let Some(named) = named.map(str::trim).filter(|named| !named.is_empty()) {
        return named.into();
    }
    match agent {
        Some(agent) => crate::agents::Harness::parse(agent).map_or(agent, |known| known.title()).into(),
        None => "shell".into(),
    }
}

impl Doc {
    /// `text` is its file.
    pub fn new(card: Card, text: &str) -> Doc {
        let task = Task::from_raw(text);
        let title = task.title().map(String::from);
        let parts = task.parts();
        let mut lines = Vec::new();
        let (mut start, mut section): (usize, Option<Arc<str>>) = (0, None);
        for (number, line) in text.split_inclusive('\n').enumerate() {
            let at = start;
            start += line.len();
            let number = number + 1;
            let line = line.trim_end_matches(['\n', '\r']);
            if at < parts.body_start {
                continue;
            }
            if parts.headings.iter().any(|heading| heading.start == at) {
                section = Some(section_word(line));
                continue;
            }
            if parts.title.as_ref().is_some_and(|title| title.start == at) {
                lines.extend(title.clone().map(|title| (At::Title, title)));
            } else if !plain(line).is_empty() && !crate::task::lone_comment(line) {
                let at = section.clone().map_or(At::Body(number), |name| At::Section(name, number));
                lines.push((at, plain(line).to_string()));
            }
        }
        Doc { card, title, lines, terminals: Vec::new() }
    }

    /// The task with its terminal panes' text, found after its file's.
    pub fn with_terminals(self, terminals: Vec<Pane>) -> Doc {
        Doc { terminals, ..self }
    }

    /// The lines that have `needle`, in order: its file's, then its terminals', each terminal
    /// line said with its first place among its pane's.
    fn having<'a>(&'a self, needle: &'a [u8]) -> impl Iterator<Item = (At, &'a str)> + 'a {
        let file =
            self.lines.iter().filter(|(_, text)| has(text, needle)).map(|(at, text)| (at.clone(), text.as_str()));
        let terminals = self.terminals.iter().flat_map(move |pane| {
            let mut before = 0;
            pane.lines.iter().filter_map(move |text| {
                let places = marks(text, needle).len();
                let nth = before;
                before += places;
                (places > 0).then(|| (At::Terminal { pane: pane.pane, name: pane.name.clone(), nth }, text.as_str()))
            })
        });
        file.chain(terminals)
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
    let mut hit: Vec<(&Doc, usize)> =
        docs.iter().map(|doc| (doc, doc.having(&needle).count())).filter(|(_, count)| *count > 0).collect();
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
                .having(&needle)
                .take(MAX_LINES)
                .map(|(at, text)| Line { at, ..snippet(text, marks(text, &needle)) })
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

/// The tasks at `cards` of the vault at `root` as search reads them: each file, read in parallel.
pub fn read(root: &Path, cards: &[Card]) -> Vec<Doc> {
    read_with_terminals(root, cards, None, &std::collections::HashMap::new())
}

/// As `read`, with each task's terminals: those `live` (its space open), else those kept on this
/// Mac under `kept` (Atelier's folder) when it last quit.
pub fn read_with_terminals(
    root: &Path,
    cards: &[Card],
    kept: Option<&Path>,
    live: &std::collections::HashMap<TaskId, Vec<Pane>>,
) -> Vec<Doc> {
    read_within(root, cards, kept, live, MAX_KEPT)
}

/// The most kept history search reads as it opens: the most lately kept first.
pub const MAX_KEPT: u64 = 64 * 1024 * 1024;

fn read_within(
    root: &Path,
    cards: &[Card],
    kept: Option<&Path>,
    live: &std::collections::HashMap<TaskId, Vec<Pane>>,
    budget: u64,
) -> Vec<Doc> {
    // Which kept histories fit: only their sizes looked at, the latest kept first.
    let mut listed: Vec<(SystemTime, u64, &TaskId, u64)> = cards
        .iter()
        .filter(|card| !live.contains_key(&card.id))
        .flat_map(|card| {
            let listed = kept.map(|kept| crate::histories::listed(&crate::histories::dir(kept, root, &card.id)));
            listed.unwrap_or_default().into_iter().map(move |(pane, size, at)| (at, size, &card.id, pane))
        })
        .collect();
    listed.sort_by_key(|(at, ..)| Reverse(*at));
    let mut room = budget;
    let fits: HashSet<(&TaskId, u64)> = listed
        .into_iter()
        .take_while(|(_, size, ..)| {
            let fits = *size <= room;
            room = room.saturating_sub(*size);
            fits
        })
        .map(|(_, _, task, pane)| (task, pane))
        .collect();
    vault::in_parallel(cards, |card| {
        let path = root.join(vault::task_path(&card.board, &card.id));
        // A file gone since the vault was read is found by nothing.
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let terminals = match live.get(&card.id) {
            Some(panes) => panes.clone(),
            None => kept
                .map(|kept| kept_terminals_where(kept, root, &card.id, |pane| fits.contains(&(&card.id, pane))))
                .unwrap_or_default(),
        };
        Doc::new(card.clone(), &text).with_terminals(terminals)
    })
}

/// A closed task's panes as they were kept (`histories`), each named from its saved layout.
pub fn kept_terminals(kept: &Path, vault: &Path, task: &TaskId) -> Vec<Pane> {
    kept_terminals_where(kept, vault, task, |_| true)
}

fn kept_terminals_where(kept: &Path, vault: &Path, task: &TaskId, wanted: impl Fn(u64) -> bool) -> Vec<Pane> {
    let histories = crate::histories::load_where(&crate::histories::dir(kept, vault, task), wanted);
    if histories.is_empty() {
        return Vec::new();
    }
    // Its names: a space file that cannot be read names every pane a shell.
    let saved = crate::space_file::load(vault, task).ok().flatten();
    let mut panes: Vec<Pane> = histories
        .into_iter()
        .map(|(pane, (history, _))| {
            let id = crate::space::PaneId(pane);
            let named = saved.as_ref().and_then(|saved| saved.layout.name(id));
            let agent = saved.as_ref().and_then(|saved| saved.panes.get(&id)?.agent.as_ref()?.harness.as_deref());
            Pane { pane, name: pane_name(named, agent), lines: crate::histories::text(&history) }
        })
        .collect();
    panes.sort_by_key(|pane| pane.pane);
    panes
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
    fn a_task_is_found_by_what_its_terminals_show_after_its_file_each_place_counted() {
        let pane = |pane, name: &str, lines: &[&str]| Pane {
            pane,
            name: name.into(),
            lines: lines.iter().map(|line| line.to_string()).collect(),
        };
        let file = "# T\n\n## Spec\n\nA worktree each.\n";
        let docs = [Doc::new(card("t", "b", "review", 1), file).with_terminals(vec![
            pane(0, "shell", &["$ ls", "worktree one, Worktree two", "", "$ git worktree list"]),
            pane(2, "pi", &["reading the worktree"]),
        ])];
        let results = search(&docs, "worktree");
        assert_eq!(
            shown(&results.found[0]),
            [
                ("spec :5".to_string(), "A worktree each."),
                ("shell".to_string(), "worktree one, Worktree two"),
                ("shell".to_string(), "$ git worktree list"),
            ],
            "its file's lines first, at most three"
        );
        assert_eq!(results.matches, 4, "every line counted, the terminals' with them");
        let ats: Vec<At> = results.found[0].lines.iter().skip(1).map(|line| line.at.clone()).collect();
        assert_eq!(
            ats,
            [
                At::Terminal { pane: 0, name: "shell".into(), nth: 0 },
                At::Terminal { pane: 0, name: "shell".into(), nth: 2 },
            ],
            "each line's first place among its pane's, so its find shows that one"
        );
        let only =
            [Doc::new(card("u", "b", "todo", 1), "# U\n").with_terminals(vec![pane(5, "pi", &["no", "the worktree"])])];
        assert_eq!(search(&only, "worktree").found.len(), 1, "found by its terminal alone");
    }

    #[test]
    fn a_closed_task_is_found_by_what_its_panes_showed_and_an_open_one_by_what_they_show() {
        use crate::space::{Layout, PaneId};
        use crate::space_file::{AgentSession, SavedPane, SavedSpace};
        let dir = std::env::temp_dir().join(format!("atelier-search-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (vault, kept) = (dir.join("vault"), dir.join("support"));
        for (task, file) in [("closed", "# Closed\n"), ("open", "# Open\n")] {
            let path = vault.join("boards/b").join(format!("{task}.md"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, file).unwrap();
        }
        let closed = TaskId::parse("closed").unwrap();
        let mut layout = Layout::default();
        let second = layout.split(crate::space::Axis::Row);
        layout.rename(PaneId(0), "server");
        let agent = AgentSession { harness: Some("pi".into()), resume: String::new(), seen: true };
        let panes = [(second, SavedPane { agent: Some(agent), ..SavedPane::default() })].into();
        crate::space_file::save(&vault, &closed, &SavedSpace { layout, panes, arrange: None }).unwrap();
        let history = |text: &str| text.as_bytes().to_vec();
        crate::histories::keep(
            &crate::histories::dir(&kept, &vault, &closed),
            &[(0, history("\x1b[0;32mnvm use 22\x1b[0m")), (second.0, history("switched to node 22"))],
        )
        .unwrap();
        let mut found: Vec<(u64, String, Vec<String>)> = kept_terminals(&kept, &vault, &closed)
            .into_iter()
            .map(|pane| (pane.pane, pane.name.to_string(), pane.lines))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                (0, "server".to_string(), vec!["nvm use 22".to_string()]),
                (second.0, "pi".to_string(), vec!["switched to node 22".to_string()])
            ]
        );
        let cards = [card("closed", "b", "todo", 1), card("open", "b", "todo", 2)];
        let live = std::collections::HashMap::from([(
            TaskId::parse("open").unwrap(),
            vec![Pane { pane: 0, name: "shell".into(), lines: vec!["nvm ls".into()] }],
        )]);
        let docs = read_with_terminals(&vault, &cards, Some(&kept), &live);
        let results = search(&docs, "nvm");
        assert_eq!(results.tasks, 2, "the closed one by what it kept, the open one by what it shows");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_reads_kept_histories_within_a_bound_the_latest_kept_first() {
        let dir = std::env::temp_dir().join(format!("atelier-search-budget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (vault, kept) = (dir.join("vault"), dir.join("support"));
        let mut cards = Vec::new();
        for (minute, task) in ["old", "new"].into_iter().enumerate() {
            let path = vault.join("boards/b").join(format!("{task}.md"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "# T\n").unwrap();
            let id = TaskId::parse(task).unwrap();
            let history = format!("needle {}", "x".repeat(100));
            crate::histories::keep(&crate::histories::dir(&kept, &vault, &id), &[(0, history.into_bytes())]).unwrap();
            // Kept a minute apart: `new` the latest.
            let file = crate::histories::dir(&kept, &vault, &id).join("0");
            let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + minute as u64 * 60);
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
            cards.push(card(task, "b", "todo", 1));
        }
        let none = std::collections::HashMap::new();
        let found = |budget| {
            let docs = read_within(&vault, &cards, Some(&kept), &none, budget);
            let mut ids: Vec<String> =
                search(&docs, "needle").found.iter().map(|found| found.card.id.to_string()).collect();
            ids.sort();
            ids
        };
        assert_eq!(found(MAX_KEPT), ["new", "old"]);
        assert_eq!(found(150), ["new"], "room for one: the latest kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pane_is_named_by_its_tab_else_its_agent_else_shell() {
        assert_eq!(&*pane_name(Some("server"), Some("pi")), "server");
        assert_eq!(&*pane_name(None, Some("pi")), "pi");
        assert_eq!(&*pane_name(None, Some("claude")), "Claude Code", "an agent Atelier knows, by its title");
        assert_eq!(&*pane_name(None, None), "shell");
        assert_eq!(&*pane_name(Some("  "), None), "shell");
    }

    #[test]
    fn a_comment_alone_on_its_line_is_not_text() {
        let raw = Task::template(
            crate::template::DEFAULT,
            "Undo moves",
            "todo",
            "2026-12-05",
            "Moves undo. <!-- not alone -->",
        )
        .unwrap();
        let doc = Doc::new(card("undo", "b", "todo", 1), &raw);
        assert!(search(std::slice::from_ref(&doc), "summary of the work").found.is_empty(), "the template's hint");
        assert_eq!(search(std::slice::from_ref(&doc), "not alone").found.len(), 1, "inside a line, it is the line's");
    }

    #[test]
    fn a_task_is_found_by_its_title_and_body_each_line_said_where() {
        let doc = Doc::new(card("pane-layout", "monom-core", "review", 1), PANE_LAYOUT);
        let results = search(std::slice::from_ref(&doc), "worktree");
        assert_eq!(results.found.len(), 1);
        let found = &results.found[0];
        assert_eq!(found.name, "Persist pane layout per task");
        assert_eq!(
            shown(found),
            [
                ("spec :9".to_string(), "Each pane starts in the task's Worktree, not the repo root."),
                ("commands :13".to_string(), "`git worktree add ../wt/pane-layout task/pane-layout` \u{b7} ran"),
            ],
            "its frontmatter is not its text; a list item without its marker; a `## Commands` an old \
             task kept, its text as any section's"
        );
        assert_eq!(found.lines[0].marks, vec![(31..39)], "letters in any case");
        assert_eq!(found.lines[1].marks, vec![(5..13)]);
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
    fn unfinished_tasks_come_first_the_latest_changed_first_and_the_footer_counts_all() {
        let task = |title: &str, lines: usize| {
            let body: String = (0..lines).map(|n| format!("worktree note {n}\n")).collect();
            format!("---\nstatus: todo\n---\n# {title}\n\n## Spec\n\n{body}")
        };
        let docs = [
            Doc::new(card("old", "infra", "todo", 1), &task("Old", 1)),
            Doc::new(card("signed", "monom-core", "done", 9), &task("Signed", 1)),
            Doc::new(card("new", "monom-core", "in-progress", 5), &task("New", 5)),
            Doc::new(card("other", "monom-core", "todo", 7), &task("Other", 0)),
        ];
        let results = search(&docs, "worktree");
        let names: Vec<&str> = results.found.iter().map(|found| found.name.as_str()).collect();
        assert_eq!(names, ["New", "Old", "Signed"]);
        assert_eq!(results.found[0].lines.len(), MAX_LINES, "the first lines, in the file's order");
        assert_eq!(results.found[0].lines[0].at.label(), "spec :8");
        assert_eq!((results.matches, results.tasks, results.boards), (7, 3, 2));
        assert_eq!(counted(&results), "7 matches in 3 tasks \u{b7} 2 boards");
        let one = Results { matches: 1, tasks: 1, boards: 1, ..Results::default() };
        assert_eq!(counted(&one), "1 match in 1 task \u{b7} 1 board");
        assert_eq!(counted(&Results::default()), "no matches");
    }

    #[test]
    fn a_line_says_its_section_by_its_first_word_implementation_as_impl() {
        let raw = "---\nstatus: review\n---\n# Panes\n\nworktree before any section\n\n## Implementation\n\nThe worktree reopens.\n\n## Open questions\n\n- A worktree gone?\n";
        let doc = Doc::new(card("panes", "b", "review", 1), raw);
        let labels: Vec<String> =
            search(std::slice::from_ref(&doc), "worktree").found[0].lines.iter().map(|line| line.at.label()).collect();
        assert_eq!(labels, ["body :6", "impl :10", "open :14"]);
    }

    #[test]
    fn a_long_line_is_cut_so_its_match_shows() {
        let long = format!("---\nstatus: todo\n---\n# Long\n\n{} the worktree here\n", "word ".repeat(40));
        let doc = Doc::new(card("long", "infra", "todo", 1), &long);
        let line = &search(std::slice::from_ref(&doc), "worktree").found[0].lines[0];
        assert!(line.text.starts_with('\u{2026}'), "cut before it: {}", line.text);
        assert_eq!(&line.text[line.marks[0].clone()], "worktree");
        assert!(line.text.chars().count() < 80, "it starts near its match: {}", line.text);
    }
}
