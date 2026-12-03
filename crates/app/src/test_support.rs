//! What the app's tests share.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A fresh folder under the system temp dir, by its real path (`/private/var/...`, as a shell or
/// the file watcher reports it), removed when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> TempDir {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("atelier-app-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir.canonicalize().unwrap())
    }

    /// A vault: a `boards` folder, with `files` (relative path, text) written in it.
    pub fn vault(files: &[(&str, &str)]) -> TempDir {
        let vault = TempDir::new();
        std::fs::create_dir_all(vault.0.join("boards")).unwrap();
        for (path, text) in files {
            vault.write(path, text);
        }
        vault
    }

    /// Writes `text` at `path`, relative to the folder, making its folders.
    pub fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
