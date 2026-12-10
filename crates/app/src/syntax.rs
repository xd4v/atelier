//! Syntax colour in a file's text (decisions.md §16, `atelier-file-reader-syntax`): YAML and
//! markdown, read by `core::highlight`, drawn by gpui-base's editor, which asks this highlighter
//! for the styles of what it shows. An edit reads again only the lines it touched.

use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use atelier_core::highlight::{Highlights, Kind, Language, MAX_LINES};
use gpui::{Context, FontStyle, HighlightStyle, SharedString, Window};
use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, InputHighlighterFactory, Rope, RopeExt,
};

use crate::theme::{colour, text};

/// The editor's name for a file's language, by the file's name: what `factory` colours, or
/// `text`, which it leaves as it is.
pub fn language_name(path: &Path) -> &'static str {
    match Language::of(path) {
        Some(Language::Yaml) => "yaml",
        Some(Language::Markdown) => "markdown",
        None => "text",
    }
}

fn language_named(name: &str) -> Option<Language> {
    match name {
        "yaml" => Some(Language::Yaml),
        "markdown" => Some(Language::Markdown),
        _ => None,
    }
}

/// What makes an editor's highlighter, for the language its name says.
pub fn factory() -> InputHighlighterFactory {
    Rc::new(|name: &str| {
        language_named(name).map(|language| Box::new(Syntax::new(language)) as Box<dyn InputHighlighter>)
    })
}

/// How a kind of text is drawn.
pub fn style(kind: Kind) -> HighlightStyle {
    let coloured = |colour: gpui::Rgba| HighlightStyle { color: Some(colour.into()), ..HighlightStyle::default() };
    match kind {
        Kind::Mark | Kind::Comment => coloured(colour::TEXT_SECONDARY),
        Kind::Key => coloured(colour::TEXT),
        Kind::Value => coloured(colour::SYNTAX_VALUE),
        Kind::Literal => coloured(colour::SYNTAX_LITERAL),
        Kind::Heading | Kind::Strong => HighlightStyle { font_weight: Some(text::SEMIBOLD), ..coloured(colour::TEXT) },
        Kind::Emphasis => HighlightStyle { font_style: Some(FontStyle::Italic), ..HighlightStyle::default() },
        Kind::Link => coloured(colour::YOU),
    }
}

/// The lines an edit replaced: the first, how many it removed, how many it added.
fn rows(edit: &InputEdit) -> (usize, usize, usize) {
    let first = edit.start_position.row;
    let lines_to = |row: usize| row.saturating_sub(first) + 1;
    (first, lines_to(edit.old_end_position.row), lines_to(edit.new_end_position.row))
}

/// Runs covering all of `range`, in order: `tokens` (by their bytes in the text, in order) where
/// they fall in it, the text as it is between them.
fn cover(
    range: Range<usize>,
    tokens: impl IntoIterator<Item = (Range<usize>, Kind)>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut runs = Vec::new();
    let mut at = range.start;
    for (token, kind) in tokens {
        let (start, end) = (token.start.max(at), token.end.min(range.end));
        if start >= end {
            continue;
        }
        if at < start {
            runs.push((at..start, HighlightStyle::default()));
        }
        runs.push((start..end, style(kind)));
        at = end;
    }
    if at < range.end {
        runs.push((at..range.end, HighlightStyle::default()));
    }
    runs
}

/// The highlighter: the file's tokens, and its text to find a line's bytes by.
struct Syntax {
    language: Language,
    text: Rope,
    /// None for a file too long to colour (`MAX_LINES`).
    highlights: Option<Highlights>,
}

impl Syntax {
    fn new(language: Language) -> Syntax {
        Syntax { language, text: Rope::new(), highlights: None }
    }

