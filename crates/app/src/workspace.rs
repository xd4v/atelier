//! What a window shows, and where it has been (decisions.md §6): a board, or a task's space.
//! Spaces stay alive while the window shows something else, so their agents keep running; a
//! space starts the first time its task opens, its saved layout read off the UI thread.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use atelier_core::delete;
use atelier_core::history::History;
use atelier_core::hooks;
use atelier_core::lighten;
use atelier_core::machine::Machine;
use atelier_core::space::PaneId;
use atelier_core::task::TaskId;
use atelier_core::task_folder::{self, Folder};
use atelier_core::vault::task_path;
use atelier_core::windows::{self, Location};
use gpui::{
    AnchoredPositionMode, App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Task, Window, actions, anchored, deferred, div, point,
    px,
};

use crate::add_vault::{AddVaultEvent, AddVaultSheet};
use crate::board::{BoardView, DeleteColumn, DeleteTask, EditBoardFile, NewTaskIn, OpenTask, RenameColumn};
use crate::delete_sheet::{DeleteChoice, DeleteSheet};
use crate::keymap::{self, Scope};
use crate::move_flow::{ConfirmHook, HookChoice, Moving, Stopped};
use crate::new_board::{BoardSheetEvent, NewBoardSheet};
use crate::new_task::{NewTaskSheet, SheetEvent};
use crate::palette::{Choice, Mode, Palette, PaletteEvent};
use crate::reader::ReaderView;
use crate::remove_vault::{RemoveChoice, RemoveVaultSheet};
use crate::space_view::{CloseTab, Rang, Save, SpaceView, Store};
use crate::terminal_view::NotPasted;
use crate::theme::layout;
use crate::vault_model::{BoardMoved, Entered, TaskRemoved, VaultChanged, VaultModel};
use atelier_core::goto::{self, Place};
use atelier_core::ops;

actions!(
    workspace,
    [
        GoTo,
        ShowCommands,
        SearchVault,
        DoneTimeline,
        EditReposFile,
        EditBoardYml,
        SwitchVault1,
        SwitchVault2,
        SwitchVault3,
        SwitchVault4,
        SwitchVault5,
        SwitchVault6,
        SwitchVault7,
        SwitchVault8,
        SwitchVault9,
        GoBack,
        GoUp,
        GoForward,
        NewTask,
        NewBoard,
        NextWaiting,
        RetryMove,
        PreviousBoard,
        NextBoard,
        OpenBoard1,
        OpenBoard2,
        OpenBoard3,
        OpenBoard4,
        OpenBoard5,
        OpenBoard6,
        OpenBoard7,
        OpenBoard8,
        OpenBoard9
    ]
);

/// What the status bar says at its right of something just done: done, in grey (`export-md
/// deleted`, `renamed column review to qa`), with what failed of it if
/// anything (in coral); or a delete that failed, with retry (`atelier-task-delete-failed`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    Done { said: String, failed: Option<String> },
    DeleteFailed { task: TaskId, file: String, why: String },
}

pub struct Workspace {
    /// Whether the window has shown it: one made behind it (a vault not shown, a task landing in
    /// it) shows its place, and asks what waited, the first time it is.
    ever_shown: bool,
    /// Where the keyboard was when another vault was shown: given back when this one is again.
    /// Weak: a pane closed meanwhile (its spaces run behind) lets it go, and the keyboard comes
    /// back on the workspace rather than on nothing drawn.
    keyboard: Option<gpui::WeakFocusHandle>,
    model: Entity<VaultModel>,
    board: Entity<BoardView>,
    spaces: HashMap<TaskId, Entity<SpaceView>>,
    /// Spaces being read from disk, not yet started.
    starting: HashSet<TaskId>,
    /// Agents waiting for a space started for them (`open_space`), answered once it is up.
    opening: HashMap<TaskId, Vec<crate::space_view::Answer>>,
    /// Each task's move whose hooks run, or wait to: one at a time per task (revamp item 6).
    moves: HashMap<TaskId, Moving>,
    /// A move a task made while its last was running: next (the latest wins).
    moves_next: HashMap<TaskId, Moving>,
    /// The id the next move takes (`Moving::id`).
    move_ids: u64,
    /// The hook asked about, and the task of its move: one at a time, the others wait.
    confirming: Option<(TaskId, Entity<ConfirmHook>, Subscription)>,
    /// Moves whose hook failed, until retried or moved on.
    stopped: HashMap<TaskId, Stopped>,
    /// Tasks whose pane rang the bell while their space was out of view.
    rang: BTreeSet<TaskId>,
    machine: Machine,
    /// How each started task's folder stands.
    folders: HashMap<TaskId, Folder>,
    /// Each task's folder following it to another board, while it does: the next move waits on it.
    following: HashMap<TaskId, Task<()>>,
    history: History,
    /// The new task sheet, while it is open.
    sheet: Option<(Entity<NewTaskSheet>, Subscription)>,
    /// The new board sheet (⇧⌘B), while it is open.
    board_sheet: Option<(Entity<NewBoardSheet>, Subscription)>,
    /// A pane to give the keyboard to once its space has started (⇧⌘U to a space not yet open).
    focus_on_start: Option<(TaskId, PaneId)>,
    /// What search found in a pane of a space still starting: shown there, once it has.
    find_on_start: Option<(TaskId, PaneId, String, usize)>,
    trouble: Option<SharedString>,
    /// What the last delete came to, for the status bar.
    note: Option<Note>,
    /// The dialog asking before a task with live agents is deleted, while it is open.
    delete_sheet: Option<(Entity<DeleteSheet>, Subscription)>,
    /// Adding a vault (decisions.md §4 Several vaults), while its sheet is open.
    add_vault: Option<(Entity<AddVaultSheet>, Subscription)>,
    /// Removing a vault, while its sheet is open, and its push being followed.
    remove_vault: Option<(Entity<RemoveVaultSheet>, Vec<Subscription>)>,
    /// Go to or commands, while open, and where the keyboard was before it.
    palette: Option<(Entity<Palette>, Subscription, Option<FocusHandle>)>,
    /// The tasks you opened, latest first (go to's `recent`), kept in `.atelier/recent.json`.
    recent: Vec<TaskId>,
    /// Boards' `board.yml`, each in Atelier's editor once opened (Edit board.yml…): kept while you
    /// are elsewhere, with what you have not saved.
    board_files: HashMap<String, Entity<ReaderView>>,
    /// The vault's `repos.yml`, while it is open in the window (Edit repos.yml).
    repos_file: Option<Entity<ReaderView>>,
    /// The done timeline, once shown (`atelier-done-timeline`): one, following the board.
    timeline: Option<(Entity<crate::timeline::TimelineView>, Subscription)>,
    /// Keeping its task folders light: a pass a minute after it is made, then once a day.
    _lightening: Task<()>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    /// A window opening at `start` (its last place) if it is still there, or on the first board.
    pub fn new(
        model: Entity<VaultModel>,
        machine: Machine,
        start: Option<Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Workspace {
        let mut workspace = Workspace::behind(model, machine, start, window, cx);
        workspace.shown(window, cx);
        workspace
    }

    /// A vault's workspace made behind the window, nothing shown, nothing focused: its place is
    /// `start`, shown the first time the window shows it (`shown`).
    pub fn behind(
        model: Entity<VaultModel>,
        machine: Machine,
        start: Option<Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Workspace {
        let vault = model.read(cx).vault();
        let board_of = |task: &TaskId| vault.board_of(task).map(String::from);
        let first = || Location::Board(vault.boards().next().map(|board| board.name().to_string()).unwrap_or_default());
        let (place, behind) = match start {
            Some(Location::Space(task)) => match board_of(&task) {
                Some(board) => (Location::Space(task), Some(board)),
                None => (first(), None),
            },
            Some(Location::Board(board)) if vault.board(&board).is_some() => (Location::Board(board), None),
            Some(Location::BoardFile(board)) if vault.board(&board).is_some() => {
                (Location::BoardFile(board.clone()), Some(board))
            }
            Some(Location::Done(board)) if vault.board(&board).is_some() => {
                (Location::Done(board.clone()), Some(board))
            }
            Some(Location::ReposFile(board)) if vault.board(&board).is_some() => {
                (Location::ReposFile(board.clone()), Some(board))
            }
            _ => (first(), None),
        };
        let shown = match &place {
            Location::Board(board)
            | Location::BoardFile(board)
            | Location::Done(board)
            | Location::ReposFile(board) => Some(board.clone()),
            Location::Space(_) => behind.clone(),
        };
        let board = cx.new(|cx| BoardView::new(model.clone(), shown, cx));
        let subscriptions = vec![
            cx.subscribe_in(&board, window, |workspace, _, event: &OpenTask, window, cx| {
                workspace.open_task(&event.0, window, cx)
            }),
            cx.subscribe_in(&board, window, |workspace, _, event: &NewTaskIn, window, cx| {
                workspace.new_task(Some(event.0.clone()), window, cx)
            }),
            cx.subscribe_in(&board, window, |workspace, _, event: &DeleteTask, window, cx| {
                workspace.delete_task(&event.0, window, cx)
            }),
            cx.subscribe(&board, |workspace, _, event: &RenameColumn, cx| workspace.rename_column(event, cx)),
            cx.subscribe(&board, |workspace, _, event: &DeleteColumn, cx| workspace.delete_column(&event.0, cx)),
            cx.subscribe(&board, |workspace, _, event: &crate::board::SetLayout, cx| workspace.set_layout(event, cx)),
            cx.subscribe_in(&board, window, |workspace, _, _: &EditBoardFile, window, cx| {
                workspace.edit_board_file(window, cx)
            }),
            cx.subscribe_in(&model, window, |workspace, _, _: &VaultChanged, window, cx| {
                workspace.leave_if_gone(window, cx)
            }),
            cx.subscribe_in(&model, window, |workspace, _, entered: &Entered, window, cx| {
                workspace.entered(entered, window, cx)
            }),
            cx.subscribe(&model, |workspace, _, removed: &TaskRemoved, cx| workspace.forget_task(&removed.0, cx)),
            cx.subscribe(&model, |workspace, _, moved: &BoardMoved, cx| workspace.board_moved(moved, cx)),
            // Another app in front, you are not looking; back, you are.
            cx.observe_window_activation(window, |workspace, window, cx| workspace.look(window, cx)),
        ];
        let workspace = Workspace {
            ever_shown: false,
            keyboard: None,
            model,
            board,
            spaces: HashMap::new(),
            starting: HashSet::new(),
            opening: HashMap::new(),
            moves: HashMap::new(),
            moves_next: HashMap::new(),
            move_ids: 0,
            confirming: None,
            stopped: HashMap::new(),
            rang: BTreeSet::new(),
            machine,
            folders: HashMap::new(),
            following: HashMap::new(),
            history: History::new(place, behind),
            sheet: None,
            board_sheet: None,
            focus_on_start: None,
            find_on_start: None,
            trouble: None,
            note: None,
            delete_sheet: None,
            palette: None,
            add_vault: None,
            remove_vault: None,
            recent: Vec::new(),
            board_files: HashMap::new(),
            repos_file: None,
            timeline: None,
            _lightening: cx.spawn(async move |this, cx| {
                let mut wait = lighten::FIRST_AFTER;
                loop {
                    cx.background_executor().timer(wait).await;
                    let Ok(pass) = this.update(cx, |workspace, cx| workspace.lighten_copies(cx)) else { return };
                    pass.await;
                    wait = lighten::EVERY;
                }
            }),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        // What you opened before, read off the UI thread; what you open meanwhile stays first.
        let root = workspace.model.read(cx).root().to_path_buf();
        let reading = cx.background_executor().spawn(async move { goto::load_recent(&root) });
        cx.spawn(async move |this, cx| {
            let before = reading.await;
            let _ = this.update(cx, |workspace, _| {
                for task in before {
                    if !workspace.recent.contains(&task) {
                        workspace.recent.push(task);
                    }
                }
                workspace.recent.truncate(goto::RECENT_KEPT);
            });
        })
        .detach();
        workspace
    }

    /// Add vault… (the switcher's menu): its sheet over the window. A vault added becomes known
    /// and shown.
    pub fn open_add_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.holds_window() {
            return;
        }
        let root = self.model.read(cx).root().to_path_buf();
        let beside = root.parent().map_or(root.clone(), Path::to_path_buf);
        let (known, settings) = (crate::vaults::reals(cx), crate::vaults::settings_file(cx));
        let sheet = cx.new(|cx| AddVaultSheet::new(beside, known, settings, window, cx));
        let subscription = cx.subscribe_in(&sheet, window, |workspace, _, event: &AddVaultEvent, window, cx| {
            workspace.add_vault = None;
            cx.notify();
            match event {
                AddVaultEvent::Added { root, name } => crate::vaults::added(root, name, window, cx),
                AddVaultEvent::Close => window.focus(&workspace.focus, cx),
            }
            workspace.ask_waiting(window, cx);
        });
        sheet.update(cx, |sheet, cx| sheet.focus(window, cx));
        self.add_vault = Some((sheet, subscription));
        cx.notify();
    }

    /// Remove from Atelier… (a vault's own menu): its sheet over the window, what it says read off
    /// the UI thread. Removing forgets the vault; push first syncs it, then counts again.
    pub fn open_remove_vault(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.is_some() || self.delete_sheet.is_some() || self.remove_vault.is_some() {
            return;
        }
        let Some(crate::vaults::Removing { name, real, agents, git }) = crate::vaults::removing(path, cx) else {
            return;
        };
        let agents = agents.unwrap_or_else(|| cx.new(|_| crate::agents_model::AgentsModel::default()));
        let sheet = cx.new(|cx| RemoveVaultSheet::new(name, agents, cx));
        let path = path.to_path_buf();
        let chosen = cx.subscribe_in(&sheet, window, {
            let (path, git) = (path.clone(), git.clone());
            move |workspace, sheet, choice: &RemoveChoice, window, cx| match choice {
                RemoveChoice::Remove => {
                    workspace.remove_vault = None;
                    cx.notify();
                    // Once this workspace's update is done: the vault removed may be this one,
                    // and its spaces save their files through it.
                    let path = path.clone();
                    window.defer(cx, move |window, cx| crate::vaults::remove(&path, window, cx));
                }
                RemoveChoice::Cancel => {
                    workspace.remove_vault = None;
                    window.focus(&workspace.focus, cx);
                    workspace.ask_waiting(window, cx);
                    cx.notify();
                }
                RemoveChoice::PushFirst => {
                    let Some(git) = git.clone() else { return };
                    sheet.update(cx, |sheet, cx| sheet.pushing(cx));
                    git.update(cx, |git, cx| git.sync_now(cx));
                    // Counted again once its sync is done.
                    let (sheet, real) = (sheet.clone(), workspace.removed_root(&path, cx));
                    let followed = cx.observe(&git, move |_, git, cx| {
                        if !git.read(cx).is_busy() {
                            read_removal(&sheet, real.clone(), cx);
                        }
                    });
                    if let Some((_, subscriptions)) = workspace.remove_vault.as_mut() {
                        subscriptions.push(followed);
                    }
                }
            }
        });
        read_removal(&sheet, real, cx);
        window.focus(&sheet.focus_handle(cx), cx);
        self.remove_vault = Some((sheet, vec![chosen]));
        cx.notify();
    }

    /// Its vault is let go: each space saves what its task files have not yet.
    pub fn save_files(&mut self, cx: &mut App) {
        for space in self.spaces.values() {
            space.update(cx, |space, cx| space.save_files(cx));
        }
    }

    /// The real path of the vault at `path`, for what follows its removal.
    fn removed_root(&self, path: &Path, cx: &App) -> PathBuf {
        crate::vaults::real_of(path, cx).unwrap_or_else(|| path.to_path_buf())
    }

    #[cfg(test)]
    pub fn add_vault_sheet(&self) -> Option<&Entity<AddVaultSheet>> {
        self.add_vault.as_ref().map(|(sheet, _)| sheet)
    }

    /// ⌘P or ⇧⌘P: the palette, on places or commands. The same again closes it, the other
    /// switches it; a sheet holding the window keeps it closed.
    fn open_palette(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.holds_window() {
            return;
        }
        let was = match self.palette.take() {
            Some((open, _, was)) if open.read(cx).mode() == mode => {
                self.palette = Some((open, Subscription::new(|| {}), was));
                return self.close_palette(window, cx);
            }
            Some((_, _, was)) => was,
            None => window.focused(cx),
        };
        let palette = match mode {
            Mode::GoTo => {
                let (model, recent) = (self.model.clone(), self.recent.clone());
                cx.new(|cx| Palette::go_to(model, recent, window, cx))
            }
            Mode::Commands => {
                // What works where the keyboard was, innermost first (the task file's, a hook's
                // output's); a board's or a space's wherever in it the keyboard is.
                let mut scopes = keymap::scopes_where(&window.context_stack());
                let here = match self.current() {
                    Location::Board(_) => Some(Scope::Board),
                    Location::Space(_) => Some(Scope::Space),
                    Location::BoardFile(_) | Location::Done(_) | Location::ReposFile(_) => None,
                };
                if let Some(here) = here.filter(|here| !scopes.contains(here)) {
                    scopes.insert(scopes.len() - 1, here);
                }
                cx.new(|cx| Palette::commands(scopes, window, cx))
            }
            Mode::Search => {
                let model = self.model.clone();
                let terminals = crate::palette::Terminals {
                    live: self
                        .spaces
                        .iter()
                        .map(|(task, space)| (task.clone(), space.read(cx).terminal_readers(cx)))
                        .collect(),
                    kept: cx.try_global::<crate::space_view::Histories>().map(|histories| histories.0.clone()),
                };
                cx.new(|cx| Palette::search(model, terminals, window, cx))
            }
        };
        let chosen = cx.subscribe_in(&palette, window, |workspace, _, event: &PaletteEvent, window, cx| match event {
            PaletteEvent::Chose(choice) => workspace.chose(choice.clone(), window, cx),
            PaletteEvent::Closed => workspace.close_palette(window, cx),
        });
        palette.update(cx, |palette, cx| palette.focus(window, cx));
        self.palette = Some((palette, chosen, was));
        cx.notify();
    }

    /// Closes the palette, the keyboard back where it was.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, _, was)) = self.palette.take() {
            match was {
                Some(was) => window.focus(&was, cx),
                None => window.focus(&self.focus, cx),
            }
            cx.notify();
        }
    }

