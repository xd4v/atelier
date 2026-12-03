//! A space: its panes, split and resized (decisions.md §6 Space). The tree lives in
//! `atelier_core::space`; this draws it, with hairline dividers you can drag.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atelier_core::space::{Axis, Direction, Layout, Node, PaneId, SplitId};
use atelier_core::space_file::{self, AgentSession, SavedPane, SavedSpace};
use atelier_core::task::TaskId;
use atelier_terminal::session::working_directory;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseMoveEvent, ParentElement, Pixels, Render, SharedString, Styled, Subscription,
    Window, actions, canvas, deferred, div, prelude::FluentBuilder, px,
};

use crate::terminal_view::{Exited, Renamed, TerminalView};
use crate::theme::{colour, layout, motion};

actions!(
    space,
    [
        SplitRight,
        SplitDown,
        ClosePane,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        ResizeLeft,
        ResizeDown,
        ResizeUp,
        ResizeRight,
        EvenOut,
        RenamePane,
        TextBigger,
        TextSmaller,
        TextReset
    ]
);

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
    /// The window's terminal text size (⌃⌘= / ⌃⌘- / ⌃⌘0): every pane follows it.
    text_size: f32,
    focus: FocusHandle,
    /// Each pane's folder when it opened, for when its program has exited.
    opened_in: HashMap<PaneId, PathBuf>,
    /// Agent sessions carried from the saved space until agents run in panes (M3.3).
    agents: BTreeMap<PaneId, AgentSession>,
    /// Where the space is saved, when it is.
    saving: Option<Saving>,
    /// What went wrong saving or restoring, for the status bar.
    trouble: Option<SharedString>,
    _subscriptions: HashMap<PaneId, Vec<Subscription>>,
    _on_quit: Option<Subscription>,
}

struct Saving {
    store: Store,
    /// The layout last saved, or about to be.
    written: Layout,
    /// When the layout last changed, and whether a timer is armed to save it once it holds still.
    changed_at: Instant,
    armed: bool,
    /// Save jobs made, and the number of the last one written: an older job does nothing.
    jobs: u64,
    last_write: Arc<Mutex<u64>>,
}

/// Where a space is saved: a vault, and the space's task (`None` until tasks open, M2.3).
#[derive(Clone, Debug)]
pub struct Store {
    pub vault: PathBuf,
    pub task: Option<TaskId>,
}

impl SpaceView {
    /// The space saved in `store` as it was, or a fresh one; every change is saved from then on.
    /// A pane whose folder is gone reopens in `fallback`.
    pub fn open_saved(
        program: Program,
        store: Store,
        fallback: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SpaceView {
        let mut space = SpaceView::empty(program, cx);
        match space_file::load(&store.vault, store.task.as_ref()) {
            Ok(saved) => {
                let mut folders = HashMap::new();
                if let Some(saved) = saved {
                    space.layout = saved.layout;
                    for (pane, saved) in saved.panes {
                        folders.insert(pane, saved.cwd);
                        if let Some(agent) = saved.agent {
                            space.agents.insert(pane, agent);
                        }
                    }
                }
                for pane in space.layout.panes() {
                    let folder = folders.remove(&pane).flatten();
                    let cwd = space_file::reopen_in(folder.as_deref(), Path::is_dir, &fallback);
                    space.open(pane, Some(cwd), window, cx);
                }
                space.saving = Some(Saving {
                    store,
                    written: space.layout.clone(),
                    changed_at: cx.background_executor().now(),
                    armed: false,
                    jobs: 0,
                    last_write: Arc::default(),
                });
                // Quitting saves where each shell is now, `cd`s since the last change included.
                space._on_quit = Some(cx.on_app_quit(|space, cx| {
                    space.save_now(cx);
                    async {}
                }));
            }
            Err(e) => {
                // Left as it is, to be repaired or kept: this space is not saved over it.
                space.trouble = Some(format!("layout not restored: {e}").into());
                space.open(space.layout.focused(), None, window, cx);
            }
        }
        space
    }

    /// What went wrong saving or restoring the space, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone()
    }

    /// A fresh space of one pane, not saved.
    pub fn new(program: Program, window: &mut Window, cx: &mut Context<Self>) -> SpaceView {
        let mut space = SpaceView::empty(program, cx);
        space.open(space.layout.focused(), None, window, cx);
        space
    }

