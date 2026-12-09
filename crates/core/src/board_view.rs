//! A board as its screen shows it (decisions.md §6 Board, `mockups/atelier-board.html`): columns
//! in `board.yml`'s order, each with its task rows, newest change first. Pure: built from a board
//! and the time now, so the app only draws it.

use std::collections::BTreeSet;
use std::time::SystemTime;

use crate::agents::{Agents, Lit};
use crate::checks::Card;
use crate::date;
use crate::task::TaskId;
use crate::vault::{Board, NO_STATUS};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnView {
    pub name: String,
    pub rows: Vec<RowView>,
}

/// How a task's dot reads (`atelier-task-states`): its agents' state while any shows (working,
/// waiting on you), else its column's hooks running (violet), else a check that failed (coral),
/// else quiet: idle, or done in the last column. One rule for every column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Idle,
    /// An agent works on it.
    Working,
    /// An agent waits on you.
    Waiting,
    /// In the last column: done, it goes quiet.
    Done,
    /// A check failed in its column (coral).
    Failed,
    /// Its column's hooks are running (violet).
    Automating,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowView {
    pub id: TaskId,
    /// The `# heading`, or the id when there is none.
    pub title: String,
    pub state: RowState,
    pub assignee: Option<String>,
    /// Its quiet meta line: `<id>`, what its code changed, `bell`, and when it last changed while
    /// nothing is doing (`small-task · +2 −2 · 13m ago`).
    pub meta: String,
    /// What is doing in it now, and for how long, said after `meta` (`testing 16s`): the word in
    /// the primary tone (`atelier-board-calm`).
    pub doing: Option<Doing>,
    /// A check that failed in its column, said after its meta in coral (`× cargo test failed`).
    pub failed_check: Option<String>,
}

/// What a task's agents, commands or hooks are doing, as its card says it: `testing`, `running`,
/// `thinking`, `needs permission`, `needs you`, `done`, `quiet`, for several agents
/// `2 agents, 1 needs you`, or the hook running (`push`); and for how long (`16s`, `4m`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doing {
    pub word: String,
    pub time: String,
}

