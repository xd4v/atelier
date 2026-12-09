//! A board on screen (decisions.md §6 Board, `mockups/atelier-board.html`): its columns side by
//! side, each a list that only lays out the rows in view. The columns come from
//! `atelier_core::board_view`, rebuilt when the board's files change, once a minute for the ages
//! and once a second while a hook runs on a card; nothing is read from disk here.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::SystemTime;

use atelier_core::board_view::{self, ColumnView, RowState, RowView, Side};
use atelier_core::code_state;
use atelier_core::selection::{self, Arrow};
use atelier_core::task::TaskId;
use atelier_core::vault::NO_STATUS;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, ListAlignment, ListOffset, ListState, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Subscription, Task, WeakEntity, Window, actions, canvas, div, list,
    prelude::FluentBuilder, px, relative,
};
use gpui_base::input::{Input, InputEvent, InputState};

use crate::avatars::Avatar;
use crate::dot::{DotState, dot};
use crate::keymap::{self, Command};
use crate::menu;
use crate::theme::{colour, layout, motion, text};
use crate::vault_model::{ChecksChanged, VaultChanged, VaultModel};

actions!(
    board,
    [
        MoveTaskLeft,
        MoveTaskRight,
        SelectUp,
        SelectDown,
        SelectLeft,
        SelectRight,
        SelectTop,
        SelectBottom,
        SelectFirstColumn,
        SelectLastColumn,
        OpenSelected,
        DeleteSelected,
        Deselect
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
    /// The row under the pointer: what ⌥← and ⌥→ move.
    hovered: Option<TaskId>,
    /// The task a key just moved: the keys keep moving it, wherever its row went, until the
    /// pointer moves (else a second ⌥→ would move whatever slid under the pointer).
    held: Option<TaskId>,
    /// The selected task: what the arrows move, ↵ opens, ⌘⌫ deletes (`docs/plans/task-menu.md`).
    selected: Option<TaskId>,
    /// The selected task's menu, open where it was right-clicked.
    menu: Option<TaskMenu>,
    /// The column whose menu is open, by index (`atelier-board-column-menu`).
    column_menu: Option<usize>,
    /// The column menu's layouts shown beside it (Layout for tasks here ▸).
    column_layouts: bool,
    /// The column whose name is a field (Rename…), by index.
    renaming: Option<(usize, Entity<InputState>, Subscription)>,
    /// A rename asked and not yet in the files: its header says the new name meanwhile.
    renamed: Option<(String, String)>,
    /// The last column shown whole (`27 more` clicked), until another board is shown.
    whole_last: bool,
    /// The task last opened from this board, which the first arrow selects.
    last_opened: Option<TaskId>,
    /// Each row's middle, as last drawn: an arrow to the side lands nearest the same height.
    heights: Rc<RefCell<HashMap<TaskId, f32>>>,
    /// Tasks whose pane rang while their space was out of view.
    rang: BTreeSet<TaskId>,
    /// What the board says in its first column while it has no task (`board_view::empty`).
    empty: Option<board_view::Empty>,
    /// The task being dragged, while it is.
    dragging: Option<DraggedTask>,
    /// Each column's place as last painted: a dragged row's copy keeps its width, its menu sits
    /// under its `···`.
    placed: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// Where the pointer was last seen, to tell a real move from a row moving under it.
    pointer: Option<gpui::Point<gpui::Pixels>>,
    _changed: Subscription,
    /// Its tasks' checks changed: its cards say them.
    _checked: Subscription,
    /// The agents' states, which light the rows' dots.
    _agents: Option<Subscription>,
    _code: Option<Subscription>,
    _ages: Task<()>,
    /// A hook runs on one of its cards: drawn again each second, its time said (`push 3s`).
    ticking: bool,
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
        let checked = cx.subscribe(&model, |view: &mut BoardView, _, changed: &ChecksChanged, cx| {
            if changed.0.is_none() || changed.0 == view.board {
                view.refresh(cx);
            }
        });
        let agents = model.read(cx).agents().clone();
        let agents = Some(cx.observe(&agents, |view, _, cx| view.refresh(cx)));
        // A task's code changing (a commit, an edit in its worktree) says itself on its card.
        let code = crate::vaults::code(model.read(cx).root(), cx);
        let code = code.map(|code| cx.observe(&code, |view, _, cx| view.refresh(cx)));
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
            hovered: None,
            held: None,
            selected: None,
            menu: None,
            column_menu: None,
            column_layouts: false,
            renaming: None,
            renamed: None,
            whole_last: false,
            last_opened: None,
            heights: Rc::default(),
            dragging: None,
            rang: BTreeSet::new(),
            empty: None,
            placed: Rc::default(),
            pointer: None,
            _changed: changed,
            _checked: checked,
            _agents: agents,
            _code: code,
            _ages: ages,
            ticking: false,
        };
        view.refresh(cx);
        view
    }

    /// The board shown.
    pub fn board(&self) -> Option<&str> {
        self.board.as_deref()
    }

    /// Marks the tasks whose pane rang while their space was out of view (`bell` on their row).
    pub fn set_rang(&mut self, rang: BTreeSet<TaskId>, cx: &mut Context<Self>) {
        if rang != self.rang {
            self.rang = rang;
            self.refresh(cx);
        }
    }

    /// The columns shown, for tests.
    #[cfg(test)]
    pub fn columns(&self) -> &[Rc<ColumnView>] {
        &self.columns
    }

    /// How many tasks the board shown has.
    pub fn task_count(&self) -> usize {
        self.columns.iter().map(|column| column.rows.len()).sum()
    }

    /// Shows `board`, if the vault has it.
    pub fn open(&mut self, board: &str, cx: &mut Context<Self>) {
        if self.board.as_deref() != Some(board) && self.model.read(cx).vault().board(board).is_some() {
            self.board = Some(board.to_string());
            self.lists.clear();
            self.refresh(cx);
        }
    }

    /// The board's tasks, column by column.
    fn ids(&self) -> Vec<Vec<TaskId>> {
        self.columns.iter().map(|column| column.rows.iter().map(|row| row.id.clone()).collect()).collect()
    }

    /// An arrow: the selection moves that way, one task, or with ⌘ all the way (`all`). With
    /// none, the first arrow selects the task last opened, else the row under the pointer, else
    /// the first; with ⌘, it goes all the way from there. The row is scrolled into view.
    fn select_toward(&mut self, arrow: Arrow, all: bool, cx: &mut Context<Self>) {
        let ids = self.ids();
        let heights = self.heights.borrow();
        let height_of = |task: &TaskId| heights.get(task).copied();
        let next = match (&self.selected, all) {
            (None, false) => selection::first(&ids, self.last_opened.as_ref(), self.hovered.as_ref()),
            (None, true) => selection::first(&ids, self.last_opened.as_ref(), self.hovered.as_ref())
                .map(|start| selection::jump(&ids, &start, arrow, height_of).unwrap_or(start)),
            (Some(from), false) => selection::step(&ids, from, arrow, height_of),
            (Some(from), true) => selection::jump(&ids, from, arrow, height_of),
        };
        drop(heights);
        let Some(next) = next else { return };
        let place =
            ids.iter().enumerate().find_map(|(column, tasks)| Some((column, tasks.iter().position(|t| *t == next)?)));
        if let Some((column, index)) = place
            && let Some(list) = self.lists.get(column)
        {
            list.scroll_to_reveal_item(index);
        }
        self.selected = Some(next);
        cx.notify();
    }

    /// A right-click on a task's row: it is selected, and its menu opens at the pointer.
    fn open_menu(&mut self, task: TaskId, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        self.selected = Some(task.clone());
        self.menu = Some(TaskMenu { task, at, submenu: false });
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// The task menu (`atelier-task-menu`): Open, Move to and its columns (its own one grey, not
    /// to be chosen), a hairline, Delete task. Kept in the window.
    fn menu_element(&self, menu: &TaskMenu, cx: &mut Context<Self>) -> AnyElement {
        let task = menu.task.clone();
        let current = self.columns.iter().find(|column| column.rows.iter().any(|row| row.id == task));
        let current = current.map(|column| column.name.clone()).unwrap_or_default();
        let submenu_shown = |shown: bool| {
            cx.listener(move |view: &mut BoardView, hovered: &bool, _, cx| {
                if let Some(menu) = view.menu.as_mut().filter(|menu| *hovered && menu.submenu != shown) {
                    menu.submenu = shown;
                    cx.notify();
                }
            })
        };
        let (open, delete) = (task.clone(), task.clone());
        let panel = menu::panel(layout::TASK_MENU_WIDTH)
            .debug_selector(|| "task-menu".into())
            .child(
                menu::item("task-menu-Open".into(), "Open", keymap::shown(Command::OpenSelected), true, false)
                    .on_hover(submenu_shown(false))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.close_menu(cx);
                        view.open_task(open.clone(), cx);
                    })),
            )
            .child(
                menu::item("task-menu-Move to".into(), "Move to", "\u{25B8}", true, menu.submenu)
                    .on_hover(submenu_shown(true)),
            )
            .child(menu::rule())
            .child(
                menu::destructive(
                    "task-menu-Delete task".into(),
                    "Delete task",
                    keymap::shown(Command::DeleteSelected),
                    true,
                )
                .on_hover(submenu_shown(false))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.close_menu(cx);
                    cx.emit(DeleteTask(delete.clone()));
                })),
            );
        let columns = self.columns.iter().map(|column| {
            let (name, own) = (column.name.clone(), column.name == current);
            let selector = format!("task-menu-column-{name}");
            let item = menu::item(selector, name.clone(), if own { "current" } else { "" }, !own, false);
            let task = task.clone();
            match own {
                true => item.text_color(colour::TEXT_SECONDARY),
                false => item.on_click(cx.listener(move |view, _, _, cx| {
                    view.close_menu(cx);
                    view.move_to(&task, &name, cx);
                })),
            }
        });
        // Beside the panel, its first item level with Move to, over the panel's border.
        let level = layout::MENU_ITEM_PAD.0 * 2.0 + text::BODY * text::LINE_HEIGHT;
        let submenu = menu.submenu.then(|| {
            menu::panel(layout::TASK_SUBMENU_WIDTH)
                .debug_selector(|| "task-menu-move".into())
                .mt(px(level))
                .ml(px(layout::SUBMENU_GAP - layout::MENU_PAD - layout::HAIRLINE))
                .children(columns)
        });
        let both = div()
            .flex()
            .items_start()
            .on_mouse_down_out(cx.listener(|view, _, _, cx| view.close_menu(cx)))
            .child(panel)
            .children(submenu);
        let corner = gpui::anchored()
            .position_mode(gpui::AnchoredPositionMode::Window)
            .position(menu.at)
            .snap_to_window_with_margin(px(layout::MENU_BELOW));
        gpui::deferred(corner.child(both)).with_priority(2).into_any_element()
    }

    /// A column's menu (`atelier-board-column-menu`) under its `···`, its right edge on the
    /// column's: Rename, Edit board.yml… (where the mockup has When a task lands here, with the
    /// column's hook count), Layout for tasks here ▸ (its layouts beside it, at its left, as the menu
    /// hangs from the column's right edge), and Delete column, which only an empty column can be (a
    /// column with tasks says how many) and the last one, where tasks are done, does not offer.
    fn column_menu_element(&self, index: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let column = self.columns.get(index)?;
        let placed = *self.placed.borrow().get(index)?;
        let name = column.name.clone();
        let last = index + 1 == self.columns.len();
        let count = column.rows.len();
        let tasks = if count == 0 { String::new() } else { atelier_core::words::count(count, "task") };
        let delete = (!last).then(|| {
            let item = menu::destructive("column-menu-Delete column".into(), "Delete column", tasks, count == 0);
            match count {
                0 => item.on_click(cx.listener(move |view, _, _, cx| {
                    view.close_column_menu(cx);
                    cx.emit(DeleteColumn(name.clone()));
                })),
                _ => item.text_color(colour::TEXT_SECONDARY),
            }
        });
        // The layouts beside it while its item is under the pointer, until another item is.
        let layouts_shown = |shown: bool| {
            cx.listener(move |view: &mut BoardView, hovered: &bool, _, cx| {
                if *hovered && view.column_layouts != shown {
                    view.column_layouts = shown;
                    cx.notify();
                }
            })
        };
        let panel = menu::panel(layout::COLUMN_MENU_WIDTH)
            .debug_selector(|| "column-menu".into())
            .child(
                menu::item("column-menu-Rename".into(), "Rename", "", true, false)
                    .on_hover(layouts_shown(false))
                    .on_click(cx.listener(move |view, _, window, cx| view.rename(index, window, cx))),
            )
            // Its hooks are the board's file, edited by hand: Atelier runs them (§11), never lists them.
            .child(menu::rule())
            .child({
                let hooks = self.hooks_of(index, cx);
                let said = if hooks == 0 { String::new() } else { atelier_core::words::count(hooks, "hook") };
                let board = self.board.clone().unwrap_or_default();
                menu::item("column-menu-Edit board.yml".into(), "Edit board.yml\u{2026}", said, true, false)
                    .on_hover(layouts_shown(false))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.close_column_menu(cx);
                        cx.emit(EditBoardFile(board.clone()));
                    }))
            })
            .child({
                let said = format!("{} \u{25B8}", self.layout_words(index, cx));
                let item = "column-menu-Layout for tasks here".into();
                menu::item(item, "Layout for tasks here", said, true, self.column_layouts).on_hover(layouts_shown(true))
            })
            .when_some(delete, |panel, delete| panel.child(menu::rule()).child(delete));
        // Beside it, level with its item: below Rename, a rule and Edit board.yml….
        let row = layout::MENU_ITEM_PAD.0 * 2.0 + text::BODY * text::LINE_HEIGHT;
        let level = row * 2.0 + layout::MENU_RULE_MARGIN * 2.0 + layout::HAIRLINE;
        let current = self.layout_words(index, cx);
        let choices = atelier_core::space::Preset::ALL.into_iter().map(Some).chain([None]).map(|layout| {
            let (title, name) = layout.map_or(("none", "none"), |layout| (layout.title(), layout.name()));
            let column = column.name.clone();
            let right = if title == current { "current" } else { "" };
            menu::item(format!("column-layout-{name}"), title, right, true, false).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.close_column_menu(cx);
                    cx.emit(SetLayout { column: column.clone(), layout });
                },
            ))
        });
        let layouts = self.column_layouts.then(|| {
            menu::panel(layout::TASK_SUBMENU_WIDTH)
                .debug_selector(|| "column-layouts".into())
                .mt(px(level))
                .mr(px(layout::SUBMENU_GAP - layout::MENU_PAD - layout::HAIRLINE))
                .children(choices)
        });
        let both = div()
            .flex()
            .items_start()
            .on_mouse_down_out(cx.listener(|view, _, _, cx| view.close_column_menu(cx)))
            .children(layouts)
            .child(panel);
        let corner = gpui::anchored()
            .anchor(gpui::Anchor::TopRight)
            .position(gpui::point(placed.right(), placed.top() + px(layout::COLUMN_MENU_TOP)))
            .snap_to_window_with_margin(px(layout::MENU_BELOW));
        Some(gpui::deferred(corner.child(both)).with_priority(2).into_any_element())
    }

    /// How the column menu says column `index`'s layout: `review`, `agent + task`, `none`.
    pub fn layout_words(&self, index: usize, cx: &App) -> &'static str {
        let (Some(board), Some(column)) = (self.board.as_deref(), self.columns.get(index)) else { return "none" };
        let vault = self.model.read(cx).vault();
        let layout = vault.board(board).and_then(|board| board.config().layout_of(&column.name));
        layout.map_or("none", |layout| layout.title())
    }

    /// How many hooks `board.yml` runs when a task lands in column `index`.
    fn hooks_of(&self, index: usize, cx: &App) -> usize {
        let (Some(board), Some(column)) = (self.board.as_deref(), self.columns.get(index)) else { return 0 };
        let vault = self.model.read(cx).vault();
        let hooks =
            |board: &atelier_core::vault::Board| atelier_core::hooks::hooks_for(board.config(), None, &column.name);
        vault.board(board).map_or(0, |board| hooks(board).len())
    }

    fn close_column_menu(&mut self, cx: &mut Context<Self>) {
        self.column_layouts = false;
        if self.column_menu.take().is_some() {
            cx.notify();
        }
    }

    /// Rename: the column's name is a field in its header. Return or clicking away keeps it,
    /// Escape leaves it, as for a tab or a vault.
    fn rename(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_column_menu(cx);
        let Some(name) = self.columns.get(index).map(|column| column.name.clone()) else { return };
        let field = cx.new(|cx| {
            let mut input = crate::form::input(InputState::new(window, cx));
            input.set_value(name, window, cx);
            input
        });
        let kept = cx.subscribe_in(&field, window, |view, field, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let name = field.read(cx).value().to_string();
                view.keep_name(name, window, cx);
            }
        });
        window.focus(&field.read(cx).focus_handle(cx), cx);
        self.renaming = Some((index, field, kept));
        cx.notify();
    }

    /// The name typed kept: asked of the workspace, and said in the header at once.
    fn keep_name(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((index, _, _)) = self.renaming.take() else { return };
        let (Some(from), to) = (self.columns.get(index).map(|column| column.name.clone()), name.trim().to_string())
        else {
            return;
        };
        if !to.is_empty() && to != from {
            self.renamed = Some((from.clone(), to.clone()));
            cx.emit(RenameColumn { from, to });
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Escape in the field: the name stays as it was.
    fn leave_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// The rename asked could not be written: the column says its name again.
    pub fn rename_failed(&mut self, cx: &mut Context<Self>) {
        if self.renamed.take().is_some() {
            cx.notify();
        }
    }

    /// Opens a task (a click, or ↵ on the selected one), remembered for the first arrow.
    fn open_task(&mut self, task: TaskId, cx: &mut Context<Self>) {
        self.last_opened = Some(task.clone());
        cx.emit(OpenTask(task));
    }

    /// Moves the selected task, else the one under the pointer, to the column beside it (⌥← /
    /// ⌥→). The selection goes with it.
    fn move_hovered(&mut self, side: Side, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone().or_else(|| self.held.clone()).or_else(|| self.hovered.clone()) else {
            return;
        };
        self.held = Some(id.clone());
        let vault = self.model.read(cx).vault();
        let to = vault.find(&id).ok().and_then(|(board, _)| board_view::beside(board, &id, side)).map(String::from);
        if let Some(to) = to {
            self.move_to(&id, &to, cx);
        }
    }

    /// A task moved on the board (a drag, the menu, ⌥← →): written at once; its column's hooks
    /// run once it is, as for a move made anywhere (the workspace, on `Entered`).
    fn move_to(&mut self, task: &TaskId, to: &str, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| model.move_task(task, to, cx));
    }

    /// A task dropped on column `index`: moved there, unless it came from it.
    fn drop_into(&mut self, index: usize, dragged: &DraggedTask, cx: &mut Context<Self>) {
        let Some(to) = self.columns.get(index).map(|column| column.name.clone()) else { return };
        self.held = None;
        self.move_to(&dragged.id, &to, cx);
    }

    /// Builds the columns again from the vault; the screen changes only if they did. A board that
    /// is gone gives way to the first one.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let vault = self.model.read(cx).vault();
        let shown = self.board.as_deref().and_then(|name| vault.board(name)).or_else(|| vault.boards().next());
        let name = shown.map(|board| board.name().to_string());
        let agents = self.model.read(cx).agents().read(cx).agents();
        let code = crate::vaults::code(self.model.read(cx).root(), cx);
        let code = code.as_ref().map(|code| code.read(cx));
        let code_words = |task: &TaskId| code.and_then(|code| code_state::card_words(code.of(task)));
        let model = self.model.read(cx);
        let check_words = |task: &TaskId, column: &str| model.checks(task).and_then(|checks| checks.card(column));
        self.empty = shown.and_then(|board| board_view::empty(board, vault));
        let columns: Vec<ColumnView> = shown.map_or(Vec::new(), |board| {
            board_view::columns(board, SystemTime::now(), &self.rang, agents, &code_words, &check_words)
        });
        // A hook running says how long it has run (`push 3s`): one tick a second while one does.
        if automating(columns.iter()) && !self.ticking {
            self.ticking = true;
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(motion::RUN_TICK).await;
                    // The last tick lets go once none runs; one starts again with the next.
                    let go_on = this.update(cx, |view, cx| {
                        view.refresh(cx);
                        view.ticking = automating(view.columns.iter().map(|column| column.as_ref()));
                        view.ticking
                    });
                    if !matches!(go_on, Ok(true)) {
                        return;
                    }
                }
            })
            .detach();
        }
        // A rename asked has landed once its old name is gone from the board.
        if self.renamed.as_ref().is_some_and(|(from, _)| !columns.iter().any(|column| column.name == *from)) {
            self.renamed = None;
        }
        if name != self.board {
            self.board = name;
            self.lists.clear();
            self.whole_last = false;
            // Another board: nothing of this one is selected.
            self.selected = None;
            self.heights.borrow_mut().clear();
        }
        // The selection follows its task; gone, it goes to the next in its column.
        if let Some(selected) = &self.selected {
            let now: Vec<Vec<TaskId>> =
                columns.iter().map(|column| column.rows.iter().map(|row| row.id.clone()).collect()).collect();
            self.selected = selection::after_change(&self.ids(), &now, selected);
        }
        let count = columns.len();
        let list_len = |index: usize, column: &ColumnView| self.list_len(index, count, column.rows.len());
        if self.lists.len() != columns.len() {
            self.lists = columns
                .iter()
                .enumerate()
                .map(|(index, c)| ListState::new(list_len(index, c), ListAlignment::Top, px(layout::LIST_OVERDRAW)))
                .collect();
        } else {
            if self.columns.iter().map(|c| c.as_ref()).eq(columns.iter()) {
                return;
            }
            for (index, ((list, old), new)) in self.lists.iter().zip(&self.columns).zip(&columns).enumerate() {
                if old.rows != new.rows {
                    // Laid out again, the scroll kept as near as the rows allow.
                    let top = list.logical_scroll_top();
                    let (before, after) = (list_len(index, old), list_len(index, new));
                    list.splice(0..before, after);
                    let item_ix = top.item_ix.min(after.saturating_sub(1));
                    list.scroll_to(ListOffset { item_ix, ..top });
                }
            }
        }
        self.columns = columns.into_iter().map(Rc::new).collect();
        cx.notify();
    }
}

