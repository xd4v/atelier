//! What a task changed in a repo, for its card and its diff: its branch, its commits since it left
//! the repo's default branch, and each file's
//! lines added and removed, uncommitted work included. Parsing is pure; `read` runs git, which
//! never prompts: off the UI thread.

use std::path::Path;

use crate::git;

/// One file's change: `None` counts for a binary file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub added: Option<u64>,
    pub removed: Option<u64>,
}

/// A worktree's changes since its branch left the default branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    pub branch: String,
    /// The default branch it is measured against, as named locally (`main`).
    pub base: String,
    /// Commits on it since it left `base`: how far ahead it is.
    pub commits: u64,
    /// Commits on `base` since: how far behind.
    pub behind: u64,
    /// The commit it left `base` at (their merge base), and its own last one (`HEAD`): its
    /// committed work is `fork..tip`.
    pub fork: String,
    pub tip: String,
    pub files: Vec<FileChange>,
    /// Work not committed yet (edits, new files): part of what is reviewed.
    pub uncommitted: bool,
}

impl Changes {
    /// Lines added and removed in all.
    pub fn totals(&self) -> (u64, u64) {
        totals(&self.files)
    }
}

/// Files' lines added and removed in all: a binary file counts none.
pub fn totals(files: &[FileChange]) -> (u64, u64) {
    files
        .iter()
        .fold((0, 0), |(added, removed), file| (added + file.added.unwrap_or(0), removed + file.removed.unwrap_or(0)))
}

/// `git diff --numstat`'s lines: `added<TAB>removed<TAB>path`, `-` for a binary file's counts.
pub fn parse_numstat(text: &str) -> Vec<FileChange> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (added, removed, path) = (parts.next()?, parts.next()?, parts.next()?);
            let count = |text: &str| match text {
                "-" => Some(None),
                number => number.parse().ok().map(Some),
            };
            Some(FileChange { path: path.to_string(), added: count(added)?, removed: count(removed)? })
        })
        .collect()
}

/// The lines a new file adds, as git counts them (a last line without its newline counts), read as
/// it streams so a large file is never held whole; `None` for a binary one, as git decides it: a
/// NUL byte in its first 8000.
pub fn added_lines(mut file: impl std::io::Read) -> std::io::Result<Option<u64>> {
    let mut buffer = [0u8; 64 * 1024];
    let (mut lines, mut seen, mut last) = (0u64, 0usize, b'\n');
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        let chunk = &buffer[..read];
        if seen < BINARY_SNIFF && chunk[..read.min(BINARY_SNIFF - seen)].contains(&0) {
            return Ok(None);
        }
        seen = seen.saturating_add(read);
        lines += chunk.iter().filter(|byte| **byte == b'\n').count() as u64;
        last = chunk[read - 1];
    }
    Ok(Some(lines + u64::from(last != b'\n')))
}

/// How far into a file git looks for a NUL to call it binary.
const BINARY_SNIFF: usize = 8000;

/// Whether `path` names a picture (`.png`, `.jpg`…): a binary file said as an image.
pub fn is_picture(path: &str) -> bool {
    const PICTURES: [&str; 9] = ["png", "jpg", "jpeg", "gif", "webp", "ico", "bmp", "tiff", "heic"];
    let extension = path.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase());
    extension.is_some_and(|extension| PICTURES.contains(&extension.as_str()))
}

/// A change's counts as the screen says them: `+96 −4`, `+61`, `binary`.
pub fn counts_words(added: Option<u64>, removed: Option<u64>) -> String {
    let (Some(added), Some(removed)) = (added, removed) else { return "binary".into() };
    let words: Vec<String> = [(added, '+'), (removed, '\u{2212}')]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, sign)| format!("{sign}{count}"))
        .collect();
    words.join(" ")
}

