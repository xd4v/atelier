//! Go to (⌘P; decisions.md §6, `mockups/atelier-go-to.html`, `docs/plans/go-to-and-commands.md`):
//! what the palette lists, from the vault, the tasks you opened lately and what you type.

use std::path::{Path, PathBuf};

use crate::agents::Agents;
use crate::board_view::{self, CheckWords, RowState};
use crate::fuzzy;
use crate::json::Json;
use crate::task::TaskId;
use crate::vault::{Board, TaskSummary, Vault};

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
    /// Another of this Mac's vaults, by its folder: switched to.
    Vault(PathBuf),
}

/// Another of this Mac's vaults, as Go to lists it (`atelier-go-to`): its name, its folder, how
/// many boards it has and agents wait on you there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherVault {
    pub name: String,
    pub path: PathBuf,
    pub boards: usize,
    pub waiting: usize,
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
pub fn sections(
    vault: &Vault,
    agents: &Agents,
    checks: &CheckWords<'_>,
    others: &[OtherVault],
    recent: &[TaskId],
    query: &str,
) -> Vec<Section> {
    // Every task, borrowed: a row is made only for what is shown.
    let tasks: Vec<(&Board, &TaskSummary)> =
        vault.boards().flat_map(|board| board.tasks().map(move |task| (board, task))).collect();
    let row = |(board, task): (&Board, &TaskSummary)| {
        let column = board.column_of(task);
        let last = board.config().done();
        Row {
            place: Place::Task(task.id.clone()),
            name: task.title.clone().unwrap_or_else(|| task.id.to_string()),
            detail: format!("{} \u{b7} {column}", board.name()),
            dot: Some(board_view::state(
                agents.of_task(&task.id).lit(),
                checks(&task.id, column).as_ref(),
                Some(column) == last,
            )),
        }
    };
    let boards: Vec<Row> = vault
        .boards()
        .map(|board| {
            let count = board.tasks().count();
            let detail = crate::words::count(count, "task");
            Row { place: Place::Board(board.name().to_string()), name: board.name().to_string(), detail, dot: None }
        })
        .collect();
    let vaults: Vec<Row> = others
        .iter()
        .map(|other| {
            let boards = crate::words::count(other.boards, "board");
            let detail = match other.waiting {
                0 => boards,
                waiting => format!("{boards} \u{b7} {waiting} waiting"),
            };
            Row { place: Place::Vault(other.path.clone()), name: other.name.clone(), detail, dot: None }
        })
        .collect();
    let section = |title, rows: Vec<Row>| (!rows.is_empty()).then_some(Section { title, rows });
    let query = query.trim();
    if query.is_empty() {
        let found = |id: &TaskId| vault.find(id).ok();
        let mut shown: Vec<(&Board, &TaskSummary)> = Vec::new();
        for (board, task) in recent.iter().filter_map(found) {
            if shown.len() < MAX_RECENT && !shown.iter().any(|(_, seen)| seen.id == task.id) {
                shown.push((board, task));
            }
        }
        // Fewer opened yet: the latest changed, then by id; the few needed, in one pass.
        let mut latest: Vec<(&Board, &TaskSummary)> = Vec::new();
        let newer = |a: &TaskSummary, b: &TaskSummary| b.modified.cmp(&a.modified).then(a.id.cmp(&b.id));
        for &(board, task) in &tasks {
            if shown.iter().any(|(_, seen)| seen.id == task.id) {
                continue;
            }
            let at = latest.partition_point(|(_, kept)| newer(kept, task).is_lt());
            if at < MAX_RECENT {
                latest.insert(at, (board, task));
                latest.truncate(MAX_RECENT);
            }
        }
        shown.extend(latest.into_iter().take(MAX_RECENT - shown.len()));
        let recent_rows = shown.into_iter().map(row).collect();
        let sections = [section("recent", recent_rows), section("boards", boards), section("other vaults", vaults)];
        return sections.into_iter().flatten().collect();
    }
    // A branch names its task.
    let typed = fuzzy::Query::new(query.strip_prefix("task/").unwrap_or(query));
    let best = |(_, task): &(&Board, &TaskSummary)| {
        let title = task.title.as_deref().map(|title| typed.score(title)).unwrap_or(None);
        title.max(typed.score(task.id.as_str()))
    };
    let mut found: Vec<(i32, usize)> =
        tasks.iter().enumerate().filter_map(|(at, task)| best(task).map(|score| (score, at))).collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let found_tasks = found.into_iter().take(MAX_TASKS).map(|(_, at)| row(tasks[at])).collect();
    let found_boards = fuzzy::rank(query, &boards, |row| &row.name).into_iter().take(MAX_BOARDS).cloned().collect();
    let found_vaults = fuzzy::rank(query, &vaults, |row| &row.name).into_iter().take(MAX_BOARDS).cloned().collect();
    let sections =
        [section("tasks", found_tasks), section("boards", found_boards), section("other vaults", found_vaults)];
    sections.into_iter().flatten().collect()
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
    use crate::checks::Card;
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
    fn other_vaults_come_last_and_are_found_by_name() {
        let agents = Agents::default();
        let others = [
            OtherVault { name: "personal".into(), path: "/v/personal".into(), boards: 3, waiting: 1 },
            OtherVault { name: "client-acme".into(), path: "/v/acme".into(), boards: 2, waiting: 0 },
        ];
        let shown = sections(&vault(), &agents, &|_, _| None, &others, &[], "");
        let last = shown.last().unwrap();
        assert_eq!(last.title, "other vaults");
        assert_eq!(rows(last), [("personal", "3 boards \u{b7} 1 waiting"), ("client-acme", "2 boards")]);
        assert_eq!(last.rows[0].place, Place::Vault("/v/personal".into()));
        let typed = sections(&vault(), &agents, &|_, _| None, &others, &[], "acme");
        assert_eq!(typed.last().map(|s| (s.title, rows(s))), Some(("other vaults", vec![("client-acme", "2 boards")])));
        assert!(!sections(&vault(), &agents, &|_, _| None, &[], &[], "").iter().any(|s| s.title == "other vaults"));
    }

    #[test]
    fn nothing_typed_lists_what_you_opened_then_every_board() {
        let mut agents = Agents::default();
        agents.report(&id("drag-cards"), PaneId(0), Report::Working, SystemTime::now());
        let shown =
            sections(&vault(), &agents, &|_, _| None, &[], &[id("drag-cards"), id("gone"), id("rotate-secrets")], "");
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
        assert_eq!(shown[0].rows[2].dot, Some(RowState::Done));
        let rotate = |card: Card| {
            move |task: &TaskId, column: &str| {
                (task.as_str() == "rotate-secrets" && column == "review").then(|| card.clone())
            }
        };
        let failed = sections(&vault(), &agents, &rotate(Card::Failed("x".into())), &[], &[id("rotate-secrets")], "");
        assert_eq!(failed[0].rows[0].dot, Some(RowState::Failed), "a check failed: coral, as on its card");
        let hook = Card::Running { hook: "push".into(), since: SystemTime::now() };
        let running = sections(&vault(), &agents, &rotate(hook), &[], &[id("rotate-secrets")], "");
        assert_eq!(running[0].rows[0].dot, Some(RowState::Automating), "a hook running: violet, as on its card");
        assert_eq!(shown[0].rows[0].place, Place::Task(id("drag-cards")));
        assert_eq!(rows(&shown[1]), [("infra", "2 tasks"), ("monom-core", "3 tasks")]);
        assert_eq!((shown[1].rows[0].place.clone(), shown[1].rows[0].dot), (Place::Board("infra".into()), None));
    }

    #[test]
    fn a_task_whose_agent_stopped_is_blue_in_go_to_until_you_look() {
        let mut agents = Agents::default();
        agents.report(&id("rotate-secrets"), PaneId(0), Report::Done, SystemTime::now());
        let dot =
            |agents: &Agents| sections(&vault(), agents, &|_, _| None, &[], &[id("rotate-secrets")], "")[0].rows[0].dot;
        assert_eq!(dot(&agents), Some(RowState::Waiting), "done, not seen: waiting on you");
        agents.look(&id("rotate-secrets"), &[PaneId(0)]);
        assert_eq!(dot(&agents), Some(RowState::Idle), "seen");
    }

    #[test]
    fn typing_finds_tasks_by_title_or_id_and_boards_best_first() {
        let agents = Agents::default();
        let found = sections(&vault(), &agents, &|_, _| None, &[], &[], "pane");
        assert_eq!(found.iter().map(|s| s.title).collect::<Vec<_>>(), ["tasks"], "no board matches");
        assert_eq!(found[0].rows[0].name, "Persist pane layout per task", "its id is a prefix: first");
        assert_eq!(found[0].rows.len(), 2);
        let by_branch = sections(&vault(), &agents, &|_, _| None, &[], &[], "task/rotate-secrets");
        assert_eq!(by_branch[0].rows[0].name, "Rotate staging secrets", "a branch reads as its task");
        let both = sections(&vault(), &agents, &|_, _| None, &[], &[], "inf");
        assert_eq!(both.iter().map(|s| s.title).collect::<Vec<_>>(), ["boards"]);
        assert!(sections(&vault(), &agents, &|_, _| None, &[], &[], "zzz").is_empty(), "nothing matches");
    }

    #[test]
    fn the_recent_list_round_trips_through_its_file_and_skips_what_is_not_an_id() {
        let list = [id("drag-cards"), id("pane-layout")];
        assert_eq!(recent_from(&recent_text(&list)), list);
        assert_eq!(recent_from(r#"["drag-cards", 3, ".hidden", "x"]"#), [id("drag-cards"), id("x")]);
        assert_eq!(recent_from("{}"), Vec::<TaskId>::new());
        assert_eq!(recent_from("not json"), Vec::<TaskId>::new());
    }

    /// A vault of `boards` boards of `per` tasks each, with titles like a real board's.
    fn big(boards: usize, per: usize) -> Vault {
        let mut files = Vec::new();
        for b in 0..boards {
            files.push((format!("boards/board-{b}/board.yml"), "columns: [todo, doing, done]\n".to_string()));
            for t in 0..per {
                let text = format!("---\nstatus: todo\n---\n# Make the {t}th widget render on board {b}\n");
                files.push((format!("boards/board-{b}/task-{b}-{t}.md"), text));
            }
        }
        Vault::from_raw(files.iter().map(|(path, text)| (path.as_str(), text.as_str())))
    }

    #[test]
    #[ignore = "a measure, run by hand: cargo test -p atelier-core --release goto -- --ignored --nocapture"]
    fn a_keystroke_over_ten_thousand_tasks_is_well_within_a_frame() {
        let vault = big(40, 250);
        let agents = Agents::default();
        for query in ["", "w", "wid", "widget render", "task-39-249", "zzz"] {
            let started = std::time::Instant::now();
            let found = sections(&vault, &agents, &|_, _| None, &[], &[], query);
            println!("{query:>16}: {:?}, {} sections", started.elapsed(), found.len());
        }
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
