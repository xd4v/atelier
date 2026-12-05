//! Forms, as the mockups draw them (`atelier-new-task`, `atelier-first-run`): a field is a quiet
//! label over a box, blue while it has the keyboard; buttons are blue text, or the one solid blue
//! of the screen's main action.

use gpui::{
    App, Context, Div, Edges, ElementId, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Window, deferred, div, prelude::FluentBuilder, px, relative,
};

use gpui_base::input::{InputEditorStyle, InputState, TextareaState};

use crate::theme::{colour, layout, space, text};

gpui::actions!(form, [Confirm, Cancel, NextField, PreviousField]);

/// The colours of a text field's text, caret and selection.
fn input_style() -> InputEditorStyle {
    InputEditorStyle {
        foreground: colour::TEXT.into(),
        muted_foreground: colour::TEXT_SECONDARY.into(),
        selection: crate::theme::terminal::SELECTION.into(),
        caret: colour::YOU.into(),
        ..InputEditorStyle::default()
    }
}

/// A one-line field's state, in Atelier's colours.
pub fn input(mut state: InputState) -> InputState {
    state.set_editor_style(input_style());
    state
}

/// A multi-line field's state, in Atelier's colours, padded inside its box so a click anywhere
/// in the box lands in it.
pub fn textarea(mut state: TextareaState) -> TextareaState {
    state.set_editor_style(input_style());
    let (y, x) = layout::TEXTAREA_PAD;
    state.set_editor_paddings(Edges { top: px(y), bottom: px(y), left: px(x), right: px(x) });
    state
}

/// A field: `label`, then `content` in its box.
pub fn field(label: impl Into<SharedString>, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(layout::FIELD_LABEL_GAP))
        .child(div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child(label.into()))
        .child(content)
}

/// A field whose label says more, quieter: `spec · goes under ## Spec in undo-moves.md`.
pub fn field_with_hint(label: &str, hint: String, hint_selector: &'static str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(layout::FIELD_LABEL_GAP))
        .child(
            div()
                .flex()
                .text_size(px(text::META))
                .text_color(colour::TEXT_SECONDARY)
                .child(label.to_string())
                .child(div().debug_selector(move || hint_selector.into()).text_color(colour::QUIET).child(hint)),
        )
        .child(content)
}

/// A field's box, 36 px tall, its border blue while `focused`.
pub fn field_box(focused: bool) -> Div {
    div()
        .h(px(layout::FIELD_HEIGHT))
        .px(px(layout::FIELD_PAD_X))
        .flex()
        .items_center()
        .gap(px(layout::FIELD_GAP))
        .border(px(layout::HAIRLINE))
        .border_color(if focused { colour::YOU } else { colour::BORDER })
        .rounded(px(layout::RADIUS))
        .text_size(px(text::BODY))
}

/// A multi-line field's box (its padding is the field's own), its border blue while `focused`.
pub fn textarea_box(focused: bool) -> Div {
    div()
        .border(px(layout::HAIRLINE))
        .border_color(if focused { colour::YOU } else { colour::BORDER })
        .rounded(px(layout::RADIUS))
        .text_size(px(text::META))
        .line_height(relative(layout::TEXTAREA_LINE_HEIGHT))
}

