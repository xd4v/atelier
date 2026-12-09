//! A task file as its preview draws it (decisions.md §6 Markdown pane, `atelier-review`): our own
//! small reading of markdown, enough for what agents and people write in a task: headings,
//! paragraphs, lists, fenced code, inline code and strong text. Anything else reads as the text
//! it is. Pure: the pane parses the text it already holds.

use crate::task::{Task, Value};

/// A stretch of a line's text, and how it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    /// What `[text](address)` points at: ⌘-click opens it (David, 9 December 2026).
    pub link: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Plain,
    /// `` `code` ``.
    Code,
    /// `**strong**`: the second weight.
    Strong,
    /// `*emphasis*` or `_emphasis_`: italic.
    Emphasis,
}

/// One item of a list: its marker as written (`1.`) or a bullet, how deep, its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub marker: String,
    pub depth: usize,
    pub text: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// The frontmatter's keys and values, in their order (`status: review`).
    Fields(Vec<(String, String)>),
    /// `level` 1 for `#`, 2 for `##`, and so on.
    Heading {
        level: u8,
        text: Vec<Span>,
    },
    /// A paragraph; quiet for a quote.
    Paragraph {
        text: Vec<Span>,
        quiet: bool,
    },
    List(Vec<Item>),
    /// A fenced block, verbatim.
    Code(String),
    Rule,
    /// A table (`| a | b |` over `| --- | --- |`): its header's cells, then each row's, every row
    /// as many as the header at least (David, 9 December 2026).
    Table {
        header: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
}

/// A task file's blocks as its preview draws them: its fields, then its body without its title
/// (the window's breadcrumb says it) and without comments.
pub fn preview(raw: &str) -> Vec<Block> {
    with_fields(raw, true)
}

/// A file's fields, then its body's blocks, its title left out if `untitled`.
fn with_fields(raw: &str, untitled: bool) -> Vec<Block> {
    let task = Task::from_raw(raw);
    let fields: Vec<(String, String)> = task
        .fields()
        .map(|(key, value)| {
            let value = match value {
                Value::Text(text) => text.clone(),
                Value::List(items) => items.join(", "),
            };
            (key.to_string(), value)
        })
        .collect();
    let fields = (!fields.is_empty()).then_some(Block::Fields(fields));
    fields.into_iter().chain(blocks(task.body_text(), untitled)).collect()
}

/// Any markdown file's blocks as its preview draws them: its fields if it has any, then its body,
/// its title kept (no breadcrumb says it), without comments.
pub fn preview_file(raw: &str) -> Vec<Block> {
    with_fields(raw, false)
}

/// What is being gathered as the lines go by.
#[derive(Default)]
struct Gathering {
    blocks: Vec<Block>,
    paragraph: Vec<String>,
    quote: bool,
    items: Vec<(String, usize, String)>,
    /// Lines starting with `|`, read as a table once they end.
    table: Vec<String>,
    title_skipped: bool,
}

impl Gathering {
    fn end_paragraph(&mut self) {
        if self.paragraph.is_empty() {
            return;
        }
        let text = self.paragraph.join(" ");
        let quiet = self.quote;
        self.blocks.push(Block::Paragraph { text: spans(&text), quiet });
        self.paragraph.clear();
        self.quote = false;
    }

    fn end_list(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let items = self.items.drain(..).map(|(marker, depth, text)| Item { marker, depth, text: spans(&text) });
        self.blocks.push(Block::List(items.collect()));
    }

    /// The lines starting with `|` gathered: a table when the second is the line under its header
    /// (`| --- | :---: |`), else a paragraph, as before tables were read.
    fn end_table(&mut self) {
        if self.table.is_empty() {
            return;
        }
        let lines = std::mem::take(&mut self.table);
        let rows: Vec<Vec<String>> = lines.iter().map(|line| cells(line)).collect();
        let under_header = rows.get(1).is_some_and(|cells| {
            !cells.is_empty()
                && cells.iter().all(|cell| {
                    let dashes = cell.trim_matches(':');
                    !dashes.is_empty() && dashes.chars().all(|c| c == '-')
                })
        });
        if !under_header {
            self.paragraph.extend(lines);
            return self.end_paragraph();
        }
        let width = rows[0].len();
        let row = |cells: &[String]| {
            let mut row: Vec<Vec<Span>> = cells.iter().map(|cell| spans(cell)).collect();
            if row.len() < width {
                row.resize(width, Vec::new());
            }
            row
        };
        let header = row(&rows[0]);
        let body = rows[2..].iter().map(|cells| row(cells)).collect();
        self.blocks.push(Block::Table { header, rows: body });
    }

