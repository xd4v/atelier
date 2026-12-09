//! Find's bar (`atelier-find`), the same over a terminal, a file's editor and a markdown preview:
//! its field, what it says beside it (`2 of 3`), the previous, next and close buttons. Each pane
//! finds in its own way; the bar only asks and says.

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use gpui_base::input::{EditorState, Input, InputEvent, InputState};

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

/// Finds `phrase` in a file's editor, its places lit and the nearest shown; nothing typed, none.
pub fn find_in_editor(editor: &Entity<EditorState>, phrase: &str, cx: &mut gpui::App) {
    editor.update(cx, |editor, cx| match phrase.is_empty() {
        true => editor.close_search(cx),
        // Letters in any case, as a terminal's find.
        false => editor.set_search_query(phrase, true, cx),
    });
}

/// The next place found in a file's editor (`forward`), or the one before, brought into view.
pub fn step_in_editor(editor: &Entity<EditorState>, forward: bool, cx: &mut gpui::App) {
    editor.update(cx, |editor, cx| {
        match forward {
            true => editor.next_search_match(cx),
            false => editor.previous_search_match(cx),
        };
    });
}

/// What the bar says of a file's editor's search for `phrase`.
pub fn editor_words(editor: &Entity<EditorState>, phrase: &str, cx: &gpui::App) -> String {
    let matcher = &editor.read(cx).search_session().matcher;
    let found = matcher.len();
    words(phrase, found, matcher.current().filter(|_| found > 0), false)
}

/// Find closed in a file's editor: its places no longer lit.
pub fn close_in_editor(editor: &Entity<EditorState>, cx: &mut gpui::App) {
    editor.update(cx, |editor, cx| editor.close_search(cx));
}

/// Find in a file's pane: its field, over its editor or, shown instead, its markdown preview,
/// whose place shown it keeps (the editor keeps its own).
pub struct Finder {
    pub field: Field,
    current: usize,
}

/// What a file's pane shows to find in: its editor, or its preview's blocks.
pub type Shown<'a> = Option<&'a [atelier_core::markdown::Block]>;

impl Finder {
    pub fn new<V: 'static>(
        changed: fn(&mut V, &mut Context<V>),
        step: fn(&mut V, bool, &mut Context<V>),
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Finder {
        Finder { field: Field::new(changed, step, window, cx), current: 0 }
    }

    /// The phrase typed, or what shows switched (⌘E): found again, from the first place.
    pub fn changed(&mut self, editor: &Entity<EditorState>, preview: Shown, cx: &mut gpui::App) {
        self.current = 0;
        let phrase = self.field.phrase(cx);
        match preview {
            // Its editor not shown: nothing lit there.
            Some(_) => close_in_editor(editor, cx),
            None => find_in_editor(editor, &phrase, cx),
        }
    }

    /// The next place (`forward`), or the one before, round the ends.
    pub fn step(&mut self, forward: bool, editor: &Entity<EditorState>, preview: Shown, cx: &mut gpui::App) {
        let Some(blocks) = preview else { return step_in_editor(editor, forward, cx) };
        let found = crate::preview::count(blocks, &self.field.phrase(cx));
        if found > 0 {
            self.current = if forward { (self.current + 1) % found } else { (self.current + found - 1) % found };
        }
    }

    /// What the bar says.
    pub fn said(&self, editor: &Entity<EditorState>, preview: Shown, cx: &gpui::App) -> String {
        let phrase = self.field.phrase(cx);
        let Some(blocks) = preview else { return editor_words(editor, &phrase, cx) };
        let found = crate::preview::count(blocks, &phrase);
        words(&phrase, found, (found > 0).then_some(self.current.min(found.saturating_sub(1))), false)
    }

    /// What its preview lights.
    pub fn finding(&self, cx: &gpui::App) -> crate::preview::Finding {
        crate::preview::Finding { phrase: self.field.phrase(cx), current: self.current }
    }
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
