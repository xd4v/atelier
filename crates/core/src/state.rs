//! The vault's folder of derived, per-machine state (decisions.md §3): saved spaces, window
//! locations, the files you viewed in a task's diff. Never synced, and ignoring itself in git
//! whatever the vault's own `.gitignore` says. Its files are versioned JSON and share one error.

use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use crate::json::JsonError;

pub const STATE_DIR: &str = ".atelier";

/// `<vault>/.atelier/<relative>`, its folders created, and `.atelier/.gitignore` written once
/// (never rewritten, so a hand edit stays).
pub fn prepare(vault: &Path, relative: &Path) -> io::Result<PathBuf> {
    let path = vault.join(STATE_DIR).join(relative);
    fs::create_dir_all(path.parent().expect("a state file is in a folder"))?;
    match crate::fs::write_new(&vault.join(STATE_DIR).join(".gitignore"), b"*\n") {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(path),
    }
}

/// A state file that could not be read or written.
#[derive(Debug)]
pub enum StateFileError {
    Io(io::Error),
    Json(JsonError),
    /// Written by a newer Atelier: left as it is.
    Newer(i64),
    Invalid(String),
}

impl fmt::Display for StateFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StateFileError::Io(e) => write!(f, "{e}"),
            StateFileError::Json(e) => write!(f, "{e}"),
            StateFileError::Newer(version) => write!(f, "written by a newer Atelier (file version {version})"),
            StateFileError::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for StateFileError {}
