//! A board on screen (decisions.md §6 Board, `mockups/atelier-board.html`): its columns side by
//! side, each a list that only lays out the rows in view. The columns come from
//! `atelier_core::board_view`, rebuilt when the board's files change and once a minute for the
//! ages; nothing is read from disk here.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::SystemTime;

use atelier_core::board_view::{self, ColumnView, RowState, RowView, Side};
use atelier_core::task::TaskId;
use atelier_core::windows::{self, Location};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement,
    ListAlignment, ListOffset, ListState, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Task, WeakEntity, Window, actions, canvas, div, list, prelude::FluentBuilder, px, relative,
};

use crate::dot::{DotState, dot};
use crate::theme::{colour, layout, motion, text};
use crate::vault_model::{VaultChanged, VaultModel};

actions!(
    board,
    [
        OpenBoard1,
        OpenBoard2,
        OpenBoard3,
        OpenBoard4,
        OpenBoard5,
        OpenBoard6,
        OpenBoard7,
        OpenBoard8,
        OpenBoard9,
        MoveTaskLeft,
        MoveTaskRight
    ]
);

pub struct BoardView {
    model: Entity<VaultModel>,
    /// The board shown, by name; `None` when the vault has no board.
    board: Option<String>,
    columns: Vec<Rc<ColumnView>>,
    /// One per column: what it has laid out and where it is scrolled.
    lists: Vec<ListState>,
    focus: FocusHandle,
    /// What went wrong saving where the window is.
    trouble: Option<SharedString>,
    /// The row under the pointer: what ⌥← and ⌥→ move.
    hovered: Option<TaskId>,
    /// The task a key just moved: the keys keep moving it, wherever its row went, until the
    /// pointer moves (else a second ⌥→ would move whatever slid under the pointer).
    held: Option<TaskId>,
    /// The task being dragged, while it is.
    dragging: Option<DraggedTask>,
    /// Each column's width as last painted.
    widths: Rc<RefCell<Vec<Pixels>>>,
    /// Where the pointer was last seen, to tell a real move from a row moving under it.
    pointer: Option<gpui::Point<gpui::Pixels>>,
    _changed: Subscription,
    _ages: Task<()>,
}

