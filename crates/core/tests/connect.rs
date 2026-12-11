//! Connecting agents on real files (docs/plans/connecting-agents.md): every write backed up first,
//! connecting twice the same as once, and disconnecting restores the file byte for byte when
//! nothing else changed it; otherwise only oyez's hooks come out.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use oyez_core::connect::{self, Harness, Hooked, Profile};
use oyez_core::json::Json;

const OYEZ: &str = "/Applications/oyez.app/Contents/MacOS/oyez";

fn oyez() -> &'static Path {
    Path::new(OYEZ)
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
    assert!(!connect::any_connected(&dir.0, oyez()), "no agent at all");
    let profile = claude(&dir, Some("{}"));
    assert!(!connect::any_connected(&dir.0, oyez()), "an agent, not connected");
    profile.connect(oyez(), &backups(&dir)).unwrap();
    assert!(connect::any_connected(&dir.0, oyez()));
}

#[test]
fn connecting_and_disconnecting_gives_back_the_very_bytes() {
    for name in ["claude-like-yours.json", "claude-with-hooks.json", "claude-odd.json"] {
        let dir = TempDir::new();
        let original = fixture(name);
        let profile = claude(&dir, Some(&original));
        assert_eq!(profile.state(oyez()), Ok(Hooked::No), "{name}");
        profile.connect(oyez(), &backups(&dir)).unwrap();
        assert_eq!(profile.state(oyez()), Ok(Hooked::Yes), "{name}");
        let connected = fs::read(profile.file()).unwrap();
        profile.connect(oyez(), &backups(&dir)).unwrap();
        assert_eq!(fs::read(profile.file()).unwrap(), connected, "{name}: twice is once");
        profile.disconnect(&backups(&dir)).unwrap();
        assert_eq!(fs::read_to_string(profile.file()).unwrap(), original, "{name}: byte for byte");
        assert_eq!(profile.state(oyez()), Ok(Hooked::No));
        assert_eq!(fs::read_dir(backups(&dir)).map(|files| files.count()).unwrap_or(0), 0, "{name}: no backup left");
    }
}

#[test]
fn a_config_only_you_can_read_stays_so_and_so_does_its_backup() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    let profile = claude(&dir, Some(&fixture("claude-like-yours.json")));
    fs::set_permissions(profile.file(), fs::Permissions::from_mode(0o600)).unwrap();
    profile.connect(oyez(), &backups(&dir)).unwrap();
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
    profile.connect(oyez(), &backups(&dir)).unwrap();
    assert!(profile.file().exists());
    profile.disconnect(&backups(&dir)).unwrap();
    assert!(!profile.file().exists());
    let codex = Profile { harness: Harness::Codex, folder: dir.0.join(".codex") };
    fs::create_dir_all(&codex.folder).unwrap();
    codex.connect(oyez(), &backups(&dir)).unwrap();
    assert_eq!(codex.file(), dir.0.join(".codex/hooks.json"));
    assert_eq!(codex.state(oyez()), Ok(Hooked::Yes));
    codex.disconnect(&backups(&dir)).unwrap();
    assert!(!codex.file().exists());
}

#[test]
fn a_change_made_since_is_kept_and_only_ours_come_out() {
    let dir = TempDir::new();
    let profile = claude(&dir, Some(&fixture("claude-like-yours.json")));
    profile.connect(oyez(), &backups(&dir)).unwrap();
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
    let why = profile.connect(oyez(), &backups(&dir)).unwrap_err();
    assert!(why.contains("not valid JSON"), "{why}");
    assert_eq!(fs::read_to_string(profile.file()).unwrap(), original, "untouched");
    assert!(!backups(&dir).exists() || fs::read_dir(backups(&dir)).unwrap().count() == 0, "nothing kept");
}

#[test]
fn a_connect_cut_off_before_its_backup_was_written_does_not_block_the_next() {
    let dir = TempDir::new();
    let original = fixture("claude-like-yours.json");
    let profile = claude(&dir, Some(&original));
    // The private file made, then oyez gone before a byte of it: the config was never touched.
    let record = record_of(&profile, &dir);
    fs::create_dir_all(backups(&dir)).unwrap();
    fs::write(&record, "").unwrap();
    profile.connect(oyez(), &backups(&dir)).unwrap();
    profile.disconnect(&backups(&dir)).unwrap();
    assert_eq!(fs::read_to_string(profile.file()).unwrap(), original, "back byte for byte");
}

