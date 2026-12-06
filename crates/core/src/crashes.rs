//! When Atelier panics, a report of it on this Mac (`crashes/` in Atelier's folder), so the next
//! launch can say so and nothing is lost to a log no one reads. The newest `KEPT` are kept.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The most reports kept: the oldest go first.
pub const KEPT: usize = 10;

/// A report, as written: what panicked, where, on which version, then its backtrace.
pub fn report(message: &str, location: Option<&str>, version: &str, backtrace: &str) -> String {
    let at = location.map(|location| format!(" at {location}")).unwrap_or_default();
    format!("Atelier {version} panicked{at}:\n{message}\n\n{backtrace}")
}

/// The file that names the last report said.
const SEEN: &str = "seen";

/// Writes `report` in `dir`, named by `now` (sorting as time does), keeping the newest `KEPT`.
pub fn keep(dir: &Path, report: &str, now: SystemTime) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let since = now.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let path = dir.join(format!("crash-{:012}-{:09}.txt", since.as_secs(), since.subsec_nanos()));
    std::fs::write(&path, report)?;
    let reports = reports(dir);
    for old in reports.iter().take(reports.len().saturating_sub(KEPT)) {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

/// The reports in `dir`, oldest first.
fn reports(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("crash-")))
        .collect();
    found.sort();
    found
}

/// The newest report the app has not said yet, if any.
pub fn unseen(dir: &Path) -> Option<PathBuf> {
    let newest = reports(dir).pop()?;
    let said = std::fs::read_to_string(dir.join(SEEN)).unwrap_or_default();
    let name = newest.file_name()?.to_str()?;
    (name > said.trim()).then_some(newest)
}

/// A report said: neither it nor any older one is said again.
pub fn seen(report: &Path) -> io::Result<()> {
    let (Some(dir), Some(name)) = (report.parent(), report.file_name().and_then(|name| name.to_str())) else {
        return Ok(());
    };
    std::fs::write(dir.join(SEEN), name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("atelier-crashes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_765_000_000 + seconds)
    }

    #[test]
    fn a_report_says_what_panicked_where_and_on_which_version() {
        let said = report("index out of bounds", Some("crates/app/src/board.rs:120:9"), "0.0.0", "  0: main\n");
        assert_eq!(
            said,
            "Atelier 0.0.0 panicked at crates/app/src/board.rs:120:9:\nindex out of bounds\n\n  0: main\n"
        );
        assert!(report("boom", None, "0.0.0", "").starts_with("Atelier 0.0.0 panicked:\nboom"));
    }

    #[test]
    fn the_newest_report_not_said_is_said_once_and_only_the_newest_are_kept() {
        let dir = temp("keep");
        assert_eq!(unseen(&dir), None, "none yet");
        let first = keep(&dir, "first", at(1)).unwrap();
        let second = keep(&dir, "second", at(2)).unwrap();
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "second");
        assert_eq!(unseen(&dir), Some(second.clone()), "the newest");
        seen(&second).unwrap();
        assert_eq!(unseen(&dir), None, "said: the older ones are not said either");
        assert!(first.exists() || dir.read_dir().unwrap().count() == 2, "kept to read");
        for n in 3..(KEPT as u64 + 5) {
            keep(&dir, "more", at(n)).unwrap();
        }
        assert_eq!(reports(&dir).len(), KEPT, "the newest kept");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
