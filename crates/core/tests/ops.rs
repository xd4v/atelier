//! The operations `atl` and the MCP server share, against a vault on a real disk.

mod common;

use std::fs;

use atelier_core::ops::{self, Edit, NewTask, OpError};
use atelier_core::space::PaneId;
use atelier_core::space_file::{self, SavedPane, SavedSpace};
use atelier_core::task::{Task, TaskId, Value};
use atelier_core::vault::Vault;
use atelier_core::you::{Assigned, Finder};
use common::TempDir;

fn new_task<'a>(board: &'a str, title: &'a str) -> NewTask<'a> {
    NewTask { board, title, created: "2026-12-02", template: atelier_core::template::DEFAULT, ..NewTask::default() }
}

fn invalid(result: Result<impl std::fmt::Debug, OpError>) -> String {
    match result {
        Err(OpError::Invalid(why)) => why,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// Who you are, for `dir`'s vault: `username` set, ssh never asked.
fn you(dir: &TempDir, username: &str) -> Finder {
    let settings = dir.file("support/settings.json", &format!(r#"{{"schema":2,"username":"{username}"}}"#));
    let machine = atelier_core::machine::Machine::here(&dir.0);
    Finder::new(&dir.0, machine, Some(settings), Box::new(|_: &[String]| None), true)
}

/// A vault with board `core` (todo, doing, done) and its task `undo-task-moves`.
fn vault_with_a_task() -> TempDir {
    let dir = TempDir::new();
    ops::create_board(&dir.0, &Vault::default(), "core", Some(&["todo".into(), "doing".into(), "done".into()]))
        .unwrap();
    ops::create_task(&dir.0, &Vault::load(&dir.0).unwrap(), &new_task("core", "Undo for task moves")).unwrap();
    dir
}

#[test]
fn create_board_writes_its_columns_and_creates_the_vault_if_needed() {
    let dir = TempDir::new();
    let root = dir.0.join("vault");
    let (path, columns) = ops::create_board(&root, &Vault::default(), "monom-core", None).unwrap();
    assert_eq!(columns, ["todo", "ongoing", "review", "done"]);
    assert_eq!(fs::read_to_string(path).unwrap(), "columns: [todo, ongoing, review, done]\n");
    let vault = Vault::load(&root).unwrap();
    assert_eq!(vault.board("monom-core").unwrap().config().columns, ["todo", "ongoing", "review", "done"]);

    assert!(invalid(ops::create_board(&root, &vault, "monom-core", None)).contains("already"));
    assert!(invalid(ops::create_board(&root, &vault, "Monom Core", None)).contains("lowercase"));
    assert!(invalid(ops::create_board(&root, &vault, "b", Some(&["x".into(), "x".into()]))).contains("twice"));
}

#[test]
fn a_board_is_checked_against_the_vault_then_written_apart() {
    let dir = vault_with_a_task();
    let vault = Vault::load(&dir.0).unwrap();
    let ready = ops::check_board(&dir.0, &vault, "ideas", &ops::columns_from("todo, doing ,, done")).unwrap();
    assert!(!dir.0.join("boards/ideas").exists(), "checking writes nothing");
    let path = ops::write_board(&ready).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "columns: [todo, doing, done]\n");
    assert!(invalid(ops::check_board(&dir.0, &vault, "core", &[])).contains("already"));
    assert!(invalid(ops::check_board(&dir.0, &vault, "My Ideas", &[])).contains("lowercase"));
    assert_eq!(ops::columns_from("  "), Vec::<String>::new(), "none said: the default columns");
    let default = ops::check_board(&dir.0, &vault, "later", &[]).unwrap();
    assert_eq!(default.columns, ["todo", "ongoing", "review", "done"], "ongoing: shorter (David)");
}

#[test]
fn create_task_suggests_a_unique_id_and_starts_in_the_first_column() {
    let dir = vault_with_a_task();
    let vault = Vault::load(&dir.0).unwrap();
    let (board, task) = vault.find(&TaskId::parse("undo-task-moves").unwrap()).unwrap();
    assert_eq!((board.name(), task.status.as_deref()), ("core", Some("todo")));

    let (id, path) = ops::create_task(&dir.0, &vault, &new_task("core", "Undo for task moves")).unwrap();
    assert_eq!(id.as_str(), "undo-task-moves-2");
    assert_eq!(Task::load(&path).unwrap().title(), Some("Undo for task moves"));
}

#[test]
fn create_task_takes_an_id_status_and_spec_and_refuses_what_does_not_fit() {
    let dir = vault_with_a_task();
    let vault = Vault::load(&dir.0).unwrap();
    let spec = NewTask { id: Some("m0-4"), status: Some("doing"), spec: "Ship `atl`.", ..new_task("core", "M0.4 atl") };
    let (_, path) = ops::create_task(&dir.0, &vault, &spec).unwrap();
    let task = Task::load(&path).unwrap();
    assert_eq!((task.status(), task.section_named("Spec").map(str::trim_end)), (Some("doing"), Some("Ship `atl`.")));

    assert!(invalid(ops::create_task(&dir.0, &vault, &new_task("nope", "T"))).contains("nope"));
    let taken = NewTask { id: Some("undo-task-moves"), ..new_task("core", "T") };
    assert!(invalid(ops::create_task(&dir.0, &vault, &taken)).contains("already"));
    let bad_status = NewTask { status: Some("blocked"), ..new_task("core", "T") };
    assert!(invalid(ops::create_task(&dir.0, &vault, &bad_status)).contains("todo, doing, done"));
    let bad_id = NewTask { id: Some(".hidden"), ..new_task("core", "T") };
    assert!(invalid(ops::create_task(&dir.0, &vault, &bad_id)).contains("not starting with `.`"));
    // A board and a name is how a vault tells two files apart, not a name a new file can have.
    let qualified = NewTask { id: Some("other/name"), ..new_task("core", "T") };
    assert!(invalid(ops::create_task(&dir.0, &vault, &qualified)).contains("without `/`"));
    assert!(!dir.0.join("boards/core/name.md").exists(), "nothing written");
}

#[test]
fn create_task_never_overwrites_a_file_the_vault_could_not_read() {
    let dir = vault_with_a_task();
    let broken = dir.file("boards/core/broken.md", "not a task\n");
    let vault = Vault::load(&dir.0).unwrap();
    let clash = NewTask { id: Some("broken"), ..new_task("core", "T") };
    assert!(ops::create_task(&dir.0, &vault, &clash).is_err());
    assert_eq!(fs::read_to_string(broken).unwrap(), "not a task\n");
}

#[test]
fn move_task_changes_one_line_to_a_column_of_its_board() {
    let dir = vault_with_a_task();
    let vault = Vault::load(&dir.0).unwrap();
    let path = dir.0.join("boards/core/undo-task-moves.md");
    let before = fs::read_to_string(&path).unwrap();

    ops::move_task(&dir.0, &vault, "undo-task-moves", "doing", &you(&dir, "xd4v")).unwrap();
    let after = fs::read_to_string(&path).unwrap();
    assert_eq!(after, before.replace("status: todo", "status: doing"));

    assert!(
        invalid(ops::move_task(&dir.0, &vault, "undo-task-moves", "blocked", &you(&dir, "xd4v")))
            .contains("todo, doing, done")
    );
    assert!(invalid(ops::move_task(&dir.0, &vault, "missing", "done", &you(&dir, "xd4v"))).contains("missing"));
}

#[test]
fn a_task_moved_to_ongoing_with_no_assignee_becomes_yours_in_the_same_write() {
    let dir = TempDir::new();
    ops::create_board(&dir.0, &Vault::default(), "core", None).unwrap();
    ops::create_task(&dir.0, &Vault::load(&dir.0).unwrap(), &new_task("core", "Undo for task moves")).unwrap();
    let vault = Vault::load(&dir.0).unwrap();
    let path = dir.0.join("boards/core/undo-task-moves.md");
    let before = fs::read_to_string(&path).unwrap();
    let (_, assigned) = ops::move_task(&dir.0, &vault, "undo-task-moves", "ongoing", &you(&dir, "xd4v")).unwrap();
    assert_eq!(assigned, Assigned::You("xd4v".into()));
    let after = fs::read_to_string(&path).unwrap();
    let mut lines: Vec<&str> = before.lines().collect();
    lines.insert(before.lines().position(|line| line == "---").unwrap() + 3, "assignee: xd4v");
    assert_eq!(after, format!("{}\n", lines.join("\n")).replace("status: todo", "status: ongoing"));
    fs::write(&path, &before).unwrap();
    let status = Edit::Field("status".into(), Value::Text("ongoing".into()));
    let theirs = Edit::Field("assignee".into(), Value::Text("marie".into()));
    let (task, assigned) =
        ops::edit_task(&dir.0, &vault, "undo-task-moves", &[status, theirs], &you(&dir, "xd4v")).unwrap();
    assert_eq!((task.assignee(), assigned), (Some("marie"), Assigned::Kept), "one named in the same edit wins");
}

#[test]
fn edit_task_applies_every_edit_or_none() {
    let dir = vault_with_a_task();
    let vault = Vault::load(&dir.0).unwrap();
    let edits = [
        Edit::Title("Undo any task move".into()),
        Edit::Field("assignee".into(), Value::Text("david".into())),
        Edit::Field("tags".into(), Value::List(vec!["ux".into()])),
    ];
    let (task, _) = ops::edit_task(&dir.0, &vault, "core/undo-task-moves", &edits, &you(&dir, "xd4v")).unwrap();
    assert_eq!((task.title(), task.assignee(), task.tags()), (Some("Undo any task move"), Some("david"), vec!["ux"]));

    let path = dir.0.join("boards/core/undo-task-moves.md");
    let before = fs::read_to_string(&path).unwrap();
    let half_bad = [Edit::Field("assignee".into(), Value::Text("marie".into())), Edit::Title("  ".into())];
    assert!(ops::edit_task(&dir.0, &vault, "undo-task-moves", &half_bad, &you(&dir, "xd4v")).is_err());
    assert!(
        invalid(ops::edit_task(
            &dir.0,
            &vault,
            "undo-task-moves",
            &[Edit::Field("status".into(), Value::Text("blocked".into()))],
            &you(&dir, "xd4v"),
        ))
        .contains("column")
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
}

#[test]
fn a_new_task_can_name_its_repo() {
    let dir = vault_with_a_task();
    let repos = ["github.com/org/api"];
    let new = NewTask { repos: &repos, ..new_task("core", "Fix auth") };
    let (_, path) = ops::create_task(&dir.0, &Vault::load(&dir.0).unwrap(), &new).unwrap();
    let task = Task::load(&path).unwrap();
    assert_eq!(task.repos(), ["github.com/org/api"]);
    assert_eq!(task.title(), Some("Fix auth"));
}

#[test]
fn the_id_a_title_will_get_is_known_before_the_task_is_made() {
    let dir = vault_with_a_task();
    let vault = Vault::load(&dir.0).unwrap();
    assert_eq!(ops::suggest_id(&dir.0, &vault, "core", "Fix the auth").as_str(), "fix-auth");
    assert_eq!(ops::suggest_id(&dir.0, &vault, "core", "Undo for task moves").as_str(), "undo-task-moves-2", "taken");
}

#[test]
fn a_vault_is_made_only_where_nothing_else_is() {
    let dir = TempDir::new();
    let root = dir.0.join("Atelier");
    ops::create_vault(&root, "tasks").unwrap();
    let vault = Vault::load(&root).unwrap();
    assert_eq!(vault.board("tasks").unwrap().config().columns, ["todo", "ongoing", "review", "done"]);
    assert!(root.join(".git").is_dir(), "versioned with git");
    ops::create_vault(&root, "tasks").expect("a vault already there is fine");

    let code = dir.0.join("code");
    fs::create_dir_all(code.join("src")).unwrap();
    fs::write(code.join("Cargo.toml"), "").unwrap();
    let why = invalid(ops::create_vault(&code, "tasks"));
    assert!(why.contains("not empty"), "{why}");
    assert!(!code.join("boards").exists(), "nothing added to it");

    let empty = dir.0.join("empty");
    fs::create_dir_all(&empty).unwrap();
    ops::create_vault(&empty, "tasks").unwrap();
}

#[test]
fn a_team_s_vault_is_cloned_and_must_be_a_vault() {
    let dir = TempDir::new();
    let team = dir.0.join("team");
    ops::create_vault(&team, "tasks").unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&team)
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "first"]);
    let mine = dir.0.join("mine");
    ops::clone_vault(&team.to_string_lossy(), &mine).unwrap();
    assert!(Vault::load(&mine).unwrap().board("tasks").is_some());
    let why = invalid(ops::clone_vault(&team.to_string_lossy(), &mine));
    assert!(why.contains("not empty"), "{why}");

    let not_a_vault = dir.0.join("plain");
    fs::create_dir_all(&not_a_vault).unwrap();
    std::process::Command::new("git").arg("-C").arg(&not_a_vault).args(["init", "-q"]).status().unwrap();
    fs::write(not_a_vault.join("README"), "x").unwrap();
    std::process::Command::new("git")
        .arg("-C")
        .arg(&not_a_vault)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.com", "add", "."])
        .status()
        .unwrap();
    std::process::Command::new("git")
        .arg("-C")
        .arg(&not_a_vault)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.com", "commit", "-q", "-m", "x"])
        .status()
        .unwrap();
    let why = invalid(ops::clone_vault(&not_a_vault.to_string_lossy(), &dir.0.join("other")));
    assert!(why.contains("not a vault"), "{why}");
    assert!(!dir.0.join("other").exists(), "what is not a vault is not left behind, so a retry can go there");
    let empty = dir.0.join("empty");
    fs::create_dir_all(&empty).unwrap();
    invalid(ops::clone_vault(&not_a_vault.to_string_lossy(), &empty));
    assert_eq!(fs::read_dir(&empty).unwrap().count(), 0, "an empty folder you chose stays, empty");
}

#[test]
fn a_task_is_checked_then_written() {
    let dir = vault_with_a_task();
    let vault = Vault::load(&dir.0).unwrap();
    let repos = ["github.com/org/api"];
    let new = NewTask { id: Some("fix-auth"), repos: &repos, spec: "Refresh.", ..new_task("core", "Fix auth") };
    let ready = ops::check_task(&dir.0, &vault, &new).unwrap();
    assert_eq!(ready.id.as_str(), "fix-auth");
    assert_eq!(ready.path, dir.0.join("boards/core/fix-auth.md"));
    assert!(!ready.path.exists(), "checking writes nothing");
    ops::write_task(&ready).unwrap();
    assert_eq!(fs::read_to_string(&ready.path).unwrap(), ready.contents);
    assert!(invalid(ops::write_task(&ready)).contains("already"), "never over a file");
    let taken = NewTask { id: Some("undo-task-moves"), ..new_task("core", "T") };
    assert!(invalid(ops::check_task(&dir.0, &vault, &taken)).contains("already a task"));
}

/// Board `core` (todo, doing, done; a hook on doing) with two tasks doing and one to do.
fn a_board_doing_two() -> TempDir {
    let dir = TempDir::new();
    dir.file("boards/core/board.yml", "columns: [todo, doing, done]\nhooks:\n  on_status:\n    doing: [npm run dev]\n");
    for (id, status) in [("a", "doing"), ("b", "doing"), ("c", "todo")] {
        dir.file(
            &format!("boards/core/{id}.md"),
            &format!("---\nstatus: {status}  # where it is\nowner: x\n---\n# {id}\n"),
        );
    }
    dir
}

fn read(dir: &TempDir, path: &str) -> String {
    fs::read_to_string(dir.0.join(path)).unwrap()
}

#[test]
fn a_column_renamed_takes_its_tasks_and_hooks_with_it() {
    let dir = a_board_doing_two();
    let vault = Vault::load(&dir.0).unwrap();
    assert_eq!(
        ops::rename_column(&dir.0, vault.board("core").unwrap(), "doing", "building").unwrap(),
        2,
        "its two tasks"
    );
    assert_eq!(read(&dir, "boards/core/a.md"), "---\nstatus: building # where it is\nowner: x\n---\n# a\n", "one line");
    assert_eq!(read(&dir, "boards/core/b.md"), "---\nstatus: building # where it is\nowner: x\n---\n# b\n");
    assert!(read(&dir, "boards/core/c.md").contains("status: todo"), "a task in another column, untouched");
    assert_eq!(
        read(&dir, "boards/core/board.yml"),
        "columns: [todo, building, done]\nhooks:\n  on_status:\n    building: [npm run dev]\n"
    );
    let refused =
        invalid(ops::rename_column(&dir.0, Vault::load(&dir.0).unwrap().board("core").unwrap(), "todo", "done"));
    assert!(refused.contains("already has a column `done`"), "{refused}");
}

#[test]
fn a_rename_that_cannot_finish_puts_back_what_it_did() {
    let dir = a_board_doing_two();
    let vault = Vault::load(&dir.0).unwrap();
    // A task gone since the board was read: the rename cannot write it.
    fs::remove_file(dir.0.join("boards/core/b.md")).unwrap();
    assert!(ops::rename_column(&dir.0, vault.board("core").unwrap(), "doing", "building").is_err());
    assert_eq!(
        read(&dir, "boards/core/a.md"),
        "---\nstatus: doing  # where it is\nowner: x\n---\n# a\n",
        "put back as it was"
    );
    assert!(read(&dir, "boards/core/board.yml").contains("[todo, doing, done]"), "never half renamed");
}

#[test]
fn a_board_s_file_to_edit_is_there_whatever_it_had() {
    let dir = a_board_doing_two();
    let written = read(&dir, "boards/core/board.yml");
    let path = ops::board_file_to_edit(&dir.0, Vault::load(&dir.0).unwrap().board("core").unwrap()).unwrap();
    assert_eq!(
        (path.clone(), read(&dir, "boards/core/board.yml")),
        (dir.0.join("boards/core/board.yml"), written),
        "left as it is"
    );
    // A board on the defaults: its columns written, so the file says what it does.
    dir.file("boards/plain/x.md", "---\nstatus: todo\n---\n# X\n");
    let path = ops::board_file_to_edit(&dir.0, Vault::load(&dir.0).unwrap().board("plain").unwrap()).unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "columns: [todo, ongoing, review, done]\n");
}

