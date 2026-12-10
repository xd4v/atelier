//! What this machine remembers for Atelier, outside the vault (`settings.json` in Atelier's
//! Application Support folder): its vaults (decisions.md §4 Several vaults), in the switcher's
//! order, and the one a window shows.

use std::path::{Path, PathBuf};

use crate::json::Json;
use crate::state::StateFileError;

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 2;

/// Atelier's folder of per-machine files: its shell scripts, the clones it knows, its settings.
pub fn support_dir(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Atelier")
}

/// This Mac's settings file, in Atelier's folder.
pub fn file(home: &Path) -> PathBuf {
    support_dir(home).join("settings.json")
}

/// A vault this Mac knows: its name in the switcher, and its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownVault {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// This Mac's vaults, in the switcher's order.
    pub vaults: Vec<KnownVault>,
    /// The one a window shows.
    pub current: Option<PathBuf>,
    /// Settings › Boards.
    pub boards: Boards,
    /// Settings › Agents: what agents may do here.
    pub agents: Agents,
    /// Settings › Shortcuts: the keys you chose, each command (by its name) and its keys, in GPUI's
    /// notation (`cmd-shift-d`); a command not here keeps its default.
    pub keys: Vec<(String, String)>,
    /// Your GitHub username on this Mac (`"username": "xd4v"`): who you are, over what git and
    /// SSH say (`you`).
    pub username: Option<String>,
}

/// Settings › Agents: what agents may do on this Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Agents {
    /// Agents open panes beside theirs and run commands in them (MCP `open_pane`, `run`,
    /// `wait_for_exit`); off, they run commands in their own shell, as pi and Claude Code do alone
    /// (David, 9 December 2026).
    pub open_panes: bool,
}

/// What an agent is told when it asks for a pane with them off, and why.
pub const PANES_OFF: &str =
    "the person turned off agents opening panes in Atelier's Settings: run it in your own shell";

impl Default for Agents {
    fn default() -> Agents {
        Agents { open_panes: true }
    }
}

/// Settings › Boards (`atelier-settings-boards`): how a move and a task's agent go, on this Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boards {
    /// A move lists the hooks it will run and asks first, each until trusted; off, they just run.
    pub confirm_hooks: bool,
    /// A task arriving in a column with a layout is laid out so (revamp item 4).
    pub open_layout: bool,
    /// The diff opens on what changed since you looked; off, on the whole branch.
    pub since_you_looked: bool,
    /// The diff folds tests, and generated files and lockfiles, at first.
    pub fold_tests: bool,
    pub fold_generated: bool,
}

impl Default for Boards {
    fn default() -> Boards {
        Boards {
            confirm_hooks: true,
            open_layout: true,
            since_you_looked: true,
            fold_tests: true,
            fold_generated: true,
        }
    }
}

impl Settings {
    /// Settings knowing only `path`, the current one, named after its folder.
    pub fn with(path: &Path) -> Settings {
        let mut settings = Settings { current: Some(path.to_path_buf()), ..Settings::default() };
        settings.add(path, None);
        settings
    }

    /// The vault a window shows: the current one while it is known, else the first.
    pub fn current(&self) -> Option<&Path> {
        let known = |path: &Path| self.vaults.iter().any(|vault| vault.path == path);
        self.current
            .as_deref()
            .filter(|current| known(current))
            .or(self.vaults.first().map(|vault| vault.path.as_path()))
    }

    /// Knows `path` too, at the end, named after its folder unless `name` says; once.
    pub fn add(&mut self, path: &Path, name: Option<&str>) {
        if !self.vaults.iter().any(|vault| vault.path == path) {
            let name = name.map_or_else(|| name_of(path), String::from);
            self.vaults.push(KnownVault { name, path: path.to_path_buf() });
        }
    }
}

/// A vault's name until you rename it: its folder's.
pub fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |name| name.to_string_lossy().into_owned())
}

/// This machine's settings, at `path`; the defaults when there is no file yet.
pub fn load(path: &Path) -> Result<Settings, StateFileError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(StateFileError::Io(e)),
    };
    let json = Json::parse(&text).map_err(StateFileError::Json)?;
    let schema =
        json.get("schema").and_then(Json::as_i64).ok_or_else(|| StateFileError::Invalid("no schema version".into()))?;
    if schema > SCHEMA {
        return Err(StateFileError::Newer(schema));
    }
    Ok(read(&json, schema))
}

