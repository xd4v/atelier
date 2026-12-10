//! A task's changes, line by line (`mockups/atelier-review.html`, revamp item 5): `git diff` text
//! read into files, hunks and lines with both line numbers, and the rows the diff pane draws.
//! Pure: `read` runs git, off the UI thread.

/// What a line of a hunk is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Context,
    Added,
    Removed,
}

/// A line of a hunk: its number on each side it is on, and its text without its newline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

/// A run of lines around a change, as git cuts them (`@@ -58,7 +58,12 @@ fn split`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_len: u32,
    pub new_start: u32,
    pub new_len: u32,
    /// What git names the code it is in (`fn split`), empty when it names none.
    pub section: String,
    pub lines: Vec<Line>,
}

/// How a file changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Modified,
    Added,
    Deleted,
    /// From its old path.
    Renamed(String),
}

/// One file's diff: its path (the new one), how it changed, and its hunks; a binary file has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    pub status: Status,
    pub binary: bool,
    /// Too many lines changed to show (`MAX_LINES`): said, not drawn.
    pub large: bool,
    pub hunks: Vec<Hunk>,
    /// A file too large to show: its counts, as git said them.
    pub counted: Option<(u64, u64)>,
}

impl FileDiff {
    /// Lines added and removed.
    pub fn counts(&self) -> (u64, u64) {
        if let Some(counted) = self.counted {
            return counted;
        }
        let count = |kind| self.hunks.iter().flat_map(|hunk| &hunk.lines).filter(|line| line.kind == kind).count();
        (count(Kind::Added) as u64, count(Kind::Removed) as u64)
    }
}

/// `git diff` text (`-c core.quotePath=false --no-color --no-ext-diff -M`), file by file. What it
/// cannot read is skipped, never a panic.
pub fn parse(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    // What the hunk being read still owes on each side: its lines, not headers, while it does.
    let (mut old_left, mut new_left) = (0u32, 0u32);
    let (mut old_at, mut new_at) = (0u32, 0u32);
    for raw in text.lines() {
        let file = files.last_mut();
        if let Some(file) = file.filter(|_| old_left > 0 || new_left > 0)
            && let Some(hunk) = file.hunks.last_mut()
        {
            let (kind, rest) = match raw.split_at_checked(1) {
                Some((" ", rest)) => (Kind::Context, rest),
                Some(("-", rest)) => (Kind::Removed, rest),
                Some(("+", rest)) => (Kind::Added, rest),
                // `\ No newline at end of file`: a note, not a line.
                Some(("\\", _)) => continue,
                _ => (Kind::Context, ""),
            };
            let old = (kind != Kind::Added).then(|| {
                old_left = old_left.saturating_sub(1);
                old_at += 1;
                old_at - 1
            });
            let new = (kind != Kind::Removed).then(|| {
                new_left = new_left.saturating_sub(1);
                new_at += 1;
                new_at - 1
            });
            hunk.lines.push(Line { kind, old, new, text: rest.to_string() });
            continue;
        }
        if let Some(names) = raw.strip_prefix("diff --git ") {
            let path = names.rfind(" b/").map_or(names, |at| &names[at + 3..]);
            let path = path.to_string();
            files.push(FileDiff {
                path,
                status: Status::Modified,
                binary: false,
                large: false,
                hunks: Vec::new(),
                counted: None,
            });
            continue;
        }
        let Some(file) = files.last_mut() else { continue };
        if raw.starts_with("new file mode") {
            file.status = Status::Added;
        } else if raw.starts_with("deleted file mode") {
            file.status = Status::Deleted;
        } else if let Some(from) = raw.strip_prefix("rename from ") {
            file.status = Status::Renamed(from.to_string());
        } else if let Some(to) = raw.strip_prefix("rename to ") {
            file.path = to.to_string();
        } else if raw.starts_with("Binary files ") {
            file.binary = true;
        } else if let Some(path) = raw.strip_prefix("+++ b/") {
            // A name with a space gets a tab after it.
            file.path = path.trim_end_matches('\t').to_string();
        } else if let Some(header) = raw.strip_prefix("@@ ")
            && let Some(hunk) = hunk_header(header)
        {
            (old_left, new_left) = (hunk.old_len, hunk.new_len);
            (old_at, new_at) = (first(hunk.old_start, hunk.old_len), first(hunk.new_start, hunk.new_len));
            file.hunks.push(hunk);
        }
    }
    files
}

