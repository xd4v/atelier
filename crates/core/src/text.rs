//! Line handling shared by the task file reader and its editors. Lines keep their exact bytes:
//! `content` excludes the line ending, `end` includes it, so splicing by range never changes a
//! line ending or a missing final newline.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Line<'a> {
    /// Byte offset of the line's first byte.
    pub start: usize,
    /// The line without its `\n` or `\r\n`.
    pub content: &'a str,
    /// Byte offset just past the line ending (or the end of the text for a last line without one).
    pub end: usize,
}

impl Line<'_> {
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }

    pub fn has_ending(&self) -> bool {
        self.end > self.start + self.content.len()
    }
}

/// The lines of `text` from byte offset `from`.
pub(crate) fn lines_from(text: &str, from: usize) -> impl Iterator<Item = Line<'_>> {
    let mut start = from;
    std::iter::from_fn(move || {
        if start >= text.len() {
            return None;
        }
        let rest = &text[start..];
        let (content, end) = match rest.find('\n') {
            Some(i) => (rest[..i].strip_suffix('\r').unwrap_or(&rest[..i]), start + i + 1),
            None => (rest, text.len()),
        };
        let line = Line { start, content, end };
        start = end;
        Some(line)
    })
}

/// The line ending a file uses, taken from its first line: new lines match it.
pub(crate) fn line_ending(text: &str) -> &'static str {
    match text.find('\n') {
        Some(i) if text[..i].ends_with('\r') => "\r\n",
        _ => "\n",
    }
}

/// `text` with the bytes in `range` replaced by `with`.
pub(crate) fn splice(text: &str, range: Range<usize>, with: &str) -> String {
    let mut out = String::with_capacity(text.len() + with.len());
    out.push_str(&text[..range.start]);
    out.push_str(with);
    out.push_str(&text[range.end..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_their_endings_out_of_content() {
        let text = "a\r\nb\nc";
        let lines: Vec<_> = lines_from(text, 0).collect();
        assert_eq!(lines.iter().map(|l| l.content).collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(lines.iter().map(|l| l.range()).collect::<Vec<_>>(), [0..3, 3..5, 5..6]);
        assert!(lines[0].has_ending() && lines[1].has_ending() && !lines[2].has_ending());
    }

    #[test]
    fn detects_crlf_from_the_first_line() {
        assert_eq!(line_ending("---\r\nx\n"), "\r\n");
        assert_eq!(line_ending("---\nx\r\n"), "\n");
        assert_eq!(line_ending("---"), "\n");
    }
}
