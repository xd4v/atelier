//! What a window shows, and where it has been (decisions.md §6): a board, or a task's space.
//! Spaces stay alive while the window shows something else, so their agents keep running; a
//! space starts the first time its task opens, its saved layout read off the UI thread.

use std::collections::{BTreeSet, HashMap, HashSet};

use atelier_core::history::History;
use atelier_core::space_file;
use atelier_core::task::TaskId;
use atelier_core::windows::{self, Location};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Window, actions, div, px,
};

use crate::board::{BoardView, OpenTask};
use crate::space_view::{Rang, SpaceView, Store};
use crate::theme::layout;
use crate::vault_model::{VaultChanged, VaultModel};

actions!(
    workspace,
    [
        GoBack, GoForward, OpenBoard1, OpenBoard2, OpenBoard3, OpenBoard4, OpenBoard5, OpenBoard6, OpenBoard7,
        OpenBoard8, OpenBoard9
    ]
);

pub struct Workspace {
    model: Entity<VaultModel>,
    board: Entity<BoardView>,
    spaces: HashMap<TaskId, Entity<SpaceView>>,
    /// Spaces being read from disk, not yet started.
    starting: HashSet<TaskId>,
    /// Tasks whose pane rang the bell while their space was out of view.
    rang: BTreeSet<TaskId>,
    history: History,
    trouble: Option<SharedString>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    /// A window opening at `start` (its last place) if it is still there, or on the first board.
    pub fn new(
        model: Entity<VaultModel>,
        start: Option<Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Workspace {
        let vault = model.read(cx).vault();
        let board_of = |task: &TaskId| vault.find(task).ok().map(|(board, _)| board.name().to_string());
        let first = || Location::Board(vault.boards().next().map(|board| board.name().to_string()).unwrap_or_default());
        let (place, behind) = match start {
            Some(Location::Space(task)) => match board_of(&task) {
                Some(board) => (Location::Space(task), Some(board)),
                None => (first(), None),
            },
            Some(Location::Board(board)) if vault.board(&board).is_some() => (Location::Board(board), None),
            _ => (first(), None),
        };
        let shown = match &place {
            Location::Board(board) => Some(board.clone()),
            Location::Space(_) => behind.clone(),
        };
        let board = cx.new(|cx| BoardView::new(model.clone(), shown, cx));
        let subscriptions = vec![
            cx.subscribe_in(&board, window, |workspace, _, event: &OpenTask, window, cx| {
                workspace.open_task(&event.0, window, cx)
            }),
            cx.subscribe_in(&model, window, |workspace, _, _: &VaultChanged, window, cx| {
                workspace.leave_if_gone(window, cx)
            }),
        ];
        let mut workspace = Workspace {
            model,
            board,
            spaces: HashMap::new(),
            starting: HashSet::new(),
            rang: BTreeSet::new(),
            history: History::new(place, behind),
            trouble: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        workspace.show(window, cx);
        workspace
    }

    /// Where the window is.
    pub fn current(&self) -> &Location {
        self.history.current()
    }

    pub fn board(&self) -> &Entity<BoardView> {
        &self.board
    }

    pub fn model(&self) -> &Entity<VaultModel> {
        &self.model
    }

    /// The space of `task`, if it has started.
    pub fn space(&self, task: &TaskId) -> Option<&Entity<SpaceView>> {
        self.spaces.get(task)
    }

    /// What went wrong saving where the window is, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone()
    }

    /// Opens a task's space.
    pub fn open_task(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Location::Space(task.clone()), window, cx);
    }