    fn end(&mut self) {
        self.end_table();
        self.end_paragraph();
        self.end_list();
    }
}

/// The body's blocks, its first `# heading` (the title) left out.
fn blocks(body: &str, untitled: bool) -> Vec<Block> {
    // A title kept counts as skipped already: none is left out.
    let mut at = Gathering { title_skipped: !untitled, ..Gathering::default() };
    let mut code: Option<(String, Vec<&str>)> = None;
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some((fence, lines)) = &mut code {
            if trimmed.starts_with(fence.as_str()) {
                at.blocks.push(Block::Code(lines.join("\n")));
                code = None;
            } else {
                lines.push(line);
            }
            continue;
        }
        // A table's lines run together; any other ends it.
        if trimmed.starts_with('|') {
            at.end_paragraph();
            at.end_list();
            at.table.push(trimmed.to_string());
            continue;
        }
        at.end_table();
        if let Some(fence) = ["```", "~~~"].into_iter().find(|fence| trimmed.starts_with(fence)) {
            at.end();
            code = Some((fence.to_string(), Vec::new()));
        } else if trimmed.is_empty() || crate::task::lone_comment(trimmed) {
            at.end();
        } else if let Some((level, text)) = heading(trimmed) {
            at.end();
            if level == 1 && !at.title_skipped {
                at.title_skipped = true;
            } else {
                at.blocks.push(Block::Heading { level: level as u8, text: spans(text) });
            }
        } else if rule(trimmed) {
            at.end();
            at.blocks.push(Block::Rule);
        } else if let Some((marker, text)) = item(trimmed) {
            at.end_paragraph();
            let indent = line.len() - line.trim_start().len();
            at.items.push((marker, indent / 2, text.to_string()));
        } else if let Some(quoted) = trimmed.strip_prefix('>') {
            at.end_list();
            if !at.quote {
                at.end_paragraph();
            }
            at.quote = true;
            at.paragraph.push(quoted.trim().to_string());
        } else if let Some(last) = at.items.last_mut().filter(|_| line.starts_with(char::is_whitespace)) {
            // An item's text running on, indented under it.
            last.2.push(' ');
            last.2.push_str(trimmed);
        } else {
            at.end_list();
            if at.quote {
                at.end_paragraph();
            }
            at.paragraph.push(trimmed.to_string());
        }
    }
    if let Some((_, lines)) = code {
        at.blocks.push(Block::Code(lines.join("\n")));
    }
    at.end();
    at.blocks
}

/// A table line's cells, trimmed, without its outer pipes; `\|` is a pipe in a cell.
fn cells(line: &str) -> Vec<String> {
    let inner = line.trim().strip_prefix('|').unwrap_or(line.trim());
    let inner = inner.strip_suffix('|').filter(|rest| !rest.ends_with('\\')).unwrap_or(inner);
    let mut cells = vec![String::new()];
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cells.last_mut().expect("one at least").push('|');
            }
            '|' => cells.push(String::new()),
            c => cells.last_mut().expect("one at least").push(c),
        }
    }
    cells.iter().map(|cell| cell.trim().to_string()).collect()
}

/// `## Spec`: its level and text.
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    let rest = &line[level..];
    ((1..=6).contains(&level) && (rest.is_empty() || rest.starts_with(' '))).then(|| (level, rest.trim()))
}

/// `---`, `***` or `___`, spaces allowed between.
fn rule(line: &str) -> bool {
    let marks: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3 && ['-', '*', '_'].iter().any(|mark| marks.iter().all(|c| c == mark))
}

