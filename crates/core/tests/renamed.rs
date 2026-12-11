//! Atelier's folders, brought over to oyez's (decisions.md §2, `docs/plans/rename-to-oyez.md`).

mod common;

use std::fs;

use common::TempDir;
use oyez_core::renamed;

fn read(path: &std::path::Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn a_folder_with_no_new_one_is_moved_whole_without_what_is_dropped() {
    let dir = TempDir::new();
    dir.file("Atelier/settings.json", "{}");
    dir.file("Atelier/histories/a.txt", "ls");
    dir.file("Atelier/atelier.sock", "");
    dir.file("Atelier/shell/atelier.zsh", "old");
    let (old, new) = (dir.0.join("Atelier"), dir.0.join("oyez"));
    renamed::carry(&old, &new, &["atelier.sock", "shell"]).unwrap();
    assert!(!old.exists(), "nothing left behind");
    assert_eq!(read(&new.join("settings.json")), "{}");
    assert_eq!(read(&new.join("histories/a.txt")), "ls");
    assert!(!new.join("atelier.sock").exists() && !new.join("shell").exists(), "dropped, not carried");
}

#[test]
fn into_a_new_folder_already_there_only_what_it_lacks_moves() {
    let dir = TempDir::new();
    dir.file("Atelier/settings.json", "old");
    dir.file("Atelier/drafts/x.md", "draft");
    dir.file("oyez/settings.json", "new");
    let (old, new) = (dir.0.join("Atelier"), dir.0.join("oyez"));
    renamed::carry(&old, &new, &[]).unwrap();
    assert_eq!(read(&new.join("settings.json")), "new", "the new one's own kept");
    assert_eq!(read(&new.join("drafts/x.md")), "draft", "what it lacked brought over");
    assert_eq!(read(&old.join("settings.json")), "old", "what it had already stays where it was, never lost");
    assert!(!old.join("drafts").exists());
}

#[test]
fn an_emptied_old_folder_goes_and_none_at_all_changes_nothing() {
    let dir = TempDir::new();
    dir.file("Atelier/a", "a");
    dir.file("oyez/b", "b");
    let (old, new) = (dir.0.join("Atelier"), dir.0.join("oyez"));
    renamed::carry(&old, &new, &[]).unwrap();
    assert!(!old.exists(), "emptied, so gone");
    assert_eq!(read(&new.join("a")), "a");
    let (none, untouched) = (dir.0.join("nothing"), dir.0.join("not-made"));
    renamed::carry(&none, &untouched, &[]).unwrap();
    assert!(!untouched.exists(), "nothing to bring, nothing made");
}

#[test]
fn this_mac_s_folder_comes_over_and_its_old_socket_and_scripts_do_not() {
    let home = TempDir::new();
    home.file("Library/Application Support/Atelier/settings.json", "{\"schema\":2}");
    home.file("Library/Application Support/Atelier/backups/claude.json", "{}");
    home.file("Library/Application Support/Atelier/atelier.sock", "");
    home.file("Library/Application Support/Atelier/shell/atelier.bash", "");
    renamed::carry_support(&home.0).unwrap();
    let support = oyez_core::settings::support_dir(&home.0);
    assert_eq!(support, home.0.join("Library/Application Support/oyez"));
    assert_eq!(read(&support.join("settings.json")), "{\"schema\":2}");
    assert_eq!(read(&support.join("backups/claude.json")), "{}", "Connect's backups, for an exact undo");
    assert!(!support.join("atelier.sock").exists() && !support.join("shell").exists());
    assert!(!home.0.join("Library/Application Support/Atelier").exists());
}

#[test]
fn a_vault_s_state_comes_over_still_out_of_git() {
    let vault = TempDir::new();
    vault.file(".atelier/.gitignore", "*\n");
    vault.file(".atelier/spaces/fix-auth.json", "{\"schema\":1}");
    vault.file(".atelier/hooks-trusted.json", "{}");
    renamed::carry_state(&vault.0).unwrap();
    let state = vault.0.join(oyez_core::state::STATE_DIR);
    assert_eq!(state, vault.0.join(".oyez"));
    assert_eq!(read(&state.join("spaces/fix-auth.json")), "{\"schema\":1}");
    assert_eq!(read(&state.join("hooks-trusted.json")), "{}", "trusted hooks do not ask again");
    assert_eq!(read(&state.join(".gitignore")), "*\n");
    assert!(!vault.0.join(".atelier").exists());
}
