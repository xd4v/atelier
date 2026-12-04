//! What a task changed in a repo, for sign-off (`atelier-sign-off`, `docs/plans/sign-off.md`
//! section 4): its branch, its commits since it left the repo's default branch, and each file's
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
    pub files: Vec<FileChange>,
    /// Work not committed yet (edits, new files): part of what is signed.
    pub uncommitted: bool,
}

impl Changes {
    /// Lines added and removed in all.
    pub fn totals(&self) -> (u64, u64) {
        self.files.iter().fold((0, 0), |(added, removed), file| {
            (added + file.added.unwrap_or(0), removed + file.removed.unwrap_or(0))
        })
    }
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
    let default = default_branch(dir)?;
    let base = git::run(dir, &["merge-base", &default, "HEAD"])?;
    let commits = git::run(dir, &["rev-list", "--count", &format!("{base}..HEAD")])?;
    let commits = commits.parse().map_err(|_| format!("git counted `{commits}` commits"))?;
    // From where it left, to the files as they are: committed or not, it is what is signed.
    let files = parse_numstat(&git::run(dir, &["diff", "--numstat", &base])?);
    let uncommitted = !git::run(dir, &["status", "--porcelain"])?.is_empty();
    let behind = git::run(dir, &["rev-list", "--count", &format!("HEAD..{default}")])?;
    let behind = behind.parse().map_err(|_| format!("git counted `{behind}` commits"))?;
    // Named as you know it: `main`, whether it was read locally or as `origin/main`.
    let base = default.strip_prefix("origin/").unwrap_or(&default).to_string();
    Ok(Changes { branch, base, commits, behind, files, uncommitted })
}

/// The repo's default branch: what `origin/HEAD` names, else `main`, else `master`.
fn default_branch(dir: &Path) -> Result<String, String> {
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
        let changes =
            Changes { branch: "task/x".into(), base: "main".into(), commits: 4, behind: 0, files, uncommitted: false };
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