/// `-58,7 +58,12 @@ fn split`: where a hunk starts and how long it is on each side (a length left
/// out is 1), and the code it is in.
fn hunk_header(header: &str) -> Option<Hunk> {
    let (sides, section) = header.split_once(" @@").unwrap_or((header, ""));
    let mut sides = sides.split(' ');
    let side = |text: Option<&str>, sign: char| -> Option<(u32, u32)> {
        let text = text?.strip_prefix(sign)?;
        let (start, len) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, len.parse().ok()?))
    };
    let (old_start, old_len) = side(sides.next(), '-')?;
    let (new_start, new_len) = side(sides.next(), '+')?;
    let section = section.trim().to_string();
    Some(Hunk { old_start, old_len, new_start, new_len, section, lines: Vec::new() })
}

/// A side's first line: an empty side names the line before it.
fn first(start: u32, len: u32) -> u32 {
    if len == 0 { start + 1 } else { start }
}

/// A new file never `git add`ed, as the diff that would add it: its every line added.
pub fn wholly_added(path: &str, text: &str) -> FileDiff {
    let lines: Vec<Line> = text
        .lines()
        .enumerate()
        .map(|(at, line)| Line { kind: Kind::Added, old: None, new: Some(at as u32 + 1), text: line.to_string() })
        .collect();
    let new_len = lines.len() as u32;
    let hunks = match lines.is_empty() {
        true => Vec::new(),
        false => vec![Hunk { old_start: 0, old_len: 0, new_start: 1, new_len, section: String::new(), lines }],
    };
    FileDiff { path: path.to_string(), status: Status::Added, binary: false, large: false, hunks, counted: None }
}

/// The most lines a file may change and still be shown; past it, it is said as too large.
pub const MAX_LINES: u64 = 20_000;

