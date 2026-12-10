//! Markdown, a line at a time.

use std::ops::Range;

use super::{Kind, Token, bare, skip_spaces, space};

/// What a line of markdown starts in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Markdown {
    /// The file's first line, where a front matter may open.
    #[default]
    Start,
    Body,
    FrontMatter,
    /// A fenced block's lines, until a fence of its `mark` (`` ` `` or `~`) as long at least.
    Fence {
        mark: u8,
        len: u8,
    },
    /// An HTML comment's lines, until `-->`.
    Comment,
}

/// The tokens of one line of markdown, and what the next line starts in. Read forgivingly: a mark
/// never closed is text.
pub fn markdown(line: &str, state: &mut Markdown) -> Vec<Token> {
    let line = bare(line);
    let b = line.as_bytes();
    let end = line.trim_end().len();
    let indent = skip_spaces(b, 0, end);
    let mut out = Vec::new();
    match *state {
        Markdown::Start => {
            *state = Markdown::Body;
            if &line[..end] == "---" {
                *state = Markdown::FrontMatter;
                out.push((0..end, Kind::Mark));
                return out;
            }
        }
        Markdown::FrontMatter => {
            if matches!(&line[..end], "---" | "...") {
                *state = Markdown::Body;
            }
            push(&mut out, indent..end, Kind::Mark);
            return out;
        }
        Markdown::Fence { mark, len } => {
            let closes =
                fence(b, indent, end).is_some_and(|(m, l, info)| m == mark && l >= usize::from(len) && info == end);
            if closes {
                *state = Markdown::Body;
            }
            push(&mut out, indent..end, if closes { Kind::Mark } else { Kind::Literal });
            return out;
        }
        Markdown::Comment => {
            let Some(close) = find(b, b"-->", 0, end) else {
                push(&mut out, indent..end, Kind::Comment);
                return out;
            };
            out.push((indent..close + 3, Kind::Comment));
            *state = Markdown::Body;
            inline(b, close + 3, end, &mut out);
            return out;
        }
        Markdown::Body => {}
    }
    // A comment that opens its line runs on to its `-->`; inside a line, it closes on it.
    if b[indent..end].starts_with(b"<!--") && find(b, b"-->", indent + 4, end).is_none() {
        *state = Markdown::Comment;
        out.push((indent..end, Kind::Comment));
        return out;
    }
    if let Some((mark, len, _)) = fence(b, indent, end) {
        *state = Markdown::Fence { mark, len: len.min(u8::MAX as usize) as u8 };
        out.push((indent..end, Kind::Mark));
        return out;
    }
    if let Some(hashes) = heading_level(b, indent, end) {
        let text = skip_spaces(b, indent + hashes, end);
        out.push((indent..(indent + hashes + 1).min(end), Kind::Mark));
        push(&mut out, text..end, Kind::Heading);
        return out;
    }
    if rule(&b[indent..end]) {
        out.push((indent..end, Kind::Mark));
        return out;
    }
    let mut at = indent;
    while at < end && b[at] == b'>' {
        out.push((at..at + 1, Kind::Mark));
        at = skip_spaces(b, at + 1, end);
    }
    if let Some(marker) = list_marker(b, at, end) {
        out.push((at..marker, Kind::Mark));
        at = skip_spaces(b, marker, end);
        if b[at..end].len() >= 3
            && matches!(&b[at..at + 3], b"[ ]" | b"[x]" | b"[X]")
            && (at + 3 == end || space(b[at + 3]))
        {
            out.push((at..at + 3, Kind::Mark));
            at = skip_spaces(b, at + 3, end);
        }
    }
    inline(b, at, end, &mut out);
    out
}

fn push(out: &mut Vec<Token>, range: Range<usize>, kind: Kind) {
    if !range.is_empty() {
        out.push((range, kind));
    }
}