/// Settings as a file says them; schema 1 knew one vault.
fn read(json: &Json, schema: i64) -> Settings {
    let path = |value: &Json| value.as_str().map(PathBuf::from);
    if schema < 2 {
        return json.get("vault").and_then(path).map_or_else(Settings::default, |vault| Settings::with(&vault));
    }
    let vaults = json.get("vaults").and_then(Json::as_array).unwrap_or_default().iter().filter_map(|vault| {
        let path = vault.get("path").and_then(path)?;
        let name = vault.get("name").and_then(Json::as_str).map_or_else(|| name_of(&path), String::from);
        Some(KnownVault { name, path })
    });
    let boards = json.get("boards").map_or_else(Boards::default, Boards::read);
    // Missing, or not a yes or no: on.
    let open_panes = json.get("agents").and_then(|agents| agents.get("open_panes")).and_then(Json::as_bool);
    let agents = Agents { open_panes: open_panes.unwrap_or(Agents::default().open_panes) };
    // Key by key: one that is not a string is left, the others kept.
    let keys = match json.get("keys") {
        Some(Json::Object(fields)) => fields
            .iter()
            .filter_map(|(command, keys)| keys.as_str().map(|keys| (command.clone(), keys.to_string())))
            .collect(),
        _ => Vec::new(),
    };
    let username = json.get("username").and_then(Json::as_str).map(str::trim).filter(|name| !name.is_empty());
    let username = username.map(String::from);
    Settings { vaults: vaults.collect(), current: json.get("current").and_then(path), boards, agents, keys, username }
}

impl Boards {
    /// Key by key: one missing or not a yes or no keeps its default.
    fn read(json: &Json) -> Boards {
        let flag = |key: &str, default: bool| json.get(key).and_then(Json::as_bool).unwrap_or(default);
        let defaults = Boards::default();
        Boards {
            confirm_hooks: flag("confirm_hooks", defaults.confirm_hooks),
            open_layout: flag("open_layout", defaults.open_layout),
            since_you_looked: flag("since_you_looked", defaults.since_you_looked),
            fold_tests: flag("fold_tests", defaults.fold_tests),
            fold_generated: flag("fold_generated", defaults.fold_generated),
        }
    }

    /// Whether the diff folds a file folded for `reason` (`review::fold_reason`).
    pub fn folds(&self, reason: &str) -> bool {
        match reason {
            "tests" => self.fold_tests,
            _ => self.fold_generated,
        }
    }

    fn to_json(self) -> Json {
        Json::object([
            ("confirm_hooks", Json::Bool(self.confirm_hooks)),
            ("open_layout", Json::Bool(self.open_layout)),
            ("since_you_looked", Json::Bool(self.since_you_looked)),
            ("fold_tests", Json::Bool(self.fold_tests)),
            ("fold_generated", Json::Bool(self.fold_generated)),
        ])
    }
}

/// Saves this machine's settings, atomically.
pub fn save(path: &Path, settings: &Settings) -> Result<(), StateFileError> {
    let json = to_json(settings);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(StateFileError::Io)?;
    }
    crate::fs::write_atomic(path, format!("{json}\n").as_bytes()).map_err(StateFileError::Io)
}

/// Remembers `vault` in the settings at `path`: known after the others (named `name`, else after
/// its folder), and the current one. What the file knew stays, its name too; a file that cannot be
/// read is left alone, and said.
pub fn remember(path: &Path, vault: &Path, name: Option<&str>) -> Result<(), StateFileError> {
    change(path, |settings| {
        settings.add(vault, name);
        settings.current = Some(vault.to_path_buf());
    })
}

/// Reads the settings at `path`, changes them and writes them back, holding a lock beside the file
/// (`.settings.json.lock`) all the while: writers at once (a vault added as a switch flips) each
/// start from what the last one wrote. A file that cannot be read is left alone.
fn change(path: &Path, change: impl FnOnce(&mut Settings)) -> Result<(), StateFileError> {
    let folder = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder).map_err(StateFileError::Io)?;
    let name = path.file_name().map_or_else(|| "settings".into(), |name| name.to_string_lossy());
    let lock = folder.join(format!(".{name}.lock"));
    std::fs::OpenOptions::new().create(true).append(true).open(&lock).map_err(StateFileError::Io)?;
    let _held = crate::fs::lock(&lock).map_err(StateFileError::Io)?;
    let mut settings = load(path)?;
    change(&mut settings);
    save(path, &settings)
}

