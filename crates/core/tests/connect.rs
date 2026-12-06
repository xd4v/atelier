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
fn an_agent_is_connected_once_any_profile_has_its_hooks() {
    let dir = TempDir::new();
    assert!(!connect::any_connected(&dir.0, atl()), "no agent at all");
    let profile = claude(&dir, Some("{}"));
    assert!(!connect::any_connected(&dir.0, atl()), "an agent, not connected");
    profile.connect(atl(), &backups(&dir)).unwrap();
    assert!(connect::any_connected(&dir.0, atl()));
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

/// What `server` holds for `atelier` in a JSON config.
fn server_in(path: &Path) -> Option<Json> {
    Json::parse(&fs::read_to_string(path).ok()?).ok()?.get("mcpServers")?.get("atelier").cloned()
}

#[test]
fn pi_gets_atelier_s_tools_in_its_mcp_json_and_gives_them_back() {
    let dir = TempDir::new();
    let pi = Profile { harness: Harness::Pi, folder: dir.0.join(".pi/agent") };
    fs::create_dir_all(&pi.folder).unwrap();
    let yours = "{\n  \"mcpServers\": {\n    \"radius\": { \"command\": \"radius-mcp\" }\n  }\n}\n";
    fs::write(pi.folder.join("mcp.json"), yours).unwrap();
    pi.connect(atl(), &backups(&dir)).unwrap();
    let entry = server_in(&pi.folder.join("mcp.json")).unwrap();
    assert_eq!(entry.get("command").and_then(Json::as_str), Some(ATL));
    // Declared to its model like a built-in tool, not only reachable from codemode scripts.
    assert_eq!(entry.get("exposure").and_then(Json::as_str), Some("direct"));
    assert_eq!(pi.state(atl()), Ok(Hooked::Yes));
    assert!(pi.files().contains(&pi.folder.join("mcp.json")));
    pi.disconnect(&backups(&dir)).unwrap();
    assert_eq!(fs::read_to_string(pi.folder.join("mcp.json")).unwrap(), yours, "byte for byte");
    assert!(!pi.file().exists());
    // None of yours: made, and gone again.
    fs::remove_file(pi.folder.join("mcp.json")).unwrap();
    pi.connect(atl(), &backups(&dir)).unwrap();
    pi.disconnect(&backups(&dir)).unwrap();
    assert!(!pi.folder.join("mcp.json").exists());
    assert_eq!(fs::read_dir(backups(&dir)).map(|files| files.count()).unwrap_or(0), 0, "no backup left");
}

#[test]
fn codex_gets_atelier_s_tools_in_its_config_toml_and_gives_them_back() {
    let dir = TempDir::new();
    let codex = Profile { harness: Harness::Codex, folder: dir.0.join(".codex") };
    fs::create_dir_all(&codex.folder).unwrap();
    let yours = "model = \"gpt-5.5\"\n# mine\n";
    fs::write(codex.folder.join("config.toml"), yours).unwrap();
    assert_eq!(codex.state(atl()), Ok(Hooked::No));
    codex.connect(atl(), &backups(&dir)).unwrap();
    assert_eq!(codex.state(atl()), Ok(Hooked::Yes));
    let toml = fs::read_to_string(codex.folder.join("config.toml")).unwrap();
    assert!(toml.starts_with(yours) && toml.contains("[mcp_servers.atelier]"), "{toml}");
    codex.disconnect(&backups(&dir)).unwrap();
    assert_eq!(fs::read_to_string(codex.folder.join("config.toml")).unwrap(), yours, "byte for byte");
    assert!(!codex.file().exists(), "its hooks.json, which it did not have, gone");
}

#[test]
fn an_atelier_server_not_ours_is_left_alone_and_nothing_is_written() {
    let dir = TempDir::new();
    let codex = Profile { harness: Harness::Codex, folder: dir.0.join(".codex") };
    fs::create_dir_all(&codex.folder).unwrap();
    let theirs = "[mcp_servers.atelier]\ncommand = \"npx\"\n";
    fs::write(codex.folder.join("config.toml"), theirs).unwrap();
    let why = codex.connect(atl(), &backups(&dir)).unwrap_err();
    assert!(why.contains("config.toml") && why.contains("not Atelier's"), "{why}");
    assert!(!codex.file().exists(), "not even the hooks");
    assert_eq!(fs::read_to_string(codex.folder.join("config.toml")).unwrap(), theirs);
}

/// A stand-in for `claude`: says how it was called in `log`, and keeps a profile's MCP servers in
/// its `.claude.json` as `claude mcp` does. Without `CLAUDE_CONFIG_DIR` it writes nothing, so a
/// test never touches your own `~/.claude.json`.
fn fake_claude(dir: &TempDir) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let log = dir.0.join("claude.log");
    let program = dir.0.join("bin/claude");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    let script = format!(
        r#"#!/bin/sh
echo "${{CLAUDE_CONFIG_DIR:-default}} $*" >> '{log}'
[ -n "$CLAUDE_CONFIG_DIR" ] || exit 0
case "$2" in
  add-json) printf '{{"mcpServers": {{"atelier": %s}}}}' "$6" > "$CLAUDE_CONFIG_DIR/.claude.json" ;;
  remove) printf '{{"mcpServers": {{}}}}' > "$CLAUDE_CONFIG_DIR/.claude.json" ;;
