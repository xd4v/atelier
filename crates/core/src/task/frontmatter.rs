//! A task file's frontmatter: the YAML subset of `crate::yaml` between two `---` lines, without
//! nested keys (decisions.md §3), and its surgical editor: each key knows the lines it owns, so an
//! edit rewrites only those.

use std::ops::Range;

use crate::text::{line_ending, lines_from, splice};
use crate::yaml::{self, Layout, Node, error};

pub use crate::yaml::ParseError;

/// A frontmatter value. Every scalar is text: Atelier never guesses a type from how a value looks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    List(Vec<String>),
}

impl Value {
    /// The value as written after `key: ` in a file, quoted where needed.
    pub fn to_inline(&self) -> String {
        inline(self)
    }

    /// A value as typed on a command line: `[a, b]` is a list, anything else is text as written.
    pub fn parse_inline(text: &str) -> Result<Value, ParseError> {
        let trimmed = text.trim();
        if trimmed.starts_with('[') {
            let (items, len) = yaml::flow_list(trimmed, 1)?;
            if len != trimmed.len() {
                return Err(error(1, "unexpected text after a list"));
            }
            return Ok(Value::List(items));
        }
        Ok(Value::Text(text.to_string()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Frontmatter {
    pub entries: Vec<Entry>,
    /// Byte offset where the closing `---` line starts: new keys go just before it. `None`: the
    /// file has no frontmatter, and a key set makes one at its top.
    pub closing: Option<usize>,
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

impl Frontmatter {
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }
}

/// The file's frontmatter, read forgivingly (CLAUDE.md "One sentence per concept"): no closed
/// `---` block at its top is no frontmatter; in one, every key that reads is kept and the rest are
/// ignored, their lines left as they are.
pub(crate) fn parse(raw: &str) -> Frontmatter {
    let from = if raw.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let none = Frontmatter { entries: Vec::new(), closing: None, body_start: from };
    let lines: Vec<_> = lines_from(raw, from).enumerate().map(|(i, line)| (i + 1, line)).collect();
    if lines.first().is_none_or(|(_, first)| first.content.trim_end() != "---") {
        return none;
    }
    let Some(close) = lines.iter().skip(1).position(|(_, l)| l.content.trim_end() == "---").map(|i| i + 1) else {
        return none;
    };
    let block = &lines[1..close];
    // Each key at the start of its line, with the lines under it, is read on its own: one that
    // does not read takes nothing else with it.
    let starts: Vec<usize> = (0..block.len()).filter(|at| starts_a_key(block[*at].1.content)).collect();
    let mut entries: Vec<Entry> = Vec::new();
    for (n, start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(block.len());
        let Ok(read) = yaml::parse_block(&block[*start..end]) else { continue };
        for entry in read {
            let value = match entry.value {
                Node::Text(text) => Value::Text(text),
                Node::List(items) => Value::List(items),
                // Keys under keys, or a list of keys: not a task's.
                Node::Items(_) | Node::Map(_) => continue,
            };
            // A key twice: the first, as `get` finds it.
            if !entries.iter().any(|known| known.key == entry.key) {
                entries.push(Entry { key: entry.key, value, span: entry.span, layout: entry.layout });
            }
        }
    }
    let closing = &lines[close].1;
    Frontmatter { entries, closing: Some(closing.start), body_start: closing.end }
}

/// Whether a frontmatter line starts a key: text at its start, not a list item or a comment.
fn starts_a_key(line: &str) -> bool {
    line.starts_with(|c: char| !c.is_whitespace() && c != '-' && c != '#')
}

/// `raw` with `key` set to `value`: only the lines `key` owns change. A new key goes last.
pub(crate) fn set(raw: &str, fm: &Frontmatter, key: &str, value: &Value) -> String {
    let eol = line_ending(raw);
    let Some(entry) = fm.get(key) else {
        let line = format!("{key}: {}{eol}", inline(value));
        return match fm.closing {
            Some(closing) => splice(raw, closing..closing, &line),
            // No frontmatter: one, at its top.
            None => splice(raw, fm.body_start..fm.body_start, &format!("---{eol}{line}---{eol}")),
        };
    };
    replace(raw, key, &entry.span, &entry.layout, value)
}

/// `raw` with the entry `key`, which owns `span` and is written as `layout`, set to `value`: only
/// the lines it owns change, its layout and a trailing comment's place kept. Task frontmatter and
/// `board.yml` are both edited through it.
pub(crate) fn replace(raw: &str, key: &str, span: &Range<usize>, layout: &Layout, value: &Value) -> String {
    let eol = line_ending(raw);
    match (layout, value) {
        (Layout::Block { indent }, Value::List(items)) if !items.is_empty() => {
            let key_line = lines_from(raw, span.start).next().expect("an entry has its key line");
            let mut lines = raw[key_line.range()].to_string();
            for item in items {
                lines.push_str(&format!("{indent}- {}{eol}", scalar_text(item, false)));
            }
            splice(raw, span.clone(), &lines)
        }
        (Layout::Block { .. } | Layout::Nested | Layout::Literal, _) => {
            splice(raw, span.clone(), &format!("{key}: {}{eol}", inline(value)))
        }
        (Layout::Inline { value: old, gap }, _) => {
            let line = lines_from(raw, span.start).next().expect("an entry has its key line");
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
pub(crate) fn inline(value: &Value) -> String {
    match value {
        Value::Text(text) => scalar_text(text, false),
        Value::List(items) => {
            format!("[{}]", items.iter().map(|i| scalar_text(i, true)).collect::<Vec<_>>().join(", "))
        }
    }
}

/// A scalar written plain when the subset (and any YAML reader) reads it back as the same text,
/// quoted otherwise.
pub(crate) fn scalar_text(text: &str, in_flow_list: bool) -> String {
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
        parse(raw).entries.into_iter().map(|e| (e.key, e.value)).collect()
    }

    #[test]
    fn parse_inline_reads_lists_and_keeps_text_as_typed() {
        assert_eq!(Value::parse_inline("[a, \"b, c\"]"), Ok(list(&["a", "b, c"])));
        assert_eq!(Value::parse_inline("Fix: auth # really"), Ok(text("Fix: auth # really")));
        assert_eq!(Value::parse_inline(""), Ok(text("")));
        assert!(Value::parse_inline("[a, b").is_err());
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
        let fm = parse(raw);
        assert_eq!(&raw[fm.body_start..], "# Title\r\n");
        assert_eq!(&raw[fm.closing.unwrap()..fm.body_start], "---\r\n");
        assert_eq!(fm.get("status").unwrap().value, text("todo"));
    }

    #[test]
    fn skips_a_byte_order_mark() {
        assert_eq!(values("\u{feff}---\na: b\n---\n"), [("a".into(), text("b"))]);
    }

    #[test]
    fn a_block_list_owns_its_item_lines() {
        let raw = "---\nrepos:\n  - a\n  - b\nnext: x\n---\n";
        let fm = parse(raw);
        assert_eq!(&raw[fm.get("repos").unwrap().span.clone()], "repos:\n  - a\n  - b\n");
        assert_eq!(&raw[fm.get("next").unwrap().span.clone()], "next: x\n");
    }

    #[test]
    fn reads_every_key_it_can_and_ignores_the_rest() {
        let ignored = [
            "---\nhooks:\n  done: x\n", // nested map
            "---\nbad: &anchor b\n",
            "---\nbad: |\n  text\n", // multi-line string
            "---\nbad: {b: c}\n",
            "---\nbad: \"open\n",
            "---\nbad: \"\\q\"\n",     // unknown escape
            "---\ntitle: Fix: auth\n", // needs quotes in YAML
            "---\nbad key: x\n",
            "---\n\tbad: b\n",           // tab indent
            "---\nbad: [b, c\n",         // multi-line flow list
            "---\n- a\n",                // a list item with no key
            "---\nrepos:\n  - [a, b]\n", // a list inside a list
            "---\nrepos:\n  - {a: b}\n",
        ];
        for head in ignored {
            let raw = format!("{head}status: todo\n---\n# Title\n");
            let fm = parse(&raw);
            assert_eq!(values(&raw), [("status".into(), text("todo"))], "{raw:?}");
            assert_eq!(&raw[fm.body_start..], "# Title\n", "{raw:?}");
        }
        assert_eq!(values("---\na: b\na: c\n---\n"), [("a".into(), text("b"))], "a key twice: the first");
    }

    #[test]
    fn no_closed_block_at_the_top_is_no_frontmatter() {
        for raw in ["# no frontmatter\n", "---\na: b\n", "5. ---\nstatus: todo\n---\n", ""] {
            let fm = parse(raw);
            assert!(fm.entries.is_empty() && fm.closing.is_none(), "{raw:?}");
            assert_eq!(fm.body_start, 0, "all of it is body: {raw:?}");
        }
    }

    #[test]
    fn a_key_set_in_a_file_without_frontmatter_makes_one_at_its_top() {
        let raw = "# Notes\n\nSome text.\n";
        assert_eq!(edited(raw, "status", text("todo")), "---\nstatus: todo\n---\n# Notes\n\nSome text.\n");
        assert_eq!(edited("# A\r\n", "status", text("todo")), "---\r\nstatus: todo\r\n---\r\n# A\r\n");
        assert_eq!(edited("\u{feff}# A\n", "status", text("todo")), "\u{feff}---\nstatus: todo\n---\n# A\n");
    }

    #[test]
    fn a_key_set_beside_one_that_does_not_read_leaves_its_lines_alone() {
        let raw = "---\nbad: [b, c\nstatus: todo\n---\n";
        assert_eq!(edited(raw, "status", text("done")), "---\nbad: [b, c\nstatus: done\n---\n");
        assert_eq!(edited(raw, "tags", list(&["x"])), "---\nbad: [b, c\nstatus: todo\ntags: [x]\n---\n");
    }

    fn edited(raw: &str, key: &str, value: Value) -> String {
        let out = set(raw, &parse(raw), key, &value);
        assert_eq!(parse(&out).get(key).unwrap().value, value, "reads back: {out}");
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