/// `- a`, `* a`, `+ a` (a bullet) or `1. a`, `1) a` (its number as written): the marker and text.
fn item(line: &str) -> Option<(String, &str)> {
    for bullet in ["- ", "* ", "+ "] {
        if let Some(text) = line.strip_prefix(bullet) {
            return Some(("\u{2022}".into(), text.trim()));
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = &line[digits..];
    let text = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))?;
    (digits > 0).then(|| (format!("{}.", &line[..digits]), text.trim()))
}

/// Where each marker a span may close on starts in a line's text, found in one pass each: the
/// next one is then a binary search, so markers never closed (a pasted log's `[INFO]`) cost no
/// more than the rest.
struct Marks {
    positions: Vec<(&'static [char], Vec<usize>)>,
}

const COMMENT_END: &[char] = &['-', '-', '>'];
const MARKS: [&[char]; 8] = [COMMENT_END, &['`'], &['*', '*'], &['_', '_'], &[']'], &[')'], &['*'], &['_']];

impl Marks {
    fn new(chars: &[char]) -> Marks {
        let at = |needle: &[char]| (0..chars.len()).filter(|at| chars[*at..].starts_with(needle)).collect();
        Marks { positions: MARKS.iter().map(|needle| (*needle, at(needle))).collect() }
    }

    /// The first `needle` starting at `from` or after.
    fn next(&self, needle: &[char], from: usize) -> Option<usize> {
        let (_, at) = self.positions.iter().find(|(mark, _)| *mark == needle)?;
        at.get(at.partition_point(|at| *at < from)).copied()
    }
}

/// A line's text as spans: `code`, **strong**, *emphasis*, the rest plain; markers, a link's
/// address and comments left out. A marker never closed is text.
fn spans(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let marks = Marks::new(&chars);
    let mut spans: Vec<Span> = Vec::new();
    let mut plain = String::new();
    let word = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric());
    let push = |spans: &mut Vec<Span>, plain: &mut String, span: Option<Span>| {
        if !plain.is_empty() {
            spans.push(Span { text: std::mem::take(plain), style: Style::Plain, link: None });
        }
        spans.extend(span);
    };
    let mut at = 0;
    while at < chars.len() {
        let rest = &chars[at..];
        if rest.starts_with(&['<', '!', '-', '-'])
            && let Some(end) = marks.next(COMMENT_END, at + 4)
        {
            at = end + 3;
            continue;
        }
        if rest[0] == '`'
            && let Some(end) = marks.next(&['`'], at + 1)
        {
            let code: String = chars[at + 1..end].iter().collect();
            push(&mut spans, &mut plain, Some(Span { text: code, style: Style::Code, link: None }));
            at = end + 1;
            continue;
        }
        let strong = [&['*', '*'][..], &['_', '_'][..]].into_iter().find(|mark| rest.starts_with(mark));
        if let Some(mark) = strong
            && let Some(end) = marks.next(mark, at + 2).filter(|end| *end > at + 2)
        {
            let strong: String = chars[at + 2..end].iter().collect();
            push(&mut spans, &mut plain, Some(Span { text: strong, style: Style::Strong, link: None }));
            at = end + 2;
            continue;
        }
        // `[text](address)`: its own `]` followed by `(`, else the bracket is text.
        if rest[0] == '['
            && let Some(close) = marks.next(&[']'], at + 1)
            && chars.get(close + 1) == Some(&'(')
            && let Some(end) = marks.next(&[')'], close + 2)
        {
            let text: String = chars[at + 1..close].iter().collect();
            let address: String = chars[close + 2..end].iter().collect();
            let link = Some(address.trim().to_string()).filter(|address| !address.is_empty());
            push(&mut spans, &mut plain, Some(Span { text, style: Style::Plain, link }));
            at = end + 1;
            continue;
        }
        // Emphasis, in italic. An underscore inside a word (`a_b_c`) is the word's.
        let opens = |mark: char| chars.get(at + 1).is_some_and(|next| !next.is_whitespace() && *next != mark);
        let emphasis = match rest[0] {
            '*' if opens('*') => marks.next(&['*'], at + 1),
            '_' if opens('_') && !word(at.checked_sub(1).map(|before| &chars[before])) => {
                marks.next(&['_'], at + 1).filter(|end| !word(chars.get(end + 1)))
            }
            _ => None,
        };
        if let Some(end) = emphasis {
            let emphasis: String = chars[at + 1..end].iter().collect();
            push(&mut spans, &mut plain, Some(Span { text: emphasis, style: Style::Emphasis, link: None }));
            at = end + 1;
            continue;
        }
        plain.push(rest[0]);
        at += 1;
    }
    push(&mut spans, &mut plain, None);
    spans
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_link_keeps_where_it_points() {
        use super::*;
        let blocks = preview_file("See [the guide](https://whimsical.com/learn) and [notes](docs/plan.md).\n");
        let Block::Paragraph { text, .. } = &blocks[0] else { panic!("{blocks:?}") };
        let links: Vec<(&str, Option<&str>)> =
            text.iter().map(|span| (span.text.as_str(), span.link.as_deref())).collect();
        assert_eq!(
            links,
            [
                ("See ", None),
                ("the guide", Some("https://whimsical.com/learn")),
                (" and ", None),
                ("notes", Some("docs/plan.md")),
                (".", None)
            ]
        );
    }

