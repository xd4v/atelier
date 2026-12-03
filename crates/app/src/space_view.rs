//! A space: its panes, split and resized (decisions.md §6 Space). The tree lives in
//! `atelier_core::space`; this draws it, with hairline dividers you can drag.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use atelier_core::space::{Axis, Layout, Node, PaneId, SplitId};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, ParentElement, Pixels, Render, Styled, Subscription, Window, actions, canvas,
    deferred, div, prelude::FluentBuilder, px,
};

use crate::terminal_view::{Exited, TerminalView};
use crate::theme::{colour, layout};

actions!(space, [SplitRight, SplitDown, ClosePane]);

/// What each pane runs: your login shell, or a program (tests use `/bin/cat`).
type Program = Option<(String, Vec<String>)>;

/// Bounds recorded while painting, for dragging dividers and sizing splits.
#[derive(Default)]
struct Measured {
    splits: HashMap<SplitId, Bounds<Pixels>>,
    panes: HashMap<PaneId, Bounds<Pixels>>,
}

pub struct SpaceView {
    layout: Layout,
    panes: HashMap<PaneId, Entity<TerminalView>>,
    program: Program,
    measured: Rc<RefCell<Measured>>,
    /// The divider being dragged.
    dragging: Option<(SplitId, Axis)>,
    focus: FocusHandle,
    _subscriptions: HashMap<PaneId, Vec<Subscription>>,
}

impl SpaceView {
    pub fn new(program: Program, window: &mut Window, cx: &mut Context<Self>) -> SpaceView {
        let mut space = SpaceView {
            layout: Layout::default(),
            panes: HashMap::new(),
            program,
            measured: Rc::default(),
            dragging: None,
            focus: cx.focus_handle(),
            _subscriptions: HashMap::new(),
        };
        space.open(space.layout.focused(), window, cx);
        space
    }

    /// The focused pane's terminal, which takes the keyboard.
    pub fn focused_terminal(&self) -> Option<&Entity<TerminalView>> {
        self.panes.get(&self.layout.focused())
    }

    /// Starts a terminal in a pane of the tree, and follows its focus and its exit.
    fn open(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let program = self.program.clone();
        let terminal = cx.new(|cx| TerminalView::new(program, window, cx));
        let subscriptions = vec![
            cx.on_focus(&terminal.focus_handle(cx), window, move |space, _, cx| {
                space.layout.focus(pane);
                cx.notify();
            }),
            cx.subscribe_in(&terminal, window, move |space, _, _: &Exited, window, cx| {
                space.close(pane, window, cx);
            }),
        ];
        self.panes.insert(pane, terminal);
        self._subscriptions.insert(pane, subscriptions);
    }

    fn focus_terminal(&self, window: &mut Window, cx: &mut App) {
        if let Some(terminal) = self.focused_terminal() {
            window.focus(&terminal.focus_handle(cx), cx);
        }
    }

    fn split(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = self.measured.borrow().panes.get(&self.layout.focused()).copied();
        let fits = bounds.is_none_or(|bounds| match axis {
            Axis::Row => can_split(f32::from(bounds.size.width), layout::HAIRLINE, layout::PANE_MIN.0),
            Axis::Column => can_split(f32::from(bounds.size.height), layout::HAIRLINE, layout::PANE_MIN.1),
        });
        if !fits {
            return;
        }
        let pane = self.layout.split(axis);
        self.open(pane, window, cx);
        self.focus_terminal(window, cx);
        cx.notify();
    }

    /// Closes a pane; the last one stays, showing how its program ended.
    fn close(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.layout.close(pane) {
            return;
        }
        self.panes.remove(&pane);
        self._subscriptions.remove(&pane);
        self.measured.borrow_mut().panes.remove(&pane);
        self.focus_terminal(window, cx);
        cx.notify();
    }

    fn split_right(&mut self, _: &SplitRight, window: &mut Window, cx: &mut Context<Self>) {
        self.split(Axis::Row, window, cx);
    }

    fn split_down(&mut self, _: &SplitDown, window: &mut Window, cx: &mut Context<Self>) {
        self.split(Axis::Column, window, cx);
    }

