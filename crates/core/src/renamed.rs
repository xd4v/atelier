//! Atelier's names, which oyez's replaced (decisions.md §2, `docs/plans/rename-to-oyez.md`): kept
//! only to bring what Atelier wrote on this Mac over to where oyez looks for it.

use std::fs;
use std::io;
use std::path::Path;

/// Atelier's folder in Application Support.
pub const SUPPORT: &str = "Atelier";
/// What Atelier kept there that oyez makes again at each launch: its socket and shell scripts.
const SUPPORT_DROPPED: [&str; 2] = ["atelier.sock", "shell"];
/// A vault's folder of Atelier's per-machine state.
pub const STATE: &str = ".atelier";
/// Atelier's command, which its agents' hooks and MCP servers ran.
pub const PROGRAM: &str = "atl";
/// The name Atelier's MCP server went by in every agent.
pub const SERVER: &str = "atelier";
/// The file Atelier wrote in a pi profile's `extensions/`, and how it begins.
pub const PI_EXTENSION: &str = "atelier.ts";
pub const PI_EXTENSION_START: &str = "// Atelier: ";
/// The first line of Atelier's table in Codex's `config.toml`.
pub const CODEX_MARK: &str =
    "# Atelier's MCP server, for this agent's tools (Settings \u{203a} Agents): disconnecting takes it out.";

/// `old`'s entries into `new`, but for `dropped`, which go: the whole folder renamed when there
/// is no `new` yet, else only what `new` lacks, the rest left in `old` (never lost). An `old`
/// emptied goes; none at all changes nothing. Metadata only, a rename per entry.
pub fn carry(old: &Path, new: &Path, dropped: &[&str]) -> io::Result<()> {
    if !old.is_dir() {
        return Ok(());
    }
    for name in dropped {
        let path = old.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => fs::remove_dir_all(&path)?,
            Ok(_) => fs::remove_file(&path)?,
            Err(_) => {}
        }
    }
    if fs::symlink_metadata(new).is_err() {
        if let Some(parent) = new.parent() {
            fs::create_dir_all(parent)?;
        }
        return fs::rename(old, new);
    }
    for entry in fs::read_dir(old)? {
        let entry = entry?;
        let there = new.join(entry.file_name());
        if fs::symlink_metadata(&there).is_err() {
            fs::rename(entry.path(), there)?;
        }
    }
    // Gone only once emptied: what `new` had already stays here.
    let _ = fs::remove_dir(old);
    Ok(())
}

/// Atelier's folder in Application Support, into oyez's.
pub fn carry_support(home: &Path) -> io::Result<()> {
    let new = crate::settings::support_dir(home);
    let old = new.with_file_name(SUPPORT);
    carry(&old, &new, &SUPPORT_DROPPED)
}

/// A vault's `.atelier/`, into `.oyez/`.
pub fn carry_state(vault: &Path) -> io::Result<()> {
    carry(&vault.join(STATE), &vault.join(crate::state::STATE_DIR), &[])
}
