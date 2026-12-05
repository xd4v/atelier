//! What a window shows, and where it has been (decisions.md §6): a board, or a task's space.
//! Spaces stay alive while the window shows something else, so their agents keep running; a
//! space starts the first time its task opens, its saved layout read off the UI thread.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use atelier_core::delete;
use atelier_core::history::History;
use atelier_core::hooks;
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
use crate::board::{
    BoardView, DeleteColumn, DeleteTask, EditBoardFile, NewTaskIn, OpenTask, RenameColumn, SignOffTask,
};
use crate::delete_sheet::{DeleteChoice, DeleteSheet};
use crate::keymap::Scope;
use crate::new_task::{NewTaskSheet, SheetEvent};
use crate::palette::{Choice, Mode, Palette, PaletteEvent};
use crate::reader::ReaderView;
use crate::remove_vault::{RemoveChoice, RemoveVaultSheet};
use crate::sign_off::{SignOffEvent, SignOffView};
use crate::space_view::{CloseTab, Rang, Save, SpaceView, Store};
use crate::theme::layout;
use crate::vault_model::{Entered, TaskRemoved, VaultChanged, VaultModel};
use atelier_core::goto::{self, Place};
use atelier_core::ops;

actions!(
    workspace,
    [
        GoTo,
        ShowCommands,
        SearchVault,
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
        GoForward,
        NewTask,
        NextWaiting,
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

/// What the status bar says at its right of something just done: done, in grey (`export-md.md is
/// in the Trash · its folder stays at ...`, `signed off pane-layout`), with what failed of it if
/// anything (in coral); or a delete that failed, with retry (`atelier-task-delete-failed`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    Done { said: String, failed: Option<String> },
    DeleteFailed { task: TaskId, file: String, why: String },
}

pub struct Workspace {
    model: Entity<VaultModel>,
    board: Entity<BoardView>,
    spaces: HashMap<TaskId, Entity<SpaceView>>,
    /// Spaces being read from disk, not yet started.
    starting: HashSet<TaskId>,
    /// Agents waiting for a space started for them (`open_space`), answered once it is up.
    opening: HashMap<TaskId, Vec<crate::space_view::Answer>>,
    /// Each task's lifecycle hooks running now, off the UI thread: one run at a time per task.
    hook_runs: HashMap<TaskId, Task<()>>,
    /// The column a task entered while its hooks ran: its run is next (the latest move wins).
    hooks_next: HashMap<TaskId, hooks::Run>,
    /// Tasks whose pane rang the bell while their space was out of view.
    rang: BTreeSet<TaskId>,
    machine: Machine,
    /// How each started task's folder stands.
    folders: HashMap<TaskId, Folder>,
    history: History,
    /// The new task sheet, while it is open.
    sheet: Option<(Entity<NewTaskSheet>, Subscription)>,
    /// A pane to give the keyboard to once its space has started (⇧⌘U to a space not yet open).
    focus_on_start: Option<(TaskId, PaneId)>,
    /// The agent a new task's sheet chose, started in its space's shell once the space is.
    agent_on_start: Option<(TaskId, atelier_core::agents::Harness)>,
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
    /// Each task's sign-off screen once opened: a sign-off running goes on when you leave it.
    sign_offs: HashMap<TaskId, (Entity<SignOffView>, Subscription)>,
    /// Boards' `board.yml`, each in Atelier's editor once opened (Edit board.yml…): kept while you
    /// are elsewhere, with what you have not saved.
    board_files: HashMap<String, Entity<ReaderView>>,
    /// Tasks' changes, each once opened (`atelier-diff-all`): kept while you are elsewhere.
    pub(crate) changes_views: HashMap<TaskId, (Entity<crate::changes_view::ChangesView>, Vec<Subscription>)>,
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
        let vault = model.read(cx).vault();
        let board_of = |task: &TaskId| vault.board_of(task).map(String::from);
        let first = || Location::Board(vault.boards().next().map(|board| board.name().to_string()).unwrap_or_default());
        let (place, behind) = match start {
            Some(Location::Space(task)) => match board_of(&task) {
                Some(board) => (Location::Space(task), Some(board)),
                None => (first(), None),
            },
            Some(Location::SignOff(task)) => match board_of(&task) {
                Some(board) => (Location::SignOff(task), Some(board)),
                None => (first(), None),
            },
            Some(Location::Changes(task, file)) => match board_of(&task) {
                Some(board) => (Location::Changes(task, file), Some(board)),
                None => (first(), None),
            },
            Some(Location::Board(board)) if vault.board(&board).is_some() => (Location::Board(board), None),
            Some(Location::BoardFile(board)) if vault.board(&board).is_some() => {
                (Location::BoardFile(board.clone()), Some(board))
            }
            _ => (first(), None),
        };
        let shown = match &place {
            Location::Board(board) | Location::BoardFile(board) => Some(board.clone()),
            Location::Space(_) | Location::SignOff(_) | Location::Changes(..) => behind.clone(),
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
            cx.subscribe_in(&board, window, |workspace, _, event: &SignOffTask, window, cx| {
                workspace.open_sign_off(&event.0, window, cx)
            }),
            cx.subscribe(&board, |workspace, _, event: &RenameColumn, cx| workspace.rename_column(event, cx)),
            cx.subscribe(&board, |workspace, _, event: &DeleteColumn, cx| workspace.delete_column(&event.0, cx)),
            cx.subscribe_in(&board, window, |workspace, _, _: &EditBoardFile, window, cx| {
                workspace.edit_board_file(window, cx)
            }),
            cx.subscribe_in(&model, window, |workspace, _, _: &VaultChanged, window, cx| {
                workspace.leave_if_gone(window, cx)
            }),
            cx.subscribe(&model, |workspace, _, entered: &Entered, cx| workspace.entered(entered, cx)),
            cx.subscribe(&model, |workspace, _, removed: &TaskRemoved, cx| workspace.forget_task(&removed.0, cx)),
            // Another app in front, you are not looking; back, you are.
            cx.observe_window_activation(window, |workspace, window, cx| workspace.look(window, cx)),
        ];
        let mut workspace = Workspace {
            model,
            board,
            spaces: HashMap::new(),
            starting: HashSet::new(),
            opening: HashMap::new(),
            hook_runs: HashMap::new(),
            hooks_next: HashMap::new(),
            rang: BTreeSet::new(),
            machine,
            folders: HashMap::new(),
            history: History::new(place, behind),
            sheet: None,
            focus_on_start: None,
            agent_on_start: None,
            trouble: None,
            note: None,
            delete_sheet: None,
            palette: None,
            add_vault: None,
            remove_vault: None,
            recent: Vec::new(),
            sign_offs: HashMap::new(),
            board_files: HashMap::new(),
            changes_views: HashMap::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        workspace.show(window, cx);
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
        if self.sheet.is_some() || self.delete_sheet.is_some() || self.add_vault.is_some() {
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
        if self.sheet.is_some() || self.delete_sheet.is_some() || self.add_vault.is_some() {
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
                // What works where the keyboard was, innermost first.
                let scopes = match self.current() {
                    Location::Board(_) => vec![Scope::Board, Scope::App],
                    Location::Space(_) => vec![Scope::Terminal, Scope::Space, Scope::App],
                    Location::SignOff(_) => vec![Scope::SignOff, Scope::App],
                    Location::BoardFile(_) | Location::Changes(..) => vec![Scope::App],
                };
                // On a sign-off, its changes join the commands (`atelier-diff-palette`).
                let changes = match self.current() {
                    Location::SignOff(task) => {
                        self.sign_offs.get(task).and_then(|(view, _)| view.read(cx).task_changes())
                    }
                    _ => None,
                };
                cx.new(|cx| Palette::commands(scopes, changes, window, cx))
            }
            Mode::Search => {
                let model = self.model.clone();
                cx.new(|cx| Palette::search(model, window, cx))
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
            Choice::Go(Place::Board(board)) => self.go(Location::Board(board), window, cx),
            Choice::Run(command) => window.dispatch_action(crate::command_action(command), cx),
            Choice::Changes(file) => {
                if let Some(task) = self.current().task().cloned() {
                    self.open_changes(&task, file, window, cx);
                }
            }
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
            if let SheetEvent::Created { task, open: true, agent } = event {
                if let Some(agent) = agent {
                    workspace.agent_on_start = Some((task.clone(), *agent));
                }
                workspace.open_task(task, window, cx);
            }
        });
        // This machine's clones join the repos offered once read, off the UI thread.
        let clones = self.machine.clones.clone();
        let reading = cx.background_executor().spawn(async move { task_folder::load_clones(&clones) });
        let weak = sheet.downgrade();
        cx.spawn(async move |_, cx| {
            let read = reading.await.map(|clones| clones.into_keys().collect::<Vec<_>>());
            let _ = weak.update(cx, |sheet, cx| match read {
                Ok(names) => sheet.add_clones(&names, cx),
                Err(e) => sheet.say(format!("the clones this Mac knows are unreadable, so not offered: {e}"), cx),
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

    /// A task landed in a column: that column's hooks run, off the UI thread, after any of its
    /// hooks still running. The last column's are sign-off's (§9, M3.8): a move alone never runs
    /// them.
    fn entered(&mut self, entered: &Entered, cx: &mut Context<Self>) {
        let vault = self.model.read(cx).vault();
        let Some(board) = vault.board(&entered.board) else { return };
        if board.config().done() == Some(entered.status.as_str()) {
            return;
        }
        let repos = vault.find(&entered.task).map(|(_, summary)| summary.repos.clone()).unwrap_or_default();
        let run = hooks::Run {
            board: entered.board.clone(),
            task: entered.task.clone(),
            status: entered.status.clone(),
            config: board.config().clone(),
            repos,
        };
        if self.hook_runs.contains_key(&run.task) {
            self.hooks_next.insert(run.task.clone(), run);
        } else {
            self.run_hooks(run, cx);
        }
    }

    /// Runs a column's hooks for a task; a failure is said in the status bar.
    fn run_hooks(&mut self, run: hooks::Run, cx: &mut Context<Self>) {
        let (root, machine, task) = (self.model.read(cx).root().to_path_buf(), self.machine.clone(), run.task.clone());
        // A thread of its own: a hook may run for minutes, and the background executor's few
        // threads are the disk's and git's.
        let running = crate::own_thread::spawn("atelier-hooks", move || hooks::run_for_status(&root, &machine, &run));
        let after = task.clone();
        let done = cx.spawn(async move |this, cx| {
            let said =
                running.await.unwrap_or_else(|| Some(format!("{after}: its hooks stopped short: Atelier has a bug")));
            let _ = this.update(cx, |workspace, cx| {
                workspace.hook_runs.remove(&after);
                if let Some(said) = said {
                    workspace.trouble = Some(said.into());
                    cx.notify();
                }
                if let Some(next) = workspace.hooks_next.remove(&after) {
                    workspace.run_hooks(next, cx);
                }
            });
        });
        self.hook_runs.insert(task, done);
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
            | Request::OpenSpace { task } => task.clone(),
            Request::Ping | Request::Status { .. } | Request::Wrote { .. } => {
                return answer(Err(Refusal::new(Code::Unknown, "not a request of a task's space")));
            }
        };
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
            return answer(failed(format!("the space of `{task}` is not open in Atelier: call open_space first")));
        };
        space.update(cx, |space, cx| match request {
            Request::Run { caller, pane, command, .. } => answer(space.run(caller, pane, command, window, cx)),
            Request::WaitForExit { pane, seconds, .. } => space.wait_for_exit(pane, seconds, answer, cx),
            Request::ReadPane { pane, lines, .. } => answer(space.read_pane(pane, lines, cx)),
            Request::OpenPane { caller, down, cwd, .. } => {
                answer(space.open_pane_beside(caller, down, cwd.map(PathBuf::from), window, cx))
            }
            Request::ClosePane { caller, pane, .. } => answer(space.close_pane_for(caller, pane, window, cx)),
            Request::OpenSpace { .. } | Request::Ping | Request::Status { .. } | Request::Wrote { .. } => {
                unreachable!("answered above")
            }
        });
    }

    /// Opens a task's space.
    pub fn open_task(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Location::Space(task.clone()), window, cx);
    }

    /// Opens a task's sign-off (its row's `review and sign off ↵`, ↵ on it).
    pub fn open_sign_off(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).vault().find(task).is_ok() {
            self.go(Location::SignOff(task.clone()), window, cx);
        }
    }

    /// The sign-off screen of `task`, once opened.
    #[cfg(test)]
    pub fn sign_off(&self, task: &TaskId) -> Option<&Entity<SignOffView>> {
        self.sign_offs.get(task).map(|(view, _)| view)
    }

    /// Starts a task's sign-off screen: what it needs read off the UI thread (git, the log, the
    /// hooks' places), who finished it from the agents.
    fn start_sign_off(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let vault = self.model.read(cx).vault();
        let Ok((board, summary)) = vault.find(&task) else { return };
        let (config, repos) = (board.config().clone(), summary.repos.clone());
        let board = board.name().to_string();
        let Some(done) = config.done().map(String::from) else { return };
        let root = self.model.read(cx).root().to_path_buf();
        let file = root.join(task_path(&board, &task));
        let agents = self.model.read(cx).agents().read(cx).agents();
        let finished = agents.last_in_task(&task).map(|(_, harness, at)| (harness.map(String::from), at));
        let machine = self.machine.clone();
        let load = {
            let task = task.clone();
            move || load_sign_off(&root, &machine, &board, &task, &repos, &config)
        };
        let view = cx.new(|cx| SignOffView::new(file, done, finished, load, cx));
        let signing = task.clone();
        let subscription =
            cx.subscribe_in(&view, window, move |workspace, _, event: &SignOffEvent, window, cx| match event {
                SignOffEvent::Signed => workspace.signed(&signing, window, cx),
                SignOffEvent::SendBack => workspace.send_back(&signing, window, cx),
                SignOffEvent::Changes(file) => workspace.open_changes(&signing, file.clone(), window, cx),
            });
        window.focus(&view.focus_handle(cx), cx);
        self.sign_offs.insert(task, (view, subscription));
    }

    /// Signed: back to its board, which shows it in its last column, and said.
    fn signed(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.sign_offs.remove(task);
        let board = self.model.read(cx).vault().board_of(task).map(String::from).unwrap_or_default();
        self.go(Location::Board(board), window, cx);
        self.note = Some(Note::Done { said: format!("signed off {task}"), failed: None });
        cx.notify();
    }

    /// Sent back: to the column before the one it is in (its hooks run as for any move), and its
    /// space opened at the agent that finished it, where you say why.
    fn send_back(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let vault = self.model.read(cx).vault();
        let Ok((board, summary)) = vault.find(task) else { return };
        let columns = &board.config().columns;
        let here = columns.iter().position(|column| column == board.column_of(summary)).unwrap_or(0);
        if let Some(back) = here.checked_sub(1).and_then(|at| columns.get(at)).cloned() {
            self.model.update(cx, |model, cx| model.move_task(task, &back, cx));
        }
        self.sign_offs.remove(task);
        let agents = self.model.read(cx).agents().read(cx).agents();
        let pane = agents.last_in_task(task).map(|(pane, _, _)| pane);
        match pane {
            Some(pane) => self.open_task_at(task.clone(), pane, window, cx),
            None => self.open_task(task, window, cx),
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
        // A sheet holds the window, as on the Mac, until it closes.
        if self.current() == &place || self.sheet.is_some() {
            return;
        }
        self.history.go(place);
        self.show(window, cx);
        self.save_location(cx);
    }

    /// ⌘[ and ⌘]: back or forward to the nearest place still there.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.is_some() {
            return;
        }
        let vault = self.model.read(cx).vault();
        let exists = |place: &Location| match place {
            Location::Board(board) | Location::BoardFile(board) => vault.board(board).is_some(),
            Location::Space(task) | Location::SignOff(task) | Location::Changes(task, _) => vault.find(task).is_ok(),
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
                let rest = plan.rest().to_vec();
                Some(cx.background_executor().spawn(async move { (delete::run(&rest, |path| trash(path)), plan) }))
            });
            let Ok(Some(rest)) = rest else { return };
            let (sent, plan) = rest.await;
            let _ = this.update(cx, |workspace, cx| {
                let said = plan.done(std::env::home_dir().as_deref());
                let failed = sent.err().map(|failed| {
                    let name =
                        failed.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                    format!("{name} stayed in .atelier: {}", delete::why(&failed.error))
                });
                workspace.note = Some(Note::Done { said, failed });
                cx.notify();
            });
        })
        .detach();
    }

    /// The sign-offs a hook stopped, what stopped each and when: said away from the window (§7).
    pub fn stopped_sign_offs(&self, cx: &App) -> Vec<atelier_core::notify::Stopped> {
        let stopped = self.sign_offs.iter().filter_map(|(task, (view, _))| {
            let (said, since) = view.read(cx).stopped()?;
            Some(atelier_core::notify::Stopped { task: task.clone(), said, since })
        });
        stopped.collect()
    }

    /// Opens `task`'s changes, `file` alone or every file (`atelier-diff-all`, `atelier-diff-file`).
    pub fn open_changes(&mut self, task: &TaskId, file: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).vault().find(task).is_ok() {
            self.go(Location::Changes(task.clone(), file), window, cx);
        }
    }

    /// What reading `task`'s changes needs, as a job for the background: its worktrees made where
    /// they are not, as sign-off does, then each one's diff.
    fn changes_load(
        &self,
        task: &TaskId,
        cx: &App,
    ) -> Option<impl FnOnce() -> crate::changes_view::Loaded + Send + 'static> {
        let vault = self.model.read(cx).vault();
        let (board, summary) = vault.find(task).ok()?;
        let (board, repos) = (board.name().to_string(), summary.repos.clone());
        let root = self.model.read(cx).root().to_path_buf();
        let (machine, task) = (self.machine.clone(), task.clone());
        Some(move || load_changes(&root, &machine, &board, &task, &repos))
    }

    /// Starts `task`'s changes view: read off the UI thread, followed as its code moves.
    fn start_changes(&mut self, task: TaskId, file: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(load) = self.changes_load(&task, cx) else { return };
        let view = cx.new(|cx| crate::changes_view::ChangesView::new(task.clone(), file, load, cx));
        let root = self.model.read(cx).root().to_path_buf();
        let mut subscriptions = vec![cx.subscribe_in(&view, window, {
            let root = root.clone();
            move |workspace, _, event: &crate::changes_view::ChangesEvent, window, cx| match event {
                crate::changes_view::ChangesEvent::Show(file) => {
                    let task = match workspace.current() {
                        Location::Changes(task, _) => task.clone(),
                        _ => return,
                    };
                    workspace.go(Location::Changes(task, file.clone()), window, cx);
                }
                crate::changes_view::ChangesEvent::Back => workspace.leave_changes(window, cx),
                crate::changes_view::ChangesEvent::Split(split) => keep_split(&root, *split, cx),
            }
        })];
        // Its code moving (a commit, an edit): read again.
        if let Some(code) = crate::vaults::code(&root, cx) {
            let following = task.clone();
            subscriptions.push(cx.observe(&code, move |workspace, _, cx| {
                let Some(load) = workspace.changes_load(&following, cx) else { return };
                if let Some((view, _)) = workspace.changes_views.get(&following) {
                    view.update(cx, |view, cx| view.reload(load, cx));
                }
            }));
        }
        self.changes_views.insert(task, (view, subscriptions));
    }

    /// Esc in a task's changes: back to where you came from (its sign-off), past each file shown.
    fn leave_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while matches!(self.current(), Location::Changes(..)) {
            let before = self.current().clone();
            self.step(false, window, cx);
            if *self.current() == before {
                // Nothing behind (opened at launch): its task's board.
                let board = self.board.read(cx).board().map(String::from).unwrap_or_default();
                self.go(Location::Board(board), window, cx);
                break;
            }
        }
    }

    /// The status bar's `3 to review`: the sign-off of the task waiting longest in review, and from
    /// one, the next.
    pub fn next_to_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tasks = atelier_core::board_view::to_review(self.model.read(cx).vault());
        let current = match self.current() {
            Location::SignOff(task) => Some(task.clone()),
            _ => None,
        };
        if let Some(next) = atelier_core::board_view::after(&tasks, current.as_ref()).cloned() {
            self.open_sign_off(&next, window, cx);
        }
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

    /// Edit board.yml…: the window shows the board's file in Atelier's editor, as opening a task
    /// shows its space. A board on the defaults gets its file written first, off the UI thread;
    /// one that cannot be is said.
    fn edit_board_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.board_shown(cx) else { return };
        let root = self.model.read(cx).root().to_path_buf();
        let name = board.name().to_string();
        let writing = cx.background_executor().spawn(async move { ops::board_file_to_edit(&root, &board) });
        cx.spawn_in(window, async move |this, cx| {
            let written = writing.await;
            let _ = this.update_in(cx, |workspace, window, cx| match written {
                Ok(_) => workspace.go(Location::BoardFile(name), window, cx),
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
        self.sign_offs.remove(task);
        self.starting.remove(task);
        self.folders.remove(task);
        self.hooks_next.remove(task);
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
            Location::BoardFile(board) => {
                self.board.update(cx, |view, cx| view.open(&board, cx));
                let path = self.model.read(cx).root().join(atelier_core::vault::config_path(&board));
                let reader = self
                    .board_files
                    .entry(board)
                    .or_insert_with(|| cx.new(|cx| ReaderView::new(path, "board.yml".into(), None, None, window, cx)));
                window.focus(&reader.focus_handle(cx), cx);
            }
            Location::Changes(task, file) => {
                let board = self.model.read(cx).vault().board_of(&task).map(String::from);
                if let Some(board) = board {
                    self.board.update(cx, |view, cx| view.open(&board, cx));
                }
                match self.changes_views.get(&task) {
                    Some((view, _)) => view.update(cx, |view, cx| view.show(file, cx)),
                    None => self.start_changes(task.clone(), file, window, cx),
                }
                if let Some((view, _)) = self.changes_views.get(&task) {
                    window.focus(&view.focus_handle(cx), cx);
                }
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
                match self.spaces.get(&task) {
                    Some(space) => focus_space(space, window, cx),
                    None => self.start_space(task, window, cx),
                }
            }
            Location::SignOff(task) => {
                // Its board behind it, as behind a space.
                let board = self.model.read(cx).vault().board_of(&task).map(String::from);
                if let Some(board) = board {
                    self.board.update(cx, |view, cx| view.open(&board, cx));
                }
                match self.sign_offs.get(&task) {
                    Some((view, _)) => window.focus(&view.focus_handle(cx), cx),
                    None => self.start_sign_off(task, window, cx),
                }
            }
        }
        self.look(window, cx);
        cx.notify();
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
        // Git and the disk, off the UI thread: the task folder first, so the space's shells open
        // where they work.
        let load = cx.background_executor().spawn({
            let (root, task) = (root.clone(), task.clone());
            async move { task_folder::open(&root, &machine, &board, &task, &repos) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let (loaded, env, folder) = load.await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                workspace.starting.remove(&task);
                workspace.folders.insert(task.clone(), folder);
                let store = Store { vault: root, task: task.clone() };
                let model = workspace.model.clone();
                let space = cx.new(|cx| SpaceView::reopen(None, store, model, loaded, env, window, cx));
                // The status bar reads the space, and the agents what it shows: both follow it.
                workspace._subscriptions.push(cx.observe_in(&space, window, |workspace, _, window, cx| {
                    workspace.look(window, cx);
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
                    match workspace.focus_on_start.take_if(|(waiting, _)| *waiting == task) {
                        Some((_, pane)) => space.update(cx, |space, cx| space.focus_pane_at(pane, window, cx)),
                        None => focus_space(&space, window, cx),
                    }
                }
                if let Some((_, agent)) = workspace.agent_on_start.take_if(|(waiting, _)| *waiting == task) {
                    let started = space.update(cx, |space, cx| space.start_agent_in_a_shell(agent, cx));
                    if !started {
                        let said = format!("{} not started", agent.title());
                        let why = "the space has no shell to start it in".to_string();
                        workspace.note = Some(Note::Done { said, failed: Some(why) });
                    }
                }
                // An agent asked for it: it hears its panes.
                let described = space.read(cx).describe(cx);
                for answer in workspace.opening.remove(&task).unwrap_or_default() {
                    answer(Ok(atelier_core::protocol::Reply::Said { text: described.clone() }));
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

/// What a column renamed says: `renamed in-progress to doing, with its 2 tasks`.
/// A task's changes, read: its worktrees made where they are not, each one's diff, its commits, and
/// whether you left the view split (`.atelier/changes.json`, this Mac's own). Git: off the UI thread.
fn load_changes(
    root: &Path,
    machine: &Machine,
    board: &str,
    task: &TaskId,
    repos: &[String],
) -> crate::changes_view::Loaded {
    let (plan, _, _) = task_folder::make(root, machine, board, task, repos);
    let several = plan.worktrees.len() > 1;
    let (mut files, mut commits, mut trouble) = (Vec::new(), 0, None);
    for worktree in plan.worktrees.iter().filter(|worktree| worktree.path.exists()) {
        let repo = worktree.repo.rsplit('/').next().unwrap_or(&worktree.repo).to_string();
        match atelier_core::diff::read(&worktree.path, atelier_core::diff::MAX_LINES) {
            Ok(diffs) => files.extend(diffs.into_iter().map(|diff| crate::changes_view::Changed {
                worktree: worktree.path.clone(),
                shown: crate::sign_off::shown_path(several.then_some(worktree.repo.as_str()), &diff.path),
                diff,
            })),
            Err(why) => trouble = Some(format!("{repo}: {why}")),
        }
        commits += atelier_core::changes::read(&worktree.path).map_or(0, |changes| changes.commits);
    }
    if plan.worktrees.is_empty() {
        trouble = Some("this task works in no repo: there is no code to compare".into());
    }
    let kept = std::fs::read_to_string(root.join(atelier_core::state::STATE_DIR).join(CHANGES_STATE)).ok();
    let split = kept
        .and_then(|text| atelier_core::json::Json::parse(&text).ok())
        .is_some_and(|json| matches!(json.get("split"), Some(atelier_core::json::Json::Bool(true))));
    crate::changes_view::Loaded { commits, files, trouble, split }
}

/// Where this Mac keeps how you left a task's changes, in the vault's own state.
const CHANGES_STATE: &str = "changes.json";

/// Keeps whether the changes view is split, for next time, off the UI thread; one that cannot be
/// written is said.
fn keep_split(root: &Path, split: bool, cx: &mut Context<Workspace>) {
    let root = root.to_path_buf();
    let writing = cx.background_executor().spawn(async move {
        let text = atelier_core::json::Json::object([("split", atelier_core::json::Json::Bool(split))]).to_string();
        let path = atelier_core::state::prepare(&root, Path::new(CHANGES_STATE))?;
        atelier_core::fs::write_atomic(&path, text.as_bytes())
    });
    cx.spawn(async move |workspace, cx| {
        if let Err(e) = writing.await {
            let _ = workspace.update(cx, |workspace, cx| {
                workspace.note =
                    Some(Note::Done { said: "unified or split not kept".into(), failed: Some(e.to_string()) });
                cx.notify();
            });
        }
    })
    .detach();
}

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

/// What a task's sign-off needs, read off the UI thread: its folder made where it is not (git),
/// its summary and decisions from its file, its log distilled, each worktree's changes, and its
/// board's last column's hooks planned where it works.
fn load_sign_off(
    root: &Path,
    machine: &Machine,
    board: &str,
    task: &TaskId,
    repos: &[String],
    config: &atelier_core::board::BoardConfig,
) -> crate::sign_off::Loaded {
    use atelier_core::{changes, command_log, distil, hooks, signoff};
    let (plan, _, _) = task_folder::make(root, machine, board, task, repos);
    let file = atelier_core::task::Task::load(&root.join(task_path(board, task))).ok();
    let log = command_log::read_last(&command_log::path(root, task), SIGN_OFF_LOG).unwrap_or_default();
    let several = plan.worktrees.len() > 1;
    let changes = plan
        .worktrees
        .iter()
        .filter(|worktree| worktree.path.exists())
        .map(|worktree| (several.then(|| worktree.repo.clone()), changes::read(&worktree.path)))
        .collect();
    let done = config.done().unwrap_or_default().to_string();
    let defaults = hooks::load_defaults(&machine.hook_defaults);
    let own = hooks::hooks_for(config, None, &done);
    let board_says = config.on_status.iter().any(|(column, _)| *column == done);
    // The board's own, else your defaults; unreadable defaults are said, and nothing runs.
    let (list, hooks_from, trouble) = match (board_says, defaults) {
        (true, _) => (own, "board.yml", None),
        (false, Ok(defaults)) => (hooks::hooks_for(config, defaults.as_ref(), &done), "your defaults", None),
        (false, Err(why)) => (Vec::new(), "your defaults", Some(format!("your default hooks are not read: {why}"))),
    };
    let runner = machine.hooks_shell.split_first().map(|(shell, args)| hooks::Runner {
        shell: PathBuf::from(shell),
        shell_args: args.to_vec(),
        env: task_folder::env(root, board, task, &plan).into_iter().collect(),
        timeout: hooks::TIMEOUT,
    });
    crate::sign_off::Loaded {
        summary: file.as_ref().and_then(signoff::summary),
        decisions: file.as_ref().map(signoff::decisions).unwrap_or_default(),
        commands: distil::distil(&log),
        counts: distil::counts(&log),
        changes,
        steps: hooks::steps(&list, &hooks::places(&plan)),
        runner,
        hooks_from,
        trouble,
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

/// The most of a task's log sign-off reads: its last lines.
const SIGN_OFF_LOG: usize = 10_000;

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
        let screen = match self.current() {
            Location::Space(task) => self.spaces.get(task).cloned().map(|space| space.into_any_element()),
            Location::SignOff(task) => self.sign_offs.get(task).map(|(view, _)| view.clone().into_any_element()),
            Location::Changes(task, _) => self.changes_views.get(task).map(|(view, _)| view.clone().into_any_element()),
            // In the window as a space's one pane: its ⌘S and ⌘W, a space's keys.
            Location::BoardFile(board) => self.board_files.get(board).map(|reader| {
                let (saving, closing) = (reader.clone(), reader.clone());
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .key_context("Space")
                    .on_action(move |_: &Save, _, cx| saving.update(cx, |reader, cx| reader.save(cx)))
                    .on_action(cx.listener(move |workspace, _: &CloseTab, window, cx| {
                        if closing.update(cx, |reader, cx| reader.ask_to_close(cx)) {
                            workspace.close_board_file(window, cx);
                        }
                    }))
                    .child(reader.clone())
                    .into_any_element()
            }),
            Location::Board(_) => None,
        };
        // A space and a sign-off run edge to edge, with their own padding; the board has the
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
            .on_action(cx.listener(|w, _: &GoBack, window, cx| w.step(false, window, cx)))
            .on_action(cx.listener(|w, _: &GoForward, window, cx| w.step(true, window, cx)))
            .on_action(cx.listener(|w, _: &NewTask, window, cx| w.new_task(None, window, cx)))
            .on_action(cx.listener(|w, _: &NextWaiting, window, cx| w.next_waiting(window, cx)))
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
        let machine = Machine {
            work: root_work(vault),
            clones: vault.0.join("clones.json"),
            hooks_shell: vec!["/bin/sh".into(), "-c".into()],
            hook_defaults: vault.0.join("hooks.yml"),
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
            .output()
            .unwrap();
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
        for _ in 0..300 {
            settle(cx);
            if let Some(space) = workspace.read_with(cx, |w, _| w.space(&task(id)).cloned()) {
                return space;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the space never started");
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
        assert_eq!(field_text(&workspace, cx, "column"), "in-progress");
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
            (0..300).any(|_| {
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
            (0..300).any(|_| {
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
    fn create_and_open_starts_the_agent_chosen_on_the_task_s_file(cx: &mut TestAppContext) {
        use atelier_core::agents::Harness;
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        // Claude Code not on this Mac: the first agent that is.
        let found = Harness::ALL.map(|harness| (harness, harness != Harness::Claude)).to_vec();
        cx.update(|_, cx| cx.set_global(crate::tab_menu::Installed(Some(found))));
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("Undo moves");
        settle(cx);
        assert_eq!(field_text(&workspace, cx, "agent"), "pi");
        assert_eq!(field_text(&workspace, cx, "spec-where"), " \u{b7} goes under ## Spec in undo-moves.md");
        assert!(cx.debug_bounds("new-task-agent-said").is_some(), "what the agent gets, said");
        click_on(cx, "select-agent");
        click_on(cx, "select-agent-0");
        assert_eq!(field_text(&workspace, cx, "agent"), "no agent");
        assert!(cx.debug_bounds("new-task-agent-said").is_none(), "no agent, nothing to say");
        click_on(cx, "select-agent");
        click_on(cx, "select-agent-2");
        assert_eq!(field_text(&workspace, cx, "agent"), "Codex");
        cx.simulate_keystrokes("cmd-enter");
        let typed = (0..300).any(|_| {
            settle(cx);
            let space = workspace.read_with(cx, |w, _| w.space(&task("undo-moves")).cloned());
            let screen = space.and_then(|space| {
                space.read_with(cx, |space, cx| space.focused_terminal().map(|t| t.read(cx).screen_text()))
            });
            let screen: String = screen.unwrap_or_default().lines().map(str::trim_end).collect();
            screen.contains("codex \"Your task is in $(atl task path). When you stop")
        });
        assert!(typed, "typed into the space's shell");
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
        for _ in 0..100 {
            settle(cx);
            if path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let file = std::fs::read_to_string(&path).unwrap();
        assert!(file.contains("repos: [github.com/org/api]"), "{file}");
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
        assert_eq!(field_text(&workspace, cx, "column"), "in-progress");
    }

    #[gpui::test]
    fn create_writes_the_task_and_the_board_shows_it_at_once(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.new_task(Some("in-progress".into()), window, cx));
        settle(cx);
        cx.simulate_input("Fix the auth");
        let sheet = workspace.read_with(cx, |w, _| w.sheet().cloned()).unwrap();
        sheet.update_in(cx, |sheet, window, cx| {
            sheet.set_spec("Refresh tokens.", window, cx);
            sheet.create(false, window, cx);
        });
        for _ in 0..100 {
            settle(cx);
            if !sheet_is_open(&workspace, cx) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!sheet_is_open(&workspace, cx), "{:?}", sheet.read_with(cx, |s, _| s.error()));
        let file = std::fs::read_to_string(vault.0.join("boards/b/fix-auth.md")).unwrap();
        assert!(
            file.contains("status: in-progress") && file.contains("# Fix the auth") && file.contains("Refresh tokens."),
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
        for _ in 0..100 {
            settle(cx);
            if opened(cx) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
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
        assert_eq!(workspace.read_with(cx, |w, _| w.folder(&task("api-task")).cloned()), Some(Folder::default()));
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

    /// The task's changes view, once it has read them.
    fn changes_shown(
        workspace: &Entity<Workspace>,
        cx: &mut VisualTestContext,
    ) -> Entity<crate::changes_view::ChangesView> {
        for _ in 0..300 {
            settle(cx);
            let view =
                workspace.read_with(cx, |w, _| w.changes_views.get(&task("api-task")).map(|(view, _)| view.clone()));
            if let Some(view) = view.filter(|view| view.read_with(cx, |view, _| view.is_loaded())) {
                return view;
            }
        }
        panic!("the changes never showed");
    }

    #[gpui::test]
    fn a_task_s_changes_show_every_file_folded_and_a_fold_opens(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[(
            "boards/b/api-task.md",
            "---\nstatus: review\nrepos: [github.com/org/api]\n---\n# Api\n",
        )]);
        a_task_with_changes(&vault);
        let (workspace, cx) = workspace(cx, &vault, None);
        workspace.update_in(cx, |w, window, cx| w.go(Location::Changes(task("api-task"), None), window, cx));
        let view = changes_shown(&workspace, cx);
        assert!(
            cx.debug_bounds("diff-header-0").is_some() && cx.debug_bounds("diff-header-1").is_some(),
            "a card per file"
        );
        assert!(
            cx.debug_bounds("changes-all").is_some() && cx.debug_bounds("changes-file-1").is_some(),
            "the files at the left"
        );
        let before = view.read_with(cx, |view, _| view.item_count());
        let fold = cx.debug_bounds("diff-fold-1").expect("long.txt's lines before its change, folded");
        cx.simulate_click(fold.center(), gpui::Modifiers::default());
        assert!(
            (0..300).any(|_| {
                settle(cx);
                view.read_with(cx, |view, _| view.item_count()) > before
            }),
            "opened: its lines read from the file"
        );
    }

    #[gpui::test]
    fn a_file_alone_the_keys_and_unified_or_split_kept(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[(
            "boards/b/api-task.md",
            "---\nstatus: review\nrepos: [github.com/org/api]\n---\n# Api\n",
        )]);
        a_task_with_changes(&vault);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::SignOff(task("api-task"))));
        workspace.update_in(cx, |w, window, cx| w.go(Location::Changes(task("api-task"), None), window, cx));
        changes_shown(&workspace, cx);
        let file = cx.debug_bounds("changes-file-1").unwrap().center();
        cx.simulate_click(file, gpui::Modifiers::default());
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Changes(task("api-task"), Some("new.rs".into())), "one file");
        assert!(cx.debug_bounds("changes-of").is_some(), "2 of 2");
        cx.simulate_keystrokes("up");
        settle(cx);
        assert_eq!(
            here(&workspace, cx),
            Location::Changes(task("api-task"), Some("long.txt".into())),
            "↑: the file before"
        );
        cx.simulate_keystrokes("s");
        settle(cx);
        assert!(cx.debug_bounds("diff-pair-2").is_some(), "split: both sides, after its fold");
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!(
            here(&workspace, cx),
            Location::SignOff(task("api-task")),
            "esc: back to its sign-off, past each file"
        );
        // Split is kept for the next time, in this Mac's own state.
        let kept = vault.0.join(".atelier/changes.json");
        assert!(
            (0..300).any(|_| {
                settle(cx);
                std::fs::read_to_string(&kept).is_ok_and(|text| text.contains("\"split\":true"))
            }),
            "kept: {:?}",
            std::fs::read_to_string(&kept)
        );
    }

    #[gpui::test]
    fn commands_on_a_sign_off_offer_its_changes_every_file_or_one(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[(
            "boards/b/api-task.md",
            "---\nstatus: review\nrepos: [github.com/org/api]\n---\n# Api\n",
        )]);
        a_task_with_changes(&vault);
        let (workspace, cx) = workspace(cx, &vault, Some(Location::SignOff(task("api-task"))));
        assert!((0..300).any(|_| {
            settle(cx);
            workspace.read_with(cx, |w, cx| w.sign_off(&task("api-task")).is_some_and(|view| view.read(cx).is_loaded()))
        }));
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("changes");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Changes(task("api-task"), None), "Show changes · all files");
        cx.simulate_keystrokes("escape");
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("new.rs");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(
            here(&workspace, cx),
            Location::Changes(task("api-task"), Some("new.rs".into())),
            "changed in this task"
        );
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
        for _ in 0..200 {
            settle(cx);
            if linked(cx) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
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
        let not_open =
            ask_live(&workspace, Request::ReadPane { task: task("drag-cards"), pane: PaneId(0), lines: 5 }, cx);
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
            Request::Run { task: task("drag-cards"), caller: Some(PaneId(0)), pane: None, command: "true".into() },
            cx,
        );
        assert!(matches!(ran.borrow().clone(), Some(Ok(Reply::Pane { .. }))), "{:?}", ran.borrow());
        let missing = ask_live(&workspace, Request::OpenSpace { task: task("nope") }, cx);
        assert!(missing.borrow().clone().unwrap().is_err());
    }

    #[gpui::test]
    fn a_task_entering_a_column_runs_its_hooks_and_a_failure_is_said(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            (
                "boards/b/board.yml",
                "columns: [todo, doing, review, done]\nhooks:\n  on_status:\n    doing: [\"echo $TASK_ID > $ATELIER_VAULT/ran-doing\"]\n    review: [\"echo broke; exit 4\", \"touch $ATELIER_VAULT/never\"]\n    done: [\"touch $ATELIER_VAULT/ran-done\"]\n",
            ),
            ("boards/b/fix-auth.md", "---\nstatus: todo\n---\n# Fix auth\n"),
        ]);
        let (workspace, cx) = workspace(cx, &vault, None);
        let model = workspace.read_with(cx, |w, _| w.model.clone());
        let until = |cx: &mut VisualTestContext, done: &dyn Fn(&mut VisualTestContext) -> bool| {
            for _ in 0..500 {
                if done(cx) {
                    return true;
                }
                settle(cx);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            false
        };
        // Your move, written: its column's hooks run, with the task's environment.
        model.update(cx, |model, cx| model.move_task(&task("fix-auth"), "doing", cx));
        let ran = vault.0.join("ran-doing");
        // Written, not only made: `>` makes the file before `echo` writes to it.
        let ok = until(cx, &|_| std::fs::read_to_string(&ran).is_ok_and(|text| text.ends_with('\n')));
        assert!(ok, "doing's hook ran: {:?}", workspace.read_with(cx, |w, _| w.trouble()));
        assert_eq!(std::fs::read_to_string(&ran).unwrap().trim(), "fix-auth");
        // Moved elsewhere (atl, an agent, an editor): its hooks run too; the first failure stops
        // the rest, and is said.
        std::fs::write(vault.0.join("boards/b/fix-auth.md"), "---\nstatus: review\n---\n# Fix auth\n").unwrap();
        assert!(until(cx, &|cx| workspace.read_with(cx, |w, _| w.trouble().is_some())), "said");
        let said = workspace.read_with(cx, |w, _| w.trouble().map(|said| said.to_string()));
        assert_eq!(said.as_deref(), Some("fix-auth \u{b7} review: echo broke; exit 4 failed \u{b7} exit 4"));
        assert!(!vault.0.join("never").exists(), "nothing after it ran");
        // The last column's hooks are sign-off's: a move alone never runs them.
        model.update(cx, |model, cx| model.move_task(&task("fix-auth"), "done", cx));
        for _ in 0..30 {
            settle(cx);
        }
        assert!(!vault.0.join("ran-done").exists());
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

    /// The palette's panel, while it is open.
    fn palette_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
        workspace.read_with(cx, |w, _| w.palette.is_some())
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
            (0..300).any(|_| {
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
        assert!((0..300).any(|_| {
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
        board.update(cx, |_, cx| cx.emit(rename("in-progress", "todo")));
        let refused = Note::Done {
            said: "in-progress kept its name".into(),
            failed: Some("this board already has a column `todo`".into()),
        };
        assert_eq!(said_done(&workspace, cx), Some(refused), "why, in coral");
        workspace.update(cx, |w, _| w.note = None);
        board.update(cx, |_, cx| cx.emit(rename("in-progress", "doing")));
        let said = Note::Done { said: "renamed in-progress to doing, with its 1 task".into(), failed: None };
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
        assert!(
            (0..300).any(|_| {
                settle(cx);
                doing(cx) == Some(("doing".into(), 1))
            }),
            "the board follows its files: {:?}",
            doing(cx)
        );
    }

    #[gpui::test]
    fn a_rename_says_when_this_mac_s_hooks_for_the_old_name_stop_running_for_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        // This Mac's defaults, for every board: keyed by a column's name, which they keep.
        std::fs::write(vault.0.join("hooks.yml"), "hooks:\n  on_status:\n    in-progress: [echo started]\n").unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        let board = workspace.read_with(cx, |w, _| w.board.clone());
        board
            .update(cx, |_, cx| cx.emit(crate::board::RenameColumn { from: "in-progress".into(), to: "doing".into() }));
        let said = Note::Done {
            said:
                "renamed in-progress to doing, with its 1 task \u{b7} this Mac's in-progress hooks no longer run for it"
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
            (0..300).any(|_| {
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
    fn edit_board_yml_opens_it_in_the_window_where_command_s_saves_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        edit_board_file(&workspace, cx);
        let defaults = "columns: [todo, in-progress, review, done]\n";
        assert!(
            (0..300).any(|_| {
                settle(cx);
                board_file_text(&workspace, cx).as_deref() == Some(defaults)
            }),
            "a board on the defaults gets its file, read into Atelier's editor"
        );
        cx.simulate_input("# ours\n");
        cx.simulate_keystrokes("cmd-s");
        let file = vault.0.join("boards/b/board.yml");
        assert!(
            (0..300).any(|_| {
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
        assert!((0..300).any(|_| {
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
    fn a_window_left_on_a_board_s_file_opens_there_its_board_behind(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        std::fs::write(vault.0.join("boards/b/board.yml"), "columns: [todo, done]\n").unwrap();
        let (workspace, cx) = workspace(cx, &vault, Some(Location::BoardFile("b".into())));
        assert_eq!(here(&workspace, cx), Location::BoardFile("b".into()));
        assert!((0..300).any(|_| {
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
        std::fs::write(vault.0.join("hooks.yml"), "hooks:\n  on_status:\n    in-progress: [echo started]\n").unwrap();
        // The board names the column with none: this Mac's never ran for it.
        let config = "columns: [todo, in-progress, review, done]\nhooks:\n  on_status:\n    in-progress: []\n";
        std::fs::write(vault.0.join("boards/b/board.yml"), config).unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        let board = workspace.read_with(cx, |w, _| w.board.clone());
        board
            .update(cx, |_, cx| cx.emit(crate::board::RenameColumn { from: "in-progress".into(), to: "doing".into() }));
        let said = Note::Done { said: "renamed in-progress to doing, with its 1 task".into(), failed: None };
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
        assert_eq!(config, "columns: [todo, in-progress, done]\n");
    }

    const WRITTEN: &[(&str, &str)] = &[
        (
            "boards/b/drag-cards.md",
            "---\nstatus: in-progress\n---\n# Drag tasks\n\n## Spec\n\nNever touches its worktree.\n",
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
        assert!((0..300).any(|_| {
            settle(cx);
            searched(&workspace, cx).as_deref() == Some("1 match in 1 task \u{b7} 1 board")
        }));
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Space(task("x")));
        assert!(!palette_open(&workspace, cx));
    }

    #[gpui::test]
    fn search_is_its_own_key_and_sits_as_the_mockup_draws_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(WRITTEN);
        let (workspace, cx) = workspace(cx, &vault, None);
        cx.simulate_keystrokes("cmd-shift-f");
        cx.simulate_input("worktree");
        assert!((0..300).any(|_| {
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
        assert!((0..300).any(|_| {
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
        let waiting = |cx: &mut VisualTestContext| agents.read_with(cx, |agents, _| agents.agents().unseen());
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
    fn a_task_with_no_agent_goes_to_the_trash_at_once_and_its_folder_stays(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let folder = vault.0.join("work/b/export-md/api");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".git"), "gitdir: /elsewhere\n").unwrap();
        let layout = atelier_core::space_file::path(&vault.0, &task("export-md"));
        std::fs::create_dir_all(layout.parent().unwrap()).unwrap();
        std::fs::write(&layout, "{}").unwrap();
        let (workspace, cx) = workspace(cx, &vault, None);
        let sent = fake_trash(cx, vault.0.join("../trash-of-the-test"), Default::default());
        workspace.update_in(cx, |w, window, cx| w.delete_task(&task("export-md"), window, cx));
        let gone = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.model.read(cx).vault().find(&task("export-md")).is_err())
        };
        assert!((0..300).any(|_| {
            settle(cx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            gone(cx)
        }));
        let file = vault.0.join("boards/b/export-md.md");
        assert!((0..300).any(|_| {
            settle(cx);
            sent.lock().unwrap().len() == 2
        }));
        assert_eq!(*sent.lock().unwrap(), [file, layout], "the file first, then its layout");
        assert!(folder.join(".git").exists(), "its worktree stays");
        let said = note(&workspace, cx);
        let expected = format!(
            "export-md.md is in the Trash \u{b7} its folder stays at {}",
            vault.0.join("work/b/export-md").display()
        );
        assert_eq!(said, Some(Note::Done { said: expected, failed: None }));
    }

    #[gpui::test]
    fn a_task_with_a_live_agent_asks_first_and_cancel_leaves_everything(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        let agents = workspace.read_with(cx, |w, cx| w.model.read(cx).agents().clone());
        let sent = fake_trash(cx, vault.0.join("../trash-of-the-test"), Default::default());
        agents.update(cx, |agents, cx| {
            agents.opened(&task("export-md"), PaneId(0));
            let claude = atelier_core::agents::Detail { harness: Some("claude".into()), ..Default::default() };
            let working = atelier_core::agents::Report::Working;
            agents
                .report_with(&task("export-md"), PaneId(0), working, claude, std::time::SystemTime::now(), cx)
                .unwrap();
        });
        let asked = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
            (0..300).any(|_| {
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
                "Claude Code is running in this task. Deleting stops them.".to_string(),
                "export-md.md".to_string(),
                None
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
        assert!((0..300).any(|_| {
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
        assert!((0..300).any(|_| {
            settle(cx);
            matches!(note(&workspace, cx), Some(Note::Done { .. }))
        }));
        let expected = Note::Done {
            said: "export-md.md is in the Trash".into(),
            failed: Some("export-md.json stayed in .atelier: permission denied".into()),
        };
        assert_eq!(note(&workspace, cx), Some(expected), "the task is gone; what stayed is said in coral");
    }

    #[gpui::test]
    fn a_trash_that_refuses_leaves_the_task_says_why_and_retry_deletes(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (workspace, cx) = workspace(cx, &vault, None);
        let refuse = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let sent = fake_trash(cx, vault.0.join("../trash-of-the-test"), refuse.clone());
        workspace.update_in(cx, |w, window, cx| w.delete_task(&task("export-md"), window, cx));
        assert!((0..300).any(|_| {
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
        assert!((0..300).any(|_| {
            settle(cx);
            sent.lock().unwrap().len() == 1
        }));
        assert!(matches!(note(&workspace, cx), Some(Note::Done { .. })));
    }

    const IN_REVIEW: &[(&str, &str)] = &[
        ("boards/b/board.yml", "columns: [todo, in-progress, review, done]\n"),
        (
            "boards/b/pane-layout.md",
            "---\nstatus: review\n---\n# Persist pane layout\n\n## Work log\n- 2026-12-04: It saves on every change.\n",
        ),
    ];

    fn status_of(vault: &TempDir, id: &str) -> String {
        let task = std::fs::read_to_string(vault.0.join(format!("boards/b/{id}.md"))).unwrap();
        task.lines().find_map(|line| line.strip_prefix("status: ")).unwrap_or_default().trim().to_string()
    }

    /// Opens `task`'s sign-off and waits for it to have read what it needs.
    fn signing(workspace: &Entity<Workspace>, task: &TaskId, cx: &mut VisualTestContext) {
        workspace.update_in(cx, |w, window, cx| w.open_sign_off(task, window, cx));
        let loaded = (0..300).any(|_| {
            settle(cx);
            workspace.read_with(cx, |w, cx| w.sign_off(task).is_some_and(|view| view.read(cx).is_loaded()))
        });
        assert!(loaded);
    }

    #[gpui::test]
    fn signing_off_writes_the_task_done_and_goes_back_to_its_board(cx: &mut TestAppContext) {
        let vault = TempDir::vault(IN_REVIEW);
        let (workspace, cx) = workspace(cx, &vault, None);
        let task = task("pane-layout");
        signing(&workspace, &task, cx);
        assert_eq!(here(&workspace, cx), Location::SignOff(task.clone()));
        cx.simulate_keystrokes("cmd-[");
        settle(cx);
        assert_eq!(here(&workspace, cx), Location::Board("b".into()), "back is its board");
        cx.simulate_keystrokes("cmd-]");
        settle(cx);
        // No hooks for done: ⌘↵ signs at once.
        cx.simulate_keystrokes("cmd-enter");
        let done = (0..300).any(|_| {
            settle(cx);
            status_of(&vault, "pane-layout") == "done"
        });
        assert!(done, "signed");
        assert!((0..300).any(|_| {
            settle(cx);
            here(&workspace, cx) == Location::Board("b".into())
        }));
        let note = workspace.read_with(cx, |w, _| w.note().cloned());
        assert_eq!(note, Some(Note::Done { said: "signed off pane-layout".into(), failed: None }));
    }

    #[gpui::test]
    fn send_back_moves_it_to_the_column_before_and_opens_its_space(cx: &mut TestAppContext) {
        let vault = TempDir::vault(IN_REVIEW);
        let (workspace, cx) = workspace(cx, &vault, None);
        let task = task("pane-layout");
        signing(&workspace, &task, cx);
        cx.simulate_keystrokes("cmd-shift-enter");
        let back = (0..300).any(|_| {
            settle(cx);
            status_of(&vault, "pane-layout") == "in-progress"
        });
        assert!(back, "to the column before review");
        assert_eq!(here(&workspace, cx), Location::Space(task), "its space, to say why");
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
        for _ in 0..300 {
            settle(cx);
            pid = started(cx);
            if pid.is_some() {
                break;
            }
        }
        let pid = pid.expect("its shell runs");
        // Still there: a process that has ended but is not reaped yet (a zombie) counts as gone.
        let alive = |pid: u32| {
            let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
            let stat = String::from_utf8_lossy(&out.stdout);
            !stat.trim().is_empty() && !stat.trim().starts_with('Z')
        };
        assert!(alive(pid));
        let model = workspace.read_with(cx, |w, _| w.model.clone());
        model.update(cx, |model, cx| model.removed("boards/b/export-md.md".into(), cx));
        settle(cx);
        assert!(workspace.read_with(cx, |w, _| w.space(&task("export-md")).is_none()), "its space is let go");
        // Hung up at once; killed after a grace if anything lingers.
        let ended = (0..300).any(|_| {
            settle(cx);
            std::thread::sleep(std::time::Duration::from_millis(10));
            !alive(pid)
        });
        assert!(ended, "and its programs end with it");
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