/// Forgets `vault` in the settings at `path` (its folder stays where it is): the current one
/// becomes the next in the switcher's order, else the one before. What else the file knew stays.
pub fn forget(path: &Path, vault: &Path) -> Result<(), StateFileError> {
    change(path, |settings| {
        let Some(at) = settings.vaults.iter().position(|known| known.path == vault) else { return };
        if settings.current() == Some(vault) {
            let next = settings
                .vaults
                .get(at + 1)
                .or_else(|| at.checked_sub(1).and_then(|before| settings.vaults.get(before)));
            settings.current = next.map(|next| next.path.clone());
        }
        settings.vaults.remove(at);
    })
}

/// Sets Settings › Boards in the settings at `path`; what else the file knew stays.
pub fn set_boards(path: &Path, boards: Boards) -> Result<(), StateFileError> {
    change(path, |settings| settings.boards = boards)
}

/// Sets Settings › Agents in the settings at `path`; what else the file knew stays.
pub fn set_agents(path: &Path, agents: Agents) -> Result<(), StateFileError> {
    change(path, |settings| settings.agents = agents)
}

/// Sets Settings › Shortcuts' keys in the settings at `path`; what else the file knew stays.
pub fn set_keys(path: &Path, keys: &[(String, String)]) -> Result<(), StateFileError> {
    change(path, |settings| settings.keys = keys.to_vec())
}

/// Renames `vault` in the settings at `path`: only its name changes.
pub fn rename(path: &Path, vault: &Path, name: &str) -> Result<(), StateFileError> {
    change(path, |settings| {
        if let Some(known) = settings.vaults.iter_mut().find(|known| known.path == vault) {
            known.name = name.to_string();
        }
    })
}

/// Where the vault at `from` of `len` goes, let go at `slot` (the gap before the vault there, `len`
/// the end): its new place, or `None` where it was, nothing moving.
pub fn moved_to(from: usize, slot: usize, len: usize) -> Option<usize> {
    let slot = slot.min(len);
    // Its own gap and the one after it are where it already is.
    let to = if slot > from { slot - 1 } else { slot };
    (from < len && to != from).then_some(to)
}

/// Puts the vaults in the settings at `path` in `order` (by folder): one it does not name (added
/// meanwhile) keeps its place after them. Only their order changes.
pub fn order(path: &Path, order: &[PathBuf]) -> Result<(), StateFileError> {
    // Stable: what the order does not name stays as it was among itself.
    change(path, |settings| settings.vaults.sort_by_key(|vault| place_in(order, &vault.path)))
}

/// Where the vault at `path` comes in `order`: its place there, after them all when it is not named.
pub fn place_in(order: &[PathBuf], path: &Path) -> usize {
    order.iter().position(|named| named == path).unwrap_or(usize::MAX)
}

/// Settings as their file holds them.
fn to_json(settings: &Settings) -> Json {
    let vaults = settings.vaults.iter().map(|vault| {
        Json::object([("name", Json::str(&vault.name)), ("path", Json::str(vault.path.to_string_lossy()))])
    });
    let current = settings.current.as_ref().map(|current| current.to_string_lossy().into_owned());
    let json = Json::object([
        ("schema", Json::Int(SCHEMA)),
        ("vaults", Json::Array(vaults.collect())),
        ("current", Json::opt_str(current.as_deref())),
        ("boards", settings.boards.to_json()),
        ("agents", Json::object([("open_panes", Json::Bool(settings.agents.open_panes))])),
        (
            "keys",
            Json::Object(settings.keys.iter().map(|(command, keys)| (command.clone(), Json::str(keys))).collect()),
        ),
    ]);
    match (json, &settings.username) {
        (Json::Object(mut fields), Some(username)) => {
            fields.push(("username".into(), Json::str(username)));
            Json::Object(fields)
        }
        (json, _) => json,
    }
}

