//! Syntax colour for the files Atelier asks you to edit: YAML (`board.yml`, `repos.yml`) and
//! markdown (task files, any `.md`), decisions.md §16 and `atelier-file-reader-syntax`. Our own
//! small readers, no grammar: each reads one line at a time, given the little a line cannot know
//! alone (inside a fenced block, a block scalar, a comment), so an edit reads again only the
//! lines it touched, and those after while what they start in changed.

pub(crate) mod markdown;
mod yaml;

use std::ops::Range;

pub use markdown::{Markdown, markdown};
pub use yaml::{Yaml, yaml};

/// What a stretch of a line is, so it is drawn as such. Text a reader says nothing of is drawn as
/// any text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The marks of the syntax: YAML's `:`, `-`, brackets, block indicators, anchors and tags;
    /// markdown's `#`, `**`, backticks, fences, a link's address; and a front matter.
    Mark,
    /// `# a comment` in YAML, `<!-- a comment -->` in markdown.
    Comment,
    /// A YAML key.
    Key,
    /// A YAML value written plain, a block scalar's lines.
    Value,
    /// Text taken literally: a quoted string, inline code, a fenced block's lines.
    Literal,
    /// A markdown heading's text.
    Heading,
    /// `**strong**`'s text.
    Strong,
    /// `*emphasis*`'s text.
    Emphasis,
    /// A link's text: something ⌘-click opens.
    Link,
}

/// The longest file coloured: reading one whole is a few milliseconds per 10,000 lines, on the UI
/// thread as it opens, so a longer one shows without colour and still opens at once.
pub const MAX_LINES: usize = 20_000;

/// A stretch of a line, by its bytes, and what it is.
pub type Token = (Range<usize>, Kind);

/// The line without its line break, which no token covers.
fn bare(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

fn space(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// Past the spaces from `at`, up to `end`.
fn skip_spaces(b: &[u8], mut at: usize, end: usize) -> usize {
    while at < end && space(b[at]) {
        at += 1;
    }
    at
}

/// The languages coloured, known by a file's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    Yaml,
    Markdown,
}

impl Language {
    /// `.yml` and `.yaml` are YAML, `.md` and `.markdown` markdown; anything else, none.
    pub fn of(path: &std::path::Path) -> Option<Language> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "yml" | "yaml" => Some(Language::Yaml),
            "md" | "markdown" => Some(Language::Markdown),
            _ => None,
        }
    }

    /// What a file's first line starts in.
    fn start(self) -> State {
        match self {
            Language::Yaml => State::Yaml(Yaml::default()),
            Language::Markdown => State::Markdown(Markdown::default()),
        }
    }
}

/// What a line starts in, in its language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum State {
    Yaml(Yaml),
    Markdown(Markdown),
}

/// A line read: its tokens, and what the next line starts in.
#[derive(Clone, Debug)]
struct Line {
    tokens: Vec<Token>,
    after: State,
}

impl Line {
    fn read(text: &str, before: State) -> Line {
        match before {
            State::Yaml(mut state) => Line { tokens: yaml(text, &mut state), after: State::Yaml(state) },
            State::Markdown(mut state) => Line { tokens: markdown(text, &mut state), after: State::Markdown(state) },
        }
    }
}

/// A file's tokens, line by line, kept as it is edited.
#[derive(Clone, Debug)]
pub struct Highlights {
    language: Language,
    lines: Vec<Line>,
}

impl Highlights {
    /// `lines` (a file's, without their breaks or with them) read from the top.
    pub fn read<L: AsRef<str>>(language: Language, lines: impl IntoIterator<Item = L>) -> Highlights {
        let mut state = language.start();
        let lines = lines
            .into_iter()
            .map(|line| {
                let line = Line::read(line.as_ref(), state);
                state = line.after;
                line
            })
            .collect();
        Highlights { language, lines }
    }

    /// Lines `first..first + removed` became `first..first + added`; `line(i)` is the text's line
    /// `i` now. Reads those, then the lines after while what they start in changed. How many lines
    /// it read.
    pub fn edit<L: AsRef<str>>(
        &mut self,
        first: usize,
        removed: usize,
        added: usize,
        line: impl FnMut(usize) -> L,
    ) -> usize {
        let (mut line, len) = (line, self.lines.len());
        let first = first.min(len);
        let removed = removed.min(len - first);
        let start = match first {
            0 => self.language.start(),
            _ => self.lines[first - 1].after,
        };
        // What the first line after the edit started in.
        let mut was = match removed {
            0 => start,
            _ => self.lines[first + removed - 1].after,
        };
        let mut state = start;
        let added_lines: Vec<Line> = (first..first + added)
            .map(|row| {
                let read = Line::read(line(row).as_ref(), state);
                state = read.after;
                read
            })
            .collect();
        self.lines.splice(first..first + removed, added_lines);
        let mut row = first + added;
        while row < self.lines.len() && state != was {
            was = self.lines[row].after;
            self.lines[row] = Line::read(line(row).as_ref(), state);
            state = self.lines[row].after;
            row += 1;
        }
        row - first
    }

    /// How many lines it holds.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Line `row`'s tokens, by their bytes in the line; none past the end.
    pub fn line(&self, row: usize) -> &[Token] {
        self.lines.get(row).map_or(&[], |line| &line.tokens)
    }

