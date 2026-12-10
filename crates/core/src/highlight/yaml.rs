//! YAML, a line at a time.

use super::{Kind, Token, bare, skip_spaces, space};

/// What a line of YAML starts in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Yaml {
    #[default]
    Plain,
    /// A block scalar's lines (after `key: |`): every line indented past `parent`, the column of
    /// what holds it, and blank lines.
    Block { parent: usize },
}

/// The tokens of one line of YAML, and what the next line starts in. Read forgivingly: what is
/// not YAML reads as a value, never as an error.
pub fn yaml(line: &str, state: &mut Yaml) -> Vec<Token> {
    let line = bare(line);
    let b = line.as_bytes();
    let end = line.trim_end().len();
    let indent = skip_spaces(b, 0, end);
    let mut out = Vec::new();
    if let Yaml::Block { parent } = *state {
        if indent == end {
            return out;
        }
        if indent > parent {
            out.push((indent..end, Kind::Value));
            return out;
        }
        *state = Yaml::Plain;
    }
    if indent == end {
        return out;
    }
    if indent == 0 && matches!(&line[..end], "---" | "...") {
        out.push((0..end, Kind::Mark));
        return out;
    }
    // What a block scalar on this line is held by: its key, else its list item, else the line.
    let (mut at, mut parent) = (indent, indent);
    while b[at] == b'-' && (at + 1 == end || space(b[at + 1])) {
        out.push((at..at + 1, Kind::Mark));
        parent = at;
        at = skip_spaces(b, at + 1, end);
        if at == end {
            return out;
        }
    }
    if let Some((key, colon)) = key(b, at, end) {
        out.push((key, Kind::Key));
        out.push((colon..colon + 1, Kind::Mark));
        parent = at;
        at = skip_spaces(b, colon + 1, end);
    }
    if value(b, at, end, &mut out) {
        *state = Yaml::Block { parent };
    }
    out
}

/// A `#` that starts a comment: at the start, or after a space.
fn comment_at(b: &[u8], at: usize) -> bool {
    b[at] == b'#' && (at == 0 || space(b[at - 1]))
}

/// A `:` that ends a key: followed by a space or the end (in a flow, by its marks too).
fn colon_at(b: &[u8], at: usize, end: usize, flow: bool) -> bool {
    b[at] == b':' && (at + 1 == end || space(b[at + 1]) || (flow && matches!(b[at + 1], b',' | b']' | b'}')))
}

