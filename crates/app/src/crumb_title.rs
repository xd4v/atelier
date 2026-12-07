//! A task's title in the title bar's breadcrumb, renamed where it is said: a click makes it a
//! field, Return or clicking away keeps what is typed, Escape leaves it as it was, as for a tab, a
//! column or a vault. Nothing says it can be: you click a title to rename it.

use atelier_core::task::{TaskId, retitled};
use gpui::prelude::*;
use gpui::{
    Context, Entity, FocusHandle, KeyDownEvent, MouseButton, Pixels, Point, SharedString, Subscription, Window, div, px,
};
use gpui_base::input::{Input, InputEvent, InputState};

use crate::theme::layout;
use crate::workspace::Workspace;

pub struct TaskTitle {
    workspace: Entity<Workspace>,
    renaming: Option<Renaming>,
    /// Where it was pressed, until let go: a move past the slop drags the window, a release
    /// renames.
    pressed: Option<Point<Pixels>>,
}

/// A title being typed: whose, its field, and what had the keyboard before.
struct Renaming {
    task: TaskId,
    shown: String,
    field: Entity<InputState>,
    was: Option<FocusHandle>,
    _kept: Subscription,
}

impl TaskTitle {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> TaskTitle {
        cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
        TaskTitle { workspace, renaming: None, pressed: None }
    }

    /// The task shown and its title as said: the title written, else its id.
    fn shown(&self, cx: &gpui::App) -> Option<(TaskId, String)> {
        let task = self.workspace.read(cx).current().task()?.clone();
        let vault = self.workspace.read(cx).model().read(cx).vault();
        let title = vault.find(&task).ok().and_then(|(_, summary)| summary.title.clone());
        let title = title.unwrap_or_else(|| task.to_string());
        Some((task, title))
    }

    /// The title becomes its field, all of it selected so typing replaces it.
    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((task, shown)) = self.shown(cx) else { return };
        let field = cx.new(|cx| {
            let mut input = crate::form::input(InputState::new(window, cx));
            input.set_value(shown.clone(), window, cx);
            input.select_all(window, cx);
            input
        });
        let kept = cx.subscribe_in(&field, window, |title, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                title.finish(true, window, cx);
            }
        });
        let was = window.focused(cx);
        window.focus(&gpui::Focusable::focus_handle(field.read(cx), cx), cx);
        self.renaming = Some(Renaming { task, shown, field, was, _kept: kept });
        cx.notify();
    }

    /// Keeps what was typed (`keep`) or leaves the title as it was; the keyboard goes back where it
    /// was.
    fn finish(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else { return };
        if keep && let Some(title) = retitled(&renaming.shown, &renaming.field.read(cx).value()) {
            let model = self.workspace.read(cx).model().clone();
            model.update(cx, |model, cx| model.retitle(&renaming.task, &title, cx));
        }
        if let Some(was) = renaming.was {
            window.focus(&was, cx);
        }
        cx.notify();
    }
}

impl Render for TaskTitle {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((task, title)) = self.shown(cx) else { return div().into_any_element() };
        if let Some(renaming) = self.renaming.as_ref().filter(|renaming| renaming.task == task) {
            // Escape is the field's, before the space's keys see it.
            return div()
                .debug_selector(|| "crumb-title-field".into())
                .flex_1()
                .min_w_0()
                .capture_key_down(cx.listener(|title, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        title.finish(false, window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(Input::new(&renaming.field))
                .into_any_element();
        }
        let selector = format!("crumb-title-{task}");
        div()
            .id("crumb-title")
            .debug_selector(move || selector)
            // Kept from the title bar, which would drag the window at once.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|title, event: &gpui::MouseDownEvent, _, cx| {
                    title.pressed = Some(event.position);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|title, event: &gpui::MouseMoveEvent, window, _| {
                let Some(at) = title.pressed else { return };
                if event.pressed_button != Some(MouseButton::Left) {
                    title.pressed = None;
                } else if dragged(at, event.position) {
                    title.pressed = None;
                    window.start_window_move();
                }
            }))
            .on_click(cx.listener(|title, _, window, cx| {
                if title.pressed.take().is_some() {
                    title.rename(window, cx);
                }
            }))
            .child(SharedString::from(title))
            .into_any_element()
    }
}

/// A press at `from` now at `to` has moved past the slop: a drag, not a click.
fn dragged(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let slop = px(layout::TITLE_DRAG_SLOP);
    (to.x - from.x).abs() > slop || (to.y - from.y).abs() > slop
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn a_press_that_moves_past_the_slop_drags_one_that_jitters_clicks() {
        let at = point(px(100.), px(10.));
        assert!(!dragged(at, point(px(102.), px(9.))), "a click's jitter");
        assert!(!dragged(at, point(px(100.) + px(layout::TITLE_DRAG_SLOP), px(10.))), "at the slop");
        assert!(dragged(at, point(px(105.), px(10.))));
        assert!(dragged(at, point(px(100.), px(15.))));
    }
}