impl BoardView {
    /// Shows `board`, or the first board when it is `None` or gone.
    pub fn new(model: Entity<VaultModel>, board: Option<String>, cx: &mut Context<Self>) -> BoardView {
        let changed = cx.subscribe(&model, |view: &mut BoardView, _, changed: &VaultChanged, cx| {
            // Another board's change leaves this one alone.
            if changed.0.is_none() || changed.0 == view.board {
                view.refresh(cx);
            }
        });
        let ages = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(motion::AGES).await;
                if this.update(cx, |view, cx| view.refresh(cx)).is_err() {
                    return;
                }
            }
        });
        let mut view = BoardView {
            model,
            board,
            columns: Vec::new(),
            lists: Vec::new(),
            focus: cx.focus_handle(),
            trouble: None,
            hovered: None,
            held: None,
            dragging: None,
            widths: Rc::default(),
            pointer: None,
            _changed: changed,
            _ages: ages,
        };
        view.refresh(cx);
        view
    }

    /// The board shown.
    pub fn board(&self) -> Option<&str> {
        self.board.as_deref()
    }

    /// How many tasks the board shown has.
    pub fn task_count(&self) -> usize {
        self.columns.iter().map(|column| column.rows.len()).sum()
    }

    /// What went wrong saving where the window is, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone()
    }

    /// Shows `board`, if the vault has it.
    pub fn open(&mut self, board: &str, cx: &mut Context<Self>) {
        if self.board.as_deref() != Some(board) && self.model.read(cx).vault().board(board).is_some() {
            self.board = Some(board.to_string());
            self.lists.clear();
            self.refresh(cx);
            self.save_location(cx);
        }
    }

    /// Saves the board shown, so the next launch opens it (off the UI thread).
    fn save_location(&mut self, cx: &mut Context<Self>) {
        let Some(board) = self.board.clone() else { return };
        let root = self.model.read(cx).root().to_path_buf();
        let saving = cx.background_executor().spawn(async move { windows::save(&root, &[Location::Board(board)]) });
        cx.spawn(async move |this, cx| {
            let saved = saving.await;
            let _ = this.update(cx, |view, cx| {
                view.trouble = saved.err().map(|e| format!("where this window is was not saved: {e}").into());
                cx.notify();
            });
        })
        .detach();
    }

    /// Moves the task under the pointer to the column beside it (⌥← / ⌥→).
    fn move_hovered(&mut self, side: Side, cx: &mut Context<Self>) {
        let Some(id) = self.held.clone().or_else(|| self.hovered.clone()) else { return };
        self.held = Some(id.clone());
        let vault = self.model.read(cx).vault();
        let to = vault.find(&id).ok().and_then(|(board, _)| board_view::beside(board, &id, side)).map(String::from);
        if let Some(to) = to {
            self.model.update(cx, |model, cx| model.move_task(&id, &to, cx));
        }
    }

    /// A task dropped on column `index`: moved there, unless it came from it.
    fn drop_into(&mut self, index: usize, dragged: &DraggedTask, cx: &mut Context<Self>) {
        let Some(to) = self.columns.get(index).map(|column| column.name.clone()) else { return };
        self.held = None;
        self.model.update(cx, |model, cx| model.move_task(&dragged.id, &to, cx));
    }

    /// Shows the board at `index` in sidebar order (⌘1 to ⌘9), if there is one.
    fn open_nth(&mut self, index: usize, cx: &mut Context<Self>) {
        let name = self.model.read(cx).vault().boards().nth(index).map(|board| board.name().to_string());
        if let Some(name) = name {
            self.open(&name, cx);
        }
    }

    /// Builds the columns again from the vault; the screen changes only if they did. A board that
    /// is gone gives way to the first one.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let vault = self.model.read(cx).vault();
        let shown = self.board.as_deref().and_then(|name| vault.board(name)).or_else(|| vault.boards().next());
        let name = shown.map(|board| board.name().to_string());
        let columns: Vec<ColumnView> = shown.map_or(Vec::new(), |board| board_view::columns(board, SystemTime::now()));
        if name != self.board {
            self.board = name;
            self.lists.clear();
        }
        if self.lists.len() != columns.len() {
            self.lists = columns
                .iter()
                .map(|c| ListState::new(c.rows.len(), ListAlignment::Top, px(layout::LIST_OVERDRAW)))
                .collect();
        } else {
            if self.columns.iter().map(|c| c.as_ref()).eq(columns.iter()) {
                return;
            }
            for ((list, old), new) in self.lists.iter().zip(&self.columns).zip(&columns) {
                if old.rows != new.rows {
                    // Laid out again, the scroll kept as near as the rows allow.
                    let top = list.logical_scroll_top();
                    list.splice(0..old.rows.len(), new.rows.len());
                    let item_ix = top.item_ix.min(new.rows.len().saturating_sub(1));
                    list.scroll_to(ListOffset { item_ix, ..top });
                }
            }
        }
        self.columns = columns.into_iter().map(Rc::new).collect();
        cx.notify();
    }
}