    pub fn language(&self) -> Language {
        self.language
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn lines(text: &str) -> Vec<&str> {
        text.split('\n').collect()
    }

    fn all(highlights: &Highlights) -> Vec<Vec<Token>> {
        (0..highlights.len()).map(|row| highlights.line(row).to_vec()).collect()
    }

    /// `text` with its lines `first..first + removed` replaced by `with`, edited in `highlights`:
    /// how many lines it read, and that it reads as the new text read whole.
    fn edit(highlights: &mut Highlights, text: &str, first: usize, removed: usize, with: &[&str]) -> (String, usize) {
        let mut new = lines(text);
        new.splice(first..first + removed, with.iter().copied());
        let read = highlights.edit(first, removed, with.len(), |row| new[row]);
        let new = new.join("\n");
        assert_eq!(all(highlights), all(&Highlights::read(highlights.language(), lines(&new))), "{new:?}");
        (new, read)
    }

    #[test]
    fn a_file_s_language_is_known_by_its_name() {
        assert_eq!(Language::of(Path::new("boards/a/board.yml")), Some(Language::Yaml));
        assert_eq!(Language::of(Path::new("repos.YAML")), Some(Language::Yaml));
        assert_eq!(Language::of(Path::new("a/task.md")), Some(Language::Markdown));
        assert_eq!(Language::of(Path::new("README.markdown")), Some(Language::Markdown));
        assert_eq!(Language::of(Path::new("src/main.rs")), None);
        assert_eq!(Language::of(Path::new("Makefile")), None);
    }

    #[test]
    fn a_file_reads_as_its_lines_do_one_after_another() {
        let text = "---\nstatus: done\n---\n## Spec\n```\n**a**\n```";
        let highlights = Highlights::read(Language::Markdown, lines(text));
        let mut state = Markdown::Start;
        let expected: Vec<Vec<Token>> = lines(text).into_iter().map(|line| markdown(line, &mut state)).collect();
        assert_eq!(all(&highlights), expected);
        // Lines with their breaks, as a rope gives them, read the same.
        let with_breaks = Highlights::read(Language::Markdown, text.split_inclusive('\n'));
        assert_eq!(all(&with_breaks), expected);
    }

    #[test]
    fn editing_a_line_reads_that_line_alone() {
        let text = "hooks:\n  done:\n  - name: push\n    cmd: git push\n  - name: clean\n";
        let mut highlights = Highlights::read(Language::Yaml, lines(text));
        let (_, read) = edit(&mut highlights, text, 2, 1, &["  - name: \"push it\""]);
        assert_eq!(read, 1);
    }

    #[test]
    fn an_edit_reads_on_until_what_a_line_starts_in_is_unchanged() {
        let text = "a\nb\n```\nc\n```\nd\ne";
        let mut highlights = Highlights::read(Language::Markdown, lines(text));
        // A fence opened on the first line: every line after it changes, up to the last fence,
        // which now opens one, so to the end.
        let (text, read) = edit(&mut highlights, text, 0, 1, &["```"]);
        assert_eq!(read, 7);
        // Closed again on the line after: the lines read until one starts as it did.
        let (text, read) = edit(&mut highlights, &text, 1, 1, &["```"]);
        assert_eq!(read, 6, "{text:?}");
        // Lines added and removed.
        let (text, _) = edit(&mut highlights, &text, 3, 0, &["<!-- open", "still"]);
        let (text, _) = edit(&mut highlights, &text, 2, 3, &[]);
        let (_, read) = edit(&mut highlights, &text, 0, 2, &["x", "y", "z"]);
        assert_eq!(read, 3, "the lines after start as they did");
    }

    #[test]
    fn a_block_scalar_reads_on_as_its_lines_change() {
        let text = "a:\n  b: x\n  c: y\nd: z";
        let mut highlights = Highlights::read(Language::Yaml, lines(text));
        let (text, read) = edit(&mut highlights, text, 0, 1, &["a: |"]);
        assert_eq!(read, 4);
        edit(&mut highlights, &text, 0, 1, &["a:"]);
    }

    #[test]
    fn ten_thousand_lines_read_in_well_under_a_frame() {
        let yaml =
            "  # a comment\n  - name: quality check\n    cmd: atl send \"Run the skill\" # why\n    tags: [a, b]\n";
        let markdown = "## Spec\n\nA file open as `text`, **strong**, *emphasis*, [a link](a.md).\n- an item\n```\nlet a = 1;\n```\n";
        for (language, block) in [(Language::Yaml, yaml), (Language::Markdown, markdown)] {
            let text = block.repeat(10_000usize.div_ceil(block.lines().count()));
            let started = std::time::Instant::now();
            let highlights = Highlights::read(language, text.split('\n'));
            let took = started.elapsed();
            assert!(highlights.len() >= 10_000);
            println!("{language:?}: 10,000 lines in {took:?}");
            // A frame is 16 ms; optimized, as people run it, half of one at most (about 3 ms on an
            // M-series Mac). Unoptimized, as tests build, only something gone quadratic fails.
            let budget = if cfg!(debug_assertions) { 160 } else { 8 };
            assert!(took < std::time::Duration::from_millis(budget), "{language:?}: {took:?}");
        }
    }
}