/// Whether a hook runs on any of these columns' cards.
fn automating<'a>(mut columns: impl Iterator<Item = &'a ColumnView>) -> bool {
    columns.any(|column| column.rows.iter().any(|row| row.state == RowState::Automating))
}

/// What an empty board says under its first column's header (`atelier-empty-first-run`,
/// `atelier-empty-board`): a title, one sentence, and New task: the vault's first board's main
/// action, solid; another's, a link.
fn empty_block(empty: &board_view::Empty) -> gpui::Div {
    let new_task = |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
        window.dispatch_action(Box::new(crate::workspace::NewTask), cx)
    };
    let key = crate::keymap::shown(crate::keymap::Command::NewTask);
    let action = match empty {
        board_view::Empty::Vault => {
            crate::form::solid_button("board-empty-new", "New task", Some(key)).on_click(new_task).into_any_element()
        }
        board_view::Empty::Board(_) => div()
            .id("board-empty-new")
            .debug_selector(|| "board-empty-new".into())
            .cursor_pointer()
            .on_click(new_task)
            .flex()
            .gap(px(layout::EMPTY_KEY_GAP))
            .text_size(px(text::META))
            .text_color(colour::YOU)
            .child("New task")
            .child(div().text_color(colour::TEXT_SECONDARY).child(key))
            .into_any_element(),
    };
    div()
        .debug_selector(|| "board-empty".into())
        .pt(px(layout::EMPTY_PAD_TOP))
        .flex()
        .flex_col()
        .items_start()
        .text_size(px(text::META))
        .child(div().font_weight(text::SEMIBOLD).child(empty.title()))
        .child(
            div()
                .mt(px(layout::EMPTY_TEXT_GAP.0))
                .mb(px(layout::EMPTY_TEXT_GAP.1))
                .max_w(px(layout::EMPTY_MEASURE))
                .text_color(colour::TEXT_SECONDARY)
                .child(empty.text()),
        )
        .child(action)
}

