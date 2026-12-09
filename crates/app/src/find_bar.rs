//! Find's bar (`atelier-find`), the same over a terminal, a file's editor and a markdown preview:
//! its field, what it says beside it (`2 of 3`), the previous, next and close buttons. Each pane
//! finds in its own way; the bar only asks and says.

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use gpui_base::input::{Input, InputEvent, InputState};

use crate::theme::{colour, layout, text};

/// Find's field, typed into, and its events heard.
pub struct Field {
    pub input: Entity<InputState>,
    _events: Subscription,
}

impl Field {
    /// A field telling its owner `V` each change (`changed`) and each Return (`step`: forward, or
    /// back with Shift).
    pub fn new<V: 'static>(
        changed: fn(&mut V, &mut Context<V>),
        step: fn(&mut V, bool, &mut Context<V>),
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Field {
        let input = cx.new(|cx| crate::form::input(InputState::new(window, cx).placeholder("find")));
        let events = cx.subscribe(&input, move |owner, _, event: &InputEvent, cx| match event {
            InputEvent::Change => changed(owner, cx),
            InputEvent::PressEnter { shift, .. } => step(owner, !*shift, cx),
            _ => {}
        });
        Field { input, _events: events }
    }

    /// The phrase typed.
    pub fn phrase(&self, cx: &gpui::App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Its text selected and the keyboard in it: ⌘F again picks the phrase up to retype.
    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        self.input.update(cx, |input, cx| input.select_all(window, cx));
        window.focus(&self.input.read(cx).focus_handle(cx), cx);
    }
}

/// What find says beside its field: which of how many (`2 of 3`, `1 of 1000+` when `capped`), or
/// `no matches`; nothing before a phrase.
pub fn words(phrase: &str, found: usize, current: Option<usize>, capped: bool) -> String {
    match (phrase.is_empty(), current) {
        (true, _) => String::new(),
        (false, None) => "no matches".into(),
        (false, Some(at)) => {
            let more = if capped { "+" } else { "" };
            format!("{} of {found}{more}", at + 1)
        }
    }
}

/// The bar, over its pane's top right: `field`, `said` beside it, then previous, next and close.
/// Escape closes it, before the field sees it.
pub fn bar<V: 'static>(
    field: &Field,
    said: String,
    step: fn(&mut V, bool, &mut Context<V>),
    close: fn(&mut V, &mut Window, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    fn button(selector: &'static str, icon: &'static str) -> gpui::Stateful<gpui::Div> {
        crate::chrome::icon_button_sized(selector.into(), selector.into(), icon, layout::FIND_ICON)
    }
    div()
        .id("find-bar")
        .debug_selector(|| "find-bar".into())
        .absolute()
        .top(px(layout::FIND_TOP))
        .right(px(layout::FIND_RIGHT))
        .flex()
        .items_center()
        .gap(px(layout::FIND_GAP))
        .py(px(layout::FIND_PAD.0))
        .pl(px(layout::FIND_PAD.1))
        .pr(px(layout::FIND_PAD.0))
        .bg(colour::SELECTED)
        .border(px(layout::HAIRLINE))
        .border_color(colour::BORDER)
        .rounded(px(layout::FIND_RADIUS))
        .text_size(px(text::META))
        .text_color(colour::TEXT_SECONDARY)
        // A click on it is not a selection in the pane under it.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .capture_key_down(cx.listener(move |owner, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                close(owner, window, cx);
                cx.stop_propagation();
            }
        }))
        .child(div().w(px(layout::FIND_FIELD_WIDTH)).text_color(colour::TEXT).child(Input::new(&field.input)))
        .child(div().debug_selector(|| "find-count".into()).child(said))
        .child(
            div()
                .flex()
                .child(
                    crate::hints::hinted(
                        button("find-previous", "icons/chevron-up.svg"),
                        "find-previous",
                        crate::keymap::Command::FindPrevious,
                    )
                    .on_click(cx.listener(move |owner, _, _, cx| step(owner, false, cx))),
                )
                .child(
                    crate::hints::hinted(
                        button("find-next", "icons/chevron-down.svg"),
                        "find-next",
                        crate::keymap::Command::FindNext,
                    )
                    .on_click(cx.listener(move |owner, _, _, cx| step(owner, true, cx))),
                )
                .child(
                    button("find-close", "icons/close.svg")
                        .on_click(cx.listener(move |owner, _, window, cx| close(owner, window, cx))),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_which_of_how_many_or_none() {
        assert_eq!(words("", 0, None, false), "");
        assert_eq!(words("x", 0, None, false), "no matches");
        assert_eq!(words("x", 3, Some(1), false), "2 of 3");
        assert_eq!(words("x", 1000, Some(0), true), "1 of 1000+", "past the most kept");
    }
}
