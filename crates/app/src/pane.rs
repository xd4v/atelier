//! What every pane shares (decisions.md §6 Space): its header, one line of meta text over a
//! hairline, a terminal's or the task file's.

use gpui::{Div, Styled, div, px, relative};

use crate::theme::{colour, layout, space, text};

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
