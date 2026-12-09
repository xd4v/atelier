//! Spaces saved under a vault's `.atelier/` and read back.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use atelier_core::space::{Axis, Layout, PaneId};
use atelier_core::space_file::{self, SavedPane, SavedSpace};
use atelier_core::state::StateFileError;
use atelier_core::task::TaskId;
use common::TempDir;

fn task() -> TaskId {
    TaskId::parse("fix-auth").unwrap()
}

fn sample() -> SavedSpace {
    let mut layout = Layout::default();
    let right = layout.split(Axis::Row);
    layout.rename(right, "server");
    let mut panes = BTreeMap::new();
    panes.insert(
        right,
        SavedPane {
            cwd: Some("/work/api".into()),
            agent: None,
            task_file: false,
            file: None,
            diff: false,
            preview: false,
        },
    );
    SavedSpace { layout, panes, arrange: None }
}

#[test]
fn a_saved_space_loads_back_from_its_task_file() {
    let vault = TempDir::new();
    let task = TaskId::parse("fix-auth").unwrap();
    assert!(space_file::load(&vault.0, &task).unwrap().is_none(), "nothing saved yet");
    space_file::save(&vault.0, &task, &sample()).unwrap();
    assert!(vault.0.join(".atelier/spaces/fix-auth.json").is_file());
    assert_eq!(space_file::load(&vault.0, &task).unwrap(), Some(sample()));
    let other = TaskId::parse("other").unwrap();
    assert!(space_file::load(&vault.0, &other).unwrap().is_none(), "each task has its own file");
}

#[test]
fn the_state_folder_ignores_itself_in_git() {
    let vault = TempDir::new();
    space_file::save(&vault.0, &task(), &sample()).unwrap();
    assert_eq!(space_file::path(&vault.0, &task()), vault.0.join(".atelier/spaces/fix-auth.json"));
    assert_eq!(fs::read_to_string(vault.0.join(".atelier/.gitignore")).unwrap(), "*\n");
    fs::write(vault.0.join(".atelier/.gitignore"), "# mine\n*\n").unwrap();
    space_file::save(&vault.0, &task(), &sample()).unwrap();
    assert_eq!(fs::read_to_string(vault.0.join(".atelier/.gitignore")).unwrap(), "# mine\n*\n", "never rewritten");
}

#[test]
fn every_pane_reopens_in_a_folder_that_is_there() {
    let vault = TempDir::new();
    let (api, gone) = (vault.0.join("api"), vault.0.join("gone"));
    fs::create_dir(&api).unwrap();
    let fallback = Path::new("/");
    let fresh = space_file::load_to_reopen(&vault.0, &task(), fallback).unwrap();
    assert_eq!(fresh.layout.tabs().len(), 2, "nothing saved: a shell and the task file");
    assert_eq!(fresh.panes[&PaneId(0)].cwd.as_deref(), Some(fallback), "the shell");
    let task_file = fresh.layout.tabs()[1];
    assert!(fresh.panes[&task_file].task_file && fresh.panes[&task_file].cwd.is_none(), "the file has no folder");

    let mut layout = Layout::default();
    let (second, third) = (layout.split(Axis::Row), layout.split(Axis::Column));
    let mut panes = BTreeMap::new();
    panes.insert(
        PaneId(0),
        SavedPane { cwd: Some(api.clone()), agent: None, task_file: false, file: None, diff: false, preview: false },
    );
    panes.insert(
        second,
        SavedPane { cwd: Some(gone), agent: None, task_file: false, file: None, diff: false, preview: false },
    );
    panes.insert(third, SavedPane { file: Some(api.join("notes.md")), ..SavedPane::default() });
    space_file::save(&vault.0, &task(), &SavedSpace { layout: layout.clone(), panes, arrange: None }).unwrap();
    let reopened = space_file::load_to_reopen(&vault.0, &task(), fallback).unwrap();
    assert_eq!(reopened.layout, layout);
    let cwd = |pane| reopened.panes[&pane].cwd.clone();
    assert_eq!(cwd(PaneId(0)), Some(api.clone()));
    assert_eq!(cwd(second), Some(fallback.into()), "its folder is gone");
    assert_eq!(cwd(third), None, "the file reader has no folder");
    assert_eq!(reopened.panes[&third].file, Some(api.join("notes.md")), "even a file gone stays the reader's");
}

#[test]
fn a_damaged_file_is_an_error_not_an_empty_space() {
    let vault = TempDir::new();
    vault.file(".atelier/spaces/fix-auth.json", "{\"schema\":1,");
    assert!(matches!(space_file::load(&vault.0, &task()), Err(StateFileError::Json(_))));
}

#[test]
fn a_task_landing_in_a_column_with_a_layout_arranges_its_space_when_it_next_opens() {
    use atelier_core::space::Preset;
    let vault = TempDir::new();
    // Never opened: a fresh space, to be arranged.
    space_file::arrange_on_open(&vault.0, &task(), Preset::Review).unwrap();
    let saved = space_file::load(&vault.0, &task()).unwrap().expect("written");
    assert_eq!(saved.arrange, Some(Preset::Review));
    assert_eq!(saved.layout, space_file::fresh().layout, "as it would first open");
    // Opened before: its layout and panes kept, the arrangement asked.
    space_file::save(&vault.0, &task(), &sample()).unwrap();
    space_file::arrange_on_open(&vault.0, &task(), Preset::AgentTask).unwrap();
    let saved = space_file::load(&vault.0, &task()).unwrap().unwrap();
    assert_eq!((saved.layout, saved.arrange), (sample().layout, Some(Preset::AgentTask)));
}

#[test]
fn a_space_saved_follows_its_task_s_folder_to_another_board() {
    let vault = TempDir::new();
    let mut space = sample();
    let (reader, other) = (space.layout.split(Axis::Column), space.layout.split(Axis::Column));
    let shell = PaneId(1);
    space.panes.get_mut(&shell).unwrap().cwd = Some("/work/core/fix-auth/api/src".into());
    let file = SavedPane { file: Some("/work/core/fix-auth/api/README.md".into()), ..SavedPane::default() };
    space.panes.insert(reader, file);
    space.panes.insert(other, SavedPane { cwd: Some("/work/core/fix-auth-2".into()), ..SavedPane::default() });
    space_file::save(&vault.0, &task(), &space).unwrap();

    let (from, to) = (Path::new("/work/core/fix-auth"), Path::new("/work/web/fix-auth"));
    space_file::folder_moved(&vault.0, &task(), from, to).unwrap();
    let moved = space_file::load(&vault.0, &task()).unwrap().unwrap();
    assert_eq!(moved.panes[&shell].cwd.as_deref(), Some(Path::new("/work/web/fix-auth/api/src")));
    assert_eq!(moved.panes[&reader].file.as_deref(), Some(Path::new("/work/web/fix-auth/api/README.md")));
    assert_eq!(moved.panes[&other].cwd.as_deref(), Some(Path::new("/work/core/fix-auth-2")), "not in it");
    assert_eq!(moved.layout, space.layout, "the rest as it was");
    // Never opened: nothing saved, nothing written.
    let other = TaskId::parse("other").unwrap();
    space_file::folder_moved(&vault.0, &other, from, to).unwrap();
    assert!(space_file::load(&vault.0, &other).unwrap().is_none());
}