/// What the worktree at `dir` changed since its branch left the repo's default branch
/// (`origin/HEAD`, else `main`, else `master`).
pub fn read(dir: &Path) -> Result<Changes, String> {
    let branch = git::run(dir, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let (default, base) = base(dir)?;
    let commits = git::run(dir, &["rev-list", "--count", &format!("{base}..HEAD")])?;
    let commits = commits.parse().map_err(|_| format!("git counted `{commits}` commits"))?;
    // From where it left, to the files as they are: committed or not, it is what is reviewed.
    let mut files = parse_numstat(&git::run(dir, &["diff", "--numstat", &base])?);
    // Files never `git add`ed are not in a diff: each is counted wholly added (ignored ones not).
    let untracked = git::run_untrimmed(dir, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    for path in untracked.split('\0').filter(|path| !path.is_empty()) {
        let counted = std::fs::File::open(dir.join(path)).and_then(added_lines);
        let added = counted.map_err(|e| format!("{path}: {e}"))?;
        files.push(FileChange { path: path.to_string(), added, removed: added.map(|_| 0) });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let uncommitted = !git::run(dir, &["status", "--porcelain"])?.is_empty();
    let behind = git::run(dir, &["rev-list", "--count", &format!("HEAD..{default}")])?;
    let behind = behind.parse().map_err(|_| format!("git counted `{behind}` commits"))?;
    // Named as you know it: `main`, whether it was read locally or as `origin/main`.
    let name = default.strip_prefix("origin/").unwrap_or(&default).to_string();
    // Read from git's files, no process: a git call only when they cannot say.
    let tip = match git::head(dir) {
        Some(tip) => tip,
        None => git::run(dir, &["rev-parse", "HEAD"])?,
    };
    Ok(Changes { branch, base: name, commits, behind, fork: base, tip, files, uncommitted })
}

/// The default branch `dir`'s work is measured against, and the commit its branch left it at.
pub fn base(dir: &Path) -> Result<(String, String), String> {
    let default = default_branch(dir)?;
    let base = git::run(dir, &["merge-base", &default, "HEAD"])?;
    Ok((default, base))
}

/// The repo's default branch: what `origin/HEAD` names, else `main`, else `master`.
pub fn default_branch(dir: &Path) -> Result<String, String> {
    if let Ok(remote) = git::run(dir, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]) {
        return Ok(remote);
    }
    ["main", "master"]
        .into_iter()
        .find(|name| git::run(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")]).is_ok())
        .map(String::from)
        .ok_or_else(|| "its repo has no default branch to compare with (origin/HEAD, main or master)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_file_s_lines_are_counted_as_git_counts_them() {
        assert_eq!(added_lines(&b"one\ntwo\n"[..]).unwrap(), Some(2));
        assert_eq!(added_lines(&b"one\ntwo"[..]).unwrap(), Some(2), "a last line without its newline");
        assert_eq!(added_lines(&b""[..]).unwrap(), Some(0));
        assert_eq!(added_lines(&b"PNG\0data"[..]).unwrap(), None, "binary");
        let mut late = vec![b'a'; 9000];
        late.push(0);
        assert_eq!(added_lines(&late[..]).unwrap(), Some(1), "a NUL past git's look is text, as git says");
    }

    #[test]
    fn numstat_lines_are_read_binary_files_included() {
        let text = "96\t4\tsrc/space/layout.rs\n61\t0\tsrc/space/serialize.rs\n-\t-\tassets/icon.png\n3\t1\tsrc/{old.rs => new.rs}\n\nnot a line\n";
        let files = parse_numstat(text);
        let file = |path: &str, added, removed| FileChange { path: path.into(), added, removed };
        assert_eq!(
            files,
            [
                file("src/space/layout.rs", Some(96), Some(4)),
                file("src/space/serialize.rs", Some(61), Some(0)),
                file("assets/icon.png", None, None),
                file("src/{old.rs => new.rs}", Some(3), Some(1)),
            ]
        );
        let changes = Changes {
            branch: "task/x".into(),
            base: "main".into(),
            commits: 4,
            behind: 0,
            fork: "f".into(),
            tip: "t".into(),
            files,
            uncommitted: false,
        };
        assert_eq!(changes.totals(), (160, 5), "binary files count no lines");
    }

    #[test]
    fn counts_are_said_as_the_screen_says_them() {
        assert_eq!(counts_words(Some(96), Some(4)), "+96 \u{2212}4");
        assert_eq!(counts_words(Some(61), Some(0)), "+61");
        assert_eq!(counts_words(Some(0), Some(14)), "\u{2212}14");
        assert_eq!(counts_words(None, None), "binary");
    }
}
