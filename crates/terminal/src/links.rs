//! What ⌘-click could open on a row (decisions.md §6 Space): the paths, URLs and task ids around a
//! column, read from the row's text alone. Which path exists is asked of the disk, and which task
//! is the vault's, by the caller, off the UI thread; here, only what the text could mean, most
//! likely first.

use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::screen::TextLine;

/// Words joined across single spaces at most, either side: `My Project Notes.md` is three.
pub const MAX_WORDS: usize = 4;

/// Something on a row that ⌘-click could open. `columns` are characters of the row's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub target: Target,
    /// The columns it covers, to underline (its `:line:col` included).
    pub columns: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Url(String),
    /// A path as written (`~/`, absolute, or relative to the pane's folder), and where in the file
    /// to open it.
    Path {
        path: String,
        line: Option<u32>,
        column: Option<u32>,
    },
}

/// The candidates around `column` (a char index into `row`), most likely first: a URL alone; else
/// a quoted path, a word with escaped spaces, then runs of words a single space apart, the most
/// words first. Bounded: at most a quoted, an escaped and ten runs.
pub fn candidates(row: &str, column: usize) -> Vec<Candidate> {
    let chars: Vec<char> = row.chars().collect();
    let words = words(&chars);
    let at = words.iter().position(|word| word.contains(&column));
    // A URL is what it says: one candidate, no joining, no disk.
    if let Some(at) = at {
        let word = trim(&chars, words[at].clone());
        if is_url(&chars[word.clone()]) {
            return vec![Candidate { target: Target::Url(chars[word.clone()].iter().collect()), columns: word }];
        }
    }
    let mut found: Vec<Candidate> = Vec::new();
    let mut offer = |range: Range<usize>| {
        if let Some(candidate) = path_at(&chars, range)
            && !found.iter().any(|known| known.target == candidate.target)
        {
            found.push(candidate);
        }
    };
    // Quoted, even on the space inside the quotes.
    if let Some(quoted) = quoted(&chars, column) {
        offer(quoted);
    }
    let Some(at) = at else { return found };
    // An escaped space, like quotes, says where a name starts and ends: ahead of any guess.
    if chars[words[at].clone()].windows(2).any(|pair| pair == ['\\', ' ']) {
        offer(words[at].clone());
    }
    // Runs of words a single space apart, holding the pointer's: the most words first, then the
    // leftmost. Two spaces end a run (`ls -l` columns).
    for count in (1..=MAX_WORDS).rev() {
        for first in at.saturating_sub(count - 1)..=at {
            let last = first + count - 1;
            if last >= words.len() || !(first..last).all(|i| words[i + 1].start == words[i].end + 1) {
                continue;
            }
            offer(words[first].start..words[last].end);
        }
    }
    found
}

/// What a path is on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
}

/// What ⌘-click opens: a folder (in Finder), a file (at a line), a URL (in the browser), or a task
/// (its space), by its id as the vault says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opens {
    Folder(PathBuf),
    File { path: PathBuf, line: Option<u32>, column: Option<u32> },
    Url(String),
    Task(String),
}

/// A link found on a line: what it opens, and the characters of the line it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub opens: Opens,
    pub chars: Range<usize>,
}

/// The link at character `index` of `line`, if any: an OSC 8 link the program printed; else the
/// first candidate that is a URL or a path that exists, as `kind_of` says (the disk: called off
/// the UI thread, a dozen times at most); else the first that names a task, as `task` says.
pub fn find(
    line: &TextLine,
    index: usize,
    folder: Option<&Path>,
    home: Option<&Path>,
    kind_of: impl Fn(&Path) -> Option<Kind>,
    task: impl Fn(&str) -> Option<String>,
) -> Option<Link> {
    if let Some((url, chars)) = line.link_at(index) {
        return open_url(url, &kind_of).map(|opens| Link { opens, chars });
    }
    find_in_text(&line.text, index, folder, home, kind_of, task)
}