/// Where a connect keeps `profile`'s backup, found by connecting elsewhere and looking.
fn record_of(profile: &Profile, dir: &TempDir) -> PathBuf {
    let scratch = dir.0.join("scratch-backups");
    profile.connect(oyez(), &scratch).unwrap();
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
    profile.connect(oyez(), &backups(&dir)).unwrap();
    assert!(fs::symlink_metadata(profile.file()).unwrap().file_type().is_symlink(), "still a link");
    assert_eq!(profile.state(oyez()), Ok(Hooked::Yes), "the file it points to has the hooks");
    profile.disconnect(&backups(&dir)).unwrap();
    assert!(fs::symlink_metadata(profile.file()).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_to_string(&kept).unwrap(), original);
}

#[test]
fn a_moved_oyez_is_reconnected_and_the_first_backup_kept() {
    let dir = TempDir::new();
    let original = fixture("claude-with-hooks.json");
    let profile = claude(&dir, Some(&original));
    profile.connect(Path::new("/old/oyez"), &backups(&dir)).unwrap();
    assert_eq!(profile.state(oyez()), Ok(Hooked::Stale));
    profile.connect(oyez(), &backups(&dir)).unwrap();
    assert_eq!(profile.state(oyez()), Ok(Hooked::Yes));
    profile.disconnect(&backups(&dir)).unwrap();
    assert_eq!(fs::read_to_string(profile.file()).unwrap(), original, "back to before the first connect");
}

#[test]
fn a_change_made_between_a_connect_and_a_reconnect_survives_the_disconnect() {
    let dir = TempDir::new();
    let profile = claude(&dir, Some(&fixture("claude-like-yours.json")));
    profile.connect(Path::new("/old/oyez"), &backups(&dir)).unwrap();
    // Claude Code switches its model, then the app moves and connects again.
    let switched = fs::read_to_string(profile.file()).unwrap().replace("\"model\": \"opus\"", "\"model\": \"sonnet\"");
    fs::write(profile.file(), &switched).unwrap();
    profile.connect(oyez(), &backups(&dir)).unwrap();
    profile.disconnect(&backups(&dir)).unwrap();
    let after = fs::read_to_string(profile.file()).unwrap();
    assert!(after.contains("sonnet"), "the switch is kept, never undone with ours: {after}");
    assert_eq!(profile.state(oyez()), Ok(Hooked::No));
}