/// A sheet over the window (`atelier-new-task`, `atelier-task-delete`), its parts to add: the
/// sheet's grey, a hairline border, its corners and its shadow, in the body's type.
pub fn sheet() -> Div {
    let (shadow_y, shadow_blur, shadow_strength) = layout::SHEET_SHADOW;
    div()
        .bg(colour::SHEET)
        .border(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .rounded(px(layout::SHEET_RADIUS))
        .shadow(vec![gpui::BoxShadow {
            color: Hsla::black().opacity(shadow_strength),
            offset: gpui::point(px(0.0), px(shadow_y)),
            blur_radius: px(shadow_blur),
            spread_radius: px(0.0),
            inset: false,
        }])
        .text_color(colour::TEXT)
        .text_size(px(text::BODY))
        .line_height(relative(text::LINE_HEIGHT))
}

/// What dims the window behind a sheet, `viewport` big: it takes the pointer, so nothing under
/// the sheet reacts while it is open.
pub fn backdrop(id: &'static str, viewport: gpui::Size<gpui::Pixels>) -> Stateful<Div> {
    div().id(id).debug_selector(move || id.into()).w(viewport.width).h(viewport.height).bg(colour::BACKDROP).occlude()
}

/// A dialog that asks before something is done (`atelier-task-delete`, `atelier-vault-remove`):
/// the sheet, placed in `viewport` and padded, its parts to add in a column.
pub fn dialog(viewport: gpui::Size<gpui::Pixels>) -> Div {
    let width = layout::DIALOG_WIDTH.min(f32::from(viewport.width) - 2.0 * layout::SHEET_MARGIN).max(0.0);
    let (pad_y, pad_x) = layout::DIALOG_PAD;
    sheet()
        .absolute()
        .top(px(layout::DIALOG_TOP))
        .left(px(((f32::from(viewport.width) - width) / 2.0).max(0.0)))
        .w(px(width))
        .py(px(pad_y))
        .px(px(pad_x))
        .flex()
        .flex_col()
        .gap(px(layout::SHEET_GAP))
}

/// A dialog's lines, between hairlines: what it does and what it leaves (`dialog_line`).
pub fn dialog_lines() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(layout::ROW_GAP))
        .py(px(layout::DIALOG_LINES_PAD))
        .border_t(px(layout::HAIRLINE))
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .text_size(px(text::META))
}

/// One of a dialog's lines: its label in grey, in a column of its own, then what it says.
pub fn dialog_line(label: &'static str, value: impl IntoElement) -> Div {
    div()
        .flex()
        .child(div().flex_none().w(px(layout::DIALOG_LABEL_WIDTH)).text_color(colour::TEXT_SECONDARY).child(label))
        .child(div().flex_1().min_w_0().child(value))
}

/// Cancel, with its key after it, in grey: a dialog's way out.
pub fn cancel_button(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(layout::BUTTON_HEIGHT))
        .px(px(layout::TEXT_BUTTON_PAD_X))
        .flex()
        .items_center()
        .gap(px(layout::DIALOG_KEY_GAP))
        .text_color(colour::TEXT_SECONDARY)
        .cursor_pointer()
        .child("Cancel")
        .child(div().text_size(px(text::META)).child(crate::keymap::shown(crate::keymap::Command::Cancel)))
}

/// The screen's main action: solid blue, its shortcut after it.
pub fn solid_button(id: &'static str, label: &'static str, shortcut: Option<String>) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(layout::BUTTON_HEIGHT))
        .px(px(layout::BUTTON_PAD_X))
        .flex()
        .items_center()
        .gap(px(layout::BUTTON_SHORTCUT_GAP))
        .rounded(px(layout::RADIUS))
        .bg(colour::YOU)
        .text_color(colour::ON_YOU)
        .text_size(px(text::BODY))
        .cursor_pointer()
        .child(label)
        .when_some(shortcut, |button, shortcut| {
            button.child(
                div()
                    .text_size(px(text::META))
                    .text_color(Hsla::from(colour::ON_YOU).opacity(layout::BUTTON_SHORTCUT_STRENGTH))
                    .child(shortcut),
            )
        })
}

/// Another action: blue text.
pub fn text_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(layout::BUTTON_HEIGHT))
        .px(px(layout::TEXT_BUTTON_PAD_X))
        .flex()
        .items_center()
        .text_color(colour::YOU)
        .text_size(px(text::BODY))
        .cursor_pointer()
        .child(label)
}

/// A choice among a few options, in a field's box with a `▾`; its list opens under it, drawn as a
/// menu, with what can be done beside choosing (`actions`) below a hairline. With the keyboard: ↑
/// and ↓ change the choice, Space or Return opens and closes the list, Escape closes it.
pub struct Select {
    /// Its name, for tests: `select-<name>`, its list, each option and action.
    name: SharedString,
    options: Vec<SharedString>,
    actions: Vec<SharedString>,
    selected: usize,
    open: bool,
    focus: FocusHandle,
}