/// The link at character `index` of plain `text` (a file's line, a preview's run), if any: as
/// `find` reads a terminal's row, without the links a program printed.
pub fn find_in_text(
    text: &str,
    index: usize,
    folder: Option<&Path>,
    home: Option<&Path>,
    kind_of: impl Fn(&Path) -> Option<Kind>,
    task: impl Fn(&str) -> Option<String>,
) -> Option<Link> {
    let candidates = candidates(text, index);
    let there = candidates.iter().find_map(|candidate| {
        let opens = match &candidate.target {
            Target::Url(url) => open_url(url, &kind_of)?,
            Target::Path { path, line, column } => opens_path(resolve(path, folder, home)?, *line, *column, &kind_of)?,
        };
        Some(Link { opens, chars: candidate.columns.clone() })
    });
    // A task only once no candidate is a path that is there: a path is what it says.
    there.or_else(|| {
        candidates.into_iter().find_map(|candidate| match candidate.target {
            Target::Path { path, line: None, column: None } => {
                Some(Link { opens: Opens::Task(task(&path)?), chars: candidate.columns })
            }
            _ => None,
        })
    })
}

/// Every link written in `text` that looks like one, for text read as a document (a markdown
/// preview), where no pointer says which word yet: a URL, a word that looks like a path (a `/`, an
/// extension, a leading `~`) or names a task and is there, looked for in `folders` in turn, else a
/// word that names a task.
pub fn all_in_text(
    text: &str,
    folders: &[Option<&Path>],
    home: Option<&Path>,
    kind_of: impl Fn(&Path) -> Option<Kind>,
    task: impl Fn(&str) -> Option<String>,
) -> Vec<Link> {
    let chars: Vec<char> = text.chars().collect();
    let mut links = Vec::new();
    for word in words(&chars) {
        let word = trim(&chars, word);
        if word.is_empty() {
            continue;
        }
        let written: String = chars[word.clone()].iter().collect();
        if is_url(&chars[word.clone()]) {
            links.extend(open_url(&written, &kind_of).map(|opens| Link { opens, chars: word }));
            continue;
        }
        // A task is asked of the disk too, as any word in a pane: a path there wins.
        let named = task(&written);
        if !looks_like_path(&written) && named.is_none() {
            continue;
        }
        let Some(Candidate { target: Target::Path { path, line, column }, columns }) = path_at(&chars, word) else {
            continue;
        };
        let opens =
            folders.iter().find_map(|folder| opens_path(resolve(&path, *folder, home)?, line, column, &kind_of));
        let opens = opens.or(named.map(Opens::Task));
        links.extend(opens.map(|opens| Link { opens, chars: columns }));
    }
    links
}

/// A word that reads as a path, not a word: a `/`, an extension, or a leading `~` (a line and
/// column after it, `:12:3`, aside).
fn looks_like_path(word: &str) -> bool {
    let path = word.split(':').next().unwrap_or(word);
    let extension = path.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty() && !extension.is_empty() && extension.chars().all(|c| c.is_ascii_alphanumeric())
    });
    path.starts_with('~') || path.contains('/') || extension
}

/// A URL opened: a file's as its path, wherever it came from, and only if it is there.
fn open_url(url: &str, kind_of: &impl Fn(&Path) -> Option<Kind>) -> Option<Opens> {
    match file_url(url) {
        Some(path) => opens_path(path, None, None, kind_of),
        None => Some(Opens::Url(url.to_string())),
    }
}

/// What a link's address opens (a markdown file's `[text](address)`): a URL, else a path (`~/`,
/// absolute, or under `folder`), if it is there; a `#place` in a file left out.
pub fn opens_address(
    address: &str,
    folder: Option<&Path>,
    home: Option<&Path>,
    kind_of: impl Fn(&Path) -> Option<Kind>,
) -> Option<Opens> {
    let address = address.trim();
    if is_url(&address.chars().collect::<Vec<_>>()) {
        return open_url(address, &kind_of);
    }
    let path = address.split('#').next().filter(|path| !path.is_empty())?;
    opens_path(resolve(path, folder, home)?, None, None, &kind_of)
}

