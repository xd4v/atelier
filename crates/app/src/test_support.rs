//! What the app's tests share.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A test app on the real macOS text system, the app's fonts in it: the test platform's lays out
/// no text, so where a click lands in a line, or what a frame costs, goes untested on it.
pub fn real_text() -> gpui::TestAppContext {
    let text_system = std::sync::Arc::new(gpui_apple::AppleTextSystem::new());
    let cx = gpui::TestAppContext::build_with_text_system(gpui::TestDispatcher::new(0), None, text_system);
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_base::init(cx);
        cx.text_system().add_fonts(crate::assets::FONTS.map(std::borrow::Cow::Borrowed).to_vec()).unwrap()
    });
    cx
}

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

/// A fresh folder with a short path, for sockets: a socket's path must fit in 104 bytes, and the
/// system temp folder's is long. Removed when dropped.
pub struct SocketDir(pub PathBuf);

impl SocketDir {
    pub fn new() -> SocketDir {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir =
            PathBuf::from(format!("/tmp/atl-app-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        SocketDir(dir)
    }

    /// Where an app's socket goes in it.
    pub fn socket(&self) -> PathBuf {
        self.0.join("atelier.sock")
    }
}

impl Drop for SocketDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A stand-in for a shell with Atelier's integration: each line typed runs, between the marks the
/// integration prints (`133;C` a command runs, with its line; `133;D;<code>` it is done). Ctrl-C stops what runs,
/// not the stand-in, as with a shell's job control.
pub const MARKING_SHELL: &str = r#"trap : INT; printf 'ready\n'; while IFS= read -r line; do printf '\033]133;C;cmdline_url=%s\007' "${line//;/%3B}"; sh -c "$line"; printf '\033]133;D;%s\007' $?; done"#;