/// `rang`: tasks whose pane rang the bell while their space was out of view: their meta line says
/// `bell` (decisions.md §16 Terminal).
/// `code`: what a task's code changed, as its card says it (`+184 −22`; decisions.md §12 Code).
pub fn columns(
    board: &Board,
    now: SystemTime,
    rang: &BTreeSet<TaskId>,
    agents: &Agents,
    code: &dyn Fn(&TaskId) -> Option<String>,
    checks: &CheckWords<'_>,
) -> Vec<ColumnView> {
    let names = board.shown_columns();
    let mut tasks: Vec<_> = board.tasks().collect();
    // Newest change first; a tie, or no time at all, by id.
    tasks.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.id.cmp(&b.id)));
    let mut columns: Vec<ColumnView> =
        names.iter().map(|name| ColumnView { name: name.to_string(), rows: Vec::new() }).collect();
    let last = names.len() - 1;
    for task in tasks {
        let column = board.column_of(task);
        let index = names.iter().position(|name| *name == column).unwrap_or(0);
        // Its agents first: they are live. Without, the column says.
        let working = agents.of_task(&task.id);

        // What is doing in it, most yours first: an agent waiting on you or a turn over not seen,
        // or several agents, say themselves; else a command running (`testing` for a test run);
        // else an agent at work thinks. Nothing doing: when it last changed.
        let for_how_long = |since: SystemTime| date::short(now.duration_since(since).unwrap_or_default());
        let agents_say = |since: Option<SystemTime>| {
            Some(Doing { word: working.words()?, time: since.map(for_how_long).unwrap_or_default() })
        };
        let several = working.working + working.needs_you + working.done > 1;
        let doing = match agents.running(&task.id) {
            _ if working.needs_you + working.done > 0 || several => agents_say(working.since),
            Some(running) => Some(match running.quiet_since {
                Some(quiet) => Doing { word: "quiet".into(), time: for_how_long(quiet) },
                None => {
                    let line = running.line.as_deref().unwrap_or_default();
                    let word = if crate::results::might_say(line) { "testing" } else { "running" };
                    Doing { word: word.into(), time: for_how_long(running.started) }
                }
            }),
            None if working.working > 0 => {
                Some(Doing { word: "thinking".into(), time: working.since.map(for_how_long).unwrap_or_default() })
            }
            None => None,
        };
        // Its checks in the column it is in: passing ones said with its code, a failure apart, in
        // coral, a hook running as what it is doing.
        let card = checks(&task.id, column);
        let state = state(working.lit(), card.as_ref(), index == last);
        let (checked, failed_check, doing) = match card {
            Some(Card::Said(words)) => (Some(words), None, doing),
            Some(Card::Failed(words)) => (None, Some(words), doing),
            // As a command says itself (`push 3s`), unless an agent says first.
            Some(Card::Running { hook, since }) if working.lit().is_none() => {
                (None, None, Some(Doing { word: hook, time: for_how_long(since) }))
            }
            Some(Card::Running { .. }) | None => (None, None, doing),
        };
        // What is happening now (what it is doing, a check that failed) says more than its age,
        // and in its place a narrow column cuts neither.
        let age = match (&doing, &failed_check) {
            (Some(_), _) | (_, Some(_)) => None,
            (None, None) => task.modified.map(|since| {
                let ago = date::ago(now.duration_since(since).unwrap_or_default());
                // Done, and when (`done 2d ago`).
                if index == last { format!("done {ago}") } else { ago }
            }),
        };
        columns[index].rows.push(RowView {
            id: task.id.clone(),
            title: task.title.clone().unwrap_or_else(|| task.id.to_string()),
            state,
            assignee: task.assignee.clone(),
            meta: {
                let bell = rang.contains(&task.id).then_some("bell");
                let code = code(&task.id);
                let parts: Vec<&str> =
                    [Some(task.id.as_str()), code.as_deref(), checked.as_deref(), bell, age.as_deref()]
                        .into_iter()
                        .flatten()
                        .collect();
                parts.join(" \u{b7} ")
            },
            doing,
            failed_check,
            // In the column laid out for review, whatever its name.
        });
    }
    columns
}

/// What a task's card says of its checks in a column, and whether it is a failure
/// (`Checks::card_words`).
pub type CheckWords<'a> = dyn Fn(&TaskId, &str) -> Option<Card> + 'a;

/// What a board with no task says, in its first column: the vault's first (`atelier-empty-first-run`)
/// says what a task is, with New task as its main action; another empty board, how to fill it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Empty {
    /// No task anywhere in the vault yet.
    Vault,
    /// This board has none; others do.
    Board(String),
}

impl Empty {
    pub fn title(&self) -> String {
        match self {
            Empty::Vault => "no tasks yet".into(),
            Empty::Board(board) => format!("{board} is empty"),
        }
    }

    /// One sentence: what a task is, or how this board fills (every markdown file in its folder
    /// is a task).
    pub fn text(&self) -> String {
        match self {
            Empty::Vault => {
                "A task is a markdown file. Each one opens in its own space, where an agent works on it.".into()
            }
            Empty::Board(board) => format!("Add a task, or put a markdown file in boards/{board}."),
        }
    }
}

/// Whether `board` says it is empty, and how: a board with a task says nothing.
pub fn empty(board: &crate::vault::Board, vault: &crate::vault::Vault) -> Option<Empty> {
    if board.tasks().next().is_some() {
        return None;
    }
    let anywhere = vault.boards().any(|board| board.tasks().next().is_some());
    Some(if anywhere { Empty::Board(board.name().to_string()) } else { Empty::Vault })
}