#[test]
fn only_an_empty_column_is_deleted() {
    let dir = a_board_doing_two();
    let vault = Vault::load(&dir.0).unwrap();
    let refused = invalid(ops::delete_column(&dir.0, vault.board("core").unwrap(), "doing"));
    assert_eq!(refused, "`doing` has 2 tasks: move them first");
    fs::remove_file(dir.0.join("boards/core/a.md")).unwrap();
    fs::remove_file(dir.0.join("boards/core/b.md")).unwrap();
    ops::delete_column(&dir.0, Vault::load(&dir.0).unwrap().board("core").unwrap(), "doing").unwrap();
    assert_eq!(read(&dir, "boards/core/board.yml"), "columns: [todo, done]\n", "its hooks with it");
    let refused = invalid(ops::delete_column(&dir.0, Vault::load(&dir.0).unwrap().board("core").unwrap(), "nowhere"));
    assert!(refused.contains("nowhere"), "a column it does not have: {refused}");
}

#[test]
fn a_column_s_layout_is_written_in_its_board_s_file() {
    use atelier_core::space::Preset;
    let dir = vault_with_a_task();
    let vault = Vault::load(&dir.0).unwrap();
    ops::set_layout(&dir.0, vault.board("core").unwrap(), "doing", Some(Preset::AgentTask)).unwrap();
    let vault = Vault::load(&dir.0).unwrap();
    assert_eq!(vault.board("core").unwrap().config().layout_of("doing"), Some(Preset::AgentTask));
    let refused = invalid(ops::set_layout(&dir.0, vault.board("core").unwrap(), "nowhere", None));
    assert!(refused.contains("nowhere"), "{refused}");
}