impl Focusable for BoardView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for BoardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let from = self.dragging.as_ref().map(|dragged| dragged.from);
        let dragged = self.dragging.as_ref().map(|dragged| dragged.id.clone());
        // Each column's width, recorded as it is painted: a dragged row's copy keeps it.
        self.widths.borrow_mut().resize(self.columns.len(), px(layout::COLUMN_MIN_WIDTH));
        let columns = self.columns.iter().zip(&self.lists).enumerate().map(|(index, (column, state))| {
            let (rows, this, dragged, widths) = (column.clone(), this.clone(), dragged.clone(), self.widths.clone());
            let group = SharedString::from(format!("column-group-{index}"));
            let record = self.widths.clone();
            div()
                .id(("column", index))
                .debug_selector(move || format!("column-{index}"))
                .group(group.clone())
                .relative()
                .on_drop(cx.listener(move |view, dragged: &DraggedTask, _, cx| view.drop_into(index, dragged, cx)))
                .flex_basis(px(0.))
                .flex_grow(1.)
                .flex_shrink_0()
                .min_w(px(layout::COLUMN_MIN_WIDTH))
                .h_full()
                .flex()
                .flex_col()
                .child(header(index, column, (from.is_some() && from != Some(index)).then_some(group)))
                .child(
                    list(state.clone(), move |ix, _, _| {
                        let row_view = &rows.rows[ix];
                        let veiled = dragged.as_ref() == Some(&row_view.id);
                        let width = widths.borrow().get(index).copied().unwrap_or(px(layout::COLUMN_MIN_WIDTH));
                        row(row_view, index, veiled, width, this.clone())
                    })
                    .flex_1(),
                )
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if let Some(width) = record.borrow_mut().get_mut(index) {
                                *width = bounds.size.width;
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
        });
        div()
            .id("board")
            .key_context("Board")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, window, cx| {
                // Escape lets go of a drag where it started: nothing moves, nothing is written.
                if event.keystroke.key == "escape" && cx.has_active_drag() {
                    cx.stop_active_drag(window);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|view, event: &gpui::MouseMoveEvent, _, _| {
                if view.pointer != Some(event.position) {
                    view.pointer = Some(event.position);
                    view.held = None;
                }
            }))
            .on_action(cx.listener(|view, _: &MoveTaskLeft, _, cx| view.move_hovered(Side::Left, cx)))
            .on_action(cx.listener(|view, _: &MoveTaskRight, _, cx| view.move_hovered(Side::Right, cx)))
            .on_action(cx.listener(|view, _: &OpenBoard1, _, cx| view.open_nth(0, cx)))
            .on_action(cx.listener(|view, _: &OpenBoard2, _, cx| view.open_nth(1, cx)))
            .on_action(cx.listener(|view, _: &OpenBoard3, _, cx| view.open_nth(2, cx)))
            .on_action(cx.listener(|view, _: &OpenBoard4, _, cx| view.open_nth(3, cx)))
            .on_action(cx.listener(|view, _: &OpenBoard5, _, cx| view.open_nth(4, cx)))
            .on_action(cx.listener(|view, _: &OpenBoard6, _, cx| view.open_nth(5, cx)))
            .on_action(cx.listener(|view, _: &OpenBoard7, _, cx| view.open_nth(6, cx)))
            .on_action(cx.listener(|view, _: &OpenBoard8, _, cx| view.open_nth(7, cx)))
            .on_action(cx.listener(|view, _: &OpenBoard9, _, cx| view.open_nth(8, cx)))
            .size_full()
            .overflow_x_scroll()
            .text_size(px(text::META))
            .line_height(relative(text::LINE_HEIGHT))
            .child(div().h_full().min_w_full().flex().gap(px(layout::COLUMN_GAP)).children(columns))
    }
}

/// A task being dragged: which, and from which column.
#[derive(Clone, Debug)]
pub struct DraggedTask {
    pub id: TaskId,
    pub from: usize,
}

/// A dragged task's copy, under the pointer.
struct DragPreview {
    row: RowView,
    width: Pixels,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(self.width)
            .bg(colour::GROUND)
            .text_color(colour::TEXT)
            .font_family(text::FAMILY)
            .text_size(px(text::META))
            .line_height(relative(text::LINE_HEIGHT))
            .child(row_body(&self.row))
    }
}

/// A column's name and count over a hairline; the hairline turns blue while a task dragged from
/// another column is over this one (`drop_group`), where it can land.
fn header(index: usize, column: &ColumnView, drop_group: Option<SharedString>) -> impl IntoElement {
    div()
        .debug_selector(move || format!("column-header-{index}"))
        .when_some(drop_group, |header, group| {
            header.group_drag_over::<DraggedTask>(group, |style| style.border_color(colour::YOU))
        })
        .flex_none()
        .flex()
        .items_center()
        .pb(px(layout::COLUMN_HEADER_PAD_BOTTOM))
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .child(
            div()
                .flex()
                .gap(px(layout::COLUMN_HEADER_GAP))
                .text_color(colour::TEXT_SECONDARY)
                .child(SharedString::from(column.name.clone()))
                .child(SharedString::from(column.rows.len().to_string())),
        )
}