/// A task's dot, wherever it shows (its row, go to, search): its agents' while any shows; else
/// violet while its column's hooks run; else coral while a check failed in its column; else quiet,
/// done in the last column.
pub fn state(lit: Option<Lit>, checks: Option<&Card>, in_last_column: bool) -> RowState {
    match lit {
        Some(Lit::Working) => RowState::Working,
        Some(Lit::Waiting) => RowState::Waiting,
        None => match checks {
            Some(Card::Running { .. }) => RowState::Automating,
            Some(Card::Failed(_)) => RowState::Failed,
            _ if in_last_column => RowState::Done,
            _ => RowState::Idle,
        },
    }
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
    // Out of `no status`, into the first column; none is put in it.
    if current == NO_STATUS {
        return if side == Side::Right { columns.first().map(String::as_str) } else { None };
    }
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
        let columns =
            columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &Agents::default(), &|_| None, &|_, _| None);
        assert_eq!(columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), [NO_STATUS, "todo", "doing", "done"]);
        assert_eq!(names(&columns[0]), ["lost"], "a status that is no column: no status");
        assert_eq!(names(&columns[1]), ["new", "old"]);
        assert_eq!(names(&columns[2]), ["same-a", "same-b"], "a tie goes by id");
        assert!(columns[3].rows.is_empty());
    }

    #[test]
    fn a_row_says_what_its_code_changed_after_its_id() {
        let (vault, now) = board(&[("boards/b/pane-layout.md", "---\nstatus: review\n---\n# Pane layout\n", 6)]);
        let code = |id: &TaskId| (id.as_str() == "pane-layout").then(|| "+184 \u{2212}22".to_string());
        let columns =
            columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &Agents::default(), &code, &|_, _| None);
        assert_eq!(columns[2].rows[0].meta, "pane-layout \u{b7} +184 \u{2212}22 \u{b7} 6m ago");
    }

    #[test]
    fn a_row_says_what_it_is_and_when_it_last_changed() {
        let (vault, now) = board(&[
            ("boards/b/fix-auth.md", "---\nstatus: todo\nassignee: david\n---\n# Fix auth\n", 14),
            ("boards/b/untitled.md", "---\nstatus: review\n---\n", 60 * 50),
            ("boards/b/shipped.md", "---\nstatus: done\n---\n# Shipped\n", 3 * 24 * 60),
        ]);
        let columns =
            columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &Agents::default(), &|_| None, &|_, _| None);
        let row = |column: usize| columns[column].rows[0].clone();
        let fix = row(0);
        assert_eq!(
            (fix.title.as_str(), fix.state, fix.assignee.as_deref()),
            ("Fix auth", RowState::Idle, Some("david"))
        );
        assert_eq!(fix.meta, "fix-auth \u{b7} 14m ago");
        let untitled = row(2);
        assert_eq!(untitled.title, "untitled", "no heading: the id");
        assert_eq!(untitled.state, RowState::Idle, "in review, its dot is its agents', as any task's");
        assert_eq!(untitled.meta, "untitled \u{b7} 2d ago");
        assert_eq!(row(3).state, RowState::Done, "the last column");
        assert_eq!(row(3).meta, "shipped \u{b7} done 3d ago", "done, and when (`atelier-board`)");
    }

    #[test]
    fn a_check_that_failed_lights_a_coral_dot_unless_an_agent_is_at_it() {
        use crate::agents::Report;
        use crate::space::PaneId;
        let (vault, now) = board(&[
            ("boards/b/stopped.md", "---\nstatus: review\n---\n# Stopped\n", 1),
            ("boards/b/fixing.md", "---\nstatus: review\n---\n# Fixing\n", 1),
        ]);
        let failed = |_: &TaskId, _: &str| Some(Card::Failed("\u{d7} cargo test failed".to_string()));
        let mut agents = Agents::default();
        agents.report(&TaskId::parse("fixing").unwrap(), PaneId(0), Report::Working, now);
        let columns = columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &agents, &|_| None, &failed);
        let row = |id: &str| columns.iter().flat_map(|c| &c.rows).find(|row| row.id.as_str() == id).unwrap().clone();
        assert_eq!(row("stopped").state, RowState::Failed, "check failed: coral");
        assert_eq!(row("fixing").state, RowState::Working, "an agent at it says so first");
    }

    #[test]
    fn a_hook_running_breathes_violet_and_says_itself_unless_an_agent_is_at_it() {
        use crate::agents::Report;
        use crate::space::PaneId;
        let (vault, now) = board(&[
            ("boards/b/pushing.md", "---\nstatus: review\n---\n# Pushing\n", 1),
            ("boards/b/fixing.md", "---\nstatus: review\n---\n# Fixing\n", 1),
            ("boards/b/asking.md", "---\nstatus: review\n---\n# Asking\n", 1),
        ]);
        let since = now - Duration::from_secs(3);
        let running = |_: &TaskId, _: &str| Some(Card::Running { hook: "push".into(), since });
        let mut agents = Agents::default();
        agents.report(&TaskId::parse("fixing").unwrap(), PaneId(0), Report::Working, now);
        agents.report(&TaskId::parse("asking").unwrap(), PaneId(0), Report::NeedsYou, now);
        let columns = columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &agents, &|_| None, &running);
        let row = |id: &str| columns.iter().flat_map(|c| &c.rows).find(|row| row.id.as_str() == id).unwrap().clone();
        let pushing = row("pushing");
        assert_eq!(pushing.state, RowState::Automating, "its hooks at work: violet");
        assert_eq!(pushing.doing, Some(Doing { word: "push".into(), time: "3s".into() }), "the hook, as `testing 16s`");
        assert_eq!(pushing.meta, "pushing", "what it is doing in place of its age");
        assert_eq!(row("fixing").state, RowState::Working, "an agent at work says so first");
        assert_eq!(row("fixing").doing.unwrap().word, "thinking");
        assert_eq!(row("asking").state, RowState::Waiting);
        assert_eq!(state(None, Some(&Card::Running { hook: "push".into(), since }), true), RowState::Automating);
        assert_eq!(state(None, Some(&Card::Failed("x".into())), false), RowState::Failed);
        assert_eq!(state(None, Some(&Card::Said("\u{2713} 1 check".into())), true), RowState::Done);
    }

    #[test]
    fn a_task_s_agents_light_its_dot_and_say_themselves_in_its_meta_line() {
        use crate::agents::Report;
        use crate::space::PaneId;
        let (vault, now) = board(&[
            ("boards/b/drag-cards.md", "---\nstatus: todo\n---\n# Drag\n", 30),
            ("boards/b/pane-layout.md", "---\nstatus: done\n---\n# Layout\n", 30),
            ("boards/b/quiet.md", "---\nstatus: todo\n---\n# Quiet\n", 30),
        ]);
        let mut agents = Agents::default();
        let id = |id: &str| TaskId::parse(id).unwrap();
        let minutes_ago = |minutes: u64| now - std::time::Duration::from_secs(minutes * 60);
        agents.report(&id("drag-cards"), PaneId(0), Report::Working, minutes_ago(20));
        agents.report(&id("drag-cards"), PaneId(1), Report::NeedsYou, minutes_ago(12));
        agents.report(&id("pane-layout"), PaneId(0), Report::Done, minutes_ago(6));
        let columns = columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &agents, &|_| None, &|_, _| None);
        let row = |id: &str| columns.iter().flat_map(|c| &c.rows).find(|row| row.id.as_str() == id).unwrap().clone();
        let doing = |word: &str, time: &str| Some(Doing { word: word.into(), time: time.into() });
        let drag = row("drag-cards");
        assert_eq!((drag.state, drag.meta.as_str()), (RowState::Working, "drag-cards"));
        assert_eq!(drag.doing, doing("2 agents, 1 needs you", "12m"), "its agents, and since when: no age");
        let layout = row("pane-layout");
        assert_eq!((layout.state, layout.meta.as_str()), (RowState::Waiting, "pane-layout"));
        assert_eq!(layout.doing, doing("done", "6m"), "a turn over is blue until seen, and says so");
        let quiet = row("quiet");
        assert_eq!(
            (quiet.state, quiet.meta.as_str(), quiet.doing.clone()),
            (RowState::Idle, "quiet \u{b7} 30m ago", None)
        );

        // A command running says itself, unless an agent waits on you.
        let running =
            crate::agents::Running { line: Some("cargo test".into()), started: minutes_ago(4), quiet_since: None };
        agents.set_running(&id("quiet"), PaneId(0), Some(running.clone()));
        agents.set_running(&id("drag-cards"), PaneId(0), Some(running));
        let again = super::columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &agents, &|_| None, &|_, _| None);
        let row = |id: &str| again.iter().flat_map(|c| &c.rows).find(|row| row.id.as_str() == id).unwrap().clone();
        assert_eq!((row("quiet").meta.as_str(), row("quiet").doing), ("quiet", doing("testing", "4m")), "a test run");
        assert_eq!(row("drag-cards").doing, doing("2 agents, 1 needs you", "12m"), "an agent waiting on you first");
        // One agent at work: what it runs says the word, else it thinks.
        agents.report(&id("quiet"), PaneId(1), Report::Working, minutes_ago(3));
        agents.set_running(&id("quiet"), PaneId(0), None);
        let thinking =
            super::columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &agents, &|_| None, &|_, _| None);
        let quiet = thinking.iter().flat_map(|c| &c.rows).find(|row| row.id.as_str() == "quiet").unwrap();
        assert_eq!(quiet.doing, doing("thinking", "3m"));
        let build =
            crate::agents::Running { line: Some("cargo build".into()), started: minutes_ago(1), quiet_since: None };
        agents.set_running(&id("quiet"), PaneId(2), Some(build));
        let running =
            super::columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &agents, &|_| None, &|_, _| None);
        let quiet = running.iter().flat_map(|c| &c.rows).find(|row| row.id.as_str() == "quiet").unwrap();
        assert_eq!(quiet.doing, doing("running", "1m"), "another command");
    }

    #[test]
    fn a_card_says_its_checks_never_what_its_agent_wrote() {
        let implementation = "## Implementation\nPane layout saves on every change. Sizes are ratios.\n";
        let (vault, now) = board(&[
            ("boards/b/board.yml", "columns: [todo, review, done]\n", 0),
            ("boards/b/passed.md", &format!("---\nstatus: review\n---\n# Passed\n\n{implementation}"), 6),
            ("boards/b/failed.md", "---\nstatus: done\n---\n# Failed\n", 2),
            ("boards/b/early.md", &format!("---\nstatus: todo\n---\n# Early\n\n{implementation}"), 1),
        ]);
        let checks = |task: &TaskId, column: &str| match (task.as_str(), column) {
            ("passed", "review") => Some(Card::Said("\u{2713} 2 checks".to_string())),
            ("failed", "done") => Some(Card::Failed("\u{d7} cargo test failed".to_string())),
            _ => None,
        };
        let columns = columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &Agents::default(), &|_| None, &checks);
        let row = |id: &str| columns.iter().flat_map(|c| &c.rows).find(|row| row.id.as_str() == id).unwrap().clone();
        let passed = row("passed");
        assert_eq!(passed.meta, "passed \u{b7} \u{2713} 2 checks \u{b7} 6m ago", "as drawn: after its code");
        let failed = row("failed");
        assert_eq!(
            (failed.meta.as_str(), failed.failed_check.as_deref()),
            ("failed", Some("\u{d7} cargo test failed")),
            "what failed in place of its age, as what it is doing is: a narrow column cut neither"
        );
    }

    #[test]
    fn an_empty_board_says_what_a_task_is_first_then_how_to_fill_it() {
        let first = Vault::from_raw([("boards/tasks/board.yml", "columns: [todo, done]\n")]);
        let said = empty(first.board("tasks").unwrap(), &first);
        assert_eq!(said, Some(Empty::Vault), "nothing anywhere yet");
        let said = said.unwrap();
        assert_eq!(said.title(), "no tasks yet");
        assert_eq!(
            said.text(),
            "A task is a markdown file. Each one opens in its own space, where an agent works on it."
        );
        let more = Vault::from_raw([
            ("boards/ideas/board.yml", "columns: [todo, done]\n"),
            ("boards/core/x.md", "---\nstatus: todo\n---\n# X\n"),
        ]);
        let ideas = empty(more.board("ideas").unwrap(), &more).unwrap();
        assert_eq!(
            (ideas.title(), ideas.text()),
            ("ideas is empty".to_string(), "Add a task, or put a markdown file in boards/ideas.".to_string())
        );
        assert_eq!(empty(more.board("core").unwrap(), &more), None, "a board with a task says nothing");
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
        assert_eq!(beside(board, &id("first"), Side::Right), Some("ongoing"));
        assert_eq!(beside(board, &id("first"), Side::Left), None, "the first column");
        assert_eq!(beside(board, &id("middle"), Side::Left), Some("ongoing"));
        assert_eq!(beside(board, &id("middle"), Side::Right), Some("done"));
        assert_eq!(beside(board, &id("lost"), Side::Right), Some("todo"), "out of no status, into the first column");
        assert_eq!(beside(board, &id("lost"), Side::Left), None);
        assert_eq!(beside(board, &id("missing"), Side::Right), None);
    }

    #[test]
    fn tasks_with_no_status_or_one_the_board_has_not_are_in_a_no_status_column_first() {
        let (vault, now) = board(&[
            ("boards/b/notes.md", "# Notes\nno frontmatter\n", 0),
            ("boards/b/lost.md", "---\nstatus: nowhere\n---\n", 0),
            ("boards/b/first.md", "---\nstatus: todo\n---\n", 0),
        ]);
        let shown =
            columns(vault.board("b").unwrap(), now, &BTreeSet::new(), &Agents::default(), &|_| None, &|_, _| None);
        let names: Vec<&str> = shown.iter().map(|column| column.name.as_str()).collect();
        assert_eq!(names, [NO_STATUS, "todo", "ongoing", "review", "done"]);
        let ids: Vec<&str> = shown[0].rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["lost", "notes"]);
        assert_eq!(shown[0].rows[1].title, "Notes", "a file with nothing but its text: its heading");
        let (tidy, now) = board(&[("boards/b/first.md", "---\nstatus: todo\n---\n", 0)]);
        let shown =
            columns(tidy.board("b").unwrap(), now, &BTreeSet::new(), &Agents::default(), &|_| None, &|_, _| None);
        assert_eq!(shown[0].name, "todo", "no such task, no such column");
    }

    #[test]
    fn a_task_whose_pane_rang_says_bell() {
        let (vault, now) = board(&[("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n", 2)]);
        let rang = BTreeSet::from([TaskId::parse("fix-auth").unwrap()]);
        let shown = columns(vault.board("b").unwrap(), now, &rang, &Agents::default(), &|_| None, &|_, _| None);
        assert_eq!(shown[0].rows[0].meta, "fix-auth \u{b7} bell \u{b7} 2m ago");
        let plain = Vault::from_raw([("boards/b/plain.md", "---\nstatus: todo\n---\n")]);
        let rang = BTreeSet::from([TaskId::parse("plain").unwrap()]);
        assert_eq!(
            columns(plain.board("b").unwrap(), now, &rang, &Agents::default(), &|_| None, &|_, _| None)[0].rows[0].meta,
            "plain \u{b7} bell"
        );
    }

    #[test]
    fn a_task_with_no_time_says_only_its_id() {
        let vault = Vault::from_raw([("boards/b/plain.md", "---\nstatus: todo\n---\n# Plain\n")]);
        let columns = columns(
            vault.board("b").unwrap(),
            SystemTime::now(),
            &BTreeSet::new(),
            &Agents::default(),
            &|_| None,
            &|_, _| None,
        );
        assert_eq!(columns[0].rows[0].meta, "plain");
    }
}
