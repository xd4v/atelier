//! What ⌘-click could open on a row (decisions.md §6 Space): the paths and URLs around a column,
//! read from the row's text alone. Which path exists is asked of the disk elsewhere, off the UI
//! thread; here, only what the text could mean, most likely first.

use std::ops::Range;
use std::path::{Path, PathBuf};

/// Words joined across single spaces at most, either side: `My Project Notes.md` is three.
pub const MAX_WORDS: usize = 4;

/// Something on a row that ⌘-click could open.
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

/// The file a `file://` URL names (an OSC 8 link's, often): this Mac's, whatever host it says.
pub fn file_url(url: &str) -> Option<PathBuf> {
    crate::marks::file_url_path(url.as_bytes())
}

/// The file a path names: `~` is `home`, a relative path is under `folder`.
pub fn resolve(path: &str, folder: &Path, home: Option<&Path>) -> Option<PathBuf> {
    match path.strip_prefix('~') {
        Some("") => home.map(Path::to_path_buf),
        Some(rest) if rest.starts_with('/') => home.map(|home| home.join(&rest[1..])),
        _ => Some(folder.join(path)),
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

    #[test]
    fn a_file_url_names_a_file_on_this_mac() {
        assert_eq!(file_url("file:///Users/me/my%20notes.md"), Some("/Users/me/my notes.md".into()));
        assert_eq!(file_url("file://mac.local/tmp/a"), Some("/tmp/a".into()), "the host is this Mac");
        assert_eq!(file_url("https://e.com/a"), None);
        assert_eq!(file_url("file://"), None);
    }

    #[test]
    fn a_path_resolves_against_the_pane_s_folder_and_home() {
        let (folder, home) = (Path::new("/w/task"), Some(Path::new("/Users/me")));
        assert_eq!(resolve("src/a.rs", folder, home), Some("/w/task/src/a.rs".into()));
        assert_eq!(resolve("/etc/hosts", folder, home), Some("/etc/hosts".into()));
        assert_eq!(resolve("~/notes", folder, home), Some("/Users/me/notes".into()));
        assert_eq!(resolve("~", folder, home), Some("/Users/me".into()));
        assert_eq!(resolve("~/x", folder, None), None);
        assert_eq!(resolve("~bob/x", folder, home), Some("/w/task/~bob/x".into()), "another's home is not followed");
    }
}
