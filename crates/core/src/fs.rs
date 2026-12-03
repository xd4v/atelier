//! Writing files so a reader never sees half of one: the vault is read by editors, agents and git
//! while Atelier writes.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Replaces `path` with `contents` atomically: a temp file in the same folder, flushed to disk,
/// renamed over the original. An existing file's permissions carry over. The temp file is named
/// `.<name>.<pid>-<n>.atelier-tmp`, which no vault reader takes for a task.
pub fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    let (dir, temp) = temp_beside(path)?;
    let written = (|| {
        let file = write_temp(&temp, contents)?;
        if let Ok(existing) = fs::metadata(path) {
            file.set_permissions(existing.permissions())?;
        }
        fs::rename(&temp, path)?;
        // Make the rename itself durable.
        File::open(&dir)?.sync_all()
    })();
    if written.is_err() {
        // Best effort: the write already failed, and that error is the one worth reporting.
        let _ = fs::remove_file(&temp);
    }
    written
}

/// Writes `contents` over `path` atomically, only if it still holds `read` (`None`: nothing there):
/// whether it did. Another writer between the read and now (an agent rewriting its own config) is
/// never written over.
pub fn write_if_unchanged(path: &Path, read: Option<&str>, contents: &[u8]) -> io::Result<bool> {
    let now = match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if now.as_deref() != read {
        return Ok(false);
    }
    write_atomic(path, contents)?;
    Ok(true)
}

/// Removes `path` only if it still holds `read`: whether it is gone. Gone already counts.
pub fn remove_if_unchanged(path: &Path, read: &str) -> io::Result<bool> {
    match fs::read_to_string(path) {
        Ok(now) if now != read => return Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e),
        Ok(_) => {}
    }
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(true),
    }
}

/// Creates `path` with `contents`, atomically, and only if nothing is there yet: never overwrites.
/// The file is written in full beside `path`, then linked to it: a link fails rather than replaces
/// when the name is taken, so two creators can never overwrite each other.
pub fn write_new(path: &Path, contents: &[u8]) -> io::Result<()> {
    let (dir, temp) = temp_beside(path)?;
    let written = (|| {
        write_temp(&temp, contents)?;
        fs::hard_link(&temp, path)?;
        File::open(&dir)?.sync_all()
    })();
    // Always: once linked, `path` holds the file; if not, the temp file is all there was. A failure
    // here leaves a dotfile the vault ignores, and the error that matters is `written`.
    let _ = fs::remove_file(&temp);
    written
}

/// The folder of `path`, and a temp file name in it no vault reader takes for a task:
/// `.<name>.<pid>-<n>.atelier-tmp`.
fn temp_beside(path: &Path) -> io::Result<(PathBuf, PathBuf)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name to write"))?;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".{}.{}-{n}.atelier-tmp", name.to_string_lossy(), std::process::id()));
    Ok((dir, temp))
}

/// Creates `temp`, writes `contents` and flushes them to disk.
fn write_temp(temp: &Path, contents: &[u8]) -> io::Result<File> {
    let mut file = File::options().write(true).create_new(true).open(temp)?;
    file.write_all(contents)?;
    file.sync_all()?;
    Ok(file)
}

/// Takes an exclusive lock on the file at `path`, held until the returned `File` is dropped.
/// Atelier's own writers (the app, `atl`, the MCP server) take it around a read and its write, so
/// two edits of one file never both start from the same version. A writer that replaced the file
/// (a rename, as `write_atomic` does) while this one waited leaves it holding a lock on a file no
/// longer at `path`; it then retries on the new one.
pub fn lock(path: &Path) -> io::Result<File> {
    loop {
        let file = File::open(path)?;
        file.lock()?;
        if same_file(&file.metadata()?, &fs::metadata(path)?) {
            return Ok(file);
        }
    }
}

#[cfg(unix)]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_file(_: &fs::Metadata, _: &fs::Metadata) -> bool {
    true
}