    /// `text` as it is after `edit`: the lines the edit touched read again, when what is held
    /// matches the text before it; else the whole text (the first read, or a file grown back
    /// under the limit).
    fn take(&mut self, edit: Option<InputEdit>, text: &Rope) {
        self.text = text.clone();
        let len = text.lines_len();
        if len > MAX_LINES {
            self.highlights = None;
            return;
        }
        if let (Some(highlights), Some(edit)) = (&mut self.highlights, edit) {
            let (first, removed, added) = rows(&edit);
            if highlights.len() + added == len + removed {
                highlights.edit(first, removed, added, |row| text.slice_line(row).to_string());
                return;
            }
        }
        self.highlights = Some(Highlights::read(self.language, text.to_string().split('\n')));
    }
}

impl InputHighlighter for Syntax {
    fn language(&self) -> SharedString {
        match self.language {
            Language::Yaml => "yaml".into(),
            Language::Markdown => "markdown".into(),
        }
    }

    fn update(&mut self, edit: Option<InputEdit>, text: &Rope, _: bool, _: &mut Window, _: &mut Context<EditorState>) {
        self.take(edit, text);
    }

    fn styles(&self, range: &Range<usize>, _: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
        let Some(highlights) = &self.highlights else {
            return vec![(range.clone(), HighlightStyle::default())];
        };
        let first = self.text.offset_to_point(range.start).row;
        let tokens = (first..highlights.len())
            .map(|row| (row, self.text.line_start_offset(row)))
            .take_while(|(_, start)| *start < range.end)
            .flat_map(|(row, start)| {
                highlights.line(row).iter().map(move |(token, kind)| (start + token.start..start + token.end, *kind))
            });
        cover(range.clone(), tokens)
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_coloured_by_its_name() {
        assert_eq!(language_name(Path::new("boards/a/board.yml")), "yaml");
        assert_eq!(language_name(Path::new("a/notes.MD")), "markdown");
        assert_eq!(language_name(Path::new("src/main.rs")), "text");
        for name in ["yaml", "markdown"] {
            assert!(language_named(name).is_some(), "{name}");
        }
        assert_eq!(language_named("text"), None);
        let made = factory();
        assert_eq!(made("yaml").map(|highlighter| highlighter.language()), Some("yaml".into()));
        assert!(made("text").is_none());
    }

    #[test]
    fn each_kind_is_drawn_from_the_theme() {
        let colour_of = |kind| style(kind).color;
        assert_eq!(colour_of(Kind::Mark), Some(colour::TEXT_SECONDARY.into()));
        assert_eq!(colour_of(Kind::Comment), Some(colour::TEXT_SECONDARY.into()));
        assert_eq!(colour_of(Kind::Key), Some(colour::TEXT.into()));
        assert_eq!(colour_of(Kind::Value), Some(colour::SYNTAX_VALUE.into()));
        assert_eq!(colour_of(Kind::Literal), Some(colour::SYNTAX_LITERAL.into()));
        assert_eq!(colour_of(Kind::Link), Some(colour::YOU.into()), "something ⌘-click opens");
        for kind in [Kind::Heading, Kind::Strong] {
            assert_eq!((style(kind).color, style(kind).font_weight), (Some(colour::TEXT.into()), Some(text::SEMIBOLD)));
        }
        assert_eq!(style(Kind::Emphasis).font_style, Some(FontStyle::Italic));
    }

    #[test]
    fn the_runs_cover_the_range_asked() {
        let plain = HighlightStyle::default();
        let tokens = [(0..4, Kind::Key), (4..5, Kind::Mark), (6..10, Kind::Value), (12..14, Kind::Comment)];
        assert_eq!(
            cover(2..13, tokens.clone()),
            [
                (2..4, style(Kind::Key)),
                (4..5, style(Kind::Mark)),
                (5..6, plain),
                (6..10, style(Kind::Value)),
                (10..12, plain),
                (12..13, style(Kind::Comment))
            ]
        );
        assert_eq!(cover(20..24, tokens), [(20..24, plain)]);
    }

    /// What the editor draws of `text` held by `syntax`: each run's text and style.
    fn drawn(syntax: &Syntax, range: Range<usize>) -> Vec<(String, HighlightStyle)> {
        let styles = syntax.styles(&range, &NoStyles);
        styles.into_iter().map(|(range, style)| (syntax.text.slice(range).to_string(), style)).collect()
    }

    struct NoStyles;

    impl HighlightStyleResolver for NoStyles {
        fn style(&self, _: &str) -> Option<HighlightStyle> {
            None
        }
    }

    /// The edit replacing `old` with `new` in `text`, as the editor says it, and the text after.
    fn replaced(text: &Rope, old: Range<usize>, new: &str) -> (InputEdit, Rope) {
        let mut after = text.clone();
        after.remove(old.clone());
        after.insert(old.start, new);
        let edit = InputEdit {
            start_byte: old.start,
            old_end_byte: old.end,
            new_end_byte: old.start + new.len(),
            start_position: text.offset_to_point(old.start),
            old_end_position: text.offset_to_point(old.end),
            new_end_position: after.offset_to_point(old.start + new.len()),
        };
        (edit, after)
    }

    #[test]
    fn a_file_s_text_is_drawn_in_its_tokens_and_follows_its_edits() {
        let plain = HighlightStyle::default();
        let mut syntax = Syntax::new(Language::Yaml);
        let text = Rope::from("a: b\n  # c\nd: e\n");
        syntax.take(None, &text);
        assert_eq!(
            drawn(&syntax, 5..16),
            [
                ("  ".into(), plain),
                ("# c".into(), style(Kind::Comment)),
                ("\n".into(), plain),
                ("d".into(), style(Kind::Key)),
                (":".into(), style(Kind::Mark)),
                (" ".into(), plain),
                ("e".into(), style(Kind::Value)),
                ("\n".into(), plain)
            ]
        );
        // A block scalar opened on the first line: the lines after it are its value.
        let (edit, text) = replaced(&text, 3..4, "|");
        syntax.take(Some(edit), &text);
        assert_eq!(drawn(&syntax, 7..11), [("# c".into(), style(Kind::Value)), ("\n".into(), plain)]);
        // A line added and one removed, as the whole text reads.
        let (edit, text) = replaced(&text, 0..4, "x: \"y\"\nz:");
        syntax.take(Some(edit), &text);
        let (edit, text) = replaced(&text, 7..10, "");
        syntax.take(Some(edit), &text);
        let mut whole = Syntax::new(Language::Yaml);
        whole.take(None, &text);
        let all = 0..text.len();
        assert_eq!(drawn(&syntax, all.clone()), drawn(&whole, all), "{text}");
    }

    #[test]
    fn a_file_too_long_is_drawn_as_it_is() {
        let mut syntax = Syntax::new(Language::Yaml);
        let text = Rope::from("a: b\n".repeat(MAX_LINES).as_str());
        syntax.take(None, &text);
        assert_eq!(drawn(&syntax, 0..4), [("a: b".to_string(), HighlightStyle::default())]);
        // Back under the limit: in colour again.
        let (edit, text) = replaced(&text, 0..5, "");
        syntax.take(Some(edit), &text);
        assert_eq!(drawn(&syntax, 0..1), [("a".to_string(), style(Kind::Key))]);
    }

    #[test]
    fn an_edit_s_lines_are_its_rows() {
        use gpui_base::input::Point;
        let edit = |start: usize, old_end: usize, new_end: usize| InputEdit {
            start_byte: 0,
            old_end_byte: 0,
            new_end_byte: 0,
            start_position: Point { row: start, column: 3 },
            old_end_position: Point { row: old_end, column: 0 },
            new_end_position: Point { row: new_end, column: 1 },
        };
        assert_eq!(rows(&edit(4, 4, 4)), (4, 1, 1), "typing on a line");
        assert_eq!(rows(&edit(4, 4, 5)), (4, 1, 2), "a new line");
        assert_eq!(rows(&edit(2, 5, 2)), (2, 4, 1), "lines deleted");
    }
}