/// Where `needle` is first found in `b[from..end]`.
fn find(b: &[u8], needle: &[u8], from: usize, end: usize) -> Option<usize> {
    b.get(from..end)?.windows(needle.len()).position(|w| w == needle).map(|i| from + i)
}

/// A fence at `at`: its mark, its length, and where its info string starts.
fn fence(b: &[u8], at: usize, end: usize) -> Option<(u8, usize, usize)> {
    let mark = *b.get(at).filter(|c| matches!(c, b'`' | b'~'))?;
    let len = b[at..end].iter().take_while(|c| **c == mark).count();
    (len >= 3).then(|| (mark, len, skip_spaces(b, at + len, end)))
}

/// A heading's level, when `b[at..end]` opens with one: `#` to `######`, then a space or nothing.
/// The preview's headings are read by it too.
pub(crate) fn heading_level(b: &[u8], at: usize, end: usize) -> Option<usize> {
    let hashes = b[at..end].iter().take_while(|c| **c == b'#').count();
    ((1..=6).contains(&hashes) && (at + hashes == end || space(b[at + hashes]))).then_some(hashes)
}

/// A fence opening `line` (its indent taken off): its mark, its length, and whether nothing
/// follows it, as a fence that closes. The task file's sections skip fenced lines by it.
pub(crate) fn fence_of(line: &str) -> Option<(u8, usize, bool)> {
    let end = line.trim_end().len();
    fence(line.as_bytes(), 0, end).map(|(mark, len, info)| (mark, len, info == end))
}

