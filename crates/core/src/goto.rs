//! Go to (⌘P; decisions.md §6, `mockups/atelier-go-to.html`, `docs/plans/go-to-and-commands.md`):
//! what the palette lists, from the vault, the tasks you opened lately and what you type.

use std::path::Path;

use crate::agents::Agents;
use crate::board_view::{self, RowState};
use crate::fuzzy;
use crate::json::Json;
use crate::task::TaskId;
use crate::vault::Vault;

/// Recent tasks shown with nothing typed;
pub const MAX_RECENT: usize = 5;
/// how many are remembered (some may be gone from the vault);
pub const RECENT_KEPT: usize = 20;
/// and the most rows a section shows once you type.
pub const MAX_TASKS: usize = 8;
pub const MAX_BOARDS: usize = 4;

/// Where a row goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Task(TaskId),
    Board(String),
}

/// A row: where it goes, its name, its detail at the right (`monom-core · review`, `9 tasks`), and
/// a task's dot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub place: Place,
    pub name: String,
    pub detail: String,
    pub dot: Option<RowState>,
}

/// A titled section: `recent`, `tasks`, `boards`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub rows: Vec<Row>,
}

/// The sections for `query`: with nothing typed, the tasks you opened lately (filled up with the
/// latest changed) then every board; typing, the tasks and boards that match, best first.
pub fn sections(vault: &Vault, agents: &Agents, recent: &[TaskId], query: &str) -> Vec<Section> {
    // Every task, as its row says it, once.
    let tasks: Vec<(Row, &TaskId)> = vault
        .boards()
        .flat_map(|board| {
            let last = board.config().columns.last().cloned();
            board.tasks().map(move |task| {
                let column = board.column_of(task);
                let dot = board_view::state(agents.of_task(&task.id).lit(), Some(column) == last.as_deref());
                let row = Row {
                    place: Place::Task(task.id.clone()),
                    name: task.title.clone().unwrap_or_else(|| task.id.to_string()),
                    detail: format!("{} \u{b7} {column}", board.name()),
                    dot: Some(dot),
                };
                (row, &task.id)
            })
        })
        .collect();
    let boards: Vec<Row> = vault
        .boards()
        .map(|board| {
            let count = board.tasks().count();
            let detail = if count == 1 { "1 task".to_string() } else { format!("{count} tasks") };
            Row { place: Place::Board(board.name().to_string()), name: board.name().to_string(), detail, dot: None }
        })
        .collect();
    let section = |title, rows: Vec<Row>| (!rows.is_empty()).then_some(Section { title, rows });
    let query = query.trim();
    if query.is_empty() {
        let row_of = |id: &TaskId| tasks.iter().find(|(_, task)| *task == id).map(|(row, _)| row.clone());
        let mut shown: Vec<Row> = recent.iter().filter_map(row_of).take(MAX_RECENT).collect();
        // Fewer opened yet: the latest changed, then by id.
        let mut latest: Vec<(&TaskId, Option<std::time::SystemTime>)> =
            vault.boards().flat_map(|board| board.tasks()).map(|task| (&task.id, task.modified)).collect();
        latest.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        for (id, _) in latest {
            if shown.len() >= MAX_RECENT {
                break;
            }
            if !shown.iter().any(|row| row.place == Place::Task(id.clone())) {
                shown.extend(row_of(id));
            }
        }
        return [section("recent", shown), section("boards", boards)].into_iter().flatten().collect();
    }
    // A branch names its task.
    let query = query.strip_prefix("task/").unwrap_or(query);
    let best = |row: &(Row, &TaskId)| fuzzy::score(query, &row.0.name).max(fuzzy::score(query, row.1.as_str()));
    let mut found: Vec<(i32, usize)> =
        tasks.iter().enumerate().filter_map(|(at, row)| best(row).map(|score| (score, at))).collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let found_tasks = found.into_iter().take(MAX_TASKS).map(|(_, at)| tasks[at].0.clone()).collect();
    let found_boards = fuzzy::rank(query, &boards, |row| &row.name).into_iter().take(MAX_BOARDS).cloned().collect();
    [section("tasks", found_tasks), section("boards", found_boards)].into_iter().flatten().collect()
}

/// `task` opened: first in the recent list, once, the list kept to `RECENT_KEPT`.
pub fn opened(recent: &[TaskId], task: &TaskId) -> Vec<TaskId> {
    std::iter::once(task.clone()).chain(recent.iter().filter(|id| *id != task).cloned()).take(RECENT_KEPT).collect()
}

/// The recent list's file in a vault (per machine, gitignored with the rest of `.atelier/`).
pub fn recent_path(vault: &Path) -> std::path::PathBuf {
    vault.join(".atelier/recent.json")
}

/// The recent list as its file says it (`["drag-cards", ...]`): what is not an id is skipped, a
/// file that is not a list is an empty list (it is only ever rebuilt by opening tasks).
pub fn recent_from(text: &str) -> Vec<TaskId> {
    let Ok(json) = Json::parse(text) else { return Vec::new() };
    let ids = json.as_array().unwrap_or_default().iter().filter_map(Json::as_str);
    ids.filter_map(|id| TaskId::parse(id).ok()).take(RECENT_KEPT).collect()
}

/// The recent list as its file holds it.
pub fn recent_text(recent: &[TaskId]) -> String {
    Json::Array(recent.iter().map(|id| Json::str(id.as_str())).collect()).to_string()
}

