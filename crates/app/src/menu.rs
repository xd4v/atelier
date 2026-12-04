//! A menu as the mockups draw them (the `+` of `atelier-tabs`, the task menu of
//! `atelier-task-menu`): a panel a step above the ground, its items, rules and section labels.
//! Views add what each item does.

use gpui::{
    Div, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful, Styled, div,
    prelude::FluentBuilder, px, relative,
};

use crate::theme::{colour, layout, text};

/// The panel, `width` wide, its items to add: the sheet's grey, a hairline border, rounded, its
/// shadow; it takes the clicks over what is under it.
pub fn panel(width: f32) -> Div {
    let (down, blur, strength) = layout::MENU_SHADOW;
    div()
        .occlude()
        .w(px(width))
        .p(px(layout::MENU_PAD))
        .flex()
        .flex_col()
        .bg(colour::SHEET)
        .border(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .rounded(px(layout::MENU_RADIUS))
        .shadow(vec![gpui::BoxShadow {
            color: Hsla::black().opacity(strength),
            offset: gpui::point(px(0.), px(down)),
            blur_radius: px(blur),
            spread_radius: px(0.),
            inset: false,
        }])
        .text_size(px(text::BODY))
        .line_height(relative(text::LINE_HEIGHT))
        .text_color(colour::TEXT)
        .cursor_default()
}

/// An item: its title, and at its right what it says (a key, `current`, `not installed`), in the
/// secondary tone. One that can be chosen (`enabled`) shows the hover grey under the pointer;
/// `lit` keeps it there (a submenu open from it). Found in tests by `selector`.
pub fn item(
    selector: String,
    title: impl Into<SharedString>,
    right: impl Into<SharedString>,
    enabled: bool,
    lit: bool,
) -> Stateful<Div> {
    let shown = selector.clone();
    div()
        .id(SharedString::from(selector))
        .debug_selector(move || shown)
        .flex()
        .gap(px(layout::MENU_ITEM_GAP))
        .py(px(layout::MENU_ITEM_PAD.0))
        .px(px(layout::MENU_ITEM_PAD.1))
        .rounded(px(layout::RADIUS))
        .when(enabled, |item| item.cursor_pointer().hover(|style| style.bg(colour::HOVER)))
        .when(lit, |item| item.bg(colour::HOVER))
        .child(title.into())
        .child(div().ml_auto().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child(right.into()))
}

/// A hairline between groups of items.
pub fn rule() -> impl IntoElement {
    div().my(px(layout::MENU_RULE_MARGIN)).h(px(layout::HAIRLINE)).bg(colour::HAIRLINE)
}

/// A section's label (`agent`), quiet.
pub fn label(label: impl Into<SharedString>) -> impl IntoElement {
    div()
        .py(px(layout::MENU_LABEL_PAD.0))
        .px(px(layout::MENU_LABEL_PAD.1))
        .text_size(px(text::META))
        .text_color(colour::TEXT_SECONDARY)
        .child(label.into())
}