    fn close_pane(&mut self, _: &ClosePane, window: &mut Window, cx: &mut Context<Self>) {
        self.close(self.layout.focused(), window, cx);
    }

    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((split, axis)) = self.dragging else { return };
        let Some(bounds) = self.measured.borrow().splits.get(&split).copied() else { return };
        let ratio = match axis {
            Axis::Row => drag_ratio(
                f32::from(event.position.x),
                f32::from(bounds.origin.x),
                f32::from(bounds.size.width),
                layout::HAIRLINE,
                layout::PANE_MIN.0,
            ),
            Axis::Column => drag_ratio(
                f32::from(event.position.y),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.height),
                layout::HAIRLINE,
                layout::PANE_MIN.1,
            ),
        };
        self.layout.set_ratio(split, ratio);
        cx.notify();
    }

    fn end_drag(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.dragging.take().is_some() {
            cx.notify();
        }
    }

    /// One node of the tree: a pane, or a split with its divider between its two children.
    fn node(&self, node: &Node, cx: &mut Context<Self>) -> AnyElement {
        match node {
            Node::Pane(pane) => {
                let measured = self.measured.clone();
                let pane = *pane;
                div()
                    .relative()
                    .size_full()
                    .children(self.panes.get(&pane).cloned())
                    .child(record(move |bounds| {
                        measured.borrow_mut().panes.insert(pane, bounds);
                    }))
                    .into_any_element()
            }
            Node::Split(split) => {
                let row = split.axis == Axis::Row;
                let side = |grow: f32, child: AnyElement| {
                    div().flex_basis(px(0.)).flex_grow(grow).min_w_0().min_h_0().relative().child(child)
                };
                let (id, axis) = (split.id, split.axis);
                let measured = self.measured.clone();
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .when(row, |d| d.flex_row())
                    .when(!row, |d| d.flex_col())
                    .child(side(split.ratio, self.node(&split.first, cx)))
                    .child(self.divider(id, axis, cx))
                    .child(side(1.0 - split.ratio, self.node(&split.second, cx)))
                    .child(record(move |bounds| {
                        measured.borrow_mut().splits.insert(id, bounds);
                    }))
                    .into_any_element()
            }
        }
    }

    /// A hairline between two panes, grabbed across a wider band drawn above them both.
    fn divider(&self, split: SplitId, axis: Axis, cx: &mut Context<Self>) -> impl IntoElement {
        let row = axis == Axis::Row;
        let reach = px((layout::DIVIDER_GRAB - layout::HAIRLINE) / 2.0);
        let grab = div()
            .id(("divider", split.0))
            .absolute()
            .when(row, |d| d.top_0().bottom_0().left(-reach).w(px(layout::DIVIDER_GRAB)).cursor_col_resize())
            .when(!row, |d| d.left_0().right_0().top(-reach).h(px(layout::DIVIDER_GRAB)).cursor_row_resize())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |space, _, _, cx| {
                    space.dragging = Some((split, axis));
                    cx.stop_propagation();
                }),
            );
        div()
            .flex_none()
            .relative()
            .bg(colour::HAIRLINE)
            .when(row, |d| d.w(px(layout::HAIRLINE)).h_full())
            .when(!row, |d| d.h(px(layout::HAIRLINE)).w_full())
            .child(deferred(grab).with_priority(1))
    }
}

/// An invisible layer over its parent that reports the parent's bounds each frame.
fn record(on_bounds: impl FnOnce(Bounds<Pixels>) + 'static) -> impl IntoElement {
    canvas(move |bounds, _, _| on_bounds(bounds), |_, _, _, _| {}).absolute().size_full()
}

impl Focusable for SpaceView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SpaceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dragging = self.dragging.map(|(_, axis)| axis);
        div()
            .size_full()
            .key_context("Space")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::split_right))
            .on_action(cx.listener(Self::split_down))
            .on_action(cx.listener(Self::close_pane))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_drag))
            .when(dragging == Some(Axis::Row), |d| d.cursor_col_resize())
            .when(dragging == Some(Axis::Column), |d| d.cursor_row_resize())
            .child(self.node(self.layout.root(), cx))
    }
}

/// The first child's ratio when a divider is dragged to `pointer` (along the split's axis), in a
/// split starting at `origin` and `extent` long, with a `divider` between its children: each side
/// keeps at least `min`, and a split too small for two minimums stays even.
fn drag_ratio(pointer: f32, origin: f32, extent: f32, divider: f32, min: f32) -> f32 {
    let share = extent - divider;
    if share < 2.0 * min {
        return 0.5;
    }
    (pointer - origin).clamp(min, share - min) / share
}