/// The vault's recent list, read from its file; none yet, an empty one.
pub fn load_recent(vault: &Path) -> Vec<TaskId> {
    std::fs::read_to_string(recent_path(vault)).map(|text| recent_from(&text)).unwrap_or_default()
}

/// Writes the vault's recent list, whole or not at all.
pub fn save_recent(vault: &Path, recent: &[TaskId]) -> std::io::Result<()> {
    let path = recent_path(vault);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    crate::fs::write_atomic(&path, recent_text(recent).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Report;
    use crate::space::PaneId;
    use std::time::{Duration, SystemTime};

    fn id(id: &str) -> TaskId {
        TaskId::parse(id).unwrap()
    }

    fn vault() -> Vault {
        let mut vault = Vault::from_raw([
            ("boards/monom-core/board.yml", "columns: [todo, in-progress, review, done]\n"),
            ("boards/monom-core/drag-cards.md", "---\nstatus: in-progress\n---\n# Drag tasks between columns\n"),
            ("boards/monom-core/pane-layout.md", "---\nstatus: review\n---\n# Persist pane layout per task\n"),
            ("boards/monom-core/pty-resize.md", "---\nstatus: done\n---\n# Resize the PTY on pane split\n"),
            ("boards/infra/board.yml", "columns: [todo, review, done]\n"),
            ("boards/infra/rotate-secrets.md", "---\nstatus: review\n---\n# Rotate staging secrets\n"),
            ("boards/infra/untitled.md", "---\nstatus: todo\n---\n"),
        ]);
        // The latest changed: pty-resize, then untitled.
        let at = |minutes: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(minutes * 60);
        vault.set_status(&id("pty-resize"), "done", at(100));
        vault.set_status(&id("untitled"), "todo", at(90));
        vault
    }

    fn rows(section: &Section) -> Vec<(&str, &str)> {
        section.rows.iter().map(|row| (row.name.as_str(), row.detail.as_str())).collect()
    }

    #[test]
    fn nothing_typed_lists_what_you_opened_then_every_board() {
        let mut agents = Agents::default();
        agents.report(&id("drag-cards"), PaneId(0), Report::Working, SystemTime::now());
        let shown = sections(&vault(), &agents, &[id("drag-cards"), id("gone"), id("rotate-secrets")], "");
        assert_eq!(shown.iter().map(|s| s.title).collect::<Vec<_>>(), ["recent", "boards"]);
        assert_eq!(
            rows(&shown[0]),
            [
                ("Drag tasks between columns", "monom-core \u{b7} in-progress"),
                ("Rotate staging secrets", "infra \u{b7} review"),
                ("Resize the PTY on pane split", "monom-core \u{b7} done"),
                ("untitled", "infra \u{b7} todo"),
                ("Persist pane layout per task", "monom-core \u{b7} review"),
            ],
            "what you opened, a task gone skipped, filled with the latest changed"
        );
        assert_eq!(shown[0].rows[0].dot, Some(RowState::Working), "its row's dot");
        assert_eq!(shown[0].rows[2].dot, Some(RowState::Signed));
        assert_eq!(shown[0].rows[0].place, Place::Task(id("drag-cards")));
        assert_eq!(rows(&shown[1]), [("infra", "2 tasks"), ("monom-core", "3 tasks")]);
        assert_eq!((shown[1].rows[0].place.clone(), shown[1].rows[0].dot), (Place::Board("infra".into()), None));
    }

    #[test]
    fn typing_finds_tasks_by_title_or_id_and_boards_best_first() {
        let agents = Agents::default();
        let found = sections(&vault(), &agents, &[], "pane");
        assert_eq!(found.iter().map(|s| s.title).collect::<Vec<_>>(), ["tasks"], "no board matches");
        assert_eq!(found[0].rows[0].name, "Persist pane layout per task", "its id is a prefix: first");
        assert_eq!(found[0].rows.len(), 2);
        let by_branch = sections(&vault(), &agents, &[], "task/rotate-secrets");
        assert_eq!(by_branch[0].rows[0].name, "Rotate staging secrets", "a branch reads as its task");
        let both = sections(&vault(), &agents, &[], "inf");
        assert_eq!(both.iter().map(|s| s.title).collect::<Vec<_>>(), ["boards"]);
        assert!(sections(&vault(), &agents, &[], "zzz").is_empty(), "nothing matches");
    }

    #[test]
    fn the_recent_list_round_trips_through_its_file_and_skips_what_is_not_an_id() {
        let list = [id("drag-cards"), id("pane-layout")];
        assert_eq!(recent_from(&recent_text(&list)), list);
        assert_eq!(recent_from(r#"["drag-cards", 3, "not an id!", "x"]"#), [id("drag-cards"), id("x")]);
        assert_eq!(recent_from("{}"), Vec::<TaskId>::new());
        assert_eq!(recent_from("not json"), Vec::<TaskId>::new());
    }

    #[test]
    fn opening_a_task_puts_it_first_once_and_the_list_stays_bounded() {
        let list = opened(&[id("a"), id("b")], &id("b"));
        assert_eq!(list, [id("b"), id("a")]);
        let mut long = Vec::new();
        for n in 0..RECENT_KEPT + 5 {
            long = opened(&long, &id(&format!("t{n}")));
        }
        assert_eq!(long.len(), RECENT_KEPT);
        assert_eq!(long[0], id(&format!("t{}", RECENT_KEPT + 4)));
    }
}