#[test]
fn pi_gets_a_file_of_ours_and_loses_only_that() {
    let dir = TempDir::new();
    let pi = Profile { harness: Harness::Pi, folder: dir.0.join(".pi/agent") };
    fs::create_dir_all(&pi.folder).unwrap();
    pi.connect(oyez(), &backups(&dir)).unwrap();
    assert_eq!(pi.file(), dir.0.join(".pi/agent/extensions/oyez.ts"));
    assert_eq!(pi.state(oyez()), Ok(Hooked::Yes));
    assert_eq!(pi.state(Path::new("/elsewhere/oyez")), Ok(Hooked::Stale));
    pi.disconnect(&backups(&dir)).unwrap();
    assert!(!dir.0.join(".pi/agent/extensions").exists(), "the folder it made, gone with it");

    // A folder of yours keeps what else is in it.
    fs::create_dir_all(dir.0.join(".pi/agent/extensions")).unwrap();
    fs::write(dir.0.join(".pi/agent/extensions/mine.ts"), "export default () => {};\n").unwrap();
    pi.connect(oyez(), &backups(&dir)).unwrap();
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

/// What `server` holds for `oyez` in a JSON config.
fn server_in(path: &Path) -> Option<Json> {
    Json::parse(&fs::read_to_string(path).ok()?).ok()?.get("mcpServers")?.get("oyez").cloned()
}

#[test]
fn pi_gets_oyez_s_tools_in_its_mcp_json_and_gives_them_back() {
    let dir = TempDir::new();
    let pi = Profile { harness: Harness::Pi, folder: dir.0.join(".pi/agent") };
    fs::create_dir_all(&pi.folder).unwrap();
    let yours = "{\n  \"mcpServers\": {\n    \"radius\": { \"command\": \"radius-mcp\" }\n  }\n}\n";
    fs::write(pi.folder.join("mcp.json"), yours).unwrap();
    pi.connect(oyez(), &backups(&dir)).unwrap();
    let entry = server_in(&pi.folder.join("mcp.json")).unwrap();
    assert_eq!(entry.get("command").and_then(Json::as_str), Some(OYEZ));
    // Declared to its model like a built-in tool, not only reachable from codemode scripts.
    assert_eq!(entry.get("exposure").and_then(Json::as_str), Some("direct"));
    assert_eq!(pi.state(oyez()), Ok(Hooked::Yes));
    assert!(pi.files().contains(&pi.folder.join("mcp.json")));
    pi.disconnect(&backups(&dir)).unwrap();
    assert_eq!(fs::read_to_string(pi.folder.join("mcp.json")).unwrap(), yours, "byte for byte");
    assert!(!pi.file().exists());
    // None of yours: made, and gone again.
    fs::remove_file(pi.folder.join("mcp.json")).unwrap();
    pi.connect(oyez(), &backups(&dir)).unwrap();
    pi.disconnect(&backups(&dir)).unwrap();
    assert!(!pi.folder.join("mcp.json").exists());
    assert_eq!(fs::read_dir(backups(&dir)).map(|files| files.count()).unwrap_or(0), 0, "no backup left");
}

#[test]
fn codex_gets_oyez_s_tools_in_its_config_toml_and_gives_them_back() {
    let dir = TempDir::new();
    let codex = Profile { harness: Harness::Codex, folder: dir.0.join(".codex") };
    fs::create_dir_all(&codex.folder).unwrap();
    let yours = "model = \"gpt-5.5\"\n# mine\n";
    fs::write(codex.folder.join("config.toml"), yours).unwrap();
    assert_eq!(codex.state(oyez()), Ok(Hooked::No));
    codex.connect(oyez(), &backups(&dir)).unwrap();
    assert_eq!(codex.state(oyez()), Ok(Hooked::Yes));
    let toml = fs::read_to_string(codex.folder.join("config.toml")).unwrap();
    assert!(toml.starts_with(yours) && toml.contains("[mcp_servers.oyez]"), "{toml}");
    codex.disconnect(&backups(&dir)).unwrap();
    assert_eq!(fs::read_to_string(codex.folder.join("config.toml")).unwrap(), yours, "byte for byte");
    assert!(!codex.file().exists(), "its hooks.json, which it did not have, gone");
}

#[test]
fn an_oyez_server_not_ours_is_left_alone_and_nothing_is_written() {
    let dir = TempDir::new();
    let codex = Profile { harness: Harness::Codex, folder: dir.0.join(".codex") };
    fs::create_dir_all(&codex.folder).unwrap();
    let theirs = "[mcp_servers.oyez]\ncommand = \"npx\"\n";
    fs::write(codex.folder.join("config.toml"), theirs).unwrap();
    let why = codex.connect(oyez(), &backups(&dir)).unwrap_err();
    assert!(why.contains("config.toml") && why.contains("not oyez's"), "{why}");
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
  add-json) printf '{{"mcpServers": {{"oyez": %s}}}}' "$6" > "$CLAUDE_CONFIG_DIR/.claude.json" ;;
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
fn claude_gets_oyez_s_tools_through_its_own_command_in_its_own_profile() {
    let dir = TempDir::new();
    let (program, log) = fake_claude(&dir);
    let personal = Profile { harness: Harness::Claude, folder: dir.0.join(".claude-personal") };
    fs::create_dir_all(&personal.folder).unwrap();
    fs::write(personal.folder.join(".claude.json"), "{\"numStartups\": 4}").unwrap();
    assert_eq!(personal.linked(oyez()), Ok(Hooked::No));
    personal.link(oyez(), &backups(&dir), Some(&program)).unwrap();
    assert_eq!(personal.linked(oyez()), Ok(Hooked::Yes), "hooks, trust and tools");
    let said = fs::read_to_string(&log).unwrap();
    let folder = personal.folder.display();
    assert_eq!(
        said.lines().collect::<Vec<_>>(),
        [format!("{folder} mcp add-json --scope user oyez {}", connect::server::entry(oyez()))]
    );
    personal.link(oyez(), &backups(&dir), Some(&program)).unwrap();
    assert_eq!(fs::read_to_string(&log).unwrap(), said, "twice is once: not asked again");
    personal.unlink(&backups(&dir), Some(&program)).unwrap();
    assert_eq!(
        fs::read_to_string(&log).unwrap().lines().last(),
        Some(&*format!("{folder} mcp remove --scope user oyez"))
    );
    assert_eq!(personal.linked(oyez()), Ok(Hooked::No));
    assert!(!personal.file().exists(), "its settings.json, which it did not have, gone");
    // The default profile: Claude's own `~/.claude.json`, so no CLAUDE_CONFIG_DIR at all.
    let default = Profile { harness: Harness::Claude, folder: dir.0.join(".claude") };
    fs::create_dir_all(&default.folder).unwrap();
    default.link(oyez(), &backups(&dir), Some(&program)).unwrap();
    assert!(fs::read_to_string(&log).unwrap().lines().last().unwrap().starts_with("default mcp add-json"));
}

#[test]
fn claude_not_found_still_gets_its_hooks_and_says_its_tools_are_missing() {
    let dir = TempDir::new();
    let personal = Profile { harness: Harness::Claude, folder: dir.0.join(".claude-personal") };
    fs::create_dir_all(&personal.folder).unwrap();
    let why = personal.link(oyez(), &backups(&dir), None).unwrap_err();
    assert!(why.contains("Claude Code"), "{why}");
    assert_eq!(personal.state(oyez()), Ok(Hooked::Yes), "its hooks are in");
    assert_eq!(personal.linked(oyez()), Ok(Hooked::Stale), "out of date until its tools are");
    // A server named oyez that is not ours: nothing written at all.
    let other = Profile { harness: Harness::Claude, folder: dir.0.join(".claude-work") };
    fs::create_dir_all(&other.folder).unwrap();
    fs::write(other.folder.join(".claude.json"), r#"{"mcpServers": {"oyez": {"command": "npx"}}}"#).unwrap();
    let why = other.link(oyez(), &backups(&dir), None).unwrap_err();
    assert!(why.contains("not oyez's"), "{why}");
    assert!(!other.file().exists());
}

/// Where Atelier's `atl` was: what its hooks, extension and servers ran.
const ATELIER_ATL: &str = "/Applications/Atelier.app/Contents/MacOS/atl";

/// What Atelier wrote where oyez writes `text`: the same, for its `atl`, its server's name, its
/// variables and its mark.
fn as_atelier_wrote_it(text: &str) -> String {
    text.replace(OYEZ, ATELIER_ATL)
        .replace("mcp__oyez", "mcp__atelier")
        .replace("\"oyez\"", "\"atelier\"")
        .replace("\\\"oyez\\\"", "\\\"atelier\\\"")
        .replace("mcp_servers.oyez", "mcp_servers.atelier")
        .replace("OYEZ_", "ATELIER_")
        .replace("# oyez's MCP server", "# Atelier's MCP server")
        .replace("extensions/oyez.ts", "extensions/atelier.ts")
}

/// Every file under `folder`, rewritten as Atelier wrote it.
fn turn_into_atelier_s(folder: &Path) {
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            turn_into_atelier_s(&path);
        } else if let Ok(text) = fs::read_to_string(&path) {
            fs::write(&path, as_atelier_wrote_it(&text)).unwrap();
        }
    }
}

