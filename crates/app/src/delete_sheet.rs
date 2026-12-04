//! The dialog that asks before a task with live agents is deleted (`atelier-task-delete`): which
//! agents it stops, what goes to the Trash and what stays. Like a sheet, it holds the window.

use atelier_core::delete::Plan;
use atelier_core::task::TaskId;
use gpui::{
    App, BoxShadow, Context, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, point, px, relative,
};

use crate::dot::{DotState, dot};
use crate::form::{self, Cancel};
use crate::keymap::{self, Command, Scope};
use crate::theme::{colour, layout, text};

gpui::actions!(delete_sheet, [ConfirmDelete]);

/// What was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteChoice {
    Delete,
    Cancel,
}

impl EventEmitter<DeleteChoice> for DeleteSheet {}

pub struct DeleteSheet {
    task: TaskId,
    /// The agents it stops, named and counted, with their verb: `Claude Code and pi are`.
    agents: String,
    /// Whether any of them works now: the sentence's dot is lime, else blue.
    working: bool,
    goes: String,
    stays: Option<String>,
    focus: FocusHandle,
}

impl DeleteSheet {
    pub fn new(task: TaskId, agents: String, working: bool, plan: &Plan, cx: &mut Context<Self>) -> DeleteSheet {
        DeleteSheet { task, agents, working, goes: plan.goes(), stays: plan.stays(), focus: cx.focus_handle() }
    }

    /// What it says: its title, its sentence, what goes and what stays.
    pub fn words(&self) -> (String, String, String, Option<String>) {
        let sentence = format!("{} running in this task. Deleting stops them.", self.agents);
        (format!("Delete {}?", self.task), sentence, self.goes.clone(), self.stays.clone())
    }
}

impl Focusable for DeleteSheet {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DeleteSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = layout::DIALOG_WIDTH.min(f32::from(viewport.width) - 2.0 * layout::SHEET_MARGIN).max(0.0);
        let (title, sentence, goes, stays) = self.words();
        let state = if self.working { DotState::Thinking } else { DotState::Waiting };
        let said = div()
            .debug_selector(|| "delete-sheet-agents".into())
            .flex()
            .items_center()
            .gap(px(layout::STATUS_DOT_GAP))
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .child(dot(state, "delete-sheet-dot", cx.reduce_motion()))
            .child(sentence);
        let line = |label: &'static str, value: String| {
            div()
                .flex()
                .child(
                    div().flex_none().w(px(layout::DIALOG_LABEL_WIDTH)).text_color(colour::TEXT_SECONDARY).child(label),
                )
                .child(div().flex_1().min_w_0().child(value))
        };
        let lines = div()
            .flex()
            .flex_col()
            .gap(px(layout::ROW_GAP))
            .py(px(layout::DIALOG_LINES_PAD))
            .border_t(px(layout::HAIRLINE))
            .border_b(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .text_size(px(text::META))
            .child(line("to the Trash", goes))
            .children(stays.map(|stays| line("stays", stays)));
        let cancel = div()
            .id("delete-cancel")
            .debug_selector(|| "delete-cancel".into())
            .h(px(layout::BUTTON_HEIGHT))
            .px(px(layout::TEXT_BUTTON_PAD_X))
            .flex()
            .items_center()
            .gap(px(layout::DIALOG_KEY_GAP))
            .text_color(colour::TEXT_SECONDARY)
            .cursor_pointer()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DeleteChoice::Cancel)))
            .child("Cancel")
            .child(div().text_size(px(text::META)).child(keymap::shown(Command::Cancel)));
        let delete =
            form::solid_button("delete-confirm", "Stop agents and delete", Some(keymap::shown(Command::ConfirmDelete)))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DeleteChoice::Delete)));
        let (shadow_y, shadow_blur, shadow_strength) = layout::SHEET_SHADOW;
        let (pad_y, pad_x) = layout::DIALOG_PAD;
        let dialog = div()
            .id("delete-sheet")
            .debug_selector(|| "delete-sheet".into())
            .key_context(Scope::Dialog.context().unwrap_or_default())
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &ConfirmDelete, _, cx| cx.emit(DeleteChoice::Delete)))
            .absolute()
            .top(px(layout::DIALOG_TOP))
            .left(px(((f32::from(viewport.width) - width) / 2.0).max(0.0)))
            .w(px(width))
            .py(px(pad_y))
            .px(px(pad_x))
            .flex()
            .flex_col()
            .gap(px(layout::SHEET_GAP))
            .bg(colour::SHEET)
            .border(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .rounded(px(layout::SHEET_RADIUS))
            .shadow(vec![BoxShadow {
                color: Hsla::black().opacity(shadow_strength),
                offset: point(px(0.0), px(shadow_y)),
                blur_radius: px(shadow_blur),
                spread_radius: px(0.0),
                inset: false,
            }])
            .text_color(colour::TEXT)
            .text_size(px(text::BODY))
            .line_height(relative(text::LINE_HEIGHT))
            .child(div().font_weight(text::SEMIBOLD).child(SharedString::from(title)))
            .child(said)
            .child(lines)
            .child(div().flex().justify_end().items_center().gap(px(layout::SHEET_GAP)).child(cancel).child(delete));
        // The backdrop takes the pointer: nothing under the dialog reacts while it is open.
        div()
            .id("delete-backdrop")
            .key_context(Scope::Form.context().unwrap_or_default())
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(DeleteChoice::Cancel)))
            .w(viewport.width)
            .h(viewport.height)
            .bg(colour::BACKDROP)
            .occlude()
            .child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atelier_core::delete::{Facts, plan};
    use gpui::{TestAppContext, size};

    #[gpui::test]
    fn the_dialog_is_drawn_to_the_mockup_s_measures(cx: &mut TestAppContext) {
        let facts = Facts { folder: Some("/v/work/b/drag-cards".into()), worktrees: 1, ..Facts::default() };
        let plan = plan("/v/boards/b/drag-cards.md".into(), facts);
        let task = TaskId::parse("drag-cards").unwrap();
        let (_, cx) =
            cx.add_window_view(|_, cx| DeleteSheet::new(task, "Claude Code and pi are".into(), true, &plan, cx));
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let dialog = cx.debug_bounds("delete-sheet").unwrap();
        assert_eq!(
            (dialog.origin.x, dialog.origin.y, dialog.size.width),
            (px(480.), px(200.), px(480.)),
            "480 wide, centred, 200 down"
        );
        let confirm = cx.debug_bounds("delete-confirm").unwrap();
        assert_eq!(
            (confirm.size.height, confirm.right()),
            (px(32.), dialog.right() - px(24. + layout::HAIRLINE)),
            "at the right, inside its border and padding"
        );
        let cancel = cx.debug_bounds("delete-cancel").unwrap();
        assert_eq!(confirm.left() - cancel.right(), px(16.), "16 px apart");
        assert!(cx.debug_bounds("delete-sheet-agents").is_some());
    }
}