/// `---`, `***` or `___`, spaces allowed between. The preview's rules are read by it too.
pub(crate) fn rule(b: &[u8]) -> bool {
    let mut marks = b.iter().filter(|c| !space(**c));
    let Some(first) = marks.next().filter(|c| matches!(c, b'-' | b'*' | b'_')) else { return false };
    let mut count = 1;
    for c in marks {
        if c != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

/// Where a list's marker at `at` ends: `-`, `*`, `+` or `1.`, `1)`, a space after.
fn list_marker(b: &[u8], at: usize, end: usize) -> Option<usize> {
    let after = match b.get(at)? {
        b'-' | b'*' | b'+' => at + 1,
        _ => {
            let digits = b[at..end].iter().take_while(|c| c.is_ascii_digit()).count();
            let mark = at + digits;
            (digits > 0 && mark < end && matches!(b[mark], b'.' | b')')).then_some(mark + 1)?
        }
    };
    (after < end && space(b[after])).then_some(after)
}

/// A line's text from `at`: comments, code, strong, emphasis and links.
fn inline(b: &[u8], at: usize, end: usize, out: &mut Vec<Token>) {
    if at >= end || !b[at..end].iter().any(|c| matches!(c, b'`' | b'*' | b'_' | b'[' | b'<')) {
        return;
    }
    Marks::new(b, at, end).spans(at, end, None, out);
}

/// Where in a line each mark a span closes on is, found once: the next one is then a binary
/// search, so marks never closed (a log's `[INFO]`) cost no more than the rest. Code is found
/// first, as it wins over every other mark inside it.
struct Marks<'a> {
    b: &'a [u8],
    /// Each code span: its opening run, its text, its closing run.
    code: Vec<(Range<usize>, Range<usize>, Range<usize>)>,
    /// `*` and `_` alone, `**` and `__`, `]` and `)`, outside code.
    star: Vec<usize>,
    under: Vec<usize>,
    stars: Vec<usize>,
    unders: Vec<usize>,
    bracket: Vec<usize>,
    paren: Vec<usize>,
}

impl<'a> Marks<'a> {
    fn new(b: &'a [u8], from: usize, end: usize) -> Marks<'a> {
        let mut marks = Marks {
            b,
            code: Vec::new(),
            star: Vec::new(),
            under: Vec::new(),
            stars: Vec::new(),
            unders: Vec::new(),
            bracket: Vec::new(),
            paren: Vec::new(),
        };
        let run = |at: usize, c: u8| b[at..end].iter().take_while(|x| **x == c).count();
        // Each backtick run, by length, where it starts: a run closes the first one after it of
        // the same length.
        let mut ticks: Vec<(usize, usize)> = Vec::new();
        let mut at = from;
        while at < end {
            if b[at] == b'`' {
                let n = run(at, b'`');
                ticks.push((at, n));
                at += n;
            } else {
                at += 1;
            }
        }
        // For each run, the next of its length, found from the end in one pass: pairing them
        // stays linear however many runs are never closed.
        if ticks.len() > 1 {
            let mut next_of_length = vec![None; ticks.len()];
            let mut last_of_length = std::collections::HashMap::new();
            for (i, (_, n)) in ticks.iter().enumerate().rev() {
                next_of_length[i] = last_of_length.insert(*n, i);
            }
            let mut i = 0;
            while i < ticks.len() {
                let (open, n) = ticks[i];
                match next_of_length[i] {
                    Some(j) => {
                        let close = ticks[j].0;
                        marks.code.push((open..open + n, open + n..close, close..close + n));
                        i = j + 1;
                    }
                    None => i += 1,
                }
            }
        }
        let mut at = from;
        while at < end {
            if let Some(code) = marks.code_at(at) {
                at = code.2.end;
                continue;
            }
            match b[at] {
                c @ (b'*' | b'_') => {
                    let n = run(at, c);
                    let (one, two) = if c == b'*' {
                        (&mut marks.star, &mut marks.stars)
                    } else {
                        (&mut marks.under, &mut marks.unders)
                    };
                    match n {
                        1 => one.push(at),
                        2 => two.push(at),
                        _ => {}
                    }
                    at += n;
                    continue;
                }
                b']' => marks.bracket.push(at),
                b')' => marks.paren.push(at),
                _ => {}
            }
            at += 1;
        }
        marks
    }

    /// The code span opening at `at`, or holding it.
    fn code_at(&self, at: usize) -> Option<&(Range<usize>, Range<usize>, Range<usize>)> {
        let i = self.code.partition_point(|(open, _, _)| open.start <= at);
        self.code[..i].last().filter(|(open, _, close)| open.start <= at && at < close.end)
    }

    /// The first of `positions` at `from` or after, before `end`.
    fn next(positions: &[usize], from: usize, end: usize) -> Option<usize> {
        positions.get(positions.partition_point(|at| *at < from)).copied().filter(|at| *at < end)
    }

    /// The spans of `b[from..end]`, text a reader says nothing of taking `base`.
    fn spans(&self, from: usize, end: usize, base: Option<Kind>, out: &mut Vec<Token>) {
        let b = self.b;
        let word = |at: usize| b.get(at).is_some_and(|c| c.is_ascii_alphanumeric());
        let mut text = from;
        let mut at = from;
        let flush = |out: &mut Vec<Token>, text: usize, at: usize| {
            if let Some(kind) = base {
                push(out, text..at, kind);
            }
        };
        while at < end {
            if let Some((open, inner, close)) =
                self.code_at(at).filter(|(open, _, close)| open.start == at && close.end <= end)
            {
                flush(out, text, at);
                out.push((open.clone(), Kind::Mark));
                push(out, inner.clone(), Kind::Literal);
                out.push((close.clone(), Kind::Mark));
                at = close.end;
                text = at;
                continue;
            }
            if base.is_none()
                && b[at..end].starts_with(b"<!--")
                && let Some(close) = find(b, b"-->", at + 4, end)
            {
                flush(out, text, at);
                out.push((at..close + 3, Kind::Comment));
                at = close + 3;
                text = at;
                continue;
            }
            let opens = |n: usize| b.get(at + n).is_some_and(|c| !space(*c));
            let closer = match b[at] {
                b'*' | b'_' if b.get(at + 1) == Some(&b[at]) && opens(2) => {
                    let twos = if b[at] == b'*' { &self.stars } else { &self.unders };
                    Marks::next(twos, at + 2, end)
                        .filter(|close| *close > at + 2 && !space(b[close - 1]))
                        .map(|close| (2, close, Kind::Strong))
                }
                b'*' if opens(1) => Marks::next(&self.star, at + 1, end)
                    .filter(|close| !space(b[close - 1]))
                    .map(|close| (1, close, Kind::Emphasis)),
                b'_' if opens(1) && !(at > 0 && word(at - 1)) => Marks::next(&self.under, at + 1, end)
                    .filter(|close| !space(b[close - 1]) && !word(close + 1))
                    .map(|close| (1, close, Kind::Emphasis)),
                _ => None,
            };
            if let Some((n, close, kind)) = closer {
                flush(out, text, at);
                out.push((at..at + n, Kind::Mark));
                self.spans(at + n, close, Some(kind), out);
                out.push((close..close + n, Kind::Mark));
                at = close + n;
                text = at;
                continue;
            }
            let image = b[at] == b'!' && b.get(at + 1) == Some(&b'[');
            if b[at] == b'[' || image {
                let open = at + 1 + usize::from(image);
                let link = Marks::next(&self.bracket, open, end)
                    .filter(|close| b.get(close + 1) == Some(&b'('))
                    .and_then(|close| Marks::next(&self.paren, close + 2, end).map(|paren| (close, paren)));
                if let Some((close, paren)) = link {
                    flush(out, text, at);
                    out.push((at..open, Kind::Mark));
                    self.spans(open, close, Some(Kind::Link), out);
                    out.push((close..paren + 1, Kind::Mark));
                    at = paren + 1;
                    text = at;
                    continue;
                }
            }
            at += 1;
        }
        flush(out, text, end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;

    /// Each line's tokens as their text and kind, the file read from its top.
    fn read(text: &str) -> Vec<Vec<(&str, Kind)>> {
        let mut state = Markdown::Start;
        text.split('\n')
            .map(|line| markdown(line, &mut state).into_iter().map(|(range, kind)| (&line[range], kind)).collect())
            .collect()
    }

    /// One line, in the body.
    fn line(line: &str) -> Vec<(&str, Kind)> {
        markdown(line, &mut Markdown::Body).into_iter().map(|(range, kind)| (&line[range], kind)).collect()
    }

    #[test]
    fn a_heading() {
        assert_eq!(line("## Spec"), [("## ", Mark), ("Spec", Heading)]);
        assert_eq!(line("# Notes on `core`"), [("# ", Mark), ("Notes on `core`", Heading)]);
        assert_eq!(line("#"), [("#", Mark)]);
        // No space after the hashes: text.
        assert_eq!(line("#hashtag"), []);
        assert_eq!(line("####### seven"), []);
    }

    #[test]
    fn the_front_matter_is_only_at_the_top() {
        let lines = read("---\nstatus: done\n---\n\nstatus: done\n---\nafter");
        assert_eq!(lines[0], [("---", Mark)]);
        assert_eq!(lines[1], [("status: done", Mark)]);
        assert_eq!(lines[2], [("---", Mark)]);
        assert_eq!(lines[4], [], "after the front matter, text");
        assert_eq!(lines[5], [("---", Mark)], "a rule");
        assert_eq!(lines[6], []);
        // Not on the first line: a rule, and what follows is text.
        let lines = read("text\n---\nstatus: done");
        assert_eq!(lines[1], [("---", Mark)]);
        assert_eq!(lines[2], []);
    }

    #[test]
    fn a_fence_opening_and_closing_changes_the_lines_between() {
        let lines = read("```rust\nlet a = **b**;\n\n```\n**b**");
        assert_eq!(lines[0], [("```rust", Mark)]);
        assert_eq!(lines[1], [("let a = **b**;", Literal)]);
        assert_eq!(lines[2], []);
        assert_eq!(lines[3], [("```", Mark)]);
        assert_eq!(lines[4], [("**", Mark), ("b", Strong), ("**", Mark)]);
        // Closed only by its own mark, as long at least; indented in a list too.
        let lines = read("  ~~~~\n```\n~~~\n  ~~~~~\nx");
        assert_eq!(lines[1], [("```", Literal)]);
        assert_eq!(lines[2], [("~~~", Literal)]);
        assert_eq!(lines[3], [("~~~~~", Mark)]);
        assert_eq!(lines[4], []);
    }

    #[test]
    fn inline_code_wins_over_a_star_inside_it() {
        assert_eq!(line("a `b*c*d` e"), [("`", Mark), ("b*c*d", Literal), ("`", Mark)]);
        assert_eq!(
            line("*a `b*` c*"),
            [("*", Mark), ("a ", Emphasis), ("`", Mark), ("b*", Literal), ("`", Mark), (" c", Emphasis), ("*", Mark)]
        );
        assert_eq!(line("``a ` b``"), [("``", Mark), ("a ` b", Literal), ("``", Mark)]);
        // Never closed: text.
        assert_eq!(line("a ` b"), []);
    }

    #[test]
    fn strong_emphasis_and_links() {
        assert_eq!(line("**blur together**."), [("**", Mark), ("blur together", Strong), ("**", Mark)]);
        assert_eq!(
            line("an *aside* and _another_"),
            [("*", Mark), ("aside", Emphasis), ("*", Mark), ("_", Mark), ("another", Emphasis), ("_", Mark)]
        );
        // An underscore in a word is the word's; a star with a space after opens nothing.
        assert_eq!(line("snake_case_name and 2 * 3 * 4"), []);
        assert_eq!(line("see [the guide](docs/a.md)."), [("[", Mark), ("the guide", Link), ("](docs/a.md)", Mark)]);
        assert_eq!(line("![shot](a.png)"), [("![", Mark), ("shot", Link), ("](a.png)", Mark)]);
        assert_eq!(line("[not a link] here"), []);
    }

    #[test]
    fn list_markers_quotes_and_rules() {
        assert_eq!(line("- Tokenizers in `core`"), [("-", Mark), ("`", Mark), ("core", Literal), ("`", Mark)]);
        assert_eq!(line("  12. twelfth"), [("12.", Mark)]);
        assert_eq!(line("* [x] done"), [("*", Mark), ("[x]", Mark)]);
        assert_eq!(line("> Tone does the work."), [(">", Mark)]);
        assert_eq!(line("***"), [("***", Mark)]);
        assert_eq!(line("-not a list"), []);
    }

    #[test]
    fn an_html_comment_over_several_lines() {
        let lines = read("<!-- the agent\nmoves **the** task\n--> b **c**\na <!-- one --> b");
        assert_eq!(lines[0], [("<!-- the agent", Comment)]);
        assert_eq!(lines[1], [("moves **the** task", Comment)]);
        assert_eq!(lines[2], [("-->", Comment), ("**", Mark), ("c", Strong), ("**", Mark)]);
        assert_eq!(lines[3], [("<!-- one -->", Comment)]);
        // Opened inside a line and not closed on it: text, as a paragraph's.
        let lines = read("not <!-- a comment\n**b**");
        assert_eq!(lines[0], []);
        assert_eq!(lines[1], [("**", Mark), ("b", Strong), ("**", Mark)]);
    }

    #[test]
    fn marks_never_closed_cost_no_more_than_text() {
        let line = "` `` [INFO] *a _b **c ".repeat(5_000);
        let started = std::time::Instant::now();
        let tokens = markdown(&line, &mut Markdown::Body);
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_millis(100), "{took:?}");
        assert!(tokens.iter().all(|(range, _)| range.end <= line.len()));
    }
}