#[test]
fn a_board_is_renamed_with_its_tasks_and_said_as_the_vault_takes_it() {
    use atelier_core::vault::Change;
    let dir = vault_with_a_task();
    let vault = Vault::load(&dir.0).unwrap();
    let changes = ops::rename_board(&dir.0, &vault, "core", "engine").unwrap();
    assert!(!dir.0.join("boards/core").exists() && dir.0.join("boards/engine/undo-task-moves.md").is_file());
    let renamed = Vault::load(&dir.0).unwrap();
    assert!(renamed.board("core").is_none() && renamed.board("engine").is_some());
    // As the vault takes them: the old folder gone, each file written in the new.
    let gone = |path: &str| {
        changes
            .iter()
            .any(|change| matches!(change, Change::Removed { path: p } if p.as_path() == std::path::Path::new(path)))
    };
    let written = |path: &str| {
        changes.iter().any(|change| matches!(change, Change::Written { path: p, contents, .. } if p.as_path() == std::path::Path::new(path) && !contents.is_empty()))
    };
    assert!(gone("boards/core") && written("boards/engine/undo-task-moves.md"), "{changes:?}");
    assert!(written("boards/engine/board.yml"));
    let mut moved = vault.clone();
    for change in changes {
        moved.apply(change);
    }
    assert!(moved.board("engine").is_some_and(|board| board.tasks().count() == 1) && moved.board("core").is_none());
}