impl BoardView {
    /// What a vault with no board says (`atelier-empty-vault`): its name, and where a board goes.
    pub fn vault_empty_words(&self, cx: &App) -> (String, String) {
        let root = self.model.read(cx).root();
        let name = crate::vaults::display_name(root, cx);
        let home = std::env::home_dir();
        let folder = atelier_core::paths::tilde(&root.join("boards"), home.as_deref());
        let text = format!("{folder}/ is empty. A board is a folder in it; Atelier writes the board.yml for you.");
        (format!("{name} has no boards"), text)
    }

    /// A vault with no board: what it says, and New board, its one action.
    fn vault_empty(&self, cx: &App) -> gpui::Div {
        let (title, text) = self.vault_empty_words(cx);
        let key = crate::keymap::shown(crate::keymap::Command::NewBoard);
        div()
            .debug_selector(|| "vault-empty".into())
            .absolute()
            .top(px(layout::VAULT_EMPTY_TOP))
            .left_0()
            .flex()
            .flex_col()
            .items_start()
            .child(div().text_size(px(text::BODY)).child(title))
            .child(
                div()
                    .mt(px(layout::EMPTY_TEXT_GAP.0))
                    .mb(px(layout::VAULT_EMPTY_BELOW))
                    .max_w(px(layout::VAULT_EMPTY_MEASURE))
                    .text_size(px(text::META))
                    .text_color(colour::TEXT_SECONDARY)
                    .child(text),
            )
            .child(
                crate::form::solid_button("vault-empty-new", "New board", Some(key))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::workspace::NewBoard), cx)),
            )
    }

    /// How many items column `index` of `count` lays out for its `rows`: the last one quiet, its
    /// newest few and a `27 more` row, unless shown whole.
    fn list_len(&self, index: usize, count: usize, rows: usize) -> usize {
        let (shown, more) = quiet_shown(rows, index + 1 == count, self.whole_last);
        shown + usize::from(more.is_some())
    }

    /// `27 more` clicked: the last column whole, until you leave the board.
    fn show_whole_last(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.whole_last, true) {
            return;
        }
        if let (Some(list), Some(column)) = (self.lists.last_mut(), self.columns.last()) {
            *list = ListState::new(column.rows.len(), ListAlignment::Top, px(layout::LIST_OVERDRAW));
        }
        cx.notify();
    }
}

/// How many of a column's `rows` show, and how many more it says there are: the last column
/// (`quiet`) shows its newest `QUIET_COLUMN_SHOWN` (`atelier-board-calm`), unless shown `whole`.
fn quiet_shown(rows: usize, quiet: bool, whole: bool) -> (usize, Option<usize>) {
    match quiet && !whole && rows > layout::QUIET_COLUMN_SHOWN {
        true => (layout::QUIET_COLUMN_SHOWN, Some(rows - layout::QUIET_COLUMN_SHOWN)),
        false => (rows, None),
    }
}

