//! The app's file watcher: the system's (`atelier_core::watch`), and in tests one handed its events
//! by the test (`changed`), on the test's own thread. A test of the app's wiring never waits on
//! FSEvents, whose thread the test scheduler refuses and whose timing no test controls; the real
//! watcher is tested in `core`'s own `tests/`.

pub use atelier_core::watch::Event;
#[cfg(not(test))]
pub use atelier_core::watch::Watcher;
#[cfg(test)]
pub use fake::{Watcher, changed};

#[cfg(test)]
mod fake {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use super::Event;

    type Callback = Rc<dyn Fn(Vec<Event>)>;

    /// The watchers of a test, by id, each with its folder.
    #[derive(Default)]
    struct Watching {
        next: u64,
        watchers: BTreeMap<u64, (PathBuf, Callback)>,
    }

    thread_local! {
        /// Each test runs on a thread of its own.
        static WATCHING: RefCell<Watching> = RefCell::default();
    }

    /// Watches a folder while it lives, as the real one does, hearing only what `changed` tells.
    pub struct Watcher {
        id: u64,
    }

    impl Watcher {
        pub fn new(root: &Path, on_events: impl Fn(Vec<Event>) + Send + 'static) -> io::Result<Watcher> {
            let root = root.canonicalize()?;
            if !root.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::NotADirectory,
                    format!("{} is not a folder", root.display()),
                ));
            }
            let id = WATCHING.with_borrow_mut(|watching| {
                watching.next += 1;
                watching.watchers.insert(watching.next, (root, Rc::new(on_events)));
                watching.next
            });
            Ok(Watcher { id })
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            WATCHING.with_borrow_mut(|watching| watching.watchers.remove(&self.id));
        }
    }

    /// `path` changed (written, made, removed, renamed from or to): told now, as the system would
    /// tell it, to each watcher of this test whose folder holds it.
    pub fn changed(path: &Path) {
        let hearing: Vec<Callback> = WATCHING.with_borrow(|watching| {
            let under = watching.watchers.values().filter(|(root, _)| path.starts_with(root));
            under.map(|(_, heard)| heard.clone()).collect()
        });
        // Out of the borrow: a watcher may come or go as one hears.
        for heard in hearing {
            heard(vec![Event { path: path.to_path_buf(), rescan: false }]);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::test_support::TempDir;
        use std::sync::{Arc, Mutex};

        fn hearing(root: &Path) -> (Watcher, Arc<Mutex<Vec<PathBuf>>>) {
            let heard = Arc::new(Mutex::new(Vec::new()));
            let log = heard.clone();
            let watcher = Watcher::new(root, move |events| {
                log.lock().unwrap().extend(events.into_iter().map(|event| event.path))
            })
            .unwrap();
            (watcher, heard)
        }

        #[test]
        fn a_watcher_hears_what_changes_under_its_folder_until_it_is_dropped() {
            let dir = TempDir::new();
            std::fs::create_dir_all(dir.0.join("a")).unwrap();
            std::fs::create_dir_all(dir.0.join("b")).unwrap();
            let (watcher, heard) = hearing(&dir.0.join("a"));
            changed(&dir.0.join("a/one.md"));
            changed(&dir.0.join("b/two.md"));
            assert_eq!(*heard.lock().unwrap(), [dir.0.join("a/one.md")], "its folder's only");
            drop(watcher);
            changed(&dir.0.join("a/three.md"));
            assert_eq!(heard.lock().unwrap().len(), 1, "nothing once it is gone");
        }

        #[test]
        fn a_folder_that_is_not_there_is_an_error_as_with_the_system_s() {
            let dir = TempDir::new();
            dir.write("file", "not a folder");
            assert!(Watcher::new(&dir.0.join("missing"), |_| {}).is_err());
            assert!(Watcher::new(&dir.0.join("file"), |_| {}).is_err());
        }
    }
}
