//! Window locations saved under a vault's `.atelier/` and read back.

mod common;

use std::fs;

use atelier_core::state::StateFileError;
use atelier_core::task::TaskId;
use atelier_core::windows::{self, Location};
use common::TempDir;

#[test]
fn locations_load_back_as_they_were_saved() {
    let vault = TempDir::new();
    assert_eq!(windows::load(&vault.0).unwrap(), [], "nothing saved yet");
    let saved = [Location::Board("atelier".into()), Location::Space(TaskId::parse("fix-auth").unwrap())];
    windows::save(&vault.0, &saved).unwrap();
    assert!(vault.0.join(".atelier/windows.json").is_file());
    assert_eq!(fs::read_to_string(vault.0.join(".atelier/.gitignore")).unwrap(), "*\n");
    assert_eq!(windows::load(&vault.0).unwrap(), saved);
}

#[test]
fn a_damaged_file_is_an_error() {
    let vault = TempDir::new();
    vault.file(".atelier/windows.json", "{\"schema\":");
    assert!(matches!(windows::load(&vault.0), Err(StateFileError::Json(_))));
}
