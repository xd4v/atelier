//! The body of a task file: its `# title` and its `##` sections (decisions.md §3). Headings inside
//! code fences are text, not headings, so a spec can quote markdown safely.

use std::ops::Range;

use crate::text::{Line, line_ending, lines_from, splice};

/// The sections Atelier knows, in the order a task file lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Spec,
    WorkLog,
    Decisions,
    Commands,
}

impl Section {
    pub const ALL: [Section; 4] = [Section::Spec, Section::WorkLog, Section::Decisions, Section::Commands];

    pub fn heading(self) -> &'static str {
        match self {
            Section::Spec => "Spec",
            Section::WorkLog => "Work log",
            Section::Decisions => "Decisions",
            Section::Commands => "Commands",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Body {
    pub title: Option<Title>,
    pub sections: Vec<SectionSpan>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Title {
    pub text: String,
    /// The heading line, without its line ending.
    pub line: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SectionSpan {
    pub name: String,
    /// The `## ` line, with its line ending.
    pub heading: Range<usize>,
    /// Everything after the heading, up to the next `#` or `##` heading or the end of the file.
    pub content: Range<usize>,
}

impl Body {
    pub fn section(&self, section: Section) -> Option<&SectionSpan> {
        self.named(section.heading())
    }

    /// The section under `## <name>`, its name in any case.
    pub fn named(&self, name: &str) -> Option<&SectionSpan> {
        let name = name.trim();
        self.sections.iter().find(|s| s.name.trim().eq_ignore_ascii_case(name))
    }
}

pub(crate) fn parse(raw: &str, body_start: usize) -> Body {
    let mut title = None;
    let mut sections: Vec<SectionSpan> = Vec::new();
    let mut fence: Option<(char, usize)> = None;

    for line in lines_from(raw, body_start) {
        let trimmed = line.content.trim_start_matches(' ');
        let indented = line.content.len() - trimmed.len();
        if let Some((mark, len)) = fence_marker(trimmed).filter(|_| indented <= 3) {
            match fence {
                None => fence = Some((mark, len)),
                Some((open, open_len)) if open == mark && len >= open_len && trimmed[len..].trim().is_empty() => {
                    fence = None
                }
                Some(_) => {}
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        let level = if line.content.starts_with("# ") {
            1
        } else if line.content.starts_with("## ") {
            2
        } else {
            continue;
        };
        if let Some(open) = sections.last_mut()
            && open.content.end == raw.len()
        {
            open.content.end = line.start;
        }
        let text = line.content[level + 1..].trim().trim_end_matches('#').trim_end();
        if level == 1 {
            if title.is_none() {
                title = Some(Title { text: text.to_string(), line: line.start..line.start + line.content.len() });
            }
        } else {
            sections.push(SectionSpan { name: text.to_string(), heading: line.range(), content: line.end..raw.len() });
        }
    }
    Body { title, sections }
}

/// The fence character and run length when `line` opens or closes a code fence.
fn fence_marker(line: &str) -> Option<(char, usize)> {
    let mark = line.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let len = line.chars().take_while(|c| *c == mark).count();
    (len >= 3).then_some((mark, len))
}

/// `raw` with its title set: the `# ` line is rewritten, or added at the top of the body.
pub(crate) fn set_title(raw: &str, body_start: usize, body: &Body, title: &str) -> String {
    let eol = line_ending(raw);
    if let Some(existing) = &body.title {
        return splice(raw, existing.line.clone(), &format!("# {title}"));
    }
    let mut blank_before = false;
    for line in lines_from(raw, body_start) {
        if line.content.trim().is_empty() {
            blank_before = true;
            continue;
        }
        let lead = if blank_before { "" } else { eol };
        return splice(raw, line.start..line.start, &format!("{lead}# {title}{eol}{eol}"));
    }
    let mut out = with_blank_line_at_end(raw, eol);
    out.push_str(&format!("# {title}{eol}"));
    out
}

/// `raw` with `line` added at the end of `section`, which is created in its place if missing.
pub(crate) fn append_line(raw: &str, body: &Body, section: Section, line: &str) -> String {
    let eol = line_ending(raw);
    let Some(span) = body.section(section) else {
        return create_section(raw, body, section, line);
    };
    let last = lines_from(raw, span.content.start)
        .take_while(|l| l.end <= span.content.end)
        .filter(|l| !l.content.trim().is_empty())
        .last()
        .or_else(|| lines_from(raw, span.heading.start).next())
        .expect("a section has its heading line");
    insert_after(raw, last, line, eol)
}

/// `raw` with the content of `section` replaced by `content`, the section created if missing.
pub(crate) fn write_section(raw: &str, body: &Body, section: Section, content: &str) -> String {
    let eol = line_ending(raw);
    let Some(span) = body.section(section) else {
        return create_section(raw, body, section, content);
    };
    let content = normalized(content, eol);
    let heading = lines_from(raw, span.heading.start).next().expect("a section has its heading line");
    let mut replacement = if heading.has_ending() { String::new() } else { eol.to_string() };
    if !content.is_empty() {
        replacement.push_str(&content);
        replacement.push_str(eol);
    }
    if span.content.end < raw.len() {
        replacement.push_str(eol);
    }
    splice(raw, span.content.clone(), &replacement)
}

/// Adds `section` with `content` before the next known section that follows it in the file's
/// order, or at the end.
fn create_section(raw: &str, body: &Body, section: Section, content: &str) -> String {
    let eol = line_ending(raw);
    let content = normalized(content, eol);
    let block = if content.is_empty() {
        format!("## {}{eol}", section.heading())
    } else {
        format!("## {}{eol}{content}{eol}", section.heading())
    };
    let later = Section::ALL.iter().skip_while(|s| **s != section).skip(1);
    if let Some(next) = later.filter_map(|s| body.section(*s)).map(|s| s.heading.start).min() {
        return splice(raw, next..next, &format!("{block}{eol}"));
    }
    let mut out = with_blank_line_at_end(raw, eol);
    out.push_str(&block);
    out
}

fn insert_after(raw: &str, line: Line<'_>, text: &str, eol: &str) -> String {
    if line.has_ending() {
        splice(raw, line.end..line.end, &format!("{text}{eol}"))
    } else {
        splice(raw, line.end..line.end, &format!("{eol}{text}"))
    }
}

/// `raw` ending in a blank line, so a new block added after it stands apart.
fn with_blank_line_at_end(raw: &str, eol: &str) -> String {
    let mut out = raw.to_string();
    if !out.ends_with('\n') {
        out.push_str(eol);
    }
    if !out.ends_with(&format!("{eol}{eol}")) {
        out.push_str(eol);
    }
    out
}

/// `content` with the file's line endings and no trailing blank lines.
fn normalized(content: &str, eol: &str) -> String {
    content.lines().collect::<Vec<_>>().join(eol).trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "---\nstatus: todo\n---\n\n# Fix token refresh race #\n\n## Spec\nDo it.\n\n```md\n## Not a section\n```\n### Detail\n\n## Decisions\n- 2026-12-01: one\n\n## Commands\n";

    fn body_start(raw: &str) -> usize {
        raw.match_indices("---").nth(1).map(|(i, _)| raw[i..].find('\n').map_or(raw.len(), |n| i + n + 1)).unwrap()
    }

    fn body(raw: &str) -> Body {
        parse(raw, body_start(raw))
    }

    fn content(raw: &str, section: Section) -> Option<&str> {
        body(raw).section(section).map(|s| &raw[s.content.clone()])
    }

    #[test]
    fn the_title_is_the_first_h1() {
        assert_eq!(body(FILE).title.map(|t| t.text), Some("Fix token refresh race".to_string()));
        assert_eq!(body("---\n---\n#Not a heading\n## Spec\n").title, None);
    }

    #[test]
    fn sections_run_to_the_next_heading_and_skip_fenced_ones() {
        let names: Vec<_> = body(FILE).sections.into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Spec", "Decisions", "Commands"]);
        assert_eq!(content(FILE, Section::Spec), Some("Do it.\n\n```md\n## Not a section\n```\n### Detail\n\n"));
        assert_eq!(content(FILE, Section::Commands), Some(""));
        assert_eq!(content(FILE, Section::WorkLog), None);
        assert_eq!(content("---\n---\n## work LOG\nx\n", Section::WorkLog), Some("x\n"));
    }

    #[test]
    fn tilde_fences_and_longer_closing_fences_count() {
        let raw = "---\n---\n## Spec\n~~~\n## no\n~~~~\n## Commands\n";
        assert_eq!(content(raw, Section::Spec), Some("~~~\n## no\n~~~~\n"));
    }

    #[test]
    fn set_title_rewrites_its_line() {
        let out = set_title(FILE, body_start(FILE), &body(FILE), "Fix the refresh race");
        assert_eq!(out, FILE.replace("# Fix token refresh race #\n", "# Fix the refresh race\n"));
    }

    #[test]
    fn set_title_adds_one_when_missing() {
        let raw = "---\nstatus: todo\n---\n\n## Spec\n";
        assert_eq!(set_title(raw, body_start(raw), &body(raw), "New"), "---\nstatus: todo\n---\n\n# New\n\n## Spec\n");
        let raw = "---\r\n---\r\n## Spec\r\n";
        assert_eq!(set_title(raw, body_start(raw), &body(raw), "New"), "---\r\n---\r\n\r\n# New\r\n\r\n## Spec\r\n");
        let raw = "---\n---";
        assert_eq!(set_title(raw, body_start(raw), &body(raw), "New"), "---\n---\n\n# New\n");
    }

    #[test]
    fn append_goes_after_the_last_line_of_the_section() {
        let out = append_line(FILE, &body(FILE), Section::Decisions, "- 2026-12-02: two");
        assert_eq!(out, FILE.replace("- 2026-12-01: one\n", "- 2026-12-01: one\n- 2026-12-02: two\n"));
    }

    #[test]
    fn append_to_an_empty_section_goes_under_its_heading() {
        let out = append_line(FILE, &body(FILE), Section::Commands, "- `cargo test` · ok");
        assert_eq!(out, format!("{FILE}- `cargo test` · ok\n"));
        let raw = "---\n---\n## Decisions";
        assert_eq!(append_line(raw, &body(raw), Section::Decisions, "- x"), "---\n---\n## Decisions\n- x");
    }

    #[test]
    fn append_creates_a_missing_section_in_its_place() {
        let raw = "---\n---\n\n## Spec\nx\n\n## Commands\n- y\n";
        let out = append_line(raw, &body(raw), Section::Decisions, "- d");
        assert_eq!(out, "---\n---\n\n## Spec\nx\n\n## Decisions\n- d\n\n## Commands\n- y\n");

        let raw = "---\r\n---\r\n\r\n## Spec\r\nx";
        let out = append_line(raw, &body(raw), Section::Decisions, "- d");
        assert_eq!(out, "---\r\n---\r\n\r\n## Spec\r\nx\r\n\r\n## Decisions\r\n- d\r\n");
    }

    #[test]
    fn write_section_replaces_only_its_content() {
        let raw = "---\n---\n## Spec\nkeep\n\n## Commands\n- old\n- older\n\n## Notes\nmine\n";
        let out = write_section(raw, &body(raw), Section::Commands, "- new\n");
        assert_eq!(out, "---\n---\n## Spec\nkeep\n\n## Commands\n- new\n\n## Notes\nmine\n");
        let out = write_section(raw, &body(raw), Section::Commands, "");
        assert_eq!(out, "---\n---\n## Spec\nkeep\n\n## Commands\n\n## Notes\nmine\n");
    }

    #[test]
    fn write_section_at_the_end_and_when_missing() {
        let out = write_section(FILE, &body(FILE), Section::Commands, "- a\r\n- b\n\n");
        assert_eq!(out, format!("{FILE}- a\n- b\n"));
        let raw = "---\n---\n\n## Spec\nx\n";
        let out = write_section(raw, &body(raw), Section::WorkLog, "Done.");
        assert_eq!(out, "---\n---\n\n## Spec\nx\n\n## Work log\nDone.\n");
    }
}
