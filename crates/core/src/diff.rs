//! A task's changes, line by line (M5.8, `docs/plans/calm-board-sign-off-diff.md`,
//! `mockups/atelier-diff-all.html`, `atelier-diff-split.html`): `git diff` text read into files,
//! hunks and lines with both line numbers; the unchanged lines between hunks folded and counted;
//! and the rows the view draws, unified or split. Pure: `read` runs git, off the UI thread.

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

/// A run of lines around a change, as git cuts them (`@@ -58,7 +58,12 @@`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_len: u32,
    pub new_start: u32,
    pub new_len: u32,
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
    /// How many lines the file has now, when read: the fold after its last hunk needs it.
    pub new_lines: Option<u32>,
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
                new_lines: None,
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

/// `-58,7 +58,12 @@ …`: where a hunk starts and how long it is on each side (a length left out is 1).
fn hunk_header(header: &str) -> Option<Hunk> {
    let mut sides = header.split(' ');
    let side = |text: Option<&str>, sign: char| -> Option<(u32, u32)> {
        let text = text?.strip_prefix(sign)?;
        let (start, len) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, len.parse().ok()?))
    };
    let (old_start, old_len) = side(sides.next(), '-')?;
    let (new_start, new_len) = side(sides.next(), '+')?;
    Some(Hunk { old_start, old_len, new_start, new_len, lines: Vec::new() })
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
        false => vec![Hunk { old_start: 0, old_len: 0, new_start: 1, new_len, lines }],
    };
    FileDiff {
        path: path.to_string(),
        status: Status::Added,
        binary: false,
        large: false,
        hunks,
        new_lines: Some(new_len),
        counted: None,
    }
}

/// The most lines a file may change and still be shown; past it, it is said as too large.
pub const MAX_LINES: u64 = 20_000;

