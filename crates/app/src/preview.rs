//! A markdown file's preview, the task file's and any other's (decisions.md §6 Markdown pane,
//! `atelier-review`'s `.md`): the blocks `core::markdown` reads, drawn in the theme's tones.
//! Headings and fields are 12 px and quiet, the rest 14; strong text is the second weight. ⌘E goes
//! between it and the text.

use std::ops::Range;

use atelier_core::markdown::{Block, Item, Span, Style};
use gpui::{
    AnyElement, FocusHandle, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, StyledText, div, prelude::FluentBuilder, px, relative,
};

use crate::theme::{colour, layout, text};

gpui::actions!(preview, [TogglePreview]);

/// A pane's preview was shown or left: the space saves it.
pub struct Previewed;

/// Whether `path` names a markdown file, the files ⌘E previews.
pub fn is_markdown(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

/// The preview filling its pane, scrolling, its focus `focus` while the text's editor is not drawn.
pub fn pane(selector: &'static str, focus: &FocusHandle, drawn: &[Block], headings: Headings) -> AnyElement {
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .track_focus(focus)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .py(px(layout::PREVIEW_PAD.0))
        .px(px(layout::PREVIEW_PAD.1))
        .font_family(text::FAMILY)
        .text_size(px(text::BODY))
        .line_height(relative(layout::PREVIEW_LINE_HEIGHT))
        .text_color(colour::TEXT)
        .children(blocks(drawn, headings))
        .into_any_element()
}

/// The one icon to the other mode (David, 5 December 2026): the eye while editing, the pencil while
/// previewing; `ids`, the control's while editing and while previewing (its hint's place).
pub fn switch(previewing: bool, ids: (&'static str, &'static str)) -> Stateful<gpui::Div> {
    let size = (layout::PANE_ICON_BUTTON, layout::PANE_ICON);
    let (id, icon) = if previewing { (ids.1, "icons/edit.svg") } else { (ids.0, "icons/preview.svg") };
    let switch = crate::chrome::toggle_button_sized(id, icon, false, size);
    crate::hints::hinted(switch, id, crate::keymap::Command::TogglePreview)
}

/// How a preview draws its headings: the task file's as the quiet labels of its mockup
/// (`atelier-review`), any other markdown file's as a document's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Headings {
    Labels,
    Document,
}

/// How a heading is drawn: its size, the second weight, the secondary tone, a hairline under it,
/// and the space over and under it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HeadingLook {
    size: f32,
    semibold: bool,
    secondary: bool,
    rule: bool,
    space: (f32, f32),
}

/// A heading of `level` as `headings` draw it. A document's, by tone and weight within the two
/// sizes (decisions.md §16): its title semibold over a hairline, a section semibold, what is deeper
/// semibold and quieter.
fn heading_look(level: u8, headings: Headings) -> HeadingLook {
    let document = |secondary, rule, space| HeadingLook { size: text::BODY, semibold: true, secondary, rule, space };
    match (headings, level) {
        (Headings::Labels, _) => HeadingLook {
            size: text::META,
            semibold: false,
            secondary: true,
            rule: true,
            space: (layout::PREVIEW_HEADING_BEFORE, layout::PREVIEW_HEADING_AFTER),
        },
        (Headings::Document, 1) => document(false, true, layout::PREVIEW_H1_SPACE),
        (Headings::Document, 2) => document(false, false, layout::PREVIEW_H2_SPACE),
        (Headings::Document, _) => document(true, false, layout::PREVIEW_H3_SPACE),
    }
}

/// Every block, each spaced from the one before as the mockup's CSS spaces them: the larger of
/// the space under the one and over the other (margins collapse), none over the first.
pub fn blocks(blocks: &[Block], headings: Headings) -> Vec<AnyElement> {
    let mut after = None;
    blocks
        .iter()
        .enumerate()
        .map(|(at, block)| {
            let (before, under) = spacing(block, blocks.get(at + 1), headings);
            let top = after.map_or(0.0, |after: f32| after.max(before));
            after = Some(under);
            div().mt(px(top)).child(drawn(block, headings)).into_any_element()
        })
        .collect()
}

/// The space over a block and under it; the quiet line heading a list sits close over it.
fn spacing(block: &Block, next: Option<&Block>, headings: Headings) -> (f32, f32) {
    match block {
        Block::Fields(_) => (0.0, layout::PREVIEW_FIELDS_AFTER),
        Block::Heading { level, .. } => heading_look(*level, headings).space,
        Block::Paragraph { quiet: true, .. } if matches!(next, Some(Block::List(_))) => {
            (0.0, layout::PREVIEW_LEAD_AFTER)
        }
        Block::Paragraph { .. } | Block::List(_) | Block::Code(_) => (0.0, layout::PREVIEW_BLOCK_AFTER),
        Block::Rule => (layout::PREVIEW_BLOCK_AFTER, layout::PREVIEW_BLOCK_AFTER),
    }
}