/// A task row in column `column`: it can be hovered (for ⌥← / ⌥→) and dragged; `veiled` while
/// it is the one being dragged.
fn row(row: &RowView, column: usize, veiled: bool, width: Pixels, board: WeakEntity<BoardView>) -> AnyElement {
    let task = row.id.clone();
    let id = row.id.to_string();
    let (selector, veil) = (format!("row-{id}"), format!("veil-{id}"));
    let preview = row.clone();
    let dragged = DraggedTask { id: task.clone(), from: column };
    let on_drag_board = board.clone();
    div()
        .id(SharedString::from(format!("row-{id}")))
        .debug_selector(move || selector)
        .relative()
        .on_hover(move |hovered, _, cx| {
            let _ = board.update(cx, |board, _| {
                if *hovered {
                    board.hovered = Some(task.clone());
                } else if board.hovered.as_ref() == Some(&task) {
                    board.hovered = None;
                }
            });
        })
        .on_drag(dragged, move |dragged, _, _, cx| {
            let copy = cx.new(|_| DragPreview { row: preview.clone(), width });
            let board = on_drag_board.clone();
            let _ = board.update(cx, |board, cx| {
                board.dragging = Some(dragged.clone());
                cx.notify();
            });
            // However the drag ends (a drop, Escape, a release anywhere), its copy goes.
            cx.observe_release(&copy, move |_, cx| {
                let _ = board.update(cx, |board, cx| {
                    board.dragging = None;
                    cx.notify();
                });
            })
            .detach();
            copy
        })
        .child(row_body(row))
        .when(veiled, |row| {
            // A veil of the ground over the whole row, not opacity on each part of it.
            let strength = colour::DRAGGED_ROW_STRENGTH;
            row.child(
                div()
                    .debug_selector(move || veil)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(Hsla::from(colour::GROUND).opacity(1.0 - strength)),
            )
        })
        .into_any_element()
}

/// What a row shows: its dot, title and assignee, then the meta line, over a hairline.
fn row_body(row: &RowView) -> impl IntoElement {
    let id = row.id.to_string();
    let state = match row.state {
        RowState::Idle => DotState::Idle,
        RowState::Waiting => DotState::Waiting,
        RowState::Signed => DotState::Signed,
    };
    let title_colour = if row.state == RowState::Signed { colour::TEXT_SECONDARY } else { colour::TEXT };
    div()
        .py(px(layout::ROW_PAD))
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .flex()
        .flex_col()
        .gap(px(layout::ROW_GAP))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(layout::ROW_COLUMN_GAP))
                .child(dot(state, SharedString::from(format!("dot-{id}")), false))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(text::SEMIBOLD)
                        .text_color(title_colour)
                        .child(SharedString::from(row.title.clone())),
                )
                .when_some(row.assignee.as_deref(), |line, name| line.child(avatar(&id, name))),
        )
        .child(
            div()
                .pl(px(layout::DOT + layout::ROW_COLUMN_GAP))
                .text_color(colour::TEXT_SECONDARY)
                .child(SharedString::from(row.meta.clone())),
        )
}

