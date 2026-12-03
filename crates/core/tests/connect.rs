//! Connecting agents on real files (docs/plans/connecting-agents.md): every write backed up first,
//! connecting twice the same as once, and disconnecting restores the file byte for byte when
//! nothing else changed it; otherwise only Atelier's hooks come out.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use atelier_core::connect::{self, Harness, Hooked, Profile};
use atelier_core::json::Json;
use common::TempDir;

const ATL: &str = "/Applications/Atelier.app/Contents/MacOS/atl";

fn atl() -> &'static Path {
    Path::new(ATL)
}

fn fixture(name: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/agents").join(name)).unwrap()
}

/// A Claude Code profile folder in `dir`, its settings `text` if any.
fn claude(dir: &TempDir, text: Option<&str>) -> Profile {
    let folder = dir.0.join(".claude");
    fs::create_dir_all(&folder).unwrap();
    if let Some(text) = text {
        fs::write(folder.join("settings.json"), text).unwrap();
    }
    Profile { harness: Harness::Claude, folder }
}

fn backups(dir: &TempDir) -> PathBuf {
    dir.0.join("support/backups")
}

#[test]
fn connecting_and_disconnecting_gives_back_the_very_bytes() {
    for name in ["claude-like-yours.json", "claude-with-hooks.json", "claude-odd.json"] {
        let dir = TempDir::new();
        let original = fixture(name);
        let profile = claude(&dir, Some(&original));
        assert_eq!(profile.state(atl()), Ok(Hooked::No), "{name}");
        profile.connect(atl(), &backups(&dir)).unwrap();
        assert_eq!(profile.state(atl()), Ok(Hooked::Yes), "{name}");
        let connected = fs::read(profile.file()).unwrap();
        profile.connect(atl(), &backups(&dir)).unwrap();
        assert_eq!(fs::read(profile.file()).unwrap(), connected, "{name}: twice is once");
        profile.disconnect(&backups(&dir)).unwrap();
        assert_eq!(fs::read_to_string(profile.file()).unwrap(), original, "{name}: byte for byte");
        assert_eq!(profile.state(atl()), Ok(Hooked::No));
        assert_eq!(fs::read_dir(backups(&dir)).map(|files| files.count()).unwrap_or(0), 0, "{name}: no backup left");
    }
}

#[test]
fn a_config_only_you_can_read_stays_so_and_so_does_its_backup() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    let profile = claude(&dir, Some(&fixture("claude-like-yours.json")));
    fs::set_permissions(profile.file(), fs::Permissions::from_mode(0o600)).unwrap();
    profile.connect(atl(), &backups(&dir)).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&profile.file()), 0o600, "its env may hold secrets");
    let backup = fs::read_dir(backups(&dir)).unwrap().next().unwrap().unwrap().path();
    assert_eq!(mode(&backup), 0o600, "the backup holds the same");
    profile.disconnect(&backups(&dir)).unwrap();
    assert_eq!(mode(&profile.file()), 0o600);
}

#[test]
fn a_file_that_was_not_there_is_not_there_after() {
    let dir = TempDir::new();
    let profile = claude(&dir, None);
    profile.connect(atl(), &backups(&dir)).unwrap();
    assert!(profile.file().exists());
    profile.disconnect(&backups(&dir)).unwrap();
    assert!(!profile.file().exists());
    let codex = Profile { harness: Harness::Codex, folder: dir.0.join(".codex") };
    fs::create_dir_all(&codex.folder).unwrap();
    codex.connect(atl(), &backups(&dir)).unwrap();
    assert_eq!(codex.file(), dir.0.join(".codex/hooks.json"));
    assert_eq!(codex.state(atl()), Ok(Hooked::Yes));
    codex.disconnect(&backups(&dir)).unwrap();
    assert!(!codex.file().exists());
}

#[test]
fn a_change_made_since_is_kept_and_only_ours_come_out() {
    let dir = TempDir::new();
    let profile = claude(&dir, Some(&fixture("claude-like-yours.json")));
    profile.connect(atl(), &backups(&dir)).unwrap();
    // Claude Code changes a setting meanwhile (a `/model` switch).
    let changed = fs::read_to_string(profile.file()).unwrap().replace("\"model\": \"opus\"", "\"model\": \"sonnet\"");
    fs::write(profile.file(), changed).unwrap();
    profile.disconnect(&backups(&dir)).unwrap();
    let after = Json::parse(&fs::read_to_string(profile.file()).unwrap()).unwrap();
    let mut expected = Json::parse(&fixture("claude-like-yours.json")).unwrap();
    if let Json::Object(fields) = &mut expected {
        fields.iter_mut().find(|(key, _)| key == "model").unwrap().1 = Json::str("sonnet");
    }
    assert_eq!(after, expected, "their change kept, ours gone, nothing else touched");
}

#[test]
fn a_config_that_cannot_be_read_is_left_alone() {
    let dir = TempDir::new();
    let original = fixture("invalid.json");
    let profile = claude(&dir, Some(&original));
    let why = profile.connect(atl(), &backups(&dir)).unwrap_err();
    assert!(why.contains("not valid JSON"), "{why}");
    assert_eq!(fs::read_to_string(profile.file()).unwrap(), original, "untouched");
    assert!(!backups(&dir).exists() || fs::read_dir(backups(&dir)).unwrap().count() == 0, "nothing kept");
}