/// Where the vault is: `ATELIER_VAULT` if set (a leading `~/` is the home folder), else the one
/// remembered at first run, else `~/Atelier`.
pub fn locate_vault(override_root: Option<&str>, remembered: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    match (override_root.filter(|root| !root.is_empty()), remembered) {
        (None, Some(remembered)) => Some(remembered.to_path_buf()),
        _ => crate::vault::default_root(override_root, home),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_mac_s_settings_are_in_atelier_s_folder() {
        let file = file(Path::new("/Users/me"));
        assert_eq!(file, PathBuf::from("/Users/me/Library/Application Support/Atelier/settings.json"));
    }

    #[test]
    fn the_vault_is_found_in_the_order_set_remembered_default() {
        let home = Some(Path::new("/Users/me"));
        let remembered = Some(Path::new("/Users/me/notes/atelier"));
        assert_eq!(locate_vault(Some("~/v"), remembered, home), Some(PathBuf::from("/Users/me/v")));
        assert_eq!(locate_vault(None, remembered, home), Some(PathBuf::from("/Users/me/notes/atelier")));
        assert_eq!(locate_vault(Some(""), remembered, home), Some(PathBuf::from("/Users/me/notes/atelier")));
        assert_eq!(locate_vault(None, None, home), Some(PathBuf::from("/Users/me/Atelier")));
    }

    #[test]
    fn settings_are_kept_several_vaults_and_the_current_one() {
        let dir = std::env::temp_dir().join(format!("atelier-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert_eq!(load(&path).unwrap(), Settings::default());
        let mut settings = Settings::with(Path::new("/Users/me/Atelier"));
        settings.add(Path::new("/Users/me/Work/whimsical-vault"), Some("whimsical"));
        settings.current = Some("/Users/me/Work/whimsical-vault".into());
        save(&path, &settings).unwrap();
        assert_eq!(load(&path).unwrap(), settings);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remembering_a_vault_keeps_the_others_and_never_writes_over_what_it_cannot_read() {
        let dir = std::env::temp_dir().join(format!("atelier-remember-{}", std::process::id()));
        let path = dir.join("settings.json");
        remember(&path, Path::new("/a/personal"), None).unwrap();
        remember(&path, Path::new("/b/whimsical-vault"), Some("whimsical")).unwrap();
        remember(&path, Path::new("/a/personal"), Some("renamed?")).unwrap();
        let settings = load(&path).unwrap();
        assert_eq!(
            settings.vaults.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
            ["personal", "whimsical"],
            "the name given; a vault known keeps its own"
        );
        assert_eq!(settings.current(), Some(Path::new("/a/personal")), "the last remembered is current");
        std::fs::write(&path, "not json").unwrap();
        assert!(remember(&path, Path::new("/c/oss"), None).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json", "left as it was");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_vault_forgotten_or_renamed_changes_that_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("atelier-forget-{}", std::process::id()));
        let path = dir.join("settings.json");
        for vault in ["/a/personal", "/b/whimsical", "/c/oss"] {
            remember(&path, Path::new(vault), None).unwrap();
        }
        remember(&path, Path::new("/b/whimsical"), None).unwrap();
        rename(&path, Path::new("/b/whimsical"), "team").unwrap();
        forget(&path, Path::new("/b/whimsical")).unwrap();
        let settings = load(&path).unwrap();
        assert_eq!(settings.vaults.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["personal", "oss"]);
        assert_eq!(settings.current(), Some(Path::new("/c/oss")), "the current one forgotten: the next");
        rename(&path, Path::new("/a/personal"), "home").unwrap();
        assert_eq!(load(&path).unwrap().vaults[0].name, "home");
        assert_eq!(load(&path).unwrap().current(), Some(Path::new("/c/oss")), "renaming keeps the current one");
        forget(&path, Path::new("/c/oss")).unwrap();
        assert_eq!(
            load(&path).unwrap().current(),
            Some(Path::new("/a/personal")),
            "the last one forgotten: the one before"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_vault_let_go_between_two_others_takes_that_place() {
        // Three vaults; a slot is the gap before the vault there, 3 the end.
        assert_eq!(moved_to(1, 0, 3), Some(0), "the second above the first");
        assert_eq!(moved_to(0, 2, 3), Some(1), "the first between the second and the third");
        assert_eq!(moved_to(0, 3, 3), Some(2), "the first to the end");
        assert_eq!(moved_to(2, 1, 3), Some(1));
        assert_eq!(moved_to(1, 9, 3), Some(2), "past the end: the end");
        for (from, slot) in [(1, 1), (1, 2), (2, 3), (0, 0)] {
            assert_eq!(moved_to(from, slot, 3), None, "{from} at {slot}: where it was, nothing moves");
        }
        assert_eq!(moved_to(3, 0, 3), None, "no such vault");
    }

    #[test]
    fn the_vaults_order_is_written_and_nothing_else_changes() {
        let dir = std::env::temp_dir().join(format!("atelier-order-{}", std::process::id()));
        let path = dir.join("settings.json");
        let (personal, whimsical) = (PathBuf::from("/a/personal"), PathBuf::from("/b/whimsical-vault"));
        remember(&path, &whimsical, Some("whimsical")).unwrap();
        remember(&path, &personal, None).unwrap();
        set_boards(&path, Boards { fold_tests: false, ..Boards::default() }).unwrap();
        set_agents(&path, Agents { open_panes: false }).unwrap();
        set_keys(&path, &[("Quit".into(), "cmd-q".into())]).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        let settings = load(&path).unwrap();
        order(&path, &[personal.clone(), whimsical.clone()]).unwrap();
        let after = load(&path).unwrap();
        assert_eq!(after.vaults.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["personal", "whimsical"]);
        assert_eq!(Settings { vaults: settings.vaults.iter().rev().cloned().collect(), ..settings }, after);
        order(&path, &[whimsical, personal]).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "put back, byte for byte");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_vault_the_order_does_not_name_keeps_its_place_after_it() {
        let dir = std::env::temp_dir().join(format!("atelier-order-unnamed-{}", std::process::id()));
        let path = dir.join("settings.json");
        for vault in ["/a/personal", "/b/whimsical", "/c/oss"] {
            remember(&path, Path::new(vault), None).unwrap();
        }
        // Added meanwhile, by another window: the order let go of never knew it.
        order(&path, &["/b/whimsical".into(), "/gone".into(), "/a/personal".into()]).unwrap();
        let names: Vec<_> = load(&path).unwrap().vaults.into_iter().map(|v| v.name).collect();
        assert_eq!(names, ["whimsical", "personal", "oss"]);
        std::fs::write(&path, "not json").unwrap();
        assert!(order(&path, &[]).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json", "left as it was");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn boards_are_kept_with_the_vaults_and_read_key_by_key() {
        let dir = std::env::temp_dir().join(format!("atelier-boards-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert!(Boards::default().confirm_hooks, "asks, until you say not to");
        remember(&path, Path::new("/a/personal"), None).unwrap();
        let off = Boards {
            confirm_hooks: false,
            open_layout: false,
            since_you_looked: false,
            fold_tests: false,
            fold_generated: false,
        };
        set_boards(&path, off).unwrap();
        remember(&path, Path::new("/b/oss"), None).unwrap();
        let settings = load(&path).unwrap();
        assert_eq!(settings.boards, off, "kept by a vault remembered after");
        let on = Boards { confirm_hooks: false, ..Boards::default() };
        set_boards(&path, on).unwrap();
        assert_eq!(load(&path).unwrap().boards, on, "each its own");
        assert_eq!(settings.vaults.len(), 2, "and the vaults by the boards set");
        for odd in
            [r#"{"schema":2}"#, r#"{"schema":2,"boards":"yes"}"#, r#"{"schema":2,"boards":{"confirm_hooks":"no"}}"#]
        {
            assert_eq!(read(&Json::parse(odd).unwrap(), 2).boards, Boards::default(), "{odd}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn agents_opening_panes_is_kept_and_on_unless_said_off() {
        let dir = std::env::temp_dir().join(format!("atelier-agents-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert!(Agents::default().open_panes, "on, as before");
        remember(&path, Path::new("/a/personal"), None).unwrap();
        set_agents(&path, Agents { open_panes: false }).unwrap();
        set_boards(&path, Boards { confirm_hooks: false, ..Boards::default() }).unwrap();
        let settings = load(&path).unwrap();
        assert!(!settings.agents.open_panes, "kept, by the boards set after");
        assert_eq!(settings.vaults.len(), 1);
        for odd in [r#"{"schema":2}"#, r#"{"schema":2,"agents":"no"}"#, r#"{"schema":2,"agents":{"open_panes":"no"}}"#]
        {
            assert_eq!(read(&Json::parse(odd).unwrap(), 2).agents, Agents::default(), "{odd}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn your_username_is_a_line_of_its_own_kept_through_the_app_s_writes() {
        let dir = std::env::temp_dir().join(format!("atelier-username-{}", std::process::id()));
        let path = dir.join("settings.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"schema":2,"username":"xd4v"}"#).unwrap();
        assert_eq!(load(&path).unwrap().username.as_deref(), Some("xd4v"));
        set_agents(&path, Agents { open_panes: false }).unwrap();
        assert_eq!(load(&path).unwrap().username.as_deref(), Some("xd4v"), "kept through a switch");
        for none in [r#"{"schema":2}"#, r#"{"schema":2,"username":"  "}"#, r#"{"schema":2,"username":3}"#] {
            assert_eq!(read(&Json::parse(none).unwrap(), 2).username, None, "{none}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn writers_at_once_each_keep_what_they_changed() {
        let dir = std::env::temp_dir().join(format!("atelier-settings-race-{}", std::process::id()));
        let path = dir.join("settings.json");
        let writers: Vec<_> = (0..20)
            .map(|n| {
                let path = path.clone();
                std::thread::spawn(move || match n {
                    0 => set_boards(&path, Boards { fold_tests: false, ..Boards::default() }).unwrap(),
                    n => remember(&path, Path::new(&format!("/v/{n}")), None).unwrap(),
                })
            })
            .collect();
        writers.into_iter().for_each(|writer| writer.join().unwrap());
        let settings = load(&path).unwrap();
        assert_eq!(settings.vaults.len(), 19, "every vault remembered");
        assert!(!settings.boards.fold_tests, "and the boards set");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_keys_you_chose_are_kept_and_read_one_by_one() {
        let dir = std::env::temp_dir().join(format!("atelier-keys-{}", std::process::id()));
        let path = dir.join("settings.json");
        let keys = vec![("SplitRight".to_string(), "cmd-shift-s".to_string()), ("Quit".into(), "cmd-q".into())];
        remember(&path, Path::new("/a/personal"), None).unwrap();
        set_keys(&path, &keys).unwrap();
        remember(&path, Path::new("/b/oss"), None).unwrap();
        assert_eq!(load(&path).unwrap().keys, keys, "kept, in order, by every write after");
        let odd = Json::parse(r#"{"schema":2,"keys":{"SplitRight":"cmd-d","Quit":4}}"#).unwrap();
        assert_eq!(
            read(&odd, 2).keys,
            [("SplitRight".to_string(), "cmd-d".to_string())],
            "one that is no keys is left"
        );
        assert!(read(&Json::parse(r#"{"schema":2,"keys":[1]}"#).unwrap(), 2).keys.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_fold_is_on_as_its_switch_says() {
        let only_generated = Boards { fold_tests: false, ..Boards::default() };
        assert!(!only_generated.folds("tests") && only_generated.folds("generated"));
        let only_tests = Boards { fold_generated: false, ..Boards::default() };
        assert!(only_tests.folds("tests") && !only_tests.folds("generated"));
    }

    #[test]
    fn a_file_from_one_vault_reads_as_one_named_after_its_folder() {
        let json = Json::parse(r#"{"schema":1,"vault":"/Users/me/vault"}"#).unwrap();
        let settings = read(&json, 1);
        assert_eq!(settings.vaults, [KnownVault { name: "vault".into(), path: "/Users/me/vault".into() }]);
        assert_eq!(settings.current(), Some(Path::new("/Users/me/vault")));
        assert_eq!(read(&Json::parse(r#"{"schema":1}"#).unwrap(), 1), Settings::default(), "none chosen yet");
    }

    #[test]
    fn the_current_vault_is_the_one_chosen_while_known_else_the_first() {
        let mut settings = Settings::with(Path::new("/a/personal"));
        settings.add(Path::new("/b/oss"), None);
        settings.add(Path::new("/a/personal"), Some("again"));
        assert_eq!(settings.vaults.len(), 2, "known once");
        assert_eq!(settings.vaults[1].name, "oss", "named after its folder");
        assert_eq!(settings.current(), Some(Path::new("/a/personal")));
        settings.current = Some("/gone".into());
        assert_eq!(settings.current(), Some(Path::new("/a/personal")), "not known: the first");
        assert_eq!(Settings::default().current(), None);
        assert_eq!(name_of(Path::new("/Users/me/Atelier")), "Atelier");
    }
}