/// What a path opens as, if it is there.
fn opens_path(
    path: PathBuf,
    line: Option<u32>,
    column: Option<u32>,
    kind_of: &impl Fn(&Path) -> Option<Kind>,
) -> Option<Opens> {
    match kind_of(&path)? {
        Kind::Folder => Some(Opens::Folder(path)),
        Kind::File => Some(Opens::File { path, line, column }),
    }
}

/// What a path is on this disk, if anything: a few microseconds of IO, never on the UI thread.
pub fn kind_on_disk(path: &Path) -> Option<Kind> {
    let metadata = std::fs::metadata(path).ok()?;
    Some(if metadata.is_dir() { Kind::Folder } else { Kind::File })
}

/// The file a `file://` URL names (an OSC 8 link's, often): this Mac's, whatever host it says.
pub fn file_url(url: &str) -> Option<PathBuf> {
    crate::marks::file_url_path(url.as_bytes())
}

/// The file a path names: `~` is `home`, a relative path is under `folder` (none without one,
/// never the app's own folder).
pub fn resolve(path: &str, folder: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    match path.strip_prefix('~') {
        Some("") => home.map(Path::to_path_buf),
        Some(rest) if rest.starts_with('/') => home.map(|home| home.join(&rest[1..])),
        _ if path.starts_with('/') => Some(PathBuf::from(path)),
        _ => folder.map(|folder| folder.join(path)),
    }
}

/// The words of a row: runs of non-space characters, a backslash-escaped space kept inside.
fn words(chars: &[char]) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut start = None;
    let mut i = 0;
    while i < chars.len() {
        let escaped_space = chars[i] == '\\' && chars.get(i + 1) == Some(&' ');
        if chars[i].is_whitespace() {
            if let Some(start) = start.take() {
                words.push(start..i);
            }
        } else if start.is_none() {
            start = Some(i);
        }
        i += if escaped_space { 2 } else { 1 };
    }
    if let Some(start) = start {
        words.push(start..chars.len());
    }
    words
}

/// What stands around a name and is not part of it.
const OPENING: &[char] = &['(', '[', '{', '<', '\'', '"', '`'];
const CLOSING: &[char] = &['.', ',', ';', ':', '!', '?', '\'', '"', '`', '>'];
const BRACKETS: &[(char, char)] = &[('(', ')'), ('[', ']'), ('{', '}')];

/// `range` without the punctuation around it; a closing bracket stays if it closes one inside.
fn trim(chars: &[char], range: Range<usize>) -> Range<usize> {
    let (mut start, mut end) = (range.start, range.end);
    loop {
        let before = (start, end);
        while start < end && OPENING.contains(&chars[start]) {
            start += 1;
        }
        while start < end && CLOSING.contains(&chars[end - 1]) {
            end -= 1;
        }
        if start < end
            && let Some(&(open, close)) = BRACKETS.iter().find(|(_, close)| *close == chars[end - 1])
        {
            let inside = &chars[start..end];
            let count = |c: char| inside.iter().filter(|&&x| x == c).count();
            if count(close) > count(open) {
                end -= 1;
            }
        }
        if (start, end) == before {
            return start..end;
        }
    }
}

/// Whether the text is a URL: a scheme (a letter, then letters, digits, `+`, `-`, `.`) and `://`.
fn is_url(chars: &[char]) -> bool {
    let text: String = chars.iter().collect();
    let Some((scheme, rest)) = text.split_once("://") else { return false };
    let mut scheme = scheme.chars();
    scheme.next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        && !rest.is_empty()
}

/// The quoted text holding `column`, if any: between a pair of the same quote on the row.
fn quoted(chars: &[char], column: usize) -> Option<Range<usize>> {
    for quote in ['\'', '"', '`'] {
        let mut open = None;
        for (i, &c) in chars.iter().enumerate() {
            if c != quote {
                continue;
            }
            match open.take() {
                None => open = Some(i),
                Some(start) if start < column && column < i && i > start + 1 => return Some(start + 1..i),
                Some(_) => {}
            }
        }
    }
    None
}