#[test]
fn a_board_is_renamed_only_to_a_name_a_new_board_could_take() {
    let dir = vault_with_a_task();
    ops::create_board(&dir.0, &Vault::load(&dir.0).unwrap(), "web", None).unwrap();
    let vault = Vault::load(&dir.0).unwrap();
    assert!(invalid(ops::rename_board(&dir.0, &vault, "core", "web")).contains("already exists"));
    assert!(invalid(ops::rename_board(&dir.0, &vault, "core", "Core Board")).contains("lowercase"));
    assert!(invalid(ops::rename_board(&dir.0, &vault, "nope", "other")).contains("no board"));
    assert!(ops::rename_board(&dir.0, &vault, "core", "core").unwrap().is_empty(), "the same name: nothing to do");
    assert!(dir.0.join("boards/core/undo-task-moves.md").is_file(), "refused: nothing moved");
}

#[test]
fn a_board_name_is_read_kindly_from_what_was_typed() {
    use atelier_core::ops::board_name_from;
    assert_eq!(board_name_from("engine"), "engine");
    assert_eq!(board_name_from("  Engine Room "), "engine-room");
    assert_eq!(board_name_from("web_app 2"), "web-app-2");
    assert_eq!(board_name_from("Q4 -- plans!"), "q4-plans", "one hyphen at a time, nothing else");
    assert_eq!(board_name_from("caf\u{e9}"), "caf");
    assert_eq!(board_name_from("!!"), "", "nothing a name can hold");
}

