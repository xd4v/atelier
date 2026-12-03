//! A development gallery, shown in the main area with `ATELIER_GALLERY=1`: the type and colour sheet
//! and the four task states, drawn with the real tokens, font and dot. Not part of the product; it
//! lets the visual system be judged against `screenshots/atelier-type-and-colour.png` and
//! `screenshots/atelier-task-states.png` before any screen uses all of it.

use gpui::{AnyElement, App, IntoElement, ParentElement, Rgba, Styled, Window, div, px};

use crate::chrome::Slot;
use crate::dot::{DotState, dot};
use crate::theme::{colour, layout, space, text};

/// The gallery as the main area's slot.
pub fn slot() -> Slot {
    Box::new(|window, cx| gallery(window, cx))
}

fn gallery(_: &mut Window, cx: &mut App) -> AnyElement {
    let reduce_motion = cx.reduce_motion();
    div()
        .flex()
        .flex_col()
        .gap(px(space::S48))
        .child(type_rows())
        .child(swatches())
        .child(task_states(reduce_motion))
        .into_any_element()
}

fn secondary(label: &str) -> impl IntoElement {
    div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child(label.to_string())
}

fn row() -> gpui::Div {
    div()
        .flex()
        .items_baseline()
        .gap(px(space::S24))
        .py(px(space::S24))
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
}

fn type_rows() -> impl IntoElement {
    let sample = |label: &str, size: f32, weight, primary: &str, other: &str, used: &str| {
        row()
            .child(div().w(px(140.)).child(secondary(label)))
            .child(div().w(px(380.)).text_size(px(size)).font_weight(weight).child(primary.to_string()))
            .child(
                div()
                    .w(px(280.))
                    .text_size(px(size))
                    .font_weight(weight)
                    .text_color(colour::TEXT_SECONDARY)
                    .child(other.to_string()),
            )
            .child(secondary(used))
    };
    div()
        .flex()
        .flex_col()
        .child(sample(
            "14 · 400",
            text::BODY,
            text::REGULAR,
            "Persist pane layout per task",
            "Resize the PTY",
            "task titles, boards, body",
        ))
        .child(sample(
            "12 · 600",
            text::META,
            text::SEMIBOLD,
            "Drag tasks between columns",
            "Resize the PTY",
            "task titles on cards",
        ))
        .child(sample(
            "12 · 400",
            text::META,
            text::REGULAR,
            "$ cargo check",
            "drag-cards · 12m",
            "meta, terminals, status bar",
        ))
}

fn swatches() -> impl IntoElement {
    let swatch = |colour: Rgba, name: &str, value: &str| {
        div()
            .w(px(96.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(div().h(px(space::S48)).bg(colour).border(px(layout::HAIRLINE)).border_color(colour::BORDER))
            .child(secondary(name))
            .child(secondary(value))
    };
    div()
        .flex()
        .gap(px(space::S16))
        .child(swatch(colour::GROUND, "ground", "#0E0F13"))
        .child(swatch(colour::HAIRLINE, "hairline", "#1D1E24"))
        .child(swatch(colour::TEXT, "primary", "#E6E6EA"))
        .child(swatch(colour::TEXT_SECONDARY, "secondary", "#8B8D98"))
        .child(swatch(colour::AGENT, "agent", "#C9FF3B"))
        .child(swatch(colour::YOU, "you", "#7C9CFF"))
        .child(swatch(colour::FAILED, "failed", "#FF7A6B"))
}

fn task_states(reduce_motion: bool) -> impl IntoElement {
    let state = |which: DotState, name: &str, says: &str| {
        div()
            .flex_1()
            .pt(px(space::S16))
            .border_t(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .flex()
            .gap(px(12.))
            .child(div().pt(px(7.)).child(dot(which, name.to_string(), reduce_motion)))
            .child(div().flex().flex_col().gap(px(space::S4)).child(name.to_string()).child(secondary(says)))
    };
    div()
        .flex()
        .gap(px(space::S24))
        .child(state(DotState::Idle, "idle", "Queued. No agent yet."))
        .child(state(DotState::Thinking, "thinking", "An agent is working. Breathes, slowly."))
        .child(state(DotState::Waiting, "waiting on you", "Done or stuck. Your move."))
        .child(state(DotState::Signed, "signed off", "You signed. It goes quiet."))
}