/// Every file under `folder` whose text still names Atelier or its `atl`.
fn naming_atelier(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(naming_atelier(&path));
        } else if fs::read_to_string(&path).is_ok_and(|text| text.to_lowercase().contains("atelier"))
            || path.to_string_lossy().contains("atelier")
        {
            found.push(path);
        }
    }
    found
}

#[test]
fn what_atelier_connected_moves_to_oyez_whole_and_still_undoes_to_before_atelier() {
    let dir = TempDir::new();
    let (program, log) = fake_claude(&dir);
    // Your own files, as they were before Atelier connected each agent.
    let claude_yours = fixture("claude-like-yours.json");
    let claude = claude(&dir, None);
    let claude = Profile { folder: claude.folder.with_file_name(".claude-personal"), ..claude };
    fs::create_dir_all(&claude.folder).unwrap();
    fs::write(claude.file(), &claude_yours).unwrap();
    fs::write(claude.folder.join(".claude.json"), "{\"numStartups\": 4}").unwrap();
    let pi = Profile { harness: Harness::Pi, folder: dir.0.join(".pi/agent") };
    fs::create_dir_all(&pi.folder).unwrap();
    let pi_yours = "{\n  \"mcpServers\": {\n    \"radius\": {\n      \"command\": \"radius-mcp\"\n    },\n    \"last\": {\n      \"url\": \"https://last\"\n    }\n  }\n}\n";
    fs::write(pi.folder.join("mcp.json"), pi_yours).unwrap();
    let codex = Profile { harness: Harness::Codex, folder: dir.0.join(".codex") };
    fs::create_dir_all(&codex.folder).unwrap();
    let codex_yours = "model = \"gpt-5.5\"\n";
    fs::write(codex.folder.join("config.toml"), codex_yours).unwrap();
    // Atelier connects them all, its backups kept, then its pi extension and server where it
    // put them: as on David's Mac before the rename.
    for profile in [&claude, &pi, &codex] {
        profile.link(oyez(), &backups(&dir), Some(&program)).unwrap();
    }
    fs::remove_file(pi.folder.join("extensions/oyez.ts")).unwrap();
    fs::write(pi.folder.join("extensions/atelier.ts"), fixture("atelier-pi.ts")).unwrap();
    fs::write(
        claude.folder.join(".claude.json"),
        format!("{{\"mcpServers\": {{\"atelier\": {{\"command\": \"{ATELIER_ATL}\", \"args\": [\"mcp\"]}}}}}}"),
    )
    .unwrap();
    for folder in [&claude.folder, &pi.folder, &codex.folder, &backups(&dir)] {
        turn_into_atelier_s(folder);
    }
    // A server of yours added after Atelier's, as on David's Mac.
    let later = |text: &str| {
        let mut json = Json::parse(text).unwrap();
        if let Json::Object(fields) = &mut json
            && let Some((_, Json::Object(servers))) = fields.iter_mut().find(|(key, _)| key == "mcpServers")
        {
            servers.push(("later".into(), Json::object([("url", Json::str("https://later"))])));
        }
        format!("{}\n", json.pretty())
    };
    let pi_json = pi.folder.join("mcp.json");
    fs::write(&pi_json, later(&fs::read_to_string(&pi_json).unwrap())).unwrap();
    fs::write(&log, "").unwrap();
    for profile in [&claude, &pi, &codex] {
        assert!(profile.atelier_left(), "{:?} is Atelier's", profile.harness);
        assert_eq!(profile.linked(oyez()), Ok(Hooked::Stale), "{:?}: ours, from before", profile.harness);
    }

    assert_eq!(connect::migrate(&dir.0, oyez(), &backups(&dir), Some(&program)), Ok(3), "each moved over");

    for profile in [&claude, &pi, &codex] {
        assert_eq!(profile.linked(oyez()), Ok(Hooked::Yes), "{:?}: connected to oyez", profile.harness);
        assert!(!profile.atelier_left());
        assert_eq!(
            naming_atelier(&profile.folder),
            Vec::<PathBuf>::new(),
            "{:?}: nothing of Atelier's",
            profile.harness
        );
    }
    let pi_json = Json::parse(&fs::read_to_string(pi.folder.join("mcp.json")).unwrap()).unwrap();
    let names: Vec<&str> = match pi_json.get("mcpServers") {
        Some(Json::Object(servers)) => servers.iter().map(|(name, _)| name.as_str()).collect(),
        _ => Vec::new(),
    };
    assert_eq!(names, ["radius", "last", "oyez", "later"], "renamed where it was, yours around it as they were");
    let folder = claude.folder.display();
    assert_eq!(
        fs::read_to_string(&log).unwrap().lines().collect::<Vec<_>>(),
        [
            format!("{folder} mcp remove --scope user atelier"),
            format!("{folder} mcp add-json --scope user oyez {}", connect::server::entry(oyez())),
        ],
        "Claude's own file changed by Claude alone"
    );
    assert_eq!(connect::migrate(&dir.0, oyez(), &backups(&dir), Some(&program)), Ok(0), "once is enough");

    // Disconnecting still gives back the files as they were before Atelier, byte for byte.
    for profile in [&claude, &pi, &codex] {
        profile.unlink(&backups(&dir), Some(&program)).unwrap();
    }
    assert_eq!(fs::read_to_string(claude.file()).unwrap(), claude_yours);
    let pi_after = Json::parse(&fs::read_to_string(pi.folder.join("mcp.json")).unwrap()).unwrap();
    assert_eq!(pi_after, Json::parse(&later(pi_yours)).unwrap(), "only ours out, yours since kept");
    assert_eq!(fs::read_to_string(codex.folder.join("config.toml")).unwrap(), codex_yours);
    assert!(!pi.folder.join("extensions").exists() && !codex.file().exists(), "what Atelier made, gone");
}

#[test]
fn a_profile_without_atelier_s_is_left_alone_by_the_move() {
    let dir = TempDir::new();
    let yours = fixture("claude-with-hooks.json");
    let profile = claude(&dir, Some(&yours));
    assert!(!profile.atelier_left());
    assert_eq!(connect::migrate(&dir.0, oyez(), &backups(&dir), None), Ok(0));
    assert_eq!(fs::read_to_string(profile.file()).unwrap(), yours, "never connected: untouched");
    // A pi extension named atelier that Atelier did not write stays.
    let pi = Profile { harness: Harness::Pi, folder: dir.0.join(".pi/agent") };
    fs::create_dir_all(pi.folder.join("extensions")).unwrap();
    fs::write(pi.folder.join("extensions/atelier.ts"), "// mine\n").unwrap();
    assert!(!pi.atelier_left());
    assert_eq!(connect::migrate(&dir.0, oyez(), &backups(&dir), None), Ok(0));
    assert_eq!(fs::read_to_string(pi.folder.join("extensions/atelier.ts")).unwrap(), "// mine\n");
}