fn drawn(block: &Block, headings: Headings) -> AnyElement {
    match block {
        Block::Fields(fields) => div()
            .flex()
            .flex_wrap()
            .gap_x(px(layout::PREVIEW_FIELDS_GAP))
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .children(fields.iter().map(|(key, value)| div().child(format!("{key}: {value}"))))
            .into_any_element(),
        Block::Heading { level, text: spans } => {
            let look = heading_look(*level, headings);
            div()
                .when(look.rule, |heading| {
                    heading
                        .pb(px(layout::PREVIEW_HEADING_PAD))
                        .border_b(px(layout::HAIRLINE))
                        .border_color(colour::HAIRLINE)
                })
                .text_size(px(look.size))
                .when(look.semibold, |heading| heading.font_weight(text::SEMIBOLD))
                .text_color(if look.secondary { colour::TEXT_SECONDARY } else { colour::TEXT })
                .child(styled(spans))
                .into_any_element()
        }
        Block::Paragraph { text: spans, quiet } => div()
            .max_w(px(layout::PREVIEW_MEASURE))
            .text_color(if *quiet { colour::TEXT_SECONDARY } else { colour::TEXT })
            .child(styled(spans))
            .into_any_element(),
        Block::List(items) => div()
            .flex()
            .flex_col()
            .gap(px(layout::PREVIEW_ITEM_GAP))
            .children(items.iter().map(item))
            .into_any_element(),
        Block::Code(code) => div()
            .pl(px(layout::PREVIEW_CODE_INSET))
            .text_size(px(text::META))
            // A blank line keeps its height.
            .children(code.split('\n').map(|line| {
                div().whitespace_nowrap().overflow_hidden().child(if line.is_empty() { " " } else { line }.to_string())
            }))
            .into_any_element(),
        Block::Rule => div().h(px(layout::HAIRLINE)).bg(colour::HAIRLINE).into_any_element(),
    }
}

/// An item: its marker at the end of the indent, a gap before its text.
fn item(item: &Item) -> impl IntoElement {
    let indent = layout::PREVIEW_LIST_INDENT;
    div()
        .flex()
        .pl(px(indent * item.depth as f32))
        .child(
            div()
                .flex_none()
                .w(px(indent))
                .pr(px(layout::PREVIEW_MARKER_GAP))
                .flex()
                .justify_end()
                .whitespace_nowrap()
                .child(item.marker.clone()),
        )
        .child(div().flex_1().min_w_0().max_w(px(layout::PREVIEW_MEASURE)).child(styled(&item.text)))
}

/// Spans as one run of text: code in the text's own tone (`.md code`), strong text heavier.
fn styled(spans: &[Span]) -> StyledText {
    let mut joined = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for span in spans {
        let at = joined.len();
        joined.push_str(&span.text);
        let style = match span.style {
            Style::Plain => continue,
            Style::Code => HighlightStyle { color: Some(colour::TEXT.into()), ..HighlightStyle::default() },
            Style::Strong => HighlightStyle { font_weight: Some(text::SEMIBOLD), ..HighlightStyle::default() },
        };
        highlights.push((at..joined.len(), style));
    }
    StyledText::new(joined).with_highlights(highlights)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_s_headings_follow_type_rules_the_task_file_s_stay_its_labels() {
        let look = |level| heading_look(level, Headings::Document);
        let (title, section, deeper) = (look(1), look(2), look(3));
        for heading in [title, section, deeper, look(6)] {
            assert_eq!(heading.size, text::BODY, "the text's size: two sizes only, hierarchy by tone and weight");
            assert!(heading.semibold);
            assert!(heading.space.0 > heading.space.1, "more over than under: it sits with what it heads");
        }
        assert!(title.rule && !section.rule && !deeper.rule, "the title over a hairline");
        assert!(!title.secondary && !section.secondary && deeper.secondary, "what is deeper is quieter");
        assert!(title.space.0 > section.space.0 && section.space.0 > deeper.space.0, "less room as they go deeper");
        let label = heading_look(2, Headings::Labels);
        assert_eq!(
            (label.size, label.secondary, label.rule, label.semibold),
            (text::META, true, true, false),
            "as its mockup"
        );
    }
}
