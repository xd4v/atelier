//! What every pane shares (decisions.md §6 Space): its header, one line of meta text over a
//! hairline, a terminal's or a file's; and how a file pane's editor draws.

use gpui::{Div, InteractiveElement, ParentElement, SharedString, Styled, div, px, relative};

use crate::dot::DotState;
use crate::theme::{colour, layout, space, text};

/// What a tab shows of itself in its pane's strip (`atelier-tabs`): its label, its agent's dot,
/// and whether a file in it has changes not saved (`drag.rs*`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub label: SharedString,
    pub dot: Option<DotState>,
    pub unsaved: bool,
}

/// A pane's header row, its contents to add: quiet meta text, padded, over a hairline.
pub fn header() -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(space::S8))
        .py(px(layout::PANE_HEADER_PAD.0))
        .px(px(layout::PANE_HEADER_PAD.1))
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .text_size(px(text::META))
        .line_height(relative(text::LINE_HEIGHT))
        .text_color(colour::TEXT_SECONDARY)
}

/// A pane's name, in its tab or its header: at most `TAB_LABEL_MOST` wide, cut with an ellipsis.
pub fn name(label: impl Into<SharedString>) -> Div {
    div()
        .debug_selector(|| "pane-name".into())
        .min_w_0()
        .max_w(px(layout::TAB_LABEL_MOST))
        .truncate()
        .child(label.into())
}

/// How a pane's text editor draws (the task file, the file reader): the theme's text and ground,
/// the terminal's selection, the blue caret.
pub fn editor_style() -> gpui_base::input::InputEditorStyle {
    gpui_base::input::InputEditorStyle {
        foreground: colour::TEXT.into(),
        muted_foreground: colour::TEXT_SECONDARY.into(),
        background: colour::GROUND.into(),
        border: colour::HAIRLINE.into(),
        selection: crate::theme::terminal::SELECTION.into(),
        caret: colour::YOU.into(),
        ..Default::default()
    }
}
