//! The frontmatter reader and editor: a deliberate subset of YAML (decisions.md §3).
//!
//! Supported: `key: value` (plain, `"double"` or `'single'` quoted), lists as `[a, b]` or one
//! `- item` per line, and `#` comments. Anything else is reported with its line number. The reader
//! records where each key's lines are, so an edit rewrites only the lines that key owns.

use std::fmt;
use std::ops::Range;

use crate::text::{line_ending, lines_from, splice};

/// A frontmatter value. Every scalar is text: Atelier never guesses a type from how a value looks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    List(Vec<String>),
}

/// The file cannot be read as a task, and why. `line` is 1-based.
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
pub(crate) struct Frontmatter {
    pub entries: Vec<Entry>,
    /// Byte offset where the closing `---` line starts: new keys go just before it.
    pub closing: usize,
    /// Byte offset just past the closing `---` line: the body starts here.
    pub body_start: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub key: String,
    pub value: Value,
    /// Every byte this key owns: its line, plus its `- item` lines for a block list.
    pub span: Range<usize>,
    pub layout: Layout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// The value sits on the key's line. `value` is its bytes; `gap` is the whitespace between the
    /// value and a trailing comment, if there is one.
    Inline { value: Range<usize>, gap: Option<Range<usize>> },
    /// A list written one `- item` per line, each line starting with `indent`.
    Block { indent: String },
}

impl Frontmatter {
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }
}

pub(crate) fn parse(raw: &str) -> Result<Frontmatter, ParseError> {
    let from = if raw.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let mut lines = lines_from(raw, from).enumerate().map(|(i, line)| (i + 1, line));
    match lines.next() {
        Some((_, first)) if first.content.trim_end() == "---" => {}
        _ => return Err(error(1, "a task file starts with a `---` frontmatter line")),
    }

    let mut entries: Vec<Entry> = Vec::new();
    // The key of a `key:` line with no value yet: `- item` lines that follow belong to it.
    let mut open_list: Option<(usize, Vec<String>, String)> = None;

    for (number, line) in lines {
        let content = line.content;
        if content.trim_end() == "---" {
            close_list(&mut entries, open_list.take());
            return Ok(Frontmatter { entries, closing: line.start, body_start: line.end });
        }
        let trimmed = content.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if content.starts_with('\t') {
            return Err(error(number, "indent with spaces, not tabs"));
        }

        if let Some(item) = trimmed.strip_prefix('-').filter(|rest| rest.is_empty() || rest.starts_with(' ')) {
            let Some((_, items, indent)) = open_list.as_mut() else {
                return Err(error(number, "a `- item` line must follow a `key:` line"));
            };
            let item = item.trim_start();
            let (value, _) = if item.is_empty() { (String::new(), None) } else { scalar(item, false, number)? };
            items.push(value);
            *indent = content[..content.len() - trimmed.len()].to_string();
            let entry = entries.last_mut().expect("an open list always has its entry");
            entry.span.end = line.end;
            continue;
        }
        if trimmed.len() != content.len() {
            return Err(error(number, "nested keys are not supported; keep every key at the start of its line"));
        }

        close_list(&mut entries, open_list.take());
        let Some((key, rest)) =
            content.split_once(':').filter(|(_, rest)| rest.is_empty() || rest.starts_with([' ', '\t']))
        else {
            return Err(error(number, "expected `key: value`"));
        };
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return Err(error(number, "a key is letters, digits, `_` and `-`"));
        }
        if entries.iter().any(|e| e.key == key) {
            return Err(error(number, &format!("`{key}` appears twice")));
        }

        let value_start = line.start + content.len() - rest.trim_start().len();
        let rest = rest.trim_start();
        let (value, value_len, gap) = if rest.is_empty() || rest.starts_with('#') {
            open_list = Some((entries.len(), Vec::new(), String::new()));
            (Value::Text(String::new()), 0, comment_gap(rest, 0))
        } else if rest.starts_with('[') {
            let (items, len) = flow_list(rest, number)?;
            (Value::List(items), len, comment_gap(rest, len))
        } else {
            let (text, len) = scalar(rest, false, number)?;
            let len = len.unwrap_or(rest.len());
            (Value::Text(text), len, comment_gap(rest, len))
        };
        let to_range = |r: Range<usize>| value_start + r.start..value_start + r.end;
        entries.push(Entry {
            key: key.to_string(),
            value,
            span: line.range(),
            layout: Layout::Inline { value: value_start..value_start + value_len, gap: gap.map(to_range) },
        });
    }
    Err(error(1, "the frontmatter is never closed with a `---` line"))
}