/// Whether a pane `extent` long can split along that length and keep two panes of at least `min`.
fn can_split(extent: f32, divider: f32, min: f32) -> bool {
    extent - divider >= 2.0 * min
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point};
    use std::time::Duration;

    /// A space of `/bin/cat` panes, drawn.
    fn space(cx: &mut TestAppContext) -> (Entity<SpaceView>, &mut VisualTestContext) {
        cx.executor().allow_parking();
        let program = Some(("/bin/cat".to_string(), Vec::new()));
        let (space, cx) = cx.add_window_view(|window, cx| SpaceView::new(program, window, cx));
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).expect("one pane");
        cx.update(|window, cx| window.focus(&terminal.focus_handle(cx), cx));
        settle(cx);
        (space, cx)
    }

    /// Lets sizes settle and every pane redraw.
    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            std::thread::sleep(crate::theme::motion::RESIZE_SETTLE + Duration::from_millis(20));
            cx.executor().advance_clock(crate::theme::motion::RESIZE_SETTLE + Duration::from_millis(20));
        }
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn panes(space: &Entity<SpaceView>, cx: &mut VisualTestContext) -> Vec<u64> {
        space.read_with(cx, |space, _| space.layout.panes().into_iter().map(|p| p.0).collect())
    }

    /// How many sizes each pane's program received, in reading order.
    fn resizes(space: &Entity<SpaceView>, cx: &mut VisualTestContext) -> Vec<usize> {
        let terminals: Vec<_> =
            space.read_with(cx, |space, _| space.layout.panes().iter().map(|pane| space.panes[pane].clone()).collect());
        terminals.iter().map(|terminal| terminal.read_with(cx, |terminal, _| terminal.resizes())).collect()
    }

    #[gpui::test]
    fn splitting_right_and_down_opens_panes_each_resized_once(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        assert_eq!(resizes(&space, cx), [1], "the first size at once");
        cx.dispatch_action(SplitRight);
        settle(cx);
        assert_eq!(panes(&space, cx).len(), 2);
        assert_eq!(resizes(&space, cx), [2, 1], "the first pane once more, at half width");
        cx.dispatch_action(SplitDown);
        settle(cx);
        assert_eq!(resizes(&space, cx), [2, 2, 1]);
    }

    #[gpui::test]
    fn closing_leaves_the_last_pane(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.dispatch_action(SplitRight);
        settle(cx);
        let [_, second] = panes(&space, cx)[..] else { panic!("two panes") };
        assert_eq!(space.read_with(cx, |space, _| space.layout.focused().0), second);
        cx.dispatch_action(ClosePane);
        settle(cx);
        let [first] = panes(&space, cx)[..] else { panic!("one pane") };
        cx.dispatch_action(ClosePane);
        settle(cx);
        assert_eq!(panes(&space, cx), [first], "the last pane stays");
    }

    #[gpui::test]
    fn dragging_a_divider_resizes_once_it_settles(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.dispatch_action(SplitRight);
        settle(cx);
        let before = resizes(&space, cx);
        let bounds = space.read_with(cx, |space, _| *space.measured.borrow().splits.values().next().unwrap());
        let y = bounds.origin.y + bounds.size.height / 2.;
        let divider_x = bounds.origin.x + bounds.size.width / 2.;
        cx.simulate_mouse_down(point(divider_x, y), MouseButton::Left, Modifiers::default());
        for step in 1..=10 {
            cx.simulate_mouse_move(
                point(divider_x - px(15. * step as f32), y),
                MouseButton::Left,
                Modifiers::default(),
            );
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        cx.simulate_mouse_up(point(divider_x - px(150.), y), MouseButton::Left, Modifiers::default());
        settle(cx);
        let ratio = space.read_with(cx, |space, _| match space.layout.root() {
            Node::Split(split) => split.ratio,
            Node::Pane(_) => panic!("a split"),
        });
        assert!((ratio - (0.5 - 150.0 / f32::from(bounds.size.width))).abs() < 0.01, "{ratio}");
        let after: Vec<usize> = before.iter().map(|count| count + 1).collect();
        assert_eq!(resizes(&space, cx), after, "a ten-step drag costs each program one resize");
    }

    #[gpui::test]
    fn a_pane_closes_when_its_program_exits(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.dispatch_action(SplitRight);
        settle(cx);
        // Ctrl-D ends `cat` in the focused, new pane.
        cx.simulate_keystrokes("ctrl-d");
        for _ in 0..200 {
            settle_quick(cx);
            if panes(&space, cx).len() == 1 {
                break;
            }
        }
        assert_eq!(panes(&space, cx).len(), 1);
    }

    fn settle_quick(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        std::thread::sleep(Duration::from_millis(10));
    }

    #[test]
    fn a_dragged_divider_sets_the_ratio_and_keeps_both_sides() {
        // A 1001 px split with a 1 px divider: 1000 px to share.
        assert_eq!(drag_ratio(250.0, 0.0, 1001.0, 1.0, 100.0), 0.25);
        assert_eq!(drag_ratio(350.0, 100.0, 1001.0, 1.0, 100.0), 0.25, "from the split's own origin");
        assert_eq!(drag_ratio(10.0, 0.0, 1001.0, 1.0, 100.0), 0.1, "the first side keeps its minimum");
        assert_eq!(drag_ratio(990.0, 0.0, 1001.0, 1.0, 100.0), 0.9, "and so does the second");
        assert_eq!(drag_ratio(50.0, 0.0, 151.0, 1.0, 100.0), 0.5, "too small for two: stays even");
    }

    #[test]
    fn a_pane_splits_only_if_both_halves_fit() {
        assert!(can_split(401.0, 1.0, 200.0));
        assert!(!can_split(400.0, 1.0, 200.0));
    }
}
