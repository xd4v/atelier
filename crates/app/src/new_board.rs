//! New board (⇧⌘B, the title bar's `+`; `mockups/atelier-new-board.html`): its name, the folder it
//! makes under `boards/`, and its columns in order. Checked against the vault in memory, written
//! off the UI thread, then shown in the same frame as its file.

use atelier_core::ops;
use gpui::prelude::*;
use gpui::{App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Window, div, px};
use gpui_base::input::{Input, InputState};

use crate::form::{self, Cancel, Confirm, NextField, PreviousField};
use crate::keymap::{self, Command, Scope};
use crate::theme::{colour, layout, text};
use crate::vault_model::VaultModel;

/// What the sheet asks of the workspace: the board made, to show; or closed.
pub enum BoardSheetEvent {
    Created(String),
    Close,
}

impl EventEmitter<BoardSheetEvent> for NewBoardSheet {}

pub struct NewBoardSheet {
    model: Entity<VaultModel>,
    /// The vault's name, as the header says where the board goes.
    vault: String,
    name: Entity<InputState>,
    columns: Entity<InputState>,
    busy: bool,
    error: Option<SharedString>,
    focus: FocusHandle,
}

impl NewBoardSheet {
    pub fn new(model: Entity<VaultModel>, vault: String, window: &mut Window, cx: &mut Context<Self>) -> NewBoardSheet {
        let name = cx.new(|cx| form::input(InputState::new(window, cx)));
        let default = atelier_core::board::BoardConfig::default().columns.join(", ");
        let columns = cx.new(|cx| {
            let mut input = form::input(InputState::new(window, cx));
            input.set_value(default, window, cx);
            input
        });
        let typed = cx.observe(&name, |_, _, cx| cx.notify());
        typed.detach();
        NewBoardSheet { model, vault, name, columns, busy: false, error: None, focus: cx.focus_handle() }
    }

    /// Gives the keyboard to its name.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.name.read(cx).focus_handle(cx), cx);
    }

    /// What its footer says went wrong, for tests.
    #[cfg(test)]
    pub fn error(&self) -> Option<String> {
        self.error.as_ref().map(ToString::to_string)
    }

    /// ⌘↵: checked against the vault in memory, written off the UI thread, then shown.
    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let name = self.name.read(cx).value().trim().to_string();
        let columns = ops::columns_from(&self.columns.read(cx).value());
        let model = self.model.read(cx);
        let ready = match ops::check_board(model.root(), model.vault(), &name, &columns) {
            Ok(ready) => ready,
            Err(why) => {
                self.error = Some(why.to_string().into());
                cx.notify();
                return;
            }
        };
        (self.busy, self.error) = (true, None);
        cx.notify();
        let writing = cx.background_executor().spawn({
            let ready = ready.clone();
            async move { ops::write_board(&ready) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let written = writing.await;
            let _ = this.update(cx, |sheet, cx| {
                sheet.busy = false;
                match written {
                    Ok(_) => {
                        // On the board in the same frame, not once the watcher hears it.
                        let path = std::path::Path::new("boards").join(&ready.name).join("board.yml");
                        sheet.model.update(cx, |model, cx| model.created(path, ready.raw.clone(), cx));
                        cx.emit(BoardSheetEvent::Created(ready.name.clone()));
                    }
                    Err(why) => sheet.error = Some(why.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Focusable for NewBoardSheet {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for NewBoardSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = layout::SHEET_WIDTH.min(f32::from(viewport.width) - 2.0 * layout::SHEET_MARGIN).max(0.0);
        let focused = |input: &Entity<InputState>, cx: &App| input.read(cx).focus_handle(cx).is_focused(window);
        let header = div()
            .h(px(layout::SHEET_HEADER_HEIGHT))
            .px(px(layout::SHEET_PAD))
            .flex()
            .items_center()
            .gap(px(layout::SHEET_HEADER_GAP))
            .border_b(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .child(format!("new board in {}", self.vault))
            // Escape closes it too, never printed (revamp item 12e).
            .child(
                crate::chrome::icon_button_sized(
                    "new-board-close".into(),
                    "new-board-close".into(),
                    "icons/close.svg",
                    layout::SHEET_CLOSE_ICON,
                )
                .ml_auto()
                .mr(px(layout::SHEET_CLOSE_MARGIN))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(BoardSheetEvent::Close))),
            );
        let name = self.name.read(cx).value().trim().to_string();
        let folder = if name.is_empty() { "boards/".to_string() } else { format!("boards/{name}") };
        let name_field = form::field_with_hint(
            "name",
            format!(" \u{b7} its folder, {folder}"),
            "new-board-folder",
            form::field_box(focused(&self.name, cx)).child(div().flex_1().child(Input::new(&self.name))),
        );
        let columns_field = form::field_with_hint(
            "columns",
            " \u{b7} in order, by commas".to_string(),
            "new-board-columns-hint",
            form::field_box(focused(&self.columns, cx)).child(div().flex_1().child(Input::new(&self.columns))),
        );
        let body = div()
            .p(px(layout::SHEET_PAD))
            .flex()
            .flex_col()
            .gap(px(layout::SHEET_GAP))
            .child(name_field)
            .child(columns_field);
        let footer = div()
            .py(px(layout::SHEET_FOOTER_PAD.0))
            .px(px(layout::SHEET_FOOTER_PAD.1))
            .flex()
            .items_center()
            .gap(px(layout::SHEET_GAP))
            .border_t(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .children(self.error.clone().map(|error| {
                div()
                    .debug_selector(|| "new-board-error".into())
                    .flex_1()
                    .min_w_0()
                    .text_size(px(text::META))
                    .text_color(colour::FAILED)
                    .child(error)
            }))
            .child(
                div().ml_auto().child(
                    form::solid_button("new-board-create", "Create", Some(keymap::shown(Command::Confirm)))
                        .on_click(cx.listener(|sheet, _, window, cx| sheet.create(window, cx))),
                ),
            );
        let sheet = form::sheet()
            .id("new-board")
            .debug_selector(|| "new-board".into())
            .track_focus(&self.focus)
            .key_context(Scope::Form.context().unwrap_or_default())
            .on_action(cx.listener(|sheet, _: &Confirm, window, cx| sheet.create(window, cx)))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(BoardSheetEvent::Close)))
            .on_action(cx.listener(|_, _: &NextField, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PreviousField, window, cx| window.focus_prev(cx)))
            .absolute()
            .top(px(layout::SHEET_TOP))
            .left(px(((f32::from(viewport.width) - width) / 2.0).max(0.0)))
            .w(px(width))
            .child(header)
            .child(body)
            .child(footer);
        form::backdrop("new-board-backdrop", viewport).child(sheet)
    }
}