    fn empty(program: Program, cx: &mut Context<Self>) -> SpaceView {
        SpaceView {
            layout: Layout::default(),
            panes: HashMap::new(),
            program,
            measured: Rc::default(),
            dragging: None,
            text_size: crate::theme::terminal::TEXT_SIZE,
            focus: cx.focus_handle(),
            opened_in: HashMap::new(),
            agents: BTreeMap::new(),
            saving: None,
            trouble: None,
            _subscriptions: HashMap::new(),
            _on_quit: None,
        }
    }

    /// Notes a layout that differs from the one last saved, and arms one timer to save it once it
    /// holds still for `SAVE_SETTLE`.
    fn note_changes(&mut self, cx: &mut Context<Self>) {
        let Some(saving) = &mut self.saving else { return };
        if saving.written == self.layout {
            return;
        }
        saving.written = self.layout.clone();
        saving.changed_at = cx.background_executor().now();
        if !saving.armed {
            saving.armed = true;
            self.save_when_settled(motion::SAVE_SETTLE, cx);
        }
    }

    fn save_when_settled(&mut self, wait: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |space, cx| {
                let Some(saving) = &mut space.saving else { return };
                let still = cx.background_executor().now().saturating_duration_since(saving.changed_at);
                if still < motion::SAVE_SETTLE {
                    space.save_when_settled(motion::SAVE_SETTLE - still, cx);
                    return;
                }
                saving.armed = false;
                let Some(job) = space.save_job(cx) else { return };
                cx.spawn(async move |this, cx| {
                    let result = cx.background_executor().spawn(async move { job() }).await;
                    let _ = this.update(cx, |space, cx| {
                        space.saved(result);
                        cx.notify();
                    });
                })
                .detach();
            });
        })
        .detach();
    }

    /// The space as it is now, to be written off the UI thread: asking each shell for its folder
    /// and writing the file happen in the job. Jobs run in any order; a job older than the last
    /// one written does nothing.
    fn save_job(&mut self, cx: &App) -> Option<impl FnOnce() -> Result<(), String> + Send + 'static> {
        let saving = self.saving.as_mut()?;
        saving.jobs += 1;
        let (number, store, last_write) = (saving.jobs, saving.store.clone(), saving.last_write.clone());
        let layout = self.layout.clone();
        let panes: Vec<(PaneId, Option<u32>, Option<PathBuf>)> = layout
            .panes()
            .into_iter()
            .map(|pane| {
                let pid = self.panes.get(&pane).and_then(|terminal| terminal.read(cx).pid());
                (pane, pid, self.opened_in.get(&pane).cloned())
            })
            .collect();
        let agents = self.agents.clone();
        Some(move || {
            let mut written = last_write.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if *written > number {
                return Ok(());
            }
            let panes = panes
                .into_iter()
                .map(|(pane, pid, opened_in)| {
                    let cwd = pid.and_then(working_directory).or(opened_in);
                    (pane, SavedPane { cwd, agent: agents.get(&pane).cloned() })
                })
                .collect();
            let saved = SavedSpace { layout, panes };
            space_file::save(&store.vault, store.task.as_ref(), &saved).map_err(|e| e.to_string())?;
            *written = number;
            Ok(())
        })
    }

    /// Saves the space now, on this thread: for quitting, when there is no later.
    fn save_now(&mut self, cx: &App) {
        if let Some(job) = self.save_job(cx) {
            let result = job();
            self.saved(result);
        }
    }

    fn saved(&mut self, result: Result<(), String>) {
        self.trouble = result.err().map(|e| format!("layout not saved: {e}").into());
    }

    /// The focused pane's terminal, which takes the keyboard.
    pub fn focused_terminal(&self) -> Option<&Entity<TerminalView>> {
        self.panes.get(&self.layout.focused())
    }

    /// Starts a terminal in a pane of the tree, in `cwd` or where the app runs, and follows its
    /// focus and its exit.
    fn open(&mut self, pane: PaneId, cwd: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let program = self.program.clone();
        let text_size = self.text_size;
        let name = self.layout.name(pane).map(String::from);
        if let Some(cwd) = &cwd {
            self.opened_in.insert(pane, cwd.clone());
        }
        let terminal = cx.new(|cx| {
            let mut terminal = TerminalView::new(program, cwd, window, cx);
            terminal.set_text_size(text_size, cx);
            terminal.set_name(name, cx);
            terminal
        });
        let subscriptions = vec![
            cx.subscribe_in(&terminal, window, move |space, _, _: &Exited, window, cx| {
                space.close(pane, window, cx);
            }),
            cx.subscribe_in(&terminal, window, move |space, terminal, renamed: &Renamed, _, cx| {
                space.layout.rename(pane, &renamed.0);
                let name = space.layout.name(pane).map(String::from);
                terminal.update(cx, |terminal, cx| terminal.set_name(name, cx));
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
        self.open(pane, None, window, cx);
        self.focus_terminal(window, cx);
        cx.notify();
    }

    /// Closes a pane; the last one stays, showing how its program ended.
    fn close(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.layout.close(pane) {
            return;
        }
        self.panes.remove(&pane);
        self.opened_in.remove(&pane);
        self.agents.remove(&pane);
        self._subscriptions.remove(&pane);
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

    fn focus_toward(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.focus_toward(direction) {
            self.focus_terminal(window, cx);
            cx.notify();
        }
    }

    fn nudge(&mut self, direction: Direction, cx: &mut Context<Self>) {
        if self.layout.nudge(direction) {
            cx.notify();
        }
    }

    fn even_out(&mut self, _: &EvenOut, _: &mut Window, cx: &mut Context<Self>) {
        self.layout.even_out();
        cx.notify();
    }

    fn rename_pane(&mut self, _: &RenamePane, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(terminal) = self.focused_terminal().cloned() {
            terminal.update(cx, |terminal, cx| terminal.start_rename(window, cx));
        }
    }

    /// Sets the text size of every pane, within `TEXT_SIZE_RANGE`.
    fn set_text_size(&mut self, size: f32, cx: &mut Context<Self>) {
        let (min, max) = crate::theme::terminal::TEXT_SIZE_RANGE;
        self.text_size = size.clamp(min, max);
        for terminal in self.panes.values() {
            terminal.update(cx, |terminal, cx| terminal.set_text_size(self.text_size, cx));
        }
        cx.notify();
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
                let strength = pane_strength(pane == self.layout.focused(), self.panes.len());
                // A veil over the finished pane, not opacity on each glyph: it catches no clicks.
                let veil = (strength < 1.0).then(|| {
                    div().absolute().top_0().left_0().size_full().bg(Hsla::from(colour::GROUND).opacity(1.0 - strength))
                });
                div()
                    .relative()
                    .size_full()
                    .children(self.panes.get(&pane).cloned())
                    .children(veil)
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

/// An invisible layer over its parent that reports the parent's bounds each frame. Anchored at the
/// top left: unanchored, an absolute element sits after its siblings.
fn record(on_bounds: impl FnOnce(Bounds<Pixels>) + 'static) -> impl IntoElement {
    canvas(move |bounds, _, _| on_bounds(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

impl Focusable for SpaceView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SpaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The focused pane is wherever the focus is, a click or a field in it included: asked on
        // every render, which every focus change brings, so it cannot drift.
        let holding = self.panes.iter().find(|(_, terminal)| terminal.focus_handle(cx).contains_focused(window, cx));
        if let Some((pane, _)) = holding {
            let pane = *pane;
            self.layout.focus(pane);
        }
        self.note_changes(cx);
        // Painting records the bounds of what is on screen now; nothing of closed panes stays.
        *self.measured.borrow_mut() = Measured::default();
        let dragging = self.dragging.map(|(_, axis)| axis);
        div()
            .size_full()
            .key_context("Space")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::split_right))
            .on_action(cx.listener(Self::split_down))
            .on_action(cx.listener(Self::close_pane))
            .on_action(cx.listener(|space, _: &FocusLeft, window, cx| space.focus_toward(Direction::Left, window, cx)))
            .on_action(
                cx.listener(|space, _: &FocusRight, window, cx| space.focus_toward(Direction::Right, window, cx)),
            )
            .on_action(cx.listener(|space, _: &FocusUp, window, cx| space.focus_toward(Direction::Up, window, cx)))
            .on_action(cx.listener(|space, _: &FocusDown, window, cx| space.focus_toward(Direction::Down, window, cx)))
            .on_action(cx.listener(|space, _: &ResizeLeft, _, cx| space.nudge(Direction::Left, cx)))
            .on_action(cx.listener(|space, _: &ResizeRight, _, cx| space.nudge(Direction::Right, cx)))
            .on_action(cx.listener(|space, _: &ResizeUp, _, cx| space.nudge(Direction::Up, cx)))
            .on_action(cx.listener(|space, _: &ResizeDown, _, cx| space.nudge(Direction::Down, cx)))
            .on_action(cx.listener(Self::even_out))
            .on_action(cx.listener(Self::rename_pane))
            .on_action(cx.listener(|space, _: &TextBigger, _, cx| space.set_text_size(space.text_size + 1.0, cx)))
            .on_action(cx.listener(|space, _: &TextSmaller, _, cx| space.set_text_size(space.text_size - 1.0, cx)))
            .on_action(
                cx.listener(|space, _: &TextReset, _, cx| space.set_text_size(crate::theme::terminal::TEXT_SIZE, cx)),
            )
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

/// How strongly a pane is drawn: the focused one, or the only one, at full strength; the others
/// dimmed.
fn pane_strength(focused: bool, panes: usize) -> f32 {
    if focused || panes < 2 { 1.0 } else { colour::UNFOCUSED_PANE_STRENGTH }
}

/// Whether a pane `extent` long can split along that length and keep two panes of at least `min`.
fn can_split(extent: f32, divider: f32, min: f32) -> bool {
    extent - divider >= 2.0 * min
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point};

    /// Binds the app's keymap, lets real PTY threads run, and gives the program panes run.
    fn with_keymap(cx: &mut TestAppContext) -> Program {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        Some(("/bin/cat".to_string(), Vec::new()))
    }

    /// A space of `/bin/cat` panes, drawn, with the app's keymap bound.
    fn space(cx: &mut TestAppContext) -> (Entity<SpaceView>, &mut VisualTestContext) {
        let program = with_keymap(cx);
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

    fn focused(space: &Entity<SpaceView>, cx: &mut VisualTestContext) -> u64 {
        space.read_with(cx, |space, _| space.layout.focused().0)
    }

    fn root_ratio(space: &Entity<SpaceView>, cx: &mut VisualTestContext) -> f32 {
        space.read_with(cx, |space, _| match space.layout.root() {
            Node::Split(split) => split.ratio,
            Node::Pane(_) => panic!("a split"),
        })
    }

    #[gpui::test]
    fn the_keys_split_focus_resize_and_even_out(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        let [left, right] = panes(&space, cx)[..] else { panic!("two panes") };
        assert_eq!(focused(&space, cx), right);
        cx.simulate_keystrokes("alt-cmd-left");
        assert_eq!(focused(&space, cx), left);
        cx.simulate_keystrokes("alt-cmd-left");
        assert_eq!(focused(&space, cx), left, "nothing further left");
        cx.simulate_keystrokes("ctrl-shift-l");
        assert!((root_ratio(&space, cx) - 0.55).abs() < 1e-4);
        cx.simulate_keystrokes("ctrl-shift-cmd-=");
        assert!((root_ratio(&space, cx) - 0.5).abs() < 1e-4);
        cx.simulate_keystrokes("cmd-shift-d");
        settle(cx);
        assert_eq!(panes(&space, cx).len(), 3);
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert_eq!(panes(&space, cx).len(), 2);
    }

    #[gpui::test]
    fn the_text_size_follows_the_keys_in_every_pane(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        let sizes = |space: &Entity<SpaceView>, cx: &mut VisualTestContext| {
            let terminals: Vec<_> = space.read_with(cx, |space, _| space.panes.values().cloned().collect());
            terminals.iter().map(|t| t.read_with(cx, |t, _| t.text_size())).collect::<Vec<_>>()
        };
        cx.simulate_keystrokes("ctrl-cmd-= ctrl-cmd-=");
        assert_eq!(sizes(&space, cx), [14.0, 14.0]);
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        assert_eq!(sizes(&space, cx), [14.0, 14.0, 14.0], "a new pane takes the window's size");
        cx.simulate_keystrokes("ctrl-cmd-0");
        assert_eq!(sizes(&space, cx), [12.0, 12.0, 12.0]);
    }

    #[gpui::test]
    fn command_r_names_the_focused_pane(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        let pane = space.read_with(cx, |space, _| space.layout.focused());
        let terminal = space.read_with(cx, |space, _| space.panes[&pane].clone());
        cx.simulate_keystrokes("cmd-r");
        assert!(terminal.read_with(cx, |t, _| t.is_renaming()));
        // The current name is selected: typing replaces it.
        cx.simulate_input("server");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(!terminal.read_with(cx, |t, _| t.is_renaming()));
        assert_eq!(
            space.read_with(cx, |space, _| space.layout.name(pane).map(String::from)).as_deref(),
            Some("server")
        );

        // Escape leaves the name as it was.
        cx.simulate_keystrokes("cmd-r");
        cx.simulate_input("x");
        cx.simulate_keystrokes("escape");
        assert!(!terminal.read_with(cx, |t, _| t.is_renaming()));
        assert_eq!(
            space.read_with(cx, |space, _| space.layout.name(pane).map(String::from)).as_deref(),
            Some("server")
        );
    }

    /// The text on a pane's screen.
    /// A fresh folder under the system temp dir, its real path (`/private/var/...`), removed when
    /// dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let name = format!("atelier-app-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir.canonicalize().unwrap())
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A space of `/bin/cat` panes saved in `vault`, drawn, with the app's keymap bound.
    fn saved_space<'a>(
        cx: &'a mut TestAppContext,
        vault: &Path,
        fallback: &Path,
    ) -> (Entity<SpaceView>, &'a mut VisualTestContext) {
        let program = with_keymap(cx);
        let store = Store { vault: vault.to_path_buf(), task: None };
        let fallback = fallback.to_path_buf();
        let (space, cx) =
            cx.add_window_view(move |window, cx| SpaceView::open_saved(program, store, fallback, window, cx));
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).expect("a pane");
        cx.update(|window, cx| window.focus(&terminal.focus_handle(cx), cx));
        settle(cx);
        (space, cx)
    }

    /// Moves the clock on by `ms`, runs what fell due and draws.
    fn after(ms: u64, cx: &mut VisualTestContext) {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_saved_space_reopens_as_it_was(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let api = vault.0.join("api");
        std::fs::create_dir(&api).unwrap();
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        let Node::Split(root) = layout.root() else { unreachable!() };
        let root = root.id;
        layout.set_ratio(root, 0.3);
        layout.rename(right, "server");
        layout.focus(PaneId(0));
        let mut panes = BTreeMap::new();
        panes.insert(PaneId(0), SavedPane { cwd: Some("/gone/away".into()), agent: None });
        panes.insert(right, SavedPane { cwd: Some(api.clone()), agent: None });
        let saved = SavedSpace { layout: layout.clone(), panes };
        space_file::save(&vault.0, None, &saved).unwrap();

        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        assert!(space.read_with(cx, |space, _| space.layout == layout), "tree, ratio, name and focus");
        let terminal = |pane| space.read_with(cx, |space, _| space.panes[&pane].clone());
        let (left_view, right_view) = (terminal(PaneId(0)), terminal(right));
        let folder = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.pid()).and_then(working_directory)
        };
        assert_eq!(folder(&right_view, cx), Some(api));
        assert_eq!(folder(&left_view, cx), Some(vault.0.clone()), "a folder that is gone falls back");
        assert_eq!(right_view.read_with(cx, |view, _| view.name().map(String::from)), Some("server".into()));
        assert_eq!(space.read_with(cx, |space, _| space.trouble()), None);
    }

    #[gpui::test]
    fn changes_are_saved_once_they_settle(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let file = space_file::path(&vault.0, None);
        after(2_000, cx);
        assert!(!file.exists(), "nothing changed, nothing written");
        cx.dispatch_action(SplitRight);
        after(300, cx);
        cx.dispatch_action(EvenOut);
        cx.dispatch_action(ResizeLeft);
        after(300, cx);
        assert!(!file.exists(), "still changing 300 ms ago");
        after(250, cx);
        let saved = space_file::load(&vault.0, None).unwrap().expect("saved");
        assert!(space.read_with(cx, |space, _| space.layout == saved.layout));
        let focused = space.read_with(cx, |space, _| space.layout.focused());
        assert_eq!(saved.panes[&focused].cwd, std::env::current_dir().ok(), "where the pane's program works");
    }

    #[gpui::test]
    fn quitting_saves_at_once(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        cx.dispatch_action(SplitRight);
        after(0, cx);
        space.update(cx, |space, cx| space.save_now(cx));
        let saved = space_file::load(&vault.0, None).unwrap().expect("saved on quit, not 500 ms later");
        assert_eq!(saved.layout.panes().len(), 2);
    }

    #[gpui::test]
    fn a_file_it_cannot_read_is_left_alone_and_said(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let file = space_file::path(&vault.0, None);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{\"schema\":1,").unwrap();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        assert_eq!(panes(&space, cx).len(), 1, "a fresh space");
        let trouble = space.read_with(cx, |space, _| space.trouble()).expect("said");
        assert!(trouble.starts_with("layout not restored: "), "{trouble}");
        cx.dispatch_action(SplitRight);
        after(2_000, cx);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"schema\":1,", "never written over");
    }

    #[gpui::test]
    fn a_failed_save_is_said(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let vault = dir.0.join("not-a-folder");
        std::fs::write(&vault, "").unwrap();
        let (space, cx) = saved_space(cx, &vault, &dir.0);
        cx.dispatch_action(SplitRight);
        after(2_000, cx);
        let trouble = space.read_with(cx, |space, _| space.trouble()).expect("said");
        assert!(trouble.starts_with("layout not saved: "), "{trouble}");
    }

    fn screen_of(terminal: &Entity<TerminalView>, cx: &mut VisualTestContext) -> String {
        terminal.read_with(cx, |terminal, _| terminal.screen_text())
    }

    #[gpui::test]
    fn keys_typed_into_the_name_never_reach_the_program(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).unwrap();
        // `cat` holds a line until Return: if one leaks from the name field, `abc` is printed back.
        cx.simulate_input("abc");
        settle(cx);
        cx.simulate_keystrokes("cmd-r");
        cx.simulate_input("server");
        cx.simulate_keystrokes("backspace enter");
        settle(cx);
        assert_eq!(screen_of(&terminal, cx).matches("abc").count(), 1, "{}", screen_of(&terminal, cx));
        // Typing in the pane again goes to the program.
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(screen_of(&terminal, cx).matches("abc").count(), 2, "{}", screen_of(&terminal, cx));
    }

    #[gpui::test]
    fn a_click_reaches_a_dimmed_pane_through_its_veil(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        let [left, right] = panes(&space, cx)[..] else { panic!("two panes") };
        assert_eq!(focused(&space, cx), right);
        let bounds = space.read_with(cx, |space, _| space.measured.borrow().panes[&PaneId(left)]);
        let window = cx.update(|window, _| window.bounds().size);
        assert!(bounds.bottom() <= window.height, "the pane's bounds are where it is drawn: {bounds:?}");
        cx.simulate_click(bounds.center(), Modifiers::default());
        settle(cx);
        assert_eq!(focused(&space, cx), left);
    }

    #[gpui::test]
    fn measured_bounds_only_hold_what_is_on_screen(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        for _ in 0..20 {
            cx.dispatch_action(SplitRight);
            cx.dispatch_action(ClosePane);
        }
        settle(cx);
        let (splits, panes) = space.read_with(cx, |space, _| {
            let measured = space.measured.borrow();
            (measured.splits.len(), measured.panes.len())
        });
        assert_eq!((splits, panes), (0, 1), "nothing kept for panes and splits that are gone");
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
    fn only_the_focused_pane_is_at_full_strength() {
        use crate::theme::colour::UNFOCUSED_PANE_STRENGTH;
        assert_eq!(pane_strength(true, 3), 1.0);
        assert_eq!(pane_strength(false, 3), UNFOCUSED_PANE_STRENGTH);
        assert_eq!(pane_strength(false, 1), 1.0, "a pane alone is never dimmed");
    }

    #[test]
    fn a_pane_splits_only_if_both_halves_fit() {
        assert!(can_split(401.0, 1.0, 200.0));
        assert!(!can_split(400.0, 1.0, 200.0));
    }
}
