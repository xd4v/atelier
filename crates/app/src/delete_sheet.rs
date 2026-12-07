//! The dialog that asks before a task with live agents is deleted (`atelier-task-delete`), or a
//! board with its tasks (`docs/plans/board-menu.md`): which agents it stops, and what it deletes.
//! Like a sheet, it holds the window.

use atelier_core::delete::{BoardPlan, Plan};
use atelier_core::task::TaskId;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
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
    title: String,
    /// The agents it stops, named and counted (`Claude Code and pi are running in this task.
    /// Deleting stops them.`), and whether any works now (its dot lime, else blue); none, no line.
    agents: Option<(String, bool)>,
    goes: String,
    /// Its one solid button.
    confirm: &'static str,
    focus: FocusHandle,
}

impl DeleteSheet {
    pub fn new(task: TaskId, agents: String, working: bool, plan: &Plan, cx: &mut Context<Self>) -> DeleteSheet {
        let sentence = format!("{agents} running in this task. Deleting stops them.");
        DeleteSheet {
            title: format!("Delete {task}?"),
            agents: Some((sentence, working)),
            goes: plan.goes(),
            confirm: "Stop agents and delete",
            focus: cx.focus_handle(),
        }
    }

    /// For a board and its tasks: `agents`, those running in them, if any.
    pub fn for_board(agents: Option<(String, bool)>, plan: &BoardPlan, cx: &mut Context<Self>) -> DeleteSheet {
        let confirm = if agents.is_some() { "Stop agents and delete" } else { "Delete board" };
        let agents =
            agents.map(|(named, working)| (format!("{named} running in its tasks. Deleting stops them."), working));
        DeleteSheet {
            title: format!("Delete board {}?", plan.board),
            agents,
            goes: plan.goes(),
            confirm,
            focus: cx.focus_handle(),
        }
    }

    /// What it says: its title, its sentence about agents if any, what it deletes, its button.
    pub fn words(&self) -> (String, Option<String>, String, &'static str) {
        (
            self.title.clone(),
            self.agents.as_ref().map(|(sentence, _)| sentence.clone()),
            self.goes.clone(),
            self.confirm,
        )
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
        let (title, _, goes, confirm) = self.words();
        let said = self.agents.clone().map(|(sentence, working)| {
            let state = if working { DotState::Thinking } else { DotState::Waiting };
            div()
                .debug_selector(|| "delete-sheet-agents".into())
                .flex()
                .items_center()
                .gap(px(layout::STATUS_DOT_GAP))
                .text_size(px(text::META))
                .text_color(colour::TEXT_SECONDARY)
                .child(dot(state, "delete-sheet-dot", cx.reduce_motion()))
                .child(sentence)
        });
        let lines = form::dialog_lines().child(form::dialog_line("deletes", goes));
        let cancel =
            form::cancel_button("delete-cancel").on_click(cx.listener(|_, _, _, cx| cx.emit(DeleteChoice::Cancel)));
        let delete = form::solid_button("delete-confirm", confirm, Some(keymap::shown(Command::ConfirmDelete)))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DeleteChoice::Delete)));
        let dialog = form::dialog(viewport)
            .id("delete-sheet")
            .debug_selector(|| "delete-sheet".into())
            .key_context(Scope::Dialog.context().unwrap_or_default())
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &ConfirmDelete, _, cx| cx.emit(DeleteChoice::Delete)))
            .child(div().font_weight(text::SEMIBOLD).child(SharedString::from(title)))
            .children(said)
            .child(lines)
            .child(div().flex().justify_end().items_center().gap(px(layout::SHEET_GAP)).child(cancel).child(delete));
        form::backdrop("delete-backdrop", viewport)
            .key_context(Scope::Form.context().unwrap_or_default())
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(DeleteChoice::Cancel)))
            .child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atelier_core::delete::{Facts, plan};
    use gpui::{AppContext as _, TestAppContext, size};

    #[gpui::test]
    fn a_board_s_deletion_says_its_tasks_go_with_it_and_the_agents_it_stops(cx: &mut TestAppContext) {
        let facts = Facts { folder: Some("/w/core/a".into()), branches: vec!["/c/.git".into()], ..Facts::default() };
        let task = TaskId::parse("a").unwrap();
        let board = BoardPlan {
            board: "core".into(),
            folder: "/v/boards/core".into(),
            tasks: vec![(task, plan("/v/boards/core/a.md".into(), facts))],
        };
        let words = |agents: Option<(String, bool)>, cx: &mut TestAppContext| {
            let sheet = cx.update(|cx| cx.new(|cx| DeleteSheet::for_board(agents, &board, cx)));
            sheet.read_with(cx, |sheet, _| sheet.words())
        };
        let (title, said, goes, confirm) = words(None, cx);
        assert_eq!((title.as_str(), said, confirm), ("Delete board core?", None, "Delete board"));
        assert_eq!(goes, "the core folder \u{b7} 1 task \u{b7} their folders \u{b7} 1 branch");
        let (_, said, _, confirm) = words(Some(("pi is".into(), true)), cx);
        assert_eq!(said.as_deref(), Some("pi is running in its tasks. Deleting stops them."));
        assert_eq!(confirm, "Stop agents and delete");
    }

    #[gpui::test]
    fn the_dialog_is_drawn_to_the_mockup_s_measures(cx: &mut TestAppContext) {
        let facts =
            Facts { folder: Some("/v/work/b/drag-cards".into()), branches: vec!["/c/.git".into()], ..Facts::default() };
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