/// What the worktree at `dir` changed since its branch left the default branch, file by file,
/// committed or not, new files never added included; a file changing more than `max_lines` lines
/// is only counted. Git, so off the UI thread.
pub fn read(dir: &std::path::Path, max_lines: u64) -> Result<Vec<FileDiff>, String> {
    use crate::changes::{self, FileChange};
    use crate::git;
    let (_, base) = changes::base(dir)?;
    let too_large = |file: &FileChange| file.added.unwrap_or(0) + file.removed.unwrap_or(0) > max_lines;
    let large = |path: &str, added: u64, removed: u64, status: Status| FileDiff {
        path: path.to_string(),
        status,
        binary: false,
        large: true,
        hunks: Vec::new(),
        new_lines: None,
        counted: Some((added, removed)),
    };
    // Counted first: a file too large to show is left out of the diff, so it never loads whole.
    let counted = changes::parse_numstat(&git::run_untrimmed(dir, &["diff", "--numstat", "--no-renames", &base])?);
    let mut args =
        vec!["-c", "core.quotePath=false", "diff", "--no-color", "--no-ext-diff", "-M", base.as_str(), "--", "."];
    let left_out: Vec<String> =
        counted.iter().filter(|file| too_large(file)).map(|file| format!(":(exclude,literal){}", file.path)).collect();
    args.extend(left_out.iter().map(String::as_str));
    let mut files = parse(&git::run_untrimmed(dir, &args)?);
    for file in counted.iter().filter(|file| too_large(file)) {
        files.push(large(&file.path, file.added.unwrap_or(0), file.removed.unwrap_or(0), Status::Modified));
    }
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
    // Each file's length now, for the fold after its last hunk.
    for file in files.iter_mut().filter(|file| file.new_lines.is_none() && !file.binary && !file.large) {
        if file.status != Status::Deleted {
            let lines = std::fs::File::open(dir.join(&file.path)).and_then(changes::added_lines).ok().flatten();
            file.new_lines = lines.map(|lines| lines as u32);
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// A row of the unified view: a line, or unchanged lines folded (`··· 57 unchanged lines`), from
/// where on each side they start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Fold { hidden: u32, old_from: u32, new_from: u32 },
    Line(Line),
}

/// A row of the split view: the old side and the new, either empty (the shorter of a change, or
/// a line only one side has), or a fold across both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SplitRow {
    Fold { hidden: u32, old_from: u32, new_from: u32 },
    Pair(Option<Line>, Option<Line>),
}

/// The unified rows of `file`, the unchanged lines before, between and after its hunks folded (the
/// fold after the last only when its length is known).
pub fn rows(file: &FileDiff) -> Vec<Row> {
    let mut rows = Vec::new();
    for gap_or_hunk in walk(file) {
        match gap_or_hunk {
            Walk::Fold { hidden, old_from, new_from } => rows.push(Row::Fold { hidden, old_from, new_from }),
            Walk::Hunk(hunk) => rows.extend(hunk.lines.iter().cloned().map(Row::Line)),
        }
    }
    rows
}

/// The split rows of `file`: unchanged lines on both sides, a run of removals beside the additions
/// after it, the shorter side empty; folds as in `rows`.
pub fn split_rows(file: &FileDiff) -> Vec<SplitRow> {
    let mut rows = Vec::new();
    for gap_or_hunk in walk(file) {
        let hunk = match gap_or_hunk {
            Walk::Fold { hidden, old_from, new_from } => {
                rows.push(SplitRow::Fold { hidden, old_from, new_from });
                continue;
            }
            Walk::Hunk(hunk) => hunk,
        };
        // A change's removals, then its additions: paired in order, the shorter side empty.
        let (mut removed, mut added): (Vec<Line>, Vec<Line>) = (Vec::new(), Vec::new());
        let flush = |rows: &mut Vec<SplitRow>, removed: &mut Vec<Line>, added: &mut Vec<Line>| {
            let longest = removed.len().max(added.len());
            let (mut old, mut new) = (removed.drain(..), added.drain(..));
            for _ in 0..longest {
                rows.push(SplitRow::Pair(old.next(), new.next()));
            }
        };
        for line in &hunk.lines {
            match line.kind {
                Kind::Removed if !added.is_empty() => {
                    flush(&mut rows, &mut removed, &mut added);
                    removed.push(line.clone());
                }
                Kind::Removed => removed.push(line.clone()),
                Kind::Added => added.push(line.clone()),
                Kind::Context => {
                    flush(&mut rows, &mut removed, &mut added);
                    rows.push(SplitRow::Pair(Some(line.clone()), Some(line.clone())));
                }
            }
        }
        flush(&mut rows, &mut removed, &mut added);
    }
    rows
}

/// A file's hunks in order, with the unchanged lines before, between and after them as folds.
enum Walk<'a> {
    Fold { hidden: u32, old_from: u32, new_from: u32 },
    Hunk(&'a Hunk),
}

fn walk(file: &FileDiff) -> Vec<Walk<'_>> {
    let mut walked = Vec::new();
    // Where the unchanged lines not yet shown start, on each side.
    let (mut old_from, mut new_from) = (1u32, 1u32);
    for hunk in &file.hunks {
        let hidden = first(hunk.old_start, hunk.old_len).saturating_sub(old_from);
        if hidden > 0 {
            walked.push(Walk::Fold { hidden, old_from, new_from });
        }
        walked.push(Walk::Hunk(hunk));
        old_from = first(hunk.old_start, hunk.old_len) + hunk.old_len;
        new_from = first(hunk.new_start, hunk.new_len) + hunk.new_len;
    }
    if let Some(total) = file.new_lines.filter(|_| !file.hunks.is_empty()) {
        let hidden = (total + 1).saturating_sub(new_from);
        if hidden > 0 {
            walked.push(Walk::Fold { hidden, old_from, new_from });
        }
    }
    walked
}

/// What the changes view lays out, top to bottom: each file's card (its header, then its rows or
/// what it says instead), a gap between cards. `file` indexes the files given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Header(usize),
    Line(usize, Row),
    Pair(usize, SplitRow),
    /// What a file says in place of its lines: `an image: not shown`.
    Said(usize, String),
    Gap,
}

