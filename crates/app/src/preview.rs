//! A markdown file's preview, the task file's and any other's (decisions.md §6 Markdown pane,
//! `atelier-review`'s `.md`): the blocks `core::markdown` reads, drawn in the theme's tones.
//! Headings and fields are 12 px and quiet, the rest 14; strong text is the second weight. ⌘E goes
//! between it and the text.

use std::ops::Range;

use atelier_core::markdown::{Block, Item, Span, Style};
use gpui::{
    AnyElement, App, FocusHandle, HighlightStyle, InteractiveElement, IntoElement, ParentElement, SharedString,
    Stateful, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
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
/// Its text is selected as a document's (David, 8 December 2026: selectable and copyable): a drag
/// selects across headings, paragraphs and lists, in reading order, and is copied once let go of
/// in the pane, as a terminal's is (David, 9 December 2026), `copied` told to its owner; ⌘C copies
/// it too.
pub fn pane(
    selector: &'static str,
    focus: &FocusHandle,
    drawn: &[Block],
    headings: Headings,
    copied: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut runs = Runs { selector, next: 0 };

    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .track_focus(focus)
        .on_action(|_: &crate::terminal_view::Copy, window, cx| {
            copy(window, cx);
        })
        // Let go of in the pane: past it is another pane's release, a terminal's selection its own.
        .on_mouse_up(gpui::MouseButton::Left, move |_, window, cx| {
            if copy(window, cx) {
                copied(window, cx);
            }
        })
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .py(px(layout::PREVIEW_PAD.0))
        .px(px(layout::PREVIEW_PAD.1))
        .font_family(text::FAMILY)
        .text_size(px(text::BODY))
        .line_height(relative(layout::PREVIEW_LINE_HEIGHT))
        .text_color(colour::TEXT)
        .children(blocks(drawn, headings, &mut runs))
        .into_any_element()
}

/// What is selected, to the clipboard, and whether there was any; nothing selected, the clipboard
/// as it was.
fn copy(window: &mut Window, cx: &mut App) -> bool {
    let selected = gpui_base::TextSelection::selected_text(window, cx);
    if selected.is_empty() {
        return false;
    }
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(selected));
    true
}

/// A preview's `copied`, said in its pane's header for a moment (`COPIED_SAID`) once a selection
/// let go of is copied.
#[derive(Default)]
pub struct Copied(Option<gpui::Task<()>>);

impl Copied {
    /// Said from now, for a moment; `slot` finds it again in its owner, to end it.
    pub fn now<T: 'static>(&mut self, slot: fn(&mut T) -> &mut Copied, cx: &mut gpui::Context<T>) {
        self.0 = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::theme::motion::COPIED_SAID).await;
            let _ = this.update(cx, |owner, cx| {
                slot(owner).0 = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The word, quiet, while it is said.
    pub fn element(&self) -> Option<gpui::Div> {
        self.0.as_ref().map(|_| {
            div().debug_selector(|| "preview-copied".into()).text_color(colour::TEXT_SECONDARY).child("copied")
        })
    }
}

/// The preview's runs of text as they are drawn, each a part of the window's selection, in
/// reading order. Each keeps its own selection, by its place: a run is one participant.
struct Runs {
    selector: &'static str,
    next: u64,
}

impl Runs {
    /// A run of `spans`, selectable: code in the text's own tone (`.md code`), strong text heavier.
    fn styled(&mut self, spans: &[Span]) -> gpui_base::SelectableText {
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
        self.plain(joined).highlights(highlights)
    }

    /// A run of plain text, selectable.
    fn plain(&mut self, text: impl Into<SharedString>) -> gpui_base::SelectableText {
        let order = self.next;
        self.next += 1;
        let id = gpui::ElementId::NamedInteger(self.selector.into(), order);
        gpui_base::SelectableText::new(id, text)
            .document_order(order)
            .selection_color(crate::theme::terminal::SELECTION.into())
    }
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
fn blocks(blocks: &[Block], headings: Headings, runs: &mut Runs) -> Vec<AnyElement> {
    let mut after = None;
    let mut drawn_blocks = Vec::with_capacity(blocks.len());
    for (at, block) in blocks.iter().enumerate() {
        let (before, under) = spacing(block, blocks.get(at + 1), headings);
        let top = after.map_or(0.0, |after: f32| after.max(before));
        after = Some(under);
        drawn_blocks.push(
            div()
                .debug_selector(move || format!("preview-block-{at}"))
                .mt(px(top))
                .child(drawn(block, headings, runs))
                .into_any_element(),
        );
    }
    drawn_blocks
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

fn drawn(block: &Block, headings: Headings, runs: &mut Runs) -> AnyElement {
    match block {
        Block::Fields(fields) => div()
            .flex()
            .flex_wrap()
            .gap_x(px(layout::PREVIEW_FIELDS_GAP))
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .children(fields.iter().map(|(key, value)| div().child(runs.plain(format!("{key}: {value}")))))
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
                .child(runs.styled(spans))
                .into_any_element()
        }
        Block::Paragraph { text: spans, quiet } => div()
            .max_w(px(layout::PREVIEW_MEASURE))
            .text_color(if *quiet { colour::TEXT_SECONDARY } else { colour::TEXT })
            .child(runs.styled(spans))
            .into_any_element(),
        Block::List(items) => div()
            .flex()
            .flex_col()
            .gap(px(layout::PREVIEW_ITEM_GAP))
            .children(items.iter().map(|it| item(it, runs)).collect::<Vec<_>>())
            .into_any_element(),
        Block::Code(code) => div()
            .pl(px(layout::PREVIEW_CODE_INSET))
            .text_size(px(text::META))
            // A blank line keeps its height.
            .children(code.split('\n').map(|line| {
                div().whitespace_nowrap().overflow_hidden().child(runs.plain(if line.is_empty() {
                    " ".to_string()
                } else {
                    line.to_string()
                }))
            }))
            .into_any_element(),
        Block::Rule => div().h(px(layout::HAIRLINE)).bg(colour::HAIRLINE).into_any_element(),
    }
}

/// An item: its marker at the end of the indent, a gap before its text.
fn item(item: &Item, runs: &mut Runs) -> AnyElement {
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
        .child(div().flex_1().min_w_0().max_w(px(layout::PREVIEW_MEASURE)).child(runs.styled(&item.text)))
        .into_any_element()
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
