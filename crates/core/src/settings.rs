//! What this machine remembers for Atelier, outside the vault (`settings.json` in Atelier's
//! Application Support folder): where the vault is, chosen at first run.

use std::path::{Path, PathBuf};

use crate::json::Json;
use crate::state::StateFileError;

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 1;

/// Atelier's folder of per-machine files: its shell scripts, the clones it knows, its settings.
pub fn support_dir(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Atelier")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The vault, as chosen at first run.
    pub vault: Option<PathBuf>,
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
    Ok(Settings { vault: json.get("vault").and_then(Json::as_str).map(PathBuf::from) })
}

/// Saves this machine's settings, atomically.
pub fn save(path: &Path, settings: &Settings) -> Result<(), StateFileError> {
    let vault = settings.vault.as_ref().map(|vault| vault.to_string_lossy().into_owned());
    let json = Json::object([("schema", Json::Int(SCHEMA)), ("vault", Json::opt_str(vault.as_deref()))]);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(StateFileError::Io)?;
    }
    crate::fs::write_atomic(path, format!("{json}\n").as_bytes()).map_err(StateFileError::Io)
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
    fn the_vault_is_found_in_the_order_set_remembered_default() {
        let home = Some(Path::new("/Users/me"));
        let remembered = Some(Path::new("/Users/me/notes/atelier"));
        assert_eq!(locate_vault(Some("~/v"), remembered, home), Some(PathBuf::from("/Users/me/v")));
        assert_eq!(locate_vault(None, remembered, home), Some(PathBuf::from("/Users/me/notes/atelier")));
        assert_eq!(locate_vault(Some(""), remembered, home), Some(PathBuf::from("/Users/me/notes/atelier")));
        assert_eq!(locate_vault(None, None, home), Some(PathBuf::from("/Users/me/Atelier")));
    }

    #[test]
    fn settings_are_kept() {
        let dir = std::env::temp_dir().join(format!("atelier-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert_eq!(load(&path).unwrap(), Settings::default());
        let settings = Settings { vault: Some("/Users/me/Atelier".into()) };
        save(&path, &settings).unwrap();
        assert_eq!(load(&path).unwrap(), settings);
        let _ = std::fs::remove_dir_all(dir);
    }
}
