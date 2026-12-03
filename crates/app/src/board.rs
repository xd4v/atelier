//! A board on screen (decisions.md §6 Board, `mockups/atelier-board.html`): its columns side by
//! side, each a list that only lays out the rows in view. The columns come from
//! `atelier_core::board_view`, rebuilt when the board's files change and once a minute for the
//! ages; nothing is read from disk here.

use std::rc::Rc;
use std::time::SystemTime;

use atelier_core::board_view::{self, ColumnView, RowState, RowView, Side};
use atelier_core::task::TaskId;
use atelier_core::windows::{self, Location};
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, ListAlignment,
    ListOffset, ListState, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    WeakEntity, Window, actions, div, list, prelude::FluentBuilder, px, relative,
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
        let columns = self.columns.iter().zip(&self.lists).enumerate().map(|(index, (column, state))| {
            let (rows, this) = (column.clone(), this.clone());
            div()
                .debug_selector(move || format!("column-{index}"))
                .flex_basis(px(0.))
                .flex_grow(1.)
                .flex_shrink_0()
                .min_w(px(layout::COLUMN_MIN_WIDTH))
                .h_full()
                .flex()
                .flex_col()
                .child(header(index, column))
                .child(list(state.clone(), move |ix, _, _| row(&rows.rows[ix], this.clone())).flex_1())
        });
        div()
            .id("board")
            .key_context("Board")
            .track_focus(&self.focus)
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

/// A column's name and count over a hairline.
fn header(index: usize, column: &ColumnView) -> impl IntoElement {
    div()
        .debug_selector(move || format!("column-header-{index}"))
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

/// A task row: its dot, title and assignee, then the meta line, over a hairline.
fn row(row: &RowView, board: WeakEntity<BoardView>) -> AnyElement {
    let task = row.id.clone();
    let id = row.id.to_string();
    let state = match row.state {
        RowState::Idle => DotState::Idle,
        RowState::Waiting => DotState::Waiting,
        RowState::Signed => DotState::Signed,
    };
    let title_colour = if row.state == RowState::Signed { colour::TEXT_SECONDARY } else { colour::TEXT };
    let selector = format!("row-{id}");
    div()
        .id(SharedString::from(format!("row-{id}")))
        .debug_selector(move || selector)
        .on_hover(move |hovered, _, cx| {
            let _ = board.update(cx, |board, _| {
                if *hovered {
                    board.hovered = Some(task.clone());
                } else if board.hovered.as_ref() == Some(&task) {
                    board.hovered = None;
                }
            });
        })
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
        .into_any_element()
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

    #[gpui::test]
    fn narrow_columns_keep_their_width_and_the_board_scrolls_sideways(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (_, cx) = board(cx, &vault, 600.);
        assert_eq!(bounds(cx, "column-0").size.width, px(layout::COLUMN_MIN_WIDTH));
        assert!(bounds(cx, "column-3").right() > px(600.));
    }
}