/// What the worktree at `dir` changed since its branch left the default branch, file by file,
/// committed or not, new files never added included; a file changing more than `max_lines` lines
/// is only counted. Git, so off the UI thread.
pub fn read(dir: &std::path::Path, max_lines: u64) -> Result<Vec<FileDiff>, String> {
    use crate::changes;
    use crate::git;
    let (_, base) = changes::base(dir)?;
    let mut files = committed(dir, &[&base], max_lines)?;
    // Never added: each wholly added, as git would add it.
    let untracked = git::run_untrimmed(dir, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    for path in untracked.split('\0').filter(|path| !path.is_empty()) {
        let at = dir.join(path);
        let lines = std::fs::File::open(&at).and_then(changes::added_lines).map_err(|e| format!("{path}: {e}"))?;
        files.push(match lines {
            None => FileDiff { binary: true, ..wholly_added(path, "") },
            Some(lines) if lines > max_lines => large(path, lines, 0, Status::Added),
            Some(_) => {
                let text = std::fs::read(&at).map_err(|e| format!("{path}: {e}"))?;
                wholly_added(path, &String::from_utf8_lossy(&text))
            }
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// What `tip` changed since `fork`, file by file, read in the repo at `dir` (a clone's git folder
/// will do): a task's diff as it was kept (`core::kept`). A file changing more than `max_lines`
/// lines is only counted. Git, so off the UI thread.
pub fn read_range(dir: &std::path::Path, fork: &str, tip: &str, max_lines: u64) -> Result<Vec<FileDiff>, String> {
    let mut files = committed(dir, &[fork, tip], max_lines)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// `git diff <revisions>` in `dir`, file by file, a file changing more than `max_lines` lines only
/// counted: left out of the diff, so it never loads whole.
fn committed(dir: &std::path::Path, revisions: &[&str], max_lines: u64) -> Result<Vec<FileDiff>, String> {
    use crate::changes::{self, FileChange};
    use crate::git;
    let too_large = |file: &FileChange| file.added.unwrap_or(0) + file.removed.unwrap_or(0) > max_lines;
    let mut numstat = vec!["diff", "--numstat", "--no-renames"];
    numstat.extend(revisions);
    let counted = changes::parse_numstat(&git::run_untrimmed(dir, &numstat)?);
    let mut args = vec!["-c", "core.quotePath=false", "diff", "--no-color", "--no-ext-diff", "-M"];
    args.extend(revisions);
    args.extend(["--", "."]);
    let left_out: Vec<String> =
        counted.iter().filter(|file| too_large(file)).map(|file| format!(":(exclude,literal){}", file.path)).collect();
    args.extend(left_out.iter().map(String::as_str));
    let mut files = parse(&git::run_untrimmed(dir, &args)?);
    for file in counted.iter().filter(|file| too_large(file)) {
        files.push(large(&file.path, file.added.unwrap_or(0), file.removed.unwrap_or(0), Status::Modified));
    }
    Ok(files)
}

/// A file too large to show: its counts, as git said them.
fn large(path: &str, added: u64, removed: u64, status: Status) -> FileDiff {
    FileDiff {
        path: path.to_string(),
        status,
        binary: false,
        large: true,
        hunks: Vec::new(),
        counted: Some((added, removed)),
    }
}

/// A row of the diff pane (`atelier-review`): a file's header, what it says in place of its lines,
/// a hunk's `@@` line, a line of it, and the files' count at the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    File(usize),
    Said(usize),
    Hunk(usize, usize),
    Line(usize, usize, usize),
    Footer,
}

/// The pane's rows for `files`, each file's header then, while `open` says it is, its hunks line
/// by line, or what it says instead.
pub fn rows(files: &[&FileDiff], open: &dyn Fn(usize) -> bool) -> Vec<Row> {
    let mut rows = Vec::new();
    for (at, file) in files.iter().enumerate() {
        rows.push(Row::File(at));
        if !open(at) {
            continue;
        }
        if said(file).is_some() {
            rows.push(Row::Said(at));
            continue;
        }
        for (hunk_at, hunk) in file.hunks.iter().enumerate() {
            rows.push(Row::Hunk(at, hunk_at));
            rows.extend((0..hunk.lines.len()).map(|line| Row::Line(at, hunk_at, line)));
        }
    }
    rows.push(Row::Footer);
    rows
}

/// What a file says in place of its lines, when it has none to show.
pub fn said(file: &FileDiff) -> Option<String> {
    match () {
        _ if file.binary && crate::changes::is_picture(&file.path) => Some("an image: not shown".into()),
        _ if file.binary => Some("binary: not shown".into()),
        _ if file.large => Some("too many lines changed to show here".into()),
        _ => match (&file.status, file.hunks.is_empty()) {
            (Status::Renamed(from), true) => Some(format!("renamed from {from}, its lines unchanged")),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/src/new_task.rs b/src/new_task.rs
index 1111111..2222222 100644
--- a/src/new_task.rs
+++ b/src/new_task.rs
@@ -3,4 +3,5 @@ fn sheet() {
 three
-four
+4
+four and a half
 five
 six
@@ -20,2 +21,3 @@ impl NewTask {
 twenty
+twenty and a bit
 twenty-one
diff --git a/logo.png b/logo.png
new file mode 100644
index 0000000..3333333
Binary files /dev/null and b/logo.png differ
diff --git a/old name.rs b/new name.rs
similarity index 90%
rename from old name.rs
rename to new name.rs
index 4444444..5555555 100644
--- a/old name.rs\t
+++ b/new name.rs\t
@@ -1 +1 @@
-a
\\ No newline at end of file
+b
\\ No newline at end of file
diff --git a/gone.rs b/gone.rs
deleted file mode 100644
index 6666666..0000000
--- a/gone.rs
+++ /dev/null
@@ -1,2 +0,0 @@
-x
-y
";

    fn line(kind: Kind, old: Option<u32>, new: Option<u32>, text: &str) -> Line {
        Line { kind, old, new, text: text.into() }
    }

    #[test]
    fn a_diff_is_read_file_by_file_each_line_numbered_on_its_sides() {
        let files = parse(DIFF);
        let said: Vec<(&str, &Status, bool, (u64, u64))> =
            files.iter().map(|file| (file.path.as_str(), &file.status, file.binary, file.counts())).collect();
        assert_eq!(
            said,
            [
                ("src/new_task.rs", &Status::Modified, false, (3, 1)),
                ("logo.png", &Status::Added, true, (0, 0)),
                ("new name.rs", &Status::Renamed("old name.rs".into()), false, (1, 1)),
                ("gone.rs", &Status::Deleted, false, (0, 2)),
            ]
        );
        let first = &files[0].hunks[0];
        assert_eq!((first.old_start, first.old_len, first.new_start, first.new_len), (3, 4, 3, 5));
        assert_eq!(
            first.lines,
            [
                line(Kind::Context, Some(3), Some(3), "three"),
                line(Kind::Removed, Some(4), None, "four"),
                line(Kind::Added, None, Some(4), "4"),
                line(Kind::Added, None, Some(5), "four and a half"),
                line(Kind::Context, Some(5), Some(6), "five"),
                line(Kind::Context, Some(6), Some(7), "six"),
            ]
        );
        assert_eq!(files[2].hunks[0].lines.len(), 2, "git's no-newline notes are not lines");
        assert!(parse("not a diff\n").is_empty());
    }

    #[test]
    fn a_new_file_never_added_is_every_line_added() {
        let file = wholly_added("src/new.rs", "one\ntwo");
        assert_eq!((file.path.as_str(), &file.status, file.counts()), ("src/new.rs", &Status::Added, (2, 0)));
        assert_eq!(file.hunks[0].lines[1], line(Kind::Added, None, Some(2), "two"));
        assert!(wholly_added("empty", "").hunks.is_empty());
    }

    #[test]
    fn a_hunk_keeps_the_section_git_names_it_in() {
        let files = parse(DIFF);
        let sections: Vec<&str> = files[0].hunks.iter().map(|hunk| hunk.section.as_str()).collect();
        assert_eq!(sections, ["fn sheet() {", "impl NewTask {"]);
        assert_eq!(files[2].hunks[0].section, "", "none named");
    }

    #[test]
    fn the_pane_shows_each_file_s_header_then_its_hunks_while_it_is_open() {
        let files = parse(DIFF);
        let files: Vec<&FileDiff> = files.iter().collect();
        let rows = rows(&files, &|file| file != 2);
        assert_eq!(
            rows,
            [
                Row::File(0),
                Row::Hunk(0, 0),
                Row::Line(0, 0, 0),
                Row::Line(0, 0, 1),
                Row::Line(0, 0, 2),
                Row::Line(0, 0, 3),
                Row::Line(0, 0, 4),
                Row::Line(0, 0, 5),
                Row::Hunk(0, 1),
                Row::Line(0, 1, 0),
                Row::Line(0, 1, 1),
                Row::Line(0, 1, 2),
                Row::File(1),
                Row::Said(1),
                Row::File(2),
                Row::File(3),
                Row::Hunk(3, 0),
                Row::Line(3, 0, 0),
                Row::Line(3, 0, 1),
                Row::Footer,
            ],
            "a folded file is its header; a binary one says so"
        );
    }
}