/// `vault_with_a_task`, with board `web` (todo, review, done) beside `core`.
fn two_boards() -> TempDir {
    let dir = vault_with_a_task();
    let columns = ["todo".into(), "review".into(), "done".into()];
    ops::create_board(&dir.0, &Vault::load(&dir.0).unwrap(), "web", Some(&columns)).unwrap();
    dir
}

#[test]
fn a_task_moved_to_another_board_keeps_its_file_as_written_and_its_column_when_it_can() {
    let dir = two_boards();
    let old = dir.0.join("boards/core/undo-task-moves.md");
    let written = fs::read_to_string(&old).unwrap().replace("# Undo", "<!-- kept -->\n# Undo");
    fs::write(&old, &written).unwrap();
    let work = dir.0.join("work");
    fs::create_dir_all(work.join("core/undo-task-moves/api")).unwrap();
    let id = TaskId::parse("undo-task-moves").unwrap();
    let cwd = SavedPane { cwd: Some(work.join("core/undo-task-moves/api")), ..SavedPane::default() };
    let space = SavedSpace { panes: [(PaneId(0), cwd)].into(), ..space_file::fresh() };
    space_file::save(&dir.0, &id, &space).unwrap();

    let vault = Vault::load(&dir.0).unwrap();
    let moved =
        ops::move_to_board(&dir.0, &vault, &work, "undo-task-moves", "web", None, &[], &you(&dir, "xd4v")).unwrap();
    let new = dir.0.join("boards/web/undo-task-moves.md");
    assert!(!old.exists());
    assert_eq!(fs::read_to_string(&new).unwrap(), written, "todo is a column of web: not a byte changed");
    assert_eq!((moved.from.as_str(), moved.to.as_str(), moved.path.as_path()), ("core", "web", new.as_path()));
    assert_eq!(moved.trouble, None);
    // Its folder and its space went with it.
    assert!(work.join("web/undo-task-moves/api").is_dir());
    let saved = space_file::load(&dir.0, &id).unwrap().unwrap();
    assert_eq!(saved.panes[&PaneId(0)].cwd, Some(work.join("web/undo-task-moves/api")));
    // What the app shows at once: gone from one board, on the other.
    let mut shown = vault;
    for change in moved.changes {
        shown.apply(change);
    }
    assert_eq!(shown.board_of(&id), Some("web"));
}