    #[test]
    fn a_table_is_read_as_its_header_and_rows() {
        use super::*;
        let cell = |text: &str| spans(text);
        let raw = "Before.\n\n| Skill | Pages (search) |\n| --- | :---: |\n| Org Chart | **/templates/org** (15k) |\n| Tech Tree |\n\nAfter.\n";
        let blocks = preview_file(raw);
        assert_eq!(blocks.len(), 3, "{blocks:?}");
        let Block::Table { header, rows } = &blocks[1] else { panic!("{:?}", blocks[1]) };
        assert_eq!(header, &[cell("Skill"), cell("Pages (search)")]);
        assert_eq!(rows[0], [cell("Org Chart"), cell("**/templates/org** (15k)")], "its cells read as text is");
        assert_eq!(rows[1], [cell("Tech Tree"), cell("")], "a short row, as many as the header");
        // Pipes without the line under the header: a paragraph, as before.
        let loose = preview_file("| not | a table |\n| still not |\n");
        assert!(matches!(&loose[..], [Block::Paragraph { .. }]), "{loose:?}");
        // A pipe in a cell, escaped, is text.
        let escaped = preview_file("| a \\| b | c |\n|---|---|\n");
        let Block::Table { header, .. } = &escaped[0] else { panic!("{escaped:?}") };
        assert_eq!(header, &[cell("a | b"), cell("c")]);
    }

    #[test]
    fn a_markdown_file_s_preview_keeps_its_title_the_task_file_s_does_not() {
        let raw = "# Notes\n\nSome text.\n\n## More\n";
        let headings = |blocks: &[Block]| blocks.iter().filter(|block| matches!(block, Block::Heading { .. })).count();
        assert_eq!(headings(&preview_file(raw)), 2, "{:?}", preview_file(raw));
        assert!(
            matches!(preview_file(raw).first(), Some(Block::Heading { level: 1, .. })),
            "the title first, a level 1"
        );
        assert_eq!(headings(&preview(raw)), 1, "the task's title is in the breadcrumb");
    }

    use super::*;

    fn plain(text: &str) -> Span {
        Span { text: text.into(), style: Style::Plain, link: None }
    }

    fn paragraph(text: &str) -> Block {
        Block::Paragraph { text: vec![plain(text)], quiet: false }
    }

    #[test]
    fn a_task_reads_as_its_fields_then_its_sections_without_its_title_or_comments() {
        let raw = "---\nstatus: review\ntags: [a, b]\n---\n\n# Persist pane layout\n\n## Spec\nReopening a task\nbrings back its panes.\n\n## Implementation\n<!-- the agent rewrites this when it stops -->\n\n## Open questions\n";
        assert_eq!(
            preview(raw),
            [
                Block::Fields(vec![("status".into(), "review".into()), ("tags".into(), "a, b".into())]),
                Block::Heading { level: 2, text: vec![plain("Spec")] },
                paragraph("Reopening a task brings back its panes."),
                Block::Heading { level: 2, text: vec![plain("Implementation")] },
                Block::Heading { level: 2, text: vec![plain("Open questions")] },
            ],
            "lines of a paragraph join; the hint says nothing"
        );
    }