impl Focusable for BoardView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for BoardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self.menu.clone().map(|menu| self.menu_element(&menu, cx));
        let column_menu = self.column_menu.and_then(|index| self.column_menu_element(index, cx));
        let this = cx.entity().downgrade();
        let from = self.dragging.as_ref().map(|dragged| dragged.from);
        let dragged = self.dragging.as_ref().map(|dragged| dragged.id.clone());
        // Each column's place, recorded as it is painted: a dragged row's copy keeps its width.
        self.placed.borrow_mut().resize(self.columns.len(), Bounds::default());
        let (selected, hovered, whole_last, count) =
            (self.selected.clone(), self.hovered.clone(), self.whole_last, self.columns.len());
        let columns = self.columns.iter().zip(&self.lists).enumerate().map(|(index, (column, state))| {
            let (rows, this, dragged, placed) = (column.clone(), this.clone(), dragged.clone(), self.placed.clone());
            let (selected, hovered, heights) = (selected.clone(), hovered.clone(), self.heights.clone());
            let quiet = index + 1 == count;
            let group = SharedString::from(format!("column-group-{index}"));
            let record = self.placed.clone();
            let field = self.renaming.as_ref().filter(|(at, _, _)| *at == index).map(|(_, field, _)| field.clone());
            // A rename on its way to the files is said at once.
            let name = match &self.renamed {
                Some((from, to)) if *from == column.name => to.clone(),
                _ => column.name.clone(),
            };
            let named = Named { name, field };
            // `no status` only lets cards leave: nothing lands in it.
            let lands = column.name != NO_STATUS;
            div()
                .id(("column", index))
                .debug_selector(move || format!("column-{index}"))
                .group(group.clone())
                .relative()
                .when(lands, |column| {
                    column.on_drop(
                        cx.listener(move |view, dragged: &DraggedTask, _, cx| view.drop_into(index, dragged, cx)),
                    )
                })
                .flex_basis(px(0.))
                .flex_grow(1.)
                .flex_shrink_0()
                .min_w(px(layout::COLUMN_MIN_WIDTH))
                .h_full()
                .flex()
                .flex_col()
                .child(header(
                    index,
                    column,
                    named,
                    (lands && from.is_some() && from != Some(index)).then_some(group),
                    this.clone(),
                ))
                .children((index == 0).then(|| self.empty.as_ref().map(empty_block)).flatten())
                .child(
                    list(state.clone(), move |ix, _, cx| {
                        let (shown, more) = quiet_shown(rows.rows.len(), quiet, whole_last);
                        if ix >= shown {
                            return rest(index, more.unwrap_or_default(), this.clone());
                        }
                        let row_view = &rows.rows[ix];
                        let veiled = dragged.as_ref() == Some(&row_view.id);
                        let width = placed
                            .borrow()
                            .get(index)
                            .map(|placed| placed.size.width)
                            .filter(|width| *width > px(0.))
                            .unwrap_or(px(layout::COLUMN_MIN_WIDTH));
                        let is_selected = selected.as_ref() == Some(&row_view.id);
                        let hovered = hovered.as_ref() == Some(&row_view.id);
                        let shown = Shown { veiled, selected: is_selected, hovered, quiet, width };
                        let avatar = crate::avatars::avatar(row_view.assignee.as_deref(), cx);
                        row(row_view, index, shown, avatar, heights.clone(), this.clone(), cx.reduce_motion())
                    })
                    // Wider than its column by the selected row's ring, which a list clips.
                    .mx(px(-(layout::ROW_SELECTED_OUTSET + layout::HAIRLINE)))
                    // Inside what it clips: a first row's ring, whole, a little below the header.
                    .pt(px(layout::COLUMN_LIST_PAD_TOP))
                    .flex_1(),
                )
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if let Some(placed) = record.borrow_mut().get_mut(index) {
                                *placed = bounds;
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
        // What scrolls sideways clips, so it reaches past the columns by as much as a selected
        // row's ring does, and is padded back in: the first and last columns' rings stay whole,
        // and so do a column's icons, whose square hover reaches above its header.
        let outset = px(layout::ROW_SELECTED_OUTSET + layout::HAIRLINE);
        let scroll = div()
            .id("board-scroll")
            .debug_selector(|| "board-scroll".into())
            .flex_1()
            .h_full()
            .m(-outset)
            .overflow_x_scroll()
            .child(div().h_full().min_w_full().p(outset).flex().gap(px(layout::COLUMN_GAP)).children(columns));
        div()
            .id("board")
            .key_context("Board")
            .track_focus(&self.focus)
            // Escape leaves a name as it was, closes a menu, lets go of a drag where it started
            // (nothing moves, nothing is written), else of the selection.
            .on_action(cx.listener(|view, _: &Deselect, window, cx| {
                if view.renaming.is_some() {
                    view.leave_name(window, cx);
                } else if view.menu.is_some() {
                    view.close_menu(cx);
                } else if view.column_menu.is_some() {
                    view.close_column_menu(cx);
                } else if cx.has_active_drag() {
                    cx.stop_active_drag(window);
                } else if view.selected.take().is_some() {
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|view, _: &SelectUp, _, cx| view.select_toward(Arrow::Up, false, cx)))
            .on_action(cx.listener(|view, _: &SelectDown, _, cx| view.select_toward(Arrow::Down, false, cx)))
            .on_action(cx.listener(|view, _: &SelectLeft, _, cx| view.select_toward(Arrow::Left, false, cx)))
            .on_action(cx.listener(|view, _: &SelectRight, _, cx| view.select_toward(Arrow::Right, false, cx)))
            .on_action(cx.listener(|view, _: &SelectTop, _, cx| view.select_toward(Arrow::Up, true, cx)))
            .on_action(cx.listener(|view, _: &SelectBottom, _, cx| view.select_toward(Arrow::Down, true, cx)))
            .on_action(cx.listener(|view, _: &SelectFirstColumn, _, cx| view.select_toward(Arrow::Left, true, cx)))
            .on_action(cx.listener(|view, _: &SelectLastColumn, _, cx| view.select_toward(Arrow::Right, true, cx)))
            .on_action(cx.listener(|view, _: &OpenSelected, _, cx| {
                if let Some(task) = view.selected.clone() {
                    view.open_task(task, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &DeleteSelected, _, cx| {
                if let Some(task) = view.selected.clone() {
                    cx.emit(DeleteTask(task));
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
            .size_full()
            .flex()
            .text_size(px(text::META))
            .line_height(relative(text::LINE_HEIGHT))
            .child(scroll)
            .children(self.board.is_none().then(|| self.vault_empty(cx)))
            .children(menu)
            .children(column_menu)
    }
}

/// A column renamed in its header: the workspace writes it, its tasks with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameColumn {
    pub from: String,
    pub to: String,
}

impl EventEmitter<RenameColumn> for BoardView {}

/// Edit board.yml… chosen in a column's menu: the board's file, opened to edit its hooks by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditBoardFile(pub String);

impl EventEmitter<EditBoardFile> for BoardView {}

/// Layout for tasks here: a column's layout chosen (`None`: none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetLayout {
    pub column: String,
    pub layout: Option<atelier_core::space::Preset>,
}

impl EventEmitter<SetLayout> for BoardView {}

/// An empty column's Delete column chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteColumn(pub String);

impl EventEmitter<DeleteColumn> for BoardView {}

/// A task's row was clicked: open its space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTask(pub TaskId);

impl EventEmitter<OpenTask> for BoardView {}

/// ⌘⌫ on the selected task, or Delete task in its menu: delete it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteTask(pub TaskId);

impl EventEmitter<DeleteTask> for BoardView {}

/// A column's `+` was clicked: a new task in that column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewTaskIn(pub String);

impl EventEmitter<NewTaskIn> for BoardView {}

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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(self.width)
            .bg(colour::GROUND)
            .text_color(colour::TEXT)
            .font_family(text::FAMILY)
            .text_size(px(text::META))
            .line_height(relative(text::LINE_HEIGHT))
            .child(row_body(
                &self.row,
                Face { active: true, quiet: false },
                crate::avatars::avatar(self.row.assignee.as_deref(), cx),
                cx.reduce_motion(),
            ))
    }
}

/// A column's name as its header shows it: a field while it is renamed.
struct Named {
    name: String,
    field: Option<Entity<InputState>>,
}

/// A column's name and count, its `···` and `+`, over a hairline; the hairline turns blue while a
/// task dragged from another column is over this one (`drop_group`), where it can land.
fn header(
    index: usize,
    column: &ColumnView,
    named: Named,
    drop_group: Option<SharedString>,
    board: WeakEntity<BoardView>,
) -> impl IntoElement {
    let name: AnyElement = match named.field {
        // Escape is the board's: it leaves the name as it was.
        Some(field) => {
            div().debug_selector(|| "column-rename-field".into()).flex_1().child(Input::new(&field)).into_any_element()
        }
        None => SharedString::from(named.name).into_any_element(),
    };
    let more = board.clone();
    // `no status` is no column of `board.yml`: nothing to rename, nothing to make in it.
    let open = column.name != NO_STATUS;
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
                .child(name)
                .child(SharedString::from(column.rows.len().to_string())),
        )
        .when(open, |header| {
            let (vertical, right) = layout::COLUMN_MORE_MARGIN;
            header.child(
                crate::chrome::icon_button_sized(
                    ("column-more", index).into(),
                    format!("column-more-{index}"),
                    "icons/more.svg",
                    layout::COLUMN_ICON,
                )
                .ml_auto()
                .my(px(vertical))
                .mr(px(right))
                .on_click(move |_, _, cx| {
                    let _ = more.update(cx, |view, cx| {
                        view.menu = None;
                        view.column_menu = Some(index);
                        cx.notify();
                    });
                }),
            )
        })
        .when(open, |header| {
            let name = column.name.clone();
            let (vertical, right) = layout::COLUMN_PLUS_MARGIN;
            header.child(
                crate::chrome::icon_button_sized(
                    ("column-new-task", index).into(),
                    format!("column-new-task-{index}"),
                    "icons/plus.svg",
                    layout::COLUMN_ICON,
                )
                .my(px(vertical))
                .mr(px(right))
                .on_click(move |_, _, cx| {
                    let _ = board.update(cx, |_, cx| cx.emit(NewTaskIn(name.clone())));
                }),
            )
        })
}

/// A task's menu, open at `at` (in the window), its Move to submenu open or not.
#[derive(Clone, Debug)]
struct TaskMenu {
    task: TaskId,
    at: gpui::Point<Pixels>,
    submenu: bool,
}

/// How a row is drawn: veiled while it is dragged, ringed while it is selected, its copy as wide
/// as its column.
struct Shown {
    veiled: bool,
    selected: bool,
    /// Under the pointer: on the selected ground.
    hovered: bool,
    /// In the last column: its title quiet, no meta line.
    quiet: bool,
    width: Pixels,
}

/// A task row in column `column`: it can be hovered (for ⌥← / ⌥→), selected and dragged. Its
/// middle is recorded as it is drawn, for an arrow to the side.
fn row(
    row: &RowView,
    column: usize,
    shown: Shown,
    avatar: Option<Avatar>,
    heights: Rc<RefCell<HashMap<TaskId, f32>>>,
    board: WeakEntity<BoardView>,
    reduce_motion: bool,
) -> AnyElement {
    let Shown { veiled, selected, hovered, quiet, width } = shown;
    let task = row.id.clone();
    let measured = row.id.clone();
    let id = row.id.to_string();
    let (selector, veil) = (format!("row-{id}"), format!("veil-{id}"));
    let preview = row.clone();
    let dragged = DraggedTask { id: task.clone(), from: column };
    let (on_drag_board, on_click_board) = (board.clone(), board.clone());
    div()
        .id(SharedString::from(format!("row-{id}")))
        .debug_selector(move || selector)
        .relative()
        .on_hover(move |hovered, _, cx| {
            let _ = board.update(cx, |board, cx| {
                let before = board.hovered.clone();
                if *hovered {
                    board.hovered = Some(task.clone());
                } else if board.hovered.as_ref() == Some(&task) {
                    board.hovered = None;
                }
                // Its ground and its link follow the pointer.
                if board.hovered != before {
                    cx.notify();
                }
            });
        })
        .on_click({
            let (board, task) = (on_click_board.clone(), row.id.clone());
            move |_, _, cx| {
                let _ = board.update(cx, |board, cx| board.open_task(task.clone(), cx));
            }
        })
        .on_mouse_down(gpui::MouseButton::Right, {
            let (board, task) = (on_click_board, row.id.clone());
            move |event, _, cx| {
                let _ = board.update(cx, |board, cx| board.open_menu(task.clone(), event.position, cx));
                cx.stop_propagation();
            }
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
        .when(selected, |row| {
            // Behind the row (`atelier-task-menu`): the sheet's grey, ringed outside it, reaching
            // past the column so the text does not move.
            let inset = px(layout::HAIRLINE);
            row.child(
                div()
                    .debug_selector(|| "selected-ring".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(inset)
                    .right(inset)
                    .bg(colour::SHEET)
                    .rounded(px(layout::RADIUS))
                    .child(
                        div()
                            .absolute()
                            .top(-inset)
                            .bottom(-inset)
                            .left(-inset)
                            .right(-inset)
                            .border(inset)
                            .border_color(colour::BORDER)
                            .rounded(px(layout::RADIUS + layout::HAIRLINE)),
                    ),
            )
        })
        .when(hovered && !selected, |row| {
            // The selected grey under the pointer (`atelier-board-calm`), the selection ring's shape.
            let inset = px(layout::HAIRLINE);
            row.child(
                div()
                    .debug_selector(|| "hover-ground".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(inset)
                    .right(inset)
                    .bg(colour::SELECTED)
                    .rounded(px(layout::RADIUS)),
            )
        })
        .child(div().mx(px(layout::ROW_SELECTED_OUTSET + layout::HAIRLINE)).child(row_body(
            row,
            Face { active: hovered || selected, quiet },
            avatar,
            reduce_motion,
        )))
        .child(
            canvas(
                move |bounds, _, _| {
                    heights.borrow_mut().insert(measured.clone(), f32::from(bounds.center().y));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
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
/// With `reduce_motion` (macOS's setting), a working task's dot holds still.
/// An assignee's circle at a card's top right: their picture, or their initial in the quiet tone.
pub(crate) fn avatar_circle(avatar: Avatar, id: &str) -> AnyElement {
    let circle = div().flex_none().self_start().size(px(layout::AVATAR)).rounded_full().bg(colour::HAIRLINE);
    match avatar {
        Avatar::Picture(image) => {
            let selector = format!("row-avatar-picture-{id}");
            circle
                .debug_selector(move || selector)
                .child(gpui::img(image).size_full().rounded_full())
                .into_any_element()
        }
        Avatar::Initial(initial) => {
            let selector = format!("row-avatar-initial-{id}");
            circle
                .debug_selector(move || selector)
                .flex()
                .items_center()
                .justify_center()
                .text_color(colour::TEXT_SECONDARY)
                .child(SharedString::from(initial.to_string()))
                .into_any_element()
        }
    }
}

fn row_body(row: &RowView, face: Face, avatar: Option<Avatar>, reduce_motion: bool) -> impl IntoElement {
    let id = row.id.to_string();
    let state = DotState::from(row.state);
    let quiet = face.quiet || row.state == RowState::Done;
    let title_colour = if quiet { colour::TEXT_SECONDARY } else { colour::TEXT };
    let (title_selector, meta_selector, doing_selector) =
        (format!("row-title-{id}"), format!("row-meta-{id}"), format!("row-doing-{id}"));
    // One line, never wrapped: the quiet part cut with `…` first, what is doing kept whole.
    let meta = (!face.quiet).then(|| {
        div()
            .debug_selector(move || meta_selector)
            .pl(px(layout::DOT + layout::ROW_COLUMN_GAP))
            .flex()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_color(colour::TEXT_SECONDARY)
            .child(div().min_w_0().truncate().child(SharedString::from(row.meta.clone())))
            .children(row.doing.as_ref().map(|doing| {
                div()
                    .flex_none()
                    .flex()
                    .child(SharedString::from(" \u{b7} "))
                    .child(
                        div()
                            .debug_selector(move || doing_selector)
                            .text_color(colour::TEXT)
                            .child(SharedString::from(doing.word.clone())),
                    )
                    .child(SharedString::from(format!(" {}", doing.time)))
            }))
            // A check that failed in its column, after it, in coral (§16: failure).
            .children(row.failed_check.as_ref().map(|failed| {
                let selector = format!("row-failed-{}", row.id);
                div().flex_none().flex().child(SharedString::from(" \u{b7} ")).child(
                    div()
                        .debug_selector(move || selector)
                        .text_color(colour::FAILED)
                        .child(SharedString::from(failed.clone())),
                )
            }))
    });
    // In review: what its agent did, its first sentence, at most two lines (`atelier-board`).
    div()
        .py(px(layout::ROW_PAD))
        .border_b(px(layout::HAIRLINE))
        // On a ground, its hairline gives way.
        .border_color(if face.active { gpui::transparent_black().into() } else { colour::HAIRLINE })
        .flex()
        .flex_col()
        .gap(px(layout::ROW_GAP))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(layout::ROW_COLUMN_GAP))
                .child({
                    let selector = format!("row-dot-{id}-{}", format!("{:?}", row.state).to_lowercase());
                    div().debug_selector(move || selector).child(dot(
                        state,
                        SharedString::from(format!("dot-{id}")),
                        reduce_motion,
                    ))
                })
                .child(
                    row_title(StyledText::new(SharedString::from(row.title.clone())))
                        .debug_selector(move || title_selector)
                        .font_weight(if face.quiet { text::REGULAR } else { text::SEMIBOLD })
                        .text_color(title_colour),
                )
                .children(avatar.map(|avatar| avatar_circle(avatar, &id))),
        )
        .children(meta)
}

/// A task's title on its row: two lines at most, the second cut with `…`. GPUI's clamp alone
/// keeps two lines and lets the second run on, clipped mid-letter at the row's edge.
fn row_title(title: StyledText) -> gpui::Div {
    div().flex_1().min_w_0().line_clamp(2).text_ellipsis().child(title)
}

/// How a card is drawn beyond its task: on a ground (under the pointer, or selected), and in the
/// quiet last column.
#[derive(Clone, Copy)]
struct Face {
    active: bool,
    quiet: bool,
}

/// The last column's `27 more`, under its newest cards: a click shows them all.
fn rest(index: usize, more: usize, board: WeakEntity<BoardView>) -> AnyElement {
    div()
        .id(("column-rest", index))
        .debug_selector(move || format!("column-rest-{index}"))
        .pt(px(layout::ROW_PAD))
        .pl(px(layout::ROW_SELECTED_OUTSET + layout::HAIRLINE + layout::DOT + layout::ROW_COLUMN_GAP))
        .text_color(colour::TEXT_SECONDARY)
        .cursor_pointer()
        .hover(|style| style.text_color(colour::TEXT))
        .on_click(move |_, _, cx| {
            let _ = board.update(cx, |board, cx| board.show_whole_last(cx));
        })
        .child(format!("{more} more"))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long title, drawn 240 px wide.
    struct LongTitle(StyledText);

    impl Render for LongTitle {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let title = std::mem::replace(&mut self.0, StyledText::new(""));
            div().w(px(240.)).flex().child(row_title(title))
        }
    }

    #[gpui::test]
    fn a_long_title_is_two_lines_its_second_cut_with_an_ellipsis(cx: &mut TestAppContext) {
        let long = "M5.7 Board settings, new board, empty states, full log, diff, General, light theme";
        let text = StyledText::new(long);
        let layout = text.layout().clone();
        let (_, cx) = cx.add_window_view(|_, _| LongTitle(text));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let drawn = layout.text();
        assert!(drawn.ends_with('\u{2026}') && drawn.len() < long.len(), "cut with an ellipsis: {drawn:?}");
        let lines = layout.line_layouts().iter().map(|line| line.wrap_boundaries.len() + 1).sum::<usize>();
        assert!(lines <= 2, "two lines at most: {lines}");
    }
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
    fn a_column_s_icons_hover_as_squares_their_icon_in_the_middle(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (_, cx) = board(cx, &vault, 1400.);
        for button in ["column-more-1", "column-new-task-1"] {
            let drawn = bounds(cx, button);
            assert_eq!(drawn.size.width, drawn.size.height, "{button}: a square, {drawn:?}");
            // What scrolls sideways clips: the square drawn whole inside it.
            let shown = bounds(cx, "board-scroll");
            let inside = drawn.origin.y >= shown.origin.y && drawn.bottom() <= shown.bottom();
            assert!(inside, "{button}: its hover whole, {drawn:?} in {shown:?}");
        }
    }

    #[gpui::test]
    fn a_card_shows_its_assignee_s_picture_at_its_top_right_and_an_initial_without_one(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            ("boards/b/mine.md", "---\nstatus: todo\nassignee: xd4v\n---\n# Mine\n"),
            ("boards/b/hers.md", "---\nstatus: todo\nassignee: Marie Curie\n---\n# Hers\n"),
            ("boards/b/nobody.md", "---\nstatus: todo\n---\n# Nobody\n"),
        ]);
        let support = TempDir::new();
        // A 40 x 20 PNG, as GitHub would send one; no network in a test.
        let png = atelier_terminal::graphics::base64(
            b"iVBORw0KGgoAAAANSUhEUgAAACgAAAAUCAYAAAD/Rn+7AAAAM0lEQVR4nO3OMQ0AAAjAMOQgEYm4AhVkHDv6N7pyPgs6YNAgHTBokA4YNEgHDBqkAwavLRbbgkpofaoYAAAAAElFTkSuQmCC",
        )
        .unwrap();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let heard = asked.clone();
        let fetch: crate::avatars::Fetch = std::sync::Arc::new(move |url: &str, to: &std::path::Path| {
            heard.lock().unwrap().push(url.to_string());
            std::fs::write(to, &png).map_err(|e| e.to_string())
        });
        cx.update(|cx| crate::avatars::set_source(crate::avatars::Source { support: support.0.clone(), fetch }, cx));
        let (_view, cx) = board(cx, &vault, 1000.);
        assert!(cx.debug_bounds("row-avatar-initial-hers").is_some(), "not a username: her initial");
        assert!(
            cx.debug_bounds("row-avatar-initial-nobody").is_none()
                && cx.debug_bounds("row-avatar-picture-nobody").is_none()
        );
        let shown = (0..300).any(|_| {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            std::thread::sleep(std::time::Duration::from_millis(5));
            cx.debug_bounds("row-avatar-picture-mine").is_some()
        });
        assert!(shown, "xd4v's picture, once loaded");
        let (avatar, title) = (bounds(cx, "row-avatar-picture-mine"), bounds(cx, "row-title-mine"));
        assert!(avatar.left() >= title.right(), "at the right of its title: {avatar:?} {title:?}");
        assert!(avatar.top() <= title.top() + gpui::px(2.), "at its top: {avatar:?} {title:?}");
        assert_eq!(avatar.size.width, gpui::px(layout::AVATAR));
        assert_eq!(*asked.lock().unwrap(), ["https://github.com/xd4v.png?size=64"], "fetched once");
    }

    #[gpui::test]
    fn a_hook_running_says_its_seconds_as_they_go_and_the_board_rests_once_it_ends(cx: &mut TestAppContext) {
        use atelier_core::checks::Checks;
        let vault = TempDir::vault(FILES);
        let (view, cx) = board(cx, &vault, 1000.);
        let model = view.read_with(cx, |view, _| view.model.clone());
        let task = TaskId::parse("pane-layout").unwrap();
        let mut checks = Checks::started("review", SystemTime::now(), &["push".to_string()]);
        checks.running(0, SystemTime::now() - std::time::Duration::from_secs(3));
        model.update(cx, |model, cx| model.set_checks(&task, checks.clone(), cx));
        cx.run_until_parked();
        let doing = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| {
                let row = view.columns.iter().flat_map(|c| c.rows.iter()).find(|r| r.id == task).unwrap();
                row.doing.as_ref().map(|doing| format!("{} {}", doing.word, doing.time))
            })
        };
        assert_eq!(doing(cx).as_deref(), Some("push 3s"));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        cx.executor().advance_clock(motion::RUN_TICK);
        cx.run_until_parked();
        assert_eq!(doing(cx).as_deref(), Some("push 4s"), "drawn again a second on");
        assert!(view.read_with(cx, |view, _| view.ticking), "ticking while it runs");
        checks.ran(0, &[]);
        model.update(cx, |model, cx| model.set_checks(&task, checks, cx));
        cx.executor().advance_clock(motion::RUN_TICK);
        cx.run_until_parked();
        assert_eq!(doing(cx), None);
        assert!(!view.read_with(cx, |view, _| view.ticking), "nothing runs: no tick");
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
        assert_eq!(row.origin.y, header.bottom() + px(layout::COLUMN_LIST_PAD_TOP), "a little air for a ring");
        // Padding, an 18 px title line, the gap, an 18 px meta line, padding, a hairline.
        assert_eq!(row.size.height, px(2. * layout::ROW_PAD + 18. + layout::ROW_GAP + 18. + layout::HAIRLINE));
        assert!(cx.debug_bounds("avatar-drag-cards").is_none(), "calm: no avatars");
    }

    #[gpui::test]
    fn a_card_is_calm_two_lines_of_title_one_of_meta_and_the_last_column_quiet(cx: &mut TestAppContext) {
        let long = "A title long enough to need more than two lines in a narrow column, and then some more words";
        let mut files: Vec<(String, String)> = vec![
            ("boards/b/board.yml".into(), "columns: [todo, in-progress, review, done]\n".into()),
            ("boards/b/long.md".into(), format!("---\nstatus: todo\n---\n# {long}\n")),
            ("boards/b/busy.md".into(), "---\nstatus: in-progress\n---\n# Busy\n".into()),
        ];
        for n in 0..10 {
            files.push((format!("boards/b/shipped-{n}.md"), format!("---\nstatus: done\n---\n# Shipped {n}\n")));
        }
        let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let vault = TempDir::vault(&files);
        let (view, cx) = board(cx, &vault, 900.);
        let title = bounds(cx, "row-title-long");
        assert_eq!(title.size.height, px(2. * 18.), "two lines, then cut");
        let meta = bounds(cx, "row-meta-long");
        assert_eq!(meta.size.height, px(18.), "one line, never wrapped");
        // An agent at work: its word after the quiet meta.
        let model = view.read_with(cx, |view, _| view.model.clone());
        let agents = cx.update(|_, cx| model.read(cx).agents().clone());
        let busy = TaskId::parse("busy").unwrap();
        agents.update(cx, |agents, cx| {
            agents.opened(&busy, atelier_core::space::PaneId(0));
            let working = atelier_core::agents::Report::Working;
            agents.report(&busy, atelier_core::space::PaneId(0), working, SystemTime::now(), cx).unwrap();
        });
        drawn(cx);
        assert!(cx.debug_bounds("row-doing-busy").is_some(), "thinking, in the primary tone");
        // The last column: its 8 newest, quiet (no meta line), then how many more; a click shows all.
        assert_eq!(ids(&view, cx, 3).len(), 10);
        let shown = (0..10)
            .filter(|n| cx.debug_bounds(Box::leak(format!("row-shipped-{n}").into_boxed_str())).is_some())
            .count();
        assert_eq!(shown, 8);
        assert!(cx.debug_bounds("row-meta-shipped-0").is_none(), "quiet: no meta line");
        click(cx, "column-rest-3");
        let shown = (0..10)
            .filter(|n| cx.debug_bounds(Box::leak(format!("row-shipped-{n}").into_boxed_str())).is_some())
            .count();
        assert_eq!(shown, 10, "all of it, until you leave the board");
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

        let mut cx = crate::test_support::real_text();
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
        // Every todo task once: 400 samples, so the p99 is a percentile and not one unlucky edit.
        let edited = (0..400).map(|i| {
            let contents = format!("---\nstatus: review\n---\n# Edited {i}\n");
            let change = atelier_core::vault::Change::Written {
                path: format!("boards/big/todo-{i}.md").into(),
                contents,
                modified: Some(std::time::SystemTime::now()),
            };
            let update = crate::vault_model::Update::Files {
                changes: vec![crate::vault_model::Read::now(change)],
                unreadable: Vec::new(),
            };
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

    /// A board with the keyboard, and the app's keys bound.
    fn keyed<'a>(cx: &'a mut TestAppContext, vault: &TempDir) -> (Entity<BoardView>, &'a mut VisualTestContext) {
        let (view, cx) = board(cx, vault, 1400.);
        cx.update(|window, cx| {
            window.focus(&view.focus_handle(cx), cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        (view, cx)
    }

    fn selected(view: &Entity<BoardView>, cx: &mut VisualTestContext) -> Option<String> {
        view.read_with(cx, |view, _| view.selected.as_ref().map(|task| task.to_string()))
    }

    fn drawn(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[gpui::test]
    fn arrows_select_a_task_drawn_ringed_and_escape_lets_go(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = keyed(cx, &vault);
        let first = view.read_with(cx, |view, _| view.columns[0].rows[0].id.to_string());
        let second = view.read_with(cx, |view, _| view.columns[0].rows[1].id.to_string());
        assert_eq!(selected(&view, cx), None);
        cx.simulate_keystrokes("down");
        drawn(cx);
        assert_eq!(selected(&view, cx).as_deref(), Some(first.as_str()), "the first arrow: the first task");
        // The first row's ring is whole, and clear of its column's hairline above it.
        let (ring, header) = (bounds(cx, "selected-ring"), bounds(cx, "column-header-0"));
        assert!(ring.top() - px(layout::HAIRLINE) > header.bottom(), "{ring:?} under {header:?}");
        // The first column's ring and the last's are whole: what scrolls sideways (and clips)
        // reaches past the columns by as much as a ring does.
        let scroll = bounds(cx, "board-scroll");
        let outset = px(layout::ROW_SELECTED_OUTSET + layout::HAIRLINE);
        assert!(scroll.left() <= bounds(cx, "column-0").left() - outset, "{scroll:?}");
        let last = view.read_with(cx, |view, _| view.columns.len() - 1);
        let last = bounds(cx, Box::leak(format!("column-{last}").into_boxed_str()));
        assert!(scroll.right() >= last.right() + outset, "{scroll:?} {last:?}");
        // As the menu's ringed row: 8 px past the column on each side, the text where it was.
        let ring = cx.debug_bounds("selected-ring").expect("drawn");
        let column = bounds(cx, "column-0");
        assert_eq!((ring.left(), ring.right()), (column.left() - px(8.), column.right() + px(8.)));
        cx.simulate_keystrokes("down");
        assert_eq!(selected(&view, cx).as_deref(), Some(second.as_str()));
        cx.simulate_keystrokes("right");
        assert_eq!(selected(&view, cx).as_deref(), Some("drag-cards"), "the column beside");
        cx.simulate_keystrokes("right right right");
        assert_eq!(selected(&view, cx).as_deref(), Some("pty-resize"), "to the last column, and no further");
        cx.simulate_keystrokes("escape");
        drawn(cx);
        assert_eq!(selected(&view, cx), None);
        assert!(cx.debug_bounds("selected-ring").is_none());
    }

    #[gpui::test]
    fn a_card_draws_a_failed_check_in_coral_never_what_its_agent_wrote(cx: &mut TestAppContext) {
        use atelier_core::checks::Checks;
        let vault = TempDir::vault(FILES);
        std::fs::write(
            vault.0.join("boards/b/pane-layout.md"),
            "---\nstatus: review\n---\n# Persist pane layout per task\n\n## Implementation\nLayout saves on every change.\n",
        )
        .unwrap();
        let (view, cx) = keyed(cx, &vault);
        let model = view.read_with(cx, |view, _| view.model.clone());
        let mut checks = Checks::started("review", std::time::SystemTime::now(), &["cargo test".into()]);
        checks.stopped();
        let failing = |checks: &mut Checks| {
            checks.checks[0].state = atelier_core::checks::State::Failed;
        };
        failing(&mut checks);
        model.update(cx, |model, cx| model.set_checks(&TaskId::parse("pane-layout").unwrap(), checks, cx));
        drawn(cx);
        assert!(cx.debug_bounds("row-failed-pane-layout").is_some(), "\u{d7} cargo test failed");
        assert!(cx.debug_bounds("row-dot-pane-layout-failed").is_some(), "check failed: a coral dot");
        assert!(cx.debug_bounds("row-summary-pane-layout").is_none(), "what the agent wrote is the task file's");
    }

    #[gpui::test]
    fn a_task_in_review_opens_like_any_other(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = keyed(cx, &vault);
        let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let opening = said.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, open: &OpenTask, _| opening.borrow_mut().push(open.0.to_string())).detach();
        });
        // On the selected ground under the pointer (`atelier-board-calm`), with no link of its own.
        let card = bounds(cx, "row-pane-layout").center();
        cx.simulate_mouse_move(card, None, gpui::Modifiers::default());
        drawn(cx);
        assert!(cx.debug_bounds("hover-ground").is_some());
        assert!(cx.debug_bounds("sign-off-link-pane-layout").is_none(), "no sign-off any more");
        // ↵ on it: its space, as for any task. (The pointer is on its row: the first arrow selects it.)
        cx.simulate_keystrokes("down enter");
        assert_eq!(selected(&view, cx).as_deref(), Some("pane-layout"));
        assert_eq!(*said.borrow(), ["pane-layout"]);
    }

    #[gpui::test]
    fn command_arrows_go_all_the_way(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = keyed(cx, &vault);
        let column = |view: &Entity<BoardView>, cx: &mut VisualTestContext, index: usize| {
            view.read_with(cx, |view, _| {
                view.columns[index].rows.iter().map(|row| row.id.to_string()).collect::<Vec<_>>()
            })
        };
        let todo = column(&view, cx, 0);
        cx.simulate_keystrokes("cmd-down");
        drawn(cx);
        assert_eq!(selected(&view, cx).as_ref(), todo.last(), "with none selected: from the first, to the bottom");
        cx.simulate_keystrokes("cmd-up");
        assert_eq!(selected(&view, cx).as_ref(), todo.first(), "the top");
        cx.simulate_keystrokes("cmd-right");
        drawn(cx);
        assert_eq!(selected(&view, cx).as_deref(), Some("pty-resize"), "the last column with tasks");
        cx.simulate_keystrokes("cmd-left");
        assert_eq!(selected(&view, cx).as_ref(), todo.first(), "the first, nearest the same height");
    }

    #[gpui::test]
    fn return_opens_command_delete_deletes_and_the_first_arrow_goes_to_what_you_opened(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = keyed(cx, &vault);
        let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (opened, deleted) = (said.clone(), said.clone());
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, open: &OpenTask, _| opened.borrow_mut().push(format!("open {}", open.0)))
                .detach();
            cx.subscribe(&view, move |_, delete: &DeleteTask, _| {
                deleted.borrow_mut().push(format!("delete {}", delete.0))
            })
            .detach();
        });
        cx.simulate_keystrokes("enter cmd-backspace");
        assert!(said.borrow().is_empty(), "nothing selected, nothing done");
        let row = bounds(cx, "row-export-md").center();
        cx.simulate_click(row, gpui::Modifiers::default());
        cx.simulate_keystrokes("down");
        assert_eq!(selected(&view, cx).as_deref(), Some("export-md"), "where you were");
        cx.simulate_keystrokes("enter cmd-backspace");
        assert_eq!(*said.borrow(), ["open export-md", "open export-md", "delete export-md"]);
    }

    /// A board with an empty column (`qa`), its keys bound and text fields working, and what it
    /// asks of the workspace, said.
    fn with_qa<'a>(
        cx: &'a mut TestAppContext,
        vault: &TempDir,
    ) -> (Entity<BoardView>, Rc<RefCell<Vec<String>>>, &'a mut VisualTestContext) {
        cx.update(gpui_base::init);
        let config = "columns: [todo, in-progress, review, qa, done]\nhooks:\n  on_status:\n    in-progress: [a, b]\n";
        std::fs::write(vault.0.join("boards/b/board.yml"), config).unwrap();
        let (view, cx) = keyed(cx, vault);
        let said = Rc::new(RefCell::new(Vec::new()));
        let (renamed, deleted, edited) = (said.clone(), said.clone(), said.clone());
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &RenameColumn, _| {
                renamed.borrow_mut().push(format!("rename {} to {}", event.from, event.to))
            })
            .detach();
            cx.subscribe(&view, move |_, event: &DeleteColumn, _| {
                deleted.borrow_mut().push(format!("delete {}", event.0))
            })
            .detach();
            cx.subscribe(&view, move |_, event: &EditBoardFile, _| {
                edited.borrow_mut().push(format!("edit {}", event.0))
            })
            .detach();
        });
        let laid = said.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &SetLayout, _| {
                let layout = event.layout.map_or("none", |layout| layout.name());
                laid.borrow_mut().push(format!("lay out {} as {layout}", event.column))
            })
            .detach();
        });
        (view, said, cx)
    }

    #[gpui::test]
    fn a_column_s_menu_says_and_sets_the_layout_tasks_land_in(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, said, cx) = with_qa(cx, &vault);
        click(cx, "column-more-2");
        assert!(cx.debug_bounds("column-menu-Layout for tasks here").is_some());
        let said_of = |cx: &mut VisualTestContext, at| view.read_with(cx, |view, cx| view.layout_words(at, cx));
        assert_eq!(said_of(cx, 2), "none", "none until board.yml says, whatever the column's name");
        let item = bounds(cx, "column-menu-Layout for tasks here").center();
        cx.simulate_mouse_move(item, None, gpui::Modifiers::default());
        drawn(cx);
        assert!(cx.debug_bounds("column-layouts").is_some(), "its choices beside");
        click(cx, "column-layout-agent-task");
        assert_eq!(*said.borrow(), ["lay out review as agent-task"]);
        assert!(cx.debug_bounds("column-menu").is_none(), "a choice closes it");
        click(cx, "column-more-0");
        assert_eq!(said_of(cx, 0), "none");
        let item = bounds(cx, "column-menu-Layout for tasks here").center();
        cx.simulate_mouse_move(item, None, gpui::Modifiers::default());
        drawn(cx);
        click(cx, "column-layout-none");
        assert_eq!(*said.borrow(), ["lay out review as agent-task", "lay out todo as none"]);
    }

    #[gpui::test]
    fn a_column_s_menu_opens_under_its_dots_as_drawn(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, said, cx) = with_qa(cx, &vault);
        click(cx, "column-more-1");
        let (menu, column) = (bounds(cx, "column-menu"), bounds(cx, "column-1"));
        assert_eq!(menu.size.width, px(layout::COLUMN_MENU_WIDTH));
        assert_eq!((menu.right(), menu.top()), (column.right(), column.top() + px(layout::COLUMN_MENU_TOP)));
        assert!(cx.debug_bounds("column-menu-Rename").is_some());
        assert_eq!(view.read_with(cx, |view, cx| view.hooks_of(1, cx)), 2, "said at its right: 2 hooks");
        click(cx, "column-menu-Edit board.yml");
        assert_eq!(said.borrow_mut().drain(..).collect::<Vec<_>>(), ["edit b"], "its board's file, to edit");
        click(cx, "column-more-1");
        // A column with a task: deleted once it is moved, not before.
        click(cx, "column-menu-Delete column");
        assert!(said.borrow().is_empty(), "dimmed: nothing asked");
        cx.simulate_keystrokes("escape");
        drawn(cx);
        assert!(cx.debug_bounds("column-menu").is_none(), "escape closes it");
        click(cx, "column-more-4");
        assert!(cx.debug_bounds("column-menu-Delete column").is_none(), "the last column, where tasks are done, stays");
        let elsewhere = bounds(cx, "column-header-0").center();
        cx.simulate_click(elsewhere, gpui::Modifiers::default());
        drawn(cx);
        assert!(cx.debug_bounds("column-menu").is_none(), "a click elsewhere closes it");
        click(cx, "column-more-3");
        click(cx, "column-menu-Delete column");
        assert_eq!(*said.borrow(), ["delete qa"]);
        assert!(cx.debug_bounds("column-menu").is_none(), "a choice closes it");
    }

    #[gpui::test]
    fn a_column_is_renamed_in_its_header(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (_view, said, cx) = with_qa(cx, &vault);
        click(cx, "column-more-1");
        click(cx, "column-menu-Rename");
        assert!(cx.debug_bounds("column-rename-field").is_some(), "its name a field, in place");
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("doing");
        cx.simulate_keystrokes("escape");
        drawn(cx);
        assert!(cx.debug_bounds("column-rename-field").is_none() && said.borrow().is_empty(), "escape leaves it");
        click(cx, "column-more-1");
        click(cx, "column-menu-Rename");
        cx.simulate_keystrokes("enter");
        drawn(cx);
        assert!(said.borrow().is_empty(), "its own name kept: nothing to do");
        click(cx, "column-more-1");
        click(cx, "column-menu-Rename");
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("doing");
        cx.simulate_keystrokes("enter");
        drawn(cx);
        assert_eq!(*said.borrow(), ["rename in-progress to doing"]);
        assert!(cx.debug_bounds("column-rename-field").is_none());
    }

    /// A right-click at `at`.
    fn right_click(cx: &mut VisualTestContext, at: gpui::Point<Pixels>) {
        cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::default());
        cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::default());
        drawn(cx);
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = bounds(cx, selector).center();
        cx.simulate_click(at, gpui::Modifiers::default());
        drawn(cx);
    }

    #[gpui::test]
    fn a_right_click_selects_the_row_and_opens_its_menu_at_the_pointer(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = keyed(cx, &vault);
        let at = bounds(cx, "row-export-md").center();
        right_click(cx, at);
        assert_eq!(selected(&view, cx).as_deref(), Some("export-md"), "the menu's task, ringed");
        let menu = bounds(cx, "task-menu");
        // At the pointer, to the pixel (it is placed on whole pixels).
        let off = (menu.origin.x - at.x).abs().max((menu.origin.y - at.y).abs());
        assert!(off <= px(1.), "{:?} for a click at {at:?}", menu.origin);
        assert_eq!(menu.size.width, px(layout::TASK_MENU_WIDTH));
        assert!(cx.debug_bounds("task-menu-move").is_none(), "Move to opens when the pointer is on it");
        cx.simulate_keystrokes("escape");
        drawn(cx);
        assert!(cx.debug_bounds("task-menu").is_none(), "escape closes it");
        assert_eq!(selected(&view, cx).as_deref(), Some("export-md"), "and keeps the selection");
        cx.simulate_keystrokes("escape");
        assert_eq!(selected(&view, cx), None, "the next one lets go of it");
        // A click elsewhere closes it too.
        right_click(cx, at);
        let elsewhere = bounds(cx, "column-header-3").center();
        cx.simulate_click(elsewhere, gpui::Modifiers::default());
        drawn(cx);
        assert!(cx.debug_bounds("task-menu").is_none());
    }

    #[gpui::test]
    fn the_menu_opens_moves_and_deletes_its_task(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = keyed(cx, &vault);
        let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (opened, deleted) = (said.clone(), said.clone());
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, open: &OpenTask, _| opened.borrow_mut().push(format!("open {}", open.0)))
                .detach();
            cx.subscribe(&view, move |_, delete: &DeleteTask, _| {
                deleted.borrow_mut().push(format!("delete {}", delete.0))
            })
            .detach();
        });
        let row = bounds(cx, "row-export-md").center();
        right_click(cx, row);
        click(cx, "task-menu-Open");
        assert!(cx.debug_bounds("task-menu").is_none(), "a choice closes it");
        right_click(cx, row);
        let move_to = bounds(cx, "task-menu-Move to").center();
        cx.simulate_mouse_move(move_to, None, gpui::Modifiers::default());
        drawn(cx);
        let submenu = bounds(cx, "task-menu-move");
        let menu = bounds(cx, "task-menu");
        assert_eq!(submenu.size.width, px(layout::TASK_SUBMENU_WIDTH));
        assert!(submenu.left() >= menu.right() - px(layout::HAIRLINE), "beside it");
        assert_eq!(submenu.top(), bounds(cx, "task-menu-Move to").top() - px(layout::MENU_PAD + layout::HAIRLINE));
        // Its own column cannot be chosen.
        let current = bounds(cx, "task-menu-column-todo").center();
        cx.simulate_mouse_move(current, None, gpui::Modifiers::default());
        cx.simulate_click(current, gpui::Modifiers::default());
        drawn(cx);
        assert_eq!(status(&view, cx, "export-md").as_deref(), Some("todo"));
        let review = bounds(cx, "task-menu-column-review").center();
        cx.simulate_mouse_move(review, None, gpui::Modifiers::default());
        cx.simulate_click(review, gpui::Modifiers::default());
        drawn(cx);
        assert_eq!(status(&view, cx, "export-md").as_deref(), Some("review"), "moved, one line written");
        assert!(cx.debug_bounds("task-menu").is_none());
        assert_eq!(selected(&view, cx).as_deref(), Some("export-md"), "still selected, in its new column");
        let row = bounds(cx, "row-export-md").center();
        right_click(cx, row);
        click(cx, "task-menu-Delete task");
        assert_eq!(*said.borrow(), ["open export-md", "delete export-md"]);
        until(cx, |_| {
            std::fs::read_to_string(vault.0.join("boards/b/export-md.md")).unwrap().contains("status: review")
        });
    }

    #[gpui::test]
    fn option_arrows_move_the_selected_task_and_it_stays_selected(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = keyed(cx, &vault);
        cx.simulate_keystrokes("down right");
        assert_eq!(selected(&view, cx).as_deref(), Some("drag-cards"));
        // Under the pointer is another row: the selection wins.
        let row = bounds(cx, "row-pane-layout").center();
        cx.simulate_mouse_move(row, None, gpui::Modifiers::default());
        cx.simulate_keystrokes("alt-right alt-right");
        drawn(cx);
        assert_eq!(status(&view, cx, "drag-cards").as_deref(), Some("done"));
        assert_eq!(status(&view, cx, "pane-layout").as_deref(), Some("review"));
        assert_eq!(selected(&view, cx).as_deref(), Some("drag-cards"));
        until(cx, |_| {
            std::fs::read_to_string(vault.0.join("boards/b/drag-cards.md")).unwrap().contains("status: done")
        });
    }

    #[gpui::test]
    fn a_selected_task_that_goes_hands_the_selection_to_the_next(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (view, cx) = keyed(cx, &vault);
        cx.simulate_keystrokes("down");
        let (first, second) =
            view.read_with(cx, |view, _| (view.columns[0].rows[0].id.clone(), view.columns[0].rows[1].id.clone()));
        std::fs::remove_file(vault.0.join(format!("boards/b/{first}.md"))).unwrap();
        until(cx, |cx| selected(&view, cx).as_deref() == Some(second.as_str()));
        assert_eq!(selected(&view, cx).as_deref(), Some(second.as_str()));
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
    fn a_task_with_no_status_is_dragged_out_of_no_status_and_none_into_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            ("boards/b/drag-cards.md", "---\nstatus: todo\n---\n# Drag cards\n"),
            ("boards/b/notes.md", "# Notes\n\nNo frontmatter.\n"),
        ]);
        let (view, cx) = board(cx, &vault, 1400.);
        let first = view.read_with(cx, |view, _| view.columns[0].name.clone());
        assert_eq!(first, atelier_core::vault::NO_STATUS);
        assert!(cx.debug_bounds("column-more-0").is_none() && cx.debug_bounds("column-new-task-0").is_none());
        assert!(cx.debug_bounds("column-more-1").is_some(), "todo's, as before");
        drag(cx, "row-drag-cards", "column-0", false);
        assert_eq!(status(&view, cx, "drag-cards").as_deref(), Some("todo"), "none is put in no status");
        drag(cx, "row-notes", "column-1", false);
        let file = vault.0.join("boards/b/notes.md");
        let written = until(cx, |_| {
            std::fs::read_to_string(&file).unwrap() == "---\nstatus: todo\n---\n# Notes\n\nNo frontmatter.\n"
        });
        assert!(written, "its status written at its top, the rest as it was: {:?}", std::fs::read_to_string(&file));
    }

    #[gpui::test]
    fn escape_cancels_a_drag(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton};
        let vault = TempDir::vault(FILES);
        let (view, cx) = keyed(cx, &vault);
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