#[test]
fn a_task_lands_in_the_first_column_of_a_board_without_its_own() {
    let dir = two_boards();
    let work = dir.0.join("work");
    ops::move_task(&dir.0, &Vault::load(&dir.0).unwrap(), "undo-task-moves", "doing", &you(&dir, "xd4v")).unwrap();
    let before = fs::read_to_string(dir.0.join("boards/core/undo-task-moves.md")).unwrap();
    let vault = Vault::load(&dir.0).unwrap();
    let moved =
        ops::move_to_board(&dir.0, &vault, &work, "undo-task-moves", "web", None, &[], &you(&dir, "xd4v")).unwrap();
    assert_eq!(moved.task.status(), Some("todo"), "web has no doing");
    let after = fs::read_to_string(dir.0.join("boards/web/undo-task-moves.md")).unwrap();
    assert_eq!(after, before.replace("status: doing", "status: todo"), "its status line alone");
    // A column asked for is the new board's, or said.
    let vault = Vault::load(&dir.0).unwrap();
    let refused = invalid(ops::move_to_board(
        &dir.0,
        &vault,
        &work,
        "undo-task-moves",
        "core",
        Some("review"),
        &[],
        &you(&dir, "xd4v"),
    ));
    assert!(refused.contains("todo, doing, done"), "{refused}");
    let moved =
        ops::move_to_board(&dir.0, &vault, &work, "undo-task-moves", "core", Some("done"), &[], &you(&dir, "xd4v"))
            .unwrap();
    assert_eq!(moved.task.status(), Some("done"));
}