/// Where the quoted string opening at `at` ends (after its closing quote), or the end when it is
/// never closed. `\"` escapes in double quotes, `''` in single ones.
fn quoted_end(b: &[u8], at: usize, end: usize) -> usize {
    let quote = b[at];
    let mut i = at + 1;
    while i < end {
        match b[i] {
            b'\\' if quote == b'"' => i += 1,
            c if c == quote => {
                if quote == b'\'' && b.get(i + 1) == Some(&b'\'') {
                    i += 1;
                } else {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    end
}

/// The key starting at `at`, and its `:`.
fn key(b: &[u8], at: usize, end: usize) -> Option<(std::ops::Range<usize>, usize)> {
    match b[at] {
        b'"' | b'\'' => {
            let close = quoted_end(b, at, end);
            let colon = skip_spaces(b, close, end);
            (colon < end && colon_at(b, colon, end, false)).then_some((at..close, colon))
        }
        b'[' | b'{' | b'&' | b'*' | b'!' | b'|' | b'>' | b'#' => None,
        _ => {
            let colon = (at..end).take_while(|i| !comment_at(b, *i)).find(|i| colon_at(b, *i, end, false))?;
            let key_end = at + trim_end_len(&b[at..colon]);
            Some((at..key_end, colon))
        }
    }
}

fn trim_end_len(b: &[u8]) -> usize {
    b.iter().rposition(|c| !space(*c)).map_or(0, |i| i + 1)
}

/// Anchors, aliases and tags (`&base`, `*base`, `!!str`) from `at`: marks. Where they end.
fn properties(b: &[u8], mut at: usize, end: usize, out: &mut Vec<Token>) -> usize {
    while at < end && matches!(b[at], b'&' | b'*' | b'!') {
        let stop = (at..end).find(|i| space(b[*i]) || matches!(b[*i], b',' | b']' | b'}')).unwrap_or(end);
        out.push((at..stop, Kind::Mark));
        at = skip_spaces(b, stop, end);
    }
    at
}

/// A key's or a list item's value from `at`: whether it opens a block scalar.
fn value(b: &[u8], at: usize, end: usize, out: &mut Vec<Token>) -> bool {
    let mut at = properties(b, at, end, out);
    if at == end {
        return false;
    }
    match b[at] {
        b'|' | b'>' => {
            let stop = (at + 1..end).find(|i| !matches!(b[*i], b'-' | b'+' | b'0'..=b'9')).unwrap_or(end);
            if stop == end || space(b[stop]) {
                out.push((at..stop, Kind::Mark));
                comment(b, skip_spaces(b, stop, end), end, out);
                return true;
            }
        }
        b'"' | b'\'' => {
            let close = quoted_end(b, at, end);
            out.push((at..close, Kind::Literal));
            at = skip_spaces(b, close, end);
        }
        b'[' | b'{' => {
            flow(b, at, end, out);
            return false;
        }
        _ => {}
    }
    plain(b, at, end, out);
    false
}

/// A plain value from `at` to the end or a comment, then the comment.
fn plain(b: &[u8], at: usize, end: usize, out: &mut Vec<Token>) {
    let stop = (at..end).find(|i| comment_at(b, *i)).unwrap_or(end);
    let value_end = at + trim_end_len(&b[at..stop]);
    if value_end > at {
        out.push((at..value_end, Kind::Value));
    }
    comment(b, stop, end, out);
}

fn comment(b: &[u8], at: usize, end: usize, out: &mut Vec<Token>) {
    if at < end && b[at] == b'#' {
        out.push((at..end, Kind::Comment));
    }
}

/// A flow (`[a, b]`, `{a: b}`) from `at`, to the end of the line.
fn flow(b: &[u8], mut at: usize, end: usize, out: &mut Vec<Token>) {
    while at < end {
        match b[at] {
            c if space(c) => at += 1,
            b'[' | b']' | b'{' | b'}' | b',' => {
                out.push((at..at + 1, Kind::Mark));
                at += 1;
            }
            b'#' if comment_at(b, at) => {
                out.push((at..end, Kind::Comment));
                return;
            }
            b'&' | b'*' | b'!' => at = properties(b, at, end, out),
            c => {
                let (stop, kind) = match c {
                    b'"' | b'\'' => (quoted_end(b, at, end), Kind::Literal),
                    _ => {
                        let stop = (at..end)
                            .find(|i| matches!(b[*i], b',' | b'[' | b']' | b'{' | b'}') || colon_at(b, *i, end, true))
                            .unwrap_or(end);
                        (at + trim_end_len(&b[at..stop]), Kind::Value)
                    }
                };
                let colon = skip_spaces(b, stop, end);
                let is_key = colon < end && colon_at(b, colon, end, true);
                out.push((at..stop, if is_key { Kind::Key } else { kind }));
                if is_key {
                    out.push((colon..colon + 1, Kind::Mark));
                    at = colon + 1;
                } else {
                    at = stop.max(at + 1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each token as its text and kind.
    fn read(line: &str) -> Vec<(&str, Kind)> {
        read_in(line, &mut Yaml::Plain)
    }

    fn read_in<'a>(line: &'a str, state: &mut Yaml) -> Vec<(&'a str, Kind)> {
        yaml(line, state).into_iter().map(|(range, kind)| (&line[range], kind)).collect()
    }

    use Kind::*;

    #[test]
    fn a_key_and_its_value() {
        assert_eq!(read("name: quality check"), [("name", Key), (":", Mark), ("quality check", Value)]);
        assert_eq!(read("  on_status:"), [("on_status", Key), (":", Mark)]);
        // A colon not followed by a space is the value's (a URL).
        assert_eq!(read("url: https://a.b/c"), [("url", Key), (":", Mark), ("https://a.b/c", Value)]);
        assert_eq!(read("cmd: echo a: b"), [("cmd", Key), (":", Mark), ("echo a: b", Value)]);
    }

    #[test]
    fn a_comment_alone_and_after_a_value() {
        assert_eq!(read("    # A task landing in review"), [("# A task landing in review", Comment)]);
        assert_eq!(
            read("status: done # for now"),
            [("status", Key), (":", Mark), ("done", Value), ("# for now", Comment)]
        );
        // A `#` inside a word is not a comment.
        assert_eq!(read("tag: a#b"), [("tag", Key), (":", Mark), ("a#b", Value)]);
    }

    #[test]
    fn a_hash_inside_a_quoted_string_is_the_string_s() {
        assert_eq!(
            read(r#"cmd: "echo # not a comment""#),
            [("cmd", Key), (":", Mark), (r#""echo # not a comment""#, Literal)]
        );
        assert_eq!(
            read("cmd: 'it''s # here' # but this is"),
            [("cmd", Key), (":", Mark), ("'it''s # here'", Literal), ("# but this is", Comment)]
        );
        assert_eq!(read(r#"a: "say \"hi\"""#), [("a", Key), (":", Mark), (r#""say \"hi\"""#, Literal)]);
        // Never closed: the rest of the line.
        assert_eq!(read(r#"a: "open"#), [("a", Key), (":", Mark), (r#""open"#, Literal)]);
        // A quoted key.
        assert_eq!(read(r#""a b": c"#), [(r#""a b""#, Key), (":", Mark), ("c", Value)]);
    }

    #[test]
    fn a_list_marker() {
        assert_eq!(read("    - name: push"), [("-", Mark), ("name", Key), (":", Mark), ("push", Value)]);
        assert_eq!(read("  - npm install"), [("-", Mark), ("npm install", Value)]);
        assert_eq!(read("- - a"), [("-", Mark), ("-", Mark), ("a", Value)]);
        assert_eq!(read("-"), [("-", Mark)]);
        // Not a marker: a value that starts with a dash.
        assert_eq!(read("-a"), [("-a", Value)]);
    }

    #[test]
    fn a_flow_list() {
        assert_eq!(
            read("columns: [todo, ongoing, \"in review\"]"),
            [
                ("columns", Key),
                (":", Mark),
                ("[", Mark),
                ("todo", Value),
                (",", Mark),
                ("ongoing", Value),
                (",", Mark),
                ("\"in review\"", Literal),
                ("]", Mark)
            ]
        );
        assert_eq!(
            read("a: {b: 1, c: [d]} # e"),
            [
                ("a", Key),
                (":", Mark),
                ("{", Mark),
                ("b", Key),
                (":", Mark),
                ("1", Value),
                (",", Mark),
                ("c", Key),
                (":", Mark),
                ("[", Mark),
                ("d", Value),
                ("]", Mark),
                ("}", Mark),
                ("# e", Comment)
            ]
        );
    }

    #[test]
    fn anchors_tags_and_documents_are_marks() {
        assert_eq!(read("base: &base"), [("base", Key), (":", Mark), ("&base", Mark)]);
        assert_eq!(read("other: *base"), [("other", Key), (":", Mark), ("*base", Mark)]);
        assert_eq!(read("n: !!str 12"), [("n", Key), (":", Mark), ("!!str", Mark), ("12", Value)]);
        assert_eq!(read("---"), [("---", Mark)]);
        assert_eq!(read("..."), [("...", Mark)]);
    }

    #[test]
    fn a_block_scalar_s_lines_are_its_value_until_one_is_not_indented_past_its_key() {
        let mut state = Yaml::Plain;
        assert_eq!(read_in("  cmd: |", &mut state), [("cmd", Key), (":", Mark), ("|", Mark)]);
        assert_eq!(state, Yaml::Block { parent: 2 });
        assert_eq!(read_in("    cargo clean # every target", &mut state), [("cargo clean # every target", Value)]);
        assert_eq!(read_in("", &mut state), []);
        assert_eq!(read_in("    name: not a key", &mut state), [("name: not a key", Value)]);
        assert_eq!(state, Yaml::Block { parent: 2 });
        assert_eq!(read_in("  next: x", &mut state), [("next", Key), (":", Mark), ("x", Value)]);
        assert_eq!(state, Yaml::Plain);
        // Folded, with its indicators, and a comment after.
        let mut state = Yaml::Plain;
        assert_eq!(
            read_in("- run: >-  # folded", &mut state),
            [("-", Mark), ("run", Key), (":", Mark), (">-", Mark), ("# folded", Comment)]
        );
        assert_eq!(state, Yaml::Block { parent: 2 });
    }

    #[test]
    fn a_line_s_break_is_no_token() {
        assert_eq!(read("a: b\r\n"), [("a", Key), (":", Mark), ("b", Value)]);
        assert_eq!(read("a: b  "), [("a", Key), (":", Mark), ("b", Value)]);
    }
}