    #[test]
    fn inline_code_and_strong_text_are_their_own_spans() {
        let blocks = preview("---\n---\nSaves to `.atelier/x.json` on **every** change, a_b_c *kept*.\n");
        assert_eq!(
            blocks,
            [Block::Paragraph {
                text: vec![
                    plain("Saves to "),
                    Span { text: ".atelier/x.json".into(), style: Style::Code, link: None },
                    plain(" on "),
                    Span { text: "every".into(), style: Style::Strong, link: None },
                    plain(" change, a_b_c "),
                    Span { text: "kept".into(), style: Style::Emphasis, link: None },
                    plain("."),
                ],
                quiet: false,
            }],
            "emphasis in italic (David, 9 December 2026); an underscore inside a word is the word's"
        );
        assert_eq!(preview("---\n---\na `b\n"), [paragraph("a `b")], "a tick never closed is text");
        let link =
            |text: &str, address: &str| Span { text: text.into(), style: Style::Plain, link: Some(address.into()) };
        assert_eq!(
            preview("---\n---\n[the plan](docs/plan.md) and <!-- x --> on\n"),
            [Block::Paragraph { text: vec![link("the plan", "docs/plan.md"), plain(" and  on")], quiet: false }],
            "a link its text, keeping where it points"
        );
    }

    #[test]
    fn a_bracket_is_a_link_only_when_its_own_closing_one_says_so() {
        let link = Span { text: "the plan".into(), style: Style::Plain, link: Some("p.md".into()) };
        assert_eq!(
            preview("---\n---\n[INFO] start, see [the plan](p.md) [x]\n"),
            [Block::Paragraph { text: vec![plain("[INFO] start, see "), link, plain(" [x]")], quiet: false }],
            "never a link from one bracket to another's address"
        );
    }

    #[test]
    fn markers_never_closed_cost_one_pass_not_one_per_marker() {
        // A log pasted into a task: thousands of brackets and comment openers, none closed.
        let line = "[INFO] <!-- *a _b `c ".repeat(20_000);
        let started = std::time::Instant::now();
        let blocks = preview(&format!("---\n---\n{line}\n"));
        assert!(started.elapsed() < std::time::Duration::from_millis(500), "{:?}", started.elapsed());
        assert_eq!(blocks.len(), 1);
    }

    #[test]
    fn lists_keep_their_markers_and_depth_and_an_item_may_run_on() {
        let raw =
            "---\n---\nRead in this order:\n1. `a.rs`: the tree\n2. b.rs\n   and more\n\n- one\n  - under it\n* two\n";
        assert_eq!(
            preview(raw),
            [
                Block::Paragraph { text: vec![plain("Read in this order:")], quiet: false },
                Block::List(vec![
                    Item {
                        marker: "1.".into(),
                        depth: 0,
                        text: vec![Span { text: "a.rs".into(), style: Style::Code, link: None }, plain(": the tree")],
                    },
                    Item { marker: "2.".into(), depth: 0, text: vec![plain("b.rs and more")] },
                ]),
                Block::List(vec![
                    Item { marker: "\u{2022}".into(), depth: 0, text: vec![plain("one")] },
                    Item { marker: "\u{2022}".into(), depth: 1, text: vec![plain("under it")] },
                    Item { marker: "\u{2022}".into(), depth: 0, text: vec![plain("two")] },
                ]),
            ]
        );
    }

    #[test]
    fn code_is_kept_verbatim_quotes_are_quiet_and_rules_are_rules() {
        let raw =
            "---\n---\n```rust\nfn a() {\n    # not a heading\n}\n```\n> a quote\n> on two lines\n\n---\n### Deeper\n";
        assert_eq!(
            preview(raw),
            [
                Block::Code("fn a() {\n    # not a heading\n}".into()),
                Block::Paragraph { text: vec![plain("a quote on two lines")], quiet: true },
                Block::Rule,
                Block::Heading { level: 3, text: vec![plain("Deeper")] },
            ]
        );
        assert_eq!(preview("---\n---\n```\nnever closed\n"), [Block::Code("never closed".into())]);
    }

    #[test]
    fn a_file_whose_frontmatter_does_not_read_is_all_body() {
        assert_eq!(preview("no frontmatter\n# Title\nbody\n"), [paragraph("no frontmatter"), paragraph("body")]);
    }
}
