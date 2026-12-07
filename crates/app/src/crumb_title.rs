//! What the title bar's breadcrumb names, renamed where it is said: a task's title in its space, a
//! board's name on the board (`docs/plans/board-menu.md`). A click makes it a field, Return or
//! clicking away keeps what is typed, Escape leaves it as it was, as for a tab, a column or a vault.
//! Nothing says it can be: you click a name to rename it.

use atelier_core::task::{TaskId, retitled};
use atelier_core::windows::Location;
use gpui::prelude::*;
use gpui::{
    Context, Entity, FocusHandle, KeyDownEvent, MouseButton, Pixels, Point, SharedString, Subscription, Window, div, px,
};
use gpui_base::input::{Input, InputEvent, InputState};

use crate::theme::layout;
use crate::workspace::Workspace;

pub struct CrumbTitle {
    workspace: Entity<Workspace>,
    renaming: Option<Renaming>,
    /// Where it was pressed, until let go: a move past the slop drags the window, a release
    /// renames.
    pressed: Option<Point<Pixels>>,
}

/// What a breadcrumb title renames.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Named {
    Task(TaskId),
    Board(String),
}

/// A title being typed: whose, its field, and what had the keyboard before.
struct Renaming {
    named: Named,
    shown: String,
    field: Entity<InputState>,
    was: Option<FocusHandle>,
    _kept: Subscription,
}

/// A board's name in the title bar, right-clicked: its menu, at the pointer.
pub struct BoardMenuAsked(pub String, pub Point<Pixels>);

impl gpui::EventEmitter<BoardMenuAsked> for CrumbTitle {}

impl CrumbTitle {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> CrumbTitle {
        cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
        CrumbTitle { workspace, renaming: None, pressed: None }
    }

    /// What is shown and its name as said: in a space its task, its title written, else its id; on
    /// a board, the board.
    fn shown(&self, cx: &gpui::App) -> Option<(Named, String)> {
        let workspace = self.workspace.read(cx);
        if let Location::Board(board) = workspace.current() {
            return Some((Named::Board(board.clone()), board.clone()));
        }
        let task = workspace.current().task()?.clone();
        let vault = workspace.model().read(cx).vault();
        let title = vault.find(&task).ok().and_then(|(_, summary)| summary.title.clone());
        let title = title.unwrap_or_else(|| task.to_string());
        Some((Named::Task(task), title))
    }

    /// Makes what is shown a field to rename it (a board's menu, Rename…).
    pub fn start_renaming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rename(window, cx);
    }

    /// The title becomes its field, all of it selected so typing replaces it.
    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((named, shown)) = self.shown(cx) else { return };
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
        self.renaming = Some(Renaming { named, shown, field, was, _kept: kept });
        cx.notify();
    }

    /// Keeps what was typed (`keep`) or leaves the title as it was; the keyboard goes back where it
    /// was.
    fn finish(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else { return };
        if keep && let Some(typed) = retitled(&renaming.shown, &renaming.field.read(cx).value()) {
            match renaming.named {
                Named::Task(task) => {
                    let model = self.workspace.read(cx).model().clone();
                    model.update(cx, |model, cx| model.retitle(&task, &typed, cx));
                }
                // Read kindly as a board's name: `Engine Room` is `engine-room`.
                Named::Board(board) => {
                    let name = atelier_core::ops::board_name_from(&typed);
                    if !name.is_empty() {
                        self.workspace.update(cx, |w, cx| w.rename_board(board, name, window, cx));
                    }
                }
            }
        }
        if let Some(was) = renaming.was {
            window.focus(&was, cx);
        }
        cx.notify();
    }
}

impl Render for CrumbTitle {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((named, title)) = self.shown(cx) else { return div().into_any_element() };
        if let Some(renaming) = self.renaming.as_ref().filter(|renaming| renaming.named == named) {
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
        let selector = match &named {
            Named::Task(task) => format!("crumb-title-{task}"),
            Named::Board(board) => format!("crumb-{board}"),
        };
        let board = match &named {
            Named::Board(board) => Some(board.clone()),
            Named::Task(_) => None,
        };
        div()
            .id("crumb-title")
            // A board's name: its menu (a task's title has none).
            .when_some(board, |crumb, board| {
                crumb.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |_, event: &gpui::MouseDownEvent, _, cx| {
                        cx.emit(BoardMenuAsked(board.clone(), event.position));
                        cx.stop_propagation();
                    }),
                )
            })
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
