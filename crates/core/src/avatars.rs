//! An assignee's picture (decisions.md §6 Board): `assignee:` read as a GitHub username, its
//! public avatar (`https://github.com/<user>.png`, no key, no API) kept per Mac in Atelier's
//! folder and fetched again after a week. Without one (offline, no such user, a name that is not a
//! username), the card shows the assignee's initial.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The pixels asked for: the card's 18 point circle at 2x, with room.
pub const SIZE: u32 = 64;

/// How long a kept picture is used before it is fetched again.
pub const FRESH: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The largest picture taken, in bytes: GitHub's are a few kilobytes at this size.
pub const MAX_BYTES: u64 = 1024 * 1024;

/// `assignee` as a GitHub username, lower case: 1 to 39 letters, digits or single hyphens, not at
/// either end; a leading `@` is dropped. `None` for anything else, never put in a URL.
pub fn handle(assignee: &str) -> Option<String> {
    let name = assignee.trim();
    let name = name.strip_prefix('@').unwrap_or(name);
    let allowed = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let hyphens = name.starts_with('-') || name.ends_with('-') || name.contains("--");
    ((1..=39).contains(&name.len()) && allowed && !hyphens).then(|| name.to_ascii_lowercase())
}

/// Where GitHub serves a user's avatar, `SIZE` pixels square.
pub fn url(handle: &str) -> String {
    format!("https://github.com/{handle}.png?size={SIZE}")
}

/// Where this Mac keeps a user's picture, under Atelier's folder.
pub fn file(support: &Path, handle: &str) -> PathBuf {
    support.join("avatars").join(handle)
}

/// What a card shows without a picture: the assignee's first letter, lower case as the app writes.
pub fn initial(assignee: &str) -> Option<char> {
    assignee.trim().chars().next().map(|c| c.to_lowercase().next().unwrap_or(c))
}

/// A user's picture: the one kept while fresh, else fetched (`fetch(url, to)`) and kept, else the
/// one kept, however old; an error when there is none.
pub fn load(
    support: &Path,
    handle: &str,
    now: SystemTime,
    fetch: impl Fn(&str, &Path) -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    let kept = file(support, handle);
    let modified = std::fs::metadata(&kept).and_then(|metadata| metadata.modified()).ok();
    // A time ahead of now (a clock set back) counts as fresh.
    let fresh = modified.is_some_and(|at| now.duration_since(at).map_or(true, |age| age < FRESH));
    if !fresh {
        let fetched = std::fs::create_dir_all(support.join("avatars"))
            .map_err(|e| e.to_string())
            .and_then(|()| fetch(&url(handle), &kept));
        if let (Err(why), None) = (fetched, modified) {
            return Err(why);
        }
    }
    std::fs::read(&kept).map_err(|e| e.to_string())
}

/// Fetches `url` to `to` with the system's `curl`, never prompting, bounded in time and size:
/// written beside it, then moved into place, so a picture is never read half written.
pub fn fetch(url: &str, to: &Path) -> Result<(), String> {
    let partial = to.with_extension("part");
    let ran = std::process::Command::new("/usr/bin/curl")
        .args(["--fail", "--silent", "--show-error", "--location", "--max-time", "15"])
        .args(["--max-filesize", &MAX_BYTES.to_string(), "--output"])
        .arg(&partial)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !ran.status.success() {
        let _ = std::fs::remove_file(&partial);
        let said = String::from_utf8_lossy(&ran.stderr);
        return Err(said.lines().next().unwrap_or("curl failed").trim().to_string());
    }
    std::fs::rename(&partial, to).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_assignee_is_a_github_username_or_nothing() {
        assert_eq!(handle("xd4v").as_deref(), Some("xd4v"));
        assert_eq!(handle(" @Octo-Cat ").as_deref(), Some("octo-cat"), "trimmed, its @ dropped, lower case");
        for not in ["", "-x", "x-", "a--b", "david baussart", "../etc", "a?b", &"a".repeat(40)] {
            assert_eq!(handle(not), None, "{not:?}");
        }
        assert_eq!(handle(&"a".repeat(39)).map(|h| h.len()), Some(39));
    }

    #[test]
    fn a_picture_is_github_s_and_kept_under_atelier_s_folder() {
        assert_eq!(url("xd4v"), "https://github.com/xd4v.png?size=64");
        assert_eq!(file(Path::new("/s"), "xd4v"), Path::new("/s/avatars/xd4v"));
        assert_eq!(initial("xd4v"), Some('x'));
        assert_eq!(initial(" Marie"), Some('m'));
        assert_eq!(initial("  "), None);
    }

    #[test]
    fn a_kept_picture_is_used_while_fresh_then_fetched_again_and_kept_when_that_fails() {
        let dir = std::env::temp_dir().join(format!("atelier-avatars-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let now = SystemTime::now();
        let fetched = std::cell::Cell::new(0);
        let fetch = |bytes: &'static [u8]| {
            let fetched = &fetched;
            move |_: &str, to: &Path| {
                fetched.set(fetched.get() + 1);
                std::fs::write(to, bytes).map_err(|e| e.to_string())
            }
        };
        let fail = |_: &str, _: &Path| Err("offline".to_string());
        assert_eq!(load(&dir, "xd4v", now, fail), Err("offline".into()), "none kept, none fetched");
        assert_eq!(load(&dir, "xd4v", now, fetch(b"one")).unwrap(), b"one", "fetched and kept");
        assert_eq!(load(&dir, "xd4v", now, fetch(b"two")).unwrap(), b"one", "fresh: not fetched again");
        assert_eq!(fetched.get(), 1);
        let later = now + FRESH + Duration::from_secs(1);
        assert_eq!(load(&dir, "xd4v", later, fetch(b"two")).unwrap(), b"two", "a week on: fetched again");
        let much_later = later + FRESH + Duration::from_secs(1);
        assert_eq!(load(&dir, "xd4v", much_later, fail).unwrap(), b"two", "offline: the old one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetching_writes_the_whole_picture_or_nothing() {
        let dir = std::env::temp_dir().join(format!("atelier-fetch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.png");
        std::fs::write(&source, b"picture").unwrap();
        let to = dir.join("kept");
        fetch(&format!("file://{}", source.display()), &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"picture");
        let missing = fetch(&format!("file://{}", dir.join("none").display()), &dir.join("other"));
        assert!(missing.is_err() && !dir.join("other").exists(), "{missing:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