#[test]
fn a_task_moved_to_another_board_with_edits_lands_in_one_write_or_not_at_all() {
    let dir = two_boards();
    let work = dir.0.join("work");
    let vault = Vault::load(&dir.0).unwrap();
    let edits = [Edit::Title("Undo, moved".into()), Edit::Field("assignee".into(), Value::Text("david".into()))];
    let moved =
        ops::move_to_board(&dir.0, &vault, &work, "undo-task-moves", "web", None, &edits, &you(&dir, "xd4v")).unwrap();
    let file = fs::read_to_string(dir.0.join("boards/web/undo-task-moves.md")).unwrap();
    assert!(file.contains("# Undo, moved") && file.contains("assignee: david"), "{file}");
    assert_eq!(moved.task.to_raw(), file, "what the vault is told is what was written");
    // An edit refused: nothing moves.
    let vault = Vault::load(&dir.0).unwrap();
    let refused = invalid(ops::move_to_board(
        &dir.0,
        &vault,
        &work,
        "undo-task-moves",
        "core",
        None,
        &[Edit::Title(" ".into())],
        &you(&dir, "xd4v"),
    ));
    assert!(refused.contains("empty"), "{refused}");
    assert!(
        dir.0.join("boards/web/undo-task-moves.md").exists() && !dir.0.join("boards/core/undo-task-moves.md").exists()
    );
    // On its board already: its column and its edits, one write.
    let both = [Edit::Title("Undo, kept".into())];
    let moved =
        ops::move_to_board(&dir.0, &vault, &work, "undo-task-moves", "web", Some("done"), &both, &you(&dir, "xd4v"))
            .unwrap();
    assert_eq!((moved.task.status(), moved.task.title()), (Some("done"), Some("Undo, kept")));
}