/// A path in `range` once trimmed, with its `:line:col` (`grep`'s `:line:` too), the escapes of
/// its spaces undone.
fn path_at(chars: &[char], range: Range<usize>) -> Option<Candidate> {
    let range = trim(chars, range);
    let text: String = chars[range.clone()].iter().collect();
    let mut parts = text.split(':');
    let path = parts.next().filter(|path| !path.is_empty())?;
    fn number(part: Option<&str>) -> Option<&str> {
        part.filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    }
    let line = number(parts.next());
    let column = line.and_then(|_| number(parts.next()));
    let place = [line, column].into_iter().flatten().map(|n| n.chars().count() + 1).sum::<usize>();
    let path_len = path.chars().count();
    let target = Target::Path {
        path: path.replace("\\ ", " "),
        line: line.and_then(|n| n.parse().ok()),
        column: column.and_then(|n| n.parse().ok()),
    };
    Some(Candidate { target, columns: range.start..range.start + path_len + place })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_link_written_in_a_document_s_text_is_found() {
        // As the disk answers: a folder with its trailing `/` or not.
        let there = |path: &Path| match path.to_str().map(|path| path.trim_end_matches('/')) {
            Some("/notes/docs/plan.md") | Some("/repo/src/lib.rs") | Some("/notes/README") => Some(Kind::File),
            Some("/notes/docs") => Some(Kind::Folder),
            _ => None,
        };
        let folders = [Some(Path::new("/notes")), Some(Path::new("/repo"))];
        let text = "See docs/plan.md, (src/lib.rs:12) and https://a.b/c; docs/ e.g. gone.md README the";
        let found: Vec<(String, Range<usize>)> = all_in_text(text, &folders, None, there, no_task)
            .into_iter()
            .map(|link| (text.chars().skip(link.chars.start).take(link.chars.len()).collect(), link.chars))
            .collect();
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["docs/plan.md", "src/lib.rs:12", "https://a.b/c", "docs/"], "{found:?}");
        let line = all_in_text("at src/lib.rs:12", &folders, None, there, no_task);
        assert_eq!(line[0].opens, Opens::File { path: "/repo/src/lib.rs".into(), line: Some(12), column: None });
        // README is there, but a word with no `/` and no extension is read as a word.
    }

    #[test]
    fn a_link_is_found_in_plain_text_and_an_address_opens() {
        let there = |path: &Path| (path == Path::new("/notes/docs/plan.md")).then_some(Kind::File);
        let folder = Some(Path::new("/notes"));
        let text = "see docs/plan.md or https://whimsical.com/learn";
        let link = find_in_text(text, 6, folder, None, there, no_task).expect("the path");
        assert_eq!(link.opens, Opens::File { path: "/notes/docs/plan.md".into(), line: None, column: None });
        assert_eq!(link.chars, 4..16);
        let url = find_in_text(text, 30, folder, None, there, no_task).expect("the URL");
        assert_eq!(url.opens, Opens::Url("https://whimsical.com/learn".into()));
        assert_eq!(find_in_text(text, 1, folder, None, there, no_task), None, "a word that is no path");
        assert_eq!(
            opens_address("https://whimsical.com", folder, None, there),
            Some(Opens::Url("https://whimsical.com".into()))
        );
        assert_eq!(
            opens_address("docs/plan.md#spec", folder, None, there),
            Some(Opens::File { path: "/notes/docs/plan.md".into(), line: None, column: None }),
            "under its file's folder, its place left out"
        );
        assert_eq!(opens_address("missing.md", folder, None, there), None, "not there: nothing");
    }

    /// A vault with no task.
    fn no_task(_: &str) -> Option<String> {
        None
    }

    /// A vault with `fix-auth` (on board `atelier`) and `crates`.
    fn tasks(written: &str) -> Option<String> {
        match written {
            "fix-auth" | "atelier/fix-auth" | "task/fix-auth" => Some("fix-auth".into()),
            "crates" => Some("crates".into()),
            _ => None,
        }
    }

    #[test]
    fn a_task_named_on_a_row_is_a_link_after_any_path() {
        let folder = Some(Path::new("/w"));
        let task = |row: &str, pointer: &str, there: &[&str]| {
            let at = pointer.find('^').expect("a ^ marks the column");
            find_in_text(row, at, folder, None, disk(there, &[]), tasks)
        };
        let fix_auth = |chars: Range<usize>| Some(Link { opens: Opens::Task("fix-auth".into()), chars });
        assert_eq!(task("moved atelier/fix-auth to review", "        ^", &[]), fix_auth(6..22));
        assert_eq!(task("on task/fix-auth", "   ^", &[]), fix_auth(3..16));
        assert_eq!(task("see fix-auth.", "    ^", &[]), fix_auth(4..12), "its trailing `.` left out");
        assert_eq!(task("(fix-auth): done", " ^", &[]), fix_auth(1..9));
        assert_eq!(task("fix-auth: done", "^", &[]), fix_auth(0..8));
        assert_eq!(task("open `atelier/fix-auth` now", "       ^", &[]), fix_auth(6..22));
        assert_eq!(task("see staff here", "    ^", &[]), None, "a word that is no task");
        let folder_first = task("ls crates", "   ^", &["/w/crates"]).map(|link| link.opens);
        assert_eq!(folder_first, Some(Opens::Folder("/w/crates".into())), "a path that is there wins");
        let url = task("https://fix-auth", "^", &[]).map(|link| link.opens);
        assert_eq!(url, Some(Opens::Url("https://fix-auth".into())), "a URL first");
        assert_eq!(task("at fix-auth:12", "   ^", &[]), None, "a place in a file is no task");
    }

    #[test]
    fn every_task_named_in_a_document_s_text_is_found() {
        let there = |path: &Path| (path == Path::new("/notes/crates")).then_some(Kind::Folder);
        let text = "After `atelier/fix-auth`, see crates and fix-auth. Not staff.";
        let found: Vec<(Opens, Range<usize>)> = all_in_text(text, &[Some(Path::new("/notes"))], None, there, tasks)
            .into_iter()
            .map(|link| (link.opens, link.chars))
            .collect();
        assert_eq!(
            found,
            [
                (Opens::Task("fix-auth".into()), 7..23),
                (Opens::Folder("/notes/crates".into()), 30..36),
                (Opens::Task("fix-auth".into()), 41..49),
            ]
        );
    }

    fn path(path: &str, line: Option<u32>, column: Option<u32>) -> Target {
        Target::Path { path: path.into(), line, column }
    }

    /// The candidates under the first `^` of `pointer`, drawn under `row`.
    fn at(row: &str, pointer: &str) -> Vec<Candidate> {
        candidates(row, pointer.find('^').expect("a ^ marks the column"))
    }

    fn targets(row: &str, pointer: &str) -> Vec<Target> {
        at(row, pointer).into_iter().map(|c| c.target).collect()
    }

    /// Whether `target` is among the candidates: the disk check takes the first that exists, so
    /// longer runs of words ahead of it (`3 17:41 crates`) cost a look, not a wrong answer.
    fn offers(row: &str, pointer: &str, target: Target) -> bool {
        targets(row, pointer).contains(&target)
    }

    #[test]
    fn a_name_in_a_listing_is_a_candidate_and_so_is_any_word() {
        let row = "drwxr-xr-x  3 me  staff   96 Dec  3 17:41 crates";
        let found = at(row, "                                          ^");
        assert!(found.contains(&Candidate { target: path("crates", None, None), columns: 42..48 }), "{found:?}");
        // `staff` is offered too; it is the disk that says no.
        assert!(offers(row, "                  ^", path("staff", None, None)));
        assert!(at(row, "           ^").is_empty(), "between words, nothing");
    }

    #[test]
    fn a_compiler_s_place_opens_at_its_line_and_column() {
        let row = "  --> crates/app/src/main.rs:42:5";
        let found = at(row, "             ^");
        let place = Candidate { target: path("crates/app/src/main.rs", Some(42), Some(5)), columns: 6..33 };
        assert!(found.contains(&place), "the place underlined whole: {found:?}");
        assert!(offers("src/lib.rs:10:fn main() {", "^", path("src/lib.rs", Some(10), None)), "grep");
        assert!(offers("at src/lib.rs:12,", "   ^", path("src/lib.rs", Some(12), None)));
    }

    #[test]
    fn punctuation_around_a_path_is_not_part_of_it() {
        assert!(offers("see src/lib.rs.", "     ^", path("src/lib.rs", None, None)));
        assert!(offers("(src/lib.rs)", " ^", path("src/lib.rs", None, None)));
        assert_eq!(targets("wrote `out/a.txt`;", "       ^")[0], path("out/a.txt", None, None), "quoted first");
        assert!(offers("dir/ is here", "^", path("dir/", None, None)), "a folder's slash stays");
        assert!(!offers("see src/lib.rs.", "     ^", path("src/lib.rs.", None, None)));
    }

    #[test]
    fn a_name_with_spaces_is_found_quoted_escaped_or_by_joining_words() {
        assert_eq!(targets("cp 'My File.txt' x", "       ^")[0], path("My File.txt", None, None));
        assert_eq!(targets("open \"a b/c\"", "       ^")[0], path("a b/c", None, None));
        assert_eq!(targets("vim My\\ File.txt", "        ^")[0], path("My File.txt", None, None));
        let joined = targets("Notes  My Project Plan.md  x", "          ^");
        assert_eq!(
            joined,
            [
                path("My Project Plan.md", None, None),
                path("My Project", None, None),
                path("Project Plan.md", None, None),
                path("Project", None, None),
            ],
            "longest first, every run holding the pointer, never across two spaces"
        );
    }

    #[test]
    fn a_url_is_one_candidate_with_its_balanced_parentheses() {
        let found = at("open https://example.com/a_(b). now", "         ^");
        assert_eq!(found, [Candidate { target: Target::Url("https://example.com/a_(b)".into()), columns: 5..30 }]);
        assert_eq!(targets("(see https://x.org/y)", "      ^"), [Target::Url("https://x.org/y".into())]);
        assert_eq!(targets("file:///tmp/a", "^"), [Target::Url("file:///tmp/a".into())]);
    }

    #[test]
    fn columns_are_characters_not_bytes() {
        let row = "\u{e9}t\u{e9} caf\u{e9}.txt";
        let cafe = Candidate { target: path("caf\u{e9}.txt", None, None), columns: 4..12 };
        assert!(candidates(row, 6).contains(&cafe));
    }

    #[test]
    fn a_long_row_offers_a_bounded_number_of_candidates() {
        let row = "a ".repeat(10_000);
        assert!(candidates(&row, 10_000).len() <= MAX_WORDS * MAX_WORDS);
    }

    /// A line of plain text, one cell per character on line 0, `links` covering char ranges.
    fn line(text: &str, links: &[(&str, Range<usize>)]) -> TextLine {
        let cells = (0..text.chars().count())
            .map(|column| crate::screen::TextCell {
                line: 0,
                column,
                width: 1,
                link: links.iter().position(|(_, range)| range.contains(&column)),
            })
            .collect();
        TextLine { text: text.into(), cells, links: links.iter().map(|(url, _)| url.to_string()).collect() }
    }

    /// A disk holding `folders` and `files`, by full path.
    fn disk<'a>(folders: &'a [&'a str], files: &'a [&'a str]) -> impl Fn(&Path) -> Option<Kind> + 'a {
        move |path: &Path| {
            let path = path.to_str()?;
            if folders.contains(&path) {
                Some(Kind::Folder)
            } else if files.contains(&path) {
                Some(Kind::File)
            } else {
                None
            }
        }
    }

    #[test]
    fn the_first_candidate_that_exists_is_the_link() {
        let (folder, home) = (Some(Path::new("/w")), Some(Path::new("/Users/me")));
        let ls = line("drwxr-xr-x  3 me  staff   96 Dec  3 17:41 crates", &[]);
        let crates = find(&ls, 44, folder, home, disk(&["/w/crates"], &[]), no_task);
        assert_eq!(crates, Some(Link { opens: Opens::Folder("/w/crates".into()), chars: 42..48 }));
        assert_eq!(find(&ls, 19, folder, home, disk(&["/w/crates"], &[]), no_task), None, "`staff` is not there");

        let error = line("  --> src/main.rs:42:5", &[]);
        let opens = find(&error, 8, folder, home, disk(&[], &["/w/src/main.rs"]), no_task).map(|link| link.opens);
        assert_eq!(opens, Some(Opens::File { path: "/w/src/main.rs".into(), line: Some(42), column: Some(5) }));

        let spaced = line("My Project Plan.md", &[]);
        let both = disk(&[], &["/w/Project", "/w/My Project Plan.md"]);
        assert_eq!(
            find(&spaced, 5, folder, home, both, no_task).map(|link| link.chars),
            Some(0..18),
            "the longest there"
        );
    }

    #[test]
    fn a_url_needs_no_disk_and_a_program_s_link_comes_first() {
        let (folder, home) = (Some(Path::new("/w")), None);
        let url = line("see https://e.com/a now", &[]);
        let opens = find(&url, 6, folder, home, disk(&[], &[]), no_task).map(|link| link.opens);
        assert_eq!(opens, Some(Opens::Url("https://e.com/a".into())));

        let printed = line("build log", &[("https://ci.example/run/7", 0..5)]);
        let link = find(&printed, 2, folder, home, disk(&[], &["/w/build"]), no_task);
        assert_eq!(link, Some(Link { opens: Opens::Url("https://ci.example/run/7".into()), chars: 0..5 }));

        let file = line("notes", &[("file:///tmp/my%20notes.md", 0..5)]);
        let opens = find(&file, 1, folder, home, disk(&[], &["/tmp/my notes.md"]), no_task).map(|link| link.opens);
        assert_eq!(opens, Some(Opens::File { path: "/tmp/my notes.md".into(), line: None, column: None }));
        assert_eq!(find(&file, 1, folder, home, disk(&[], &[]), no_task), None, "a file link to nothing is no link");
    }

    #[test]
    fn a_file_url_names_a_file_on_this_mac() {
        assert_eq!(file_url("file:///Users/me/my%20notes.md"), Some("/Users/me/my notes.md".into()));
        assert_eq!(file_url("file://mac.local/tmp/a"), Some("/tmp/a".into()), "the host is this Mac");
        assert_eq!(file_url("https://e.com/a"), None);
        assert_eq!(file_url("file://"), None);
    }

    #[test]
    fn a_path_resolves_against_the_pane_s_folder_and_home() {
        let (folder, home) = (Some(Path::new("/w/task")), Some(Path::new("/Users/me")));
        assert_eq!(resolve("src/a.rs", folder, home), Some("/w/task/src/a.rs".into()));
        assert_eq!(resolve("/etc/hosts", folder, home), Some("/etc/hosts".into()));
        assert_eq!(resolve("~/notes", folder, home), Some("/Users/me/notes".into()));
        assert_eq!(resolve("~", folder, home), Some("/Users/me".into()));
        assert_eq!(resolve("~/x", folder, None), None);
        assert_eq!(resolve("~bob/x", folder, home), Some("/w/task/~bob/x".into()), "another's home is not followed");
        assert_eq!(resolve("src/a.rs", None, home), None, "no folder, no relative path");
        assert_eq!(resolve("/etc/hosts", None, home), Some("/etc/hosts".into()));
    }
}