esac
"#,
        log = log.display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    (program, log)
}

#[test]
fn claude_gets_atelier_s_tools_through_its_own_command_in_its_own_profile() {
    let dir = TempDir::new();
    let (program, log) = fake_claude(&dir);
    let personal = Profile { harness: Harness::Claude, folder: dir.0.join(".claude-personal") };
    fs::create_dir_all(&personal.folder).unwrap();
    fs::write(personal.folder.join(".claude.json"), "{\"numStartups\": 4}").unwrap();
    assert_eq!(personal.linked(atl()), Ok(Hooked::No));
    personal.link(atl(), &backups(&dir), Some(&program)).unwrap();
    assert_eq!(personal.linked(atl()), Ok(Hooked::Yes), "hooks, trust and tools");
    let said = fs::read_to_string(&log).unwrap();
    let folder = personal.folder.display();
    assert_eq!(
        said.lines().collect::<Vec<_>>(),
        [format!("{folder} mcp add-json --scope user atelier {}", connect::server::entry(atl()))]
    );
    personal.link(atl(), &backups(&dir), Some(&program)).unwrap();
    assert_eq!(fs::read_to_string(&log).unwrap(), said, "twice is once: not asked again");
    personal.unlink(&backups(&dir), Some(&program)).unwrap();
    assert_eq!(
        fs::read_to_string(&log).unwrap().lines().last(),
        Some(&*format!("{folder} mcp remove --scope user atelier"))
    );
    assert_eq!(personal.linked(atl()), Ok(Hooked::No));
    assert!(!personal.file().exists(), "its settings.json, which it did not have, gone");
    // The default profile: Claude's own `~/.claude.json`, so no CLAUDE_CONFIG_DIR at all.
    let default = Profile { harness: Harness::Claude, folder: dir.0.join(".claude") };
    fs::create_dir_all(&default.folder).unwrap();
    default.link(atl(), &backups(&dir), Some(&program)).unwrap();
    assert!(fs::read_to_string(&log).unwrap().lines().last().unwrap().starts_with("default mcp add-json"));
}

#[test]
fn claude_not_found_still_gets_its_hooks_and_says_its_tools_are_missing() {
    let dir = TempDir::new();
    let personal = Profile { harness: Harness::Claude, folder: dir.0.join(".claude-personal") };
    fs::create_dir_all(&personal.folder).unwrap();
    let why = personal.link(atl(), &backups(&dir), None).unwrap_err();
    assert!(why.contains("Claude Code"), "{why}");
    assert_eq!(personal.state(atl()), Ok(Hooked::Yes), "its hooks are in");
    assert_eq!(personal.linked(atl()), Ok(Hooked::Stale), "out of date until its tools are");
    // A server named atelier that is not ours: nothing written at all.
    let other = Profile { harness: Harness::Claude, folder: dir.0.join(".claude-work") };
    fs::create_dir_all(&other.folder).unwrap();
    fs::write(other.folder.join(".claude.json"), r#"{"mcpServers": {"atelier": {"command": "npx"}}}"#).unwrap();
    let why = other.link(atl(), &backups(&dir), None).unwrap_err();
    assert!(why.contains("not Atelier's"), "{why}");
    assert!(!other.file().exists());
}
