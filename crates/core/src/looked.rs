//! Since you looked (`mockups/atelier-review.html`, revamp item 5; David: purely git, simple): a
//! file you mark viewed keeps the commit you looked at it in (`git stash create`, the worktree as
//! it is, uncommitted work included, else `HEAD`) and its contents' hash then (`git hash-object`).
//! The same hash now: no change since you looked. Another: `git diff <commit> -- <file>`, only
//! what changed since. Kept per task in the vault's own state (`.atelier/looked/<task>.json`),
//! this Mac's: never in your repos, never synced.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::diff::{self, FileDiff};
use crate::git;
use crate::json::Json;
use crate::state::{self, STATE_DIR, StateFileError};
use crate::task::TaskId;

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 1;

/// A file as you looked at it: the commit, and its contents' hash (empty: it was not there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub at: String,
    pub blob: String,
}

/// A task's marks, by the path its diff shows each file by.
pub type Marks = BTreeMap<String, Mark>;

/// How a file stands since you looked at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Since {
    /// Never marked viewed: all of it is to look at.
    Never,
    /// As you looked at it.
    Unchanged,
    /// Changed since: what changed, or `None` when git cannot say (it did not have the file then,
    /// or the commit is gone): then the whole file is to look at again.
    Changed(Option<FileDiff>),
}

/// Where a task's marks are kept.
pub fn path(vault: &Path, task: &TaskId) -> PathBuf {
    vault.join(STATE_DIR).join(relative(task))
}

fn relative(task: &TaskId) -> PathBuf {
    Path::new("looked").join(format!("{task}.json"))
}

pub fn to_json(marks: &Marks) -> Json {
    let files = marks.iter().map(|(shown, mark)| {
        (shown.clone(), Json::object([("at", Json::str(&mark.at)), ("blob", Json::str(&mark.blob))]))
    });
    Json::object([("schema", Json::Int(SCHEMA)), ("files", Json::Object(files.collect()))])
}

/// The marks read back; one this version cannot read is skipped.
pub fn from_json(json: &Json) -> Result<Marks, StateFileError> {
    let schema = json
        .get("schema")
        .and_then(Json::as_i64)
        .ok_or_else(|| StateFileError::Invalid("not a task's marks: no schema version".into()))?;
    if schema > SCHEMA {
        return Err(StateFileError::Newer(schema));
    }
    let Some(Json::Object(files)) = json.get("files") else { return Ok(Marks::new()) };
    let mark = |entry: &Json| {
        Some(Mark { at: entry.get("at")?.as_str()?.to_string(), blob: entry.get("blob")?.as_str()?.to_string() })
    };
    Ok(files.iter().filter_map(|(shown, entry)| Some((shown.clone(), mark(entry)?))).collect())
}

/// A task's marks; none when it has none yet.
pub fn load(vault: &Path, task: &TaskId) -> Result<Marks, StateFileError> {
    match std::fs::read_to_string(path(vault, task)) {
        Ok(text) => from_json(&Json::parse(&text).map_err(StateFileError::Json)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Marks::new()),
        Err(e) => Err(StateFileError::Io(e)),
    }
}

/// Marks `shown` viewed as it is now in the worktree at `dir` (`file` its path there), or, with
/// `mark` `None`, not viewed any more. Git, then a write: off the UI thread.
pub fn set(vault: &Path, task: &TaskId, shown: &str, mark: Option<Mark>) -> Result<(), String> {
    let mut marks = load(vault, task).map_err(|e| e.to_string())?;
    match mark {
        Some(mark) => marks.insert(shown.to_string(), mark),
        None => marks.remove(shown),
    };
    let path = state::prepare(vault, &relative(task)).map_err(|e| e.to_string())?;
    crate::fs::write_atomic(&path, format!("{}\n", to_json(&marks)).as_bytes()).map_err(|e| e.to_string())
}

/// The file at `file` in the worktree at `dir` as it is now: the commit of the worktree as it is
/// (`git stash create`, which changes nothing; `HEAD` when nothing is uncommitted) and its hash.
pub fn mark(dir: &Path, file: &str) -> Result<Mark, String> {
    // Its own committer, so a Mac with no git name set can snapshot too: the commit stays local.
    let stash = git::run(dir, &["-c", "user.name=Atelier", "-c", "user.email=atelier@localhost", "stash", "create"])?;
    let at = match stash.is_empty() {
        true => git::run(dir, &["rev-parse", "HEAD"])?,
        false => stash,
    };
    Ok(Mark { at, blob: blob(dir, file)? })
}

