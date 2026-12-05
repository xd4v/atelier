//! The body of a task file: its `# title` and its `##` sections (decisions.md §3). Headings inside
//! code fences are text, not headings, so a spec can quote markdown safely.

use std::ops::Range;

use crate::text::{line_ending, lines_from, splice};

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

    fn content<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
        body(raw).named(name).map(|s| &raw[s.content.clone()])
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
        assert_eq!(content(FILE, "Spec"), Some("Do it.\n\n```md\n## Not a section\n```\n### Detail\n\n"));
        assert_eq!(content(FILE, "Commands"), Some(""));
        assert_eq!(content(FILE, "Work log"), None);
        assert_eq!(content("---\n---\n## work LOG\nx\n", "Work log"), Some("x\n"));
    }

    #[test]
    fn tilde_fences_and_longer_closing_fences_count() {
        let raw = "---\n---\n## Spec\n~~~\n## no\n~~~~\n## Commands\n";
        assert_eq!(content(raw, "Spec"), Some("~~~\n## no\n~~~~\n"));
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
}