/// Ends a `key:` line's list: with items it is a block list, without it stays an empty value.
fn close_list(entries: &mut [Entry], open: Option<(usize, Vec<String>, String)>) {
    if let Some((index, items, indent)) = open
        && !items.is_empty()
    {
        entries[index].value = Value::List(items);
        entries[index].layout = Layout::Block { indent };
    }
}

fn error(line: usize, message: &str) -> ParseError {
    ParseError { line, message: message.to_string() }
}

/// Where the whitespace before a trailing comment sits in `rest`, given the value took `len`
/// bytes. Anything after the value other than a comment is not part of the subset.
fn comment_gap(rest: &str, len: usize) -> Option<Range<usize>> {
    let after = &rest[len..];
    let hash = after.find('#')?;
    Some(len..len + hash)
}

/// Reads one scalar at the start of `text`. Returns the value and, for a quoted one or a plain
/// one followed by a comment, how many bytes it took (`None`: all of `text`).
fn scalar(text: &str, in_list: bool, line: usize) -> Result<(String, Option<usize>), ParseError> {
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
fn flow_list(text: &str, line: usize) -> Result<(Vec<String>, usize), ParseError> {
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

/// `raw` with `key` set to `value`: only the lines `key` owns change. A new key goes last.
pub(crate) fn set(raw: &str, fm: &Frontmatter, key: &str, value: &Value) -> String {
    let eol = line_ending(raw);
    let Some(entry) = fm.get(key) else {
        let line = format!("{key}: {}{eol}", inline(value));
        return splice(raw, fm.closing..fm.closing, &line);
    };
    match (&entry.layout, value) {
        (Layout::Block { indent }, Value::List(items)) if !items.is_empty() => {
            let key_line = lines_from(raw, entry.span.start).next().expect("an entry has its key line");
            let mut lines = raw[key_line.range()].to_string();
            for item in items {
                lines.push_str(&format!("{indent}- {}{eol}", scalar_text(item, false)));
            }
            splice(raw, entry.span.clone(), &lines)
        }
        (Layout::Block { .. }, _) => splice(raw, entry.span.clone(), &format!("{key}: {}{eol}", inline(value))),
        (Layout::Inline { value: old, gap }, _) => {
            let line = lines_from(raw, entry.span.start).next().expect("an entry has its key line");
            let line_end = line.start + line.content.len();
            let prefix = if old.is_empty() { format!("{key}: ") } else { raw[line.start..old.start].to_string() };
            let mut new_line = format!("{prefix}{}", inline(value));
            if let Some(gap) = gap {
                let comment_column = raw[line.start..gap.end].chars().count();
                let pad = comment_column.saturating_sub(new_line.chars().count()).max(1);
                new_line.push_str(&" ".repeat(pad));
                new_line.push_str(&raw[gap.end..line_end]);
            }
            splice(raw, line.start..line_end, &new_line)
        }
    }
}

/// A value as it is written on its key's line.
fn inline(value: &Value) -> String {
    match value {
        Value::Text(text) => scalar_text(text, false),
        Value::List(items) => {
            format!("[{}]", items.iter().map(|i| scalar_text(i, true)).collect::<Vec<_>>().join(", "))
        }
    }
}

/// A scalar written plain when the subset (and any YAML reader) reads it back as the same text,
/// quoted otherwise.
fn scalar_text(text: &str, in_flow_list: bool) -> String {
    if !needs_quotes(text, in_flow_list) {
        return text.to_string();
    }
    if text.contains('"') && !text.contains('\'') && !text.chars().any(char::is_control) {
        return format!("'{text}'");
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn needs_quotes(text: &str, in_flow_list: bool) -> bool {
    const RESERVED: &[&str] = &["true", "false", "yes", "no", "on", "off", "y", "n", "null", "~"];
    let Some(first) = text.chars().next() else { return true };
    first.is_whitespace()
        || text.ends_with(char::is_whitespace)
        || "-?:,[]{}#&*!|>'\"%@`".contains(first)
        || text.contains(": ")
        || text.contains(" #")
        || text.ends_with(':')
        || text.chars().any(char::is_control)
        || (in_flow_list && text.contains([',', '[', ']', '{', '}']))
        || RESERVED.contains(&text.to_ascii_lowercase().as_str())
        || text.parse::<f64>().is_ok()
        || text.starts_with("0x")
        || text.starts_with("0o")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Value {
        Value::Text(s.to_string())
    }

    fn list(items: &[&str]) -> Value {
        Value::List(items.iter().map(|s| s.to_string()).collect())
    }

    fn values(raw: &str) -> Vec<(String, Value)> {
        parse(raw).unwrap().entries.into_iter().map(|e| (e.key, e.value)).collect()
    }

    fn error_line(raw: &str) -> usize {
        parse(raw).unwrap_err().line
    }

    #[test]
    fn reads_scalars_in_every_quoting() {
        let raw =
            "---\nstatus: in-progress\nassignee: \"david\"\nbranch: 'task/it''s'\nnote: C# is fine\nempty:\n---\n";
        assert_eq!(
            values(raw),
            [
                ("status".into(), text("in-progress")),
                ("assignee".into(), text("david")),
                ("branch".into(), text("task/it's")),
                ("note".into(), text("C# is fine")),
                ("empty".into(), text("")),
            ]
        );
    }

    #[test]
    fn every_scalar_is_text() {
        assert_eq!(
            values("---\na: no\nb: 12\nc: 2026-12-01\nd: null\n---\n"),
            [
                ("a".into(), text("no")),
                ("b".into(), text("12")),
                ("c".into(), text("2026-12-01")),
                ("d".into(), text("null")),
            ]
        );
    }

    #[test]
    fn reads_double_quoted_escapes() {
        assert_eq!(
            values("---\na: \"say \\\"hi\\\"\\t\\\\ \\u00e9\"\n---\n"),
            [("a".into(), text("say \"hi\"\t\\ é"))]
        );
    }

    #[test]
    fn drops_trailing_comments_and_comment_lines() {
        let raw = "---\n# a comment line\nstatus: todo    # columns are per board\ntags: [a, b] # two\n---\n";
        assert_eq!(values(raw), [("status".into(), text("todo")), ("tags".into(), list(&["a", "b"]))]);
    }

    #[test]
    fn reads_flow_and_block_lists() {
        let raw = "---\ntags: [auth, \"a, b\", 'c']\nrepos:\n  - github.com/org/api\n  - github.com/org/web # web\nnone: []\n---\n";
        assert_eq!(
            values(raw),
            [
                ("tags".into(), list(&["auth", "a, b", "c"])),
                ("repos".into(), list(&["github.com/org/api", "github.com/org/web"])),
                ("none".into(), list(&[])),
            ]
        );
    }

    #[test]
    fn knows_where_the_body_starts() {
        let raw = "---\r\nstatus: todo\r\n---\r\n# Title\r\n";
        let fm = parse(raw).unwrap();
        assert_eq!(&raw[fm.body_start..], "# Title\r\n");
        assert_eq!(&raw[fm.closing..fm.body_start], "---\r\n");
        assert_eq!(fm.get("status").unwrap().value, text("todo"));
    }

    #[test]
    fn skips_a_byte_order_mark() {
        assert_eq!(values("\u{feff}---\na: b\n---\n"), [("a".into(), text("b"))]);
    }

    #[test]
    fn a_block_list_owns_its_item_lines() {
        let raw = "---\nrepos:\n  - a\n  - b\nnext: x\n---\n";
        let fm = parse(raw).unwrap();
        assert_eq!(&raw[fm.get("repos").unwrap().span.clone()], "repos:\n  - a\n  - b\n");
        assert_eq!(&raw[fm.get("next").unwrap().span.clone()], "next: x\n");
    }

    #[test]
    fn reports_what_it_does_not_read_with_its_line() {
        assert_eq!(error_line("# no frontmatter\n"), 1);
        assert_eq!(error_line("---\na: b\n"), 1); // never closed
        assert_eq!(error_line("---\na: b\na: c\n---\n"), 3); // duplicate key
        assert_eq!(error_line("---\nhooks:\n  done: x\n---\n"), 3); // nested map
        assert_eq!(error_line("---\na: &anchor b\n---\n"), 2);
        assert_eq!(error_line("---\na: |\n  text\n---\n"), 2); // multi-line string
        assert_eq!(error_line("---\na: {b: c}\n---\n"), 2);
        assert_eq!(error_line("---\na: \"open\n---\n"), 2);
        assert_eq!(error_line("---\na: \"\\q\"\n---\n"), 2); // unknown escape
        assert_eq!(error_line("---\ntitle: Fix: auth\n---\n"), 2); // needs quotes in YAML
        assert_eq!(error_line("---\nbad key: x\n---\n"), 2);
        assert_eq!(error_line("---\n\ta: b\n---\n"), 2); // tab indent
        assert_eq!(error_line("---\na: [b, c\n---\n"), 2); // multi-line flow list
        assert_eq!(error_line("---\n- a\n---\n"), 2); // a list item with no key
        assert_eq!(error_line("---\nrepos:\n  - [a, b]\n---\n"), 3); // a list inside a list
        assert_eq!(error_line("---\nrepos:\n  - {a: b}\n---\n"), 3);
    }

    fn edited(raw: &str, key: &str, value: Value) -> String {
        let out = set(raw, &parse(raw).unwrap(), key, &value);
        assert_eq!(parse(&out).unwrap().get(key).unwrap().value, value, "reads back: {out}");
        out
    }

    #[test]
    fn set_rewrites_only_the_value_and_keeps_the_comment_column() {
        let raw = "---\nstatus: in-progress          # columns\ntags: [a]\n---\nbody\n";
        assert_eq!(
            edited(raw, "status", text("review")),
            "---\nstatus: review               # columns\ntags: [a]\n---\nbody\n"
        );
        assert_eq!(
            edited(raw, "status", text("waiting-for-a-very-long-name")),
            "---\nstatus: waiting-for-a-very-long-name # columns\ntags: [a]\n---\nbody\n"
        );
    }

    #[test]
    fn set_keeps_crlf_and_a_missing_final_newline() {
        let raw = "---\r\nstatus: todo\r\n---\r\nbody";
        assert_eq!(edited(raw, "status", text("done")), "---\r\nstatus: done\r\n---\r\nbody");
        assert_eq!(edited(raw, "assignee", text("david")), "---\r\nstatus: todo\r\nassignee: david\r\n---\r\nbody");
    }

    #[test]
    fn set_keeps_a_list_in_its_style() {
        let raw = "---\ntags: [a, b]\nrepos:\n  - x\n---\n";
        assert_eq!(edited(raw, "tags", list(&["a", "b", "c"])), "---\ntags: [a, b, c]\nrepos:\n  - x\n---\n");
        assert_eq!(edited(raw, "repos", list(&["x", "web"])), "---\ntags: [a, b]\nrepos:\n  - x\n  - web\n---\n");
    }

    #[test]
    fn set_changes_shape_when_the_value_does() {
        let raw = "---\nrepos:\n  - x\nb: text\n---\n";
        assert_eq!(edited(raw, "repos", text("")), "---\nrepos: \"\"\nb: text\n---\n");
        assert_eq!(edited(raw, "b", list(&["one"])), "---\nrepos:\n  - x\nb: [one]\n---\n");
        assert_eq!(edited("---\ne:\n---\n", "e", list(&[])), "---\ne: []\n---\n");
    }

    #[test]
    fn set_quotes_only_what_needs_it() {
        let raw = "---\na: x\n---\n";
        for (value, written) in [
            ("plain words", "plain words"),
            ("2026-12-01", "2026-12-01"),
            ("Fix: auth", "\"Fix: auth\""),
            ("no", "\"no\""),
            ("12", "\"12\""),
            ("", "\"\""),
            (" padded", "\" padded\""),
            ("#hash", "\"#hash\""),
            ("say \"hi\"", "say \"hi\""),
            ("\"hi\" she said", "'\"hi\" she said'"),
            ("y", "\"y\""),
            ("tab\there", "\"tab\\there\""),
        ] {
            assert_eq!(edited(raw, "a", text(value)), format!("---\na: {written}\n---\n"), "{value}");
        }
        assert_eq!(edited(raw, "a", list(&["x, y", "z"])), "---\na: [\"x, y\", z]\n---\n");
    }
}