    /// Opens a board.
    pub fn open_board(&mut self, board: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).vault().board(board).is_some() {
            self.go(Location::Board(board.to_string()), window, cx);
        }
    }

    /// The board at `index` in sidebar order (⌘1 to ⌘9), if there is one.
    fn open_nth(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let board = self.model.read(cx).vault().boards().nth(index).map(|board| board.name().to_string());
        if let Some(board) = board {
            self.open_board(&board, window, cx);
        }
    }

    fn go(&mut self, place: Location, window: &mut Window, cx: &mut Context<Self>) {
        if self.current() == &place {
            return;
        }
        self.history.go(place);
        self.show(window, cx);
        self.save_location(cx);
    }

    /// ⌘[ and ⌘]: back or forward to the nearest place still there.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let vault = self.model.read(cx).vault();
        let exists = |place: &Location| match place {
            Location::Board(board) => vault.board(board).is_some(),
            Location::Space(task) => vault.find(task).is_ok(),
        };
        let moved = if forward { self.history.forward(exists).is_some() } else { self.history.back(exists).is_some() };
        if moved {
            self.show(window, cx);
            self.save_location(cx);
        }
    }

    /// A space whose task is gone (deleted, renamed by hand) gives way to its board; the space
    /// itself stays alive, in case the task comes back (a checkout).
    fn leave_if_gone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Location::Space(task) = self.current().clone() else { return };
        if self.model.read(cx).vault().find(&task).is_err() {
            let board = self.board.read(cx).board().map(String::from).unwrap_or_default();
            self.history.go(Location::Board(board));
            self.show(window, cx);
            self.save_location(cx);
        }
    }

    /// Shows where the window is: the board, or a space (started if it has not been).
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.current().clone() {
            Location::Board(board) => {
                self.board.update(cx, |view, cx| view.open(&board, cx));
                window.focus(&self.board.focus_handle(cx), cx);
            }
            Location::Space(task) => {
                // Seen: its bell is said no more.
                if self.rang.remove(&task) {
                    self.board.update(cx, |board, cx| board.set_rang(self.rang.clone(), cx));
                }
                // The board behind a space is its board, for the sidebar and for back.
                let board = self.model.read(cx).vault().find(&task).ok().map(|(board, _)| board.name().to_string());
                if let Some(board) = board {
                    self.board.update(cx, |view, cx| view.open(&board, cx));
                }
                match self.spaces.get(&task) {
                    Some(space) => focus_space(space, window, cx),
                    None => self.start_space(task, window, cx),
                }
            }
        }
        cx.notify();
    }

    /// Starts a task's space: its saved layout read off the UI thread, then its panes.
    fn start_space(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.starting.insert(task.clone()) {
            return;
        }
        let root = self.model.read(cx).root().to_path_buf();
        // Panes open in your home folder until tasks have folders (M2.4).
        let fallback = std::env::home_dir().unwrap_or_else(|| "/".into());
        let load = cx.background_executor().spawn({
            let (root, task) = (root.clone(), task.clone());
            async move { space_file::load_to_reopen(&root, &task, &fallback) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let loaded = load.await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                workspace.starting.remove(&task);
                let store = Store { vault: root, task: task.clone() };
                let model = workspace.model.clone();
                let space = cx.new(|cx| SpaceView::reopen(None, store, model, loaded, window, cx));
                // The status bar reads the space: it draws again when the space changes.
                workspace._subscriptions.push(cx.observe(&space, |_, _, cx| cx.notify()));
                let rung = task.clone();
                workspace._subscriptions.push(cx.subscribe(&space, move |workspace, _, _: &Rang, cx| {
                    // Heard while you look at the space: nothing to say.
                    if workspace.current() != &Location::Space(rung.clone()) && workspace.rang.insert(rung.clone()) {
                        workspace.board.update(cx, |board, cx| board.set_rang(workspace.rang.clone(), cx));
                    }
                }));
                if workspace.current() == &Location::Space(task.clone()) {
                    focus_space(&space, window, cx);
                }
                workspace.spaces.insert(task, space);
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves where the window is, so the next launch opens there (off the UI thread).
    fn save_location(&mut self, cx: &mut Context<Self>) {
        let (root, place) = (self.model.read(cx).root().to_path_buf(), self.current().clone());
        let saving = cx.background_executor().spawn(async move { windows::save(&root, &[place]) });
        cx.spawn(async move |this, cx| {
            let saved = saving.await;
            let _ = this.update(cx, |workspace, cx| {
                workspace.trouble = saved.err().map(|e| format!("where this window is was not saved: {e}").into());
                cx.notify();
            });
        })
        .detach();
    }
}

/// Gives the keyboard to a space's focused pane.
fn focus_space(space: &Entity<SpaceView>, window: &mut Window, cx: &mut App) {
    if let Some(handle) = space.read(cx).focused_handle(cx) {
        window.focus(&handle, cx);
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = match self.current() {
            Location::Space(task) => self.spaces.get(task).cloned(),
            Location::Board(_) => None,
        };
        // A space runs edge to edge; the board has the main area's padding. While a space is
        // being read, the board stays on screen.
        let main = match space {
            Some(space) => space.into_any_element(),
            None => div()
                .size_full()
                .pt(px(layout::MAIN_PAD.0))
                .px(px(layout::MAIN_PAD.1))
                .pb(px(layout::MAIN_PAD.2))
                .child(self.board.clone())
                .into_any_element(),
        };
        div()
            .size_full()
            .key_context("Workspace")
            .track_focus(&self.focus)
            .on_action(cx.listener(|w, _: &GoBack, window, cx| w.step(false, window, cx)))
            .on_action(cx.listener(|w, _: &GoForward, window, cx| w.step(true, window, cx)))
            .on_action(cx.listener(|w, _: &OpenBoard1, window, cx| w.open_nth(0, window, cx)))
            .on_action(cx.listener(|w, _: &OpenBoard2, window, cx| w.open_nth(1, window, cx)))
            .on_action(cx.listener(|w, _: &OpenBoard3, window, cx| w.open_nth(2, window, cx)))
            .on_action(cx.listener(|w, _: &OpenBoard4, window, cx| w.open_nth(3, window, cx)))
            .on_action(cx.listener(|w, _: &OpenBoard5, window, cx| w.open_nth(4, window, cx)))
            .on_action(cx.listener(|w, _: &OpenBoard6, window, cx| w.open_nth(5, window, cx)))
            .on_action(cx.listener(|w, _: &OpenBoard7, window, cx| w.open_nth(6, window, cx)))
            .on_action(cx.listener(|w, _: &OpenBoard8, window, cx| w.open_nth(7, window, cx)))
            .on_action(cx.listener(|w, _: &OpenBoard9, window, cx| w.open_nth(8, window, cx)))
            .child(main)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use atelier_core::vault::Vault;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    const FILES: &[(&str, &str)] = &[
        ("boards/b/drag-cards.md", "---\nstatus: in-progress\n---\n# Drag tasks between columns\n"),
        ("boards/b/export-md.md", "---\nstatus: todo\n---\n# Export a board\n"),
        ("boards/other/x.md", "---\nstatus: todo\n---\n# X\n"),
    ];

    fn workspace<'a>(
        cx: &'a mut TestAppContext,
        vault: &TempDir,
        start: Option<Location>,
    ) -> (Entity<Workspace>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let root = vault.0.clone();
        let loaded = Vault::load(&root).unwrap();
        let model = cx.new(|cx| VaultModel::new(root, loaded, cx));
        let (workspace, cx) = cx.add_window_view(|window, cx| Workspace::new(model, start, window, cx));
        settle(cx);
        (workspace, cx)
    }

    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    }

    fn here(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Location {
        workspace.read_with(cx, |workspace, _| workspace.current().clone())
    }

    fn task(id: &str) -> TaskId {
        TaskId::parse(id).unwrap()
    }

    #[gpui::test]
    fn a_click_on_a_task_opens_its_space(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()));
        let row = cx.debug_bounds("row-drag-cards").expect("the row");
        cx.simulate_click(row.center(), Modifiers::default());
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")));
        assert!(workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).is_some()));
        assert_eq!(windows::load(&vault.0).unwrap(), [Location::Space(task("drag-cards"))], "saved for next launch");
    }

    #[gpui::test]
    fn back_and_forward_keep_the_space_alive(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("drag-cards"), window, cx));
        settle(cx);
        let space = workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).cloned()).expect("started");
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "from a space just opened, back is its board");
        cx.simulate_keystrokes("cmd-]");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")));
        let again = workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).cloned()).unwrap();
        assert_eq!(space.entity_id(), again.entity_id(), "the same space: its shells kept running");
    }

    #[gpui::test]
    fn a_window_reopens_in_its_space_with_its_board_behind(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")));
        assert!(workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).is_some()));
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()));
    }

    #[gpui::test]
    fn command_and_a_number_opens_that_board_from_anywhere(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        cx.simulate_keystrokes("cmd-2");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("other".into()));
        cx.simulate_keystrokes("cmd-9");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("other".into()), "no ninth board");
        assert_eq!(windows::load(&vault.0).unwrap(), [Location::Board("other".into())]);
    }

    fn meta(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str) -> String {
        workspace.read_with(cx, |w, cx| {
            let board = w.board().read(cx);
            board.columns().iter().flat_map(|c| c.rows.iter()).find(|r| r.id.as_str() == id).unwrap().meta.clone()
        })
    }

    #[gpui::test]
    fn a_bell_out_of_view_marks_its_task_until_its_space_opens(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let space = workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).cloned()).expect("started");
        space.update(cx, |_, cx| cx.emit(crate::space_view::Rang));
        settle(cx);
        assert!(!meta(&workspace, cx, "drag-cards").contains("bell"), "rung in view: nothing to say");
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        space.update(cx, |_, cx| cx.emit(crate::space_view::Rang));
        settle(cx);
        assert!(meta(&workspace, cx, "drag-cards").contains("bell"), "{}", meta(&workspace, cx, "drag-cards"));
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("drag-cards"), window, cx));
        settle(cx);
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        assert!(!meta(&workspace, cx, "drag-cards").contains("bell"), "seen: the mark is gone");
    }

    #[gpui::test]
    fn a_task_deleted_under_its_open_space_gives_way_to_its_board(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("export-md"))));
        std::thread::sleep(std::time::Duration::from_millis(200));
        std::fs::remove_file(vault.0.join("boards/b/export-md.md")).unwrap();
        for _ in 0..300 {
            settle(cx);
            if here(&workspace, cx) == Location::Board("b".into()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(here(&workspace, cx), Location::Board("b".into()));
    }
}