    /// A row of the palette chosen: a place gone to, or a command run where the keyboard was, as
    /// its key would.
    fn chose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.close_palette(window, cx);
        match choice {
            Choice::Go(Place::Task(task)) => self.open_task(&task, window, cx),
            Choice::Find { task, pane, phrase, nth } => self.open_task_found(task, pane, phrase, nth, window, cx),
            Choice::Go(Place::Board(board)) => self.go(Location::Board(board), window, cx),
            Choice::Go(Place::Vault(path)) => crate::vaults::switch(&path, window, cx),
            Choice::Run(command) => window.dispatch_action(crate::command_action(command), cx),
        }
    }

    /// A task opened: first in go to's `recent`, written off the UI thread.
    fn remember(&mut self, task: &TaskId, cx: &mut Context<Self>) {
        self.recent = goto::opened(&self.recent, task);
        let (root, recent) = (self.model.read(cx).root().to_path_buf(), self.recent.clone());
        let writing = cx.background_executor().spawn(async move { goto::save_recent(&root, &recent) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = writing.await {
                let _ = this.update(cx, |workspace, cx| {
                    workspace.trouble = Some(format!("recent tasks not kept: {e}").into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// What you are looking at, for the agents (decisions.md §7): the tabs shown in the space on
    /// screen while the window is active. A turn over in one is seen, like a message read.
    fn look(&self, window: &Window, cx: &mut Context<Self>) {
        let agents = self.model.read(cx).agents().clone();
        // A vault the window does not show is looked at by no one.
        let hidden = crate::vaults::is_hidden(self.model.read(cx).root(), cx);
        let looking = match self.current() {
            Location::Space(task) if window.is_window_active() && !hidden => {
                self.spaces.get(task).map(|space| (task.clone(), space.read(cx).shown_panes()))
            }
            _ => None,
        };
        agents.update(cx, |agents, cx| agents.look(looking, cx));
        // What you look at takes its banner down.
        crate::notifications::soon(cx);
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

    /// How a task's folder stands, once its space has started.
    pub fn folder(&self, task: &TaskId) -> Option<&Folder> {
        self.folders.get(task)
    }

    /// Links `folder` as this machine's clone of `repo` for `task`'s missing repo, then adds the
    /// task's worktree for it. Git off the UI thread.
    pub fn link_repo(&mut self, task: &TaskId, repo: &str, folder: PathBuf, cx: &mut Context<Self>) {
        let (root, machine, board, repos) = self.folder_inputs(task, cx);
        let repo = repo.to_string();
        let job = cx.background_executor().spawn({
            let task = task.clone();
            async move {
                task_folder::link(&machine.clones, &repo, &folder)?;
                Ok(task_folder::make(&root, &machine, &board, &task, &repos).1)
            }
        });
        self.after_folder_job(task.clone(), job, cx);
    }

    /// Clones `repo` for `task` into `parent` (off the UI thread, said meanwhile), links it and
    /// adds the task's worktree.
    pub fn clone_repo(&mut self, task: &TaskId, repo: &str, parent: PathBuf, cx: &mut Context<Self>) {
        let (root, machine, board, repos) = self.folder_inputs(task, cx);
        // Cloned from the URL as `repos:` writes it.
        let written = repos.iter().find(|raw| task_folder::normalize(raw).as_deref() == Some(repo)).cloned();
        let written = written.unwrap_or_else(|| repo.to_string());
        let repo = repo.to_string();
        if let Some(folder) = self.folders.get_mut(task) {
            folder.cloning.push(repo.clone());
        }
        cx.notify();
        let job = cx.background_executor().spawn({
            let task = task.clone();
            async move {
                let clone = task_folder::clone_into(&written, &parent)?;
                task_folder::link(&machine.clones, &repo, &clone)?;
                Ok(task_folder::make(&root, &machine, &board, &task, &repos).1)
            }
        });
        self.after_folder_job(task.clone(), job, cx);
    }

    /// Asks where `repo` is on this Mac (the system's folder picker), then links it.
    pub fn ask_to_link(&mut self, task: &TaskId, repo: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_for_folder(task, repo, "Link", false, window, cx);
    }

    /// Asks where to clone `repo` (the system's folder picker), then clones it there.
    pub fn ask_to_clone(&mut self, task: &TaskId, repo: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_for_folder(task, repo, "Clone here", true, window, cx);
    }

    fn ask_for_folder(
        &mut self,
        task: &TaskId,
        repo: &str,
        prompt: &str,
        clone: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.to_string().into()),
        };
        let chosen = cx.prompt_for_paths(options);
        let (task, repo) = (task.clone(), repo.to_string());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(folder) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |workspace, cx| match clone {
                true => workspace.clone_repo(&task, &repo, folder, cx),
                false => workspace.link_repo(&task, &repo, folder, cx),
            });
        })
        .detach();
    }

    /// What making a task's folder needs: the vault, this machine, the task's board and repos.
    fn folder_inputs(&self, task: &TaskId, cx: &App) -> (PathBuf, Machine, String, Vec<String>) {
        let vault = self.model.read(cx).vault();
        let board = vault.board_of(task).unwrap_or_default().to_string();
        let repos = vault.find(task).map(|(_, summary)| summary.repos.clone()).unwrap_or_default();
        (self.model.read(cx).root().to_path_buf(), self.machine.clone(), board, repos)
    }

    /// Shows how the task's folder stands once a link or a clone is done, or why it failed.
    /// A clone linked for a task, and its folder made again: how it stands now, or why it could
    /// not be. Every open vault follows the clone from now, as clones are this Mac's, not a vault's.
    fn after_folder_job(&mut self, task: TaskId, job: Task<Result<Folder, String>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let done = job.await;
            let _ = this.update(cx, |workspace, cx| {
                match done {
                    Ok(folder) => {
                        workspace.folders.insert(task, folder);
                        crate::vaults::clones_changed(cx);
                    }
                    Err(why) => {
                        let folder = workspace.folders.entry(task).or_default();
                        folder.cloning.clear();
                        folder.errors.push(why);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The new task sheet, while it is open.
    #[cfg(test)]
    pub fn sheet(&self) -> Option<&Entity<NewTaskSheet>> {
        self.sheet.as_ref().map(|(sheet, _)| sheet)
    }

    /// Opens the new task sheet for the board shown (behind a space, its board), in `column`
    /// (its first if `None`).
    /// New board (⇧⌘B, the title bar's `+`): its sheet over the window; a board made is shown.
    pub fn new_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((sheet, _)) = &self.board_sheet {
            sheet.update(cx, |sheet, cx| sheet.focus(window, cx));
            return;
        }
        if self.holds_window() {
            return;
        }
        let vault = crate::vaults::display_name(self.model.read(cx).root(), cx);
        let model = self.model.clone();
        let sheet = cx.new(|cx| NewBoardSheet::new(model, vault, window, cx));
        let subscription = cx.subscribe_in(&sheet, window, |workspace, _, event: &BoardSheetEvent, window, cx| {
            workspace.board_sheet = None;
            match event {
                BoardSheetEvent::Created(board) => workspace.open_board(board, window, cx),
                BoardSheetEvent::Close => workspace.show(window, cx),
            }
            workspace.ask_waiting(window, cx);
            cx.notify();
        });
        sheet.update(cx, |sheet, cx| sheet.focus(window, cx));
        self.board_sheet = Some((sheet, subscription));
        cx.notify();
    }

    /// The new board sheet while it is open.
    #[cfg(test)]
    pub fn board_sheet(&self) -> Option<&Entity<NewBoardSheet>> {
        self.board_sheet.as_ref().map(|(sheet, _)| sheet)
    }

    pub fn new_task(&mut self, column: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((sheet, _)) = &self.sheet {
            window.focus(&sheet.focus_handle(cx), cx);
            return;
        }
        let Some(board) = self.board.read(cx).board().map(String::from) else { return };
        let model = self.model.clone();
        let clones_file = self.machine.clones.clone();
        let sheet = cx.new(|cx| NewTaskSheet::new(model, board, column, &[], clones_file, window, cx));
        let subscription = cx.subscribe_in(&sheet, window, |workspace, _, event: &SheetEvent, window, cx| {
            workspace.close_sheet(window, cx);
            if let SheetEvent::Created { task, open, unlisted } = event {
                if *open {
                    workspace.open_task(task, window, cx);
                }
                // Said where it lands (going elsewhere clears what was said).
                if let Some(why) = unlisted {
                    let failed = Some(format!("its repo is not listed in repos.yml: {why}"));
                    workspace.note = Some(Note::Done { said: format!("{task} created"), failed });
                }
            }
        });
        // This machine's clones, those found in the home folder too, and the repos repos.yml lists,
        // join the repos offered once read, off the UI thread.
        let (clones, home) = (self.machine.clones.clone(), self.machine.found_in.clone());
        let root = self.model.read(cx).root().to_path_buf();
        let reading = cx.background_executor().spawn(async move {
            let clones = task_folder::known_clones(&clones, home.as_deref())
                .map(|clones| clones.into_keys().collect::<Vec<_>>());
            let listed = atelier_core::repos_file::load(&root)
                .map(|listed| listed.repos.into_iter().map(|(repo, _)| repo).collect::<Vec<_>>());
            (clones, listed)
        });
        let weak = sheet.downgrade();
        cx.spawn(async move |_, cx| {
            let (clones, listed) = reading.await;
            let _ = weak.update(cx, |sheet, cx| {
                let mut known = Vec::new();
                match clones {
                    Ok(names) => known.extend(names),
                    Err(e) => sheet.say(format!("the clones this Mac knows are unreadable, so not offered: {e}"), cx),
                }
                match listed {
                    Ok(names) => known.extend(names),
                    Err(e) => sheet.say(format!("{e}: its repos are not offered"), cx),
                }
                sheet.add_known(&known, cx);
            });
        })
        .detach();
        window.focus(&sheet.focus_handle(cx), cx);
        self.sheet = Some((sheet, subscription));
        cx.notify();
    }

    /// Closes the new task sheet; the keyboard goes back to where the window is.
    fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.take().is_some() {
            self.show(window, cx);
            self.ask_waiting(window, cx);
        }
    }

    /// What went wrong saving where the window is, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone()
    }

    /// ⇧⌘U, or the status bar's blue half: the next task waiting on you, longest waiting first, its
    /// space opened with the pane that waits focused.
    pub fn next_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.current().task().cloned();
        let agents = self.model.read(cx).agents().read(cx).agents();
        let Some((task, pane)) = agents.next_waiting(current.as_ref()) else { return };
        if self.sheet.is_some() {
            return;
        }
        self.open_task_at(task, pane, window, cx);
    }

    /// A task landed in a column with a layout (§9, revamp item 4): its space arranged so, now if
    /// it is open, else when it next opens (its space file asked, off the UI thread; one that
    /// cannot be is said).
    fn lay_out_arrived(&mut self, entered: &Entered, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::prefs::boards(cx).open_layout {
            return;
        }
        let vault = self.model.read(cx).vault();
        let Some(preset) = vault.board(&entered.board).and_then(|board| board.config().layout_of(&entered.status))
        else {
            return;
        };
        if let Some(space) = self.spaces.get(&entered.task).cloned() {
            space.update(cx, |space, cx| space.arrange(preset, window, cx));
            return;
        }
        let (root, task) = (self.model.read(cx).root().to_path_buf(), entered.task.clone());
        let asking = cx.background_executor().spawn({
            let task = task.clone();
            async move { atelier_core::space_file::arrange_on_open(&root, &task, preset) }
        });
        cx.spawn(async move |this, cx| {
            if let Err(why) = asking.await {
                let _ = this.update(cx, |workspace, cx| {
                    let said = format!("{task} not laid out for {}", preset.title());
                    workspace.note = Some(Note::Done { said, failed: Some(why.to_string()) });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// A task landed in a column, its file saying so: laid out as the column says, and its hooks
    /// run after it, whoever moved it (you, an agent, `atl`, a pull, an editor).
    pub fn entered(&mut self, entered: &Entered, window: &mut Window, cx: &mut Context<Self>) {
        // Told to its agents' next turns, once a move (seen again going where the move under way
        // goes, it is the same one).
        if !self.moves.get(&entered.task).is_some_and(|moving| moving.to == entered.status) {
            let (from, by_person) = (Some(entered.from.as_str()), entered.here);
            self.tell_news(cx, |news| news.moved(&entered.task, from, &entered.status, by_person));
        }
        self.lay_out_arrived(entered, window, cx);
        // Moved on: its last move's failure is no longer to retry, its output no longer shown, nor
        // said where it took the task back to.
        self.clear_stopped(&entered.task, window, cx);
        // Taken only when there is something to clear: a pull lands thousands of tasks.
        if let Some(checks) = self.model.read(cx).checks(&entered.task).filter(|checks| checks.back_in.is_some()) {
            let mut checks = checks.clone();
            checks.landed();
            self.model.update(cx, |model, cx| model.set_checks(&entered.task, checks, cx));
        }
        self.start_move(&entered.task, &entered.from, &entered.status, entered.here, window, cx);
    }

    /// ⌘↵: the hook that failed for the task on screen is retried.
    fn retry_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.current().task().cloned() else { return };
        if self.stopped.contains_key(&task) {
            self.retry_move(&task, window, cx);
        }
    }

    /// retry: the task moved again where the move put it, and its hooks go on from the one that
    /// failed (those before it ran: a push does not run twice), unasked for it, as you asked
    /// already.
    pub fn retry_move(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Stopped { moving, back, .. }) = self.clear_stopped(task, window, cx) else { return };
        let (column, at) = (moving.to.clone(), moving.at);
        if back.is_some() {
            self.model.update(cx, |model, cx| model.move_task_quietly(task, &column, cx));
        }
        self.change_checks(task, &column, |checks| checks.retrying(at), cx);
        self.moves.insert(task.clone(), moving);
        self.step_move(task, window, cx);
        cx.notify();
    }

    /// move anyway: the task put where the move put it before its hook failed, the rest of its
    /// hooks not run.
    pub fn move_anyway(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        // Only for a task the failure took back: one still where the move put it keeps it, to retry.
        if !self.stopped.get(task).is_some_and(|stopped| stopped.back.is_some()) {
            return;
        }
        let Some(Stopped { moving, .. }) = self.clear_stopped(task, window, cx) else { return };
        self.model.update(cx, |model, cx| model.move_task_quietly(task, &moving.to, cx));
        self.change_checks(
            task,
            &moving.to,
            |checks| {
                checks.landed();
            },
            cx,
        );
        self.note = Some(Note::Done { said: format!("{task} moved to {} anyway", moving.to), failed: None });
        cx.notify();
    }

    /// A stopped move let go, its output's tab with it: retried, moved anyway, or its task moved
    /// on.
    fn clear_stopped(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) -> Option<Stopped> {
        let stopped = self.stopped.remove(task)?;
        if let Some(space) = self.spaces.get(task).cloned() {
            space.update(cx, |space, cx| space.close_checks(window, cx));
        }
        cx.refresh_windows();
        Some(stopped)
    }

    /// A hook's output, in its task's space if it is open (else when it opens), beside its agent.
    fn show_check(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(stopped), Some(space)) = (self.stopped.get(task), self.spaces.get(task).cloned()) else { return };
        let hook = stopped.moving.hook().cloned();
        let (title, cmd) = hook.map(|hook| (hook.title().to_string(), hook.cmd)).unwrap_or_default();
        let ended = atelier_core::moving::ended_words(&stopped.ran);
        let output = stopped.ran.tail.clone();
        let back = stopped.back.as_ref().map(|back| format!(", so it went back to {back}")).unwrap_or_default();
        let message = format!(
            "The hook `{cmd}` failed ({ended}) when this task moved to {}{back}. Its output ends:\n\n{output}",
            stopped.moving.to
        );
        let column = stopped.moving.to.clone();
        let tab = space.update(cx, |space, cx| space.show_check(title, output, ended, message, window, cx));
        // Named to the agent's next turn: never stored, read from the tab (decisions.md §8).
        let place = format!("pane {} of your space, read_pane reads it", tab.0);
        self.tell_news(cx, |news| news.output(task, &column, &place));
    }

    /// What happened to a task, told to its agents' next turns (`core::news`).
    fn tell_news(&self, cx: &mut Context<Self>, tell: impl FnOnce(&mut atelier_core::news::News)) {
        let agents = self.model.read(cx).agents().clone();
        agents.update(cx, |agents, _| tell(agents.news()));
    }

    /// Whether a task's move is under way: its hooks prepared, asked about or running.
    #[cfg(test)]
    pub fn is_moving(&self, task: &TaskId) -> bool {
        self.moves.contains_key(task)
    }

    /// Every move a hook stopped, while it is.
    pub fn all_stopped(&self) -> impl Iterator<Item = (&TaskId, &Stopped)> {
        self.stopped.iter()
    }

    /// A move a hook stopped, while it is.
    pub fn stopped(&self, task: &TaskId) -> Option<&Stopped> {
        self.stopped.get(task)
    }

    /// The confirmation open, for tests.
    #[cfg(test)]
    pub fn confirming(&self) -> Option<&Entity<ConfirmHook>> {
        self.confirming.as_ref().map(|(_, view, _)| view)
    }

    /// Starts the hooks of a move written already: prepared off the UI thread (git, the disk:
    /// where the task works made first), then run one by one. One for a task already moving waits
    /// its turn.
    fn start_move(
        &mut self,
        task: &TaskId,
        from: &str,
        to: &str,
        yours: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Seen again going where the move under way goes: the same move, run once.
        if self.moves.get(task).is_some_and(|current| current.to == to) {
            return;
        }
        let vault = self.model.read(cx).vault();
        let Ok((board, summary)) = vault.find(task) else { return };
        let config = board.config().clone();
        self.move_ids += 1;
        let id = self.move_ids;
        let moving = Moving {
            id,
            board: board.name().to_string(),
            task: task.clone(),
            title: summary.title.clone().unwrap_or_else(|| task.to_string()),
            yours,
            from: from.to_string(),
            to: to.to_string(),
            from_board: config.on_status.iter().any(|(column, _)| column == to),
            prepared: None,
            trust: Default::default(),
            at: 0,
            confirmed: Default::default(),
            confirm: crate::prefs::boards(cx).confirm_hooks,
            waiting: false,
        };
        if self.moves.contains_key(task) {
            self.moves_next.insert(task.clone(), moving);
            return;
        }
        let run = hooks::Run {
            board: moving.board.clone(),
            task: task.clone(),
            status: to.to_string(),
            config,
            repos: summary.repos.clone(),
        };
        let (root, machine) = (self.model.read(cx).root().to_path_buf(), self.machine.clone());
        let handed = crate::shell::hook_env(cx);
        let preparing = cx.background_executor().spawn(async move {
            let trust = atelier_core::hook_trust::load(&root);
            let mut prepared = hooks::prepare(&root, &machine, &run);
            // `atl` in a hook is this app's and reaches it, as in its panes.
            if let Some(runner) = &mut prepared.runner {
                runner.env.extend(handed);
            }
            (prepared, trust)
        });
        self.moves.insert(task.clone(), moving);
        let task = task.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (prepared, trust) = preparing.await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                if let Some(why) = &prepared.trouble {
                    workspace.trouble = Some(why.clone().into());
                }
                let trust = trust.unwrap_or_else(|why| {
                    workspace.trouble = Some(atelier_core::hook_trust::unread(&why).into());
                    Default::default()
                });
                let Some(moving) = workspace.moves.get_mut(&task).filter(|moving| moving.id == id) else { return };
                moving.trust = trust;
                // Its checks, each waiting. A column without hooks leaves another column's as they
                // were; its own from an earlier arrival (a hook since taken out) say this one ran
                // none, or a failure no longer there would stay coral.
                let earlier_here =
                    workspace.model.read(cx).checks(&task).is_some_and(|checks| checks.column == moving.to);
                if !prepared.hooks.is_empty() || earlier_here {
                    let titles: Vec<String> = prepared.hooks.iter().map(|hook| hook.title().to_string()).collect();
                    let checks =
                        atelier_core::checks::Checks::started(&moving.to, std::time::SystemTime::now(), &titles);
                    workspace.model.update(cx, |model, cx| model.set_checks(&task, checks, cx));
                }
                let Some(moving) = workspace.moves.get_mut(&task) else { return };
                moving.prepared = Some(std::sync::Arc::new(prepared));
                workspace.step_move(&task, window, cx);
            });
        })
        .detach();
    }

    /// The next step of a task's move: its next hook run, asked about first unless trusted; with
    /// none left, done.
    fn step_move(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = self.moves.get(task) else { return };
        if moving.hook().is_none() {
            return self.finish_move(task, window, cx);
        }
        if moving.unasked() {
            return self.run_hook(task, window, cx);
        }
        // One confirmation at a time, never over a sheet or a dialog: its keys (⌘↵) are not a
        // hook's to take; nor in a vault not shown, asked once it is.
        if self.confirming.is_some() || self.holds_window() || self.behind_another(cx) {
            if let Some(moving) = self.moves.get_mut(task) {
                moving.waiting = true;
            }
            return;
        }
        self.ask(task, window, cx);
    }

    /// Asks about a task's next hook: run it (trusting it from now, if you say), or cancel.
    fn ask(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = self.moves.get_mut(task) else { return };
        moving.waiting = false;
        // A move made here is expecting the question; one an agent or a file made never takes
        // your keys mid-word (an Enter meant for a terminal): a click in it gives them.
        let yours = moving.yours;
        let view = cx.new(|cx| ConfirmHook::new(moving, cx));
        let asked = task.clone();
        let subscription = cx.subscribe_in(&view, window, move |workspace, _, choice: &HookChoice, window, cx| {
            workspace.confirming = None;
            workspace.show(window, cx);
            match *choice {
                HookChoice::Run { trust } => workspace.confirmed(&asked, trust, window, cx),
                HookChoice::Cancel => workspace.cancel_move(&asked, window, cx),
            }
            workspace.ask_waiting(window, cx);
            cx.notify();
        });
        if yours {
            window.focus(&view.focus_handle(cx), cx);
        }
        self.confirming = Some((task.clone(), view, subscription));
        cx.notify();
    }

    /// The window shows this vault: the first time, its place; again, the keyboard where it was
    /// (else on what its place shows, so its keys still reach it); and what waited to ask, asked.
    pub fn shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.ever_shown, true) {
            self.show(window, cx);
        } else {
            self.tell_spaces(true, cx);
            match self.keyboard.take().and_then(|keyboard| keyboard.upgrade()) {
                Some(keyboard) => window.focus(&keyboard, cx),
                None => self.focus_place(window, cx),
            }
        }
        self.ask_waiting(window, cx);
    }

    /// Another vault is shown in its place; `keyboard`, where the keyboard was, kept for its return.
    pub fn hidden(&mut self, keyboard: Option<FocusHandle>, cx: &mut App) {
        self.keyboard = keyboard.map(|keyboard| keyboard.downgrade());
        self.tell_spaces(false, cx);
    }

    /// Whether another vault is shown: what would ask here waits until this one is.
    fn behind_another(&self, cx: &App) -> bool {
        crate::vaults::is_hidden(self.model.read(cx).root(), cx)
    }

    /// Whether a sheet or a dialog holds the window.
    fn holds_window(&self) -> bool {
        self.sheet.is_some()
            || self.board_sheet.is_some()
            || self.delete_sheet.is_some()
            || self.add_vault.is_some()
            || self.remove_vault.is_some()
    }

    /// The next move waiting to ask, asked, once nothing holds the window.
    fn ask_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirming.is_some() || self.holds_window() || self.behind_another(cx) {
            return;
        }
        // Those trusted meanwhile run; the first still to ask, asks.
        let waiting: Vec<TaskId> =
            self.moves.iter().filter(|(_, moving)| moving.waiting).map(|(task, _)| task.clone()).collect();
        for task in waiting {
            let Some(moving) = self.moves.get_mut(&task) else { continue };
            if moving.unasked() {
                moving.waiting = false;
                self.run_hook(&task, window, cx);
            } else if self.confirming.is_none() {
                self.ask(&task, window, cx);
            }
        }
    }

    /// Run, said: the hook runs, and, trusted, is not asked about again (kept off the UI thread;
    /// trust that cannot be kept is said).
    fn confirmed(&mut self, task: &TaskId, trust: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = self.moves.get_mut(task) else { return };
        moving.confirmed.insert(moving.at);
        if trust && let Some(hook) = moving.hook().cloned() {
            let trusted = atelier_core::hook_trust::Trusted {
                board: moving.board.clone(),
                column: moving.to.clone(),
                cmd: hook.cmd,
            };
            // Every move under way trusts it from now, not only this one.
            for moving in self.moves.values_mut().chain(self.moves_next.values_mut()) {
                moving.trust.add(&trusted.board, &trusted.column, &trusted.cmd);
            }
            let root = self.model.read(cx).root().to_path_buf();
            let keeping =
                cx.background_executor().spawn(async move { atelier_core::hook_trust::trust(&root, &trusted) });
            cx.spawn(async move |this, cx| {
                if let Err(why) = keeping.await {
                    let _ = this.update(cx, |workspace, cx| {
                        workspace.trouble = Some(format!("not trusted for next time: {why}").into());
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        self.run_hook(task, window, cx);
    }

    /// Runs a task's next hook on a thread of its own (a hook may run for minutes, the background
    /// executor's threads are the disk's and git's); said in the status bar while it runs.
    fn run_hook(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = self.moves.get(task) else { return };
        let (Some(prepared), Some(hook)) = (moving.prepared.clone(), moving.hook().cloned()) else { return };
        let (at, count, column, id) = (moving.at, prepared.hooks.len(), moving.to.clone(), moving.id);
        let said = format!("{task} \u{b7} {} \u{b7} {} of {count}", hook.title(), at + 1);
        self.note = Some(Note::Done { said, failed: None });
        let now = std::time::SystemTime::now();
        self.change_checks(task, &column, |checks| checks.running(at, now), cx);
        cx.notify();
        let running = crate::own_thread::spawn("atelier-hooks", move || prepared.run_hook(at));
        let task = task.clone();
        cx.spawn_in(window, async move |this, cx| {
            let ran = running.await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                // Overtaken while it ran: what it says is not the move under way's.
                if !workspace.moves.get(&task).is_some_and(|moving| moving.id == id) {
                    return;
                }
                let stopped = atelier_core::moving::stopped_by(&hook, ran.clone());
                // As it ran: what it said, or, back with nothing, why it stopped.
                let ran = ran.filter(|ran| !ran.is_empty()).or_else(|| stopped.clone().map(|ran| vec![ran]));
                workspace.change_checks(&task, &column, |checks| checks.ran(at, &ran.unwrap_or_default()), cx);
                match stopped {
                    Some(ran) => workspace.stop_move(&task, ran, window, cx),
                    None => {
                        if let Some(moving) = workspace.moves.get_mut(&task) {
                            moving.at += 1;
                        }
                        workspace.step_move(&task, window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Every hook ran: said; then the task's next move, if one waits.
    fn finish_move(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = self.moves.remove(task) else { return };
        if moving.prepared.as_ref().is_some_and(|prepared| !prepared.hooks.is_empty()) {
            self.note = Some(Note::Done { said: format!("{task} \u{b7} {}'s hooks ran", moving.to), failed: None });
        }
        self.next_move(task, window, cx);
        cx.notify();
    }

    /// A hook failed: the task goes back where it came from (a second surgical write, setting
    /// nothing off), coral there, the rest of its hooks not run; said, until retried, moved anyway
    /// or moved on. Moved on since, it is left where the later move put it.
    fn stop_move(&mut self, task: &TaskId, ran: hooks::Ran, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = self.moves.remove(task) else { return };
        let back = {
            let vault = self.model.read(cx).vault();
            // A move seen since, waiting its turn, wins even before it shows.
            let moved_since = self.moves_next.contains_key(task);
            let found = vault.find(task).ok().filter(|(board, _)| board.name() == moving.board);
            found.and_then(|(board, summary)| {
                let now_in = (!moved_since).then(|| board.column_of(summary));
                atelier_core::moving::back_to(&moving.from, &moving.to, now_in, &board.config().columns)
                    .map(String::from)
            })
        };
        if let Some(back) = &back {
            self.model.update(cx, |model, cx| model.move_task_quietly(task, back, cx));
        }
        let title = moving.hook().map(|hook| hook.title().to_string()).unwrap_or_default();
        let said = match back {
            Some(_) => format!("{task} not moved to {}", moving.to),
            None => format!("{task} in {}", moving.to),
        };
        let failed = atelier_core::moving::failed_words(&title, &ran);
        self.note = Some(Note::Done { said, failed: Some(failed) });
        let went_back = back.clone();
        self.change_checks(
            task,
            &moving.to,
            |checks| {
                checks.stopped();
                if let Some(back) = &went_back {
                    checks.went_back(back);
                }
            },
            cx,
        );
        self.stopped.insert(task.clone(), Stopped { moving, ran, back });
        self.show_check(task, window, cx);
        self.next_move(task, window, cx);
        // Behind another vault, it is said in that vault's window: drawn again now.
        cx.refresh_windows();
        cx.notify();
    }

    /// Cancel, said of a hook: the rest do not run; the task stays where it moved.
    fn cancel_move(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = self.moves.remove(task) else { return };
        let said = format!("{task} \u{b7} the rest of {}'s hooks not run", moving.to);
        self.change_checks(task, &moving.to, |checks| checks.stopped(), cx);
        self.note = Some(Note::Done { said, failed: None });
        self.next_move(task, window, cx);
        cx.notify();
    }

    /// A task's checks of `column`, changed as its hooks run: shown on its card and its diff, kept.
    fn change_checks(
        &mut self,
        task: &TaskId,
        column: &str,
        change: impl FnOnce(&mut atelier_core::checks::Checks),
        cx: &mut Context<Self>,
    ) {
        let Some(mut checks) = self.model.read(cx).checks(task).filter(|checks| checks.column == column).cloned()
        else {
            return;
        };
        change(&mut checks);
        self.model.update(cx, |model, cx| model.set_checks(task, checks, cx));
    }

    /// A task's move that waited for the last, started: it has moved on since, so a failure of the
    /// last is no longer to retry.
    fn next_move(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(next) = self.moves_next.remove(task) {
            self.clear_stopped(task, window, cx);
            self.start_move(task, &next.from, &next.to, next.yours, window, cx);
        }
    }

    /// Answers what an agent asked of its task's space over the socket (decisions.md §10): the
    /// space found by its task, started off screen for `open_space` if it is not running.
    pub fn live(
        &mut self,
        request: atelier_core::protocol::Request,
        answer: crate::space_view::Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use atelier_core::protocol::{Code, Refusal, Reply, Request};
        let failed = |why: String| Err(Refusal::failed(why));
        let task = match &request {
            Request::Run { task, .. }
            | Request::WaitForExit { task, .. }
            | Request::ReadPane { task, .. }
            | Request::OpenPane { task, .. }
            | Request::ClosePane { task, .. }
            | Request::OpenFile { task, .. }
            | Request::Send { task, .. }
            | Request::OpenSpace { task } => task.clone(),
            Request::Ping | Request::Status { .. } | Request::Wrote { .. } => {
                return answer(Err(Refusal::new(Code::Unknown, "not a request of a task's space")));
            }
        };
        // Settings › Agents off: no pane opened or run in, for an agent whose tools predate it.
        let opens_panes =
            matches!(request, Request::Run { .. } | Request::OpenPane { .. } | Request::WaitForExit { .. });
        if opens_panes && !crate::prefs::agents(cx).open_panes {
            return answer(failed(atelier_core::settings::PANES_OFF.into()));
        }
        let space = self.spaces.get(&task).cloned();
        if let Request::OpenSpace { .. } = request {
            match space {
                Some(space) => answer(Ok(Reply::Said { text: space.read(cx).describe(cx) })),
                None if self.model.read(cx).vault().find(&task).is_err() => {
                    answer(failed(format!("there is no task `{task}` in this vault")))
                }
                // Started off screen; answered once its panes are there.
                None => {
                    self.opening.entry(task.clone()).or_default().push(answer);
                    self.start_space(task, window, cx);
                }
            }
            return;
        }
        let Some(space) = space else {
            // `atl send` is a person's or a hook's: no space, no agent to send to.
            let then =
                if let Request::Send { .. } = request { "so no agent is there" } else { "call open_space first" };
            return answer(failed(format!("the space of `{task}` is not open in Atelier: {then}")));
        };
        space.update(cx, |space, cx| match request {
            Request::Run { caller, pane, command, name, now, .. } => {
                let to_run = crate::space_view::ToRun { command, name, show_now: now };
                answer(space.run(caller, pane, to_run, window, cx))
            }
            Request::WaitForExit { pane, seconds, .. } => space.wait_for_exit(pane, seconds, answer, cx),
            Request::ReadPane { caller, pane, lines, .. } => answer(space.read_pane(caller, pane, lines, cx)),
            Request::OpenPane { caller, down, cwd, name, .. } => {
                answer(space.open_pane_beside(caller, down, cwd.map(PathBuf::from), name, window, cx))
            }
            Request::ClosePane { caller, pane, .. } => answer(space.close_pane_for(caller, pane, window, cx)),
            Request::OpenFile { caller, path, line, .. } => {
                let line = line.and_then(|line| u32::try_from(line).ok());
                answer(space.open_for(caller, PathBuf::from(path), line, window, cx))
            }
            Request::Send { text, .. } => answer(space.send_for(&text, cx)),
            Request::OpenSpace { .. } | Request::Ping | Request::Status { .. } | Request::Wrote { .. } => {
                unreachable!("answered above")
            }
        });
    }

    /// Opens a task's space.
    pub fn open_task(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Location::Space(task.clone()), window, cx);
    }

    /// Opens the space of a task named in a pane or a file (⌘-click its id): found as the pointer
    /// came, it may be gone by the click, which is then said, no space made for it.
    fn open_named(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).vault().find(task).is_ok() {
            self.open_task(task, window, cx);
        } else {
            self.note = Some(Note::Done { said: "not opened".into(), failed: Some(format!("{task} is gone")) });
            cx.notify();
        }
    }

    /// Opens a task's space with `pane` focused, now or once the space has started.
    pub fn open_task_at(&mut self, task: TaskId, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_task(&task, window, cx);
        match self.spaces.get(&task).cloned() {
            Some(space) => space.update(cx, |space, cx| space.focus_pane_at(pane, window, cx)),
            None => self.focus_on_start = Some((task, pane)),
        }
    }

    /// Opens a task's space on what search found in a pane: the pane focused, the place shown
    /// there; now, or once the space has started.
    fn open_task_found(
        &mut self,
        task: TaskId,
        pane: PaneId,
        phrase: String,
        nth: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_task(&task, window, cx);
        match self.spaces.get(&task).cloned() {
            Some(space) => space.update(cx, |space, cx| space.show_found_in(pane, &phrase, nth, window, cx)),
            None => self.find_on_start = Some((task, pane, phrase, nth)),
        }
    }

    /// The done timeline, when it has been shown.
    pub fn timeline(&self) -> Option<&Entity<crate::timeline::TimelineView>> {
        self.timeline.as_ref().map(|(timeline, _)| timeline)
    }

    /// The command Done timeline: the done timeline of the board shown, or of the task's.
    fn open_timeline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let board = match self.current() {
            Location::Board(board)
            | Location::BoardFile(board)
            | Location::Done(board)
            | Location::ReposFile(board) => Some(board.clone()),
            Location::Space(task) => self.model.read(cx).vault().board_of(task).map(String::from),
        };
        if let Some(board) = board {
            self.go(Location::Done(board), window, cx);
        }
    }

    /// Opens a board.
    pub fn open_board(&mut self, board: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).vault().board(board).is_some() {
            self.go(Location::Board(board.to_string()), window, cx);
        }
    }

    /// The board at `index` in sidebar order (⌘1 to ⌘9), if there is one.
    /// ⌥⌘↑ and ⌥⌘↓ on a board: the board above or below it in the sidebar.
    fn open_beside(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Location::Board(current) = self.current().clone() else { return };
        let vault = self.model.read(cx).vault();
        let boards: Vec<&str> = vault.boards().map(|board| board.name()).collect();
        if let Some(at) = board_beside(&boards, &current, down) {
            self.open_nth(at, window, cx);
        }
    }

    fn open_nth(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let board = self.model.read(cx).vault().boards().nth(index).map(|board| board.name().to_string());
        if let Some(board) = board {
            self.open_board(&board, window, cx);
        }
    }

    fn go(&mut self, place: Location, window: &mut Window, cx: &mut Context<Self>) {
        // A sheet holds the window, as on the Mac, until it closes.
        if self.current() == &place || self.sheet.is_some() {
            return;
        }
        self.history.go(place);
        self.show(window, cx);
        self.save_location(cx);
    }

    /// ⌘↑: up a level, to the board of where the window is (a task's space, a board's file,
    /// repos.yml); on a board, where it is.
    fn go_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let board = match self.current() {
            Location::Space(task) => self.model.read(cx).vault().board_of(task).map(String::from),
            Location::BoardFile(board) | Location::ReposFile(board) | Location::Done(board) => Some(board.clone()),
            Location::Board(_) => None,
        };
        if let Some(board) = board {
            self.go(Location::Board(board), window, cx);
        }
    }

    /// ⌘[ and ⌘]: back or forward to the nearest place still there.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.is_some() {
            return;
        }
        let vault = self.model.read(cx).vault();
        let exists = |place: &Location| match place {
            Location::Board(board)
            | Location::BoardFile(board)
            | Location::Done(board)
            | Location::ReposFile(board) => vault.board(board).is_some(),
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
    /// What the last delete came to, for the status bar.
    pub fn note(&self) -> Option<&Note> {
        self.note.as_ref()
    }

    /// A pass keeping task folders light (`docs/plans/light-task-folders.md`): each done task's
    /// copies, unless it is busy, go once its work has landed; what it freed is said in the status
    /// bar. Git and the disk off the UI thread, one task at a time.
    fn lighten_copies(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let done = lighten::done_tasks(self.model.read(cx).vault(), |task| self.busy(task));
        let work = self.machine.work.clone();
        cx.spawn(async move |this, cx| {
            let mut report = lighten::Report::default();
            for (board, task) in done {
                // Claimed here, where spaces open and moves start, so one that starts after waits
                // for its copies to have gone and makes them again; busy or moved back since the
                // pass began, left.
                let claimed = this.update(cx, |workspace, cx| {
                    let done = lighten::is_done(workspace.model.read(cx).vault(), &board, &task);
                    (done && !workspace.busy(&task)).then(|| lighten::claim(&work, &task)).flatten()
                });
                let claim = match claimed {
                    Ok(Some(claim)) => claim,
                    Ok(None) => continue,
                    Err(_) => return,
                };
                let lightening = cx.background_executor().spawn({
                    let (work, task) = (work.clone(), task.clone());
                    async move {
                        let outcomes = lighten::lighten_task(&work, &board, &task);
                        drop(claim);
                        outcomes
                    }
                });
                report.add(&task, &lightening.await);
            }
            if let Some((said, failed)) = report.said() {
                let _ = this.update(cx, |workspace, cx| {
                    workspace.note = Some(Note::Done { said, failed });
                    cx.notify();
                });
            }
        })
    }

    /// Whether `task`'s copies are in use: its space open or starting, its move's hooks running,
    /// waiting, asked about or stopped, its folder following it to another board.
    fn busy(&self, task: &TaskId) -> bool {
        let spaces = self.spaces.contains_key(task) || self.starting.contains(task) || self.opening.contains_key(task);
        let moves =
            self.moves.contains_key(task) || self.moves_next.contains_key(task) || self.stopped.contains_key(task);
        let asked = self.confirming.as_ref().is_some_and(|(asked, _, _)| asked == task);
        spaces || moves || asked || self.following.contains_key(task)
    }

    /// Deletes a task (⌘⌫, its menu): what goes and what stays is planned off the UI thread;
    /// with agents live in it, the dialog asks first (`atelier-task-delete`).
    pub fn delete_task(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.plan_delete(task, false, window, cx);
    }

    fn plan_delete(&mut self, task: &TaskId, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        let vault = self.model.read(cx).vault();
        let Some(board) = vault.board_of(task).map(String::from) else { return };
        let relative = task_path(&board, task);
        let root = self.model.read(cx).root().to_path_buf();
        let (work, task) = (self.machine.work.clone(), task.clone());
        let planning = cx.background_executor().spawn({
            let (relative, task) = (relative.clone(), task.clone());
            async move { delete::plan(root.join(&relative), delete::facts(&root, &work, &board, &task)) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let plan = planning.await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                let agents = workspace.model.read(cx).agents().read(cx).agents();
                let live = (delete::agents_named(&agents.in_task(&task)), agents.of_task(&task).working > 0);
                match live {
                    (Some(named), working) if !asked => workspace.ask_to_delete(task, named, working, plan, window, cx),
                    _ => workspace.trash_task(task, relative, plan, cx),
                }
            });
        })
        .detach();
    }

    /// Opens the dialog that names the agents a delete would stop; deleting from it trashes the
    /// task as planned.
    fn ask_to_delete(
        &mut self,
        task: TaskId,
        agents: String,
        working: bool,
        plan: delete::Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.delete_sheet.is_some() {
            return;
        }
        let sheet = cx.new(|cx| DeleteSheet::new(task.clone(), agents, working, &plan, cx));
        let relative = self.model.read(cx).vault().board_of(&task).map(|board| task_path(board, &task));
        let subscription = cx.subscribe_in(&sheet, window, move |workspace, _, choice: &DeleteChoice, window, cx| {
            workspace.delete_sheet = None;
            workspace.show(window, cx);
            workspace.ask_waiting(window, cx);
            if let (DeleteChoice::Delete, Some(relative)) = (choice, relative.clone()) {
                workspace.trash_task(task.clone(), relative, plan.clone(), cx);
            }
            cx.notify();
        });
        window.focus(&sheet.focus_handle(cx), cx);
        self.delete_sheet = Some((sheet, subscription));
        cx.notify();
    }

    /// Sends a task to the Trash as planned: its file first, off the UI thread; once it is there,
    /// the task leaves the board and its space goes, ending its programs; then its layout and its
    /// log follow it. A refusal leaves everything as it was, and says so with retry.
    fn trash_task(&mut self, task: TaskId, relative: PathBuf, plan: delete::Plan, cx: &mut Context<Self>) {
        let trash = crate::trash::call(cx);
        let first = cx.background_executor().spawn({
            let trash = trash.clone();
            async move {
                let sent = delete::run(plan.file(), |path| trash(path));
                (plan, sent)
            }
        });
        cx.spawn(async move |this, cx| {
            let (plan, sent) = first.await;
            let rest = this.update(cx, |workspace, cx| {
                if let Err(failed) = sent {
                    let why = delete::why(&failed.error);
                    workspace.note = Some(Note::DeleteFailed { task, file: plan.file_name(), why });
                    cx.notify();
                    return None;
                }
                // Gone: off the board in this frame, and its space with its programs.
                workspace.model.update(cx, |model, cx| model.removed(relative, cx));
                // What its code brought goes with it (its file to the Trash, below).
                if let Some(code) = crate::vaults::code(workspace.model.read(cx).root(), cx) {
                    code.update(cx, |code, cx| code.forget(&task, cx));
                }
                let rest = plan.rest().to_vec();
                // What its shell panes showed goes for good, not to the Trash: it may hold secrets.
                let histories = cx.try_global::<crate::space_view::Histories>().map(|histories| {
                    atelier_core::histories::dir(&histories.0, workspace.model.read(cx).root(), &task)
                });
                let branch = task.branch();
                Some(cx.background_executor().spawn(async move {
                    let forgot = histories.map_or(Ok(()), |dir| atelier_core::histories::forget(&dir));
                    let sent = delete::run(&rest, |path| trash(path));
                    // Its folder gone, its branches with it (David: everything goes); with its
                    // folder still there, they are checked out in it: left.
                    let unbranched = sent.is_ok().then(|| delete::drop_branches(&plan.facts.branches, &branch).err());
                    (sent, unbranched.flatten(), forgot, plan)
                }))
            });
            let Ok(Some(rest)) = rest else { return };
            let (sent, unbranched, forgot, plan) = rest.await;
            let _ = this.update(cx, |workspace, cx| {
                let stayed = sent.as_ref().err().map(|failed| (failed.path.as_path(), delete::why(&failed.error)));
                let (said, failed) = plan.said(stayed, unbranched, std::env::home_dir().as_deref());
                let failed = failed.or_else(|| forgot.err().map(|e| format!("its pane history stayed: {e}")));
                workspace.note = Some(Note::Done { said, failed });
                cx.notify();
            });
        })
        .detach();
    }

    /// Moves a task to `board` from here (dropped on it in the sidebar): checked against the vault
    /// at once, its file written off the UI thread and on screen as soon as it is; its folder and
    /// its space then follow it as for a move made any other way (`board_moved`). Said in the
    /// status bar; one that cannot be, why, nothing moved. No column's hooks run: going to another
    /// board files a task, it does not move its work on.
    pub fn move_to_board(&mut self, task: &TaskId, board: &str, cx: &mut Context<Self>) {
        let root = self.model.read(cx).root().to_path_buf();
        let checked = ops::check_board_move(&root, self.model.read(cx).vault(), task.as_str(), board, None);
        let not_moved =
            |task: &TaskId, why: String| Note::Done { said: format!("{task} not moved"), failed: Some(why) };
        let planned = match checked {
            Ok(planned) => planned,
            Err(why) => {
                self.note = Some(not_moved(task, why.to_string()));
                return cx.notify();
            }
        };
        // Started by the move with no assignee (a board whose first column is one), yours.
        let you = self.model.read(cx).you().clone();
        let writing = cx.background_executor().spawn(async move {
            let me = |task: &atelier_core::task::Task| you.of(&planned.to, &planned.id, task);
            ops::write_board_move(&planned, &[], &me)
        });
        let task = task.clone();
        cx.spawn(async move |this, cx| {
            let written = writing.await;
            let _ = this.update(cx, |workspace, cx| {
                workspace.note = Some(match written {
                    Ok(moved) => {
                        let said = format!("{task} moved to {}", moved.to);
                        workspace.model.update(cx, |model, cx| model.changed(moved.changes, cx));
                        let unknown = moved.assigned == atelier_core::you::Assigned::Unknown;
                        Note::Done { said, failed: unknown.then(|| atelier_core::you::UNKNOWN.to_string()) }
                    }
                    Err(why) => not_moved(&task, why.to_string()),
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// A task went to another board (dropped on it here, `atl`, an agent, Finder, a pull): its open
    /// space told, keeping its programs; its folder and saved space follow off the UI thread, one
    /// move of a task after another; what could not follow, said.
    fn board_moved(&mut self, moved: &BoardMoved, cx: &mut Context<Self>) {
        let (root, work) = (self.model.read(cx).root().to_path_buf(), self.machine.work.clone());
        let BoardMoved { task, from, to } = moved.clone();
        if let Some(space) = self.spaces.get(&task).cloned() {
            space.update(cx, |space, _| space.set_board(&root, &work, &from, &to));
        }
        let before = self.following.remove(&task);
        let following = cx.spawn({
            let task = task.clone();
            async move |this, cx| {
                if let Some(before) = before {
                    before.await;
                }
                let follow = cx.background_executor().spawn({
                    let (task, from, to) = (task.clone(), from, to.clone());
                    async move { ops::follow_folder(&root, &work, &from, &to, &task) }
                });
                let followed = follow.await;
                let _ = this.update(cx, |workspace, cx| {
                    if let Err(why) = followed {
                        workspace.note = Some(Note::Done { said: format!("{task} moved to {to}"), failed: Some(why) });
                        cx.notify();
                    }
                });
            }
        });
        self.following.insert(task, following);
    }

    /// Renames board `from` to `to` (`docs/plans/board-menu.md`): its folder, its tasks' copies, the
    /// hooks trusted on it, off the UI thread; then on screen at once, you with it, its open spaces
    /// told. Said in the status bar; one that could not be, why, nothing changed.
    pub fn rename_board(&mut self, from: String, to: String, window: &mut Window, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        let (root, work) = (self.model.read(cx).root().to_path_buf(), self.machine.work.clone());
        let vault = self.model.read(cx).vault().clone();
        let renaming = cx.background_executor().spawn({
            let (from, to) = (from.clone(), to.clone());
            async move {
                let changes = ops::rename_board(&root, &vault, &from, &to).map_err(|e| e.to_string())?;
                // The board renamed, what is left to follow it: said, never undone.
                let copies = atelier_core::task_folder::move_board(&work, &from, &to)
                    .err()
                    .map(|why| format!("its tasks' folders stayed: {why}"));
                let trust = atelier_core::hook_trust::rename_board(&root, &from, &to)
                    .err()
                    .map(|why| format!("the hooks you trusted on it are asked about again: {why}"));
                Ok::<_, String>((changes, copies.or(trust)))
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let renamed = renaming.await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                let said = format!("board {from} renamed {to}");
                workspace.note = Some(match renamed {
                    Err(why) => Note::Done { said: format!("board {from} not renamed"), failed: Some(why) },
                    Ok((changes, failed)) => {
                        workspace.model.update(cx, |model, cx| model.changed(changes, cx));
                        workspace.history.rename_board(&from, &to);
                        // Its open spaces: what their programs are told of where the task is.
                        let root = workspace.model.read(cx).root().to_path_buf();
                        let ids: Vec<TaskId> = workspace
                            .model
                            .read(cx)
                            .vault()
                            .board(&to)
                            .map(|board| board.tasks().map(|task| task.id.clone()).collect())
                            .unwrap_or_default();
                        for id in ids {
                            if let Some(space) = workspace.spaces.get(&id).cloned() {
                                let work = workspace.machine.work.clone();
                                space.update(cx, |space, _| space.set_board(&root, &work, &from, &to));
                            }
                        }
                        workspace.show(window, cx);
                        workspace.save_location(cx);
                        Note::Done { said, failed }
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Deletes board `board` (`docs/plans/board-menu.md`): everything goes, asked first.
    pub fn delete_board(&mut self, board: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.model.read(cx).vault().board(board) else { return };
        let tasks: Vec<TaskId> = found.tasks().map(|task| task.id.clone()).collect();
        let (root, work, name) =
            (self.model.read(cx).root().to_path_buf(), self.machine.work.clone(), board.to_string());
        let planning = cx.background_executor().spawn(async move { delete::board_plan(&root, &work, &name, &tasks) });
        cx.spawn_in(window, async move |this, cx| {
            let plan = planning.await;
            let _ = this.update_in(cx, |workspace, window, cx| match plan.tasks.is_empty() {
                // Nothing on it to lose, and in the Trash anyway: no need to ask.
                true => workspace.trash_board(plan, window, cx),
                false => workspace.ask_to_delete_board(plan, window, cx),
            });
        })
        .detach();
    }

    /// The dialog for a board with tasks: what goes with it, the agents it stops.
    fn ask_to_delete_board(&mut self, plan: delete::BoardPlan, window: &mut Window, cx: &mut Context<Self>) {
        if self.delete_sheet.is_some() {
            return;
        }
        let agents = self.model.read(cx).agents().read(cx).agents();
        let harnesses: Vec<Option<&str>> = plan.tasks.iter().flat_map(|(task, _)| agents.in_task(task)).collect();
        let working = plan.tasks.iter().any(|(task, _)| agents.of_task(task).working > 0);
        let named = delete::agents_named(&harnesses).map(|named| (named, working));
        let sheet = cx.new(|cx| DeleteSheet::for_board(named, &plan, cx));
        let subscription = cx.subscribe_in(&sheet, window, move |workspace, _, choice: &DeleteChoice, window, cx| {
            workspace.delete_sheet = None;
            workspace.show(window, cx);
            if *choice == DeleteChoice::Delete {
                workspace.trash_board(plan.clone(), window, cx);
            }
            cx.notify();
        });
        window.focus(&sheet.focus_handle(cx), cx);
        self.delete_sheet = Some((sheet, subscription));
        cx.notify();
    }

    /// Sends a board to the Trash as planned: its folder first, off the UI thread; once it is
    /// there, its tasks leave and their spaces go, ending their programs, and you go to another
    /// board; then each task's state, folder and branch follow. A refusal leaves everything as it
    /// was, and says why.
    fn trash_board(&mut self, plan: delete::BoardPlan, window: &mut Window, cx: &mut Context<Self>) {
        let trash = crate::trash::call(cx);
        let first = cx.background_executor().spawn({
            let trash = trash.clone();
            async move {
                let sent = delete::run(std::slice::from_ref(&plan.folder), |path| trash(path));
                (plan, sent)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let (plan, sent) = first.await;
            let rest = this.update_in(cx, |workspace, window, cx| {
                if let Err(failed) = sent {
                    let said = format!("board {} not deleted", plan.board);
                    workspace.note = Some(Note::Done { said, failed: Some(delete::why(&failed.error)) });
                    cx.notify();
                    return None;
                }
                // Gone: its tasks off it in this frame, and their spaces with their programs.
                for (task, _) in &plan.tasks {
                    workspace.model.update(cx, |model, cx| model.removed(task_path(&plan.board, task), cx));
                }
                let folder = atelier_core::vault::Change::Removed { path: Path::new("boards").join(&plan.board) };
                workspace.model.update(cx, |model, cx| model.changed(vec![folder], cx));
                // Where you were was on it: another board, the first.
                let on_it = match workspace.current() {
                    Location::Board(board)
                    | Location::BoardFile(board)
                    | Location::Done(board)
                    | Location::ReposFile(board) => *board == plan.board,
                    Location::Space(task) => plan.tasks.iter().any(|(gone, _)| gone == task),
                };
                if on_it {
                    workspace.open_nth(0, window, cx);
                }
                // What their shell panes showed goes for good, not to the Trash: it may hold secrets.
                let histories: Vec<PathBuf> = cx
                    .try_global::<crate::space_view::Histories>()
                    .map(|histories| {
                        let root = workspace.model.read(cx).root();
                        plan.tasks
                            .iter()
                            .map(|(task, _)| atelier_core::histories::dir(&histories.0, root, task))
                            .collect()
                    })
                    .unwrap_or_default();
                let root = workspace.model.read(cx).root().to_path_buf();
                Some(cx.background_executor().spawn(async move {
                    let forgot = histories.iter().find_map(|dir| atelier_core::histories::forget(dir).err());
                    // The hooks trusted on it go with it: a new board of its name is asked again.
                    let untrusted = atelier_core::hook_trust::forget_board(&root, &plan.board).err();
                    let sent = delete::run(&plan.rest(), |path| trash(path));
                    // Their folders gone, their branches with them (David: everything goes).
                    let unbranched = sent.is_ok().then(|| {
                        plan.tasks.iter().find_map(|(task, task_plan)| {
                            delete::drop_branches(&task_plan.facts.branches, &task.branch()).err()
                        })
                    });
                    (sent, unbranched.flatten(), forgot, untrusted, plan)
                }))
            });
            let Ok(Some(rest)) = rest else { return };
            let (sent, unbranched, forgot, untrusted, plan) = rest.await;
            let _ = this.update(cx, |workspace, cx| {
                let failed = sent
                    .err()
                    .map(|failed| format!("{} stayed: {}", failed.path.display(), delete::why(&failed.error)))
                    .or(unbranched.map(|why| format!("a branch stayed: {why}")))
                    .or(forgot.map(|e| format!("a pane history stayed: {e}")))
                    .or(untrusted.map(|e| format!("the hooks trusted on it stayed trusted: {e}")));
                workspace.note = Some(Note::Done { said: plan.done(), failed });
                cx.notify();
            });
        })
        .detach();
    }

    /// The board shown, as it is now: what a column's rename or delete works from.
    fn board_shown(&self, cx: &App) -> Option<atelier_core::vault::Board> {
        let name = self.board.read(cx).board()?;
        self.model.read(cx).vault().board(name).cloned()
    }

    /// A column renamed on the board: written off the UI thread (its tasks' `status:` lines, then
    /// `board.yml`) and said in the status bar. One that could not be is said in coral, and the
    /// column says its old name again.
    fn rename_column(&mut self, event: &RenameColumn, cx: &mut Context<Self>) {
        let Some(board) = self.board_shown(cx) else { return };
        let root = self.model.read(cx).root().to_path_buf();
        let defaults = self.machine.hook_defaults.clone();
        let (from, to) = (event.from.clone(), event.to.clone());
        let writing = cx.background_executor().spawn({
            let (from, to) = (from.clone(), to.clone());
            async move {
                // This Mac's hooks are keyed by a column's name, for every board, so they keep the
                // old one: said, not changed, when they ran for this column and now will not.
                // Theirs when the column's hooks differ with them: a board naming the column (even
                // `[]`) overrides them, so they never ran for it.
                let defaults = atelier_core::hooks::load_defaults(&defaults).ok().flatten();
                let config = board.config();
                let left = atelier_core::hooks::hooks_for(config, defaults.as_ref(), &from)
                    != atelier_core::hooks::hooks_for(config, None, &from);
                (ops::rename_column(&root, &board, &from, &to), left)
            }
        });
        cx.spawn(async move |this, cx| {
            let (written, left) = writing.await;
            let _ = this.update(cx, |workspace, cx| {
                workspace.note = Some(match written {
                    Ok(count) => {
                        let mut said = renamed_words(&from, &to, count);
                        if left {
                            said.push_str(&format!(" \u{b7} this Mac's {from} hooks no longer run for it"));
                        }
                        Note::Done { said, failed: None }
                    }
                    Err(why) => {
                        workspace.board.update(cx, |board, cx| board.rename_failed(cx));
                        Note::Done { said: format!("{from} kept its name"), failed: Some(why.to_string()) }
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Edit board.yml (a column's menu, the command palette): the board's file in Atelier's editor,
    /// the board shown's, or in a space its task's, as a tab in the pane you are in (as Edit
    /// repos.yml); else the window shows it, as opening a task shows its space. A board on the
    /// defaults gets its file written first, off the UI thread; one that cannot be is said.
    fn edit_board_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.board_shown(cx) else { return };
        let root = self.model.read(cx).root().to_path_buf();
        let name = board.name().to_string();
        let writing = cx.background_executor().spawn(async move { ops::board_file_to_edit(&root, &board) });
        cx.spawn_in(window, async move |this, cx| {
            let written = writing.await;
            let _ = this.update_in(cx, |workspace, window, cx| match written {
                Ok(path) => workspace.show_vault_file(path, Location::BoardFile(name), window, cx),
                Err(why) => {
                    workspace.note =
                        Some(Note::Done { said: "board.yml not opened".into(), failed: Some(why.to_string()) });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// An empty column deleted on the board: written off the UI thread, its hooks with it, and said.
    fn delete_column(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(board) = self.board_shown(cx) else { return };
        let root = self.model.read(cx).root().to_path_buf();
        let hooks = atelier_core::hooks::hooks_for(board.config(), None, name).len();
        let name = name.to_string();
        let writing = cx.background_executor().spawn({
            let name = name.clone();
            async move { ops::delete_column(&root, &board, &name) }
        });
        cx.spawn(async move |this, cx| {
            let written = writing.await;
            let _ = this.update(cx, |workspace, cx| {
                workspace.note = Some(match written {
                    Ok(()) => Note::Done { said: deleted_words(&name, hooks), failed: None },
                    Err(why) => Note::Done { said: format!("{name} stays"), failed: Some(why.to_string()) },
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Layout for tasks here: the column's layout written to `board.yml` off the UI thread, and said;
    /// one that could not be, said in coral.
    pub fn set_layout(&mut self, event: &crate::board::SetLayout, cx: &mut Context<Self>) {
        let Some(board) = self.board_shown(cx) else { return };
        let root = self.model.read(cx).root().to_path_buf();
        let (column, layout) = (event.column.clone(), event.layout);
        let writing = cx.background_executor().spawn({
            let column = column.clone();
            async move { ops::set_layout(&root, &board, &column, layout) }
        });
        cx.spawn(async move |this, cx| {
            let written = writing.await;
            let _ = this.update(cx, |workspace, cx| {
                let words = layout.map_or("none", |layout| layout.title());
                workspace.note = Some(match written {
                    Ok(()) => Note::Done { said: format!("tasks landing in {column}: {words}"), failed: None },
                    Err(why) => Note::Done { said: format!("{column}'s layout kept"), failed: Some(why.to_string()) },
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// A vault file to edit (repos.yml, a board.yml) shown: in a space, a tab in the pane you are in,
    /// beside your work (David); else the window goes to `place`, which shows it.
    fn show_vault_file(&mut self, path: PathBuf, place: Location, window: &mut Window, cx: &mut Context<Self>) {
        match self.current().task().and_then(|task| self.space(task).cloned()) {
            Some(space) => space.update(cx, |space, cx| space.open_file_tab(path, window, cx)),
            None => self.go(place, window, cx),
        }
    }

    /// Edit repos.yml, from the command palette: the vault's `repos.yml` in Atelier's own editor,
    /// as a tab in the pane you are in when in a space, else in the window, the board behind it; made first (off the UI thread) when it is
    /// not there, saying how a setup is written. One that cannot be made is said.
    fn edit_repos_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.board.read(cx).board().map(String::from) else { return };
        let root = self.model.read(cx).root().to_path_buf();
        let making = cx.background_executor().spawn(async move { atelier_core::repos_file::file_to_edit(&root) });
        cx.spawn_in(window, async move |this, cx| {
            let made = making.await;
            let _ = this.update_in(cx, |workspace, window, cx| match made {
                Ok(path) => workspace.show_vault_file(path, Location::ReposFile(board), window, cx),
                Err(why) => {
                    workspace.note = Some(Note::Done { said: "repos.yml not opened".into(), failed: Some(why) });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// ⌘W on the vault's `repos.yml`, saved or let go: closed, and back where you came from.
    fn close_repos_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Location::ReposFile(board) = self.current().clone() else { return };
        self.repos_file = None;
        self.step(false, window, cx);
        if self.current() == &Location::ReposFile(board.clone()) {
            self.go(Location::Board(board), window, cx);
        }
    }

    /// ⌘W on a board's file, saved or let go: closed, and back where you came from, as ⌘[ goes
    /// (so ⌘] opens it again); its board when nothing is behind it.
    fn close_board_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Location::BoardFile(board) = self.current().clone() else { return };
        self.board_files.remove(&board);
        self.step(false, window, cx);
        if self.current() == &Location::BoardFile(board.clone()) {
            self.go(Location::Board(board), window, cx);
        }
    }

    /// Tries the delete that failed again (the status bar's retry).
    pub fn retry_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Asked already, if it had to be.
        if let Some(Note::DeleteFailed { task, .. }) = self.note.take() {
            self.plan_delete(&task, true, window, cx);
        }
    }

    /// A task is gone: its space goes with it, ending its programs and so its agents; nothing of
    /// it is kept. (Only unreadable, it keeps them: see `TaskRemoved`.)
    fn forget_task(&mut self, task: &TaskId, cx: &mut Context<Self>) {
        self.spaces.remove(task);
        self.starting.remove(task);
        self.folders.remove(task);
        self.following.remove(task);
        self.moves.remove(task);
        self.moves_next.remove(task);
        self.stopped.remove(task);
        if self.confirming.as_ref().is_some_and(|(asked, _, _)| asked == task) {
            self.confirming = None;
        }
        // Agents waiting for its space hear it is gone.
        for answer in self.opening.remove(task).unwrap_or_default() {
            answer(Err(atelier_core::protocol::Refusal::failed(format!("task {task} was deleted"))));
        }
        if self.rang.remove(task) {
            self.board.update(cx, |board, cx| board.set_rang(self.rang.clone(), cx));
        }
        cx.notify();
    }

    fn leave_if_gone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.current().task().cloned() else { return };
        if self.model.read(cx).vault().find(&task).is_err() {
            let board = self.board.read(cx).board().map(String::from).unwrap_or_default();
            self.history.go(Location::Board(board));
            self.show(window, cx);
            self.save_location(cx);
        }
    }

    /// Shows where the window is: the board, or a space (started if it has not been).
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A delete done is said until you go elsewhere; one that failed stays, with retry.
        if matches!(self.note, Some(Note::Done { .. })) {
            self.note = None;
        }
        match self.current().clone() {
            Location::Board(board) => {
                self.board.update(cx, |view, cx| view.open(&board, cx));
                window.focus(&self.board.focus_handle(cx), cx);
            }
            Location::Done(board) => {
                self.board.update(cx, |view, cx| view.open(&board, cx));
                let timeline = match &self.timeline {
                    Some((timeline, _)) => timeline.clone(),
                    None => {
                        let model = self.model.clone();
                        let timeline =
                            cx.new(|cx| crate::timeline::TimelineView::new(model, board.clone(), window, cx));
                        let opening = cx.subscribe_in(&timeline, window, |workspace, _, event, window, cx| {
                            let crate::timeline::TimelineEvent::Open(task) = event;
                            workspace.open_task(task, window, cx);
                        });
                        self.timeline = Some((timeline.clone(), opening));
                        timeline
                    }
                };
                timeline.update(cx, |timeline, cx| timeline.show_board(&board, cx));
            }
            Location::ReposFile(board) => {
                self.board.update(cx, |view, cx| view.open(&board, cx));
                let path = self.model.read(cx).root().join(atelier_core::repos_file::FILE);
                let name = atelier_core::repos_file::FILE;
                self.repos_file
                    .get_or_insert_with(|| cx.new(|cx| ReaderView::new(path, name.into(), None, None, window, cx)));
            }
            Location::BoardFile(board) => {
                self.board.update(cx, |view, cx| view.open(&board, cx));
                let path = self.model.read(cx).root().join(atelier_core::vault::config_path(&board));
                self.board_files
                    .entry(board)
                    .or_insert_with(|| cx.new(|cx| ReaderView::new(path, "board.yml".into(), None, None, window, cx)));
            }
            Location::Space(task) => {
                self.remember(&task, cx);
                // Seen: its bell is said no more.
                if self.rang.remove(&task) {
                    self.board.update(cx, |board, cx| board.set_rang(self.rang.clone(), cx));
                }
                // The board behind a space is its board, for the sidebar and for back.
                let board = self.model.read(cx).vault().board_of(&task).map(String::from);
                if let Some(board) = board {
                    self.board.update(cx, |view, cx| view.open(&board, cx));
                }
                // Not started yet, it takes the keyboard once its panes are.
                if !self.spaces.contains_key(&task) {
                    self.start_space(task, window, cx);
                }
            }
        }
        let visible = !self.behind_another(cx);
        self.tell_spaces(visible, cx);
        self.focus_place(window, cx);
        self.look(window, cx);
        cx.notify();
    }

    /// How `task`'s diff pane reads its changes: its repos from its file each time (one added
    /// since shows), then each worktree's diff, off the UI thread; read again as the code moves.
    fn diff_source(&self, task: &TaskId, cx: &App) -> Option<crate::space_view::DiffSource> {
        let (board, _) = self.model.read(cx).vault().find(task).ok()?;
        let root = self.model.read(cx).root().to_path_buf();
        let (board, machine) = (board.name().to_string(), self.machine.clone());
        let code = crate::vaults::code(&root, cx);
        let load: crate::diff_pane::Load = std::sync::Arc::new({
            let task = task.clone();
            move |boards| {
                let file = atelier_core::task::Task::load(&root.join(task_path(&board, &task))).ok();
                let repos: Vec<String> =
                    file.as_ref().map(|file| file.repos().into_iter().map(String::from).collect()).unwrap_or_default();
                load_diff(&root, &machine, &board, &task, &repos, boards)
            }
        });
        let (vault, task) = (self.model.read(cx).root().to_path_buf(), task.clone());
        Some(crate::space_view::DiffSource { load, code, vault, task })
    }

    /// Starts a task's space: its saved layout read off the UI thread, then its panes.
    fn start_space(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.starting.insert(task.clone()) {
            return;
        }
        let root = self.model.read(cx).root().to_path_buf();
        let vault = self.model.read(cx).vault();
        let board = vault.board_of(&task).unwrap_or_default().to_string();
        let repos = vault.find(&task).map(|(_, summary)| summary.repos.clone()).unwrap_or_default();
        let machine = self.machine.clone();
        let kept = cx.try_global::<crate::space_view::Histories>().map(|histories| histories.0.clone());
        // Git and the disk, off the UI thread: the task folder first, so the space's shells open
        // where they work; then what its shell panes showed when Atelier last quit.
        let load = cx.background_executor().spawn({
            let (root, task) = (root.clone(), task.clone());
            async move {
                let opened = task_folder::open(&root, &machine, &board, &task, &repos);
                let histories = kept
                    .map(|kept| crate::space_view::load_histories(&kept, &root, &task, std::time::SystemTime::now()))
                    .unwrap_or_default();
                (opened, histories)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let ((loaded, env, folder), histories) = load.await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                workspace.starting.remove(&task);
                let setup = !folder.added.is_empty();
                workspace.folders.insert(task.clone(), folder);
                let diff = workspace.diff_source(&task, cx);
                let store = Store { vault: root, task: task.clone() };
                let model = workspace.model.clone();
                let opened = crate::space_view::Opened { loaded, env, diff, histories, setup };
                let space = cx.new(|cx| SpaceView::reopen(None, store, model, opened, window, cx));
                // The status bar reads the space, and the agents what it shows: both follow it.
                workspace._subscriptions.push(cx.observe_in(&space, window, |workspace, _, window, cx| {
                    workspace.look(window, cx);
                    cx.notify();
                }));
                // A task's id ⌘-clicked in it: that task's space, in the window, as Go to opens it.
                workspace._subscriptions.push(cx.subscribe_in(
                    &space,
                    window,
                    |workspace, _, open: &OpenTask, window, cx| workspace.open_named(&open.0, window, cx),
                ));
                workspace._subscriptions.push(cx.subscribe(&space, |workspace, _, failed: &NotPasted, cx| {
                    workspace.note =
                        Some(Note::Done { said: "image not pasted".into(), failed: Some(failed.0.clone()) });
                    cx.notify();
                }));
                let rung = task.clone();
                workspace._subscriptions.push(cx.subscribe(&space, move |workspace, _, _: &Rang, cx| {
                    // Heard while you look at the space: nothing to say.
                    if workspace.current() != &Location::Space(rung.clone()) && workspace.rang.insert(rung.clone()) {
                        workspace.board.update(cx, |board, cx| board.set_rang(workspace.rang.clone(), cx));
                    }
                }));
                if workspace.current() == &Location::Space(task.clone()) {
                    let found = workspace.find_on_start.take_if(|(waiting, ..)| *waiting == task);
                    match (workspace.focus_on_start.take_if(|(waiting, _)| *waiting == task), found) {
                        (_, Some((_, pane, phrase, nth))) => {
                            space.update(cx, |space, cx| space.show_found_in(pane, &phrase, nth, window, cx))
                        }
                        (Some((_, pane)), None) => space.update(cx, |space, cx| space.focus_pane_at(pane, window, cx)),
                        (None, None) => focus_space(&space, window, cx),
                    }
                }
                // An agent asked for it: it hears its panes.
                let described = space.read(cx).describe(cx);
                for answer in workspace.opening.remove(&task).unwrap_or_default() {
                    answer(Ok(atelier_core::protocol::Reply::Said { text: described.clone() }));
                }
                let shown = workspace.current() == &Location::Space(task.clone()) && !workspace.behind_another(cx);
                space.update(cx, |space, _| space.set_shown(shown));
                workspace.spaces.insert(task.clone(), space);
                // A move a hook stopped while it was closed: its output, now.
                workspace.show_check(&task, window, cx);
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

/// A task's diff, read for its diff pane: its worktrees made where they are not, as opening its
/// space does, then each one's changes on its branch, how each file stands since you marked it
/// viewed, whether it folds (tests, generated, as `boards` says), by path. A repo whose branch has
/// nothing of its own now (landed) shows what it brought, as kept (`core::kept`). Git: off the UI
/// thread.
fn load_diff(
    root: &Path,
    machine: &Machine,
    board: &str,
    task: &TaskId,
    repos: &[String],
    boards: atelier_core::settings::Boards,
) -> crate::diff_pane::Loaded {
    let (plan, _, _) = task_folder::make(root, machine, board, task, repos);
    let several = plan.worktrees.len() > 1;
    let (mut files, mut trouble, mut base) = (Vec::new(), None, None);
    let marks = atelier_core::looked::load(root, task).unwrap_or_else(|why| {
        trouble = Some(format!("what you viewed is not read: {why}"));
        Default::default()
    });
    let mut kept = atelier_core::kept::load(root, task).unwrap_or_else(|why| {
        trouble = Some(format!("what it brought is not read: {why}"));
        Vec::new()
    });
    let mut note = None;
    for worktree in plan.worktrees.iter().filter(|worktree| worktree.path.exists()) {
        let repo = worktree.repo.rsplit('/').next().unwrap_or(&worktree.repo).to_string();
        let folder = worktree.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let range = kept.iter().position(|range| range.repo == folder).map(|at| kept.remove(at));
        match atelier_core::diff::read(&worktree.path, atelier_core::diff::MAX_LINES) {
            // Nothing of its own now: what it brought.
            Ok(diffs) if diffs.is_empty() && range.is_some() => {
                let range = range.expect("matched");
                let shown = |path: &str| crate::diff_pane::shown_path(several.then_some(worktree.repo.as_str()), path);
                let read = brought(&range, Some(&worktree.path), &marks, &shown, boards, &mut files, &mut note);
                trouble = read.err().map(|why| format!("{repo}: {why}")).or(trouble);
            }
            Ok(diffs) => {
                let shown: Vec<String> = diffs
                    .iter()
                    .map(|diff| crate::diff_pane::shown_path(several.then_some(worktree.repo.as_str()), &diff.path))
                    .collect();
                let asked: Vec<(&str, Option<&atelier_core::looked::Mark>)> =
                    diffs.iter().zip(&shown).map(|(diff, shown)| (diff.path.as_str(), marks.get(shown))).collect();
                let since = atelier_core::looked::since(&worktree.path, &asked);
                // What git marks generated (`.gitattributes`), in one ask.
                let mut args = vec!["check-attr", "linguist-generated", "--"];
                args.extend(diffs.iter().map(|diff| diff.path.as_str()));
                let generated = atelier_core::git::run_untrimmed(&worktree.path, &args)
                    .map(|said| atelier_core::review::generated_paths(&said))
                    .unwrap_or_default();
                files.extend(diffs.into_iter().zip(shown).zip(since).map(|((diff, shown), since)| {
                    let folded = atelier_core::review::fold_reason(&diff.path, generated.contains(&diff.path))
                        .filter(|why| boards.folds(why));
                    crate::diff_pane::Changed {
                        shown,
                        worktree: worktree.path.clone(),
                        path: diff.path.clone(),
                        diff,
                        since,
                        folded,
                    }
                }));
            }
            Err(why) => trouble = Some(format!("{repo}: {why}")),
        }
        base = base.or_else(|| atelier_core::changes::base(&worktree.path).ok().map(|(default, _)| default));
    }
    // Kept for a repo with no worktree now (its repo unlinked, or no longer the task's): still shown.
    for range in kept {
        let shown = |path: &str| crate::diff_pane::shown_path(Some(range.repo.as_str()), path);
        let read = brought(&range, None, &marks, &shown, boards, &mut files, &mut note);
        trouble = read.err().map(|why| format!("{}: {why}", range.repo)).or(trouble);
    }
    if plan.worktrees.is_empty() && files.is_empty() && note.is_none() {
        trouble = Some("this task works in no repo: there is no code to compare".into());
    }
    crate::diff_pane::Loaded { branch: plan.branch.clone(), base, files, trouble, note }
}

/// What a task brought to a repo, as kept, read into `files` (shown by `shown`), each file as it
/// stands since you marked it viewed (`marks`) in its worktree, `worktree`, while it has one; its
/// commits gone from git, its counts said in `note` instead; why git could not read it else.
fn brought(
    range: &atelier_core::kept::Range,
    worktree: Option<&Path>,
    marks: &atelier_core::looked::Marks,
    shown: &dyn Fn(&str) -> String,
    boards: atelier_core::settings::Boards,
    files: &mut Vec<crate::diff_pane::Changed>,
    note: &mut Option<String>,
) -> Result<(), String> {
    if atelier_core::kept::gone(range) {
        let counts = atelier_core::changes::counts_words(Some(range.added), Some(range.removed));
        *note = Some(format!("its commits are gone from git: it changed {counts}"));
        return Ok(());
    }
    let diffs = atelier_core::diff::read_range(&range.git, &range.fork, &range.tip, atelier_core::diff::MAX_LINES)?;
    let shown: Vec<String> = diffs.iter().map(|diff| shown(&diff.path)).collect();
    let since = match worktree {
        Some(dir) => {
            let asked: Vec<(&str, Option<&atelier_core::looked::Mark>)> =
                diffs.iter().zip(&shown).map(|(diff, shown)| (diff.path.as_str(), marks.get(shown))).collect();
            atelier_core::looked::since(dir, &asked)
        }
        None => diffs.iter().map(|_| atelier_core::looked::Since::Never).collect(),
    };
    let dir = worktree.unwrap_or(&range.git).to_path_buf();
    files.extend(diffs.into_iter().zip(shown).zip(since).map(|((diff, shown), since)| {
        let folded = atelier_core::review::fold_reason(&diff.path, false).filter(|why| boards.folds(why));
        crate::diff_pane::Changed { shown, worktree: dir.clone(), path: diff.path.clone(), diff, since, folded }
    }));
    Ok(())
}

/// What a column renamed says: `renamed ongoing to doing, with its 2 tasks`.
fn renamed_words(from: &str, to: &str, tasks: usize) -> String {
    match tasks {
        0 => format!("renamed {from} to {to}"),
        tasks => format!("renamed {from} to {to}, with its {}", atelier_core::words::count(tasks, "task")),
    }
}

/// What a column deleted says, its hooks with it (git keeps them): `deleted column qa and its hook`.
fn deleted_words(name: &str, hooks: usize) -> String {
    match hooks {
        0 => format!("deleted column {name}"),
        1 => format!("deleted column {name} and its hook"),
        hooks => format!("deleted column {name} and its {}", atelier_core::words::count(hooks, "hook")),
    }
}

/// Reads, off the UI thread, what the removal sheet says of a vault: what stays on disk (with git
/// or not) and what it has not pushed.
fn read_removal(sheet: &Entity<RemoveVaultSheet>, root: PathBuf, cx: &mut App) {
    let home = std::env::home_dir();
    let reading = cx.background_executor().spawn(async move {
        let stays = crate::remove_vault::stays_words(&root, home.as_deref(), root.join(".git").exists());
        (stays, atelier_core::sync::unpushed(&root))
    });
    let sheet = sheet.downgrade();
    cx.spawn(async move |cx| {
        let (stays, unpushed) = reading.await;
        let _ = sheet.update(cx, |sheet, cx| sheet.read(stays, unpushed, cx));
    })
    .detach();
}

/// Gives the keyboard to a space's focused pane.
impl Workspace {
    /// Tells each space whether the window shows it: its place, while its vault is `visible`. One
    /// not shown never moves the window's keyboard.
    fn tell_spaces(&self, visible: bool, cx: &mut App) {
        let current = self.current().task();
        for (task, space) in &self.spaces {
            let shown = visible && current == Some(task);
            space.update(cx, |space, _| space.set_shown(shown));
        }
    }

    /// The keyboard on what its place shows: the board, the timeline, a file, a space's focused
    /// pane; else the workspace itself, so its keys still reach it.
    fn focus_place(&self, window: &mut Window, cx: &mut App) {
        let handle = match self.current() {
            Location::Board(_) => Some(self.board.focus_handle(cx)),
            Location::Done(_) => self.timeline.as_ref().map(|(timeline, _)| timeline.focus_handle(cx)),
            Location::ReposFile(_) => self.repos_file.as_ref().map(|reader| reader.focus_handle(cx)),
            Location::BoardFile(board) => self.board_files.get(board).map(|reader| reader.focus_handle(cx)),
            Location::Space(task) => self.spaces.get(task).and_then(|space| space.read(cx).focused_handle(cx)),
        };
        window.focus(&handle.unwrap_or_else(|| self.focus.clone()), cx);
    }
}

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

/// A file in the window, in Atelier's own editor (`board.yml`, `repos.yml`), as a space's one pane:
/// its ⌘S saves, its ⌘W asks with changes not saved, then `close`s.
fn file_screen(
    reader: Entity<ReaderView>,
    close: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
    cx: &mut Context<Workspace>,
) -> gpui::AnyElement {
    let (saving, closing) = (reader.clone(), reader.clone());
    div()
        .size_full()
        .flex()
        .flex_col()
        .key_context("Space")
        .on_action(move |_: &Save, _, cx| saving.update(cx, |reader, cx| reader.save(cx)))
        .on_action(cx.listener(move |workspace, _: &CloseTab, window, cx| {
            if closing.update(cx, |reader, cx| reader.ask_to_close(cx)) {
                close(workspace, window, cx);
            }
        }))
        .child(reader)
        .into_any_element()
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = match self.current() {
            Location::Space(task) => self.spaces.get(task).cloned().map(|space| space.into_any_element()),
            Location::Done(_) => self.timeline().cloned().map(|timeline| timeline.into_any_element()),
            Location::BoardFile(board) => {
                self.board_files.get(board).cloned().map(|reader| file_screen(reader, Workspace::close_board_file, cx))
            }
            Location::ReposFile(_) => {
                self.repos_file.clone().map(|reader| file_screen(reader, Workspace::close_repos_file, cx))
            }
            Location::Board(_) => None,
        };
        // A space and a task's changes run edge to edge, with their own padding; the board has the
        // main area's. While a space is being read, the board stays on screen.
        let main = match screen {
            Some(screen) => screen,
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
            .on_action(cx.listener(|w, _: &GoTo, window, cx| w.open_palette(Mode::GoTo, window, cx)))
            .on_action(|_: &SwitchVault1, window, cx| crate::vaults::switch_to_nth(0, window, cx))
            .on_action(|_: &SwitchVault2, window, cx| crate::vaults::switch_to_nth(1, window, cx))
            .on_action(|_: &SwitchVault3, window, cx| crate::vaults::switch_to_nth(2, window, cx))
            .on_action(|_: &SwitchVault4, window, cx| crate::vaults::switch_to_nth(3, window, cx))
            .on_action(|_: &SwitchVault5, window, cx| crate::vaults::switch_to_nth(4, window, cx))
            .on_action(|_: &SwitchVault6, window, cx| crate::vaults::switch_to_nth(5, window, cx))
            .on_action(|_: &SwitchVault7, window, cx| crate::vaults::switch_to_nth(6, window, cx))
            .on_action(|_: &SwitchVault8, window, cx| crate::vaults::switch_to_nth(7, window, cx))
            .on_action(|_: &SwitchVault9, window, cx| crate::vaults::switch_to_nth(8, window, cx))
            .on_action(cx.listener(|w, _: &crate::vault_git::SyncNow, _, cx| {
                if let Some(git) = crate::vaults::git(w.model.read(cx).root(), cx) {
                    git.update(cx, |git, cx| git.sync_now(cx));
                }
            }))
            .on_action(cx.listener(|w, _: &ShowCommands, window, cx| w.open_palette(Mode::Commands, window, cx)))
            .on_action(cx.listener(|w, _: &SearchVault, window, cx| w.open_palette(Mode::Search, window, cx)))
            .on_action(cx.listener(|w, _: &DoneTimeline, window, cx| w.open_timeline(window, cx)))
            .on_action(cx.listener(|w, _: &EditReposFile, window, cx| w.edit_repos_file(window, cx)))
            .on_action(cx.listener(|w, _: &EditBoardYml, window, cx| w.edit_board_file(window, cx)))
            .on_action(cx.listener(|w, _: &GoBack, window, cx| w.step(false, window, cx)))
            .on_action(cx.listener(|w, _: &GoUp, window, cx| w.go_up(window, cx)))
            .on_action(cx.listener(|w, _: &GoForward, window, cx| w.step(true, window, cx)))
            .on_action(cx.listener(|w, _: &NewTask, window, cx| w.new_task(None, window, cx)))
            .on_action(cx.listener(|w, _: &NewBoard, window, cx| w.new_board(window, cx)))
            .on_action(cx.listener(|w, _: &NextWaiting, window, cx| w.next_waiting(window, cx)))
            .on_action(cx.listener(|w, _: &RetryMove, window, cx| w.retry_here(window, cx)))
            .on_action(cx.listener(|w, _: &PreviousBoard, window, cx| w.open_beside(false, window, cx)))
            .on_action(cx.listener(|w, _: &NextBoard, window, cx| w.open_beside(true, window, cx)))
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
            // Over the whole window, the chrome included.
            .children(self.sheet.as_ref().map(|(sheet, _)| {
                let corner = anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.0), px(0.0)));
                deferred(corner.child(sheet.clone())).with_priority(1)
            }))
            .children(self.delete_sheet.as_ref().map(|(sheet, _)| {
                let corner = anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.0), px(0.0)));
                deferred(corner.child(sheet.clone())).with_priority(1)
            }))
            .children(self.confirming.as_ref().map(|(_, view, _)| {
                let corner = anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.0), px(0.0)));
                deferred(corner.child(view.clone())).with_priority(1)
            }))
            .children(self.board_sheet.as_ref().map(|(sheet, _)| {
                let corner = anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.0), px(0.0)));
                deferred(corner.child(sheet.clone())).with_priority(1)
            }))
            .children(self.add_vault.as_ref().map(|(sheet, _)| {
                let corner = anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.0), px(0.0)));
                deferred(corner.child(sheet.clone())).with_priority(1)
            }))
            .children(self.remove_vault.as_ref().map(|(sheet, _)| {
                let corner = anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.0), px(0.0)));
                deferred(corner.child(sheet.clone())).with_priority(1)
            }))
            .children(self.palette.as_ref().map(|(palette, _, _)| {
                let corner = anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.0), px(0.0)));
                deferred(corner.child(palette.clone())).with_priority(1)
            }))
    }
}

/// The board above (`down` false) or below a board in the sidebar's order: none past the ends, or
/// when `current` is not one of them.
fn board_beside(boards: &[&str], current: &str, down: bool) -> Option<usize> {
    let at = boards.iter().position(|board| *board == current)?;
    if down { (at + 1 < boards.len()).then_some(at + 1) } else { at.checked_sub(1) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Run, TempDir};
    use atelier_core::board_view::RowState;
    use atelier_core::vault::Vault;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    const FILES: &[(&str, &str)] = &[
        ("boards/b/drag-cards.md", "---\nstatus: ongoing\n---\n# Drag tasks between columns\n"),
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
        let machine = Machine {
            work: root_work(vault),
            clones: vault.0.join("clones.json"),
            hooks_shell: vec!["/bin/sh".into(), "-c".into()],
            hook_defaults: vault.0.join("hooks.yml"),
            found_in: None,
        };
        let (workspace, cx) = cx.add_window_view(|window, cx| Workspace::new(model, machine, start, window, cx));
        settle(cx);
        (workspace, cx)
    }

    fn root_work(vault: &TempDir) -> PathBuf {
        vault.0.join("work")
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main"])
            .args(args)
            .run();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// A throwaway clone of `github.com/org/<name>`, known to this machine (`clones.json`).
    fn known_clone(vault: &TempDir, name: &str) -> PathBuf {
        let clone = vault.0.join("src").join(name);
        std::fs::create_dir_all(&clone).unwrap();
        git(&clone, &["init", "-q"]);
        std::fs::write(clone.join("README"), "x\n").unwrap();
        git(&clone, &["add", "README"]);
        git(&clone, &["commit", "-q", "-m", "first"]);
        let path = vault.0.join("clones.json");
        let mut clones = atelier_core::task_folder::load_clones(&path).unwrap();
        clones.insert(format!("github.com/org/{name}"), clone.clone());
        atelier_core::task_folder::save_clones(&path, &clones).unwrap();
        clone
    }

    /// Lets the task folder be made and the space start: git runs for real.
    fn until_started(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str) -> Entity<SpaceView> {
        let mut space = None;
        crate::test_support::until(|| {
            settle(cx);
            space = workspace.read_with(cx, |w, _| w.space(&task(id)).cloned());
            space.is_some()
        });
        space.expect("the space never started")
    }

    fn sheet_is_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
        workspace.read_with(cx, |w, _| w.sheet().is_some())
    }

    fn field_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, field: &str) -> String {
        workspace.read_with(cx, |w, cx| w.sheet().unwrap().read(cx).field_text(field, cx))
    }

    #[gpui::test]
    fn command_n_opens_a_sheet_whose_branch_follows_the_title(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        settle(cx);
        assert!(sheet_is_open(&workspace, cx));
        assert_eq!(workspace.read_with(cx, |w, cx| w.sheet().unwrap().read(cx).board().to_string()), "b");
        cx.simulate_input("Fix the auth");
        settle(cx);
        assert_eq!(field_text(&workspace, cx, "branch"), "task/fix-auth");
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(!sheet_is_open(&workspace, cx), "Escape closes it");
    }

    #[gpui::test]
    fn the_sheet_s_cross_closes_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        settle(cx);
        let cross = cx.debug_bounds("new-task-close").expect("the header's cross");
        cx.simulate_click(cross.center(), Modifiers::default());
        settle(cx);
        assert!(!sheet_is_open(&workspace, cx));
    }

    #[gpui::test]
    fn a_branch_you_edit_stops_following_the_title_until_emptied(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("Fix");
        // Title, column, repo, branch.
        cx.simulate_keystrokes("tab tab tab cmd-a");
        cx.simulate_input("task/mine");
        cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
        cx.simulate_input(" the auth");
        settle(cx);
        assert_eq!(field_text(&workspace, cx, "title"), "Fix the auth");
        assert_eq!(field_text(&workspace, cx, "branch"), "task/mine");
        cx.simulate_keystrokes("tab tab tab cmd-a backspace shift-tab shift-tab shift-tab");
        cx.simulate_input("s");
        settle(cx);
        assert_eq!(field_text(&workspace, cx, "branch"), "task/fix-auths");
    }

    #[gpui::test]
    fn tab_reaches_the_column_and_arrows_change_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        settle(cx);
        cx.simulate_keystrokes("tab down");
        settle(cx);
        assert_eq!(field_text(&workspace, cx, "column"), "ongoing");
        cx.simulate_keystrokes("shift-tab");
        cx.simulate_input("T");
        settle(cx);
        assert_eq!(field_text(&workspace, cx, "title"), "T", "back in the title");
    }

    /// A click on what the sheet shows as `selector`.
    fn click_on(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("no `{selector}`")).center();
        cx.simulate_click(at, gpui::Modifiers::default());
        settle(cx);
    }

    /// The task file written for `id` on board `b`, once it is.
    fn written_task(vault: &TempDir, id: &str, cx: &mut VisualTestContext) -> String {
        let file = vault.0.join(format!("boards/b/{id}.md"));
        assert!(
            crate::test_support::until(|| {
                settle(cx);
                file.exists()
            }),
            "{id} written"
        );
        std::fs::read_to_string(file).unwrap()
    }

    #[gpui::test]
    fn a_folder_on_this_mac_is_a_repo_to_choose_from_the_sheet(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let folder = vault.0.join("src/atelier");
        std::fs::create_dir_all(&folder).unwrap();
        git(&folder, &["init", "-q"]);
        git(&folder, &["remote", "add", "origin", "git@github.com:xd4v/atelier.git"]);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("Try it");
        settle(cx);
        click_on(cx, "select-repo");
        let (list, picker) = (cx.debug_bounds("select-repo-list").unwrap(), cx.debug_bounds("select-repo").unwrap());
        assert_eq!(
            (list.left(), list.size.width),
            (picker.left(), picker.size.width),
            "the list, a menu as wide as it"
        );
        click_on(cx, "select-repo-action-0");
        assert!(cx.did_prompt_for_paths(), "the folder chooser");
        cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
        assert!(
            crate::test_support::until(|| {
                settle(cx);
                field_text(&workspace, cx, "repo") == "github.com/xd4v/atelier"
            }),
            "its origin, chosen: {}",
            field_text(&workspace, cx, "repo")
        );
        let clones = task_folder::load_clones(&vault.0.join("clones.json")).unwrap();
        assert_eq!(clones.get("github.com/xd4v/atelier"), Some(&folder), "known to this Mac from now");
        cx.simulate_keystrokes("cmd-enter");
        assert!(written_task(&vault, "try-it", cx).contains("repos: [github.com/xd4v/atelier]"));
    }

    #[gpui::test]
    fn a_vault_with_no_board_says_so_and_its_new_board_makes_one(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[]);
        let (workspace, cx) = workspace(cx, &vault, None);
        assert!(cx.debug_bounds("vault-empty").is_some(), "said");
        let said = workspace.read_with(cx, |w, cx| w.board().read(cx).vault_empty_words(cx));
        let folder = vault.0.join("boards").display().to_string();
        let name = vault.0.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(said.0, format!("{name} has no boards"));
        assert!(said.1.contains(&folder) || said.1.contains("/boards/ is empty"), "{}", said.1);
        click_on(cx, "vault-empty-new");
        settle(cx);
        assert!(cx.debug_bounds("new-board").is_some(), "New board: its sheet");
        cx.simulate_input("ideas");
        cx.simulate_keystrokes("cmd-enter");
        let shown = crate::test_support::until(|| {
            settle(cx);
            here(&workspace, cx) == Location::Board("ideas".into())
        });
        assert!(shown && cx.debug_bounds("vault-empty").is_none(), "a board: nothing more to say");
    }

    #[gpui::test]
    fn an_empty_board_says_so_in_its_first_column_and_its_new_task_opens_the_sheet(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/tasks/board.yml", "columns: [todo, done]\n")]);
        let (workspace, cx) = workspace(cx, &vault, None);
        let empty = cx.debug_bounds("board-empty").expect("said");
        let first = cx.debug_bounds("column-0").expect("its first column");
        assert!(first.contains(&empty.center()), "in its first column");
        click_on(cx, "board-empty-new");
        settle(cx);
        assert!(sheet_is_open(&workspace, cx), "New task: its sheet");
        cx.simulate_input("First");
        cx.simulate_keystrokes("cmd-enter");
        let filled = crate::test_support::until(|| {
            settle(cx);
            cx.debug_bounds("board-empty").is_none()
        });
        assert!(filled, "a task in it: nothing more to say");
    }

    #[gpui::test]
    fn option_command_arrows_go_to_the_board_above_or_below_and_stop_at_the_ends(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            ("boards/alpha/a.md", "---\nstatus: todo\n---\n# A\n"),
            ("boards/beta/b.md", "---\nstatus: todo\n---\n# B\n"),
            ("boards/gamma/c.md", "---\nstatus: todo\n---\n# C\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-2");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("beta".into()));
        for (keys, board) in [
            ("alt-cmd-down", "gamma"),
            ("alt-cmd-down", "gamma"),
            ("alt-cmd-up", "beta"),
            ("alt-cmd-up", "alpha"),
            ("alt-cmd-up", "alpha"),
        ] {
            cx.simulate_keystrokes(keys);
            settle(cx);
            assert_eq!(here(&workspace, cx), Location::Board(board.into()), "{keys}");
        }
    }

    #[test]
    fn the_board_beside_is_the_sidebar_s_next_or_previous_and_none_past_the_ends() {
        let boards = ["alpha", "beta", "gamma"];
        assert_eq!(board_beside(&boards, "beta", true), Some(2));
        assert_eq!(board_beside(&boards, "beta", false), Some(0));
        assert_eq!(board_beside(&boards, "gamma", true), None);
        assert_eq!(board_beside(&boards, "alpha", false), None);
        assert_eq!(board_beside(&boards, "gone", true), None, "not on a board in the list");
    }

    #[gpui::test]
    fn the_done_timeline_lists_done_tasks_newest_first_and_the_arrows_and_return_go_through_it(
        cx: &mut TestAppContext,
    ) {
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, done]\n"),
            ("boards/b/older.md", "---\nstatus: done\n---\n# Older\n"),
            ("boards/b/newer.md", "---\nstatus: done\n---\n# Newer\n"),
            ("boards/b/open.md", "---\nstatus: todo\n---\n# Open\n"),
        ]);
        // No history in this vault: when each got there is its file's time.
        let hours_ago = |hours: u64| std::time::SystemTime::now() - std::time::Duration::from_secs(hours * 3600);
        for (file, at) in [("older", hours_ago(3)), ("newer", hours_ago(1))] {
            let path = vault.0.join(format!("boards/b/{file}.md"));
            std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
        }
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("done timeline");
        settle(cx);
        cx.simulate_keystrokes("enter");
        let rows = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.timeline().map(|t| t.read(cx).rows_shown()).unwrap_or_default())
        };
        let listed = crate::test_support::until(|| {
            settle(cx);
            rows(cx).len() == 2
        });
        assert_eq!(here(&workspace, cx), Location::Done("b".into()));
        assert!(listed, "{:?}", rows(cx));
        assert_eq!(rows(cx), [(task("newer"), true), (task("older"), false)], "newest first, the first selected");
        // As drawn: rows and headings across the measure, the count at its right, the columns in
        // line from row to row.
        let (row, other, day) = (
            cx.debug_bounds("timeline-row-newer").unwrap(),
            cx.debug_bounds("timeline-row-older").unwrap(),
            cx.debug_bounds("timeline-day-0").unwrap(),
        );
        let pad = gpui::px(layout::TIMELINE_ROW_PAD.1);
        assert_eq!((row.left() + pad, row.right() - pad), (day.left(), day.right()), "a row spans its day");
        assert!(day.size.width > gpui::px(600.), "across the measure: {day:?}");
        let count = cx.debug_bounds("timeline-day-count-0").unwrap();
        assert_eq!(count.right(), day.right(), "the count at the right");
        let id_left = |task: &str, cx: &mut VisualTestContext| {
            cx.debug_bounds(Box::leak(format!("timeline-id-{task}").into_boxed_str())).unwrap().left()
        };
        assert_eq!(id_left("newer", cx), id_left("older", cx), "ids in a column");
        assert_eq!(other.right(), row.right());
        cx.simulate_keystrokes("down");
        assert_eq!(rows(cx), [(task("newer"), false), (task("older"), true)]);
        cx.simulate_keystrokes("down");
        assert_eq!(rows(cx)[1], (task("older"), true), "the last stays");
        cx.simulate_keystrokes("up");
        assert_eq!(rows(cx)[0], (task("newer"), true));
        cx.simulate_keystrokes("down enter");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("older")), "return opens the task");
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Done("b".into()), "and back");
    }

    #[gpui::test]
    fn the_done_timeline_does_nothing_while_out_of_view_and_catches_up_when_shown(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, done]\n"),
            ("boards/b/one.md", "---\nstatus: done\n---\n# One\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Done("b".into())));
        settle(cx);
        let timeline = workspace.read_with(cx, |w, _| w.timeline().cloned()).unwrap();
        let laid_out = |cx: &mut VisualTestContext| timeline.read_with(cx, |t, _| t.layouts());
        workspace.update_in(cx, |w, window, cx| w.open_board("b", window, cx));
        settle(cx);
        let before = laid_out(cx);
        vault.write("boards/b/two.md", "---\nstatus: done\n---\n# Two\n");
        let heard = crate::test_support::until(|| {
            settle(cx);
            workspace.read_with(cx, |w, cx| w.model.read(cx).vault().find(&task("two")).is_ok())
        });
        assert!(heard, "the vault has it");
        assert_eq!(laid_out(cx), before, "out of view: nothing done");
        workspace.update_in(cx, |w, window, cx| w.open_timeline(window, cx));
        let caught_up = crate::test_support::until(|| {
            settle(cx);
            timeline.read_with(cx, |t, _| t.rows_shown().len()) == 2
        });
        assert!(caught_up, "shown again: up to date");
    }

    #[gpui::test]
    fn the_done_timeline_says_when_a_task_got_there_as_the_vault_s_history_does(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, done]\n"),
            ("boards/b/moved.md", "---\nstatus: done\n---\n# Moved\n"),
        ]);
        let three_days_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 86_400);
        let at = three_days_ago.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let git = |args: &[&str]| {
            let ran = std::process::Command::new("git")
                .args(args)
                .current_dir(&vault.0)
                .env("GIT_COMMITTER_DATE", format!("@{at} +0000"))
                .env("GIT_AUTHOR_DATE", format!("@{at} +0000"))
                .run();
            assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        };
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "moved: todo \u{2192} done"]);
        // Its file touched since: the history, not the file, says when it got there.
        std::fs::File::options()
            .write(true)
            .open(vault.0.join("boards/b/moved.md"))
            .unwrap()
            .set_modified(std::time::SystemTime::now())
            .unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Done("b".into())));
        let day = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.timeline().and_then(|t| t.read(cx).first_day()))
        };
        let read = crate::test_support::until(|| {
            settle(cx);
            day(cx).is_some_and(|day| !day.starts_with("today"))
        });
        assert!(read, "three days ago, not today: {:?}", day(cx));
    }

    #[gpui::test]
    fn shift_command_b_makes_a_board_and_shows_it_one_taken_said(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-shift-b");
        settle(cx);
        assert!(cx.debug_bounds("new-board").is_some(), "its sheet");
        cx.simulate_input("ideas");
        cx.simulate_keystrokes("tab cmd-a");
        cx.simulate_input("todo, done");
        cx.simulate_keystrokes("cmd-enter");
        let shown = crate::test_support::until(|| {
            settle(cx);
            here(&workspace, cx) == Location::Board("ideas".into())
        });
        assert!(shown, "shown at once");
        assert_eq!(read(&vault, "boards/ideas/board.yml"), "columns: [todo, done]\n");
        assert!(cx.debug_bounds("new-board").is_none(), "closed");
        // A name taken: said in its footer, nothing written.
        cx.simulate_keystrokes("cmd-shift-b");
        settle(cx);
        cx.simulate_input("other");
        cx.simulate_keystrokes("cmd-enter");
        settle(cx);
        let said = workspace.read_with(cx, |w, cx| w.board_sheet().and_then(|sheet| sheet.read(cx).error()));
        assert!(said.as_deref().is_some_and(|said| said.contains("already exists")), "{said:?}");
        click_on(cx, "new-board-close");
        settle(cx);
        assert!(cx.debug_bounds("new-board").is_none());
    }

    #[gpui::test]
    fn a_new_task_starts_as_the_vault_s_template_its_spec_where_the_template_says(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        vault.write("template.md", "# {title}\n\n## Context\n{spec}\n\n## Summary\n<!-- before review -->\n");
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("Undo moves");
        let said = crate::test_support::until(|| {
            settle(cx);
            field_text(&workspace, cx, "spec-where") == " \u{b7} goes under ## Context in undo-moves.md"
        });
        assert!(said, "{}", field_text(&workspace, cx, "spec-where"));
        cx.simulate_keystrokes("tab tab tab tab");
        cx.simulate_input("Moves undo.");
        cx.simulate_keystrokes("cmd-enter");
        let written = written_task(&vault, "undo-moves", cx);
        assert!(
            written.ends_with("# Undo moves\n\n## Context\nMoves undo.\n\n## Summary\n<!-- before review -->\n"),
            "{written}"
        );
    }

    #[gpui::test]
    fn create_and_open_opens_its_space_on_a_shell_that_types_nothing(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("Undo moves");
        settle(cx);
        assert!(cx.debug_bounds("select-agent").is_none(), "you start what you want in its shell");
        assert!(cx.debug_bounds("new-task-agent-said").is_none());
        assert_eq!(field_text(&workspace, cx, "spec-where"), " \u{b7} goes under ## Spec in undo-moves.md");
        cx.simulate_keystrokes("cmd-enter");
        let shell = crate::test_support::until(|| {
            settle(cx);
            let space = workspace.read_with(cx, |w, _| w.space(&task("undo-moves")).cloned());
            let screen = space.and_then(|space| {
                space.read_with(cx, |space, cx| space.focused_terminal().map(|t| t.read(cx).screen_text()))
            });
            screen.is_some_and(|screen| !screen.trim().is_empty())
        });
        assert!(shell, "its space, a shell in it");
        for _ in 0..20 {
            settle(cx);
        }
        let screen = workspace.read_with(cx, |w, cx| {
            let space = w.space(&task("undo-moves")).unwrap().read(cx);
            space.focused_terminal().map(|t| t.read(cx).screen_text()).unwrap_or_default()
        });
        assert!(!screen.contains("atl task path"), "nothing typed for you: {screen}");
    }

    #[gpui::test]
    fn a_repo_not_on_this_mac_is_named_by_its_address(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("Web side");
        settle(cx);
        click_on(cx, "select-repo");
        click_on(cx, "select-repo-action-1");
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(
            cx.debug_bounds("repo-address").is_none() && sheet_is_open(&workspace, cx),
            "escape: the picker, not out"
        );
        click_on(cx, "select-repo");
        click_on(cx, "select-repo-action-1");
        assert!(cx.debug_bounds("repo-address").is_some(), "the picker is a field to type it in");
        cx.simulate_input("not an address");
        cx.simulate_keystrokes("enter");
        settle(cx);
        let said = workspace.read_with(cx, |w, cx| w.sheet().unwrap().read(cx).error());
        assert_eq!(said.as_deref(), Some("`not an address` is not a repo's address, like github.com/org/repo"));
        assert!(cx.debug_bounds("repo-address").is_some(), "kept to fix");
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("https://github.com/org/web.git");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(field_text(&workspace, cx, "repo"), "github.com/org/web");
        assert!(cx.debug_bounds("repo-address").is_none(), "the picker again");
        cx.simulate_keystrokes("cmd-enter");
        assert!(written_task(&vault, "web-side", cx).contains("repos: [github.com/org/web]"));
    }

    #[gpui::test]
    fn a_clone_in_the_home_folder_is_offered_with_no_linking(cx: &mut TestAppContext) {
        // David, 9 December 2026: several repos at once, smoothly; his home folder holds them.
        let vault = TempDir::vault(FILES);
        let home = vault.0.join("home");
        let plugin = home.join("obsidian-plugin");
        std::fs::create_dir_all(&plugin).unwrap();
        git(&plugin, &["init", "-q"]);
        git(&plugin, &["remote", "add", "origin", "git@github.com:org/obsidian-plugin.git"]);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update(cx, |w, _| w.machine.found_in = Some(home));
        cx.simulate_keystrokes("cmd-n");
        let offered = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.sheet().unwrap().read(cx).offered().to_vec())
        };
        assert!(crate::test_support::until(|| {
            settle(cx);
            offered(cx).contains(&"github.com/org/obsidian-plugin".to_string())
        }));
    }

    #[gpui::test]
    fn an_address_typed_is_the_repo_created_with_no_return_first(cx: &mut TestAppContext) {
        // David, 9 December 2026: typed, then Create and open; the board's last repo was written.
        let vault =
            TempDir::vault(&[("boards/b/api.md", "---\nstatus: todo\nrepos: [github.com/org/api]\n---\n# Api\n")]);
        let (_workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("Plugin listing");
        settle(cx);
        click_on(cx, "select-repo");
        click_on(cx, "select-repo-action-1");
        cx.simulate_input("github.com/org/plugin");
        cx.simulate_keystrokes("cmd-enter");
        assert!(written_task(&vault, "plugin-listing", cx).contains("repos: [github.com/org/plugin]"));
    }

    #[gpui::test]
    fn an_address_typed_that_is_none_is_said_on_create(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("Plugin listing");
        settle(cx);
        click_on(cx, "select-repo");
        click_on(cx, "select-repo-action-1");
        cx.simulate_input("plugin");
        cx.simulate_keystrokes("cmd-enter");
        settle(cx);
        let said = workspace.read_with(cx, |w, cx| w.sheet().unwrap().read(cx).error());
        assert_eq!(said.as_deref(), Some("`plugin` is not a repo's address, like github.com/org/repo"));
        assert!(!vault.0.join("boards/b/plugin-listing.md").exists(), "not made");
    }

    #[gpui::test]
    fn the_repo_chosen_is_written_in_repos(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[("boards/b/api.md", "---\nstatus: todo\nrepos: [github.com/org/api]\n---\n# Api\n")]);
        // A clone that sorts first: the repo chosen stays chosen once the clones are read.
        let clones = task_folder::Clones::from([("github.com/aaa/first".to_string(), vault.0.join("first"))]);
        task_folder::save_clones(&vault.0.join("clones.json"), &clones).unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("More api");
        settle(cx);
        assert_eq!(field_text(&workspace, cx, "repo"), "github.com/org/api", "the board's last");
        cx.simulate_keystrokes("cmd-enter");
        let path = vault.0.join("boards/b/more-api.md");
        crate::test_support::until(|| {
            settle(cx);
            path.exists()
        });
        let file = std::fs::read_to_string(&path).unwrap();
        assert!(file.contains("repos: [github.com/org/api]"), "{file}");
        // And listed in repos.yml, so the vault knows how its repos are set up: it fills itself.
        let listed = crate::test_support::until(|| {
            settle(cx);
            std::fs::read_to_string(vault.0.join("repos.yml")).is_ok_and(|raw| raw == "github.com/org/api:\n")
        });
        assert!(listed, "{:?}", std::fs::read_to_string(vault.0.join("repos.yml")));
    }

    #[gpui::test]
    fn a_repo_repos_yml_cannot_take_is_said_and_the_task_made(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            ("boards/b/api.md", "---\nstatus: todo\nrepos: [github.com/org/api]\n---\n# Api\n"),
            ("repos.yml", "github.com/org/web: [\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("More api");
        settle(cx);
        cx.simulate_keystrokes("cmd-enter");
        let said = crate::test_support::until(|| {
            settle(cx);
            workspace.read_with(
                cx,
                |w, _| matches!(w.note(), Some(Note::Done { failed: Some(why), .. }) if why.contains("repos.yml")),
            )
        });
        assert!(said, "{:?}", workspace.read_with(cx, |w, _| w.note().cloned()));
        assert!(vault.0.join("boards/b/more-api.md").exists(), "made all the same");
        assert_eq!(
            std::fs::read_to_string(vault.0.join("repos.yml")).unwrap(),
            "github.com/org/web: [\n",
            "left alone"
        );
    }

    #[gpui::test]
    fn the_sheet_offers_the_repos_repos_yml_lists(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, done]\n"),
            ("repos.yml", "github.com/me/listed:\n  setup: [npm install]\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        let offered = |cx: &mut VisualTestContext| {
            let sheet = workspace.read_with(cx, |w, _| w.sheet().cloned()).expect("the sheet");
            sheet.read_with(cx, |sheet, _| sheet.offered().to_vec())
        };
        let listed = crate::test_support::until(|| {
            settle(cx);
            offered(cx).contains(&"github.com/me/listed".to_string())
        });
        assert!(listed, "{:?}", offered(cx));
    }

    #[gpui::test]
    fn the_window_stays_put_while_the_sheet_is_open(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("drag-cards"), window, cx));
        settle(cx);
        cx.simulate_keystrokes("cmd-n");
        settle(cx);
        cx.simulate_keystrokes("cmd-[");
        cx.simulate_keystrokes("cmd-2");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")), "a sheet holds the window");
        assert!(sheet_is_open(&workspace, cx));
        cx.simulate_keystrokes("escape cmd-[");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "closed, back works again");
    }

    #[gpui::test]
    fn clones_this_mac_cannot_read_are_said_in_the_sheet(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        vault.write("clones.json", "{ not json");
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        settle(cx);
        let error = workspace.read_with(cx, |w, cx| w.sheet().unwrap().read(cx).error()).unwrap_or_default();
        assert!(error.contains("unreadable"), "{error}");
    }

    #[gpui::test]
    fn a_column_s_plus_opens_the_sheet_with_that_column_chosen(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        let plus = cx.debug_bounds("column-new-task-1").expect("the second column's +");
        cx.simulate_click(plus.center(), Modifiers::default());
        settle(cx);
        assert!(sheet_is_open(&workspace, cx));
        assert_eq!(field_text(&workspace, cx, "column"), "ongoing");
    }

    #[gpui::test]
    fn create_writes_the_task_and_the_board_shows_it_at_once(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.new_task(Some("ongoing".into()), window, cx));
        settle(cx);
        cx.simulate_input("Fix the auth");
        let sheet = workspace.read_with(cx, |w, _| w.sheet().cloned()).unwrap();
        sheet.update_in(cx, |sheet, window, cx| {
            sheet.set_spec("Refresh tokens.", window, cx);
            sheet.create(false, window, cx);
        });
        crate::test_support::until(|| {
            settle(cx);
            !sheet_is_open(&workspace, cx)
        });
        assert!(!sheet_is_open(&workspace, cx), "{:?}", sheet.read_with(cx, |s, _| s.error()));
        let file = std::fs::read_to_string(vault.0.join("boards/b/fix-auth.md")).unwrap();
        assert!(
            file.contains("status: ongoing") && file.contains("# Fix the auth") && file.contains("Refresh tokens."),
            "{file}"
        );
        let known = workspace.read_with(cx, |w, cx| w.model().read(cx).vault().find(&task("fix-auth")).is_ok());
        assert!(known, "on the board before the watcher says so");
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "Create stays on the board");
    }

    #[gpui::test]
    fn command_enter_creates_and_opens_its_space(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        settle(cx);
        cx.simulate_input("Ship it");
        cx.simulate_keystrokes("cmd-enter");
        let opened = |cx: &mut VisualTestContext| here(&workspace, cx) == Location::Space(task("ship-it"));
        crate::test_support::until(|| {
            settle(cx);
            opened(cx)
        });
        assert!(opened(cx));
    }

    #[gpui::test]
    fn what_cannot_be_made_is_said_and_nothing_is_written(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-n");
        settle(cx);
        let sheet = workspace.read_with(cx, |w, _| w.sheet().cloned()).unwrap();
        sheet.update_in(cx, |sheet, window, cx| sheet.create(false, window, cx));
        settle(cx);
        assert!(sheet.read_with(cx, |s, _| s.error()).is_some_and(|e| e.contains("title")), "no title");
        cx.simulate_input("Drag cards");
        sheet.update_in(cx, |sheet, window, cx| {
            sheet.set_branch("task/drag-cards", window, cx);
            sheet.create(false, window, cx);
        });
        settle(cx);
        let error = sheet.read_with(cx, |s, _| s.error()).unwrap_or_default();
        assert!(error.contains("already a task"), "{error}");
        assert!(sheet_is_open(&workspace, cx));
        assert_eq!(std::fs::read_dir(vault.0.join("boards/b")).unwrap().count(), 2, "nothing new on disk");
    }

    #[gpui::test]
    fn a_task_with_one_repo_opens_in_its_worktree_with_its_environment(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[("boards/b/api-task.md", "---\nstatus: todo\nrepos: [github.com/org/api]\n---\n# Api\n")]);
        known_clone(&vault, "api");
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("api-task"), window, cx));
        let space = until_started(&workspace, cx, "api-task");
        let worktree = root_work(&vault).join("b/api-task/api");
        assert!(worktree.join("README").is_file(), "the worktree was added");
        let (env, shell_in) = space.read_with(cx, |space, _| (space.env().clone(), space.first_folder()));
        assert_eq!(shell_in, Some(worktree), "one repo: panes open in its worktree");
        assert_eq!(env["TASK_ID"], "api-task");
        assert_eq!(env["BOARD"], "b");
        assert_eq!(PathBuf::from(&env["TASK_DIR"]), root_work(&vault).join("b/api-task"));
        assert_eq!(PathBuf::from(&env["TASK_FILE"]), vault.0.join("boards/b/api-task.md"));
        assert_eq!(PathBuf::from(&env["ATELIER_VAULT"]), vault.0, "atl mcp acts on the pane's own vault");
        let made = Folder { added: vec![root_work(&vault).join("b/api-task/api")], ..Folder::default() };
        assert_eq!(workspace.read_with(cx, |w, _| w.folder(&task("api-task")).cloned()), Some(made));
    }

    #[gpui::test]
    fn a_new_task_s_first_pane_sets_its_copies_up_before_the_shell(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[("boards/b/api-task.md", "---\nstatus: todo\nrepos: [github.com/org/api]\n---\n# Api\n")]);
        known_clone(&vault, "api");
        let (workspace, cx) = workspace(cx, &vault, None);
        // What `atl setup` would do, here a mark in the folder the pane starts in.
        cx.update(|_, cx| cx.set_global(crate::shell::SetupLine("touch set-up-here".into())));
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("api-task"), window, cx));
        let space = until_started(&workspace, cx, "api-task");
        let mark = root_work(&vault).join("b/api-task/api/set-up-here");
        let ran = crate::test_support::until(|| {
            settle(cx);
            mark.exists()
        });
        assert!(ran, "run in the first pane, in the copy");
        let shell = space.read_with(cx, |space, _| space.terminal(PaneId(0)).cloned()).expect("the pane");
        for _ in 0..30 {
            settle(cx);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!shell.read_with(cx, |terminal, _| terminal.exited()), "then your shell, not the end of the pane");
    }

    /// `api-task`'s worktree of `github.com/org/api`, made by hand, with a committed change to a
    /// 40-line file (a fold before and after it) and a new file never added.
    fn a_task_with_changes(vault: &TempDir) -> PathBuf {
        let clone = known_clone(vault, "api");
        let long: String = (1..=40).map(|n| format!("line {n}\n")).collect();
        std::fs::write(clone.join("long.txt"), &long).unwrap();
        git(&clone, &["add", "."]);
        git(&clone, &["commit", "-q", "-m", "long"]);
        let worktree = root_work(vault).join("b/api-task/api");
        std::fs::create_dir_all(worktree.parent().unwrap()).unwrap();
        git(&clone, &["worktree", "add", "-q", "-b", "task/api-task", worktree.to_str().unwrap()]);
        std::fs::write(worktree.join("long.txt"), long.replace("line 20\n", "line twenty\n")).unwrap();
        git(&worktree, &["commit", "-q", "-am", "twenty"]);
        std::fs::write(worktree.join("new.rs"), "fn new() {}\n").unwrap();
        worktree
    }

    /// The task's diff pane in its space, once it has read the branch.
    fn diff_shown(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<crate::diff_pane::DiffPane> {
        let mut shown = None;
        crate::test_support::until(|| {
            settle(cx);
            let space = workspace.read_with(cx, |w, _| w.space(&task("api-task")).cloned());
            let view = space.and_then(|space| space.read_with(cx, |space, _| space.diff_view().cloned()));
            shown = view.filter(|view| view.read_with(cx, |view, _| view.is_loaded()));
            shown.is_some()
        });
        shown.expect("the diff never showed")
    }

    #[gpui::test]
    fn the_diff_is_a_pane_of_the_space_its_files_each_a_section(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[(
            "boards/b/api-task.md",
            "---\nstatus: review\nrepos: [github.com/org/api]\n---\n# Api\n",
        )]);
        a_task_with_changes(&vault);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("api-task"))));
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-g");
        let view = diff_shown(&workspace, cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("api-task")), "a pane, not a place");
        let label = view.read_with(cx, |view, _| view.face().label.to_string());
        assert_eq!(label, "diff \u{b7} task/api-task \u{2190} main");
        assert!(cx.debug_bounds("diff-file-0").is_some() && cx.debug_bounds("diff-file-1").is_some(), "a file each");
        assert!(cx.debug_bounds("diff-hunk-0-0").is_some(), "long.txt's change, under its @@ line");
        assert!(cx.debug_bounds("diff-line-1-0-0").is_some(), "new.rs, never added, wholly added");
        assert!(cx.debug_bounds("diff-footer").is_some());
        // Its header closes it, and opens it again.
        let header = cx.debug_bounds("diff-file-0").unwrap().center();
        cx.simulate_click(header, gpui::Modifiers::default());
        settle(cx);
        assert!(cx.debug_bounds("diff-hunk-0-0").is_none(), "closed");
        // Asked again, the same pane: one diff a space.
        cx.simulate_keystrokes("cmd-shift-g");
        settle(cx);
        let diffs = workspace.read_with(cx, |w, cx| {
            let space = w.space(&task("api-task")).unwrap().read(cx);
            space.describe(cx).matches("the task's diff").count()
        });
        assert_eq!(diffs, 1);
    }

    #[gpui::test]
    fn a_landed_task_s_diff_is_what_it_brought_and_its_commits_gone_are_said(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[("boards/b/api-task.md", "---\nstatus: done\nrepos: [github.com/org/api]\n---\n# Api\n")]);
        let worktree = a_task_with_changes(&vault);
        git(&worktree, &["add", "."]);
        git(&worktree, &["commit", "-q", "-m", "new"]);
        let folder = worktree.parent().unwrap();
        let code = atelier_core::code_state::read_task(folder);
        atelier_core::kept::record(&vault.0, &task("api-task"), &code, &[]).unwrap();
        // Landed, and its worktree cleaned away: opening its space makes it again, at main.
        let clone = code[0].clone.clone().unwrap();
        git(clone.parent().unwrap(), &["merge", "-q", "--ff-only", "task/api-task"]);
        git(clone.parent().unwrap(), &["worktree", "remove", worktree.to_str().unwrap()]);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("api-task"))));
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-g");
        let view = diff_shown(&workspace, cx);
        let headers: Vec<String> = (0..2).map(|at| view.read_with(cx, |view, _| view.header_text(at))).collect();
        assert_eq!(headers, ["long.txt +1 \u{2212}1", "new.rs +1"], "what it brought, not `nothing changed`");
        // Marked viewed: as for any diff.
        let viewed = cx.debug_bounds("diff-viewed-0").expect("a file to mark").center();
        cx.simulate_click(viewed, gpui::Modifiers::default());
        let marked = crate::test_support::until(|| {
            settle(cx);
            view.read_with(cx, |view, _| view.header_words(0)) == "no change since you looked"
        });
        assert!(marked, "{}", view.read_with(cx, |view, _| view.header_words(0)));
        // Git let its commits go: its counts said, in grey.
        let mut ranges = atelier_core::kept::load(&vault.0, &task("api-task")).unwrap();
        (ranges[0].fork, ranges[0].tip) = ("1".repeat(40), "2".repeat(40));
        let json = format!("{}\n", atelier_core::kept::to_json(&ranges));
        std::fs::write(atelier_core::kept::path(&vault.0, &task("api-task")), json).unwrap();
        view.update(cx, |view, cx| view.read(cx));
        assert!(crate::test_support::until(|| {
            settle(cx);
            cx.debug_bounds("diff-gone").is_some()
        }));
        let said = view.read_with(cx, |view, _| view.note());
        assert_eq!(said.as_deref(), Some("its commits are gone from git: it changed +2 \u{2212}1"));
    }

    #[gpui::test]
    fn a_file_viewed_shows_only_what_changed_since_you_looked(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[(
            "boards/b/api-task.md",
            "---\nstatus: review\nrepos: [github.com/org/api]\n---\n# Api\n",
        )]);
        let worktree = a_task_with_changes(&vault);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("api-task"))));
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-g");
        let view = diff_shown(&workspace, cx);
        let words = |view: &Entity<crate::diff_pane::DiffPane>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.header_words(0))
        };
        assert_eq!(words(&view, cx), "+1 \u{2212}1", "long.txt, never viewed: all of it");
        let viewed = cx.debug_bounds("diff-viewed-0").unwrap().center();
        cx.simulate_click(viewed, gpui::Modifiers::default());
        let until = |cx: &mut VisualTestContext, wanted: &str| {
            crate::test_support::until(|| {
                settle(cx);
                words(&view, cx) == wanted
            })
        };
        assert!(until(cx, "no change since you looked"), "{}", words(&view, cx));
        assert!(cx.debug_bounds("diff-hunk-0-0").is_none(), "viewed: closed");
        // The agent's next round, not committed: only that is to look at.
        let long = std::fs::read_to_string(worktree.join("long.txt")).unwrap();
        crate::test_support::write(worktree.join("long.txt"), long.replace("line 30\n", "line thirty\n"));
        view.update(cx, |view, cx| view.read(cx));
        assert!(until(cx, "+1 \u{2212}1 since you looked"), "{}", words(&view, cx));
        assert!(cx.debug_bounds("diff-hunk-0-0").is_some() && cx.debug_bounds("diff-hunk-0-1").is_none(), "one hunk");
        // The whole branch: both changes.
        let whole = cx.debug_bounds("diff-whole").expect("the toggle").center();
        cx.simulate_click(whole, gpui::Modifiers::default());
        settle(cx);
        assert_eq!(words(&view, cx), "+2 \u{2212}2");
        assert!(cx.debug_bounds("diff-hunk-0-1").is_some(), "both hunks");
    }

    #[gpui::test]
    fn files_come_by_path_whatever_the_task_file_says_tests_and_generated_ones_folded(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[(
            "boards/b/api-task.md",
            "---\nstatus: review\nrepos: [github.com/org/api]\n---\n# Api\n\n## Implementation\nA new fn.\n\nRead in this order:\n1. `new.rs`: the new fn\n",
        )]);
        let worktree = a_task_with_changes(&vault);
        std::fs::create_dir_all(worktree.join("tests")).unwrap();
        std::fs::write(worktree.join("tests/new_test.rs"), "#[test]\nfn t() {}\n").unwrap();
        std::fs::write(worktree.join("Cargo.lock"), "version = 4\n").unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("api-task"))));
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-g");
        let view = diff_shown(&workspace, cx);
        let headers: Vec<String> = (0..4).map(|at| view.read_with(cx, |view, _| view.header_text(at))).collect();
        assert_eq!(
            headers,
            [
                "Cargo.lock +1 \u{b7} folded: generated",
                "long.txt +1 \u{2212}1",
                "new.rs +1",
                "tests/new_test.rs +2 \u{b7} folded: tests",
            ],
            "by path: a list in ## Implementation is the agent's to write and yours to read"
        );
        assert!(cx.debug_bounds("diff-hunk-1-0").is_some() && cx.debug_bounds("diff-hunk-2-0").is_some());
        assert!(cx.debug_bounds("diff-hunk-0-0").is_none() && cx.debug_bounds("diff-hunk-3-0").is_none(), "folded");
        assert!(cx.debug_bounds("diff-viewed-3").is_none(), "nothing to mark on a folded file");
    }

    #[gpui::test]
    fn with_since_you_looked_and_a_fold_off_in_settings_the_diff_opens_so(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[(
            "boards/b/api-task.md",
            "---\nstatus: review\nrepos: [github.com/org/api]\n---\n# Api\n",
        )]);
        let worktree = a_task_with_changes(&vault);
        std::fs::create_dir_all(worktree.join("tests")).unwrap();
        std::fs::write(worktree.join("tests/new_test.rs"), "#[test]\nfn t() {}\n").unwrap();
        std::fs::write(worktree.join("Cargo.lock"), "version = 4\n").unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("api-task"))));
        let boards =
            atelier_core::settings::Boards { since_you_looked: false, fold_tests: false, ..Default::default() };
        cx.update(|_, cx| crate::prefs::know(boards, None, cx));
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-g");
        let view = diff_shown(&workspace, cx);
        assert_eq!(view.read_with(cx, |view, _| view.comparing()), crate::diff_pane::Compare::WholeBranch);
        let headers: Vec<String> = (0..4).map(|at| view.read_with(cx, |view, _| view.header_text(at))).collect();
        assert!(headers.contains(&"tests/new_test.rs +2".to_string()), "tests open: {headers:?}");
        assert!(headers.contains(&"Cargo.lock +1 \u{b7} folded: generated".to_string()), "generated still folded");
    }

    #[gpui::test]
    fn lines_selected_go_to_the_agent_with_a_note(cx: &mut TestAppContext) {
        use atelier_core::agents::{Detail, Report};
        let vault = TempDir::vault(&[(
            "boards/b/api-task.md",
            "---\nstatus: review\nrepos: [github.com/org/api]\n---\n# Api\n",
        )]);
        a_task_with_changes(&vault);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("api-task"))));
        // Its space open, its shell started and drawn.
        let started = until(cx, &|cx| {
            let space = workspace.read_with(cx, |w, _| w.space(&task("api-task")).cloned());
            let terminal = space.and_then(|space| space.read_with(cx, |space, _| space.terminal(PaneId(0)).cloned()));
            terminal.is_some_and(|terminal| !terminal.read_with(cx, |t, _| t.screen_text()).trim().is_empty())
        });
        assert!(started, "the space's shell said something");
        // An agent at work in the space's first pane.
        let agents = workspace.read_with(cx, |w, cx| w.model.read(cx).agents().clone());
        agents.update(cx, |agents, cx| {
            let claude = Detail { harness: Some("claude".into()), ..Detail::default() };
            let now = std::time::SystemTime::now();
            agents.report_with(&task("api-task"), PaneId(0), Report::Working, claude, now, cx).unwrap();
        });
        cx.simulate_keystrokes("cmd-shift-g");
        let view = diff_shown(&workspace, cx);
        // long.txt's `line twenty` and the line after it: a click, then a shift-click.
        let first = cx.debug_bounds("diff-line-0-0-4").expect("line twenty").center();
        cx.simulate_click(first, gpui::Modifiers::default());
        let second = cx.debug_bounds("diff-line-0-0-5").unwrap().center();
        cx.simulate_click(second, gpui::Modifiers::shift());
        settle(cx);
        cx.simulate_keystrokes("cmd-l");
        settle(cx);
        assert!(cx.debug_bounds("diff-composer").is_some(), "under the lines selected");
        let composing = view.read_with(cx, |view, _| view.composing());
        assert_eq!(composing.as_deref(), Some("long.txt:20\u{2013}21"));
        cx.simulate_input("Why here?");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(cx.debug_bounds("diff-composer").is_none(), "sent");
        let terminal = workspace
            .read_with(cx, |w, cx| w.space(&task("api-task")).unwrap().read(cx).terminal(PaneId(0)).cloned().unwrap());
        // The agent's tab in front, to read what it got.
        let space = workspace.read_with(cx, |w, _| w.space(&task("api-task")).cloned().unwrap());
        space.update_in(cx, |space, window, cx| space.focus_pane_at(PaneId(0), window, cx));
        let typed = crate::test_support::until(|| {
            settle(cx);
            let screen: String = terminal.read_with(cx, |t, _| t.screen_text()).lines().map(str::trim_end).collect();
            screen.contains("long.txt:20\u{2013}21 Why here?")
        });
        let screen = terminal.read_with(cx, |t, _| t.screen_text());
        assert!(typed, "typed into the agent's pane: {screen:?}");
    }

    #[gpui::test]
    fn a_message_sent_is_typed_into_the_task_s_agent_or_said_why_not(cx: &mut TestAppContext) {
        use atelier_core::agents::{Detail, Report};
        use atelier_core::protocol::{Reply, Request};
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        let send = || Request::Send { task: task("drag-cards"), text: "/quality-check and report".into() };
        let refused = |answer: &std::rc::Rc<std::cell::RefCell<Option<atelier_core::protocol::Response>>>| {
            answer.borrow().clone().unwrap().unwrap_err().message
        };
        let closed = refused(&ask_live(&workspace, send(), cx));
        assert!(closed.contains("not open"), "no space, no agent: {closed}");
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("drag-cards"), window, cx));
        let space = until_started(&workspace, cx, "drag-cards");
        let terminal = space.read_with(cx, |space, _| space.terminal(PaneId(0)).cloned().unwrap());
        let started = until(cx, &|cx| !terminal.read_with(cx, |t, _| t.screen_text()).trim().is_empty());
        assert!(started, "the space's shell said something");
        let no_agent = refused(&ask_live(&workspace, send(), cx));
        assert!(no_agent.contains("no agent"), "a shell is not an agent: {no_agent}");
        let agents = workspace.read_with(cx, |w, cx| w.model.read(cx).agents().clone());
        agents.update(cx, |agents, cx| {
            let claude = Detail { harness: Some("claude".into()), ..Detail::default() };
            let now = std::time::SystemTime::now();
            agents.report_with(&task("drag-cards"), PaneId(0), Report::Working, claude, now, cx).unwrap();
        });
        let sent = ask_live(&workspace, send(), cx).borrow().clone();
        assert!(matches!(&sent, Some(Ok(Reply::Said { text })) if text.starts_with("sent to ")), "{sent:?}");
        let typed =
            until(cx, &|cx| terminal.read_with(cx, |t, _| t.screen_text()).contains("/quality-check and report"));
        let screen = terminal.read_with(cx, |t, _| t.screen_text());
        assert!(typed, "typed into the agent's pane: {screen:?}");
    }

    #[gpui::test]
    fn linking_a_folder_brings_the_repo_in(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[("boards/b/web-task.md", "---\nstatus: todo\nrepos: [github.com/org/web]\n---\n# Web\n")]);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("web-task"), window, cx));
        until_started(&workspace, cx, "web-task");
        let web = vault.0.join("src/web");
        std::fs::create_dir_all(&web).unwrap();
        git(&web, &["init", "-q"]);
        std::fs::write(web.join("README"), "web\n").unwrap();
        git(&web, &["add", "README"]);
        git(&web, &["commit", "-q", "-m", "first"]);
        git(&web, &["remote", "add", "origin", "git@github.com:org/web.git"]);
        workspace.update(cx, |w, cx| w.link_repo(&task("web-task"), "github.com/org/web", web.clone(), cx));
        let linked = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, _| w.folder(&task("web-task")).is_some_and(|f| f.missing.is_empty()))
        };
        crate::test_support::until(|| {
            settle(cx);
            linked(cx)
        });
        assert!(linked(cx), "{:?}", workspace.read_with(cx, |w, _| w.folder(&task("web-task")).cloned()));
        assert!(root_work(&vault).join("b/web-task/web/README").is_file(), "its worktree added");
    }

    #[gpui::test]
    fn a_repo_not_on_this_machine_is_said_and_the_task_opens_in_its_folder(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[("boards/b/web-task.md", "---\nstatus: todo\nrepos: [github.com/org/web]\n---\n# Web\n")]);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("web-task"), window, cx));
        let space = until_started(&workspace, cx, "web-task");
        let folder = workspace.read_with(cx, |w, _| w.folder(&task("web-task")).cloned()).expect("its folder");
        assert_eq!(folder.missing, ["github.com/org/web"]);
        assert_eq!(space.read_with(cx, |s, _| s.first_folder()), Some(root_work(&vault).join("b/web-task")));
    }

    #[gpui::test]
    fn copies_are_lightened_a_minute_after_launch_then_once_a_day(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, done]\n"),
            ("boards/b/landed.md", "---\nstatus: done\nrepos: [github.com/org/api]\n---\n# Done\n"),
        ]);
        known_clone(&vault, "api");
        let (workspace, cx) = workspace(cx, &vault, None);
        let machine = workspace.read_with(cx, |w, _| w.machine.clone());
        let copy = root_work(&vault).join("b/landed/api");
        let make = || {
            atelier_core::task_folder::make(&vault.0, &machine, "b", &task("landed"), &["github.com/org/api".into()])
        };
        let gone = |cx: &mut VisualTestContext| {
            for _ in 0..300 {
                settle(cx);
                if !copy.exists() {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            false
        };
        make();
        cx.executor().advance_clock(lighten::FIRST_AFTER - std::time::Duration::from_secs(1));
        settle(cx);
        assert!(copy.exists(), "launch settles first");
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        assert!(gone(cx), "a minute after launch");
        make();
        cx.executor().advance_clock(lighten::EVERY - std::time::Duration::from_secs(1));
        settle(cx);
        assert!(copy.exists(), "not before a day has passed");
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        assert!(gone(cx), "then once a day");
    }

    #[gpui::test]
    fn a_landed_done_task_s_copy_goes_unless_its_space_is_open(cx: &mut TestAppContext) {
        let done = "---\nstatus: done\nrepos: [github.com/org/api]\n---\n# Done\n";
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, done]\n"),
            ("boards/b/landed.md", done),
            ("boards/b/looked-at.md", done),
        ]);
        known_clone(&vault, "api");
        let (workspace, cx) = workspace(cx, &vault, None);
        let machine = workspace.read_with(cx, |w, _| w.machine.clone());
        let repos = ["github.com/org/api".to_string()];
        // Both copies made, their branches no further than main: landed.
        atelier_core::task_folder::make(&vault.0, &machine, "b", &task("landed"), &repos);
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("looked-at"), window, cx));
        until_started(&workspace, cx, "looked-at");
        let pass = workspace.update(cx, |w, cx| w.lighten_copies(cx));
        let finished = std::rc::Rc::new(std::cell::Cell::new(false));
        let heard = finished.clone();
        cx.spawn(async move |_| {
            pass.await;
            heard.set(true);
        })
        .detach();
        for _ in 0..300 {
            settle(cx);
            if finished.get() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(finished.get(), "the pass ended");
        assert!(!root_work(&vault).join("b/landed/api").exists(), "a landed done task's copy went");
        assert!(root_work(&vault).join("b/looked-at/api/README").is_file(), "an open space's stays");
        let said = workspace.read_with(cx, |w, _| w.note().cloned());
        assert!(
            matches!(&said, Some(Note::Done { said, failed: None }) if said.ends_with("from a merged task's copy")),
            "{said:?}"
        );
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

    /// Asks the workspace what an agent asked over the socket: where its answer lands.
    fn ask_live(
        workspace: &Entity<Workspace>,
        request: atelier_core::protocol::Request,
        cx: &mut VisualTestContext,
    ) -> std::rc::Rc<std::cell::RefCell<Option<atelier_core::protocol::Response>>> {
        let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
        let landed = answer.clone();
        workspace.update_in(cx, |workspace, window, cx| {
            workspace.live(request, Box::new(move |response| *landed.borrow_mut() = Some(response)), window, cx)
        });
        answer
    }

    #[gpui::test]
    fn an_agent_s_live_requests_reach_its_task_s_space_without_moving_you(cx: &mut TestAppContext) {
        use atelier_core::protocol::{Reply, Request};
        use atelier_core::space::PaneId;
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        let not_open = ask_live(
            &workspace,
            Request::ReadPane { task: task("drag-cards"), caller: None, pane: Some(PaneId(0)), lines: 5 },
            cx,
        );
        let refused = not_open.borrow().clone().unwrap().unwrap_err();
        assert!(refused.message.contains("open_space"), "{}", refused.message);
        // Started for the agent, off screen: you stay on the board, and the agent hears its panes.
        let opened = ask_live(&workspace, Request::OpenSpace { task: task("drag-cards") }, cx);
        until_started(&workspace, cx, "drag-cards");
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "you stay where you are");
        let said = opened.borrow().clone();
        assert!(matches!(&said, Some(Ok(Reply::Said { text })) if text.contains("pane 0")), "{said:?}");
        let ran = ask_live(
            &workspace,
            Request::Run {
                task: task("drag-cards"),
                caller: Some(PaneId(0)),
                pane: None,
                command: "true".into(),
                name: None,
                now: false,
            },
            cx,
        );
        assert!(matches!(ran.borrow().clone(), Some(Ok(Reply::Pane { .. }))), "{:?}", ran.borrow());
        let missing = ask_live(&workspace, Request::OpenSpace { task: task("nope") }, cx);
        assert!(missing.borrow().clone().unwrap().is_err());
        // Agents' panes turned off in Settings › Agents: an agent started before is told so.
        cx.update(|_, cx| crate::prefs::know_agents(atelier_core::settings::Agents { open_panes: false }, cx));
        let run = Request::Run {
            task: task("drag-cards"),
            caller: Some(PaneId(0)),
            pane: None,
            command: "true".into(),
            name: None,
            now: false,
        };
        let open =
            Request::OpenPane { task: task("drag-cards"), caller: Some(PaneId(0)), down: false, cwd: None, name: None };
        for request in [run, open] {
            let refused = ask_live(&workspace, request, cx).borrow().clone().unwrap().unwrap_err();
            assert!(refused.message.contains("own shell"), "{}", refused.message);
        }
    }

    /// Waits for `done`, settling (`test_support::until`).
    fn until(cx: &mut VisualTestContext, done: &dyn Fn(&mut VisualTestContext) -> bool) -> bool {
        crate::test_support::until(|| {
            settle(cx);
            done(cx)
        })
    }

    /// A file of the vault, read; empty when it is not there.
    fn read(vault: &TempDir, path: &str) -> String {
        std::fs::read_to_string(vault.0.join(path)).unwrap_or_default()
    }

    /// The hook the confirmation asks about, as it says it (`2 of 2 · touch …`); none open.
    fn asked(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
        workspace.read_with(cx, |w, cx| w.confirming().map(|view| view.read(cx).asking()))
    }

    /// You move `fix-auth` to `to`, here (a drag, the task menu, ⌥← →).
    fn you_move(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, to: &str) {
        let model = workspace.read_with(cx, |w, _| w.model.clone());
        model.update(cx, |model, cx| model.move_task(&task("fix-auth"), to, cx));
    }

    #[gpui::test]
    fn the_agent_s_next_turn_hears_where_its_task_went_and_how_its_hooks_ended(cx: &mut TestAppContext) {
        use atelier_core::agents::{Detail, Report};
        use atelier_core::protocol::Reply;
        let (_vault, workspace, cx) = failing_move(cx);
        let space = workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).cloned().unwrap());
        let agents = workspace.read_with(cx, |w, cx| w.model.read(cx).agents().clone());
        let turn = |cx: &mut VisualTestContext| {
            let detail = Detail { turn: true, ..Detail::default() };
            let now = std::time::SystemTime::now();
            agents.update(cx, |agents, cx| {
                agents.report_with(&task("fix-auth"), PaneId(0), Report::Working, detail, now, cx)
            })
        };
        assert_eq!(turn(cx), Ok(Reply::Noted), "nothing happened yet");
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).is_some())));
        let Ok(Reply::Said { text }) = turn(cx) else { panic!("said nothing") };
        let (said, place) = text.split_once("failed (its output: pane ").unwrap_or_else(|| panic!("{text}"));
        assert_eq!(
            said,
            "Since your last turn, in Atelier: your task moved from doing to done, by the person; its hooks: \
             echo x >> $ATELIER_VAULT/first-ran ok, echo broke; test -f $ATELIER_VAULT/fixed "
        );
        let (pane, rest) = place.split_once(' ').unwrap();
        assert_eq!(
            rest,
            "of your space, read_pane reads it), touch $ATELIER_VAULT/third-ran not run; so it went back to doing.",
            "and that it went back"
        );
        // Never stored: read from the tab that shows it.
        let pane = PaneId(pane.parse().unwrap());
        let read = space.read_with(cx, |space, cx| space.read_pane(Some(PaneId(0)), Some(pane), 100, cx));
        assert!(matches!(&read, Ok(Reply::Said { text }) if text.contains("broke")), "{read:?}");
        assert_eq!(turn(cx), Ok(Reply::Noted), "once");
    }

    #[gpui::test]
    fn a_task_arriving_where_a_hook_once_failed_and_now_none_runs_is_no_longer_failed(cx: &mut TestAppContext) {
        // A move to done stopped by its hook; the hook since taken out of board.yml (David,
        // 8 December 2026: the dot stayed coral in done).
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, review, done]\n"),
            ("boards/b/fix-auth.md", "---\nstatus: review\n---\n# Fix auth\n"),
        ]);
        // As the app left it in David's vault: the merge failed, the push not run.
        let record = atelier_core::checks::path(&vault.0, &task("fix-auth"));
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        let failed = r#"{"schema":1,"column":"done","at":1796767070,"checks":[{"title":"merge into main","state":"failed"},{"title":"push","state":"not run"}],"stayed_in":null}"#;
        std::fs::write(&record, failed).unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        let failed_in_done = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| {
                let card = w.model.read(cx).checks(&task("fix-auth")).and_then(|checks| checks.card("done"));
                matches!(card, Some(atelier_core::checks::Card::Failed(_)))
            })
        };
        assert!(until(cx, &|cx| failed_in_done(cx)), "read as the vault opens");
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|_| read(&vault, "boards/b/fix-auth.md").contains("status: done")), "moved");
        assert!(until(cx, &|cx| !failed_in_done(cx)), "no check failed in done now: none ran");
    }

    #[gpui::test]
    fn a_hook_knows_which_app_s_socket_ran_it(cx: &mut TestAppContext) {
        // So `atl send` in a hook reaches the app whose task moved, even with two apps open.
        let dir = crate::test_support::SocketDir::new();
        let socket = crate::socket_server::AppSocket::start(&dir.socket()).unwrap();
        cx.update(|cx| cx.set_global(socket));
        let cmd = "echo \"$ATELIER_SOCKET\" > $ATELIER_VAULT/socket";
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                &format!("columns: [todo, review]\nhooks:\n  on_status:\n    review:\n    - cmd: {cmd}\n"),
            ),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        let trusted = atelier_core::hook_trust::Trusted { board: "b".into(), column: "review".into(), cmd: cmd.into() };
        atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        let (_workspace, cx) = workspace(cx, &vault, None);
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: review\n---\n# Fix auth\n");
        assert!(until(cx, &|_| read(&vault, "socket").ends_with('\n')), "the hook ran");
        assert_eq!(read(&vault, "socket").trim_end(), dir.socket().to_str().unwrap());
    }

    #[gpui::test]
    fn a_hook_finds_the_atl_beside_the_app(cx: &mut TestAppContext) {
        // As a pane does: a hook's `atl send` is this app's, never `command not found`.
        let cmd = "echo \"$PATH\" > $ATELIER_VAULT/path";
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                &format!("columns: [todo, review]\nhooks:\n  on_status:\n    review:\n    - cmd: {cmd}\n"),
            ),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        let trusted = atelier_core::hook_trust::Trusted { board: "b".into(), column: "review".into(), cmd: cmd.into() };
        atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        let (_workspace, cx) = workspace(cx, &vault, None);
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: review\n---\n# Fix auth\n");
        assert!(until(cx, &|_| read(&vault, "path").ends_with('\n')), "the hook ran");
        let bin = crate::shell::atl().parent().unwrap().to_string_lossy().into_owned();
        let path = read(&vault, "path");
        assert!(path.trim_end().split(':').any(|dir| dir == bin), "{bin} not in {path}");
    }

    #[gpui::test]
    fn a_task_landing_anywhere_runs_its_column_s_hooks_each_asked_until_trusted(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                "columns: [todo, doing, review, done]\nhooks:\n  on_status:\n    doing: [\"echo $TASK_ID > $ATELIER_VAULT/ran-doing\"]\n    review: [\"echo broke; exit 4\", \"touch $ATELIER_VAULT/never\"]\n    done: [\"echo $TASK_ID > $ATELIER_VAULT/ran-done\"]\n",
            ),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        // doing's hook trusted already: it runs unasked.
        let trusted = atelier_core::hook_trust::Trusted {
            board: "b".into(),
            column: "doing".into(),
            cmd: "echo $TASK_ID > $ATELIER_VAULT/ran-doing".into(),
        };
        atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        // Moved by someone else (atl, an agent, a pull, an editor): its hooks run all the same.
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: doing\n---\n# Fix auth\n");
        assert!(until(cx, &|_| read(&vault, "ran-doing").ends_with('\n')), "doing's ran unasked");
        assert_eq!(asked(&workspace, cx), None);
        // done's is not trusted: asked first, and trusted once you say so.
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: done\n---\n# Fix auth\n");
        assert!(until(cx, &|cx| asked(&workspace, cx).is_some()), "asked");
        assert!(!vault.0.join("ran-done").exists(), "not before you say");
        click_on(cx, "hook-confirm-trust");
        click_on(cx, "hook-confirm-run");
        assert!(until(cx, &|_| read(&vault, "ran-done").ends_with('\n')), "done's ran");
        let trust = atelier_core::hook_trust::load(&vault.0).unwrap();
        assert!(trust.trusts("b", "done", "echo $TASK_ID > $ATELIER_VAULT/ran-done"), "not asked again");
        // review's first fails: the rest do not run, and it is said.
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: review\n---\n# Fix auth\n");
        assert!(until(cx, &|cx| asked(&workspace, cx).is_some()));
        assert_eq!(asked(&workspace, cx).as_deref(), Some("1 of 2 \u{b7} echo broke; exit 4"));
        click_on(cx, "hook-confirm-run");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).is_some())));
        assert_eq!(asked(&workspace, cx), None, "the rest not asked");
        assert!(!vault.0.join("never").exists(), "nor run");
    }

    #[gpui::test]
    fn a_hook_of_several_lines_is_asked_about_whole_within_the_window(cx: &mut TestAppContext) {
        let script: String = (1..=60).map(|n| format!("        echo {n}\n")).collect();
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                &format!("columns: [todo, done]\nhooks:\n  on_status:\n    done:\n      - |\n{script}"),
            ),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, None);
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|cx| asked(&workspace, cx).is_some()), "asked");
        assert_eq!(asked(&workspace, cx).as_deref(), Some("1 of 1 \u{b7} echo 1 \u{2026}"), "by its first line");
        let command = cx.debug_bounds("hook-confirm-command").expect("its command, shown");
        assert!(f32::from(command.size.height) <= layout::HOOK_CONFIRM_COMMAND_MAX, "{command:?}");
        let sheet = cx.debug_bounds("hook-confirm").unwrap();
        let window = cx.update(|window, _| window.viewport_size());
        assert!(sheet.bottom() <= window.height, "{sheet:?} in {window:?}");
    }

    #[gpui::test]
    fn with_confirming_off_in_settings_hooks_just_run(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                "columns: [todo, done]\nhooks:\n  on_status:\n    done: [\"touch $ATELIER_VAULT/ran-done\"]\n",
            ),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, None);
        let boards = atelier_core::settings::Boards { confirm_hooks: false, ..Default::default() };
        cx.update(|_, cx| crate::prefs::know(boards, None, cx));
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: done\n---\n# Fix auth\n");
        assert!(until(cx, &|cx| vault.0.join("ran-done").exists() || asked(&workspace, cx).is_some()));
        assert_eq!(asked(&workspace, cx), None, "never asked");
        assert!(vault.0.join("ran-done").exists(), "it just ran");
    }

    #[gpui::test]
    fn a_confirmation_an_agent_caused_never_takes_your_keys_and_a_click_gives_them(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                "columns: [todo, done]\nhooks:\n  on_status:\n    done: [\"touch $ATELIER_VAULT/ran-done\"]\n",
            ),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("fix-auth"))));
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).is_some())));
        let confirm_has_keys = |cx: &mut VisualTestContext| {
            let confirm = workspace.read_with(cx, |w, _| w.confirming().cloned()).expect("asked");
            cx.update(|window, cx| confirm.read(cx).focus_handle(cx).is_focused(window))
        };
        // An agent moves it: asked, your keys stay where they were.
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: done\n---\n# Fix auth\n");
        assert!(until(cx, &|cx| asked(&workspace, cx).is_some()));
        assert!(!confirm_has_keys(cx), "an agent's move");
        click_on(cx, "hook-confirm");
        assert!(confirm_has_keys(cx), "a click in it gives it the keys");
        click_on(cx, "hook-confirm-cancel");
        settle(cx);
        // You move it: you are expecting the question, so it takes them.
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: todo\n---\n# Fix auth\n");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, cx| {
            w.model.read(cx).vault().find(&task("fix-auth")).is_ok_and(|(_, t)| t.status.as_deref() == Some("todo"))
                && !w.is_moving(&task("fix-auth"))
        })));
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|cx| asked(&workspace, cx).is_some()));
        assert!(confirm_has_keys(cx), "your move");
    }

    #[gpui::test]
    fn a_move_an_agent_makes_meanwhile_runs_its_hooks_after_yours(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                "columns: [todo, doing, review]\nhooks:\n  on_status:\n    doing: [\"touch $ATELIER_VAULT/ran-doing\"]\n    review: [\"touch $ATELIER_VAULT/ran-review\"]\n",
            ),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("fix-auth"))));
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).is_some())));
        // You move it on: written at once, doing's hook asks.
        you_move(&workspace, cx, "doing");
        let doing = "1 of 1 \u{b7} touch $ATELIER_VAULT/ran-doing";
        assert!(until(cx, &|cx| asked(&workspace, cx).as_deref() == Some(doing)));
        assert!(read(&vault, "boards/b/fix-auth.md").contains("status: doing"), "moved before its hooks");
        // Meanwhile its agent moves it to review: a move like yours, its hooks after yours.
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: review\n---\n# Fix auth\n");
        for _ in 0..10 {
            settle(cx);
        }
        assert_eq!(asked(&workspace, cx).as_deref(), Some(doing), "yours is asked about still");
        click_on(cx, "hook-confirm-run");
        let review = "1 of 1 \u{b7} touch $ATELIER_VAULT/ran-review";
        assert!(until(cx, &|cx| asked(&workspace, cx).as_deref() == Some(review)), "then the agent's");
        assert!(vault.0.join("ran-doing").exists());
        click_on(cx, "hook-confirm-run");
        assert!(until(cx, &|cx| !workspace.read_with(cx, |w, _| w.is_moving(&task("fix-auth")))));
        assert!(vault.0.join("ran-review").exists());
        assert!(read(&vault, "boards/b/fix-auth.md").contains("status: review"), "never written over");
    }

    #[gpui::test]
    fn a_hook_that_fails_while_the_next_move_waits_leaves_nothing_to_retry(cx: &mut TestAppContext) {
        // Ends with its vault too: a test that fails before saying go leaves nothing running.
        let doing = "until test -f $ATELIER_VAULT/go || ! test -d $ATELIER_VAULT; do sleep 0.05; done; exit 1";
        let review = "touch $ATELIER_VAULT/ran-review";
        let config = format!(
            "columns: [todo, doing, review]\nhooks:\n  on_status:\n    doing: [\"{doing}\"]\n    review: [\"{review}\"]\n"
        );
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", config.as_str()),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        for (column, cmd) in [("doing", doing), ("review", review)] {
            let trusted =
                atelier_core::hook_trust::Trusted { board: "b".into(), column: column.into(), cmd: cmd.into() };
            atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        }
        let (workspace, cx) = workspace(cx, &vault, None);
        you_move(&workspace, cx, "doing");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.is_moving(&task("fix-auth")))));
        // Its agent moves it on while doing's hook runs; then that hook fails.
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: review\n---\n# Fix auth\n");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.moves_next.contains_key(&task("fix-auth")))));
        crate::test_support::write(vault.0.join("go"), "");
        assert!(until(cx, &|_| vault.0.join("ran-review").exists()), "review's ran, in its turn");
        assert!(
            workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).is_none()),
            "moved on: doing's failure is not to retry over review's"
        );
        assert!(read(&vault, "boards/b/fix-auth.md").contains("status: review"), "the later move wins: not moved back");
    }

    #[gpui::test]
    fn a_move_made_as_a_hook_runs_waits_its_turn_and_the_same_move_runs_once(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                "columns: [todo, doing, review]\nhooks:\n  on_status:\n    doing: [\"sleep 1; echo x >> $ATELIER_VAULT/ran-doing\"]\n    review: [\"touch $ATELIER_VAULT/ran-review\"]\n",
            ),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        let trusted = atelier_core::hook_trust::Trusted {
            board: "b".into(),
            column: "doing".into(),
            cmd: "sleep 1; echo x >> $ATELIER_VAULT/ran-doing".into(),
        };
        atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("fix-auth"))));
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).is_some())));
        let idle = |cx: &mut VisualTestContext| !workspace.read_with(cx, |w, _| w.is_moving(&task("fix-auth")));
        // Yours to doing, its hook running; its agent moves it there too: one move, one run.
        you_move(&workspace, cx, "doing");
        assert!(until(cx, &|cx| !idle(cx)));
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: doing\n---\n# Fix auth\n");
        assert!(until(cx, &idle));
        assert_eq!(read(&vault, "ran-doing"), "x\n", "run once");
        // Back to todo, yours again; moved to review while doing's hook runs.
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: todo\n---\n# Fix auth\n");
        assert!(until(cx, &|cx| idle(cx)
            && workspace.read_with(cx, |w, cx| {
                w.model.read(cx).vault().find(&task("fix-auth")).is_ok_and(|(_, t)| t.status.as_deref() == Some("todo"))
            })));
        you_move(&workspace, cx, "doing");
        assert!(until(cx, &|cx| !idle(cx)));
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: review\n---\n# Fix auth\n");
        let review = "1 of 1 \u{b7} touch $ATELIER_VAULT/ran-review";
        assert!(until(cx, &|cx| asked(&workspace, cx).as_deref() == Some(review)));
        // Doing's hook ends meanwhile: the agent's move asks, its hook never skipped.
        assert!(until(cx, &|_| read(&vault, "ran-doing") == "x\nx\n"));
        for _ in 0..10 {
            settle(cx);
        }
        assert_eq!(asked(&workspace, cx).as_deref(), Some(review));
        assert!(!idle(cx), "the agent's move still waits on you, its hook not skipped");
        assert!(!vault.0.join("ran-review").exists());
    }

    #[gpui::test]
    fn your_move_is_written_first_its_hooks_run_after_and_cancel_leaves_it_there(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                "columns: [todo, doing, done]\nhooks:\n  on_status:\n    done:\n      - name: tests\n        cmd: touch $ATELIER_VAULT/ran-tests\n      - touch $ATELIER_VAULT/ran-push\n",
            ),
            ("boards/b/fix-auth.md", "---\nstatus: doing\n---\n# Fix auth\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("fix-auth"))));
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).is_some())));
        let status = |vault: &TempDir| read(vault, "boards/b/fix-auth.md").contains("status: done");
        you_move(&workspace, cx, "done");
        assert_eq!(column(&workspace, cx), "done", "on the board in the frame you let go");
        assert!(until(cx, &|cx| asked(&workspace, cx).is_some()));
        assert!(status(&vault), "written before any hook runs");
        assert_eq!(asked(&workspace, cx).as_deref(), Some("1 of 2 \u{b7} tests"));
        cx.simulate_keystrokes("cmd-enter");
        assert!(
            until(cx, &|cx| asked(&workspace, cx).as_deref() == Some("2 of 2 \u{b7} touch $ATELIER_VAULT/ran-push"))
        );
        click_on(cx, "hook-confirm-cancel");
        settle(cx);
        assert!(vault.0.join("ran-tests").exists() && !vault.0.join("ran-push").exists());
        assert!(status(&vault), "cancelled: it stays where you put it");
        let card = workspace.read_with(cx, |w, cx| w.model.read(cx).checks(&task("fix-auth")).unwrap().card("done"));
        assert_eq!(card, Some(atelier_core::checks::Card::Said("1 of 2 checks ran".into())));
        let back_in_doing = |cx: &mut VisualTestContext| {
            crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: doing\n---\n# Fix auth\n");
            assert!(until(cx, &|cx| column(&workspace, cx) == "doing"));
        };
        // Again, the first trusted on the way: the second asked, then run.
        back_in_doing(cx);
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|cx| asked(&workspace, cx).is_some()));
        click_on(cx, "hook-confirm-trust");
        cx.simulate_keystrokes("cmd-enter");
        assert!(
            until(cx, &|cx| asked(&workspace, cx).as_deref() == Some("2 of 2 \u{b7} touch $ATELIER_VAULT/ran-push"))
        );
        cx.simulate_keystrokes("cmd-enter");
        assert!(until(cx, &|_| vault.0.join("ran-push").exists()));
        // Back to doing by hand, then on again: the first is trusted, only the second is asked.
        back_in_doing(cx);
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|cx| asked(&workspace, cx).is_some()));
        assert_eq!(asked(&workspace, cx).as_deref(), Some("2 of 2 \u{b7} touch $ATELIER_VAULT/ran-push"));
    }

    /// `fix-auth`'s card: its dot and what it says it is doing.
    fn card(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (RowState, Option<String>) {
        workspace.read_with(cx, |w, cx| {
            let board = w.board().read(cx);
            let row = board.columns().iter().flat_map(|c| c.rows.iter()).find(|r| r.id.as_str() == "fix-auth");
            let row = row.unwrap();
            (row.state, row.doing.as_ref().map(|doing| doing.word.clone()))
        })
    }

    #[gpui::test]
    fn while_its_hooks_run_a_task_breathes_violet_in_its_new_column_whoever_moved_it(cx: &mut TestAppContext) {
        // Runs until told to end, or its vault is gone: never past its test.
        let hook = "until test -f $ATELIER_VAULT/go || ! test -d $ATELIER_VAULT; do sleep 0.05; done";
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                &*format!(
                    "columns: [todo, doing, done]\nhooks:\n  on_status:\n    done:\n      - name: push\n        cmd: {hook}\n"
                ),
            ),
            ("boards/b/fix-auth.md", "---\nstatus: doing\n---\n# Fix auth\n"),
        ]);
        let trusted = atelier_core::hook_trust::Trusted { board: "b".into(), column: "done".into(), cmd: hook.into() };
        atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        let in_done = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| {
                let board = w.board().read(cx);
                board.columns().iter().any(|c| c.name == "done" && c.rows.iter().any(|r| r.id.as_str() == "fix-auth"))
            })
        };
        for mover in ["you", "an agent"] {
            std::fs::remove_file(vault.0.join("go")).ok();
            match mover {
                "you" => you_move(&workspace, cx, "done"),
                _ => crate::test_support::write(
                    vault.0.join("boards/b/fix-auth.md"),
                    "---\nstatus: done\n---\n# Fix auth\n",
                ),
            }
            assert!(until(cx, &|cx| card(&workspace, cx).0 == RowState::Automating), "{mover}: violet");
            assert!(in_done(cx), "{mover}: in done while its hook runs");
            assert_eq!(card(&workspace, cx).1.as_deref(), Some("push"), "{mover}: the hook running, as its word");
            // An agent at work says so first.
            let agents = workspace.read_with(cx, |w, cx| w.model.read(cx).agents().clone());
            let (now, working) = (std::time::SystemTime::now(), atelier_core::agents::Report::Working);
            agents.update(cx, |agents, cx| {
                agents.opened(&task("fix-auth"), PaneId(3));
                agents.report(&task("fix-auth"), PaneId(3), working, now, cx).unwrap()
            });
            assert!(until(cx, &|cx| card(&workspace, cx).0 == RowState::Working), "{mover}: lime first");
            agents.update(cx, |agents, cx| agents.quit(&task("fix-auth"), PaneId(3), cx));
            assert!(until(cx, &|cx| card(&workspace, cx).0 == RowState::Automating), "{mover}: violet again");
            // The hook ends: quiet (done, the last column).
            crate::test_support::write(vault.0.join("go"), "");
            assert!(until(cx, &|cx| card(&workspace, cx).0 == RowState::Done), "{mover}: quiet once it ended");
            crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: doing\n---\n# Fix auth\n");
            assert!(until(cx, &|cx| !in_done(cx) && !workspace.read_with(cx, |w, _| w.is_moving(&task("fix-auth")))));
        }
    }

    /// A vault whose `done` runs three trusted hooks, the second failing until `fixed` exists;
    /// `fix-auth` in doing, its space open.
    fn failing_move(cx: &mut TestAppContext) -> (TempDir, Entity<Workspace>, &mut VisualTestContext) {
        let hooks = [
            "echo x >> $ATELIER_VAULT/first-ran",
            "echo broke; test -f $ATELIER_VAULT/fixed",
            "touch $ATELIER_VAULT/third-ran",
        ];
        let listed: String = hooks.iter().map(|hook| format!("      - {hook}\n")).collect();
        let config = format!("columns: [todo, doing, done]\nhooks:\n  on_status:\n    done:\n{listed}");
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", config.as_str()),
            ("boards/b/fix-auth.md", "---\nstatus: doing\n---\n# Fix auth\n"),
        ]);
        for cmd in hooks {
            let trusted =
                atelier_core::hook_trust::Trusted { board: "b".into(), column: "done".into(), cmd: cmd.into() };
            atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        }
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("fix-auth"))));
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).is_some())));
        (vault, workspace, cx)
    }

    /// `fix-auth`'s column, as the board shows it.
    fn column(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
        workspace.read_with(cx, |w, cx| {
            let vault = w.model.read(cx).vault();
            vault.find(&task("fix-auth")).map(|(b, t)| b.column_of(t).to_string()).unwrap_or_default()
        })
    }

    #[gpui::test]
    fn a_failed_hook_moves_the_task_back_coral_there_and_retry_moves_it_again_from_that_hook(cx: &mut TestAppContext) {
        let (vault, workspace, cx) = failing_move(cx);
        let status =
            |vault: &TempDir, column: &str| read(vault, "boards/b/fix-auth.md").contains(&format!("status: {column}"));
        let lines = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.model.read(cx).checks(&task("fix-auth")).map(|checks| checks.lines()))
        };
        let space = workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).cloned().unwrap());
        for mover in ["you", "an agent"] {
            for file in ["first-ran", "third-ran", "fixed"] {
                std::fs::remove_file(vault.0.join(file)).ok();
            }
            match mover {
                "you" => you_move(&workspace, cx, "done"),
                _ => crate::test_support::write(
                    vault.0.join("boards/b/fix-auth.md"),
                    "---\nstatus: done\n---\n# Fix auth\n",
                ),
            }
            assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).is_some())));
            assert!(until(cx, &|_| status(&vault, "doing")), "{mover}: written back where it came from");
            assert_eq!(column(&workspace, cx), "doing", "{mover}: on the board too");
            assert!(!vault.0.join("third-ran").exists(), "{mover}: the rest not run");
            assert_eq!(card(&workspace, cx).0, RowState::Failed, "{mover}: coral, back in doing");
            let back = workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).and_then(|s| s.back.clone()));
            assert_eq!(back.as_deref(), Some("doing"));
            for _ in 0..10 {
                settle(cx);
            }
            assert_eq!(asked(&workspace, cx), None, "{mover}: going back sets nothing off");
            assert!(!workspace.read_with(cx, |w, _| w.is_moving(&task("fix-auth"))));
            let failed = lines(&workspace, cx).unwrap();
            assert_eq!(failed.iter().map(|(_, failed)| *failed).collect::<Vec<_>>(), [false, true, false]);
            assert!(failed[0].0.starts_with('\u{2713}') && failed[2].0.ends_with("not run"), "{failed:?}");
            let output = space.read_with(cx, |space, cx| space.check_output(cx));
            assert!(output.is_some_and(|output| output.contains("broke")), "{mover}: its output, as a tab");
            // Fixed, then ⌘↵, retry: moved to done again, on from the hook that failed.
            crate::test_support::write(vault.0.join("fixed"), "");
            cx.simulate_keystrokes("cmd-enter");
            assert!(until(cx, &|_| vault.0.join("third-ran").exists()), "{mover}: the rest ran");
            assert!(until(cx, &|_| status(&vault, "done")), "{mover}: moved again");
            assert_eq!(read(&vault, "first-ran"), "x\n", "{mover}: the first ran once");
            let said = |cx: &mut VisualTestContext| {
                workspace.read_with(cx, |w, cx| w.model.read(cx).checks(&task("fix-auth")).and_then(|c| c.card("done")))
            };
            let passed = Some(atelier_core::checks::Card::Said("\u{2713} 3 checks".into()));
            assert!(until(cx, &|cx| said(cx) == passed), "{mover}: retried, all passed");
            assert_eq!(card(&workspace, cx).0, RowState::Done, "{mover}: quiet");
            assert_eq!(space.read_with(cx, |space, cx| space.check_output(cx)), None, "{mover}: its output let go");
            // Back in doing, for the next mover.
            crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: doing\n---\n# Fix auth\n");
            assert!(until(cx, &|cx| column(&workspace, cx) == "doing"
                && !workspace.read_with(cx, |w, _| w.is_moving(&task("fix-auth")))));
        }
    }

    #[gpui::test]
    fn move_anyway_puts_the_task_where_it_was_moved_and_runs_nothing_more(cx: &mut TestAppContext) {
        let (vault, workspace, cx) = failing_move(cx);
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).is_some())));
        assert!(until(cx, &|_| read(&vault, "boards/b/fix-auth.md").contains("status: doing")), "back");
        workspace.update_in(cx, |w, window, cx| w.move_anyway(&task("fix-auth"), window, cx));
        assert_eq!(column(&workspace, cx), "done", "at once");
        assert!(until(cx, &|_| read(&vault, "boards/b/fix-auth.md").contains("status: done")), "written");
        for _ in 0..10 {
            settle(cx);
        }
        assert!(!vault.0.join("third-ran").exists(), "the rest not run");
        assert_eq!(read(&vault, "first-ran"), "x\n", "nor the first again");
        assert!(!workspace.read_with(cx, |w, _| w.is_moving(&task("fix-auth"))), "nothing set off");
        assert!(workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).is_none()), "let go");
        // What failed is said where they ran, no longer in doing.
        let card_in = |column: &'static str, cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.model.read(cx).checks(&task("fix-auth")).unwrap().card(column))
        };
        assert!(matches!(card_in("done", cx), Some(atelier_core::checks::Card::Failed(_))));
        assert_eq!(card_in("doing", cx), None);
    }

    #[gpui::test]
    fn a_failed_move_with_nowhere_to_go_back_to_stays_said_and_move_anyway_leaves_it(cx: &mut TestAppContext) {
        let hook = "until test -f $ATELIER_VAULT/go; do sleep 0.05; done; exit 1";
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                &*format!("columns: [todo, doing, done]\nhooks:\n  on_status:\n    done: [\"{hook}\"]\n"),
            ),
            ("boards/b/fix-auth.md", "---\nstatus: doing\n---\n# Fix auth\n"),
        ]);
        let trusted = atelier_core::hook_trust::Trusted { board: "b".into(), column: "done".into(), cmd: hook.into() };
        atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("fix-auth"))));
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|cx| card(&workspace, cx).0 == RowState::Automating), "its hook runs");
        // doing goes from the board while the hook runs: nowhere to go back to.
        vault.write(
            "boards/b/board.yml",
            &format!("columns: [todo, done]\nhooks:\n  on_status:\n    done: [\"{hook}\"]\n"),
        );
        let columns = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.model.read(cx).vault().board("b").map(|b| b.config().columns.len()))
        };
        assert!(until(cx, &|cx| columns(cx) == Some(2)));
        crate::test_support::write(vault.0.join("go"), "");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).is_some())));
        let stopped = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).map(|s| (s.heading(), s.back.clone())))
        };
        assert_eq!(stopped(cx), Some(("In done:".to_string(), None)), "it stays, and says so");
        assert_eq!(column(&workspace, cx), "done");
        // Nothing to move anyway: the failure stays, to retry.
        workspace.update_in(cx, |w, window, cx| w.move_anyway(&task("fix-auth"), window, cx));
        assert_eq!(stopped(cx), Some(("In done:".to_string(), None)), "not let go");
    }

    #[gpui::test]
    fn a_task_moved_on_otherwise_lets_its_stopped_move_and_its_output_go(cx: &mut TestAppContext) {
        let (vault, workspace, cx) = failing_move(cx);
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).is_some())));
        let space = workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).cloned().unwrap());
        assert!(space.read_with(cx, |space, cx| space.check_output(cx)).is_some());
        crate::test_support::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: todo\n---\n# Fix auth\n");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.stopped(&task("fix-auth")).is_none())));
        assert_eq!(space.read_with(cx, |space, cx| space.check_output(cx)), None, "nothing left to retry");
    }

    #[gpui::test]
    fn a_hook_s_output_goes_to_the_agent_with_what_failed(cx: &mut TestAppContext) {
        use atelier_core::agents::{Detail, Report};
        let (_vault, workspace, cx) = failing_move(cx);
        let space = workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).cloned().unwrap());
        let terminal = space.read_with(cx, |space, _| space.terminal(PaneId(0)).cloned().unwrap());
        assert!(until(cx, &|cx| !terminal.read_with(cx, |t, _| t.screen_text()).trim().is_empty()), "its shell up");
        let agents = workspace.read_with(cx, |w, cx| w.model.read(cx).agents().clone());
        agents.update(cx, |agents, cx| {
            let claude = Detail { harness: Some("claude".into()), ..Detail::default() };
            let now = std::time::SystemTime::now();
            agents.report_with(&task("fix-auth"), PaneId(0), Report::Working, claude, now, cx).unwrap();
        });
        you_move(&workspace, cx, "done");
        assert!(until(cx, &|cx| cx.debug_bounds("check-send").is_some()), "send to the agent, at its foot");
        click_on(cx, "check-send");
        space.update_in(cx, |space, window, cx| space.focus_pane_at(PaneId(0), window, cx));
        let typed = until(cx, &|cx| {
            let screen: String = terminal.read_with(cx, |t, _| t.screen_text()).lines().map(str::trim_end).collect();
            screen.contains("echo broke; test -f $ATELIER_VAULT/fixed") && screen.contains("broke")
        });
        assert!(typed, "{}", terminal.read_with(cx, |t, _| t.screen_text()));
    }

    #[gpui::test]
    fn a_hook_is_asked_about_only_once_the_window_is_free_and_trust_holds_for_the_moves_waiting(
        cx: &mut TestAppContext,
    ) {
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                "columns: [todo, done]\nhooks:\n  on_status:\n    done: [\"echo $TASK_ID >> $ATELIER_VAULT/ran\"]\n",
            ),
            ("boards/b/one.md", "---\nstatus: todo\n---\n# One\n"),
            ("boards/b/two.md", "---\nstatus: todo\n---\n# Two\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, None);
        // You are writing a new task: its ⌘↵ must never run a hook.
        cx.simulate_keystrokes("cmd-n");
        settle(cx);
        crate::test_support::write(vault.0.join("boards/b/one.md"), "---\nstatus: done\n---\n# One\n");
        crate::test_support::write(vault.0.join("boards/b/two.md"), "---\nstatus: done\n---\n# Two\n");
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.is_moving(&task("one")) && w.is_moving(&task("two")))));
        for _ in 0..30 {
            settle(cx);
        }
        assert_eq!(asked(&workspace, cx), None, "the sheet holds the window: not asked yet");
        assert!(sheet_is_open(&workspace, cx));
        cx.simulate_keystrokes("escape");
        assert!(until(cx, &|cx| asked(&workspace, cx).is_some()), "asked once the sheet closed");
        // Trusted from the first: the second runs unasked.
        click_on(cx, "hook-confirm-trust");
        click_on(cx, "hook-confirm-run");
        assert!(until(cx, &|_| read(&vault, "ran").lines().count() == 2), "both ran: {:?}", read(&vault, "ran"));
        assert_eq!(asked(&workspace, cx), None, "the second not asked");
    }

    #[gpui::test]
    fn command_return_in_a_space_moves_nothing(cx: &mut TestAppContext) {
        // David, 6 December 2026: the agent sets the status; a drag or the file, when you want to.
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n")]);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("fix-auth"))));
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).is_some())));
        cx.simulate_keystrokes("cmd-enter");
        settle(cx);
        assert!(!workspace.read_with(cx, |w, _| w.is_moving(&task("fix-auth"))));
        assert!(read(&vault, "boards/b/fix-auth.md").contains("status: todo"), "where it was");
    }

    #[gpui::test]
    fn a_column_without_hooks_is_moved_into_at_once(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n")]);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("fix-auth"))));
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.space(&task("fix-auth")).is_some())));
        you_move(&workspace, cx, "ongoing");
        assert!(until(cx, &|_| read(&vault, "boards/b/fix-auth.md").contains("status: ongoing")));
        assert_eq!(asked(&workspace, cx), None);
    }

    #[gpui::test]
    fn a_task_landing_in_review_is_laid_out_for_review_now_or_when_it_next_opens(cx: &mut TestAppContext) {
        use atelier_core::space::Preset;
        let vault = TempDir::vault(FILES);
        // Laid out only as board.yml says: none by default.
        vault.write("boards/b/board.yml", "columns: [todo, ongoing, review, done]\nlayouts:\n  review: review\n");
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let model = workspace.read_with(cx, |w, _| w.model.clone());
        let opened = crate::test_support::until(|| {
            settle(cx);
            workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).is_some())
        });
        assert!(opened);
        // Its space open: arranged at once, the diff beside.
        model.update(cx, |model, cx| model.move_task(&task("drag-cards"), "review", cx));
        let arranged = crate::test_support::until(|| {
            settle(cx);
            let space = workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).cloned().unwrap());
            space.read_with(cx, |space, _| space.diff_pane().is_some())
        });
        assert!(arranged, "laid out for review");
        // Its space not open: arranged when it next opens.
        model.update(cx, |model, cx| model.move_task(&task("export-md"), "review", cx));
        let asked = crate::test_support::until(|| {
            settle(cx);
            atelier_core::space_file::load(&vault.0, &task("export-md"))
                .ok()
                .flatten()
                .is_some_and(|saved| saved.arrange.is_some())
        });
        assert!(asked, "asked of its space file");
        assert_eq!(
            atelier_core::space_file::load(&vault.0, &task("export-md")).unwrap().unwrap().arrange,
            Some(Preset::Review)
        );
        // A column chosen another layout in its menu: board.yml says it.
        workspace.update(cx, |w, cx| {
            w.set_layout(&crate::board::SetLayout { column: "todo".into(), layout: Some(Preset::AgentTask) }, cx)
        });
        let written = crate::test_support::until(|| {
            settle(cx);
            std::fs::read_to_string(vault.0.join("boards/b/board.yml"))
                .is_ok_and(|raw| raw.contains("todo: agent-task"))
        });
        assert!(written, "{:?}", std::fs::read_to_string(vault.0.join("boards/b/board.yml")));
    }

    #[gpui::test]
    fn with_layouts_off_in_settings_a_task_arriving_is_left_as_it_was(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let boards = atelier_core::settings::Boards { open_layout: false, ..Default::default() };
        cx.update(|_, cx| crate::prefs::know(boards, None, cx));
        let model = workspace.read_with(cx, |w, _| w.model.clone());
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).is_some())));
        model.update(cx, |model, cx| model.move_task(&task("drag-cards"), "review", cx));
        model.update(cx, |model, cx| model.move_task(&task("export-md"), "review", cx));
        assert!(until(cx, &|_| read(&vault, "boards/b/export-md.md").contains("status: review")));
        for _ in 0..20 {
            settle(cx);
        }
        let space = workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).cloned().unwrap());
        assert!(space.read_with(cx, |space, _| space.diff_pane().is_none()), "its open space left as it was");
        let saved = atelier_core::space_file::load(&vault.0, &task("export-md")).unwrap();
        assert!(saved.is_none_or(|saved| saved.arrange.is_none()), "nor asked of its space file");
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
    fn a_task_s_id_command_clicked_in_a_space_opens_its_space_and_back_returns(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("drag-cards"), window, cx));
        let space = until_started(&workspace, cx, "drag-cards");
        // Its own id: you are there, nothing moves.
        space.update(cx, |_, cx| cx.emit(OpenTask(task("drag-cards"))));
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")));
        space.update(cx, |_, cx| cx.emit(OpenTask(task("export-md"))));
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("export-md")), "the window, not a tab beside");
        until_started(&workspace, cx, "export-md");
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")), "back where you were");
        // Found under ⌘, then gone before the click: said, no space made for nothing.
        space.update(cx, |_, cx| cx.emit(OpenTask(task("gone-meanwhile"))));
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")));
        assert!(workspace.read_with(cx, |w, _| w.space(&task("gone-meanwhile")).is_none()));
        let said = workspace.read_with(cx, |w, _| w.note.clone());
        assert!(
            matches!(&said, Some(Note::Done { failed: Some(why), .. }) if why.contains("gone-meanwhile")),
            "{said:?}"
        );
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

    /// The palette's panel, while it is open.
    fn palette_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
        workspace.read_with(cx, |w, _| w.palette.is_some())
    }

    #[gpui::test]
    fn the_palette_s_cross_closes_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        for keys in ["cmd-p", "cmd-shift-p", "cmd-shift-f"] {
            cx.simulate_keystrokes(keys);
            settle(cx);
            let cross = cx.debug_bounds("palette-close").unwrap_or_else(|| panic!("{keys}: the field's cross"));
            cx.simulate_click(cross.center(), Modifiers::default());
            settle(cx);
            assert!(!palette_open(&workspace, cx), "{keys}");
        }
    }

    #[gpui::test]
    fn go_to_finds_a_task_as_you_type_and_opens_its_space(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-p");
        settle(cx);
        assert!(palette_open(&workspace, cx), "cmd-p opens it");
        cx.simulate_input("export");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("export-md")));
        assert!(!palette_open(&workspace, cx), "gone once it went");
        assert_eq!(workspace.read_with(cx, |w, _| w.recent.first().cloned()), Some(task("export-md")), "remembered");
        let saved = atelier_core::goto::load_recent(&vault.0);
        assert!(
            crate::test_support::until(|| {
                settle(cx);
                atelier_core::goto::load_recent(&vault.0).first() == Some(&task("export-md"))
            }),
            "written to its file: {saved:?}"
        );
    }

    #[gpui::test]
    fn go_to_finds_a_board_and_esc_gives_the_keyboard_back(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-p");
        settle(cx);
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(!palette_open(&workspace, cx));
        let board_has_keys = workspace.update_in(cx, |w, window, cx| w.board.focus_handle(cx).is_focused(window));
        assert!(board_has_keys, "the keyboard back where it was");
        cx.simulate_keystrokes("cmd-p");
        cx.simulate_input("other");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("other".into()));
    }

    #[gpui::test]
    fn commands_run_what_you_pick_where_you_were(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let panes = |cx: &mut VisualTestContext| {
            workspace
                .read_with(cx, |w, cx| w.space(&task("drag-cards")).map(|space| space.read(cx).shown_panes().len()))
        };
        assert!(crate::test_support::until(|| {
            settle(cx);
            panes(cx).is_some()
        }));
        let before = panes(cx).unwrap();
        cx.simulate_keystrokes("cmd-shift-p");
        settle(cx);
        cx.simulate_input("split pane right");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(!palette_open(&workspace, cx));
        assert_eq!(panes(cx), Some(before + 1), "split where you were");
        // A command with no key, by name only.
        let task_file = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.space(&task("drag-cards")).unwrap().read(cx).task_file().is_some())
        };
        let shown = task_file(cx);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("show task file");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(task_file(cx), !shown, "the task file shown, or hidden");
        // What works where the keyboard is: in the task file, its own commands.
        if !task_file(cx) {
            cx.simulate_keystrokes("cmd-shift-e");
            settle(cx);
        }
        let view = workspace.read_with(cx, |w, cx| {
            w.space(&task("drag-cards")).unwrap().read(cx).task_file().cloned().expect("the task file")
        });
        view.update_in(cx, |view, window, cx| window.focus(&view.focus_handle(cx), cx));
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("edit or preview");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(view.read_with(cx, |view, _| view.previewing()), "the task file's own command, offered and run there");
        cx.simulate_keystrokes("cmd-shift-p");
        settle(cx);
        cx.simulate_keystrokes("cmd-p");
        settle(cx);
        assert!(palette_open(&workspace, cx), "cmd-p while it is open switches it, not a second one");
    }

    #[gpui::test]
    fn the_arrows_move_the_selection_and_enter_runs_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-p");
        settle(cx);
        let selected = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.palette.as_ref().map(|(palette, _, _)| palette.read(cx).selected()))
        };
        assert_eq!(selected(cx), Some(0));
        cx.simulate_keystrokes("down down");
        assert_eq!(selected(cx), Some(2), "across recent and into boards");
        cx.simulate_keystrokes("up up up");
        assert_eq!(selected(cx), Some(0), "kept within the rows");
        cx.simulate_keystrokes("down enter");
        settle(cx);
        assert!(matches!(here(&workspace, cx), Location::Space(_)), "the second recent task opened");
    }

    #[test]
    fn a_column_renamed_or_deleted_says_what_went_with_it() {
        assert_eq!(renamed_words("qa", "testing", 0), "renamed qa to testing");
        assert_eq!(renamed_words("doing", "building", 3), "renamed doing to building, with its 3 tasks");
        assert_eq!(deleted_words("qa", 1), "deleted column qa and its hook");
        assert_eq!(deleted_words("qa", 2), "deleted column qa and its 2 hooks");
    }

    /// What the status bar says of something just done, once it says it.
    fn said_done(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Note> {
        (0..300).find_map(|_| {
            settle(cx);
            workspace.read_with(cx, |w, _| w.note.clone())
        })
    }

    #[gpui::test]
    fn a_column_renamed_on_the_board_is_written_with_its_tasks_and_said(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        let board = workspace.read_with(cx, |w, _| w.board.clone());
        let rename = |from: &str, to: &str| crate::board::RenameColumn { from: from.into(), to: to.into() };
        board.update(cx, |_, cx| cx.emit(rename("ongoing", "todo")));
        let refused = Note::Done {
            said: "ongoing kept its name".into(),
            failed: Some("this board already has a column `todo`".into()),
        };
        assert_eq!(said_done(&workspace, cx), Some(refused), "why, in coral");
        workspace.update(cx, |w, _| w.note = None);
        board.update(cx, |_, cx| cx.emit(rename("ongoing", "doing")));
        let said = Note::Done { said: "renamed ongoing to doing, with its 1 task".into(), failed: None };
        assert_eq!(said_done(&workspace, cx), Some(said));
        let file = std::fs::read_to_string(vault.0.join("boards/b/drag-cards.md")).unwrap();
        assert!(file.contains("status: doing"), "{file}");
        let config = std::fs::read_to_string(vault.0.join("boards/b/board.yml")).unwrap();
        assert_eq!(
            config, "columns: [todo, doing, review, done]\n",
            "a board on the defaults gets its columns written"
        );
        let doing = |cx: &mut VisualTestContext| {
            board
                .read_with(cx, |board, _| board.columns().get(1).map(|column| (column.name.clone(), column.rows.len())))
        };
        // What it wrote comes back through the watcher: the board follows its files.
        crate::watch::changed(&vault.0.join("boards/b/board.yml"));
        crate::watch::changed(&vault.0.join("boards/b/drag-cards.md"));
        settle(cx);
        assert_eq!(doing(cx), Some(("doing".into(), 1)));
    }

    #[gpui::test]
    fn a_rename_says_when_this_mac_s_hooks_for_the_old_name_stop_running_for_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        // This Mac's defaults, for every board: keyed by a column's name, which they keep.
        std::fs::write(vault.0.join("hooks.yml"), "hooks:\n  on_status:\n    ongoing: [echo started]\n").unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        let board = workspace.read_with(cx, |w, _| w.board.clone());
        board.update(cx, |_, cx| cx.emit(crate::board::RenameColumn { from: "ongoing".into(), to: "doing".into() }));
        let said = Note::Done {
            said: "renamed ongoing to doing, with its 1 task \u{b7} this Mac's ongoing hooks no longer run for it"
                .into(),
            failed: None,
        };
        assert_eq!(said_done(&workspace, cx), Some(said));
    }

    /// Edit board.yml… chosen in a column's menu, and the window there.
    fn edit_board_file(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
        let board = workspace.read_with(cx, |w, _| w.board.clone());
        board.update(cx, |_, cx| cx.emit(crate::board::EditBoardFile("b".into())));
        assert!(
            crate::test_support::until(|| {
                settle(cx);
                here(workspace, cx) == Location::BoardFile("b".into())
            }),
            "the window shows the board's file"
        );
    }

    /// The board's file, as its editor holds it once read.
    fn board_file_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
        workspace.read_with(cx, |w, cx| {
            let reader = w.board_files.get("b")?;
            reader.read(cx).content().is_some().then(|| reader.read(cx).editor().read(cx).value().to_string())
        })
    }

    #[gpui::test]
    fn edit_repos_yml_opens_the_vault_s_file_in_the_window_where_command_s_saves_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.dispatch_action(EditReposFile);
        let opened = crate::test_support::until(|| {
            settle(cx);
            here(&workspace, cx) == Location::ReposFile("b".into())
        });
        assert!(opened, "the window shows it, the board behind");
        let file = vault.0.join("repos.yml");
        let text = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| {
                let reader = w.repos_file.as_ref()?;
                reader.read(cx).content().is_some().then(|| reader.read(cx).editor().read(cx).value().to_string())
            })
        };
        let read = crate::test_support::until(|| {
            settle(cx);
            text(cx).is_some_and(|text| text.starts_with("# How each repo") && file.exists())
        });
        assert!(read, "made, saying how a setup is written, read into Atelier's editor");
        cx.simulate_input("github.com/me/b:\n");
        cx.simulate_keystrokes("cmd-s");
        let saved = crate::test_support::until(|| {
            settle(cx);
            std::fs::read_to_string(&file).is_ok_and(|text| text.starts_with("github.com/me/b:\n# How"))
        });
        assert!(saved, "saved");
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "⌘W: back to the board");
    }

    #[gpui::test]
    fn command_up_goes_up_a_level_to_the_board(cx: &mut TestAppContext) {
        // David, 9 December 2026: from a task to its board, whatever came before.
        let vault = TempDir::vault(FILES);
        vault.write("boards/b/board.yml", "columns: [todo, doing, done]\n");
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Board("other".into())));
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("drag-cards"), window, cx));
        until_started(&workspace, cx, "drag-cards");
        cx.simulate_keystrokes("cmd-up");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "its board, not the one before it");
        // From a board's file, its board (in its text ⌘↑ is the text's top, as in any Mac editor:
        // the command, from ⇧⌘P); on a board, the column's top as before (nothing moves).
        workspace.update_in(cx, |w, window, cx| w.go(Location::BoardFile("b".into()), window, cx));
        settle(cx);
        workspace.update_in(cx, |w, window, cx| {
            let editor = w.board_files.get("b").expect("its file").read(cx).editor().clone();
            window.focus(&editor.focus_handle(cx), cx);
        });
        cx.simulate_keystrokes("cmd-up");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::BoardFile("b".into()), "⌘↑ in its text: the text's");
        cx.simulate_keystrokes("cmd-shift-p");
        settle(cx);
        cx.simulate_input("up to the board");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()));
        cx.simulate_keystrokes("cmd-up");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()));
    }

    #[gpui::test]
    fn in_a_file_s_text_command_up_is_the_text_s_top_not_the_board(cx: &mut TestAppContext) {
        // David, 11 December 2026: in a space, the editor focused, ⌘↑ went to the board.
        let vault = TempDir::vault(FILES);
        vault.write("work/notes.txt", "one\ntwo\nthree\n");
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let space = until_started(&workspace, cx, "drag-cards");
        let file = space.read_with(cx, |space, _| space.task_file().cloned()).expect("the task file");
        let editor = file.read_with(cx, |file, _| file.editor().clone());
        let read = crate::test_support::until(|| {
            settle(cx);
            editor.read_with(cx, |editor, _| editor.value().contains("Drag tasks"))
        });
        assert!(read, "the task file is shown");
        let at_end = |editor: &Entity<gpui_base::input::EditorState>, cx: &mut VisualTestContext| {
            editor.update_in(cx, |editor, window, cx| {
                let end = editor.value().len();
                editor.set_selected_range(end..end, cx);
                window.focus(&editor.focus_handle(cx), cx);
                end
            })
        };
        let selected = |editor: &Entity<gpui_base::input::EditorState>, cx: &mut VisualTestContext| {
            editor.read_with(cx, |editor, _| editor.selected_range())
        };
        let end = at_end(&editor, cx);
        cx.simulate_keystrokes("cmd-up");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")), "the space stays");
        assert_eq!(selected(&editor, cx), 0..0, "the cursor at the top");
        cx.simulate_keystrokes("cmd-down");
        settle(cx);
        assert_eq!(selected(&editor, cx), end..end, "⌘↓, the bottom");
        cx.simulate_keystrokes("cmd-shift-up");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")));
        assert_eq!(selected(&editor, cx), 0..end, "⇧⌘↑ selects to the top");
        // A file in a tab, the same.
        let notes = vault.0.join("work/notes.txt");
        space.update_in(cx, |space, window, cx| space.open_file_tab(notes.clone(), window, cx));
        let opened = crate::test_support::until(|| {
            settle(cx);
            space.read_with(cx, |space, cx| {
                space.reader().is_some_and(|reader| reader.read(cx).editor().read(cx).value() == "one\ntwo\nthree\n")
            })
        });
        assert!(opened, "the file in a tab");
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        let editor = reader.read_with(cx, |reader, _| reader.editor().clone());
        let end = at_end(&editor, cx);
        cx.simulate_keystrokes("cmd-up");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")), "the space stays");
        assert_eq!(selected(&editor, cx), 0..0);
        cx.simulate_keystrokes("cmd-shift-down");
        settle(cx);
        assert_eq!(selected(&editor, cx), 0..end, "⇧⌘↓ selects to the bottom");
        // In a terminal, the board, as ever.
        space.update_in(cx, |space, window, cx| {
            let terminal = space.terminal(PaneId(0)).cloned().expect("the shell");
            window.focus(&terminal.focus_handle(cx), cx);
        });
        cx.simulate_keystrokes("cmd-up");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "a terminal's ⌘↑ goes up");
    }

    #[gpui::test]
    fn edit_board_yml_from_the_palette_opens_the_board_s_file(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-shift-p");
        settle(cx);
        cx.simulate_input("board.yml");
        cx.simulate_keystrokes("enter");
        let opened = crate::test_support::until(|| {
            settle(cx);
            here(&workspace, cx) == Location::BoardFile("b".into())
        });
        assert!(opened, "the board shown's board.yml, in the window: {:?}", here(&workspace, cx));
        assert!(vault.0.join("boards/b/board.yml").exists());
    }

    #[gpui::test]
    fn edit_board_yml_in_a_space_opens_its_board_s_file_as_a_tab(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let space = until_started(&workspace, cx, "drag-cards");
        cx.dispatch_action(EditBoardYml);
        let file = vault.0.join("boards/b/board.yml");
        let opened = crate::test_support::until(|| {
            settle(cx);
            space.read_with(cx, |space, cx| space.has_file_open(&file, cx))
        });
        assert!(opened, "a tab in its pane, the task's board's");
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")), "the space stays");
    }

    #[gpui::test]
    fn edit_repos_yml_in_a_space_opens_it_as_a_tab_in_the_pane_you_are_in(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let space = until_started(&workspace, cx, "drag-cards");
        cx.dispatch_action(EditReposFile);
        let file = vault.0.join("repos.yml");
        let opened = crate::test_support::until(|| {
            settle(cx);
            space.read_with(cx, |space, cx| space.has_file_open(&file, cx))
        });
        assert!(opened, "a tab in its pane");
        assert_eq!(here(&workspace, cx), Location::Space(task("drag-cards")), "the space stays");
        assert!(file.exists(), "made, saying how a setup is written");
    }

    #[gpui::test]
    fn edit_board_yml_opens_it_in_the_window_where_command_s_saves_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        edit_board_file(&workspace, cx);
        let defaults = "columns: [todo, ongoing, review, done]\n";
        assert!(
            crate::test_support::until(|| {
                settle(cx);
                board_file_text(&workspace, cx).as_deref() == Some(defaults)
            }),
            "a board on the defaults gets its file, read into Atelier's editor"
        );
        cx.simulate_input("# ours\n");
        cx.simulate_keystrokes("cmd-s");
        let file = vault.0.join("boards/b/board.yml");
        assert!(
            crate::test_support::until(|| {
                settle(cx);
                std::fs::read_to_string(&file).is_ok_and(|text| text == format!("# ours\n{defaults}"))
            }),
            "saved"
        );
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "⌘W: back to the board");
        cx.simulate_keystrokes("cmd-]");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::BoardFile("b".into()), "and forward to it again");
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "⌘[ too");
    }

    #[gpui::test]
    fn the_board_s_file_with_changes_not_saved_asks_before_command_w_leaves_them(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        edit_board_file(&workspace, cx);
        assert!(crate::test_support::until(|| {
            settle(cx);
            board_file_text(&workspace, cx).is_some()
        }));
        cx.simulate_input("# not yet\n");
        settle(cx);
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::BoardFile("b".into()), "asked first");
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "the second closes it");
        let file = std::fs::read_to_string(vault.0.join("boards/b/board.yml")).unwrap();
        assert!(!file.contains("not yet"), "without them");
    }

    #[gpui::test]
    fn a_window_left_on_repos_yml_opens_there_its_board_behind(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        std::fs::write(vault.0.join("repos.yml"), "github.com/me/b:\n").unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::ReposFile("b".into())));
        assert_eq!(here(&workspace, cx), Location::ReposFile("b".into()));
        let read = crate::test_support::until(|| {
            settle(cx);
            workspace.read_with(cx, |w, cx| {
                w.repos_file
                    .as_ref()
                    .is_some_and(|reader| reader.read(cx).editor().read(cx).value() == "github.com/me/b:\n")
            })
        });
        assert!(read);
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()));
    }

    #[gpui::test]
    fn a_window_left_on_a_board_s_file_opens_there_its_board_behind(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        std::fs::write(vault.0.join("boards/b/board.yml"), "columns: [todo, done]\n").unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::BoardFile("b".into())));
        assert_eq!(here(&workspace, cx), Location::BoardFile("b".into()));
        assert!(crate::test_support::until(|| {
            settle(cx);
            board_file_text(&workspace, cx).as_deref() == Some("columns: [todo, done]\n")
        }));
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()));
    }

    #[gpui::test]
    fn a_rename_says_nothing_of_this_mac_s_hooks_a_board_already_turned_off(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        std::fs::write(vault.0.join("hooks.yml"), "hooks:\n  on_status:\n    ongoing: [echo started]\n").unwrap();
        // The board names the column with none: this Mac's never ran for it.
        let config = "columns: [todo, ongoing, review, done]\nhooks:\n  on_status:\n    ongoing: []\n";
        std::fs::write(vault.0.join("boards/b/board.yml"), config).unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        let board = workspace.read_with(cx, |w, _| w.board.clone());
        board.update(cx, |_, cx| cx.emit(crate::board::RenameColumn { from: "ongoing".into(), to: "doing".into() }));
        let said = Note::Done { said: "renamed ongoing to doing, with its 1 task".into(), failed: None };
        assert_eq!(said_done(&workspace, cx), Some(said));
    }

    #[gpui::test]
    fn an_empty_column_deleted_on_the_board_is_written_and_said(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        let board = workspace.read_with(cx, |w, _| w.board.clone());
        board.update(cx, |_, cx| cx.emit(crate::board::DeleteColumn("review".into())));
        assert_eq!(said_done(&workspace, cx), Some(Note::Done { said: "deleted column review".into(), failed: None }));
        let config = std::fs::read_to_string(vault.0.join("boards/b/board.yml")).unwrap();
        assert_eq!(config, "columns: [todo, ongoing, done]\n");
    }

    const WRITTEN: &[(&str, &str)] = &[
        (
            "boards/b/drag-cards.md",
            "---\nstatus: ongoing\n---\n# Drag tasks\n\n## Spec\n\nNever touches its worktree.\n",
        ),
        ("boards/other/x.md", "---\nstatus: todo\n---\n# X\n\n## Spec\n\nA worktree per pane.\n"),
    ];

    /// What search's footer counts, once it has searched.
    fn searched(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
        workspace.read_with(cx, |w, cx| w.palette.as_ref().and_then(|(palette, _, _)| palette.read(cx).counted()))
    }

    #[gpui::test]
    fn search_finds_a_task_by_what_is_written_and_opens_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(WRITTEN);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-shift-f");
        cx.simulate_input("WORKTREE");
        let counted = (0..300).find_map(|_| {
            settle(cx);
            searched(&workspace, cx).filter(|counted| counted != "no matches")
        });
        assert_eq!(
            counted.as_deref(),
            Some("2 matches in 2 tasks \u{b7} 2 boards"),
            "read off the UI thread, then found"
        );
        assert!(cx.debug_bounds("search-line-1-0").is_some(), "each task with the line it is found on");
        // Typed further, searched again: the latest phrase is what shows.
        cx.simulate_input(" per pane");
        assert!(crate::test_support::until(|| {
            settle(cx);
            searched(&workspace, cx).as_deref() == Some("1 match in 1 task \u{b7} 1 board")
        }));
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("x")));
        assert!(!palette_open(&workspace, cx));
    }

    #[gpui::test]
    fn search_finds_what_a_task_s_terminal_shows_and_focuses_that_pane(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("export-md"), window, cx));
        let terminal = |cx: &mut VisualTestContext| {
            workspace
                .read_with(cx, |w, cx| w.space(&task("export-md")).and_then(|s| s.read(cx).focused_terminal().cloned()))
        };
        let ready = crate::test_support::until(|| {
            settle(cx);
            terminal(cx).is_some_and(|t| t.read_with(cx, |t, _| !t.tail_text(3).trim().is_empty()))
        });
        assert!(ready, "its shell");
        let pane = terminal(cx).unwrap();
        cx.update(|window, cx| window.focus(&pane.focus_handle(cx), cx));
        cx.simulate_input("echo nvm use 22");
        cx.simulate_keystrokes("enter");
        let ran = crate::test_support::until(|| {
            settle(cx);
            pane.read_with(cx, |t, _| t.tail_text(5).matches("nvm use 22").count() == 2)
        });
        assert!(ran, "{}", pane.read_with(cx, |t, _| t.tail_text(5)));
        workspace.update_in(cx, |w, window, cx| w.open_board("b", window, cx));
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-f");
        cx.simulate_input("nvm");
        let counted = (0..300).find_map(|_| {
            settle(cx);
            searched(&workspace, cx).filter(|counted| counted != "no matches")
        });
        assert_eq!(counted.as_deref(), Some("2 matches in 1 task \u{b7} 1 board"), "the line typed and its output");
        cx.simulate_keystrokes("enter");
        let selected = |cx: &mut VisualTestContext| pane.read_with(cx, |t, _| t.selected_text());
        let shown = crate::test_support::until(|| {
            settle(cx);
            selected(cx).as_deref() == Some("nvm")
        });
        assert_eq!(here(&workspace, cx), Location::Space(task("export-md")));
        assert!(shown, "the first place found, selected: {:?}", selected(cx));
        assert!(cx.update(|window, cx| pane.focus_handle(cx).is_focused(window)), "that pane has the keyboard");
        assert!(pane.read_with(cx, |t, _| t.find_said()).is_none(), "no find bar");
    }

    #[gpui::test]
    fn a_long_title_in_go_to_is_cut_and_its_place_stays_whole(cx: &mut TestAppContext) {
        let long = "Fix the Usage report broken by dim_item.created_channel and every other column it renamed";
        let file = format!("---\nstatus: todo\n---\n# {long}\n");
        let vault = TempDir::vault(&[("boards/b/usage.md", file.as_str())]);
        let (_workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-p");
        settle(cx);
        let (row, place) = (cx.debug_bounds("palette-row-0").unwrap(), cx.debug_bounds("palette-detail-0").unwrap());
        assert!(place.origin.x + place.size.width <= row.origin.x + row.size.width, "{place:?} in {row:?}");
    }

    #[gpui::test]
    fn search_is_its_own_key_and_sits_as_the_mockup_draws_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(WRITTEN);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-shift-f");
        cx.simulate_input("worktree");
        assert!(crate::test_support::until(|| {
            settle(cx);
            cx.debug_bounds("search-line-0-0").is_some()
        }));
        let panel = cx.debug_bounds("palette").expect("drawn");
        assert_eq!((panel.size.width, panel.origin.y), (gpui::px(720.0), gpui::px(120.0)));
        let row = cx.debug_bounds("palette-row-0").unwrap();
        let line = cx.debug_bounds("search-line-0-0").unwrap();
        assert_eq!(line.origin.x - row.origin.x, gpui::px(12.0 + 18.0), "under the name, past its dot");
        let footer = cx.debug_bounds("search-footer").expect("its footer");
        assert_eq!(footer.origin.y + footer.size.height, panel.origin.y + panel.size.height - gpui::px(1.0));
        cx.simulate_keystrokes("cmd-p");
        settle(cx);
        let mode = workspace.read_with(cx, |w, cx| w.palette.as_ref().map(|(palette, _, _)| palette.read(cx).mode()));
        assert_eq!(mode, Some(Mode::GoTo), "cmd-p switches it");
        cx.simulate_keystrokes("cmd-shift-f");
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-f");
        settle(cx);
        assert!(!palette_open(&workspace, cx), "its own key again closes it");
    }

    #[gpui::test]
    fn the_selected_row_is_its_grey_alone(cx: &mut TestAppContext) {
        let vault = TempDir::vault(WRITTEN);
        let (_workspace, cx) = workspace(cx, &vault, None);
        for key in ["cmd-p", "cmd-shift-p"] {
            cx.simulate_keystrokes(key);
            settle(cx);
            assert!(cx.debug_bounds("palette-row-0").is_some(), "{key}: a row selected");
            assert!(cx.debug_bounds("palette-run-hint").is_none(), "{key}: no \u{21B5} beside it (David)");
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_keystrokes("cmd-shift-f");
        cx.simulate_input("worktree");
        assert!(crate::test_support::until(|| {
            settle(cx);
            cx.debug_bounds("search-line-0-0").is_some()
        }));
        assert!(cx.debug_bounds("palette-run-hint").is_none(), "search: no \u{21B5} either");
    }

    #[gpui::test]
    fn the_palette_sits_as_the_mockup_draws_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (_workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-p");
        settle(cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let panel = cx.debug_bounds("palette").expect("drawn");
        assert_eq!((panel.size.width, panel.origin.y), (gpui::px(560.0), gpui::px(120.0)));
        let field = cx.debug_bounds("palette-field").expect("its field");
        assert_eq!(field.size.height, gpui::px(48.0));
    }

    #[gpui::test]
    fn a_turn_over_is_seen_in_the_space_you_look_at_and_waits_while_you_are_away(cx: &mut TestAppContext) {
        use atelier_core::agents::Report;
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let agents = workspace.read_with(cx, |w, cx| w.model.read(cx).agents().clone());
        let turn = |cx: &mut VisualTestContext| {
            agents.update(cx, |agents, cx| {
                for report in [Report::Working, Report::Done] {
                    agents.report(&task("drag-cards"), PaneId(0), report, std::time::SystemTime::now(), cx).unwrap();
                }
            });
            settle(cx);
        };
        let waiting = |cx: &mut VisualTestContext| agents.read_with(cx, |agents, _| agents.agents().counts().1);
        // In front, as a window you just opened is.
        cx.update(|window, _| window.activate_window());
        settle(cx);
        turn(cx);
        assert_eq!(waiting(cx), 0, "ended before your eyes: seen");
        cx.deactivate_window();
        turn(cx);
        assert_eq!(waiting(cx), 1, "another app in front: it waits on you");
        cx.update(|window, _| window.activate_window());
        settle(cx);
        assert_eq!(waiting(cx), 0, "back: seen");
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        turn(cx);
        assert_eq!(waiting(cx), 1, "on the board: it waits on you");
        cx.simulate_keystrokes("cmd-]");
        settle(cx);
        assert_eq!(waiting(cx), 0, "its space open again: seen");
    }

    #[gpui::test]
    fn a_board_renamed_moves_its_tasks_spaces_and_trust_and_you_with_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let trusted =
            atelier_core::hook_trust::Trusted { board: "b".into(), column: "done".into(), cmd: "true".into() };
        atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let space = workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).cloned()).expect("started");
        workspace.update_in(cx, |w, window, cx| w.open_board("b", window, cx));
        workspace.update_in(cx, |w, window, cx| w.rename_board("b".into(), "engine".into(), window, cx));
        let renamed = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, _| w.current() == &Location::Board("engine".into()))
        };
        assert!(
            crate::test_support::until(|| {
                settle(cx);
                renamed(cx)
            }),
            "{:?}",
            workspace.read_with(cx, |w, _| w.note().cloned())
        );
        assert!(vault.0.join("boards/engine/drag-cards.md").is_file() && !vault.0.join("boards/b").exists());
        let on_it =
            workspace.read_with(cx, |w, cx| w.model().read(cx).vault().board("engine").map(|b| b.tasks().count()));
        assert_eq!(on_it, Some(2), "its tasks with it, at once");
        let env = space.read_with(cx, |space, _| space.env().clone());
        assert_eq!(env.get("BOARD").map(String::as_str), Some("engine"), "its open space says so");
        assert!(
            env["TASK_FILE"].ends_with("boards/engine/drag-cards.md")
                && env["TASK_DIR"].ends_with("work/engine/drag-cards")
        );
        let trust = atelier_core::hook_trust::load(&vault.0).unwrap();
        assert!(trust.trusts("engine", "done", "true"), "its hooks still trusted");
        let said = Note::Done { said: "board b renamed engine".into(), failed: None };
        assert_eq!(workspace.read_with(cx, |w, _| w.note().cloned()), Some(said));
        // A name a board cannot take: nothing changes, and why is said.
        workspace.update_in(cx, |w, window, cx| w.rename_board("engine".into(), "other".into(), window, cx));
        assert!(crate::test_support::until(|| {
            settle(cx);
            workspace.read_with(cx, |w, _| matches!(w.note(), Some(Note::Done { failed: Some(_), .. })))
        }));
        assert!(vault.0.join("boards/engine").is_dir(), "{:?}", workspace.read_with(cx, |w, _| w.note().cloned()));
    }

    #[gpui::test]
    fn a_task_dropped_on_another_board_goes_there_with_its_folder_and_its_open_space(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[FILES, &[("boards/other/board.yml", "columns: [todo, ongoing, done]\n")]].concat());
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let space = workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).cloned()).expect("started");
        let work = root_work(&vault);
        assert!(work.join("b/drag-cards").is_dir(), "its folder, made as it opened");
        let agents = workspace.read_with(cx, |w, cx| w.model().read(cx).agents().clone());
        let pane = space.read_with(cx, |space, _| space.focused_terminal().is_some());
        assert!(pane, "a program running in it");
        workspace.update(cx, |w, cx| w.move_to_board(&task("drag-cards"), "other", cx));
        let moved = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.model().read(cx).vault().board_of(&task("drag-cards")) == Some("other"))
        };
        assert!(crate::test_support::until(|| {
            settle(cx);
            moved(cx) && work.join("other/drag-cards").is_dir()
        }));
        let file = std::fs::read_to_string(vault.0.join("boards/other/drag-cards.md")).unwrap();
        assert_eq!(file, FILES[0].1, "ongoing is a column of other: as written");
        assert!(!vault.0.join("boards/b/drag-cards.md").exists());
        let said = Note::Done { said: "drag-cards moved to other".into(), failed: None };
        assert_eq!(workspace.read_with(cx, |w, _| w.note().cloned()), Some(said));
        // Its space kept, its programs with it, told where its task is now.
        let kept = workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).cloned()).expect("kept");
        assert_eq!(kept.entity_id(), space.entity_id());
        assert_eq!(space.read_with(cx, |space, _| space.env()["BOARD"].clone()), "other");
        assert!(space.read_with(cx, |space, _| space.focused_terminal().is_some()));
        drop(agents);
        // Moved by hand (Finder, an agent's `mv`): its folder follows it all the same.
        crate::test_support::rename(vault.0.join("boards/other/drag-cards.md"), vault.0.join("boards/b/drag-cards.md"));
        // The watcher's time is real.
        assert!(crate::test_support::until(|| {
            settle(cx);
            work.join("b/drag-cards").symlink_metadata().is_ok_and(|meta| meta.is_dir())
        }));
        assert_eq!(space.read_with(cx, |space, _| space.env()["BOARD"].clone()), "b");
        // Refused (a board with a task of its name): nothing moves, and why is said.
        crate::test_support::write(vault.0.join("boards/other/drag-cards.md"), FILES[0].1);
        assert!(crate::test_support::until(|| {
            settle(cx);
            workspace.read_with(cx, |w, cx| {
                w.model().read(cx).vault().board("other").is_some_and(|b| b.tasks().count() == 2)
            })
        }));
        workspace.update(cx, |w, cx| w.move_to_board(&TaskId::parse("b/drag-cards").unwrap(), "other", cx));
        settle(cx);
        let failed = workspace.read_with(cx, |w, _| match w.note() {
            Some(Note::Done { failed, .. }) => failed.clone(),
            _ => None,
        });
        assert!(failed.is_some_and(|why| why.contains("already")));
    }

    #[gpui::test]
    fn an_image_a_pane_could_not_paste_is_said_in_the_status_bar(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("drag-cards"))));
        let space = workspace.read_with(cx, |w, _| w.space(&task("drag-cards")).cloned()).expect("started");
        space.update(cx, |_, cx| cx.emit(crate::terminal_view::NotPasted("disk full".into())));
        settle(cx);
        let said = Note::Done { said: "image not pasted".into(), failed: Some("disk full".into()) };
        assert_eq!(workspace.read_with(cx, |w, _| w.note().cloned()), Some(said));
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

    /// A Trash of the test's own: files moved into `trash`, or refused while `refuse` holds.
    fn fake_trash(
        cx: &mut VisualTestContext,
        trash: PathBuf,
        refuse: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>> {
        std::fs::create_dir_all(&trash).unwrap();
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let record = sent.clone();
        let call: crate::trash::Call = std::sync::Arc::new(move |path: &Path| {
            if refuse.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
            }
            std::fs::rename(path, trash.join(path.file_name().unwrap()))?;
            record.lock().unwrap().push(path.to_path_buf());
            Ok(())
        });
        cx.update(|_, cx| cx.set_global(crate::trash::Trash(call)));
        sent
    }

    fn note(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Note> {
        workspace.read_with(cx, |w, _| w.note.clone())
    }

    #[gpui::test]
    fn a_deleted_task_s_pane_histories_go_for_good(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let support = TempDir::new();
        let dir = atelier_core::histories::dir(&support.0, &vault.0, &task("export-md"));
        atelier_core::histories::keep(&dir, &[(0, b"secret output".to_vec())]).unwrap();
        let kept_other = atelier_core::histories::dir(&support.0, &vault.0, &task("drag-cards"));
        atelier_core::histories::keep(&kept_other, &[(0, b"other".to_vec())]).unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.update(|_, cx| cx.set_global(crate::space_view::Histories(support.0.clone())));
        let sent = fake_trash(cx, vault.0.join("../trash-of-the-histories-test"), Default::default());
        workspace.update_in(cx, |w, window, cx| w.delete_task(&task("export-md"), window, cx));
        let forgot = crate::test_support::until(|| {
            settle(cx);
            !dir.exists()
        });
        assert!(forgot, "gone from Atelier's folder");
        assert!(sent.lock().unwrap().iter().all(|path| !path.starts_with(&support.0)), "not to the Trash");
        assert!(kept_other.exists(), "another task's kept");
    }

    #[gpui::test]
    fn a_task_with_no_agent_goes_to_the_trash_at_once_with_its_folder(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let folder = vault.0.join("work/b/export-md/api");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".git"), "gitdir: /elsewhere\n").unwrap();
        let layout = atelier_core::space_file::path(&vault.0, &task("export-md"));
        std::fs::create_dir_all(layout.parent().unwrap()).unwrap();
        std::fs::write(&layout, "{}").unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        let sent = fake_trash(cx, vault.0.join(".test-trash"), Default::default());
        workspace.update_in(cx, |w, window, cx| w.delete_task(&task("export-md"), window, cx));
        let gone = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.model.read(cx).vault().find(&task("export-md")).is_err())
        };
        assert!(crate::test_support::until(|| {
            settle(cx);
            gone(cx)
        }));
        let file = vault.0.join("boards/b/export-md.md");
        assert!(crate::test_support::until(|| {
            settle(cx);
            sent.lock().unwrap().len() == 3
        }));
        let task_folder = vault.0.join("work/b/export-md");
        assert_eq!(*sent.lock().unwrap(), [file, layout, task_folder], "the file first, then its layout, its folder");
        let said = note(&workspace, cx);
        let expected = "export-md deleted".to_string();
        assert_eq!(said, Some(Note::Done { said: expected, failed: None }));
    }

    #[gpui::test]
    fn deleting_a_task_deletes_its_copy_and_its_branch(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[("boards/b/api-task.md", "---\nstatus: todo\nrepos: [github.com/org/api]\n---\n# Api\n")]);
        let clone = known_clone(&vault, "api");
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.open_task(&task("api-task"), window, cx));
        until_started(&workspace, cx, "api-task");
        let branches = || {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&clone)
                .args(["branch", "--list", "--format=%(refname:short)", "task/*"])
                .output();
            String::from_utf8(out.unwrap().stdout).unwrap().trim().to_string()
        };
        assert_eq!(branches(), "task/api-task");
        let sent = fake_trash(cx, vault.0.join(".test-trash"), Default::default());
        workspace.update_in(cx, |w, window, cx| w.delete_task(&task("api-task"), window, cx));
        let gone = crate::test_support::until(|| {
            settle(cx);
            branches().is_empty()
        });
        assert!(gone, "its branch deleted (David: everything goes)");
        assert!(sent.lock().unwrap().contains(&root_work(&vault).join("b/api-task")), "its folder to the Trash");
        assert_eq!(note(&workspace, cx), Some(Note::Done { said: "api-task deleted".into(), failed: None }));
    }

    #[gpui::test]
    fn a_board_deleted_takes_its_tasks_with_it_asked_first(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let trusted =
            atelier_core::hook_trust::Trusted { board: "b".into(), column: "done".into(), cmd: "true".into() };
        atelier_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        let layout = atelier_core::space_file::path(&vault.0, &task("drag-cards"));
        std::fs::create_dir_all(layout.parent().unwrap()).unwrap();
        std::fs::write(&layout, "{}").unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Board("b".into())));
        let sent = fake_trash(cx, vault.0.join(".test-trash"), Default::default());
        workspace.update_in(cx, |w, window, cx| w.delete_board("b", window, cx));
        assert!(
            crate::test_support::until(|| {
                settle(cx);
                workspace.read_with(cx, |w, _| w.delete_sheet.is_some())
            }),
            "it asks first: its tasks go with it"
        );
        let words = workspace.read_with(cx, |w, cx| w.delete_sheet.as_ref().unwrap().0.read(cx).words());
        assert_eq!((words.0.as_str(), words.3), ("Delete board b?", "Delete board"));
        assert!(sent.lock().unwrap().is_empty(), "nothing yet");
        cx.simulate_keystrokes("cmd-backspace");
        let said = Note::Done { said: "board b deleted".into(), failed: None };
        assert!(
            crate::test_support::until(|| {
                settle(cx);
                note(&workspace, cx) == Some(said.clone())
            }),
            "{:?}",
            note(&workspace, cx)
        );
        let sent = sent.lock().unwrap().clone();
        assert!(
            sent.contains(&vault.0.join("boards/b")) && sent.contains(&layout),
            "its folder, then its tasks' state: {sent:?}"
        );
        let vault_now = workspace.read_with(cx, |w, cx| w.model.read(cx).vault().clone());
        assert!(vault_now.board("b").is_none() && vault_now.find(&task("drag-cards")).is_err());
        assert_eq!(
            workspace.read_with(cx, |w, _| w.current().clone()),
            Location::Board("other".into()),
            "another board"
        );
        let trust = atelier_core::hook_trust::load(&vault.0).unwrap();
        assert!(!trust.trusts("b", "done", "true"), "its hooks' trust gone with it");
    }

    #[gpui::test]
    fn a_board_without_tasks_goes_without_asking(cx: &mut TestAppContext) {
        let vault =
            TempDir::vault(&[FILES[0], FILES[1], FILES[2], ("boards/empty/board.yml", "columns: [todo, done]\n")]);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Board("empty".into())));
        let sent = fake_trash(cx, vault.0.join(".test-trash"), Default::default());
        workspace.update_in(cx, |w, window, cx| w.delete_board("empty", window, cx));
        assert!(crate::test_support::until(|| {
            settle(cx);
            !sent.lock().unwrap().is_empty()
        }));
        assert!(workspace.read_with(cx, |w, _| w.delete_sheet.is_none()), "nothing to ask");
        assert!(workspace.read_with(cx, |w, cx| w.model.read(cx).vault().board("empty").is_none()));
    }

    #[gpui::test]
    fn a_task_with_a_live_agent_asks_first_and_cancel_leaves_everything(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        let agents = workspace.read_with(cx, |w, cx| w.model.read(cx).agents().clone());
        let sent = fake_trash(cx, vault.0.join(".test-trash"), Default::default());
        agents.update(cx, |agents, cx| {
            agents.opened(&task("export-md"), PaneId(0));
            let claude = atelier_core::agents::Detail { harness: Some("claude".into()), ..Default::default() };
            let working = atelier_core::agents::Report::Working;
            agents
                .report_with(&task("export-md"), PaneId(0), working, claude, std::time::SystemTime::now(), cx)
                .unwrap();
        });
        let asked = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
            crate::test_support::until(|| {
                settle(cx);
                workspace.read_with(cx, |w, _| w.delete_sheet.is_some())
            })
        };
        workspace.update_in(cx, |w, window, cx| w.delete_task(&task("export-md"), window, cx));
        assert!(asked(&workspace, cx), "it asks first");
        let words = workspace.read_with(cx, |w, cx| w.delete_sheet.as_ref().unwrap().0.read(cx).words());
        assert_eq!(
            words,
            (
                "Delete export-md?".to_string(),
                Some("Claude Code is running in this task. Deleting stops them.".to_string()),
                "export-md.md".to_string(),
                "Stop agents and delete",
            )
        );
        assert!(sent.lock().unwrap().is_empty(), "nothing yet");
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(workspace.read_with(cx, |w, _| w.delete_sheet.is_none()), "escape cancels");
        assert!(sent.lock().unwrap().is_empty());
        assert!(workspace.read_with(cx, |w, cx| w.model.read(cx).vault().find(&task("export-md")).is_ok()));
        workspace.update_in(cx, |w, window, cx| w.delete_task(&task("export-md"), window, cx));
        assert!(asked(&workspace, cx));
        cx.simulate_keystrokes("cmd-backspace");
        assert!(crate::test_support::until(|| {
            settle(cx);
            !sent.lock().unwrap().is_empty()
        }));
        assert!(workspace.read_with(cx, |w, _| w.delete_sheet.is_none()));
        assert!(workspace.read_with(cx, |w, cx| w.model.read(cx).vault().find(&task("export-md")).is_err()));
    }

    #[gpui::test]
    fn a_layout_that_will_not_follow_its_task_is_said_as_a_failure(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let layout = atelier_core::space_file::path(&vault.0, &task("export-md"));
        std::fs::create_dir_all(layout.parent().unwrap()).unwrap();
        std::fs::write(&layout, "{}").unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        let file = vault.0.join("boards/b/export-md.md");
        let call: crate::trash::Call = std::sync::Arc::new(move |path: &Path| match path == file {
            true => std::fs::remove_file(path),
            false => Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
        });
        cx.update(|_, cx| cx.set_global(crate::trash::Trash(call)));
        workspace.update_in(cx, |w, window, cx| w.delete_task(&task("export-md"), window, cx));
        assert!(crate::test_support::until(|| {
            settle(cx);
            matches!(note(&workspace, cx), Some(Note::Done { .. }))
        }));
        let expected = Note::Done {
            said: "export-md deleted".into(),
            failed: Some("export-md.json stayed in .atelier: permission denied".into()),
        };
        assert_eq!(note(&workspace, cx), Some(expected), "the task is gone; what stayed is said in coral");
    }

    #[gpui::test]
    fn a_trash_that_refuses_leaves_the_task_says_why_and_retry_deletes(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        let refuse = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let sent = fake_trash(cx, vault.0.join(".test-trash"), refuse.clone());
        workspace.update_in(cx, |w, window, cx| w.delete_task(&task("export-md"), window, cx));
        assert!(crate::test_support::until(|| {
            settle(cx);
            note(&workspace, cx).is_some()
        }));
        let failed = Note::DeleteFailed {
            task: task("export-md"),
            file: "export-md.md".into(),
            why: "permission denied".into(),
        };
        assert_eq!(note(&workspace, cx), Some(failed));
        assert!(
            workspace.read_with(cx, |w, cx| w.model.read(cx).vault().find(&task("export-md")).is_ok()),
            "the row stays"
        );
        refuse.store(false, std::sync::atomic::Ordering::SeqCst);
        workspace.update_in(cx, |w, window, cx| w.retry_delete(window, cx));
        assert!(crate::test_support::until(|| {
            settle(cx);
            sent.lock().unwrap().len() == 1
        }));
        assert!(matches!(note(&workspace, cx), Some(Note::Done { .. })));
    }

    #[gpui::test]
    fn a_task_whose_file_goes_takes_its_space_and_its_programs(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("export-md"))));
        let started = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| {
                let space = w.space(&task("export-md"))?;
                space.read(cx).focused_terminal()?.read(cx).pid()
            })
        };
        let mut pid = None;
        crate::test_support::until(|| {
            settle(cx);
            pid = started(cx);
            pid.is_some()
        });
        let pid = pid.expect("its shell runs");
        // Still there: a process that has ended but is not reaped yet (a zombie) counts as gone.
        let alive = |pid: u32| {
            let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).run();
            let stat = String::from_utf8_lossy(&out.stdout);
            !stat.trim().is_empty() && !stat.trim().starts_with('Z')
        };
        assert!(alive(pid));
        let model = workspace.read_with(cx, |w, _| w.model.clone());
        model.update(cx, |model, cx| model.removed("boards/b/export-md.md".into(), cx));
        settle(cx);
        assert!(workspace.read_with(cx, |w, _| w.space(&task("export-md")).is_none()), "its space is let go");
        // Hung up at once; killed after a grace if anything lingers.
        let ended = crate::test_support::until(|| {
            settle(cx);
            !alive(pid)
        });
        assert!(ended, "and its programs end with it");
    }

    #[gpui::test]
    fn a_task_deleted_under_its_open_space_gives_way_to_its_board(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::Space(task("export-md"))));
        crate::test_support::remove(vault.0.join("boards/b/export-md.md"));
        crate::test_support::until(|| {
            settle(cx);
            here(&workspace, cx) == Location::Board("b".into())
        });
        assert_eq!(here(&workspace, cx), Location::Board("b".into()));
    }
}