#[test]
fn a_connect_cut_off_before_its_backup_was_written_does_not_block_the_next() {
    let dir = TempDir::new();
    let original = fixture("claude-like-yours.json");
    let profile = claude(&dir, Some(&original));
    // The private file made, then Atelier gone before a byte of it: the config was never touched.
    let record = record_of(&profile, &dir);
    fs::create_dir_all(backups(&dir)).unwrap();
    fs::write(&record, "").unwrap();
    profile.connect(atl(), &backups(&dir)).unwrap();
    profile.disconnect(&backups(&dir)).unwrap();
    assert_eq!(fs::read_to_string(profile.file()).unwrap(), original, "back byte for byte");
}

/// Where a connect keeps `profile`'s backup, found by connecting elsewhere and looking.
fn record_of(profile: &Profile, dir: &TempDir) -> PathBuf {
    let scratch = dir.0.join("scratch-backups");
    profile.connect(atl(), &scratch).unwrap();
    let name = fs::read_dir(&scratch).unwrap().next().unwrap().unwrap().file_name();
    profile.disconnect(&scratch).unwrap();
    backups(dir).join(name)
}

#[test]
fn a_config_kept_elsewhere_by_a_link_stays_a_link() {
    // Dotfiles: `~/.claude/settings.json` a link to a file in a repo.
    let dir = TempDir::new();
    let original = fixture("claude-like-yours.json");
    let kept = dir.0.join("dotfiles/claude-settings.json");
    fs::create_dir_all(kept.parent().unwrap()).unwrap();
    fs::write(&kept, &original).unwrap();
    let profile = claude(&dir, None);
    std::os::unix::fs::symlink(&kept, profile.file()).unwrap();
    profile.connect(atl(), &backups(&dir)).unwrap();
    assert!(fs::symlink_metadata(profile.file()).unwrap().file_type().is_symlink(), "still a link");
    assert_eq!(profile.state(atl()), Ok(Hooked::Yes), "the file it points to has the hooks");
    profile.disconnect(&backups(&dir)).unwrap();
    assert!(fs::symlink_metadata(profile.file()).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_to_string(&kept).unwrap(), original);
}

#[test]
fn a_moved_atl_is_reconnected_and_the_first_backup_kept() {
    let dir = TempDir::new();
    let original = fixture("claude-with-hooks.json");
    let profile = claude(&dir, Some(&original));
    profile.connect(Path::new("/old/atl"), &backups(&dir)).unwrap();
    assert_eq!(profile.state(atl()), Ok(Hooked::Stale));
    profile.connect(atl(), &backups(&dir)).unwrap();
    assert_eq!(profile.state(atl()), Ok(Hooked::Yes));
    profile.disconnect(&backups(&dir)).unwrap();
    assert_eq!(fs::read_to_string(profile.file()).unwrap(), original, "back to before the first connect");
}

#[test]
fn pi_gets_a_file_of_ours_and_loses_only_that() {
    let dir = TempDir::new();
    let pi = Profile { harness: Harness::Pi, folder: dir.0.join(".pi/agent") };
    fs::create_dir_all(&pi.folder).unwrap();
    pi.connect(atl(), &backups(&dir)).unwrap();
    assert_eq!(pi.file(), dir.0.join(".pi/agent/extensions/atelier.ts"));
    assert_eq!(pi.state(atl()), Ok(Hooked::Yes));
    assert_eq!(pi.state(Path::new("/elsewhere/atl")), Ok(Hooked::Stale));
    pi.disconnect(&backups(&dir)).unwrap();
    assert!(!dir.0.join(".pi/agent/extensions").exists(), "the folder it made, gone with it");

    // A folder of yours keeps what else is in it.
    fs::create_dir_all(dir.0.join(".pi/agent/extensions")).unwrap();
    fs::write(dir.0.join(".pi/agent/extensions/mine.ts"), "export default () => {};\n").unwrap();
    pi.connect(atl(), &backups(&dir)).unwrap();
    pi.disconnect(&backups(&dir)).unwrap();
    assert!(dir.0.join(".pi/agent/extensions/mine.ts").exists());
    assert!(!pi.file().exists());
}

#[test]
fn every_profile_folder_in_the_home_folder_is_found() {
    let dir = TempDir::new();
    for folder in [".claude", ".claude-personal", ".pi/agent", ".pi/agent-personal", ".codex"] {
        fs::create_dir_all(dir.0.join(folder)).unwrap();
    }
    fs::write(dir.0.join(".claude.json"), "{}").unwrap();
    let found: Vec<(Harness, String)> = connect::profiles(&dir.0)
        .into_iter()
        .map(|profile| (profile.harness, profile.folder.strip_prefix(&dir.0).unwrap().display().to_string()))
        .collect();
    assert_eq!(
        found,
        [
            (Harness::Claude, ".claude".to_string()),
            (Harness::Claude, ".claude-personal".to_string()),
            (Harness::Pi, ".pi/agent".to_string()),
            (Harness::Pi, ".pi/agent-personal".to_string()),
            (Harness::Codex, ".codex".to_string()),
        ],
        "folders only, defaults first"
    );
}
