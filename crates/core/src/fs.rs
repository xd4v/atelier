//! Writing files so a reader never sees half of one: the vault is read by editors, agents and git
//! while Atelier writes.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Replaces `path` with `contents` atomically: a temp file in the same folder, flushed to disk,
/// renamed over the original. An existing file's permissions carry over. The temp file is named
/// `.<name>.<pid>-<n>.atelier-tmp`, which no vault reader takes for a task.
pub fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name to write"))?;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".{}.{}-{n}.atelier-tmp", name.to_string_lossy(), std::process::id()));

    let written = (|| {
        let mut file = File::options().write(true).create_new(true).open(&temp)?;
        if let Ok(existing) = fs::metadata(path) {
            file.set_permissions(existing.permissions())?;
        }
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        // Make the rename itself durable.
        File::open(dir)?.sync_all()
    })();
    if written.is_err() {
        // Best effort: the write already failed, and that error is the one worth reporting.
        let _ = fs::remove_file(&temp);
    }
    written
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