/// The assignee as their initial in a circle: there is no picture of anyone yet.
fn avatar(id: &str, name: &str) -> impl IntoElement {
    let selector = format!("avatar-{id}");
    let initial: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    div()
        .debug_selector(move || selector)
        .flex_none()
        .size(px(layout::AVATAR))
        .rounded_full()
        .bg(colour::HAIRLINE)
        .flex()
        .items_center()
        .justify_center()
        .text_color(colour::TEXT_SECONDARY)
        .child(SharedString::from(initial))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use atelier_core::vault::Vault;
    use gpui::{AppContext, Bounds, Pixels, TestAppContext, VisualTestContext, size};

    const FILES: &[(&str, &str)] = &[
        ("boards/b/board.yml", "columns: [todo, in-progress, review, done]\n"),
        ("boards/b/shortcuts.md", "---\nstatus: todo\n---\n# Keyboard shortcuts for moving tasks\n"),
        ("boards/b/export-md.md", "---\nstatus: todo\nassignee: david\n---\n# Export a board as markdown\n"),
        ("boards/b/drag-cards.md", "---\nstatus: in-progress\nassignee: david\n---\n# Drag tasks between columns\n"),
        ("boards/b/pane-layout.md", "---\nstatus: review\n---\n# Persist pane layout per task\n"),
        ("boards/b/pty-resize.md", "---\nstatus: done\n---\n# Resize the PTY\n"),
        ("boards/other/x.md", "---\nstatus: todo\n---\n# X\n"),
    ];

    fn board<'a>(
        cx: &'a mut TestAppContext,
        vault: &TempDir,
        width: f32,
    ) -> (Entity<BoardView>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        let root = vault.0.clone();
        let loaded = Vault::load(&root).unwrap();
        let model = cx.new(|cx| VaultModel::new(root, loaded, cx));
        let (view, cx) = cx.add_window_view(|_, cx| BoardView::new(model, Some("b".into()), cx));
        cx.simulate_resize(size(gpui::px(width), gpui::px(700.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (view, cx)
    }

    fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(selector).unwrap_or_else(|| panic!("no element `{selector}`"))
    }

    #[gpui::test]
    fn the_board_shows_its_columns_and_rows(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = board(cx, &vault, 1000.);
        let columns = view.read_with(cx, |view, _| {
            view.columns
                .iter()
                .map(|c| (c.name.clone(), c.rows.iter().map(|r| r.id.to_string()).collect::<Vec<_>>()))
                .collect::<Vec<_>>()
        });
        assert_eq!(columns.len(), 4);
        assert_eq!(columns[0].0, "todo");
        assert_eq!(columns[0].1.len(), 2);
        assert_eq!(columns[3].1, ["pty-resize"]);
        assert_eq!(view.read_with(cx, |view, _| view.board().map(String::from)), Some("b".into()));
    }

    #[gpui::test]
    fn the_board_lays_out_at_the_mockup_s_measures(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        // The mockup's 1440 px window, less the sidebar and the main area's padding.
        let (_, cx) = board(cx, &vault, 1440. - layout::SIDEBAR_WIDTH - 2. * layout::MAIN_PAD.1);
        let (todo, progress) = (bounds(cx, "column-0"), bounds(cx, "column-1"));
        assert_eq!(todo.origin.x, px(0.));
        assert_eq!(progress.origin.x - todo.right(), px(layout::COLUMN_GAP));
        assert_eq!(todo.size.width, progress.size.width, "columns share the width");
        let header = bounds(cx, "column-header-0");
        assert_eq!(header.size.height, px(18. + layout::COLUMN_HEADER_PAD_BOTTOM + layout::HAIRLINE));
        let row = bounds(cx, "row-drag-cards");
        assert_eq!(row.origin.y, header.bottom());
        // Padding, an 18 px title line, the gap, an 18 px meta line, padding, a hairline.
        assert_eq!(row.size.height, px(2. * layout::ROW_PAD + 18. + layout::ROW_GAP + 18. + layout::HAIRLINE));
        let avatar = bounds(cx, "avatar-drag-cards");
        assert_eq!((avatar.size.width, avatar.right()), (px(layout::AVATAR), row.right()));
    }

    fn ids(view: &Entity<BoardView>, cx: &mut VisualTestContext, column: usize) -> Vec<String> {
        view.read_with(cx, |view, _| view.columns[column].rows.iter().map(|r| r.id.to_string()).collect())
    }

    /// Lets the watcher, the background reads and the board run until `done` holds (5 s at most).
    fn until(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) -> bool {
        for _ in 0..500 {
            cx.run_until_parked();
            if done(cx) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    #[gpui::test]
    fn the_board_follows_its_files(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = board(cx, &vault, 1000.);
        std::thread::sleep(std::time::Duration::from_millis(200));
        vault.write("boards/b/fresh.md", "---\nstatus: todo\n---\n# Fresh\n");
        assert!(
            until(cx, |cx| ids(&view, cx, 0).first().map(String::as_str) == Some("fresh")),
            "{:?}",
            ids(&view, cx, 0)
        );
        vault.write("boards/b/fresh.md", "---\nstatus: review\n---\n# Fresh\n");
        assert!(until(cx, |cx| ids(&view, cx, 2).contains(&"fresh".to_string())), "moved by hand to review");
        std::fs::remove_dir_all(vault.0.join("boards/b")).unwrap();
        assert!(until(cx, |cx| view.read_with(cx, |v, _| v.board() == Some("other"))), "a board that is gone");
    }

    #[gpui::test]
    fn command_and_a_number_opens_that_board_in_sidebar_order(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = board(cx, &vault, 1000.);
        cx.update(|window, cx| window.focus(&view.focus_handle(cx), cx));
        cx.dispatch_action(OpenBoard2);
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |v, _| v.board().map(String::from)), Some("other".into()));
        cx.dispatch_action(OpenBoard9);
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |v, _| v.board().map(String::from)), Some("other".into()), "no ninth board");
        cx.dispatch_action(OpenBoard1);
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |v, _| v.board().map(String::from)), Some("b".into()));
    }

    #[gpui::test]
    fn the_board_shown_is_saved_for_the_next_launch(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = board(cx, &vault, 1000.);
        assert_eq!(windows::load(&vault.0).unwrap(), [], "showing the board it was given saves nothing");
        view.update(cx, |view, cx| view.open("other", cx));
        cx.run_until_parked();
        assert_eq!(windows::load(&vault.0).unwrap(), [Location::Board("other".into())]);
        assert_eq!(view.read_with(cx, |view, _| view.trouble()), None);
    }

    /// A frame of a 1,000-task board, drawn with the real macOS text system and the bundled font
    /// (the default test platform shapes no text): the first, then each step of a trackpad scroll
    /// through the longest column. `cargo test -p atelier-app -- --ignored a_thousand`; CI sets
    /// `ATELIER_BUDGET_FACTOR=2` for its noisier runners.
    #[test]
    #[ignore = "a benchmark: run with --ignored"]
    fn a_thousand_task_board_scrolls_within_a_frame() {
        use std::time::{Duration, Instant};
        let statuses = [("todo", 400), ("in-progress", 300), ("review", 100), ("done", 200)];
        let mut files = Vec::new();
        for (status, count) in statuses {
            for i in 0..count {
                // Some titles wrap, as real ones do.
                let title =
                    if i % 3 == 0 { "A longer task title that wraps onto a second line here" } else { "Short title" };
                files.push((
                    format!("boards/big/{status}-{i}.md"),
                    format!("---\nstatus: {status}\nassignee: david\n---\n# {title} {i}\n"),
                ));
            }
        }
        let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
        let vault = TempDir::vault(&files);

        let text_system = std::sync::Arc::new(gpui_apple::AppleTextSystem::new());
        let mut cx = TestAppContext::build_with_text_system(gpui::TestDispatcher::new(0), None, text_system);
        cx.executor().allow_parking();
        cx.update(|cx| {
            cx.text_system().add_fonts(crate::assets::FONTS.map(std::borrow::Cow::Borrowed).to_vec()).unwrap()
        });
        let root = vault.0.clone();
        let model = cx.new(|cx| VaultModel::new(root.clone(), Vault::load(&root).unwrap(), cx));
        let (view, cx) = cx.add_window_view(|_, cx| BoardView::new(model.clone(), Some("big".into()), cx));
        cx.simulate_resize(size(gpui::px(1344.), gpui::px(800.)));
        let draw = |cx: &mut VisualTestContext| {
            let start = Instant::now();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            start.elapsed()
        };
        let first = draw(cx);
        let column = bounds(cx, "column-0");
        let mut frames = Vec::new();
        for _ in 0..240 {
            cx.simulate_event(gpui::ScrollEvent {
                position: column.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-40.))),
                ..Default::default()
            });
            frames.push(draw(cx));
        }
        // 240 steps of 40 px: well past the hundredth row, so each frame laid out new rows.
        let top = view.read_with(cx, |view, _| view.lists[0].logical_scroll_top().item_ix);
        assert!(top > 100, "the column scrolled to row {top}");
        frames.sort();
        let (median, p99) = (frames[frames.len() / 2], frames[frames.len() * 99 / 100]);

        // One file edited elsewhere, once the watcher has read it: applied, the columns rebuilt,
        // drawn. The UI thread's whole share of an edit.
        let edited = (0..50).map(|i| {
            let contents = format!("---\nstatus: review\n---\n# Edited {i}\n");
            let change = atelier_core::vault::Change::Written {
                path: format!("boards/big/todo-{i}.md").into(),
                contents,
                modified: Some(std::time::SystemTime::now()),
            };
            let update = crate::vault_model::Update::Files { changes: vec![change], unreadable: Vec::new() };
            let start = Instant::now();
            // As the app does it: the model updated, its event rebuilding the board, then one
            // frame (in tests GPUI draws a changed window as the update's effects settle).
            cx.update(|_, cx| model.update(cx, |model, cx| model.apply(update, cx)));
            start.elapsed()
        });
        let mut edits: Vec<Duration> = edited.collect();
        edits.sort();
        let (edit_median, edit) = (edits[edits.len() / 2], edits[edits.len() * 99 / 100]);
        println!("an edited file, applied and drawn: median {edit_median:?}, p99 {edit:?}");
        println!(
            "1,000 tasks: first frame {first:?}; scrolling to row {top}: median {median:?}, p99 {p99:?} (budget 8 ms)"
        );
        let factor: f64 = std::env::var("ATELIER_BUDGET_FACTOR").ok().and_then(|f| f.parse().ok()).unwrap_or(1.0);
        assert!(p99 < Duration::from_millis(8).mul_f64(factor), "a scrolling frame takes {p99:?}");
        assert!(edit < Duration::from_millis(8).mul_f64(factor), "an edit takes {edit:?} to reach the screen");
    }

    fn status(view: &Entity<BoardView>, cx: &mut VisualTestContext, id: &str) -> Option<String> {
        view.read_with(cx, |view, cx| {
            let vault = view.model.read(cx).vault();
            vault.find(&atelier_core::task::TaskId::parse(id).unwrap()).ok().and_then(|(_, task)| task.status.clone())
        })
    }

    #[gpui::test]
    fn option_arrows_move_the_task_under_the_pointer(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = board(cx, &vault, 1400.);
        cx.update(|window, cx| {
            window.focus(&view.focus_handle(cx), cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        cx.simulate_keystrokes("alt-right");
        assert_eq!(status(&view, cx, "drag-cards").as_deref(), Some("in-progress"), "no row under the pointer");
        let row = bounds(cx, "row-drag-cards");
        cx.simulate_mouse_move(row.center(), None, gpui::Modifiers::default());
        cx.simulate_keystrokes("alt-right");
        assert_eq!(status(&view, cx, "drag-cards").as_deref(), Some("review"));
        cx.simulate_keystrokes("alt-left alt-left");
        assert_eq!(status(&view, cx, "drag-cards").as_deref(), Some("todo"), "the row follows the task");
        cx.simulate_keystrokes("alt-left");
        assert_eq!(status(&view, cx, "drag-cards").as_deref(), Some("todo"), "the first column is the edge");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let other = bounds(cx, "row-pane-layout");
        cx.simulate_mouse_move(other.center(), None, gpui::Modifiers::default());
        cx.simulate_keystrokes("alt-right");
        assert_eq!(status(&view, cx, "pane-layout").as_deref(), Some("done"), "the pointer moved: its row now");
        assert_eq!(status(&view, cx, "drag-cards").as_deref(), Some("todo"));
        until(cx, |_| {
            std::fs::read_to_string(vault.0.join("boards/b/drag-cards.md")).unwrap().contains("status: todo")
        });
    }

    /// Presses on a row, drags it over a column, and lets go there (or not, if `escape` first).
    fn drag(cx: &mut VisualTestContext, row: &'static str, to: &'static str, escape: bool) {
        use gpui::{Modifiers, MouseButton};
        let (from, to) = (bounds(cx, row).center(), bounds(cx, to).center());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for step in 1..=4 {
            let at = from + (to - from) * (step as f32 / 4.);
            cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        if escape {
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[gpui::test]
    fn a_task_dragged_to_another_column_moves_there(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = board(cx, &vault, 1400.);
        drag(cx, "row-drag-cards", "column-2", false);
        assert_eq!(status(&view, cx, "drag-cards").as_deref(), Some("review"));
        assert!(view.read_with(cx, |view, _| view.dragging.is_none()), "the drag is over");
        let file = vault.0.join("boards/b/drag-cards.md");
        assert!(until(cx, |_| std::fs::read_to_string(&file).unwrap().contains("status: review")));
    }

    #[gpui::test]
    fn escape_cancels_a_drag(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton};
        let vault = TempDir::vault(FILES);
        let (view, cx) = board(cx, &vault, 1400.);
        cx.update(|window, cx| window.focus(&view.focus_handle(cx), cx));
        let (from, to) = (bounds(cx, "row-drag-cards").center(), bounds(cx, "column-2").center());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + (to - from) * 0.5, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.update(|_, cx| cx.has_active_drag()), "dragging");
        cx.simulate_keystrokes("escape");
        assert!(!cx.update(|_, cx| cx.has_active_drag()), "Escape let go of it");
        assert!(view.read_with(cx, |view, _| view.dragging.is_none()), "and the row is no longer veiled");
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(status(&view, cx, "drag-cards").as_deref(), Some("in-progress"), "nothing moved");
    }

    #[gpui::test]
    fn the_dragged_row_is_veiled_while_it_is_dragged(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton};
        let vault = TempDir::vault(FILES);
        let (_, cx) = board(cx, &vault, 1400.);
        let (from, to) = (bounds(cx, "row-drag-cards").center(), bounds(cx, "column-2").center());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + (to - from) * 0.5, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("veil-drag-cards").is_some());
        assert!(cx.debug_bounds("veil-export-md").is_none(), "only the dragged row");
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("veil-drag-cards").is_none());
    }

    #[gpui::test]
    fn our_own_write_coming_back_redraws_nothing(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = board(cx, &vault, 1400.);
        std::thread::sleep(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        let id = atelier_core::task::TaskId::parse("drag-cards").unwrap();
        let model = view.read_with(cx, |view, _| view.model.clone());
        model.update(cx, |model, cx| model.move_task(&id, "review", cx));
        let file = vault.0.join("boards/b/drag-cards.md");
        assert!(until(cx, |_| std::fs::read_to_string(&file).unwrap().contains("status: review")));
        cx.run_until_parked();
        let redraws = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = redraws.clone();
        let _watch = cx.update(|_, cx| cx.observe(&view, move |_, _| count.set(count.get() + 1)));
        // The watcher reports the write a few milliseconds later; the board is already as it says.
        std::thread::sleep(std::time::Duration::from_millis(300));
        cx.run_until_parked();
        assert_eq!(redraws.get(), 0, "the board was already as the file says");
    }

    #[gpui::test]
    fn narrow_columns_keep_their_width_and_the_board_scrolls_sideways(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (_, cx) = board(cx, &vault, 600.);
        assert_eq!(bounds(cx, "column-0").size.width, px(layout::COLUMN_MIN_WIDTH));
        assert!(bounds(cx, "column-3").right() > px(600.));
    }
}