impl Select {
    pub fn new(
        name: impl Into<SharedString>,
        options: Vec<SharedString>,
        selected: usize,
        cx: &mut Context<Self>,
    ) -> Select {
        Select {
            name: name.into(),
            selected: selected.min(options.len().saturating_sub(1)),
            options,
            actions: Vec::new(),
            open: false,
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    /// What its list offers below its options: each, chosen, is said (`SelectAction`), never chosen.
    pub fn with_actions(mut self, actions: Vec<SharedString>) -> Select {
        self.actions = actions;
        self
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn set_options(&mut self, options: Vec<SharedString>, selected: usize, cx: &mut Context<Self>) {
        self.selected = selected.min(options.len().saturating_sub(1));
        self.options = options;
        cx.notify();
    }

    pub fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.options.len() {
            self.selected = index;
            self.open = false;
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.options.len().saturating_sub(1);
        match event.keystroke.key.as_str() {
            "up" if event.keystroke.modifiers.number_of_modifiers() == 0 => {
                self.choose(self.selected.saturating_sub(1), cx);
            }
            "down" if event.keystroke.modifiers.number_of_modifiers() == 0 => {
                self.choose((self.selected + 1).min(last), cx);
            }
            "space" | "enter" if event.keystroke.modifiers.number_of_modifiers() == 0 => {
                self.open = !self.open;
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

/// An action of a select's list chosen, by its place among them.
pub struct SelectAction(pub usize);

impl EventEmitter<SelectAction> for Select {}

impl Focusable for Select {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Select {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window) || self.open;
        let current = self.options.get(self.selected).cloned().unwrap_or_default();
        let name = self.name.clone();
        let list = self.open.then(|| {
            // Drawn as every menu is (`menu::panel`), the choice marked as Move to marks a task's
            // own column: lit, and `current`.
            let items = self.options.iter().enumerate().map(|(index, option)| {
                let chosen = index == self.selected;
                crate::menu::item(format!("select-{name}-{index}"), option.clone(), "", true, chosen)
                    .on_click(cx.listener(move |select, _, _, cx| select.choose(index, cx)))
            });
            let actions = self.actions.iter().enumerate().map(|(index, action)| {
                crate::menu::item(format!("select-{name}-action-{index}"), action.clone(), "", true, false).on_click(
                    cx.listener(move |select, _, _, cx| {
                        select.open = false;
                        cx.emit(SelectAction(index));
                        cx.notify();
                    }),
                )
            });
            let actions: Vec<_> = actions.collect();
            let list_name = format!("select-{name}-list");
            deferred(
                crate::menu::panel(0.0)
                    .id("options")
                    .debug_selector(move || list_name)
                    .absolute()
                    .top(px(layout::FIELD_HEIGHT + space::S4))
                    .left_0()
                    .w_full()
                    .max_h(px(layout::MENU_MAX_HEIGHT))
                    .overflow_y_scroll()
                    .on_mouse_down_out(cx.listener(|select, _, _, cx| {
                        select.open = false;
                        cx.notify();
                    }))
                    .children(items)
                    .when(!actions.is_empty(), |list| list.child(crate::menu::rule()).children(actions)),
            )
            .with_priority(2)
        });
        let selector = format!("select-{}", self.name);
        div()
            .id(ElementId::Name(self.name.clone()))
            .debug_selector(move || selector)
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            // Escape closes the list; with it closed, the form's.
            .on_action(cx.listener(|select, _: &Cancel, _, cx| {
                if select.open {
                    select.open = false;
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|select, _, window, cx| {
                    window.focus(&select.focus, cx);
                    select.open = !select.open;
                    cx.notify();
                }),
            )
            .child(
                field_box(focused)
                    .cursor_pointer()
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(current))
                    .child(div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child("\u{25BE}")),
            )
            .children(list)
    }
}
