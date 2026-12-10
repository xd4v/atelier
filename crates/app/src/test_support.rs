//! What the app's tests share.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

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

    /// Writes `text` at `path`, relative to the folder, making its folders; its watchers told.
    pub fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write(path, text);
    }

    /// Removes the file at `path`, relative to the folder; its watchers told.
    pub fn remove(&self, path: &str) {
        remove(self.0.join(path));
    }

    /// Moves `from` to `to`, relative to the folder, making `to`'s folders; its watchers told.
    pub fn rename(&self, from: &str, to: &str) {
        let to = self.0.join(to);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        rename(self.0.join(from), to);
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes `contents` at `path`, as an agent or an editor does: the app's watchers told, as the
/// system would tell them (`crate::watch`).
pub fn write(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) {
    std::fs::write(&path, contents).unwrap();
    crate::watch::changed(path.as_ref());
}

/// Removes the file at `path`; the app's watchers told.
pub fn remove(path: impl AsRef<Path>) {
    std::fs::remove_file(&path).unwrap();
    crate::watch::changed(path.as_ref());
}

/// Moves `from` to `to`; the app's watchers told of both.
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) {
    std::fs::rename(&from, &to).unwrap();
    crate::watch::changed(from.as_ref());
    crate::watch::changed(to.as_ref());
}

/// A program a test's pane runs, ended as the test's thread ends: a test's app is never let go of,
/// and its panes' programs, holding this Mac's terminals (a few hundred in all), would run until
/// the whole run ends, and two runs at once would find none left.
pub fn ends_with_the_test(pid: u32) {
    struct Started(std::cell::RefCell<Vec<u32>>);
    impl Drop for Started {
        fn drop(&mut self) {
            for pid in self.0.take() {
                // SAFETY: a signal to a program this test started; at worst it has ended already.
                unsafe { libc::kill(pid as i32, libc::SIGHUP) };
            }
        }
    }
    thread_local! {
        static STARTED: Started = const { Started(std::cell::RefCell::new(Vec::new())) };
    }
    STARTED.with(|started| started.0.borrow_mut().push(pid));
}

/// A test's own program (git, ps), started as the app starts its children (`process::spawning`):
/// never in the moment the app starts a pane's shell, which would hold its pipes and never end.
pub trait Run {
    /// Runs it to its end, its output gathered.
    fn run(&mut self) -> std::process::Output;
}

impl Run for std::process::Command {
    fn run(&mut self) -> std::process::Output {
        atelier_core::process::output(self).unwrap()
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

/// How long a test waits on a real process (a shell, a hook, git, a socket's thread) before it
/// gives up: a guard against a test that would never pass, never a measure of the machine.
pub const HANG: Duration = Duration::from_secs(30);

/// Looks until `look` (which settles the app, then says whether what is waited for came) holds,
/// between looks waiting on what another thread does: its output or its end wakes the app, and
/// the test scheduler wakes this thread with it. Real time, never a count of rounds: on a loaded
/// Mac a process is only slower. False once it has waited `HANG`.
pub fn until(look: impl FnMut() -> bool) -> bool {
    until_within(HANG, look)
}

fn until_within(hang: Duration, mut look: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if look() {
            return true;
        }
        if start.elapsed() > hang {
            return false;
        }
        // Woken at once by another thread's work for the app; else a look in a moment, for what
        // wakes nothing (a file a process writes).
        std::thread::park_timeout(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn a_look_is_waited_for_as_long_as_it_takes_and_given_up_on_at_last() {
        let came = Arc::new(AtomicBool::new(false));
        let coming = came.clone();
        let waiting = std::thread::current();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            coming.store(true, Ordering::SeqCst);
            waiting.unpark();
        });
        let mut looks = 0;
        assert!(until_within(Duration::from_secs(5), || {
            looks += 1;
            came.load(Ordering::SeqCst)
        }));
        assert!(looks < 100, "waiting between looks, not spinning: {looks}");
        let start = Instant::now();
        assert!(!until_within(Duration::from_millis(50), || false), "given up on");
        assert!(start.elapsed() >= Duration::from_millis(50));
    }
}
