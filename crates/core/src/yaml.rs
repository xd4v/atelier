//! A deliberate subset of YAML, shared by task frontmatter and `board.yml` (decisions.md §3).
//!
//! Supported: `key: value` (plain, `"double"` or `'single'` quoted), nested keys indented with
//! spaces, lists as `[a, b]` or one `- item` per line, and `#` comments; in `board.yml` and
//! `repos.yml`, a value may also be a `|` block of lines (a hook's script, §11). Anything else is
//! reported with its line number, never misread. Every entry records the bytes it owns, so an
//! editor can rewrite exactly those.

use std::fmt;
use std::ops::Range;

use crate::text::Line;

/// A file Atelier cannot read, and why. `line` is 1-based.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    Text(String),
    List(Vec<String>),
    /// A block list some of whose items are maps (`- name: x` and keys under it): a board's hooks.
    Items(Vec<Item>),
    Map(Vec<Entry>),
}

/// An item of a block list with maps in it: text, or keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Text(String),
    Map(Vec<Entry>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub key: String,
    pub value: Node,
    /// The 1-based line of the key.
    pub line: usize,
    /// Every byte this key owns: its line, plus the lines of its list items or nested keys.
    pub span: Range<usize>,
    pub layout: Layout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// The value sits on the key's line. `value` is its bytes; `gap` is the whitespace between the
    /// value and a trailing comment, if there is one.
    Inline { value: Range<usize>, gap: Option<Range<usize>> },
    /// One `- item` per line, each line starting with `indent`.
    Block { indent: String },
    /// Nested keys on the lines below.
    Nested,
    /// A `|` block: the value is the lines below, as written.
    Literal,
}

pub(crate) fn error(line: usize, message: &str) -> ParseError {
    ParseError { line, message: message.to_string() }
}

