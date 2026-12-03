//! Spaces saved under a vault's `.atelier/` and read back.

mod common;

use std::collections::BTreeMap;
use std::fs;

use atelier_core::space::{Axis, Layout};
use atelier_core::space_file::{self, SavedPane, SavedSpace, SpaceFileError};
use atelier_core::task::TaskId;
use common::TempDir;

fn sample() -> SavedSpace {
    let mut layout = Layout::default();
    let right = layout.split(Axis::Row);
    layout.rename(right, "server");
    let mut panes = BTreeMap::new();
    panes.insert(right, SavedPane { cwd: Some("/work/api".into()), agent: None });
    SavedSpace { layout, panes }
}

#[test]
fn a_saved_space_loads_back_from_its_task_file() {
    let vault = TempDir::new();
    let task = TaskId::parse("fix-auth").unwrap();
    assert!(space_file::load(&vault.0, Some(&task)).unwrap().is_none(), "nothing saved yet");
    space_file::save(&vault.0, Some(&task), &sample()).unwrap();
    assert!(vault.0.join(".atelier/spaces/fix-auth.json").is_file());
    assert_eq!(space_file::load(&vault.0, Some(&task)).unwrap(), Some(sample()));
    assert!(space_file::load(&vault.0, None).unwrap().is_none(), "the untitled space is its own file");
}

#[test]
fn the_state_folder_ignores_itself_in_git() {
    let vault = TempDir::new();
    space_file::save(&vault.0, None, &sample()).unwrap();
    assert_eq!(space_file::path(&vault.0, None), vault.0.join(".atelier/spaces/_untitled.json"));
    assert_eq!(fs::read_to_string(vault.0.join(".atelier/.gitignore")).unwrap(), "*\n");
    fs::write(vault.0.join(".atelier/.gitignore"), "# mine\n*\n").unwrap();
    space_file::save(&vault.0, None, &sample()).unwrap();
    assert_eq!(fs::read_to_string(vault.0.join(".atelier/.gitignore")).unwrap(), "# mine\n*\n", "never rewritten");
}

#[test]
fn a_damaged_file_is_an_error_not_an_empty_space() {
    let vault = TempDir::new();
    vault.file(".atelier/spaces/_untitled.json", "{\"schema\":1,");
    assert!(matches!(space_file::load(&vault.0, None), Err(SpaceFileError::Json(_))));
}