#[test]
fn a_task_whose_file_cannot_leave_its_board_stays_on_it_alone_and_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let dir = two_boards();
    let core = dir.0.join("boards/core");
    let vault = Vault::load(&dir.0).unwrap();
    fs::set_permissions(&core, fs::Permissions::from_mode(0o555)).unwrap();
    let result = ops::move_to_board(
        &dir.0,
        &vault,
        &dir.0.join("work"),
        "undo-task-moves",
        "web",
        None,
        &[],
        &you(&dir, "xd4v"),
    );
    fs::set_permissions(&core, fs::Permissions::from_mode(0o755)).unwrap();
    let said = result.unwrap_err().to_string();
    assert!(said.contains("could not leave core") && said.contains("nothing moved"), "{said}");
    assert!(core.join("undo-task-moves.md").exists() && !dir.0.join("boards/web/undo-task-moves.md").exists());
}

#[test]
fn a_task_is_never_moved_over_another_or_to_no_board() {
    let dir = two_boards();
    let work = dir.0.join("work");
    let theirs = dir.file("boards/web/undo-task-moves.md", "---\nstatus: todo\n---\n# Another\n");
    let vault = Vault::load(&dir.0).unwrap();
    let refused = invalid(ops::move_to_board(
        &dir.0,
        &vault,
        &work,
        "core/undo-task-moves",
        "web",
        None,
        &[],
        &you(&dir, "xd4v"),
    ));
    assert!(refused.contains("already"), "{refused}");
    assert!(dir.0.join("boards/core/undo-task-moves.md").exists());
    assert_eq!(fs::read_to_string(theirs).unwrap(), "---\nstatus: todo\n---\n# Another\n");
    let refused = invalid(ops::move_to_board(
        &dir.0,
        &vault,
        &work,
        "core/undo-task-moves",
        "nope",
        None,
        &[],
        &you(&dir, "xd4v"),
    ));
    assert!(refused.contains("no board `nope`"), "{refused}");
    // On its board already: only its column, if one is asked.
    let moved = ops::move_to_board(
        &dir.0,
        &vault,
        &work,
        "core/undo-task-moves",
        "core",
        Some("done"),
        &[],
        &you(&dir, "xd4v"),
    )
    .unwrap();
    assert_eq!((moved.from.as_str(), moved.to.as_str(), moved.task.status()), ("core", "core", Some("done")));
}

#[test]
fn a_task_started_by_its_move_to_another_board_is_yours_as_any_start() {
    let dir = vault_with_a_task();
    let columns = ["todo".into(), "ongoing".into()];
    ops::create_board(&dir.0, &Vault::load(&dir.0).unwrap(), "live", Some(&columns)).unwrap();
    let (vault, work) = (Vault::load(&dir.0).unwrap(), dir.0.join("work"));
    let moved =
        ops::move_to_board(&dir.0, &vault, &work, "undo-task-moves", "live", Some("ongoing"), &[], &you(&dir, "xd4v"))
            .unwrap();
    assert_eq!(moved.assigned, atelier_core::you::Assigned::You("xd4v".into()));
    let file = fs::read_to_string(dir.0.join("boards/live/undo-task-moves.md")).unwrap();
    assert!(file.contains("status: ongoing") && file.contains("assignee: xd4v"), "one write: {file}");
    // Moved on in a column it was already in: not started, nobody assigned.
    let vault = Vault::load(&dir.0).unwrap();
    let back =
        ops::move_to_board(&dir.0, &vault, &work, "undo-task-moves", "core", Some("todo"), &[], &you(&dir, "me"));
    assert_eq!(back.unwrap().assigned, atelier_core::you::Assigned::Kept);
}
