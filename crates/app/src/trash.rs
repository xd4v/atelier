//! The macOS Trash: a deleted task's files go there, so Finder's Put Back brings them back
//! (decisions.md §6 Board). The call is a global the app sets at launch, so tests put files in a
//! folder of their own and never in your real Trash.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Global};

/// Sends a file to the Trash: what the app calls, or what a test puts in its place.
pub type Call = Arc<dyn Fn(&Path) -> io::Result<()> + Send + Sync>;

/// The Trash the app uses.
#[derive(Clone)]
pub struct Trash(pub Call);

impl Global for Trash {}

/// The Trash this app sends files to: the real one, unless a test said otherwise.
pub fn call(cx: &App) -> Call {
    cx.try_global::<Trash>()
        .map_or_else(|| Arc::new(|path: &Path| to_trash(path).map(|_| ())) as Call, |trash| trash.0.clone())
}

/// Moves `path` to the Trash with Finder's own call (`NSFileManager trashItemAtURL`), and says
/// where it went. Disk work: off the UI thread.
#[cfg(target_os = "macos")]
pub fn to_trash(path: &Path) -> io::Result<PathBuf> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let text = path.to_str().ok_or_else(|| io::Error::other("its path is not UTF-8"))?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(text));
    let mut landed = None;
    NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, Some(&mut landed)).map_err(
        |error| {
            // Cocoa's file error codes: no such file (4, 260), no permission (257, 513).
            let kind = match error.code() {
                4 | 260 => io::ErrorKind::NotFound,
                257 | 513 => io::ErrorKind::PermissionDenied,
                _ => io::ErrorKind::Other,
            };
            io::Error::new(kind, error.localizedDescription().to_string())
        },
    )?;
    let landed = landed.and_then(|url| url.path()).map(|path| PathBuf::from(path.to_string()));
    Ok(landed.unwrap_or_default())
}

#[cfg(not(target_os = "macos"))]
pub fn to_trash(_: &Path) -> io::Result<PathBuf> {
    Err(io::Error::other("there is no Trash here"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_file_goes_to_the_real_trash_and_one_not_there_is_said_so() {
        let dir = TempDir::new();
        let path = dir.0.join("atelier-trash-test.md");
        std::fs::write(&path, "deleted by a test\n").unwrap();
        let landed = to_trash(&path).unwrap();
        // Taken out of the Trash again at once: a test leaves nothing in yours.
        let in_trash = std::fs::read_to_string(&landed).ok();
        let _ = std::fs::remove_file(&landed);
        assert!(!path.exists(), "gone from where it was");
        assert_eq!(in_trash.as_deref(), Some("deleted by a test\n"), "in the Trash, at {}", landed.display());
        assert!(landed.components().any(|part| part.as_os_str() == ".Trash"), "{}", landed.display());
        let missing = to_trash(&dir.0.join("never.md")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }
}