/// The items for `files`, unified or `split`, every file or `only` one; a fold `opened` (by its
/// file and where it starts on the new side) shows its lines, read from the file as it is now.
pub fn items(
    files: &[FileDiff],
    split: bool,
    only: Option<usize>,
    opened: &dyn Fn(usize, u32) -> Option<std::sync::Arc<Vec<String>>>,
) -> Vec<Item> {
    let shown: Vec<usize> = match only {
        Some(one) => (one < files.len()).then_some(one).into_iter().collect(),
        None => (0..files.len()).collect(),
    };
    let mut items = Vec::new();
    for (n, at) in shown.into_iter().enumerate() {
        let file = &files[at];
        if n > 0 {
            items.push(Item::Gap);
        }
        items.push(Item::Header(at));
        if let Some(words) = said(file) {
            items.push(Item::Said(at, words));
            continue;
        }
        // A fold opened: its unchanged lines, numbered on both sides, from the file now.
        let unfolded = |hidden: u32, old_from: u32, new_from: u32| -> Option<Vec<Line>> {
            let text = opened(at, new_from)?;
            let line = |k: u32| Line {
                kind: Kind::Context,
                old: Some(old_from + k),
                new: Some(new_from + k),
                text: text.get((new_from + k - 1) as usize).cloned().unwrap_or_default(),
            };
            Some((0..hidden).map(line).collect())
        };
        if split {
            for row in split_rows(file) {
                match row {
                    SplitRow::Fold { hidden, old_from, new_from } => match unfolded(hidden, old_from, new_from) {
                        Some(lines) => items.extend(
                            lines
                                .into_iter()
                                .map(|line| Item::Pair(at, SplitRow::Pair(Some(line.clone()), Some(line)))),
                        ),
                        None => items.push(Item::Pair(at, row)),
                    },
                    row => items.push(Item::Pair(at, row)),
                }
            }
        } else {
            for row in rows(file) {
                match row {
                    Row::Fold { hidden, old_from, new_from } => match unfolded(hidden, old_from, new_from) {
                        Some(lines) => items.extend(lines.into_iter().map(|line| Item::Line(at, Row::Line(line)))),
                        None => items.push(Item::Line(at, row)),
                    },
                    row => items.push(Item::Line(at, row)),
                }
            }
        }
    }
    items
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

/// Where each file's card starts among `items`, and where each change does (a run of added or
/// removed lines): where ↑ ↓ and n p go.
pub fn starts(items: &[Item]) -> (Vec<usize>, Vec<usize>) {
    let changed = |item: &Item| match item {
        Item::Line(_, Row::Line(line)) => line.kind != Kind::Context,
        Item::Pair(_, SplitRow::Pair(old, new)) => {
            [old, new].iter().any(|side| side.as_ref().is_some_and(|line| line.kind != Kind::Context))
        }
        _ => false,
    };
    let cards = items.iter().enumerate().filter(|(_, item)| matches!(item, Item::Header(_))).map(|(at, _)| at);
    let changes = (0..items.len()).filter(|&at| changed(&items[at]) && (at == 0 || !changed(&items[at - 1])));
    (cards.collect(), changes.collect())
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
    fn unchanged_lines_are_folded_before_between_and_after_hunks() {
        let mut file = parse(DIFF).remove(0);
        file.new_lines = Some(30);
        let rows = rows(&file);
        let folds: Vec<&Row> = rows.iter().filter(|row| matches!(row, Row::Fold { .. })).collect();
        assert_eq!(
            folds,
            [
                &Row::Fold { hidden: 2, old_from: 1, new_from: 1 },
                &Row::Fold { hidden: 13, old_from: 7, new_from: 8 },
                &Row::Fold { hidden: 7, old_from: 22, new_from: 24 },
            ],
            "the 2 before, the 13 between, the 7 after (30 lines now)"
        );
        assert_eq!(rows.len(), 3 + 6 + 3);
        file.new_lines = None;
        assert!(!matches!(super::rows(&file).last(), Some(Row::Fold { .. })), "the length unknown: no fold after");
        let mut deleted = parse(DIFF).remove(3);
        deleted.new_lines = Some(0);
        assert!(!super::rows(&deleted).iter().any(|row| matches!(row, Row::Fold { .. })), "nothing hidden");
    }

    #[test]
    fn the_view_lays_out_each_file_s_card_one_or_all_unified_or_split() {
        let files = parse(DIFF);
        let none = |_: usize, _: u32| None;
        let all = items(&files, false, None, &none);
        assert_eq!(all[0], Item::Header(0));
        assert_eq!(all.iter().filter(|item| matches!(item, Item::Header(_))).count(), 4);
        assert_eq!(all.iter().filter(|item| **item == Item::Gap).count(), 3, "between cards");
        assert!(all.contains(&Item::Said(1, "an image: not shown".into())));
        let one = items(&files, true, Some(3), &none);
        assert_eq!(one[0], Item::Header(3));
        assert!(one[1..].iter().all(|item| matches!(item, Item::Pair(3, _))), "the one file, split");
        let (cards, changes) = starts(&all);
        assert_eq!(cards.len(), 4);
        assert_eq!(cards[0], 0);
        // new_task.rs's two changes, the rename's, the deletion's.
        assert_eq!(changes.len(), 4, "{changes:?}");
        assert!(matches!(all[changes[0]], Item::Line(0, Row::Line(Line { kind: Kind::Removed, .. }))));
    }

    #[test]
    fn a_fold_opened_shows_its_lines_from_the_file_as_it_is() {
        let mut files = vec![parse(DIFF).remove(0)];
        files[0].new_lines = Some(30);
        let text: std::sync::Arc<Vec<String>> = std::sync::Arc::new((1..=30).map(|n| format!("line {n}")).collect());
        let opened = |file: usize, new_from: u32| (file == 0 && new_from == 8).then(|| text.clone());
        let shown = items(&files, false, None, &opened);
        let lines: Vec<&Row> = shown
            .iter()
            .filter_map(|item| match item {
                Item::Line(0, row) => Some(row),
                _ => None,
            })
            .collect();
        assert!(lines.contains(&&Row::Line(Line {
            kind: Kind::Context,
            old: Some(7),
            new: Some(8),
            text: "line 8".into()
        })));
        assert!(!lines.iter().any(|row| matches!(row, Row::Fold { new_from: 8, .. })), "opened: no longer folded");
        assert!(lines.iter().any(|row| matches!(row, Row::Fold { new_from: 1, .. })), "the others still are");
        assert_eq!(said(&wholly_added("a.png", "")), None, "an empty file says nothing in place of lines");
    }

    #[test]
    fn split_rows_put_a_change_s_removals_beside_its_additions() {
        let file = &parse(DIFF)[0];
        let rows = split_rows(file);
        let pair = |old: Option<(u32, &str)>, new: Option<(u32, &str)>, kinds: (Kind, Kind)| {
            SplitRow::Pair(
                old.map(|(at, text)| {
                    line(kinds.0, Some(at), if kinds.0 == Kind::Context { new.map(|(n, _)| n) } else { None }, text)
                }),
                new.map(|(at, text)| {
                    line(kinds.1, if kinds.1 == Kind::Context { old.map(|(o, _)| o) } else { None }, Some(at), text)
                }),
            )
        };
        assert_eq!(rows[0], SplitRow::Fold { hidden: 2, old_from: 1, new_from: 1 });
        assert_eq!(rows[1], pair(Some((3, "three")), Some((3, "three")), (Kind::Context, Kind::Context)));
        assert_eq!(rows[2], pair(Some((4, "four")), Some((4, "4")), (Kind::Removed, Kind::Added)), "beside each other");
        assert_eq!(
            rows[3],
            pair(None, Some((5, "four and a half")), (Kind::Removed, Kind::Added)),
            "the shorter side empty"
        );
        assert_eq!(rows[4], pair(Some((5, "five")), Some((6, "five")), (Kind::Context, Kind::Context)));
        let deleted = split_rows(&parse(DIFF)[3]);
        assert_eq!(deleted[1], pair(Some((2, "y")), None, (Kind::Removed, Kind::Added)), "only the old side");
    }
}