/// Each of `files`' contents' hash, in one `git hash-object`: empty for one not there; none for
/// any if git cannot say (each then reads as changed).
fn hashes<'a>(dir: &Path, files: impl Iterator<Item = &'a str>) -> BTreeMap<&'a str, String> {
    let (there, gone): (Vec<&str>, Vec<&str>) = files.partition(|file| dir.join(file).is_file());
    let mut hashes: BTreeMap<&str, String> = gone.into_iter().map(|file| (file, String::new())).collect();
    if there.is_empty() {
        return hashes;
    }
    let mut args = vec!["hash-object", "--"];
    args.extend(&there);
    if let Ok(said) = git::run(dir, &args) {
        hashes.extend(there.into_iter().zip(said.lines().map(String::from)));
    }
    hashes
}

/// A file's contents' hash as git makes it; empty when it is not there.
fn blob(dir: &Path, file: &str) -> Result<String, String> {
    match dir.join(file).is_file() {
        true => git::run(dir, &["hash-object", "--", file]),
        false => Ok(String::new()),
    }
}

/// How each of `files` (each its path in the worktree at `dir`, and its mark) stands now. Git,
/// off the UI thread: one `git hash-object` for every file marked, then one `git diff` per commit
/// looked at.
pub fn since(dir: &Path, files: &[(&str, Option<&Mark>)]) -> Vec<Since> {
    let hashes = hashes(dir, files.iter().filter(|(_, mark)| mark.is_some()).map(|(file, _)| *file));
    let mut said: Vec<Since> = files
        .iter()
        .map(|(file, mark)| match mark {
            None => Since::Never,
            Some(mark) if hashes.get(*file) == Some(&mark.blob) => Since::Unchanged,
            Some(_) => Since::Changed(None),
        })
        .collect();
    // What changed since each commit looked at, in one diff each.
    let mut by_commit: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (at, (_, mark)) in files.iter().enumerate() {
        if let (Some(mark), Since::Changed(_)) = (mark, &said[at]) {
            by_commit.entry(mark.at.as_str()).or_default().push(at);
        }
    }
    for (commit, ats) in by_commit {
        let mut args = vec!["-c", "core.quotePath=false", "diff", "--no-color", "--no-ext-diff", commit, "--"];
        args.extend(ats.iter().map(|&at| files[at].0));
        let Ok(text) = git::run_untrimmed(dir, &args) else { continue };
        let mut diffs = diff::parse(&text);
        for &at in &ats {
            if let Some(found) = diffs.iter().position(|diff| diff.path == files[at].0) {
                said[at] = Since::Changed(Some(diffs.swap_remove(found)));
            }
        }
    }
    said
}

/// What a file's header says of it since you looked: `no change since you looked`,
/// `+7 −1 since you looked`, or its counts alone.
pub fn words(since: &Since, whole: (u64, u64)) -> String {
    let counts = |(added, removed): (u64, u64)| crate::changes::counts_words(Some(added), Some(removed));
    match since {
        Since::Unchanged => "no change since you looked".into(),
        Since::Changed(Some(diff)) => format!("{} since you looked", counts(diff.counts())),
        Since::Changed(None) | Since::Never => counts(whole),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_round_trip_by_the_path_each_file_is_shown_by() {
        let marks = Marks::from([
            ("api/src/a.rs".to_string(), Mark { at: "abc".into(), blob: "def".into() }),
            ("gone.rs".to_string(), Mark { at: "abc".into(), blob: String::new() }),
        ]);
        let text = to_json(&marks).to_string();
        assert_eq!(
            text,
            r#"{"schema":1,"files":{"api/src/a.rs":{"at":"abc","blob":"def"},"gone.rs":{"at":"abc","blob":""}}}"#
        );
        assert_eq!(from_json(&Json::parse(&text).unwrap()).unwrap(), marks);
        let newer = Json::parse(r#"{"schema":2,"files":{}}"#).unwrap();
        assert!(matches!(from_json(&newer), Err(StateFileError::Newer(2))), "left for a newer Atelier");
    }

    #[test]
    fn a_header_says_what_changed_since_you_looked_or_its_counts() {
        let diff = diff::wholly_added("a.rs", "one\ntwo\n");
        assert_eq!(words(&Since::Unchanged, (7, 1)), "no change since you looked");
        assert_eq!(words(&Since::Changed(Some(diff)), (7, 1)), "+2 since you looked");
        assert_eq!(words(&Since::Changed(None), (7, 1)), "+7 \u{2212}1");
        assert_eq!(words(&Since::Never, (7, 1)), "+7 \u{2212}1");
    }
}