/// Reads `lines` (numbered from 1) as a mapping of keys, each value on its line: a task's
/// frontmatter (§3).
pub(crate) fn parse_block(lines: &[(usize, Line<'_>)]) -> Result<Vec<Entry>, ParseError> {
    read(lines, false)
}

/// Reads `lines` (numbered from 1) as `parse_block` does, a value also a `|` block of the lines
/// under it: `board.yml` and `repos.yml`, whose commands can be several lines (§11).
pub(crate) fn parse_config(lines: &[(usize, Line<'_>)]) -> Result<Vec<Entry>, ParseError> {
    read(lines, true)
}

fn read(lines: &[(usize, Line<'_>)], blocks: bool) -> Result<Vec<Entry>, ParseError> {
    let mut reader = Reader { lines, at: 0, last_end: lines.first().map_or(0, |(_, l)| l.start), blocks };
    let entries = reader.entries(0)?;
    match reader.peek()? {
        Some((number, _, _)) => Err(error(number, "unexpected indentation; nested keys line up under their parent")),
        None => Ok(entries),
    }
}

struct Reader<'l, 'a> {
    lines: &'l [(usize, Line<'a>)],
    /// The next line to read.
    at: usize,
    /// Byte offset just past the last line an entry took.
    last_end: usize,
    /// Whether a value may be a `|` block.
    blocks: bool,
}

impl<'a> Reader<'_, 'a> {
    /// The next line that is not blank or a comment, with its number and indentation, without
    /// taking it.
    fn peek(&mut self) -> Result<Option<(usize, Line<'a>, usize)>, ParseError> {
        while let Some(&(number, line)) = self.lines.get(self.at) {
            let trimmed = line.content.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                self.at += 1;
                continue;
            }
            let indent = &line.content[..line.content.len() - trimmed.len()];
            if indent.contains('\t') {
                return Err(error(number, "indent with spaces, not tabs"));
            }
            return Ok(Some((number, line, indent.len())));
        }
        Ok(None)
    }

    fn take(&mut self, line: &Line<'_>) {
        self.at += 1;
        self.last_end = line.end;
    }

    /// The keys at exactly `indent`, up to the first line indented less.
    fn entries(&mut self, indent: usize) -> Result<Vec<Entry>, ParseError> {
        let mut entries: Vec<Entry> = Vec::new();
        while let Some((number, line, at)) = self.peek()? {
            if at < indent {
                break;
            }
            if at > indent {
                return Err(error(number, "unexpected indentation; nested keys line up under their parent"));
            }
            let content = &line.content[indent..];
            if is_item(content) {
                return Err(error(number, "a `- item` line must follow a `key:` line"));
            }
            self.take(&line);

            // The key ends at the first colon before a space or the line's end, as YAML has it: a
            // repo's address is one (`github.com/org/api`, `git@github.com:org/api.git`).
            let colon = content.match_indices(':').map(|(at, _)| at).find(|&at| {
                let rest = &content[at + 1..];
                rest.is_empty() || rest.starts_with([' ', '\t'])
            });
            let Some((key, rest)) = colon.map(|at| (&content[..at], &content[at + 1..])) else {
                return Err(error(number, "expected `key: value`"));
            };
            let key_byte = |b: u8| b.is_ascii_alphanumeric() || b"_-./:@~+".contains(&b);
            if key.is_empty() || !key.bytes().all(key_byte) {
                return Err(error(number, "a key is letters, digits and `_-./:@~+`, with no spaces"));
            }
            if entries.iter().any(|e| e.key == key) {
                return Err(error(number, &format!("`{key}` appears twice")));
            }

            let value_start = line.start + line.content.len() - rest.trim_start().len();
            let rest = rest.trim_start();
            let (value, layout) = if rest.is_empty() || rest.starts_with('#') {
                self.nested(indent, value_start, rest)?
            } else if let Some(text) = self.literal(indent, rest, number)? {
                (Node::Text(text), Layout::Literal)
            } else if rest.starts_with('[') {
                let (items, len) = flow_list(rest, number)?;
                (Node::List(items), inline(value_start, rest, len))
            } else {
                let (text, len) = scalar(rest, false, number)?;
                let len = len.unwrap_or(rest.len());
                (Node::Text(text), inline(value_start, rest, len))
            };
            entries.push(Entry { key: key.to_string(), value, line: number, span: line.start..self.last_end, layout });
        }
        Ok(entries)
    }

    /// What follows a `key:` line with no value: `- item` lines, nested keys, or nothing.
    fn nested(&mut self, indent: usize, value_start: usize, rest: &str) -> Result<(Node, Layout), ParseError> {
        let empty = (Node::Text(String::new()), inline(value_start, rest, 0));
        let Some((_, line, at)) = self.peek()? else { return Ok(empty) };
        if is_item(&line.content[at..]) && at >= indent {
            let mut items = Vec::new();
            while let Some((number, line, item_at)) = self.peek()? {
                let content = &line.content[item_at..];
                if !is_item(content) || item_at < at {
                    break;
                }
                if item_at != at {
                    return Err(error(number, "list items line up under each other"));
                }
                self.take(&line);
                let item = content[1..].trim_start();
                // `- key: value`: an item that is keys, the rest of them lined up under its first.
                if let Some((key, rest)) = map_key(item) {
                    let column = item_at + content.len() - item.len();
                    let rest = rest.trim_start();
                    let value_start = line.start + line.content.len() - rest.len();
                    let (text, layout) = match self.literal(column, rest, number)? {
                        Some(text) => (text, Layout::Literal),
                        None => {
                            let (text, len) = scalar(rest, false, number)?;
                            (text, inline(value_start, rest, len.unwrap_or(rest.len())))
                        }
                    };
                    let first = Entry {
                        key: key.to_string(),
                        value: Node::Text(text),
                        line: number,
                        span: line.start..self.last_end,
                        layout,
                    };
                    let mut keys = vec![first];
                    if self.peek()?.is_some_and(|(_, _, next)| next == column) {
                        for entry in self.entries(column)? {
                            if keys.iter().any(|kept| kept.key == entry.key) {
                                return Err(error(entry.line, &format!("`{}` appears twice", entry.key)));
                            }
                            keys.push(entry);
                        }
                    }
                    items.push(Item::Map(keys));
                    continue;
                }
                let value = match self.literal(item_at, item, number)? {
                    Some(text) => text,
                    None if item.is_empty() => String::new(),
                    None => scalar(item, false, number)?.0,
                };
                items.push(Item::Text(value));
            }
            let layout = Layout::Block { indent: " ".repeat(at) };
            // Text only: the plain list everything else reads.
            if items.iter().all(|item| matches!(item, Item::Text(_))) {
                let texts = items.into_iter().filter_map(|item| match item {
                    Item::Text(text) => Some(text),
                    Item::Map(_) => None,
                });
                return Ok((Node::List(texts.collect()), layout));
            }
            return Ok((Node::Items(items), layout));
        }
        if at > indent {
            return Ok((Node::Map(self.entries(at)?), Layout::Nested));
        }
        Ok(empty)
    }

    /// The `|` block `text` (a value, on line `number`) starts, when it starts one and blocks are
    /// read: the lines below more indented than `parent`, the column of its key or its item's
    /// `-`, as written, less the first line's indentation, as YAML reads them. Its last line
    /// break kept once (`|`), not at all (`|-`), or with the blank lines after it (`|+`). `>` is
    /// said not to be read, never misread.
    fn literal(&mut self, parent: usize, text: &str, number: usize) -> Result<Option<String>, ParseError> {
        if !self.blocks {
            return Ok(None);
        }
        if text.starts_with('>') {
            return Err(error(number, "`>` is not supported: write `|`, which keeps each line as written"));
        }
        let Some(header) = text.strip_prefix('|') else { return Ok(None) };
        let (chomp, rest) = match header.chars().next() {
            Some(c @ ('-' | '+')) => (Some(c), &header[1..]),
            _ => (None, header),
        };
        let after = rest.trim_start();
        if !after.is_empty() && !(after.starts_with('#') && rest.len() > after.len()) {
            return Err(error(number, "a `|` (or `|-`, `|+`) ends its line; its text is the lines under it"));
        }
        // Each line read, blank ones too, and the last with text: its place and how many were
        // read by then.
        let mut read: Vec<&'a str> = Vec::new();
        let (mut indent, mut last) = (None, None);
        let mut at = self.at;
        while let Some(&(_, line)) = self.lines.get(at) {
            let content = line.content;
            if content.trim().is_empty() {
                read.push(indent.and_then(|indent| content.get(indent..)).unwrap_or(""));
            } else {
                let spaces = content.len() - content.trim_start_matches(' ').len();
                if spaces < indent.unwrap_or(parent + 1) {
                    break;
                }
                let indent = *indent.get_or_insert(spaces);
                read.push(&content[indent..]);
                last = Some((at, read.len()));
            }
            at += 1;
        }
        let Some((last, count)) = last else { return Ok(Some(String::new())) };
        let line = self.lines[last].1;
        self.at = last + 1;
        self.last_end = line.end;
        let mut text = read[..count].join("\n");
        let broken = line.end > line.start + line.content.len();
        match chomp {
            Some('-') => {}
            Some(_) => text.extend(std::iter::repeat_n('\n', usize::from(broken) + read.len() - count)),
            None if broken => text.push('\n'),
            None => {}
        }
        Ok(Some(text))
    }
}

/// An item's text as the first key of a map (`name: merge into main`): a key of letters, digits,
/// `_` and `-`, a colon, then a space or nothing. A command that reads so is quoted.
fn map_key(item: &str) -> Option<(&str, &str)> {
    let (key, rest) = item.split_once(':')?;
    let is_key = !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    (is_key && (rest.is_empty() || rest.starts_with([' ', '\t']))).then_some((key, rest))
}

fn is_item(content: &str) -> bool {
    content.strip_prefix('-').is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

fn inline(value_start: usize, rest: &str, len: usize) -> Layout {
    let gap = comment_gap(rest, len).map(|r| value_start + r.start..value_start + r.end);
    Layout::Inline { value: value_start..value_start + len, gap }
}

/// Where the whitespace before a trailing comment sits in `rest`, given the value took `len`
/// bytes. Anything after the value other than a comment is not part of the subset.
pub(crate) fn comment_gap(rest: &str, len: usize) -> Option<Range<usize>> {
    let after = &rest[len..];
    let hash = after.find('#')?;
    Some(len..len + hash)
}

/// Reads one scalar at the start of `text`. Returns the value and, for a quoted one or a plain
/// one followed by a comment, how many bytes it took (`None`: all of `text`).
pub(crate) fn scalar(text: &str, in_list: bool, line: usize) -> Result<(String, Option<usize>), ParseError> {
    let rest_is_comment_or_end = |after: &str| {
        let trimmed = after.trim_start();
        trimmed.is_empty() || (trimmed.starts_with('#') && after.len() > trimmed.len()) || in_list
    };
    match text.chars().next() {
        Some('"') => {
            let (value, len) = double_quoted(text, line)?;
            if !rest_is_comment_or_end(&text[len..]) {
                return Err(error(line, "unexpected text after a quoted value"));
            }
            Ok((value, Some(len)))
        }
        Some('\'') => {
            let mut value = String::new();
            let mut chars = text.char_indices().skip(1).peekable();
            while let Some((i, c)) = chars.next() {
                if c == '\'' {
                    if chars.peek().map(|&(_, c)| c) == Some('\'') {
                        chars.next();
                        value.push('\'');
                        continue;
                    }
                    if !rest_is_comment_or_end(&text[i + 1..]) {
                        return Err(error(line, "unexpected text after a quoted value"));
                    }
                    return Ok((value, Some(i + 1)));
                }
                value.push(c);
            }
            Err(error(line, "a quoted value is never closed; values stay on one line"))
        }
        Some(c)
            if "&*!|>{}[]%@`".contains(c)
                || (c == '-' && text[1..].starts_with(' '))
                || (c == '?' && text[1..].starts_with(' ')) =>
        {
            Err(error(line, "not supported in a task file: keep values to plain text, quotes and lists"))
        }
        _ => {
            let end = plain_end(text);
            let value = text[..end].trim_end();
            if value.contains(": ") || value.ends_with(':') {
                return Err(error(line, "a value with `: ` needs quotes"));
            }
            Ok((value.to_string(), (end < text.len()).then_some(value.len())))
        }
    }
}

/// Where a plain value ends: at a comment (` #`), or the end of the line.
fn plain_end(text: &str) -> usize {
    let bytes = text.as_bytes();
    (1..bytes.len())
        .find(|&i| bytes[i] == b'#' && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t'))
        .unwrap_or(text.len())
}

fn double_quoted(text: &str, line: usize) -> Result<(String, usize), ParseError> {
    let mut value = String::new();
    let mut chars = text.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Ok((value, i + 1)),
            '\\' => {
                let escaped = match chars.next().map(|(_, c)| c) {
                    Some('"') => '"',
                    Some('\\') => '\\',
                    Some('/') => '/',
                    Some('n') => '\n',
                    Some('t') => '\t',
                    Some('r') => '\r',
                    Some('0') => '\0',
                    Some('u') => {
                        let hex: String = chars.by_ref().take(4).map(|(_, c)| c).collect();
                        u32::from_str_radix(&hex, 16)
                            .ok()
                            .filter(|_| hex.len() == 4)
                            .and_then(char::from_u32)
                            .ok_or_else(|| error(line, "`\\u` takes four hex digits"))?
                    }
                    _ => return Err(error(line, "unknown escape in a quoted value")),
                };
                value.push(escaped);
            }
            c => value.push(c),
        }
    }
    Err(error(line, "a quoted value is never closed; values stay on one line"))
}

/// Reads a one-line `[a, b]` list. Returns the items and how many bytes the list took.
pub(crate) fn flow_list(text: &str, line: usize) -> Result<(Vec<String>, usize), ParseError> {
    let mut items = Vec::new();
    let mut at = 1;
    loop {
        let rest = &text[at..];
        let trimmed = rest.trim_start();
        at += rest.len() - trimmed.len();
        if trimmed.starts_with(']') {
            return finish_flow_list(text, at + 1, items, line);
        }
        if trimmed.is_empty() {
            return Err(error(line, "a `[` list is never closed; lists stay on one line"));
        }
        let (item, len) = if trimmed.starts_with(['"', '\'']) {
            let (item, len) = scalar(trimmed, true, line)?;
            (item, len.expect("a quoted scalar knows its length"))
        } else {
            let len = trimmed.find([',', ']']).unwrap_or(trimmed.len());
            let item = trimmed[..len].trim_end();
            if item.is_empty() || item.contains(['[', '{', '}', '#']) {
                return Err(error(line, "a list item is plain text or quoted"));
            }
            (item.to_string(), len)
        };
        items.push(item);
        at += len;
        let rest = &text[at..];
        let trimmed = rest.trim_start();
        at += rest.len() - trimmed.len();
        match trimmed.chars().next() {
            Some(',') => at += 1,
            Some(']') => return finish_flow_list(text, at + 1, items, line),
            _ => return Err(error(line, "a `[` list is never closed; lists stay on one line")),
        }
    }
}

fn finish_flow_list(
    text: &str,
    len: usize,
    items: Vec<String>,
    line: usize,
) -> Result<(Vec<String>, usize), ParseError> {
    let after = &text[len..];
    let trimmed = after.trim_start();
    if trimmed.is_empty() || (trimmed.starts_with('#') && after.len() > trimmed.len()) {
        Ok((items, len))
    } else {
        Err(error(line, "unexpected text after a list"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::lines_from;

    fn parse(raw: &str) -> Result<Vec<Entry>, ParseError> {
        let lines: Vec<_> = lines_from(raw, 0).enumerate().map(|(i, l)| (i + 1, l)).collect();
        parse_block(&lines)
    }

    fn shape(entries: &[Entry]) -> Vec<(String, String)> {
        entries.iter().map(|e| (e.key.clone(), describe(&e.value))).collect()
    }

    fn describe(node: &Node) -> String {
        match node {
            Node::Text(t) => format!("{t:?}"),
            Node::List(items) => format!("{items:?}"),
            Node::Items(items) => format!("{} items", items.len()),
            Node::Map(entries) => {
                let inner: Vec<String> = entries.iter().map(|e| format!("{}: {}", e.key, describe(&e.value))).collect();
                format!("{{{}}}", inner.join(", "))
            }
        }
    }

    #[test]
    fn a_key_may_be_a_repo_s_address_ending_at_the_colon_before_a_space() {
        let raw = "github.com/me/b:\n  setup: [x]\nhttps://github.com/Me/B.git:\ngit@github.com:me/b.git: y\n";
        let keys: Vec<_> = parse(raw).unwrap().into_iter().map(|entry| entry.key).collect();
        assert_eq!(keys, ["github.com/me/b", "https://github.com/Me/B.git", "git@github.com:me/b.git"]);
        assert!(parse("two words: x\n").is_err(), "still no spaces");
    }

    #[test]
    fn reads_nested_keys() {
        let raw = "columns: [todo, done]\nhooks:\n  on_status:\n    in-progress: [\"git worktree add\"]\n    done:\n      - cargo test\n      - gh pr create --fill\n  on_open: x\n";
        assert_eq!(
            shape(&parse(raw).unwrap()),
            [
                ("columns".to_string(), "[\"todo\", \"done\"]".to_string()),
                (
                    "hooks".to_string(),
                    "{on_status: {in-progress: [\"git worktree add\"], done: [\"cargo test\", \"gh pr create --fill\"]}, on_open: \"x\"}".to_string()
                ),
            ]
        );
    }

    #[test]
    fn list_items_may_sit_at_their_key_s_indent() {
        let raw = "hooks:\n  done:\n  - cargo test\n  after: x\n";
        assert_eq!(shape(&parse(raw).unwrap())[0].1, "{done: [\"cargo test\"], after: \"x\"}");
    }

    #[test]
    fn a_nested_entry_owns_its_lines() {
        let raw = "hooks:\n  done: [a]\n\n  # comment\n  open: b\nnext: c\n";
        let entries = parse(raw).unwrap();
        assert_eq!(&raw[entries[0].span.clone()], "hooks:\n  done: [a]\n\n  # comment\n  open: b\n");
        assert_eq!(entries[0].layout, Layout::Nested);
        assert_eq!(entries[1].line, 6);
    }

    fn config(raw: &str) -> Result<Vec<Entry>, ParseError> {
        let lines: Vec<_> = lines_from(raw, 0).enumerate().map(|(i, l)| (i + 1, l)).collect();
        parse_config(&lines)
    }

    #[test]
    fn a_value_may_be_a_block_of_lines_kept_as_written() {
        let raw = "cmd: |\n  for i in 1 2; do\n    echo \"$i\" # not a comment\n\n  done\n# after\nnext: x\n";
        let entries = config(raw).unwrap();
        assert_eq!(shape(&entries)[0].1, "\"for i in 1 2; do\\n  echo \\\"$i\\\" # not a comment\\n\\ndone\\n\"");
        assert_eq!(
            &raw[entries[0].span.clone()],
            "cmd: |\n  for i in 1 2; do\n    echo \"$i\" # not a comment\n\n  done\n"
        );
        assert_eq!(entries[0].layout, Layout::Literal);
        assert_eq!((entries[1].key.as_str(), entries[1].line), ("next", 7));
    }

    #[test]
    fn a_block_s_last_line_break_is_kept_once_unless_it_says_otherwise() {
        let text = |raw: &str| match config(raw).unwrap().remove(0).value {
            Node::Text(text) => text,
            other => panic!("{other:?}"),
        };
        assert_eq!(text("a: |\n  x\n\n\n"), "x\n", "clipped, as YAML has it");
        assert_eq!(text("a: |-\n  x\n\n"), "x");
        assert_eq!(text("a: |+\n  x\n\n"), "x\n\n");
        assert_eq!(text("a: |\n  x"), "x", "no line break at the file's end");
        assert_eq!(text("a: | # why\n  x\n"), "x\n");
        assert_eq!(text("a: |\nb: c\n"), "", "nothing under it");
    }

    #[test]
    fn a_list_item_may_be_a_block() {
        let raw = "done:\n  - |\n    cargo test\n    cargo clippy\n  - name: push\n    cmd: |\n      git push\n  - git status\n";
        let entries = config(raw).unwrap();
        let Node::Items(items) = &entries[0].value else { panic!("{:?}", entries[0].value) };
        assert_eq!(items[0], Item::Text("cargo test\ncargo clippy\n".into()));
        let Item::Map(keys) = &items[1] else { panic!("{:?}", items[1]) };
        assert_eq!(keys[1].value, Node::Text("git push\n".into()));
        assert_eq!(items[2], Item::Text("git status".into()));
        assert_eq!(&raw[entries[0].span.clone()], raw, "the list owns every line");
        let first = config("done:\n  - cmd: |\n      make\n    name: build\n").unwrap();
        let Node::Items(items) = &first[0].value else { panic!("{:?}", first[0].value) };
        let Item::Map(keys) = &items[0] else { panic!("{:?}", items[0]) };
        let said: Vec<_> = keys.iter().map(|key| (key.key.as_str(), describe(&key.value))).collect();
        assert_eq!(said, [("cmd", "\"make\\n\"".to_string()), ("name", "\"build\"".to_string())], "its first key");
    }

    #[test]
    fn what_a_block_cannot_be_is_said_with_its_line() {
        let line = |raw: &str| config(raw).unwrap_err().line;
        assert_eq!(line("a: >\n  folded\n"), 1);
        assert_eq!(line("a: |2\n  x\n"), 1);
        assert_eq!(line("a: |x\n"), 1);
        assert_eq!(line("a:\n  b: |\n    x\n   y: z\n"), 4, "a line less indented that is no key of its own");
        assert!(config("a: >\n  x\n").unwrap_err().message.contains("`|`"), "says what to write");
        assert!(parse("a: |\n  x\n").is_err(), "a task's values stay on one line");
    }

    #[test]
    fn reports_bad_indentation_with_its_line() {
        let line = |raw: &str| parse(raw).unwrap_err().line;
        assert_eq!(line("a: b\n  c: d\n"), 2); // indented under a key that has a value
        assert_eq!(line("a:\n    b: c\n  d: e\n"), 3); // does not line up with its siblings
        assert_eq!(line("a:\n  - x\n    - y\n"), 3); // items that do not line up
        assert_eq!(line("a:\n\tb: c\n"), 2);
        assert_eq!(line("a:\n  b: c\n  b: d\n"), 3); // duplicate nested key
    }
}
