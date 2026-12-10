//! A space: its panes, split and resized (decisions.md §6 Space). The tree lives in
//! `atelier_core::space`; this draws it, with hairline dividers you can drag.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use atelier_core::runs::{self, Run};
use atelier_core::space::{self as layout_tree, Axis, Closed, Direction, Layout, Node, PaneId, SplitId, Tabs};
use atelier_core::space_file::{self, AgentSession, SavedPane, SavedSpace};
use atelier_core::state::StateFileError;
use atelier_core::task::TaskId;
use atelier_terminal::session::working_directory;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseMoveEvent, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, WeakEntity, Window, actions, canvas, deferred, div, prelude::FluentBuilder, px, relative,
    svg,
};

use crate::agents_model::AgentsModel;
use crate::board::OpenTask;
use crate::check_pane::{CheckEvent, CheckPane};
use crate::diff_pane::{DiffEvent, DiffPane};
use crate::dot::{DotState, dot};
use crate::pane::Face;
use crate::preview::Previewed;
use crate::reader::ReaderView;
use crate::task_file::TaskFileView;
use crate::terminal_view::{
    Answered, Bell, CommandEnded, Exited, Interrupted, NotPasted, OpenFile, Renamed, RunningChanged, TerminalView,
};
use crate::theme::{colour, layout, motion, text};
use crate::vault_model::VaultModel;
use atelier_core::agents::{Detail, Report};
use atelier_core::protocol::{Refusal, Reply, Response};

actions!(
    space,
    [
        ShowTaskFile,
        ShowDiff,
        SplitRight,
        SplitDown,
        CloseTab,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        ResizeLeft,
        ResizeDown,
        ResizeUp,
        ResizeRight,
        EvenOut,
        RenameTab,
        TextBigger,
        TextSmaller,
        TextReset,
        NewTab,
        ChooseFile,
        ReopenTab,
        NextTab,
        PreviousTab,
        Tab1,
        Tab2,
        Tab3,
        Tab4,
        Tab5,
        Tab6,
        Tab7,
        Tab8,
        Tab9,
        MoveTabLeft,
        MoveTabRight,
        MoveTabToLeft,
        MoveTabToRight,
        MoveTabToUp,
        MoveTabToDown,
        Save
    ]
);

/// What each pane runs: your login shell, or a program (tests use `/bin/cat`).
type Program = Option<(String, Vec<String>)>;

/// Bounds recorded while painting, for dragging dividers and sizing splits.
#[derive(Default)]
struct Measured {
    splits: HashMap<SplitId, Bounds<Pixels>>,
    panes: HashMap<PaneId, Bounds<Pixels>>,
    /// Each tab of a strip, and each pane's strip (or its one tab's header), for dropping a tab.
    tabs: HashMap<PaneId, Bounds<Pixels>>,
    strips: HashMap<PaneId, Bounds<Pixels>>,
}

/// A tab being dragged.
#[derive(Clone, Copy, Debug)]
pub struct DraggedTab(PaneId);

/// A dragged tab's copy, under the pointer: as it looks in its strip.
struct TabPreview {
    face: Face,
}

impl Render for TabPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = SharedString::from("tab-preview-dot");
        div()
            .h(px(layout::TAB_STRIP_HEIGHT))
            .px(px(layout::TAB_PAD_X))
            .flex()
            .items_center()
            .gap(px(layout::TAB_GAP))
            .bg(colour::GROUND)
            .border(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .font_family(text::FAMILY)
            .text_size(px(text::META))
            .line_height(relative(text::LINE_HEIGHT))
            .text_color(colour::TEXT)
            .whitespace_nowrap()
            .children(self.face.dot.map(|state| dot(state, id, cx.reduce_motion())))
            .child(self.face.label.clone())
    }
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
    /// What shell panes showed when Atelier last quit, each taken as its pane opens.
    restoring: HashMap<PaneId, Vec<u8>>,
    /// Agent sessions carried from the saved space until agents run in panes (M3.3).
    agents: BTreeMap<PaneId, AgentSession>,
    /// Where the space is saved, when it is.
    saving: Option<Saving>,
    /// What went wrong saving or restoring, for the status bar.
    trouble: Option<SharedString>,
    /// The task's environment (`TASK_ID`, `TASK_FILE`, `TASK_DIR`, `BOARD`, `ATELIER_VAULT`), for every
    /// program.
    env: HashMap<String, String>,
    /// Where its task's folder was and is now, each time its task went to another board: what it
    /// saves from then on is where its folder went (its files read through the link left there).
    folder_moves: Vec<(PathBuf, PathBuf)>,
    /// The vault, for the task file's pane; `None` for a space of no task (tests).
    model: Option<Entity<VaultModel>>,
    task: Option<TaskId>,
    /// The task file's pane, while it is open: at most one.
    /// The panes showing something other than a terminal: the task's markdown, the file reader,
    /// the diff; at most one task file and one diff.
    files: BTreeMap<PaneId, FilePane>,
    /// How the task's diff is read, for a diff pane.
    diff_source: Option<DiffSource>,
    _subscriptions: HashMap<PaneId, Vec<Subscription>>,
    _on_quit: Option<Subscription>,
    /// The agents' states, shown in the panes' headers.
    _agents: Option<Subscription>,
    /// What agents run in the space's panes (MCP `run`), by pane.
    runs: HashMap<PaneId, AgentRun>,
    /// Agents waiting for a run to end (`wait_for_exit`), each answered once.
    waiters: Vec<Waiter>,
    next_waiter: u64,
    /// Each pane's agent's last report: a turn ends when one turns to done.
    reported: HashMap<PaneId, Report>,
    /// The tabs last closed, the last at the end, for ⇧⌘T (the last `MAX_CLOSED`, while the app
    /// runs).
    closed: Vec<ClosedTab>,
    /// The tab under the pointer in a strip: it shows its close button.
    hovered_tab: Option<PaneId>,
    /// A file's tab right-clicked: its menu (Show in Finder), where it was asked.
    tab_menu: Option<(PaneId, gpui::Point<Pixels>)>,
    /// The tab being dragged, veiled where it was, and where it would land if let go now.
    dragging_tab: Option<PaneId>,
    /// Whether the window shows it (its workspace's place, its vault shown): one not shown keeps
    /// its focused pane but never moves the window's keyboard.
    shown: bool,
    drop: Option<Drop>,
}

/// A tab closed, where it goes back, and what it comes back as.
struct ClosedTab {
    closed: Closed,
    reopens: Reopens,
}

/// What a closed tab comes back as: its old output does not come back with it.
enum Reopens {
    /// A shell, in its last folder.
    Shell(Option<PathBuf>),
    /// An agent, resumed in its last folder, waiting on you.
    Agent(AgentSession, Option<PathBuf>),
    TaskFile,
    File(PathBuf),
    Diff,
}

/// How a space reads its task's diff (`diff_pane`): a job for the background, and the vault's
/// code state, whose moves read it again.
#[derive(Clone)]
pub struct DiffSource {
    pub load: crate::diff_pane::Load,
    pub code: Option<Entity<crate::code_model::CodeModel>>,
    /// Where the files you viewed are kept: the vault, and the task.
    pub vault: PathBuf,
    pub task: TaskId,
}

/// What a task's space opens with: its saved layout (or why it cannot be read), its task's
/// environment for its shells, and how its diff is read.
pub struct Opened {
    pub loaded: Result<SavedSpace, StateFileError>,
    pub env: HashMap<String, String>,
    pub diff: Option<DiffSource>,
    /// What its shell panes showed when Atelier last quit, each with its `restored` line.
    pub histories: HashMap<PaneId, Vec<u8>>,
    /// Its folder just made copies of its repos: its first shell pane sets them up before your
    /// shell (`shell::SetupLine`).
    pub setup: bool,
}

/// Where this Mac keeps panes' histories (`core::histories`): Atelier's folder, set at launch. None
/// in a test that does not set it, so tests never touch it.
pub struct Histories(pub PathBuf);

impl gpui::Global for Histories {}

/// A task's kept histories as its panes start with them, read off the UI thread: each with the
/// line saying it was restored and how long ago.
pub fn load_histories(root: &Path, vault: &Path, task: &TaskId, now: SystemTime) -> HashMap<PaneId, Vec<u8>> {
    let kept = atelier_core::histories::load(&atelier_core::histories::dir(root, vault, task));
    kept.into_iter()
        .map(|(pane, (history, at))| {
            let age = now.duration_since(at).unwrap_or_default();
            (PaneId(pane), atelier_core::histories::restored(&history, age))
        })
        .collect()
}

impl Opened {
    /// A saved layout alone: no environment, no diff.
    #[cfg(test)]
    pub fn bare(loaded: Result<SavedSpace, StateFileError>) -> Opened {
        Opened { loaded, env: HashMap::new(), diff: None, histories: HashMap::new(), setup: false }
    }
}

/// What an agent asks to run (MCP `run`): its command, the name its pane is given, and whether it
/// shows at once (`show_now`) rather than once it has run ten seconds.
#[derive(Clone, Debug, Default)]
pub struct ToRun {
    pub command: String,
    pub name: Option<String>,
    pub show_now: bool,
}

#[cfg(test)]
impl ToRun {
    pub fn new(command: impl Into<String>) -> ToRun {
        ToRun { command: command.into(), ..ToRun::default() }
    }

    pub fn named(self, name: &str) -> ToRun {
        ToRun { name: Some(name.to_string()), ..self }
    }

    pub fn now(self) -> ToRun {
        ToRun { show_now: true, ..self }
    }
}

/// A run, and whether its pane was made for it (it closes when it folds away) or is a pane it
/// was typed into (only its run is let go).
struct AgentRun {
    run: Run,
    made: bool,
}

/// An agent waiting for the run in `pane` to end.
struct Waiter {
    id: u64,
    pane: PaneId,
    answer: Answer,
}

/// A pane showing something other than a terminal: the task's markdown, a file, the diff.
#[derive(Clone)]
enum FilePane {
    Task(Entity<TaskFileView>),
    Reader(Entity<ReaderView>),
    Diff(Entity<DiffPane>),
    /// A hook's output, when it stopped the task's move: never saved, never reopened.
    Check(Entity<CheckPane>),
}

impl FilePane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            FilePane::Task(view) => view.focus_handle(cx),
            FilePane::Reader(view) => view.focus_handle(cx),
            FilePane::Diff(view) => view.focus_handle(cx),
            FilePane::Check(view) => view.focus_handle(cx),
        }
    }
}

struct Saving {
    store: Store,
    /// The layout last saved, or about to be, its panes' agent sessions, and the markdown panes
    /// that showed their preview.
    written: Layout,
    written_agents: BTreeMap<PaneId, AgentSession>,
    written_preview: BTreeSet<PaneId>,
    /// When the layout last changed, and whether a timer is armed to save it once it holds still.
    changed_at: Instant,
    armed: bool,
    /// Save jobs made, and the number of the last one written: an older job does nothing.
    jobs: u64,
    last_write: Arc<Mutex<u64>>,
}

pub use atelier_core::socket::PANE_ENV;

fn no_pane(pane: PaneId) -> Refusal {
    Refusal::failed(format!("there is no pane {} in this space", pane.0))
}

/// Where the answer to an agent's request goes (the socket's connection), once there is one.
pub type Answer = Box<dyn FnOnce(Response)>;

/// A program in one of the space's panes rang the bell.
pub struct Rang;

impl gpui::EventEmitter<Rang> for SpaceView {}

impl gpui::EventEmitter<NotPasted> for SpaceView {}

/// A task's id ⌘-clicked in one of its panes: the window goes to that task's space.
impl gpui::EventEmitter<OpenTask> for SpaceView {}

/// Where a space is saved: a vault, and the space's task (`None` until tasks open, M2.3).
#[derive(Clone, Debug)]
pub struct Store {
    pub vault: PathBuf,
    pub task: TaskId,
}

impl SpaceView {
    /// The space `store` saved, as `space_file::load_to_reopen` read it (off the UI thread), or a
    /// fresh one if it could not be read; every change is saved from then on.
    pub fn reopen(
        program: Program,
        store: Store,
        model: Entity<VaultModel>,
        opened: Opened,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SpaceView {
        let Opened { loaded, env, diff, histories, setup } = opened;
        // What its first shell pane runs before your shell, when its copies were just made.
        let mut setup = setup.then(|| cx.try_global::<crate::shell::SetupLine>().map(|line| line.0.clone())).flatten();
        let task = store.task.clone();
        let mut space = SpaceView::empty(program, cx);
        space.diff_source = diff;
        {
            let agents = model.read(cx).agents().clone();
            space._agents = Some(cx.observe_in(&agents, window, |space, _, window, cx| space.show_agents(window, cx)));
        }
        space.model = Some(model);
        space.env = env;
        space.task = Some(task);
        space.restoring = histories;
        match loaded {
            Ok(saved) => {
                space.layout = saved.layout;
                let arrange = saved.arrange;
                let mut panes = saved.panes;
                for pane in space.layout.tabs() {
                    let saved = panes.remove(&pane).unwrap_or_default();
                    if saved.task_file && space.task_file().is_none() {
                        space.open_task_file(pane, window, cx);
                        if saved.preview
                            && let Some(view) = space.task_file().cloned()
                        {
                            view.update(cx, |view, cx| view.set_preview(true, window, cx));
                        }
                    } else if saved.diff && space.diff_pane().is_none() && space.diff_source.is_some() {
                        space.open_diff(pane, cx);
                    } else if let Some(file) = saved.file {
                        space.open_reader(pane, file, None, None, None, window, cx);
                        if saved.preview
                            && let Some(FilePane::Reader(view)) = space.files.get(&pane).cloned()
                        {
                            view.update(cx, |view, cx| view.set_preview(true, window, cx));
                        }
                    } else {
                        // An agent's pane comes back by its agent's resume, which redraws it.
                        if saved.agent.is_some() {
                            space.restoring.remove(&pane);
                        }
                        // Not in an agent's pane: what resumes it would be read as an answer.
                        let first = if saved.agent.is_none() { setup.take() } else { None };
                        space.open_first(pane, saved.cwd, first, window, cx);
                        if let Some(agent) = saved.agent {
                            space.resume(pane, &agent, cx);
                            space.agents.insert(pane, agent);
                        }
                    }
                }
                // What is left was kept for panes it no longer has: a new pane never starts with it.
                space.restoring.clear();
                space.saving = Some(Saving {
                    store,
                    written: space.layout.clone(),
                    written_agents: space.agents.clone(),
                    written_preview: space.previewing(cx),
                    changed_at: cx.background_executor().now(),
                    armed: false,
                    jobs: 0,
                    last_write: Arc::default(),
                });
                // Its task landed in a column with a layout while it was closed: arranged now, and
                // saved so, the request with it, as any change to its layout is.
                if let Some(preset) = arrange {
                    space.arrange(preset, window, cx);
                }
            }
            Err(e) => {
                // Left as it is, to be repaired or kept: this space is not saved over it.
                space.trouble = Some(format!("layout not restored: {e}").into());
                let folder = space.folder_for_new(cx);
                space.open_first(space.layout.focused(), folder, setup.take(), window, cx);
            }
        }
        space._on_quit = Some(Self::at_quit(cx));
        space
    }

    /// Quitting saves where each shell is now, `cd`s since the last change included, and its shell
    /// panes' histories (read here, which is sure to finish: a full pane reads in about 15 ms),
    /// written off the UI thread, which quitting waits for. Then all that runs in its panes is hung
    /// up, as closing each would: the app's process ending hangs up only each pane's program and
    /// its foreground job, and a prompt's workers ran on for ever.
    fn at_quit(cx: &mut Context<Self>) -> Subscription {
        cx.on_app_quit(|space, cx| {
            let job = space.save_job(cx);
            let histories = space.histories_job(cx);
            let programs: Vec<u32> = space.panes.values().filter_map(|pane| pane.read(cx).pid()).collect();
            cx.background_executor().spawn(async move {
                if let Some(job) = job {
                    let _ = job();
                }
                // Quitting, nowhere is left to say a failure.
                if let Some(histories) = histories {
                    let _ = histories();
                }
                // Once saved: each shell's folder is read from it.
                atelier_terminal::session::hang_up_sessions(&programs);
            })
        })
    }

    /// The task file's pane, while it is open.
    /// Saves what its task files have not yet, off the UI thread, as closing their tabs does: the
    /// space is let go (its vault removed).
    pub fn save_files(&mut self, cx: &mut App) {
        for file in self.files.values() {
            if let FilePane::Task(view) = file {
                view.update(cx, |view, cx| view.save_in_background(cx)).detach();
            }
        }
    }

    pub fn task_file(&self) -> Option<&Entity<TaskFileView>> {
        self.files.values().find_map(|file| match file {
            FilePane::Task(view) => Some(view),
            FilePane::Reader(_) | FilePane::Diff(_) | FilePane::Check(_) => None,
        })
    }

    /// The pane showing the task's diff, while one does.
    pub fn diff_pane(&self) -> Option<PaneId> {
        self.files.iter().find(|(_, file)| matches!(file, FilePane::Diff(_))).map(|(pane, _)| *pane)
    }

    /// Which pane shows the task file, or the reader.
    fn file_pane(&self, reader: bool) -> Option<PaneId> {
        let wanted = |file: &FilePane| match file {
            FilePane::Reader(_) => reader,
            FilePane::Task(_) => !reader,
            FilePane::Diff(_) | FilePane::Check(_) => false,
        };
        self.files.iter().find(|(_, file)| wanted(file)).map(|(pane, _)| *pane)
    }

    /// ⇧⌘G: the task's diff, shown where it is, else a tab at the end of the focused pane's strip.
    fn show_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.diff_pane() {
            self.focus_pane_at(open, window, cx);
            return;
        }
        if self.diff_source.is_none() {
            return;
        }
        let tab = self.layout.new_tab();
        self.open_diff(tab, cx);
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Opens the task's diff in a pane of the tree.
    fn open_diff(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        let Some(source) = self.diff_source.clone() else { return };
        let model = self.model.clone();
        let view = cx.new(|cx| DiffPane::new(source.load, source.code, source.vault, source.task, model, cx));
        // Its tab says its branch once read: the space draws again when it changes. A note sent
        // from it is typed into the space's agent.
        let subscriptions = vec![
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe(&view, |space, _, event: &DiffEvent, cx| match event {
                DiffEvent::Send(note) => drop(space.send_to_agent(note, cx)),
            }),
        ];
        self._subscriptions.insert(pane, subscriptions);
        self.files.insert(pane, FilePane::Diff(view));
        self.tell_diff_its_agent(cx);
    }

    /// Arranges the space as `preset` (its task landed in a column with that layout): every tab
    /// kept, the task file, the diff and the agent each in its place (`Layout::arranged`), what it
    /// needs and has not opened; saved as any change to its layout is.
    pub fn arrange(&mut self, preset: atelier_core::space::Preset, window: &mut Window, cx: &mut Context<Self>) {
        let agent = self.agent_pane(cx).or_else(|| self.agents.keys().next().copied());
        let roles = atelier_core::space::Roles { task_file: self.file_pane(false), diff: self.diff_pane(), agent };
        let (layout, made) = self.layout.arranged(preset, roles);
        self.layout = layout;
        if let Some(tab) = made.task_file {
            self.open_task_file(tab, window, cx);
        }
        if preset.previews_task_file()
            && let Some(view) = self.task_file().cloned()
        {
            view.update(cx, |view, cx| view.set_preview(true, window, cx));
        }
        if let Some(tab) = made.diff {
            self.open_diff(tab, cx);
        }
        if let Some(tab) = made.shell {
            let folder = self.folder_for_new(cx);
            self.open(tab, folder, window, cx);
        }
        self.focus_pane(window, cx);
        self.note_changes(cx);
        cx.notify();
    }

    /// The pane of the space's agent that last said something: where a note from the diff goes.
    fn agent_pane(&self, cx: &App) -> Option<PaneId> {
        let (task, agents) = (self.task.as_ref()?, self.agents_model(cx)?);
        let agents = agents.read(cx).agents();
        let heard = self.panes.keys().filter_map(|pane| Some((*pane, agents.of_pane(task, *pane)?.since)));
        heard.max_by_key(|(_, since)| *since).map(|(pane, _)| pane)
    }

    /// Tells the diff and a hook's output which agent what they send goes to, by its tab's name.
    fn tell_diff_its_agent(&self, cx: &mut Context<Self>) {
        let agent = self.agent_pane(cx).and_then(|pane| self.face(pane, cx)).map(|face| face.label);
        let senders: Vec<FilePane> = self.files.values().cloned().collect();
        for file in senders {
            match file {
                FilePane::Diff(view) => view.update(cx, |view, cx| view.set_agent(agent.clone(), cx)),
                FilePane::Check(view) => view.update(cx, |view, cx| view.set_agent(agent.clone(), cx)),
                FilePane::Task(_) | FilePane::Reader(_) => {}
            }
        }
    }

    /// A hook's output, when it stopped the task's move: a tab at the end of the agent's pane's
    /// strip (else the focused pane's), shown, a coral dot on it; the one before goes. Its tab,
    /// which `read_pane` reads.
    pub fn show_check(
        &mut self,
        title: String,
        output: String,
        ended: String,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneId {
        self.close_checks(window, cx);
        if let Some(agent) = self.agent_pane(cx).filter(|pane| self.layout.tabs().contains(pane)) {
            self.layout.focus(agent);
        }
        let tab = self.layout.new_tab();
        let view = cx.new(|cx| CheckPane::new(title, output, ended, message, cx));
        let subscriptions = vec![
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe(&view, |space, _, event: &CheckEvent, cx| match event {
                CheckEvent::Send(message) => drop(space.send_to_agent(message, cx)),
            }),
        ];
        self._subscriptions.insert(tab, subscriptions);
        self.files.insert(tab, FilePane::Check(view));
        self.tell_diff_its_agent(cx);
        self.show_strips(cx);
        self.focus_pane(window, cx);
        cx.notify();
        tab
    }

    /// A hook's output let go: its move went on.
    pub fn close_checks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let checks: Vec<PaneId> =
            self.files.iter().filter(|(_, file)| matches!(file, FilePane::Check(_))).map(|(tab, _)| *tab).collect();
        for tab in checks {
            self.close(tab, window, cx);
        }
    }

    /// A hook's output shown, for tests.
    #[cfg(test)]
    pub fn check_output(&self, cx: &App) -> Option<String> {
        self.files.values().find_map(|file| match file {
            FilePane::Check(view) => Some(view.read(cx).output().to_string()),
            _ => None,
        })
    }

    /// A note (from the diff, a hook's output, `atl send`) typed into the agent's pane and sent, as
    /// you would type it: the name of the agent's tab, or `None` with no agent in the space.
    fn send_to_agent(&mut self, note: &str, cx: &mut Context<Self>) -> Option<SharedString> {
        let pane = self.agent_pane(cx)?;
        let terminal = self.panes.get(&pane)?;
        terminal.update(cx, |terminal, _| terminal.send_message(note));
        Some(self.face(pane, cx).map_or_else(|| format!("pane {}", pane.0).into(), |face| face.label))
    }

    /// A message for the space's agent, from `atl send`: who got it, or why nobody did.
    pub fn send_for(&mut self, text: &str, cx: &mut Context<Self>) -> Response {
        match self.send_to_agent(text, cx) {
            Some(agent) => Ok(Reply::Said { text: format!("sent to {agent}") }),
            None => {
                let task = self.task.as_ref().map_or_else(String::new, |task| format!(" of `{task}`"));
                Err(Refusal::failed(format!("no agent in the space{task}: start one in a pane, then again")))
            }
        }
    }

    /// A pane's terminal, for tests.
    #[cfg(test)]
    pub fn terminal(&self, pane: PaneId) -> Option<&Entity<TerminalView>> {
        self.panes.get(&pane)
    }

    /// The diff pane's view, for tests.
    #[cfg(test)]
    pub fn diff_view(&self) -> Option<&Entity<DiffPane>> {
        self.files.values().find_map(|file| match file {
            FilePane::Diff(view) => Some(view),
            _ => None,
        })
    }

    /// The markdown panes showing their preview: the task file's, any file's.
    fn previewing(&self, cx: &App) -> BTreeSet<PaneId> {
        let task_file =
            self.file_pane(false).filter(|_| self.task_file().is_some_and(|view| view.read(cx).previewing()));
        let readers = self.readers().filter(|(_, reader)| reader.read(cx).previewing()).map(|(pane, _)| pane);
        task_file.into_iter().chain(readers).collect()
    }

    /// Closes the task file's pane, or opens it beside the focused pane (the title bar's toggle).
    pub fn toggle_task_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.file_pane(false) {
            self.close(pane, window, cx);
            return;
        }
        if self.model.is_none() {
            return;
        }
        let pane = self.layout.split(Axis::Row);
        self.open_task_file(pane, window, cx);
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Opens the task's markdown in a pane of the tree.
    fn open_task_file(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(model), Some(task)) = (self.model.clone(), self.task.clone()) else { return };
        let view = cx.new(|cx| TaskFileView::new(model, task, window, cx));
        // The status bar reads its trouble; the space draws again when it changes. Its preview
        // shown or not is saved with the space.
        let subscriptions = vec![
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe(&view, |space, _, _: &Previewed, cx| space.note_changes(cx)),
            // A link ⌘-clicked in it: beside it, as a terminal's.
            cx.subscribe_in(&view, window, move |space, _, open: &OpenFile, window, cx| {
                space.open_file(pane, open.path.clone(), open.line, open.column, window, cx)
            }),
            cx.subscribe(&view, |_, _, open: &OpenTask, cx| cx.emit(OpenTask(open.0.clone()))),
        ];
        self._subscriptions.insert(pane, subscriptions);
        self.files.insert(pane, FilePane::Task(view));
    }

    /// The first file open, for tests.
    #[cfg(test)]
    pub fn reader(&self) -> Option<&Entity<ReaderView>> {
        self.readers().next().map(|(_, view)| view)
    }

    /// The files open, by tab.
    fn readers(&self) -> impl Iterator<Item = (PaneId, &Entity<ReaderView>)> {
        self.files.iter().filter_map(|(tab, file)| match file {
            FilePane::Reader(view) => Some((*tab, view)),
            FilePane::Task(_) | FilePane::Diff(_) | FilePane::Check(_) => None,
        })
    }

    /// Opens a file in the reader beside pane `from` (a ⌘-click there), at `line:column`; the
    /// reader shows it instead if it is open.
    pub fn open_file(
        &mut self,
        from: PaneId,
        path: PathBuf,
        line: Option<u32>,
        column: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Named from the folder of the pane it was opened from.
        let folder = self.panes.get(&from).and_then(|terminal| terminal.read(cx).folder());
        let title = crate::reader::title(&path, folder.as_deref(), std::env::home_dir().as_deref());
        if let Some((tab, reader)) = self.open_already(&path, cx) {
            reader.update(cx, |reader, cx| reader.show(path, title, line, column, window, cx));
            self.layout.focus(tab);
        } else {
            let tab = match self.layout.beside(from) {
                Some(beside) => {
                    self.layout.focus(beside);
                    self.layout.new_tab()
                }
                None => {
                    self.layout.focus(from);
                    self.layout.split(Axis::Row)
                }
            };
            self.open_reader(tab, path, Some(title), line, column, window, cx);
        }
        // The file takes the keyboard: ⌘W closes it.
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Opens `path` beside pane `caller` (`atl open`, MCP `open_file`), at `line` if given; the
    /// keyboard stays where it was, as for every agent's request. A file not there is refused.
    pub fn open_for(
        &mut self,
        caller: Option<PaneId>,
        path: PathBuf,
        line: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Response {
        // One stat, as a ⌘-click's: a file not there opens nothing.
        if !path.is_file() {
            return Err(Refusal::failed(format!("no file at {}", path.display())));
        }
        let was = self.layout.focused();
        let from = caller.filter(|caller| self.panes.contains_key(caller)).unwrap_or(was);
        let said = format!("opened {} beside pane {}", path.display(), from.0);
        self.open_file(from, path, line, None, window, cx);
        self.layout.focus(was);
        self.focus_pane(window, cx);
        Ok(Reply::Said { text: said })
    }

    /// The tab a file is open in, if it is.
    fn open_already(&self, path: &Path, cx: &App) -> Option<(PaneId, Entity<ReaderView>)> {
        self.readers().find(|(_, reader)| reader.read(cx).path() == path).map(|(tab, reader)| (tab, reader.clone()))
    }

    /// Opens a file in a tab at the end of the focused pane's strip (⌘O), or goes to it if it is
    /// open.
    /// Whether `path` is open in one of its tabs.
    #[cfg(test)]
    pub fn has_file_open(&self, path: &Path, cx: &App) -> bool {
        self.open_already(path, cx).is_some()
    }

    pub fn open_file_tab(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match self.open_already(&path, cx) {
            Some((tab, _)) => {
                self.layout.focus(tab);
            }
            None => {
                let tab = self.layout.new_tab();
                self.open_reader(tab, path, None, None, None, window, cx);
            }
        }
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Starts the file reader in a pane of the tree.
    #[allow(clippy::too_many_arguments)]
    fn open_reader(
        &mut self,
        pane: PaneId,
        path: PathBuf,
        title: Option<String>,
        line: Option<u32>,
        column: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = title.unwrap_or_else(|| atelier_core::paths::tilde(&path, std::env::home_dir().as_deref()));
        let tasks = self.task_scope();
        let view = cx.new(|cx| {
            let mut reader = ReaderView::new(path, title, line, column, window, cx);
            if let Some(tasks) = tasks {
                reader.set_tasks(tasks);
            }
            reader
        });
        let previewed = cx.subscribe(&view, |space, _, _: &Previewed, cx| space.note_changes(cx));
        // A link ⌘-clicked in it: beside it, as a terminal's; a task's, its space.
        let linked = cx.subscribe_in(&view, window, move |space, _, open: &OpenFile, window, cx| {
            space.open_file(pane, open.path.clone(), open.line, open.column, window, cx)
        });
        let tasked = cx.subscribe(&view, |_, _, open: &OpenTask, cx| cx.emit(OpenTask(open.0.clone())));
        self._subscriptions.insert(pane, vec![cx.observe(&view, |_, _, cx| cx.notify()), previewed, linked, tasked]);
        self.files.insert(pane, FilePane::Reader(view));
    }

    /// Where a task named in its panes is found: its vault, a bare id read from its task's board.
    fn task_scope(&self) -> Option<crate::file_links::TaskScope> {
        let model = self.model.clone()?;
        Some(crate::file_links::TaskScope { model, task: self.task.clone() })
    }

    /// Its task's board is `board` now, not `from` (the board renamed, or the task moved to
    /// another): what new panes are told of where the task is, its file and its folder
    /// (`task_folder::env`'s names). Programs running keep what they were told.
    pub fn set_board(&mut self, root: &Path, work: &Path, from: &str, board: &str) {
        let Some(task) = self.task.clone() else { return };
        let file = root.join(atelier_core::vault::task_path(board, &task));
        self.env.insert("TASK_FILE".into(), file.to_string_lossy().into_owned());
        let dir = atelier_core::task_folder::dir(work, board, &task);
        self.env.insert("TASK_DIR".into(), dir.to_string_lossy().into_owned());
        self.env.insert("BOARD".into(), board.to_string());
        // As Atelier was given it, and as the system says it (`/private/var`).
        let real = work.canonicalize().ok().filter(|real| real != work);
        for work in std::iter::once(work).chain(real.as_deref()) {
            let dir = |board: &str| atelier_core::task_folder::dir(work, board, &task);
            self.folder_moves.push((dir(from), dir(board)));
        }
    }

    /// The task's environment, given to every program in the space.
    #[cfg(test)]
    pub fn env(&self) -> &HashMap<String, String> {
        &self.env
    }

    /// The folder the first terminal pane opened in.
    #[cfg(test)]
    pub fn first_folder(&self) -> Option<PathBuf> {
        self.layout.tabs().iter().find_map(|pane| self.opened_in.get(pane).cloned())
    }

    /// What has the keyboard in the focused pane: its terminal, or the task file's editor.
    pub fn focused_handle(&self, cx: &App) -> Option<FocusHandle> {
        let focused = self.layout.focused();
        match self.files.get(&focused) {
            Some(file) => Some(file.focus_handle(cx)),
            None => self.panes.get(&focused).map(|terminal| terminal.focus_handle(cx)),
        }
    }

    /// What went wrong saving or restoring the space, or its task file, for the status bar.
    pub fn trouble(&self, cx: &App) -> Option<SharedString> {
        self.trouble.clone().or_else(|| self.task_file().and_then(|view| view.read(cx).trouble()))
    }

    /// A fresh space of one pane, not saved: for tests.
    #[cfg(test)]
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
            restoring: HashMap::new(),
            agents: BTreeMap::new(),
            saving: None,
            trouble: None,
            env: HashMap::new(),
            folder_moves: Vec::new(),
            model: None,
            task: None,
            files: BTreeMap::new(),
            _subscriptions: HashMap::new(),
            _on_quit: None,
            _agents: None,
            runs: HashMap::new(),
            waiters: Vec::new(),
            next_waiter: 0,
            reported: HashMap::new(),
            closed: Vec::new(),
            hovered_tab: None,
            tab_menu: None,
            dragging_tab: None,
            shown: true,
            drop: None,
            diff_source: None,
        }
    }

    /// Notes a layout that differs from the one last saved, and arms one timer to save it once it
    /// holds still for `SAVE_SETTLE`.
    fn note_changes(&mut self, cx: &mut Context<Self>) {
        let previewing = self.previewing(cx);
        let Some(saving) = &mut self.saving else { return };
        if saving.written == self.layout && saving.written_agents == self.agents && saving.written_preview == previewing
        {
            return;
        }
        saving.written = self.layout.clone();
        saving.written_agents = self.agents.clone();
        saving.written_preview = previewing;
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
        // A hook's output is never saved: it goes with the move it stopped.
        let mut layout = self.layout.clone();
        for tab in self.files.iter().filter(|(_, file)| matches!(file, FilePane::Check(_))).map(|(tab, _)| *tab) {
            layout.close_tab(tab);
        }
        let panes: Vec<(PaneId, Option<u32>, Option<PathBuf>)> = layout
            .tabs()
            .into_iter()
            .map(|pane| {
                let pid = self.panes.get(&pane).and_then(|terminal| terminal.read(cx).pid());
                (pane, pid, self.opened_in.get(&pane).cloned())
            })
            .collect();
        let agents = self.agents.clone();
        let task_file = self.file_pane(false);
        let previewing = self.previewing(cx);
        let diff = self.diff_pane();
        let read: HashMap<PaneId, PathBuf> =
            self.readers().map(|(tab, reader)| (tab, reader.read(cx).path().to_path_buf())).collect();
        let folder_moves = self.folder_moves.clone();
        Some(move || {
            let mut written = last_write.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if *written > number {
                return Ok(());
            }
            let panes = panes
                .into_iter()
                .map(|(pane, pid, opened_in)| {
                    let cwd = pid.and_then(working_directory).or(opened_in);
                    (
                        pane,
                        SavedPane {
                            cwd,
                            agent: agents.get(&pane).cloned(),
                            task_file: task_file == Some(pane),
                            file: read.get(&pane).cloned(),
                            diff: diff == Some(pane),
                            preview: previewing.contains(&pane),
                        },
                    )
                })
                .collect();
            let mut saved = SavedSpace { layout, panes, arrange: None };
            for (from, to) in &folder_moves {
                saved.folder_moved(from, to);
            }
            space_file::save(&store.vault, &store.task, &saved).map_err(|e| e.to_string())?;
            *written = number;
            Ok(())
        })
    }

    /// Its terminal panes' histories, read now, and the write that keeps them as the task's: none
    /// for a space with no task, or where nothing sets where they are kept. An agent's pane keeps
    /// its too, for search: it reopens by its agent's resume, never with it.
    fn histories_job(&self, cx: &App) -> Option<impl FnOnce() -> std::io::Result<()> + Send + 'static> {
        let root = cx.try_global::<Histories>()?.0.clone();
        let store = &self.saving.as_ref()?.store;
        let dir = atelier_core::histories::dir(&root, &store.vault, &store.task);
        let panes: Vec<(u64, Vec<u8>)> = self
            .layout
            .tabs()
            .into_iter()
            .filter_map(|pane| Some((pane.0, self.panes.get(&pane)?.read(cx).history())))
            .collect();
        Some(move || atelier_core::histories::keep(&dir, &panes))
    }

    /// Keeps its shell panes' histories now, on this thread: what quitting does, in tests.
    #[cfg(test)]
    fn keep_histories_now(&mut self, cx: &App) {
        if let Some(job) = self.histories_job(cx) {
            job().unwrap();
        }
    }

    /// Saves the space now, on this thread: what quitting does, in tests.
    #[cfg(test)]
    fn save_now(&mut self, cx: &App) {
        if let Some(job) = self.save_job(cx) {
            let result = job();
            self.saved(result);
        }
    }

    fn saved(&mut self, result: Result<(), String>) {
        self.trouble = result.err().map(|e| format!("layout not saved: {e}").into());
    }

    /// Runs `command` for an agent (MCP `run`): in `pane` if given, else in a new pane beside its
    /// own (`caller`), out of view for its first 10 seconds.
    pub fn run(
        &mut self,
        caller: Option<PaneId>,
        pane: Option<PaneId>,
        to_run: ToRun,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Response {
        let ToRun { command, name, show_now } = to_run;
        runs::check_command(&command).map_err(Refusal::failed)?;
        let caller = caller.filter(|caller| self.panes.contains_key(caller));
        let now = Instant::now();
        if let Some(pane) = pane {
            // Typed into a pane of the space: one with nothing running.
            let terminal = self.panes.get(&pane).cloned().ok_or_else(|| no_pane(pane))?;
            let busy =
                terminal.read(cx).is_running() || self.runs.get(&pane).is_some_and(|entry| entry.run.ended.is_none());
            if busy {
                return Err(Refusal::failed(format!(
                    "pane {} is running something: wait for it, or run in a new pane",
                    pane.0
                )));
            }
            let mut run = Run::new(command.clone(), caller, now);
            run.shown = self.layout.tabs().contains(&pane);
            terminal.update(cx, |terminal, cx| {
                // What you had half typed at its prompt goes first (Ctrl-U, the shell's own kill-line),
                // never joined to the command.
                terminal.type_into(&format!("\u{15}{command}\r"));
                terminal.set_run(Some(run.clone()), cx);
            });
            self.runs.insert(pane, AgentRun { run, made: false });
            self.name_pane(pane, name, cx);
            return Ok(Reply::Pane { pane });
        }
        self.make_room_for_a_run(window, cx)?;
        // A pane of its own, out of view for now, in the folder its agent works in.
        let pane = self.layout.reserve();
        let cwd = caller.and_then(|caller| self.folder_of(caller, cx));
        self.open(pane, cwd, window, cx);
        let run = Run::new(command.clone(), caller, now);
        if let Some(terminal) = self.panes.get(&pane) {
            terminal.update(cx, |terminal, cx| {
                terminal.type_into(&format!("{command}\r"));
                terminal.set_run(Some(run.clone()), cx);
            });
        }
        self.runs.insert(pane, AgentRun { run, made: true });
        self.name_pane(pane, name, cx);
        // Asked for now (a token to paste): in view at once; else once it has run ten seconds.
        if show_now {
            self.place_run(pane, cx);
        } else {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(runs::SHOW_AFTER).await;
                let _ = this.update(cx, |space, cx| space.show_run(pane, cx));
            })
            .detach();
        }
        Ok(Reply::Pane { pane })
    }

    /// Lets go of the oldest ended runs out of view while the space holds `MAX_RUNS` (each is a
    /// shell); refused if all of them are still going.
    fn make_room_for_a_run(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), Refusal> {
        while self.runs.len() >= runs::MAX_RUNS {
            let ended_out_of_view =
                self.runs.iter().filter(|(_, entry)| entry.made && !entry.run.shown && entry.run.ended.is_some());
            let Some(oldest) = ended_out_of_view.min_by_key(|(_, entry)| entry.run.started).map(|(pane, _)| *pane)
            else {
                return Err(Refusal::failed(format!(
                    "{} runs are going in this space: wait for one to end, or close one",
                    runs::MAX_RUNS
                )));
            };
            self.close(oldest, window, cx);
        }
        Ok(())
    }

    /// Whether a pane has room for another beside it along `axis` (as last drawn; yes before it is).
    fn fits_beside(&self, pane: PaneId, axis: Axis) -> bool {
        self.measured.borrow().panes.get(&pane).is_none_or(|bounds| match axis {
            Axis::Row => can_split(f32::from(bounds.size.width), layout::HAIRLINE, layout::PANE_MIN.0),
            Axis::Column => can_split(f32::from(bounds.size.height), layout::HAIRLINE, layout::PANE_MIN.1),
        })
    }

    /// Ten seconds on and still running: the run's pane is shown where an agent's panes go
    /// (`place_for_agent`), never left out of view while it goes; focus left where it is.
    fn show_run(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        let Some(entry) = self.runs.get(&pane) else { return };
        // Its timer is the clock: ten seconds have gone by.
        if entry.run.due(Instant::now().max(entry.run.started + runs::SHOW_AFTER)) {
            self.place_run(pane, cx);
        }
    }

    /// A run's pane put in view where an agent's panes go, focus left where it is.
    fn place_run(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        let Some(entry) = self.runs.get(&pane) else { return };
        let beside = entry.run.caller.filter(|caller| self.layout.tabs().contains(caller));
        let beside = beside.unwrap_or_else(|| self.layout.focused());
        // Alone, beside its agent's pane (a tab of it with no room); else in the pane next to it:
        // what still runs is always where you can see it (David, 9 December 2026).
        let room = self.fits_beside(beside, Axis::Row);
        if !self.layout.place_for_agent(beside, pane, room) {
            return;
        }
        let Some(entry) = self.runs.get_mut(&pane) else { return };
        entry.run.shown = true;
        let run = entry.run.clone();
        if let Some(terminal) = self.panes.get(&pane) {
            terminal.update(cx, |terminal, cx| terminal.set_run(Some(run), cx));
        }
        self.note_changes(cx);
        cx.notify();
    }

    /// Where a new pane opens (⌘D, ⌘T, an arrangement's shell): the focused terminal's folder; the
    /// focused pane showing a file, the folder of the space's first terminal that has one; with
    /// none, the task's folder (`TASK_DIR`), never the app's own (`/`).
    fn folder_for_new(&self, cx: &App) -> Option<PathBuf> {
        let focused = self.layout.focused();
        let terminals = self.layout.tabs().into_iter().filter(|pane| self.panes.contains_key(pane));
        // Only a folder still there: a shell can be in one deleted under it, a new one cannot start
        // there (a few stats, one per pane at most).
        let followed = std::iter::once(focused)
            .chain(terminals)
            .find_map(|pane| self.folder_of(pane, cx).filter(|folder| folder.is_dir()));
        followed.or_else(|| self.env.get("TASK_DIR").map(PathBuf::from))
    }

    /// The folder a pane works in now, else the one it opened in.
    fn folder_of(&self, pane: PaneId, cx: &App) -> Option<PathBuf> {
        let now = self.panes.get(&pane).and_then(|terminal| terminal.read(cx).folder());
        now.or_else(|| self.opened_in.get(&pane).cloned())
    }

    /// Answers when what runs in `pane` ends, or after `seconds` (at most a minute) that it goes on.
    pub fn wait_for_exit(&mut self, pane: PaneId, seconds: u64, answer: Answer, cx: &mut Context<Self>) {
        let Some(entry) = self.runs.get(&pane) else {
            let why = match self.panes.contains_key(&pane) {
                true => Refusal::failed(format!("nothing was run in pane {} with run", pane.0)),
                false => no_pane(pane),
            };
            return answer(Err(why));
        };
        if entry.run.ended.is_some() {
            return answer(Ok(Reply::Said { text: entry.run.answer(Instant::now(), None) }));
        }
        let id = self.next_waiter;
        self.next_waiter += 1;
        self.waiters.push(Waiter { id, pane, answer });
        let wait = std::time::Duration::from_secs(seconds).min(runs::MAX_WAIT);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |space, cx| space.still_running(id, cx));
        })
        .detach();
    }

    /// A pane's last `lines` lines, as text (MCP `read_pane`). No `pane`: the terminal of this
    /// space that is not the `caller`'s, said first; with several, which they are.
    pub fn read_pane(&self, caller: Option<PaneId>, pane: Option<PaneId>, lines: u64, cx: &App) -> Response {
        let Some(pane) = pane else {
            let mut others: Vec<PaneId> = self.panes.keys().copied().filter(|pane| Some(*pane) != caller).collect();
            others.sort();
            return match others[..] {
                [] => Err(Refusal::failed(
                    "there is no other terminal in this space: open_pane opens one, run runs a command in it",
                )),
                [other] => {
                    let read = self.read_pane(caller, Some(other), lines, cx)?;
                    let Reply::Said { text } = read else { return Ok(read) };
                    Ok(Reply::Said { text: format!("{}\n{text}", self.pane_line(other, cx)) })
                }
                _ => {
                    let listed: Vec<String> = others.iter().map(|other| self.pane_line(*other, cx)).collect();
                    Ok(Reply::Said { text: format!("{}\nname one with `pane`", listed.join("\n")) })
                }
            };
        };
        let lines = lines.min(runs::MAX_READ_LINES);
        // A hook's output: its last lines, as its tab shows them (kept in memory only, never stored).
        if let Some(FilePane::Check(view)) = self.files.get(&pane) {
            let output = view.read(cx).output();
            let all: Vec<&str> = output.lines().collect();
            let from = all.len().saturating_sub(usize::try_from(lines).unwrap_or(usize::MAX));
            return Ok(Reply::Said { text: all[from..].join("\n") });
        }
        let terminal = self.panes.get(&pane).ok_or_else(|| no_pane(pane))?;
        let text = terminal.read(cx).tail_text(usize::try_from(lines).unwrap_or(usize::MAX));
        Ok(Reply::Said {
            text: if text.is_empty() { format!("pane {} has printed nothing yet", pane.0) } else { text },
        })
    }

    /// A shell pane beside the agent's (MCP `open_pane`), right or down, focus left where it is.
    pub fn open_pane_beside(
        &mut self,
        caller: Option<PaneId>,
        down: bool,
        cwd: Option<PathBuf>,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Response {
        let caller = caller.filter(|caller| self.layout.tabs().contains(caller));
        let beside = caller.unwrap_or_else(|| self.layout.focused());
        let axis = if down { Axis::Column } else { Axis::Row };
        let pane = self.layout.reserve();
        // Alone, beside its agent's pane, `down` or right (a tab of it with no room); else a tab of
        // the pane next to it (David, 9 December 2026: not a new pane each time).
        let alone = self.layout.shown().len() == 1;
        let placed = match (alone, self.fits_beside(beside, axis)) {
            (true, true) => self.layout.place_beside(beside, pane, axis),
            (true, false) => self.layout.place_as_tab(beside, pane),
            (false, _) => self.layout.place_for_agent(beside, pane, false),
        };
        if !placed {
            return Err(Refusal::failed(format!("no place for a pane beside pane {}", beside.0)));
        }
        let cwd = cwd.or_else(|| caller.and_then(|caller| self.folder_of(caller, cx)));
        self.open(pane, cwd, window, cx);
        self.name_pane(pane, name, cx);
        self.note_changes(cx);
        cx.notify();
        Ok(Reply::Pane { pane })
    }

    /// An agent's name for a pane it opened (`open_pane`, `run`), as ⌘R names it: in its tab and
    /// header, and in what agents read of it. None given: as it was.
    fn name_pane(&mut self, pane: PaneId, name: Option<String>, cx: &mut Context<Self>) {
        let Some(name) = name.map(|name| name.trim().to_string()).filter(|name| !name.is_empty()) else { return };
        self.layout.rename(pane, &name);
        if let Some(terminal) = self.panes.get(&pane) {
            terminal.update(cx, |terminal, cx| terminal.set_name(Some(name), cx));
        }
    }

    /// Closes a pane for an agent (MCP `close_pane`): never its own.
    pub fn close_pane_for(
        &mut self,
        caller: Option<PaneId>,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Response {
        if caller == Some(pane) {
            return Err(Refusal::failed(format!("pane {} is your own: an agent never closes its own pane", pane.0)));
        }
        if !self.panes.contains_key(&pane) && !self.files.contains_key(&pane) {
            return Err(no_pane(pane));
        }
        if self.layout.tabs() == [pane] {
            return Err(Refusal::failed(format!("pane {} is the last in its space: it stays", pane.0)));
        }
        if let Some(FilePane::Reader(view)) = self.files.get(&pane)
            && view.read(cx).unsaved()
        {
            return Err(Refusal::failed(format!("pane {} has changes you have not saved: it stays", pane.0)));
        }
        self.close(pane, window, cx);
        Ok(Reply::Said { text: format!("closed pane {}", pane.0) })
    }

    /// The space's panes, a line each, as an agent reads them (MCP `open_space`).
    pub fn describe(&self, cx: &App) -> String {
        let out_of_view = self.runs.keys().filter(|pane| !self.layout.tabs().contains(pane)).copied();
        let mut panes: Vec<PaneId> = self.layout.tabs();
        panes.extend(out_of_view);
        let lines: Vec<String> = panes.into_iter().map(|pane| self.pane_line(pane, cx)).collect();
        lines.join("\n")
    }

    /// How a pane is said to an agent: `pane 2 · bash start.sh`, `pane 3 · the task's diff`.
    fn pane_line(&self, pane: PaneId, cx: &App) -> String {
        let said = match (self.panes.get(&pane), self.files.get(&pane)) {
            (Some(terminal), _) => {
                let (name, right) = terminal.read(cx).header_words();
                right.map_or(name.clone(), |right| format!("{name} \u{b7} {right}"))
            }
            (None, Some(FilePane::Task(_))) => "the task's file".to_string(),
            (None, Some(FilePane::Reader(_))) => "a file, read only".to_string(),
            (None, Some(FilePane::Diff(_))) => "the task's diff".to_string(),
            (None, Some(FilePane::Check(_))) => "a hook's output".to_string(),
            (None, None) => "empty".to_string(),
        };
        let seen = if self.layout.tabs().contains(&pane) { "" } else { " \u{b7} out of view" };
        format!("pane {} \u{b7} {said}{seen}", pane.0)
    }

    /// A wait's time is up, its run still going: the agent hears so, with its last line.
    fn still_running(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(at) = self.waiters.iter().position(|waiter| waiter.id == id) else { return };
        let waiter = self.waiters.remove(at);
        let last = self.panes.get(&waiter.pane).map(|terminal| terminal.read(cx).tail_text(1));
        let said = self.runs.get(&waiter.pane).map(|entry| entry.run.answer(Instant::now(), last.as_deref()));
        (waiter.answer)(said.map(|text| Reply::Said { text }).ok_or_else(|| no_pane(waiter.pane)));
    }

    /// A command ended in `pane` (the shell said): its run, if one goes on there, ends with it.
    fn command_ended(&mut self, pane: PaneId, exit: Option<i32>, cx: &mut Context<Self>) {
        let Some(entry) = self.runs.get_mut(&pane).filter(|entry| entry.run.ended.is_none()) else { return };
        entry.run.end(exit, Instant::now());
        self.run_ended(pane, cx);
    }

    /// Tells the run's pane, and everyone waiting for it, how it ended.
    fn run_ended(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        let Some(run) = self.runs.get(&pane).map(|entry| entry.run.clone()) else { return };
        if let Some(terminal) = self.panes.get(&pane) {
            terminal.update(cx, |terminal, cx| terminal.set_run(Some(run.clone()), cx));
        }
        let (ended, waiting): (Vec<Waiter>, Vec<Waiter>) =
            std::mem::take(&mut self.waiters).into_iter().partition(|waiter| waiter.pane == pane);
        self.waiters = waiting;
        for waiter in ended {
            (waiter.answer)(Ok(Reply::Said { text: run.answer(Instant::now(), None) }));
        }
    }

    /// You pressed Ctrl-C in `pane`: a run there is stopped by you; pressed again, it insists.
    fn interrupted(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        let Some(entry) = self.runs.get_mut(&pane).filter(|entry| entry.run.ended.is_none()) else { return };
        if !entry.run.interrupted {
            entry.run.interrupted = true;
        } else if let Some(terminal) = self.panes.get(&pane) {
            terminal.read(cx).stop_foreground();
        }
    }

    /// What `tab` shows of itself in its pane's strip.
    pub fn face(&self, tab: PaneId, cx: &App) -> Option<Face> {
        if let Some(terminal) = self.panes.get(&tab) {
            return Some(terminal.read(cx).face());
        }
        Some(match self.files.get(&tab)? {
            FilePane::Task(view) => view.read(cx).face(),
            FilePane::Reader(view) => view.read(cx).face(),
            FilePane::Diff(view) => view.read(cx).face(),
            FilePane::Check(view) => view.read(cx).face(),
        })
    }

    /// What `tab` comes back as if it closes now; a hook's output, nothing.
    fn reopens(&self, tab: PaneId, cx: &App) -> Option<Reopens> {
        Some(match self.files.get(&tab) {
            Some(FilePane::Task(_)) => Reopens::TaskFile,
            Some(FilePane::Reader(view)) => Reopens::File(view.read(cx).path().to_path_buf()),
            Some(FilePane::Diff(_)) => Reopens::Diff,
            Some(FilePane::Check(_)) => return None,
            None => {
                let folder = self.folder_of(tab, cx);
                match self.agents.get(&tab) {
                    Some(agent) => Reopens::Agent(agent.clone(), folder),
                    None => Reopens::Shell(folder),
                }
            }
        })
    }

    /// The terminals in view: each pane's shown tab, when it is one.
    pub fn shown_panes(&self) -> Vec<PaneId> {
        self.layout.shown().into_iter().filter(|pane| self.panes.contains_key(pane)).collect()
    }

    /// The agents of this space's vault (a space with no task has no vault).
    fn agents_model(&self, cx: &App) -> Option<Entity<AgentsModel>> {
        self.model.as_ref().map(|model| model.read(cx).agents().clone())
    }

    /// The focused pane's terminal, which takes the keyboard.
    pub fn focused_terminal(&self) -> Option<&Entity<TerminalView>> {
        self.panes.get(&self.layout.focused())
    }

    /// Starts a terminal in a pane of the tree, in `cwd` or where the app runs, and follows its
    /// focus and its exit.
    fn open(&mut self, pane: PaneId, cwd: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_first(pane, cwd, None, window, cx);
    }

    /// As `open`, `first` run in the pane before its shell (`TerminalView::restored`).
    fn open_first(
        &mut self,
        pane: PaneId,
        cwd: Option<PathBuf>,
        first: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let program = self.program.clone();
        let mut env = self.env.clone();
        // Which pane it is: `atl status` from its agent's hooks names it.
        env.insert(PANE_ENV.to_string(), pane.0.to_string());
        if let (Some(task), Some(agents)) = (&self.task, self.agents_model(cx)) {
            agents.update(cx, |agents, _| agents.opened(task, pane));
        }
        let text_size = self.text_size;
        let name = self.layout.name(pane).map(String::from);
        if let Some(cwd) = &cwd {
            self.opened_in.insert(pane, cwd.clone());
        }
        let restore = self.restoring.remove(&pane).unwrap_or_default();
        let tasks = self.task_scope();
        let terminal = cx.new(|cx| {
            let mut terminal = TerminalView::restored(program, cwd, env, restore, first, window, cx);
            terminal.set_text_size(text_size, cx);
            terminal.set_name(name, cx);
            if let Some(tasks) = tasks {
                terminal.set_tasks(tasks);
            }
            terminal
        });
        let subscriptions = vec![
            cx.subscribe_in(&terminal, window, move |space, _, _: &Exited, window, cx| {
                // Its agent ended with its program, even in the last pane, which stays to show how.
                space.agent_gone(pane, cx);
                space.close(pane, window, cx);
            }),
            cx.subscribe(&terminal, |_, _, _: &Bell, cx| cx.emit(Rang)),
            cx.subscribe(&terminal, |_, _, failed: &NotPasted, cx| cx.emit(NotPasted(failed.0.clone()))),
            cx.subscribe(&terminal, move |space, _, ended: &CommandEnded, cx| {
                space.command_ended(pane, ended.0.exit, cx);
                // Its shell is back at its prompt: the agent it ran (`claude`, `pi`) has quit, and
                // is not brought back. What an agent runs itself never reaches this shell.
                space.agents.remove(&pane);
                if let (Some(task), Some(agents)) = (space.task.clone(), space.agents_model(cx)) {
                    agents.update(cx, |agents, cx| agents.quit(&task, pane, cx));
                }
            }),
            cx.subscribe(&terminal, move |space, _, _: &Interrupted, cx| space.interrupted(pane, cx)),
            cx.subscribe(&terminal, move |space, _, changed: &RunningChanged, cx| {
                if let (Some(task), Some(agents)) = (space.task.clone(), space.agents_model(cx)) {
                    agents.update(cx, |agents, cx| agents.set_running(&task, pane, changed.0.clone(), cx));
                }
            }),
            cx.subscribe(&terminal, move |space, _, _: &Answered, cx| {
                if let (Some(task), Some(agents)) = (space.task.clone(), space.agents_model(cx)) {
                    agents.update(cx, |agents, cx| agents.answered(&task, pane, std::time::SystemTime::now(), cx));
                }
            }),
            cx.subscribe_in(&terminal, window, move |space, _, open: &OpenFile, window, cx| {
                space.open_file(pane, open.path.clone(), open.line, open.column, window, cx);
            }),
            cx.subscribe(&terminal, |_, _, open: &OpenTask, cx| cx.emit(OpenTask(open.0.clone()))),
            cx.subscribe_in(&terminal, window, move |space, terminal, renamed: &Renamed, _, cx| {
                space.layout.rename(pane, &renamed.0);
                let name = space.layout.name(pane).map(String::from);
                terminal.update(cx, |terminal, cx| terminal.set_name(name, cx));
            }),
        ];
        self.panes.insert(pane, terminal);
        self._subscriptions.insert(pane, subscriptions);
    }

    /// A pane's program is gone (it ended, or its pane closed): so is its agent.
    fn agent_gone(&self, pane: PaneId, cx: &mut Context<Self>) {
        if let (Some(task), Some(agents)) = (&self.task, self.agents_model(cx)) {
            agents.update(cx, |agents, cx| agents.closed(task, pane, cx));
        }
    }

    /// Tells each terminal what its pane's agent last said, for its header.
    fn show_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(task), Some(agents)) = (&self.task, self.agents_model(cx)) else { return };
        let agents = agents.read(cx).agents();
        let shown: Vec<_> = self
            .panes
            .iter()
            .map(|(pane, terminal)| (*pane, terminal.clone(), agents.of_pane(task, *pane).cloned()))
            .collect();
        for (pane, terminal, agent) in shown {
            // A session to resume after a relaunch, as its hook said, saved with the space.
            if let Some(agent) = &agent
                && let Some(resume) = agent.resume_command()
            {
                let session = AgentSession {
                    harness: agent.harness.clone(),
                    resume,
                    // Its turn over and seen: it comes back quiet.
                    seen: agent.seen,
                };
                self.agents.insert(pane, session);
            }
            // Its turn is over: what it ran folds away.
            let report = agent.as_ref().map(|agent| agent.report);
            let before = match report {
                Some(report) => self.reported.insert(pane, report),
                None => self.reported.remove(&pane),
            };
            if report == Some(Report::Done) && before != Some(Report::Done) {
                self.fold_runs(pane, window, cx);
            }
            terminal.update(cx, |terminal, cx| terminal.set_agent(agent, cx));
        }
        self.tell_diff_its_agent(cx);
        self.note_changes(cx);
    }

    /// The end of `caller`'s turn: its ok runs close, a quick one never shown is let go, and a
    /// pane it typed into keeps its shell; a failed or stopped run stays until you close it.
    fn fold_runs(&mut self, caller: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let ended: Vec<(PaneId, bool, bool)> = self
            .runs
            .iter()
            .filter(|(_, entry)| entry.run.caller == Some(caller) && entry.run.ended.is_some())
            .map(|(pane, entry)| (*pane, entry.made, entry.run.folds() || !entry.run.shown))
            .collect();
        for (pane, made, folds) in ended {
            match (made, folds) {
                (true, true) => self.close(pane, window, cx),
                (false, _) => {
                    self.runs.remove(&pane);
                    if let Some(terminal) = self.panes.get(&pane) {
                        terminal.update(cx, |terminal, cx| terminal.set_run(None, cx));
                    }
                }
                (true, false) => {}
            }
        }
    }

    /// Brings an agent's session back in its pane: its resume command typed into the pane's shell
    /// (so the shell's own setup applies, and it stays a shell when the agent exits), and the agent
    /// waiting on you, blue: its interrupted turn does not continue (decisions.md §6 Space).
    fn resume(&mut self, pane: PaneId, agent: &AgentSession, cx: &mut Context<Self>) {
        let command = &agent.resume;
        if let Some(terminal) = self.panes.get(&pane) {
            terminal.update(cx, |terminal, _| terminal.type_into(&format!("{command}\r")));
        }
        if let (Some(task), Some(agents)) = (self.task.clone(), self.agents_model(cx)) {
            // Kept as it was typed, for the next relaunch, until its hook says again.
            let detail = Detail { harness: agent.harness.clone(), resume: Some(command.clone()), ..Detail::default() };
            agents.update(cx, |agents, cx| {
                // The pane is open: noted.
                let _ = agents.report_with(&task, pane, Report::Done, detail, std::time::SystemTime::now(), cx);
                // Nothing new since you saw its turn: it comes back quiet.
                if agent.seen {
                    agents.saw(&task, pane, cx);
                }
            });
        }
    }

    /// Focuses a pane, if it is still there (⇧⌘U to the pane that waits).
    pub fn focus_pane_at(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.tabs().contains(&pane) {
            self.layout.focus(pane);
            self.focus_pane(window, cx);
            cx.notify();
        }
    }

    /// Its terminal panes as search reads them: each pane's number, its name (a renamed tab's,
    /// else its agent's, else `shell`), and what reads its text off the UI thread.
    pub fn terminal_readers(&self, cx: &App) -> Vec<(u64, Arc<str>, atelier_terminal::session::Reader)> {
        self.layout
            .tabs()
            .into_iter()
            .filter_map(|pane| {
                let reader = self.panes.get(&pane)?.read(cx).reader()?;
                let agent = self.agents.get(&pane).and_then(|agent| agent.harness.as_deref());
                Some((pane.0, atelier_core::search::pane_name(self.layout.name(pane), agent), reader))
            })
            .collect()
    }

    /// Search found `phrase` in `pane`: it is focused, the `nth` place shown there (no find bar).
    pub fn show_found_in(
        &mut self,
        pane: PaneId,
        phrase: &str,
        nth: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_pane_at(pane, window, cx);
        if let Some(terminal) = self.panes.get(&pane).cloned() {
            terminal.update(cx, |terminal, cx| terminal.show_at(phrase, nth, cx));
        }
    }

    /// Gives the keyboard to the focused pane.
    /// Whether the window shows it: told by its workspace as its place or vault changes.
    pub fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
    }

    fn focus_pane(&self, window: &mut Window, cx: &mut App) {
        if !self.shown {
            return;
        }
        if let Some(handle) = self.focused_handle(cx) {
            window.focus(&handle, cx);
        }
    }

    fn split(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        if !self.fits_beside(self.layout.focused(), axis) {
            return;
        }
        let folder = self.folder_for_new(cx);
        let pane = self.layout.split(axis);
        self.open(pane, folder, window, cx);
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Closes a tab, and its pane with its last; the last tab of the space stays, showing how its
    /// program ended. A run's pane out of view closes too; a run still going is stopped by you.
    /// What you can bring back with ⇧⌘T is kept: not a run's own pane, which was the agent's.
    fn close(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let in_view = self.layout.tabs().contains(&pane);
        if !in_view && !self.panes.contains_key(&pane) {
            return;
        }
        let reopens = self.reopens(pane, cx);
        if in_view {
            let Some(closed) = self.layout.close_tab(pane) else { return };
            if let Some(reopens) = reopens.filter(|_| !self.runs.get(&pane).is_some_and(|entry| entry.made)) {
                if self.closed.len() >= layout_tree::MAX_CLOSED {
                    self.closed.remove(0);
                }
                self.closed.push(ClosedTab { closed, reopens });
            }
        }
        if self.hovered_tab == Some(pane) {
            self.hovered_tab = None;
        }
        if let Some(entry) = self.runs.get_mut(&pane)
            && entry.run.ended.is_none()
        {
            entry.run.closed(Instant::now());
            self.run_ended(pane, cx);
        }
        self.runs.remove(&pane);
        self.reported.remove(&pane);
        if let Some(FilePane::Task(view)) = self.files.remove(&pane) {
            // Saved before it goes, unsaved edits included.
            view.update(cx, |view, cx| view.save_in_background(cx)).detach();
        }
        if self.panes.remove(&pane).is_some() {
            self.agent_gone(pane, cx);
        }
        self.opened_in.remove(&pane);
        self.agents.remove(&pane);
        self._subscriptions.remove(&pane);
        self.focus_pane(window, cx);
        cx.notify();
    }

    fn split_right(&mut self, _: &SplitRight, window: &mut Window, cx: &mut Context<Self>) {
        self.split(Axis::Row, window, cx);
    }

    fn split_down(&mut self, _: &SplitDown, window: &mut Window, cx: &mut Context<Self>) {
        self.split(Axis::Column, window, cx);
    }

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close_by_you(self.layout.focused(), window, cx);
    }

    /// Closes a tab you closed (⌘W, its close button): a file with unsaved changes says so first,
    /// and closes on the second.
    fn close_by_you(&mut self, tab: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(FilePane::Reader(view)) = self.files.get(&tab).cloned()
            && !view.update(cx, |view, cx| view.ask_to_close(cx))
        {
            return;
        }
        self.close(tab, window, cx);
    }

    /// ⌘S: the focused file is saved (the task file saves itself, now rather than soon).
    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        match self.files.get(&self.layout.focused()) {
            Some(FilePane::Reader(view)) => view.update(cx, |view, cx| view.save(cx)),
            Some(FilePane::Task(view)) => view.update(cx, |view, cx| view.save_in_background(cx)).detach(),
            Some(FilePane::Diff(_) | FilePane::Check(_)) | None => {}
        }
    }

    /// A shell tab at the end of the focused pane's strip, in the focused tab's folder.
    fn new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder_for_new(cx);
        let tab = self.layout.new_tab();
        self.open(tab, folder, window, cx);
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Asks for a file (⌘O, the system's panel) and opens it in a tab of the focused pane.
    fn choose_file(&mut self, _: &ChooseFile, window: &mut Window, cx: &mut Context<Self>) {
        let options = gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update_in(cx, |space, window, cx| match chosen {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        space.open_file_tab(path, window, cx);
                    }
                }
                Ok(Ok(None)) | Err(_) => space.focus_pane(window, cx),
                Ok(Err(e)) => {
                    space.trouble = Some(format!("could not ask for a file: {e}").into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Brings back the tab last closed (⇧⌘T), where it was, as it was: a shell in its folder, an
    /// agent resumed, a file. The task file, open again meanwhile, is only focused.
    fn reopen_tab(&mut self, _: &ReopenTab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ClosedTab { closed, reopens }) = self.closed.pop() else { return };
        let open = match reopens {
            Reopens::TaskFile => self.file_pane(false),
            Reopens::Diff => self.diff_pane(),
            _ => None,
        };
        if let Some(open) = open {
            self.focus_pane_at(open, window, cx);
            return;
        }
        if !self.layout.reopen(&closed) {
            return;
        }
        let tab = closed.tab;
        match reopens {
            Reopens::Shell(folder) => self.open(tab, folder, window, cx),
            Reopens::Agent(agent, folder) => {
                self.open(tab, folder, window, cx);
                self.resume(tab, &agent, cx);
                self.agents.insert(tab, agent);
            }
            Reopens::TaskFile => self.open_task_file(tab, window, cx),
            Reopens::File(path) => self.open_reader(tab, path, None, None, None, window, cx),
            Reopens::Diff => self.open_diff(tab, cx),
        }
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Changes the layout's tabs by `change`; if it did, the focused tab takes the keyboard.
    fn change_tabs(&mut self, change: impl FnOnce(&mut Layout) -> bool, window: &mut Window, cx: &mut Context<Self>) {
        if change(&mut self.layout) {
            self.focus_pane(window, cx);
            cx.notify();
        }
    }

    /// Shows and focuses `tab` (a click on it).
    fn pick_tab(&mut self, tab: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        self.change_tabs(|layout| layout.focus(tab), window, cx);
    }

    /// ⌥⌘ + arrow: through the tabs left and right, then to the pane beside; up and down, panes.
    fn focus_toward(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        self.change_tabs(|layout| layout.walk(direction), window, cx);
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

    fn rename_tab(&mut self, _: &RenameTab, window: &mut Window, cx: &mut Context<Self>) {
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

    /// The file a tab shows, if it shows one: a file read, or the task file.
    fn file_of(&self, tab: PaneId, cx: &App) -> Option<PathBuf> {
        match self.files.get(&tab)? {
            FilePane::Reader(view) => Some(view.read(cx).path().to_path_buf()),
            FilePane::Task(view) => Some(view.read(cx).path().to_path_buf()),
            FilePane::Diff(_) | FilePane::Check(_) => None,
        }
    }

    /// A tab right-clicked at `at`: a file's opens its menu; another's, nothing.
    fn ask_tab_menu(&mut self, tab: PaneId, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        if self.file_of(tab, cx).is_some() {
            self.tab_menu = Some((tab, at));
            cx.notify();
        }
    }

    /// A file tab's menu, at the pointer, drawn as a board's: Show in Finder.
    fn tab_menu_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (tab, at) = self.tab_menu?;
        let file = self.file_of(tab, cx)?;
        let show = crate::menu::item("tab-show".into(), "Show in Finder", "", true, false).on_click(cx.listener(
            move |space, _, _, cx| {
                space.tab_menu = None;
                cx.reveal_path(&file);
                cx.notify();
            },
        ));
        let panel = crate::menu::panel(layout::BOARD_MENU_WIDTH)
            .debug_selector(|| "tab-menu".into())
            .on_mouse_down_out(cx.listener(|space, _, _, cx| {
                space.tab_menu = None;
                cx.notify();
            }))
            .child(show);
        let corner = gpui::anchored().position_mode(gpui::AnchoredPositionMode::Window).position(at);
        let menu = gpui::deferred(corner.snap_to_window_with_margin(px(layout::MENU_BELOW)).child(panel));
        Some(menu.with_priority(3).into_any_element())
    }

    /// Tells each tab whether it is one of two or more in its pane, whose strip is its header.
    fn show_strips(&self, cx: &mut Context<Self>) {
        for tab in self.layout.tabs() {
            let in_strip = self.layout.pane_of(tab).is_some_and(|pane| pane.tabs().len() > 1);
            match (self.panes.get(&tab), self.files.get(&tab)) {
                (Some(terminal), _) => terminal.update(cx, |view, cx| view.set_in_strip(in_strip, cx)),
                (None, Some(FilePane::Task(view))) => view.update(cx, |view, cx| view.set_in_strip(in_strip, cx)),
                (None, Some(FilePane::Reader(view))) => view.update(cx, |view, cx| view.set_in_strip(in_strip, cx)),
                (None, Some(FilePane::Diff(view))) => view.update(cx, |view, cx| view.set_in_strip(in_strip, cx)),
                (None, Some(FilePane::Check(view))) => view.update(cx, |view, cx| view.set_in_strip(in_strip, cx)),
                (None, None) => {}
            }
        }
    }

    /// One node of the tree: a pane, or a split with its divider between its two children.
    fn node(&self, node: &Node, cx: &mut Context<Self>) -> AnyElement {
        match node {
            Node::Pane(tabs) => {
                let measured = self.measured.clone();
                let pane = tabs.shown();
                let count = self.layout.shown().len();
                // Dragged by its header: alone in it, its one tab is.
                let dragged = tabs.tabs().len() == 1 && self.dragging_tab == Some(pane);
                let strength = pane_strength(pane == self.layout.focused(), count, dragged);
                // A veil over the finished pane, not opacity on each glyph: it catches no clicks.
                let veil = (strength < 1.0).then(|| {
                    div()
                        .debug_selector(move || format!("pane-veil-{}", pane.0))
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(Hsla::from(colour::GROUND).opacity(1.0 - strength))
                });
                // Two tabs or more: their strip, which is the pane's header.
                let strip = (tabs.tabs().len() > 1).then(|| self.strip(tabs, cx));
                // One tab: its header is where a dragged tab joins it, and where the pane is dragged
                // from, as its tab.
                let header = strip.is_none().then(|| {
                    let measured = self.measured.clone();
                    let space = cx.entity().downgrade();
                    // Being named, a press in its header selects in the field, never drags.
                    let renaming = self.panes.get(&pane).is_some_and(|terminal| terminal.read(cx).is_renaming());
                    div()
                        .id(("pane-header", pane.0))
                        .debug_selector(move || format!("pane-header-{}", pane.0))
                        .when(!renaming, |header| {
                            header.on_drag(DraggedTab(pane), move |_, _, _, cx| start_drag(&space, pane, cx))
                        })
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(layout::TAB_STRIP_HEIGHT + layout::HAIRLINE))
                        // Its header right-clicked: a file's menu.
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |space, event: &gpui::MouseDownEvent, _, cx| {
                                space.ask_tab_menu(pane, event.position, cx)
                            }),
                        )
                        .child(record(move |bounds| {
                            measured.borrow_mut().strips.insert(pane, bounds);
                        }))
                });
                let indicator = self.drop_indicator(pane);
                let shown = div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .children(self.panes.get(&pane).cloned().map(|terminal| terminal.into_any_element()))
                    .children(self.files.get(&pane).map(|file| {
                        match file {
                            FilePane::Task(view) => div()
                                .debug_selector(|| "task-file".into())
                                .size_full()
                                .child(view.clone())
                                .into_any_element(),
                            FilePane::Reader(view) => div()
                                .debug_selector(|| "file-reader".into())
                                .size_full()
                                .child(view.clone())
                                .into_any_element(),
                            FilePane::Diff(view) => div()
                                .debug_selector(|| "diff".into())
                                .size_full()
                                .child(view.clone())
                                .into_any_element(),
                            FilePane::Check(view) => div().size_full().child(view.clone()).into_any_element(),
                        }
                    }));
                div()
                    .debug_selector(move || format!("pane-{}", pane.0))
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .children(strip)
                    .child(shown)
                    .children(header)
                    .children(veil)
                    .children(indicator)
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

    /// A pane's strip of tabs (`atelier-tabs`): each its dot, its label and, under the pointer, its
    /// close; the one shown on the ground, joined to its pane; a `+`; and at the right what the
    /// shown tab's header would say there.
    fn strip(&self, tabs: &Tabs, cx: &mut Context<Self>) -> AnyElement {
        let shown = tabs.shown();
        let reduce_motion = cx.reduce_motion();
        let items: Vec<AnyElement> =
            tabs.tabs().iter().map(|&tab| self.tab(tab, tab == shown, reduce_motion, cx)).collect();
        let right = match (self.panes.get(&shown), self.files.get(&shown)) {
            (Some(terminal), _) => terminal.read(cx).header_right_element(),
            (None, Some(FilePane::Task(view))) => view.update(cx, |view, cx| view.header_right_element(cx)),
            (None, Some(FilePane::Reader(view))) => view.update(cx, |view, cx| view.header_right_element(cx)),
            (None, Some(FilePane::Diff(view))) => view.read(cx).header_right_element(),
            (None, Some(FilePane::Check(_))) => None,
            (None, None) => None,
        };
        let measured = self.measured.clone();
        div()
            .debug_selector(|| "tab-strip".into())
            .relative()
            .flex_none()
            .flex()
            .items_stretch()
            .h(px(layout::TAB_STRIP_HEIGHT + layout::HAIRLINE))
            .bg(colour::STRIP)
            .border_b(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .text_size(px(text::META))
            .line_height(relative(text::LINE_HEIGHT))
            .text_color(colour::TEXT_SECONDARY)
            .children(items)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .pl(px(layout::PANE_HEADER_PAD.1))
                    .pr(px(layout::PANE_HEADER_PAD.1))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .children(right),
            )
            .child(record(move |bounds| {
                measured.borrow_mut().strips.insert(shown, bounds);
            }))
            .into_any_element()
    }

    /// Where a dragged tab would land on the pane showing `shown`, in blue: a hairline under its
    /// strip (or header), or along the side it would take.
    fn drop_indicator(&self, shown: PaneId) -> Option<AnyElement> {
        let line = || div().debug_selector(|| "drop-indicator".into()).absolute().bg(colour::YOU);
        let hairline = px(layout::HAIRLINE);
        let line = match self.drop? {
            Drop::Into(target) if target == shown => {
                line().left_0().right_0().top(px(layout::TAB_STRIP_HEIGHT)).h(hairline)
            }
            Drop::Edge(target, side) if target == shown => match side {
                Direction::Left => line().top_0().bottom_0().left_0().w(hairline),
                Direction::Right => line().top_0().bottom_0().right_0().w(hairline),
                Direction::Up => line().left_0().right_0().top_0().h(hairline),
                Direction::Down => line().left_0().right_0().bottom_0().h(hairline),
            },
            _ => return None,
        };
        Some(line.into_any_element())
    }

    /// Where `tab`, dragged to `pointer`, would land, from what was last painted.
    fn drag_tab_over(&mut self, tab: PaneId, pointer: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let drop = {
            let measured = self.measured.borrow();
            let listed = |map: &HashMap<PaneId, Bounds<Pixels>>| map.iter().map(|(tab, b)| (*tab, *b)).collect();
            let targets = Targets {
                tabs: listed(&measured.tabs),
                strips: listed(&measured.strips),
                panes: listed(&measured.panes),
            };
            let alone = self.layout.pane_of(tab).is_some_and(|pane| pane.tabs().len() == 1);
            landing(drop_at(pointer, &targets, layout::TAB_DROP_EDGE), tab, alone)
        };
        if drop != self.drop {
            self.drop = drop;
            cx.notify();
        }
    }

    /// A dragged tab let go: it lands where it was shown it would, and takes the keyboard.
    fn drop_tab(&mut self, tab: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drop) = self.drop.take() else { return };
        let layout = &mut self.layout;
        let moved = match drop {
            Drop::Beside { over, .. } if over == tab => false,
            Drop::Beside { over, after } => {
                let strip = layout.pane_of(over).map(|pane| pane.tabs().to_vec()).unwrap_or_default();
                layout.move_tab(tab, over, place_in_strip(&strip, tab, over, after))
            }
            Drop::Into(shown) => layout.move_tab(tab, shown, usize::MAX),
            Drop::Edge(shown, side) => {
                let axis = match side {
                    Direction::Left | Direction::Right => Axis::Row,
                    Direction::Up | Direction::Down => Axis::Column,
                };
                self.fits_beside(shown, axis) && self.layout.move_out(tab, shown, side)
            }
        };
        if moved {
            self.focus_pane(window, cx);
        }
        cx.notify();
    }

    /// One tab of a strip. Its label is white when it is shown, under the pointer, or its agent
    /// waits on you, even in the background.
    fn tab(&self, tab: PaneId, shown: bool, reduce_motion: bool, cx: &mut Context<Self>) -> AnyElement {
        let face = self.face(tab, cx).unwrap_or_default();
        let hovered = self.hovered_tab == Some(tab);
        let bright = tab_bright(shown, hovered, face.dot);
        let renaming =
            self.panes.get(&tab).and_then(|terminal| terminal.update(cx, |terminal, cx| terminal.rename_field(cx)));
        // Being named, a press in its tab selects in the field, never drags.
        let draggable = renaming.is_none();
        let label: AnyElement = match renaming {
            Some(field) => div().w(px(layout::TAB_RENAME_WIDTH)).child(field).into_any_element(),
            None => {
                let unsaved = if face.unsaved { "*" } else { "" };
                crate::pane::name(format!("{}{unsaved}", face.label)).into_any_element()
            }
        };
        let dragged = self.dragging_tab == Some(tab);
        let indicator = match self.drop {
            Some(Drop::Beside { over, after }) if over == tab => Some(after),
            _ => None,
        };
        let measured = self.measured.clone();
        let space = cx.entity().downgrade();
        // The icon where it always was; around it, a square to hit (`TAB_CLOSE_TARGET`), reaching
        // into the gap before it and the tab's padding after, so the tab is no wider for it.
        let inset = (layout::TAB_CLOSE_TARGET - layout::TAB_CLOSE_ICON) / 2.0;
        let close = hovered.then(|| {
            let control = div().id(("tab-close", tab.0));
            crate::hints::hinted(control, "tab-close", crate::keymap::Command::CloseTab)
                .debug_selector(move || format!("tab-close-{}", tab.0))
                .flex_none()
                .size(px(layout::TAB_CLOSE_TARGET))
                .ml(px(layout::TAB_CLOSE_GAP - inset))
                .mr(px(-inset))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(layout::RADIUS))
                .hover(|style| style.bg(colour::HOVER))
                .cursor_pointer()
                .on_click(cx.listener(move |space, _, window, cx| {
                    space.close_by_you(tab, window, cx);
                    cx.stop_propagation();
                }))
                .child(svg().path("icons/close.svg").size(px(layout::TAB_CLOSE_ICON)).text_color(colour::TEXT))
        });
        div()
            .id(("tab", tab.0))
            .debug_selector(move || format!("tab-{}", tab.0))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |space, event: &gpui::MouseDownEvent, _, cx| {
                    space.ask_tab_menu(tab, event.position, cx)
                }),
            )
            .relative()
            .flex()
            .flex_shrink(1.)
            .min_w_0()
            .items_center()
            .gap(px(layout::TAB_GAP))
            .px(px(layout::TAB_PAD_X))
            .border_r(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .cursor_pointer()
            .whitespace_nowrap()
            .when(bright, |tab| tab.text_color(colour::TEXT))
            .when(hovered && !shown, |tab| tab.bg(colour::TAB_HOVER))
            .when(shown, |tab| {
                // On the ground, over the strip's hairline: it joins its pane.
                tab.bg(colour::GROUND).child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(-layout::HAIRLINE))
                        .h(px(layout::HAIRLINE))
                        .bg(colour::GROUND),
                )
            })
            .on_hover(cx.listener(move |space, hovered: &bool, _, cx| {
                let now = match *hovered {
                    true => Some(tab),
                    false => space.hovered_tab.filter(|was| *was != tab),
                };
                if now != space.hovered_tab {
                    space.hovered_tab = now;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |space, _, window, cx| space.pick_tab(tab, window, cx)))
            .when(draggable, |item| item.on_drag(DraggedTab(tab), move |_, _, _, cx| start_drag(&space, tab, cx)))
            .child(record(move |bounds| {
                measured.borrow_mut().tabs.insert(tab, bounds);
            }))
            .children(face.dot.map(|state| {
                let id = SharedString::from(format!("tab-dot-{}", tab.0));
                let selector = id.to_string();
                div().flex_none().debug_selector(move || selector).child(dot(state, id, reduce_motion))
            }))
            .child(label)
            .children(close)
            .when(dragged, |item| {
                // A veil of the tab's own ground over it, as the board veils a dragged row.
                let ground = if shown { colour::GROUND } else { colour::STRIP };
                let veil = Hsla::from(ground).opacity(1.0 - colour::DRAGGED_TAB_STRENGTH);
                item.child(
                    div()
                        .debug_selector(move || format!("tab-veil-{}", tab.0))
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(veil),
                )
            })
            .children(indicator.map(|after| {
                let line = div().debug_selector(|| "drop-indicator".into()).absolute().top_0().bottom_0();
                let line = if after { line.right(px(-layout::HAIRLINE)) } else { line.left_0() };
                line.w(px(layout::HAIRLINE)).bg(colour::YOU)
            }))
            .into_any_element()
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
        let holding = holding.map(|(pane, _)| *pane).or_else(|| {
            let (pane, _) = self.files.iter().find(|(_, file)| file.focus_handle(cx).contains_focused(window, cx))?;
            Some(*pane)
        });
        if let Some(pane) = holding {
            self.layout.focus(pane);
        }
        self.note_changes(cx);
        self.show_strips(cx);
        // Painting records the bounds of what is on screen now; nothing of closed panes stays.
        *self.measured.borrow_mut() = Measured::default();
        let dragging = self.dragging.map(|(_, axis)| axis);
        div()
            .size_full()
            .key_context("Space")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::split_right))
            // Show task file (⇧⌘P), as the title bar's toggle.
            .on_action(cx.listener(|space, _: &ShowTaskFile, window, cx| space.toggle_task_file(window, cx)))
            .on_action(cx.listener(|space, _: &ShowDiff, window, cx| space.show_diff(window, cx)))
            .on_action(cx.listener(Self::split_down))
            .on_action(cx.listener(Self::close_tab))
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
            .on_action(cx.listener(Self::rename_tab))
            .on_action(cx.listener(Self::new_tab))
            .on_action(cx.listener(Self::reopen_tab))
            .on_action(cx.listener(Self::choose_file))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(|space, _: &NextTab, window, cx| space.change_tabs(|l| l.step(true), window, cx)))
            .on_action(
                cx.listener(|space, _: &PreviousTab, window, cx| space.change_tabs(|l| l.step(false), window, cx)),
            )
            .on_action(cx.listener(|space, _: &Tab1, window, cx| space.change_tabs(|l| l.select(0), window, cx)))
            .on_action(cx.listener(|space, _: &Tab2, window, cx| space.change_tabs(|l| l.select(1), window, cx)))
            .on_action(cx.listener(|space, _: &Tab3, window, cx| space.change_tabs(|l| l.select(2), window, cx)))
            .on_action(cx.listener(|space, _: &Tab4, window, cx| space.change_tabs(|l| l.select(3), window, cx)))
            .on_action(cx.listener(|space, _: &Tab5, window, cx| space.change_tabs(|l| l.select(4), window, cx)))
            .on_action(cx.listener(|space, _: &Tab6, window, cx| space.change_tabs(|l| l.select(5), window, cx)))
            .on_action(cx.listener(|space, _: &Tab7, window, cx| space.change_tabs(|l| l.select(6), window, cx)))
            .on_action(cx.listener(|space, _: &Tab8, window, cx| space.change_tabs(|l| l.select(7), window, cx)))
            .on_action(cx.listener(|space, _: &Tab9, window, cx| space.change_tabs(|l| l.select(8), window, cx)))
            .on_action(cx.listener(|space, _: &MoveTabLeft, window, cx| space.change_tabs(|l| l.shift(-1), window, cx)))
            .on_action(cx.listener(|space, _: &MoveTabRight, window, cx| space.change_tabs(|l| l.shift(1), window, cx)))
            .on_action(cx.listener(|space, _: &MoveTabToLeft, window, cx| {
                space.change_tabs(|l| l.move_toward(Direction::Left), window, cx)
            }))
            .on_action(cx.listener(|space, _: &MoveTabToRight, window, cx| {
                space.change_tabs(|l| l.move_toward(Direction::Right), window, cx)
            }))
            .on_action(cx.listener(|space, _: &MoveTabToUp, window, cx| {
                space.change_tabs(|l| l.move_toward(Direction::Up), window, cx)
            }))
            .on_action(cx.listener(|space, _: &MoveTabToDown, window, cx| {
                space.change_tabs(|l| l.move_toward(Direction::Down), window, cx)
            }))
            .on_action(cx.listener(|space, _: &TextBigger, _, cx| space.set_text_size(space.text_size + 1.0, cx)))
            .on_action(cx.listener(|space, _: &TextSmaller, _, cx| space.set_text_size(space.text_size - 1.0, cx)))
            .on_action(
                cx.listener(|space, _: &TextReset, _, cx| space.set_text_size(crate::theme::terminal::TEXT_SIZE, cx)),
            )
            .on_drag_move(cx.listener(|space, event: &gpui::DragMoveEvent<DraggedTab>, _, cx| {
                let tab = event.drag(cx).0;
                space.drag_tab_over(tab, event.event.position, cx)
            }))
            .on_drop(cx.listener(|space, dragged: &DraggedTab, window, cx| space.drop_tab(dragged.0, window, cx)))
            // Escape lets go of a dragged tab where it was, before the terminal sends it on.
            .capture_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && cx.has_active_drag() {
                    cx.stop_active_drag(window);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_drag))
            .when(dragging == Some(Axis::Row), |d| d.cursor_col_resize())
            .when(dragging == Some(Axis::Column), |d| d.cursor_row_resize())
            .child(self.node(self.layout.root(), cx))
            .children(self.tab_menu_element(cx))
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

/// A tab's drag begun, from its strip or, alone, its pane's header: it is veiled where it was, and
/// its copy, as it looks now, follows the pointer until the drag ends, however it does (a drop,
/// Escape, a release anywhere).
fn start_drag(space: &WeakEntity<SpaceView>, tab: PaneId, cx: &mut App) -> Entity<TabPreview> {
    let face = space.upgrade().and_then(|space| space.read(cx).face(tab, cx)).unwrap_or_default();
    let copy = cx.new(|_| TabPreview { face });
    let space = space.clone();
    let _ = space.update(cx, |space, cx| {
        space.dragging_tab = Some(tab);
        cx.notify();
    });
    cx.observe_release(&copy, move |_, cx| {
        let _ = space.update(cx, |space, cx| {
            space.dragging_tab = None;
            space.drop = None;
            cx.notify();
        });
    })
    .detach();
    copy
}

/// How strongly a pane is drawn: the focused one, or the only one, at full strength; the others
/// dimmed; one dragged by its header, veiled as a dragged tab.
fn pane_strength(focused: bool, panes: usize, dragged: bool) -> f32 {
    if dragged {
        colour::DRAGGED_TAB_STRENGTH
    } else if focused || panes < 2 {
        1.0
    } else {
        colour::UNFOCUSED_PANE_STRENGTH
    }
}

/// Where a dragged tab would land if let go now (`atelier-tabs`, the board's drag language).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drop {
    /// In a strip, before or after the tab under the pointer.
    Beside { over: PaneId, after: bool },
    /// At the end of the strip of the pane showing this tab.
    Into(PaneId),
    /// A pane of its own on this side of the pane showing this tab.
    Edge(PaneId, Direction),
}

/// What a drag can land on, as last painted: each tab of a strip, each pane's strip (or header),
/// and each pane, by the tab it shows.
#[derive(Default)]
struct Targets {
    tabs: Vec<(PaneId, Bounds<Pixels>)>,
    strips: Vec<(PaneId, Bounds<Pixels>)>,
    panes: Vec<(PaneId, Bounds<Pixels>)>,
}

/// Where a tab dragged to `pointer` would land: on a tab, beside it (after it past its middle);
/// on a strip, at its end; on a pane, at the end of its strip, or within `edge` of its size from
/// a side, a pane of its own there. `None` outside them all.
fn drop_at(pointer: gpui::Point<Pixels>, targets: &Targets, edge: f32) -> Option<Drop> {
    let under = |list: &[(PaneId, Bounds<Pixels>)]| list.iter().find(|(_, bounds)| bounds.contains(&pointer)).copied();
    if let Some((over, bounds)) = under(&targets.tabs) {
        return Some(Drop::Beside { over, after: pointer.x > bounds.center().x });
    }
    if let Some((shown, _)) = under(&targets.strips) {
        return Some(Drop::Into(shown));
    }
    let (shown, bounds) = under(&targets.panes)?;
    // How far in from each side, as a share of the pane: the nearest side within `edge` wins.
    let across = (pointer.x - bounds.left()) / bounds.size.width;
    let down = (pointer.y - bounds.top()) / bounds.size.height;
    let sides = [
        (across, Direction::Left),
        (1.0 - across, Direction::Right),
        (down, Direction::Up),
        (1.0 - down, Direction::Down),
    ];
    let (nearest, side) = sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).expect("four sides");
    Some(if nearest < edge { Drop::Edge(shown, side) } else { Drop::Into(shown) })
}

/// Where a dragged tab lands, unless letting go there would leave everything as it was: beside
/// itself, or, alone in its pane, on that pane.
fn landing(drop: Option<Drop>, dragged: PaneId, alone: bool) -> Option<Drop> {
    match drop? {
        Drop::Beside { over, .. } if over == dragged => None,
        Drop::Into(target) | Drop::Edge(target, _) if alone && target == dragged => None,
        drop => Some(drop),
    }
}

/// Where in a strip a dragged tab goes when let go before or after `over`: its place among the
/// strip's other tabs.
fn place_in_strip(strip: &[PaneId], dragged: PaneId, over: PaneId, after: bool) -> usize {
    let others = strip.iter().filter(|tab| **tab != dragged);
    let at = others.clone().position(|tab| *tab == over).unwrap_or(others.count());
    at + usize::from(after)
}

/// Whether a tab's label is white: shown, under the pointer, or its agent waiting on you, which
/// says so even from the background.
fn tab_bright(shown: bool, hovered: bool, dot: Option<DotState>) -> bool {
    shown || hovered || dot == Some(DotState::Waiting)
}

/// Whether a pane `extent` long can split along that length and keep two panes of at least `min`.
fn can_split(extent: f32, divider: f32, min: f32) -> bool {
    extent - divider >= 2.0 * min
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dot::DotState;
    use crate::test_support::TempDir;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point};
    use std::path::Path;
    use std::time::SystemTime;

    fn task() -> TaskId {
        TaskId::parse("fix-auth").unwrap()
    }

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

    #[gpui::test]
    fn command_f_in_a_space_finds_what_its_pane_shows(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).unwrap();
        cx.simulate_input("nvm use 22");
        let shown = crate::test_support::until(|| {
            settle(cx);
            terminal.read_with(cx, |terminal, _| terminal.screen_text().contains("nvm use 22"))
        });
        assert!(shown, "{}", terminal.read_with(cx, |terminal, _| terminal.screen_text()));
        cx.simulate_keystrokes("cmd-f");
        settle(cx);
        cx.simulate_input("nvm");
        let found = crate::test_support::until(|| {
            settle(cx);
            terminal.read_with(cx, |terminal, _| terminal.find_said()).as_deref() == Some("1 of 1")
        });
        let screen = terminal.read_with(cx, |terminal, _| terminal.screen_text());
        assert!(found, "said {:?}; screen {screen:?}", terminal.read_with(cx, |terminal, _| terminal.find_said()));
        assert!(!screen.contains("22nvm"), "typed into the field, not the pane");
    }

    #[gpui::test]
    fn a_shell_pane_comes_back_with_what_it_showed_and_an_agent_pane_s_is_kept_for_search(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let support = TempDir::new();
        cx.update(|cx| cx.set_global(Histories(support.0.clone())));
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let (pane, terminal) = space.read_with(cx, |space, _| {
            let pane = space.layout.focused();
            (pane, space.panes.get(&pane).cloned().unwrap())
        });
        cx.simulate_input("kept-line");
        let shown = crate::test_support::until(|| {
            settle(cx);
            terminal.read_with(cx, |terminal, _| terminal.tail_text(5).contains("kept-line"))
        });
        assert!(shown);
        space.update(cx, |space, cx| space.keep_histories_now(cx));
        let dir = atelier_core::histories::dir(&support.0, &vault.0, &task());
        assert!(dir.join(pane.0.to_string()).is_file(), "kept under Atelier's folder, not the vault");
        assert!(!vault.0.join(".atelier").join("histories").exists());
        // It comes back with the space: above the pane's new output, said restored.
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let histories = load_histories(&support.0, &vault.0, &task(), SystemTime::now());
        assert!(histories.contains_key(&pane));
        let opened = Opened { histories, ..Opened::bare(loaded) };
        let store = Store { vault: vault.0.clone(), task: task() };
        let model = model_in(cx, &vault.0);
        let again =
            cx.update(|window, cx| cx.new(|cx| SpaceView::reopen(with_cat(), store, model, opened, window, cx)));
        let back = again.read_with(cx, |space, _| space.panes.get(&pane).cloned().unwrap());
        let text = back.read_with(cx, |terminal, _| terminal.tail_text(10));
        assert!(text.contains("kept-line") && text.contains("restored \u{b7} now"), "{text}");
        // An agent's pane keeps its too, for search (`an_agent_pane_reopens_by_its_resume…`: never
        // shown again).
        again.update(cx, |space, cx| {
            let agent = AgentSession { harness: Some("pi".into()), resume: "pi --session x".into(), seen: true };
            space.agents.insert(pane, agent);
            space.keep_histories_now(cx);
        });
        assert!(dir.join(pane.0.to_string()).is_file(), "an agent pane's kept, for search");
    }

    #[gpui::test]
    fn an_agent_pane_reopens_by_its_resume_without_the_history_kept(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let program = with_keymap(cx);
        let agent = AgentSession { harness: Some("pi".into()), resume: "pi --session x".into(), seen: true };
        let saved = SavedSpace {
            layout: Layout::default(),
            panes: BTreeMap::from([(PaneId(0), SavedPane { agent: Some(agent), ..SavedPane::default() })]),
            arrange: None,
        };
        let histories = HashMap::from([(PaneId(0), b"old agent screen\r\n".to_vec())]);
        let opened = Opened { histories, ..Opened::bare(Ok(saved)) };
        let store = Store { vault: vault.0.clone(), task: task() };
        let model = model(cx, &vault.0);
        let (space, cx) =
            cx.add_window_view(move |window, cx| SpaceView::reopen(program, store, model, opened, window, cx));
        let terminal = space.read_with(cx, |space, _| space.panes.get(&PaneId(0)).cloned().unwrap());
        settle(cx);
        let text = terminal.read_with(cx, |terminal, _| terminal.tail_text(10));
        assert!(!text.contains("old agent screen"), "its agent redraws it: {text}");
    }

    #[gpui::test]
    fn a_space_whose_task_goes_to_another_board_follows_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/c/fix-auth.md", TASK), ("work/c/fix-auth/api/notes.md", "# Notes\n")]);
        let program = with_keymap(cx);
        let (work, real) = (vault.0.join("work"), vault.0.canonicalize().unwrap().join("work"));
        let reader = SavedPane { file: Some(work.join("b/fix-auth/api/notes.md")), ..SavedPane::default() };
        let shell = SavedPane { cwd: Some(real.join("b/fix-auth/api")), ..SavedPane::default() };
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        let saved = SavedSpace { layout, panes: BTreeMap::from([(PaneId(0), shell), (right, reader)]), arrange: None };
        let store = Store { vault: vault.0.clone(), task: task() };
        let model = model(cx, &vault.0);
        let (space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(Ok(saved)), window, cx)
        });
        settle(cx);
        space.update(cx, |space, _| space.set_board(&vault.0, &work, "b", "c"));
        let env = space.read_with(cx, |space, _| space.env().clone());
        assert_eq!(env["BOARD"], "c");
        assert_eq!(PathBuf::from(&env["TASK_DIR"]), work.join("c/fix-auth"));
        assert_eq!(PathBuf::from(&env["TASK_FILE"]), vault.0.join("boards/c/fix-auth.md"));
        // What it saves from now is where its task's folder went, as given or as the system says it.
        space.update(cx, |space, cx| space.save_now(cx));
        let saved = space_file::load(&vault.0, &task()).unwrap().unwrap();
        assert_eq!(saved.panes[&right].file, Some(work.join("c/fix-auth/api/notes.md")));
        let cwd = saved.panes[&PaneId(0)].cwd.clone().unwrap();
        assert!(!cwd.starts_with(real.join("b")) && !cwd.starts_with(work.join("b")), "{cwd:?}");
    }

    #[gpui::test]
    fn a_new_pane_never_starts_with_a_history_kept_for_another(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let program = with_keymap(cx);
        let saved = SavedSpace { layout: Layout::default(), panes: BTreeMap::new(), arrange: None };
        // Kept for a pane the saved layout no longer has (closed, then a crash before the next quit).
        let histories = HashMap::from([(PaneId(1), b"not yours\r\n".to_vec())]);
        let opened = Opened { histories, ..Opened::bare(Ok(saved)) };
        let store = Store { vault: vault.0.clone(), task: task() };
        let model = model(cx, &vault.0);
        let (space, cx) =
            cx.add_window_view(move |window, cx| SpaceView::reopen(program, store, model, opened, window, cx));
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).expect("a pane");
        cx.update(|window, cx| window.focus(&terminal.focus_handle(cx), cx));
        settle(cx);
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        let texts: Vec<String> = space
            .read_with(cx, |space, cx| space.panes.values().map(|terminal| terminal.read(cx).tail_text(5)).collect());
        assert_eq!(texts.len(), 2, "split");
        assert!(texts.iter().all(|text| !text.contains("not yours")), "{texts:?}");
    }

    /// Lets sizes settle and every pane redraw: the app's timers on the test's clock, moved on;
    /// a moment of real time for what runs on its own threads (a shell's output) to arrive.
    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            std::thread::sleep(Duration::from_millis(10));
            cx.executor().advance_clock(crate::theme::motion::RESIZE_SETTLE + Duration::from_millis(20));
        }
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// As `settle`, then a resize's whole delay in real time: what a program says of its sizes
    /// (`resizes`) comes from its own thread.
    fn settle_for_resizes(cx: &mut VisualTestContext) {
        settle(cx);
        std::thread::sleep(crate::theme::motion::RESIZE_SETTLE + Duration::from_millis(20));
        settle(cx);
    }

    fn panes(space: &Entity<SpaceView>, cx: &mut VisualTestContext) -> Vec<u64> {
        space.read_with(cx, |space, _| space.layout.tabs().into_iter().map(|p| p.0).collect())
    }

    /// How many sizes each pane's program received, in reading order.
    fn resizes(space: &Entity<SpaceView>, cx: &mut VisualTestContext) -> Vec<usize> {
        let terminals: Vec<_> =
            space.read_with(cx, |space, _| space.layout.tabs().iter().map(|pane| space.panes[pane].clone()).collect());
        terminals.iter().map(|terminal| terminal.read_with(cx, |terminal, _| terminal.resizes())).collect()
    }

    #[gpui::test]
    fn splitting_right_and_down_opens_panes_each_resized_once(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        assert_eq!(resizes(&space, cx), [1], "the first size at once");
        cx.dispatch_action(SplitRight);
        settle_for_resizes(cx);
        assert_eq!(panes(&space, cx).len(), 2);
        assert_eq!(resizes(&space, cx), [2, 1], "the first pane once more, at half width");
        cx.dispatch_action(SplitDown);
        settle_for_resizes(cx);
        assert_eq!(resizes(&space, cx), [2, 2, 1]);
    }

    #[gpui::test]
    fn a_split_opens_in_the_focused_terminal_s_folder(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = std::env::temp_dir().join(format!("atelier-split-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let script = format!("cd '{}' && exec sleep 5", dir.display());
        let program = Some(("/bin/sh".to_string(), vec!["-c".to_string(), script]));
        let (space, cx) = cx.add_window_view(|window, cx| SpaceView::new(program, window, cx));
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).unwrap();
        cx.update(|window, cx| window.focus(&terminal.focus_handle(cx), cx));
        let shell_there = |cx: &mut VisualTestContext| {
            space.read_with(cx, |space, cx| space.folder_of(PaneId(0), cx)) == Some(dir.clone())
        };
        assert!(crate::test_support::until(|| {
            settle(cx);
            shell_there(cx)
        }));
        cx.dispatch_action(SplitRight);
        settle(cx);
        let new = space.read_with(cx, |space, _| space.layout.focused());
        let opened = space.read_with(cx, |space, _| space.opened_in.get(&new).cloned());
        // A pane showing a file (here, one with nothing in it) has no folder: the space's terminal's.
        let empty = space.update(cx, |space, _| space.layout.split(Axis::Row));
        let fallback = space.read_with(cx, |space, cx| {
            assert_eq!(space.layout.focused(), empty);
            space.folder_for_new(cx)
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(opened, Some(dir.clone()), "beside the focused terminal, in its folder");
        assert_eq!(fallback, Some(dir));
    }

    #[gpui::test]
    fn a_folder_that_is_gone_is_not_followed(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = std::env::temp_dir().join(format!("atelier-gone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let script = format!("cd '{}' && exec sleep 5", dir.display());
        let program = Some(("/bin/sh".to_string(), vec!["-c".to_string(), script]));
        let (space, cx) = cx.add_window_view(|window, cx| SpaceView::new(program, window, cx));
        space.update(cx, |space, _| space.env.insert("TASK_DIR".into(), "/w/core/fix-auth".into()));
        assert!(crate::test_support::until(|| {
            settle(cx);
            space.read_with(cx, |space, cx| space.folder_for_new(cx)) == Some(dir.clone())
        }));
        // Deleted from another pane: its shell is still in it, but a new one cannot start there.
        std::fs::remove_dir_all(&dir).unwrap();
        let folder = space.read_with(cx, |space, cx| space.folder_for_new(cx));
        assert_eq!(folder, Some(PathBuf::from("/w/core/fix-auth")));
    }

    #[gpui::test]
    fn with_no_terminal_to_follow_a_new_pane_opens_in_the_task_s_folder(cx: &mut TestAppContext) {
        let (space, cx) = cx.add_window_view(|_, cx| {
            let mut space = SpaceView::empty(None, cx);
            space.env.insert("TASK_DIR".into(), "/w/core/fix-auth".into());
            space
        });
        let folder = space.read_with(cx, |space, cx| space.folder_for_new(cx));
        assert_eq!(folder, Some(PathBuf::from("/w/core/fix-auth")), "never the app's own folder, /");
    }

    #[gpui::test]
    fn closing_leaves_the_last_pane(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.dispatch_action(SplitRight);
        settle(cx);
        let [_, second] = panes(&space, cx)[..] else { panic!("two panes") };
        assert_eq!(space.read_with(cx, |space, _| space.layout.focused().0), second);
        cx.dispatch_action(CloseTab);
        settle(cx);
        let [first] = panes(&space, cx)[..] else { panic!("one pane") };
        cx.dispatch_action(CloseTab);
        settle(cx);
        assert_eq!(panes(&space, cx), [first], "the last pane stays");
    }

    #[gpui::test]
    fn dragging_a_divider_resizes_once_it_settles(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.dispatch_action(SplitRight);
        settle_for_resizes(cx);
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
        settle_for_resizes(cx);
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
    fn a_long_name_is_cut_in_its_header_and_its_tab(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        let long = "cd ~/whimsicalreviews.com/docs/mockups && python3 -m http.server 8787 --bind 127.0.0.1";
        cx.simulate_keystrokes("cmd-r");
        cx.simulate_input(long);
        cx.simulate_keystrokes("enter");
        settle(cx);
        let most = px(layout::TAB_LABEL_MOST);
        let name = cx.debug_bounds("pane-name").expect("its header's name");
        assert!(name.size.width <= most && name.size.width > most - px(20.), "cut at the most: {name:?}");
        cx.simulate_keystrokes("cmd-t");
        settle(cx);
        let [first, _] = strips(&space, cx)[0][..] else { panic!("two tabs") };
        let tab = found(cx, format!("tab-{first}")).unwrap();
        let padding = px(2.0 * layout::TAB_PAD_X + layout::HAIRLINE);
        assert!(tab.size.width <= most + padding, "its tab no wider: {tab:?}");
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

    /// Each pane's tabs, in reading order.
    fn strips(space: &Entity<SpaceView>, cx: &mut VisualTestContext) -> Vec<Vec<u64>> {
        space.read_with(cx, |space, _| {
            let layout = &space.layout;
            let tabs = |shown| layout.pane_of(shown).unwrap().tabs().iter().map(|tab| tab.0).collect();
            layout.shown().into_iter().map(tabs).collect()
        })
    }

    /// Where an element drawn with a selector made at run time is (`debug_bounds` wants one that
    /// lives forever: a test's few are let go of).
    fn found(cx: &mut VisualTestContext, selector: String) -> Option<gpui::Bounds<Pixels>> {
        cx.debug_bounds(Box::leak(selector.into_boxed_str()))
    }

    /// Whether `tab`'s view has the keyboard.
    fn has_keyboard(space: &Entity<SpaceView>, tab: u64, cx: &mut VisualTestContext) -> bool {
        let terminal = space.read_with(cx, |space, _| space.panes[&PaneId(tab)].clone());
        cx.update(|window, cx| terminal.focus_handle(cx).is_focused(window))
    }

    #[gpui::test]
    fn command_t_opens_a_tab_and_the_second_tab_makes_the_strip(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        assert!(cx.debug_bounds("tab-strip").is_none(), "one tab: the pane header");
        cx.simulate_keystrokes("cmd-t");
        settle(cx);
        let [first, second] = strips(&space, cx)[0][..] else { panic!("two tabs") };
        assert_eq!(strips(&space, cx), [vec![first, second]], "one pane, two tabs");
        assert_eq!(focused(&space, cx), second);
        assert!(has_keyboard(&space, second, cx), "the new tab takes the keyboard");
        assert!(cx.debug_bounds("tab-strip").is_some());
        assert!(found(cx, format!("tab-{first}")).is_some() && found(cx, format!("tab-{second}")).is_some());
        // The strip is the pane's header: the tab shown draws none of its own.
        let shown = space.read_with(cx, |space, _| space.panes[&PaneId(second)].clone());
        assert!(shown.read_with(cx, |terminal, _| terminal.in_strip()));
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert_eq!(strips(&space, cx), [vec![first]]);
        assert!(has_keyboard(&space, first, cx));
        assert!(cx.debug_bounds("tab-strip").is_none(), "one tab again: the header");
        let only = space.read_with(cx, |space, _| space.panes[&PaneId(first)].clone());
        assert!(!only.read_with(cx, |terminal, _| terminal.in_strip()));
    }

    #[gpui::test]
    fn tabs_are_stepped_picked_and_moved_by_their_keys(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-t cmd-t");
        settle(cx);
        let [a, b, c] = strips(&space, cx)[0][..] else { panic!("three tabs") };
        let at = |keys: &str, space: &Entity<SpaceView>, cx: &mut VisualTestContext| {
            cx.simulate_keystrokes(keys);
            settle(cx);
            focused(space, cx)
        };
        assert_eq!(at("ctrl-1", &space, cx), a);
        assert!(has_keyboard(&space, a, cx));
        assert_eq!(at("cmd-}", &space, cx), b);
        assert_eq!(at("ctrl-tab", &space, cx), c);
        assert_eq!(at("ctrl-tab", &space, cx), a, "round the end");
        assert_eq!(at("ctrl-shift-tab", &space, cx), c);
        assert_eq!(at("cmd-{", &space, cx), b);
        assert_eq!(at("ctrl-9", &space, cx), b, "no ninth tab");
        cx.simulate_keystrokes("alt-cmd-}");
        assert_eq!(strips(&space, cx), [vec![a, c, b]], "along its strip");
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        let d = focused(&space, cx);
        cx.simulate_keystrokes("alt-cmd-left");
        assert_eq!(focused(&space, cx), b, "the left pane shows what it showed");
        assert_eq!(at("alt-cmd-left", &space, cx), c, "then through its tabs");
        assert!(has_keyboard(&space, c, cx));
        assert_eq!(at("alt-cmd-right", &space, cx), b);
        assert_eq!(at("alt-cmd-right", &space, cx), d, "its last tab: the pane beside");
        assert_eq!(at("alt-cmd-left", &space, cx), b);
        cx.simulate_keystrokes("alt-shift-cmd-right");
        settle(cx);
        assert_eq!(strips(&space, cx), [vec![a, c], vec![d, b]], "into the pane that way");
        assert!(has_keyboard(&space, b, cx));
        // Its last tab gone, a pane goes with it.
        cx.simulate_keystrokes("alt-shift-cmd-left alt-cmd-right alt-shift-cmd-left");
        settle(cx);
        assert_eq!(strips(&space, cx), [vec![a, c, b, d]]);
    }

    #[gpui::test]
    fn a_tab_is_picked_by_a_click_and_closed_by_its_button(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-t");
        settle(cx);
        let [a, b] = strips(&space, cx)[0][..] else { panic!("two tabs") };
        let tab_a = found(cx, format!("tab-{a}")).unwrap().center();
        cx.simulate_click(tab_a, Modifiers::default());
        settle(cx);
        assert_eq!(focused(&space, cx), a);
        assert!(has_keyboard(&space, a, cx));
        assert!(found(cx, format!("tab-plus-{a}")).is_none(), "no + (David, 5 December 2026): \u{2318}T, then type");
        assert!(found(cx, format!("tab-close-{b}")).is_none(), "its close shows under the pointer");
        let tab_b = found(cx, format!("tab-{b}")).unwrap().center();
        cx.simulate_mouse_move(tab_b, None, Modifiers::default());
        settle(cx);
        let close = found(cx, format!("tab-close-{b}")).expect("under the pointer");
        let target = px(layout::TAB_CLOSE_TARGET);
        assert_eq!((close.size.width, close.size.height), (target, target), "a target, not the 10 px icon");
        // Near its edge, off the icon: still a hit.
        cx.simulate_click(close.origin + point(px(2.), px(2.)), Modifiers::default());
        settle(cx);
        assert_eq!(strips(&space, cx), [vec![a]]);
        assert_eq!(focused(&space, cx), a, "closing a tab in the background leaves the focus");
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(x), px(y)), size: gpui::size(px(width), px(height)) }
    }

    #[test]
    fn a_dragged_tab_lands_by_where_the_pointer_is() {
        // Two panes side by side, the left with a strip of two tabs.
        let targets = Targets {
            tabs: vec![(PaneId(0), rect(0., 0., 60., 34.)), (PaneId(1), rect(60., 0., 60., 34.))],
            strips: vec![(PaneId(1), rect(0., 0., 400., 35.))],
            panes: vec![(PaneId(1), rect(0., 0., 400., 400.)), (PaneId(2), rect(401., 0., 400., 400.))],
        };
        let at = |x: f32, y: f32| drop_at(point(px(x), px(y)), &targets, 0.25);
        assert_eq!(at(20., 10.), Some(Drop::Beside { over: PaneId(0), after: false }));
        assert_eq!(at(40., 10.), Some(Drop::Beside { over: PaneId(0), after: true }), "past its middle");
        assert_eq!(at(300., 10.), Some(Drop::Into(PaneId(1))), "the strip past its tabs");
        assert_eq!(at(600., 200.), Some(Drop::Into(PaneId(2))), "a pane's middle");
        assert_eq!(at(420., 200.), Some(Drop::Edge(PaneId(2), Direction::Left)));
        assert_eq!(at(780., 200.), Some(Drop::Edge(PaneId(2), Direction::Right)));
        assert_eq!(at(600., 20.), Some(Drop::Edge(PaneId(2), Direction::Up)));
        assert_eq!(at(600., 390.), Some(Drop::Edge(PaneId(2), Direction::Down)));
        assert_eq!(at(200., 380.), Some(Drop::Edge(PaneId(1), Direction::Down)), "under a strip too");
        assert_eq!(at(900., 200.), None);
    }

    #[test]
    fn a_drag_shows_no_landing_where_letting_go_changes_nothing() {
        let (me, other) = (PaneId(1), PaneId(2));
        let beside = |over| Some(Drop::Beside { over, after: true });
        assert_eq!(landing(beside(me), me, false), None, "beside itself");
        assert_eq!(landing(beside(other), me, false), beside(other));
        assert_eq!(landing(Some(Drop::Into(me)), me, true), None, "a pane alone on itself");
        assert_eq!(landing(Some(Drop::Edge(me, Direction::Left)), me, true), None);
        assert_eq!(landing(Some(Drop::Into(other)), me, true), Some(Drop::Into(other)));
        let out = Some(Drop::Edge(me, Direction::Left));
        assert_eq!(landing(out, me, false), out, "a tab out of its strip, beside its mates");
        assert_eq!(landing(None, me, true), None);
    }

    #[test]
    fn a_tab_let_go_beside_another_takes_its_place_among_the_others() {
        let strip = [PaneId(0), PaneId(1), PaneId(2)];
        assert_eq!(place_in_strip(&strip, PaneId(2), PaneId(0), false), 0);
        assert_eq!(place_in_strip(&strip, PaneId(0), PaneId(1), true), 1, "a, b, c: a after b is b, a, c");
        assert_eq!(place_in_strip(&strip, PaneId(0), PaneId(2), true), 2);
        assert_eq!(place_in_strip(&strip, PaneId(9), PaneId(1), false), 1, "from another pane");
        assert_eq!(place_in_strip(&strip, PaneId(9), PaneId(2), true), 3);
    }

    #[test]
    fn a_waiting_agent_s_tab_is_white_from_the_background() {
        assert!(!tab_bright(false, false, None));
        assert!(!tab_bright(false, false, Some(DotState::Thinking)), "working: only its dot");
        assert!(tab_bright(false, false, Some(DotState::Waiting)));
        assert!(tab_bright(true, false, None) && tab_bright(false, true, None));
    }

    #[gpui::test]
    fn the_strip_is_drawn_to_the_mockup_s_measures(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-t");
        settle(cx);
        let [first, second] = strips(&space, cx)[0][..] else { panic!("two tabs") };
        let strip = cx.debug_bounds("tab-strip").unwrap();
        let pane = found(cx, format!("pane-{second}")).unwrap();
        assert_eq!(strip.origin, pane.origin, "at the pane's top");
        assert_eq!((strip.size.width, strip.size.height), (pane.size.width, px(35.)), "34 px and its hairline");
        let (a, b) = (found(cx, format!("tab-{first}")).unwrap(), found(cx, format!("tab-{second}")).unwrap());
        assert_eq!((a.origin.x, a.size.height), (strip.origin.x, px(34.)));
        assert_eq!(b.origin.x, a.origin.x + a.size.width, "side by side, each with its hairline");
    }

    /// Presses on a tab, drags it to `to` in a few moves, and lets go there (or not, if `escape`
    /// first).
    fn drag_tab(cx: &mut VisualTestContext, tab: u64, to: gpui::Point<Pixels>, escape: bool) {
        drag_from(cx, format!("tab-{tab}"), to, escape)
    }

    /// Presses on what `selector` names, drags it to `to` in a few moves, and lets go there (or
    /// not, if `escape` first).
    fn drag_from(cx: &mut VisualTestContext, selector: String, to: gpui::Point<Pixels>, escape: bool) {
        let from = found(cx, selector).unwrap().center();
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for step in 1..=4 {
            cx.simulate_mouse_move(from + (to - from) * (step as f32 / 4.), MouseButton::Left, Modifiers::default());
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        if escape {
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        settle(cx);
    }

    #[gpui::test]
    fn a_tab_dragged_along_its_strip_onto_a_pane_or_its_edge_lands_there(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-t cmd-t");
        settle(cx);
        let [a, b, c] = strips(&space, cx)[0][..] else { panic!("three tabs") };
        let left_of_a = found(cx, format!("tab-{a}")).unwrap().origin + point(px(4.), px(10.));
        drag_tab(cx, c, left_of_a, false);
        assert_eq!(strips(&space, cx), [vec![c, a, b]], "along its strip");
        assert!(has_keyboard(&space, c, cx));
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        let d = focused(&space, cx);
        let right = found(cx, format!("pane-{d}")).unwrap();
        drag_tab(cx, a, right.center(), false);
        assert_eq!(strips(&space, cx), [vec![c, b], vec![d, a]], "into the pane's strip, at its end");
        let right = found(cx, format!("pane-{a}")).unwrap();
        let bottom = point(right.center().x, right.bottom() - px(10.));
        drag_tab(cx, b, bottom, false);
        assert_eq!(strips(&space, cx), [vec![c], vec![d, a], vec![b]], "a pane of its own on that edge");
        assert!(cx.debug_bounds("drop-indicator").is_none(), "nothing shows where it lands once it has");
    }

    #[gpui::test]
    fn a_pane_dragged_by_its_header_joins_another_pane_or_takes_its_side(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        let [[a], [b]] = [&strips(&space, cx)[0][..], &strips(&space, cx)[1][..]].map(|s| [s[0]]);
        let header_a = found(cx, format!("pane-header-{a}")).unwrap();
        drag_from(cx, format!("pane-header-{b}"), header_a.center(), false);
        assert_eq!(strips(&space, cx), [vec![a, b]], "a tab of the pane it was let go on");
        assert!(has_keyboard(&space, b, cx));
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        let c = focused(&space, cx);
        let left = found(cx, format!("pane-{b}")).unwrap();
        let left_edge = point(left.left() + px(10.), left.center().y);
        drag_from(cx, format!("pane-header-{c}"), left_edge, false);
        assert_eq!(strips(&space, cx), [vec![c], vec![a, b]], "a pane again, on that side");
    }

    #[gpui::test]
    fn a_dragged_pane_is_veiled_never_lands_on_itself_and_escape_lets_go(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        let b = focused(&space, cx);
        let a = strips(&space, cx)[0][0];
        let from = found(cx, format!("pane-header-{b}")).unwrap().center();
        let own = found(cx, format!("pane-{b}")).unwrap().center();
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + point(px(0.), px(20.)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(own, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(found(cx, format!("pane-veil-{b}")).is_some(), "veiled where it was, though focused");
        assert!(cx.debug_bounds("drop-indicator").is_none(), "over itself: nowhere to land");
        let other = found(cx, format!("pane-{a}")).unwrap().center();
        cx.simulate_mouse_move(other, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("drop-indicator").is_some(), "over the other pane: its strip");
        cx.simulate_keystrokes("escape");
        cx.simulate_mouse_up(other, MouseButton::Left, Modifiers::default());
        settle(cx);
        assert_eq!(strips(&space, cx), [vec![a], vec![b]], "nothing moved");
        assert!(found(cx, format!("pane-veil-{b}")).is_none(), "and its veil gone");
        // Not dragged, a press on its header is a click, as before: the other pane's takes the keyboard.
        let header_a = found(cx, format!("pane-header-{a}")).unwrap().center();
        cx.simulate_click(header_a, Modifiers::default());
        settle(cx);
        assert_eq!(focused(&space, cx), a);
    }

    #[gpui::test]
    fn a_tab_being_named_is_not_dragged_by_selecting_its_name(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-d cmd-r");
        settle(cx);
        let b = focused(&space, cx);
        let press_and_move = |cx: &mut VisualTestContext, from: gpui::Point<Pixels>| {
            cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_move(from + point(px(30.), px(0.)), MouseButton::Left, Modifiers::default());
            let dragging = cx.update(|_, cx| cx.has_active_drag());
            cx.simulate_mouse_up(from + point(px(30.), px(0.)), MouseButton::Left, Modifiers::default());
            settle(cx);
            dragging
        };
        let header = found(cx, format!("pane-header-{b}")).unwrap();
        let in_its_name = point(header.left() + px(20.), header.center().y);
        assert!(!press_and_move(cx, in_its_name), "alone: selecting in its header's field");
        cx.simulate_keystrokes("escape cmd-t cmd-r");
        settle(cx);
        let c = focused(&space, cx);
        let tab = found(cx, format!("tab-{c}")).unwrap();
        assert!(!press_and_move(cx, tab.center()), "in a strip: selecting in its tab's field");
    }

    #[gpui::test]
    fn a_dragged_tab_is_veiled_shows_where_it_lands_and_escape_lets_go(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-t");
        settle(cx);
        let [a, b] = strips(&space, cx)[0][..] else { panic!("two tabs") };
        let from = found(cx, format!("tab-{b}")).unwrap().center();
        let to = found(cx, format!("tab-{a}")).unwrap().origin + point(px(4.), px(10.));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + (to - from) * 0.5, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(found(cx, format!("tab-veil-{b}")).is_some(), "veiled where it was");
        assert!(found(cx, format!("pane-veil-{b}")).is_none(), "its tab, not the pane it shows in");
        let line = cx.debug_bounds("drop-indicator").expect("where it would land");
        let tab_a = found(cx, format!("tab-{a}")).unwrap();
        assert_eq!((line.origin.x, line.size.width), (tab_a.origin.x, px(layout::HAIRLINE)), "before a");
        cx.simulate_keystrokes("escape");
        assert!(!cx.update(|_, cx| cx.has_active_drag()), "let go of");
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        settle(cx);
        assert_eq!(strips(&space, cx), [vec![a, b]], "nothing moved");
        assert!(found(cx, format!("tab-veil-{b}")).is_none() && cx.debug_bounds("drop-indicator").is_none());
        let screen = space.read_with(cx, |space, _| space.panes[&PaneId(b)].clone());
        assert!(!screen_of(&screen, cx).contains("^["), "the program never saw the Escape (cat echoes it so)");
    }

    #[gpui::test]
    fn command_r_names_a_tab_in_its_strip(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-t cmd-r");
        settle(cx);
        let tab = PaneId(focused(&space, cx));
        assert!(found(cx, format!("tab-{}", tab.0)).is_some());
        cx.simulate_input("logs");
        cx.simulate_keystrokes("enter");
        settle(cx);
        let face = space.read_with(cx, |space, cx| space.face(tab, cx)).unwrap();
        assert_eq!(face.label.as_ref(), "logs");
    }

    #[gpui::test]
    fn a_space_saved_with_tabs_reopens_with_them(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let mut layout = Layout::default();
        let (shell, file) = (layout.new_tab(), layout.new_tab());
        layout.focus(shell);
        let panes = [(file, SavedPane { task_file: true, ..SavedPane::default() })].into();
        space_file::save(&vault.0, &task(), &SavedSpace { layout, panes, arrange: None }).unwrap();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        assert_eq!(strips(&space, cx), [vec![0, shell.0, file.0]]);
        assert_eq!(focused(&space, cx), shell.0, "showing the tab it showed");
        assert!(space.read_with(cx, |space, _| space.panes.len() == 2 && space.file_pane(false) == Some(file)));
        assert!(cx.debug_bounds("tab-strip").is_some());
    }

    fn previewing(space: &Entity<SpaceView>, cx: &mut VisualTestContext) -> bool {
        space.read_with(cx, |space, cx| space.task_file().is_some_and(|view| view.read(cx).previewing()))
    }

    #[gpui::test]
    fn the_task_file_s_preview_comes_back_and_command_e_in_it_switches_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let mut layout = Layout::default();
        let (shell, file) = (layout.new_tab(), layout.new_tab());
        layout.focus(shell);
        let panes = [(file, SavedPane { task_file: true, preview: true, ..SavedPane::default() })].into();
        space_file::save(&vault.0, &task(), &SavedSpace { layout, panes, arrange: None }).unwrap();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        assert!(previewing(&space, cx), "as it was left");
        let saved_preview = |cx: &mut VisualTestContext| {
            settle(cx);
            let saved = space_file::load(&vault.0, &task()).unwrap().unwrap();
            saved.panes.values().any(|pane| pane.preview)
        };
        cx.simulate_keystrokes("cmd-e");
        settle(cx);
        assert!(previewing(&space, cx), "\u{2318}E in a shell: nothing");
        space.update_in(cx, |space, window, cx| {
            let view = space.task_file().cloned().unwrap();
            window.focus(&view.focus_handle(cx), cx);
        });
        cx.simulate_keystrokes("cmd-e");
        settle(cx);
        assert!(!previewing(&space, cx), "\u{2318}E in the task file: editing");
        assert!(crate::test_support::until(|| !saved_preview(cx)), "saved");
        // Clicked in its header, as well.
        space.update_in(cx, |space, window, cx| {
            let view = space.task_file().cloned().unwrap();
            view.update(cx, |view, cx| view.set_preview(true, window, cx));
        });
        assert!(crate::test_support::until(|| saved_preview(cx)), "saved too");
    }

    #[gpui::test]
    fn a_markdown_file_s_preview_comes_back_and_is_saved(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let notes = vault.0.join("notes.md");
        std::fs::write(&notes, "# Notes\n").unwrap();
        let mut layout = Layout::default();
        let (shell, file) = (layout.new_tab(), layout.new_tab());
        layout.focus(shell);
        let panes = [(file, SavedPane { file: Some(notes), preview: true, ..SavedPane::default() })].into();
        space_file::save(&vault.0, &task(), &SavedSpace { layout, panes, arrange: None }).unwrap();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let reader = space.read_with(cx, |space, _| space.readers().next().map(|(_, reader)| reader.clone())).unwrap();
        assert!(reader.read_with(cx, |reader, _| reader.previewing()), "as it was left");
        let saved_preview = |cx: &mut VisualTestContext| {
            settle(cx);
            let saved = space_file::load(&vault.0, &task()).unwrap().unwrap();
            saved.panes[&file].preview
        };
        reader.update_in(cx, |reader, window, cx| reader.set_preview(false, window, cx));
        assert!(crate::test_support::until(|| !saved_preview(cx)), "left, and saved");
        reader.update_in(cx, |reader, window, cx| reader.set_preview(true, window, cx));
        assert!(crate::test_support::until(|| saved_preview(cx)), "shown again, and saved");
    }

    #[gpui::test]
    fn command_shift_t_brings_three_closed_tabs_back_as_they_were(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-d cmd-shift-d cmd-t ctrl-shift-k ctrl-shift-k");
        settle(cx);
        cx.simulate_keystrokes("cmd-r");
        cx.simulate_input("server");
        cx.simulate_keystrokes("enter alt-cmd-left ctrl-shift-l");
        settle(cx);
        let before = space.read_with(cx, |space, _| space.layout.clone());
        assert_eq!(strips(&space, cx).iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 2]);
        // The left pane, then two of the right: a pane and a tab.
        cx.simulate_keystrokes("cmd-w alt-cmd-down cmd-w cmd-w");
        settle(cx);
        assert_eq!(strips(&space, cx).len(), 1);
        cx.simulate_keystrokes("cmd-shift-t cmd-shift-t cmd-shift-t");
        settle(cx);
        let after = space.read_with(cx, |space, _| space.layout.clone());
        assert_eq!(after.root(), before.root(), "ratios included");
        assert_eq!(after.names(), before.names(), "under its name");
        let every_tab_runs = space.read_with(cx, |space, _| after.tabs().iter().all(|t| space.panes.contains_key(t)));
        assert!(every_tab_runs);
        cx.simulate_keystrokes("cmd-shift-t");
        settle(cx);
        assert_eq!(space.read_with(cx, |space, _| space.layout.root().clone()), *before.root(), "nothing more");
    }

    #[gpui::test]
    fn a_reopened_shell_starts_in_its_last_folder(cx: &mut TestAppContext) {
        let folder = TempDir::new();
        let program = with_keymap(cx);
        let (space, cx) = cx.add_window_view(|window, cx| SpaceView::new(program, window, cx));
        settle(cx);
        let tab = space.update_in(cx, |space, window, cx| {
            let tab = space.layout.new_tab();
            space.open(tab, Some(folder.0.clone()), window, cx);
            space.focus_pane(window, cx);
            tab
        });
        settle(cx);
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert!(space.read_with(cx, |space, _| !space.panes.contains_key(&tab)));
        cx.simulate_keystrokes("cmd-shift-t");
        settle(cx);
        assert_eq!(focused(&space, cx), tab.0);
        let opened_in = space.read_with(cx, |space, _| space.opened_in.get(&tab).cloned());
        assert_eq!(opened_in.as_deref(), Some(folder.0.as_path()));
    }

    #[gpui::test]
    fn an_agent_in_a_hidden_tab_turns_its_tab_blue_within_a_frame(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let agents = space.read_with(cx, |space, cx| space.agents_model(cx)).unwrap();
        cx.simulate_keystrokes("ctrl-1 cmd-t cmd-t");
        settle(cx);
        let hidden = strips(&space, cx)[0][1];
        let report = |report, cx: &mut VisualTestContext| {
            agents.update(cx, |agents, cx| agents.report(&task(), PaneId(hidden), report, SystemTime::now(), cx))
        };
        report(atelier_core::agents::Report::Working, cx).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let face = |cx: &mut VisualTestContext| space.read_with(cx, |space, cx| space.face(PaneId(hidden), cx));
        assert_eq!(face(cx).and_then(|face| face.dot), Some(DotState::Thinking));
        assert!(found(cx, format!("tab-dot-{hidden}")).is_some());
        report(atelier_core::agents::Report::NeedsYou, cx).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(face(cx).and_then(|face| face.dot), Some(DotState::Waiting), "within a frame");
    }

    #[gpui::test]
    fn a_space_marked_to_arrange_opens_as_its_column_lays_it_out_nothing_closed(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        // A shell and the task file, as a space first opens; its task landed in review meanwhile.
        let mut saved = space_file::fresh();
        saved.arrange = Some(atelier_core::space::Preset::Review);
        space_file::save(&vault.0, &task(), &saved).unwrap();
        let program = with_keymap(cx);
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let load: crate::diff_pane::Load = Arc::new(|_| crate::diff_pane::Loaded {
            branch: "task/fix-auth".into(),
            base: None,
            files: Vec::new(),
            trouble: None,
            note: None,
        });
        let source = DiffSource { load, code: None, vault: vault.0.clone(), task: task() };
        let (space, cx) = cx.add_window_view(move |window, cx| {
            let opened = Opened { diff: Some(source), ..Opened::bare(loaded) };
            SpaceView::reopen(program, store, model, opened, window, cx)
        });
        settle(cx);
        let (diff, task_file, shown) =
            space.read_with(cx, |space, _| (space.diff_pane(), space.file_pane(false), space.layout.shown().len()));
        assert!(diff.is_some() && task_file.is_some(), "the diff made, the task file kept");
        assert_eq!(shown, 3, "the task file over the shell, the diff beside");
        assert!(previewing(&space, cx), "in review, the task file is read: its preview");
        assert_eq!(space.read_with(cx, |space, _| space.panes.len()), 1, "its shell kept");
        // Done: saved without it, so it is not arranged again.
        let saved = crate::test_support::until(|| {
            settle(cx);
            space_file::load(&vault.0, &task()).unwrap().unwrap().arrange.is_none()
        });
        assert!(saved, "saved as arranged, the request gone");
    }

    #[gpui::test]
    fn a_diff_pane_comes_back_with_its_space_and_twice_is_once(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        let panes = [(right, SavedPane { diff: true, ..SavedPane::default() })].into();
        space_file::save(&vault.0, &task(), &SavedSpace { layout, panes, arrange: None }).unwrap();
        let program = with_keymap(cx);
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let load: crate::diff_pane::Load = Arc::new(|_| crate::diff_pane::Loaded {
            branch: "task/fix-auth".into(),
            base: Some("main".into()),
            files: Vec::new(),
            trouble: None,
            note: None,
        });
        let source = DiffSource { load, code: None, vault: vault.0.clone(), task: task() };
        let (space, cx) = cx.add_window_view(move |window, cx| {
            let opened = Opened { diff: Some(source), ..Opened::bare(loaded) };
            SpaceView::reopen(program, store, model, opened, window, cx)
        });
        settle(cx);
        assert!(space.read_with(cx, |space, _| space.diff_pane()) == Some(right), "where it was");
        assert!(cx.debug_bounds("diff-checks").is_none(), "no checks ran: no line");
        let model = space.read_with(cx, |space, _| space.model.clone().unwrap());
        let mut checks =
            atelier_core::checks::Checks::started("review", std::time::SystemTime::now(), &["cargo test".into()]);
        checks.checks[0].state = atelier_core::checks::State::Failed;
        model.update(cx, |model, cx| model.set_checks(&task(), checks, cx));
        settle(cx);
        assert!(cx.debug_bounds("diff-checks").is_some(), "its checks, at the top");
        assert!(cx.debug_bounds("diff-check-0-failed").is_some(), "the failure in coral");
        assert!(cx.debug_bounds("diff-empty").is_some(), "nothing changed on the branch, said");
        cx.simulate_keystrokes("cmd-shift-g");
        settle(cx);
        let described = space.read_with(cx, |space, cx| space.describe(cx));
        assert_eq!(described.matches("the task's diff").count(), 1, "{described}");
    }

    #[gpui::test]
    fn a_note_with_no_agent_to_take_it_is_kept_and_said_and_escape_lets_it_go(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let root = vault.0.clone();
        let load: crate::diff_pane::Load = Arc::new(move |_| crate::diff_pane::Loaded {
            branch: "task/fix-auth".into(),
            base: Some("main".into()),
            files: vec![crate::diff_pane::Changed {
                shown: "a.rs".into(),
                worktree: root.clone(),
                path: "a.rs".into(),
                diff: atelier_core::diff::wholly_added("a.rs", "one\ntwo\n"),
                since: atelier_core::looked::Since::Never,
                folded: None,
            }],
            trouble: None,
            note: None,
        });
        let program = with_keymap(cx);
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let source = DiffSource { load, code: None, vault: vault.0.clone(), task: task() };
        let (space, cx) = cx.add_window_view(move |window, cx| {
            let opened = Opened { diff: Some(source), ..Opened::bare(loaded) };
            SpaceView::reopen(program, store, model, opened, window, cx)
        });
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).expect("a shell");
        cx.update(|window, cx| window.focus(&terminal.focus_handle(cx), cx));
        settle(cx);
        cx.simulate_keystrokes("cmd-shift-g");
        let read = crate::test_support::until(|| {
            settle(cx);
            cx.debug_bounds("diff-line-0-0-1").is_some()
        });
        assert!(read, "read, its lines drawn");
        let line = cx.debug_bounds("diff-line-0-0-1").unwrap().center();
        cx.simulate_click(line, Modifiers::default());
        cx.simulate_keystrokes("cmd-l");
        settle(cx);
        cx.simulate_input("Why?");
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(cx.debug_bounds("diff-composer").is_some(), "kept");
        assert!(cx.debug_bounds("diff-trouble").is_some(), "no agent in this space to send it to, said");
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(cx.debug_bounds("diff-composer").is_none(), "let go");
        let view = space.read_with(cx, |space, _| space.diff_view().cloned().unwrap());
        assert_eq!(view.read_with(cx, |view, _| view.composing()), None, "the selection with it");
    }

    /// A space of `/bin/cat` panes saved in `vault`, drawn, with the app's keymap bound.
    fn saved_space<'a>(
        cx: &'a mut TestAppContext,
        vault: &Path,
        fallback: &Path,
    ) -> (Entity<SpaceView>, &'a mut VisualTestContext) {
        let program = with_keymap(cx);
        let store = Store { vault: vault.to_path_buf(), task: task() };
        let loaded = space_file::load_to_reopen(vault, &task(), fallback);
        let model = model(cx, vault);
        let (space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(loaded), window, cx)
        });
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).expect("a pane");
        cx.update(|window, cx| window.focus(&terminal.focus_handle(cx), cx));
        settle(cx);
        (space, cx)
    }

    /// The vault at `vault` as the app holds it, from a window's context.
    fn model_in(cx: &mut VisualTestContext, vault: &Path) -> Entity<VaultModel> {
        let loaded = atelier_core::vault::Vault::load(vault).unwrap_or_default();
        let root = vault.to_path_buf();
        cx.update(|_, cx| cx.new(|cx| VaultModel::new(root, loaded, cx)))
    }

    /// `/bin/cat` in a pane: what is typed shows.
    fn with_cat() -> Program {
        Some(("/bin/cat".to_string(), Vec::new()))
    }

    /// The vault at `vault` as the app holds it; an empty one if it cannot be read.
    fn model(cx: &mut TestAppContext, vault: &Path) -> Entity<VaultModel> {
        let loaded = atelier_core::vault::Vault::load(vault).unwrap_or_default();
        let root = vault.to_path_buf();
        cx.new(|cx| VaultModel::new(root, loaded, cx))
    }

    const TASK: &str = "---\nstatus: todo\n---\n\n# Fix auth\n";

    #[gpui::test]
    fn an_image_a_pane_could_not_paste_is_the_space_s_to_say(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let program = Some(("/bin/sh".to_string(), vec!["-c".to_string(), "sleep 5".to_string()]));
        let (space, cx) = cx.add_window_view(|window, cx| SpaceView::new(program, window, cx));
        let said = std::rc::Rc::new(std::cell::RefCell::new(None));
        let heard = said.clone();
        cx.update(|_, cx| {
            cx.subscribe(&space, move |_, failed: &NotPasted, _| *heard.borrow_mut() = Some(failed.0.clone())).detach()
        });
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).unwrap();
        terminal.update(cx, |_, cx| cx.emit(NotPasted("disk full".into())));
        settle(cx);
        assert_eq!(said.borrow().as_deref(), Some("disk full"));
    }

    #[gpui::test]
    fn a_pane_s_bell_is_the_space_s(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let program =
            Some(("/bin/sh".to_string(), vec!["-c".to_string(), "sleep 0.2; printf '\\a'; sleep 5".to_string()]));
        let (space, cx) = cx.add_window_view(|window, cx| SpaceView::new(program, window, cx));
        let rang = std::rc::Rc::new(std::cell::Cell::new(false));
        let heard = rang.clone();
        cx.update(|_, cx| cx.subscribe(&space, move |_, _: &Rang, _| heard.set(true)).detach());
        crate::test_support::until(|| {
            settle(cx);
            rang.get()
        });
        assert!(rang.get());
    }

    #[gpui::test]
    fn a_pane_s_agent_knows_its_pane_and_goes_when_the_pane_closes(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        with_keymap(cx);
        let program = Some(("/bin/sh".to_string(), vec!["-c".into(), "echo \"pane=$ATELIER_PANE\"; exec cat".into()]));
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let agents = model.read_with(cx, |model, _| model.agents().clone());
        let (space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(loaded), window, cx)
        });
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).unwrap();
        crate::test_support::until(|| {
            settle_quick(cx);
            terminal.read_with(cx, |terminal, _| terminal.screen_text().contains("pane=0"))
        });
        assert!(terminal.read_with(cx, |terminal, _| terminal.screen_text().contains("pane=0")), "its pane's id");
        let report = |cx: &mut VisualTestContext| {
            agents.update(cx, |agents, cx| {
                agents.report(&task(), PaneId(0), atelier_core::agents::Report::Working, SystemTime::now(), cx)
            })
        };
        assert!(report(cx).is_ok(), "an open pane of the task: noted");
        settle_quick(cx);
        let shown = terminal.read_with(cx, |terminal, _| terminal.agent());
        assert_eq!(shown, Some(atelier_core::agents::Report::Working), "its header shows it");
        assert!(cx.debug_bounds("pane-agent").is_some(), "a dot in the pane's header");
        // As Claude, running a command of its own, then asking a permission.
        let said = |cx: &mut VisualTestContext, report, detail| {
            agents.update(cx, |agents, cx| {
                agents.report_with(&task(), PaneId(0), report, detail, SystemTime::now(), cx).unwrap()
            });
            settle_quick(cx);
            terminal.read_with(cx, |terminal, _| terminal.header_words())
        };
        use atelier_core::agents::{Detail, Report};
        let claude = Detail { harness: Some("claude".into()), command: Some("cargo test".into()), ..Detail::default() };
        let (name, right) = said(cx, Report::Working, claude);
        assert_eq!(name, "Claude Code");
        assert!(right.as_deref().is_some_and(|right| right.starts_with("running cargo test \u{b7} ")), "{right:?}");
        let asks = Detail { message: Some("Claude needs your permission to use Bash".into()), ..Detail::default() };
        assert_eq!(said(cx, Report::NeedsYou, asks), ("Claude Code".into(), Some("needs permission".into())));
        // Typing or choosing answers nothing; Enter answers its prompt, and it runs what it asked to.
        cx.update(|window, cx| window.focus(&terminal.focus_handle(cx), cx));
        let header = |cx: &mut VisualTestContext| terminal.read_with(cx, |terminal, _| terminal.header_words()).1;
        cx.simulate_keystrokes("x down");
        settle_quick(cx);
        assert_eq!(header(cx).as_deref(), Some("needs permission"));
        cx.simulate_keystrokes("enter");
        settle_quick(cx);
        let right = header(cx);
        assert!(right.as_deref().is_some_and(|right| right.starts_with("running cargo test")), "{right:?}");
        // Its session and how its hook says to resume it: saved with the space, for a relaunch.
        let resume = Some("claude --resume {session}".into());
        said(cx, Report::Done, Detail { session: Some("s9".into()), resume, ..Detail::default() });
        space.update(cx, |space, cx| space.save_now(cx));
        let saved = space_file::load(&vault.0, &task()).unwrap().unwrap();
        let agent = saved.panes[&PaneId(0)].agent.clone().expect("saved");
        assert_eq!((agent.harness.as_deref(), agent.resume.as_str()), (Some("claude"), "claude --resume s9"));
        cx.update(|window, cx| window.focus(&terminal.focus_handle(cx), cx));
        cx.dispatch_action(CloseTab);
        settle(cx);
        assert_eq!(agents.read_with(cx, |agents, _| agents.agents().counts()), (0, 0), "gone with its pane");
        assert!(report(cx).is_err());
    }

    #[gpui::test]
    fn an_agent_whose_program_ends_in_the_last_pane_goes_dark(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        // A space of one pane: when its program ends, the pane stays, saying how.
        space_file::save(
            &vault.0,
            &task(),
            &SavedSpace { layout: Layout::default(), panes: Default::default(), arrange: None },
        )
        .unwrap();
        with_keymap(cx);
        let program = Some(("/bin/sh".to_string(), vec!["-c".into(), "sleep 0.3".into()]));
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let agents = model.read_with(cx, |model, _| model.agents().clone());
        let (space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(loaded), window, cx)
        });
        agents.update(cx, |agents, cx| {
            agents.report(&task(), PaneId(0), atelier_core::agents::Report::Working, SystemTime::now(), cx).unwrap()
        });
        let ended = |cx: &mut VisualTestContext| {
            space.read_with(cx, |space, cx| space.focused_terminal().is_some_and(|t| t.read(cx).exited()))
        };
        crate::test_support::until(|| {
            settle_quick(cx);
            ended(cx)
        });
        assert!(ended(cx), "its program ended");
        settle_quick(cx);
        assert_eq!(panes(&space, cx).len(), 1, "the last pane stays");
        assert_eq!(agents.read_with(cx, |agents, _| agents.agents().counts()), (0, 0), "its agent ended with it");
    }

    #[gpui::test]
    fn an_agent_ends_with_the_command_it_ran_in_and_is_not_resumed(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        with_keymap(cx);
        // A shell running `pi` until it quits, then back at its prompt.
        let script = "printf '\\033]133;C;cmdline_url=pi\\007'; sleep 0.5; printf '\\033]133;D;0\\007'; sleep 30";
        let program = Some(("/bin/sh".to_string(), vec!["-c".into(), script.into()]));
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let agents = model.read_with(cx, |model, _| model.agents().clone());
        let (space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(loaded), window, cx)
        });
        // A session its hook says not how to resume: nothing kept, its pane comes back a shell.
        agents.update(cx, |agents, cx| {
            let pi = Detail { harness: Some("pi".into()), session: Some("s1".into()), ..Detail::default() };
            agents.report_with(&task(), PaneId(0), Report::Done, pi, SystemTime::now(), cx).unwrap()
        });
        settle_quick(cx);
        assert!(space.read_with(cx, |space, _| !space.agents.contains_key(&PaneId(0))), "no way back said");
        agents.update(cx, |agents, cx| {
            let pi = Detail { resume: Some("pi --session {session}".into()), ..Detail::default() };
            agents.report_with(&task(), PaneId(0), Report::Done, pi, SystemTime::now(), cx).unwrap()
        });
        settle_quick(cx);
        let kept = space.read_with(cx, |space, _| space.agents.get(&PaneId(0)).map(|agent| agent.resume.clone()));
        assert_eq!(kept.as_deref(), Some("pi --session s1"), "kept to resume, as its hook said");
        let before = panes(&space, cx).len();
        let gone = |cx: &mut VisualTestContext| {
            agents.read_with(cx, |agents, _| agents.agents().of_pane(&task(), PaneId(0)).is_none())
        };
        crate::test_support::until(|| {
            settle_quick(cx);
            gone(cx)
        });
        assert!(gone(cx), "pi quit: its agent is gone");
        assert_eq!(panes(&space, cx).len(), before, "its shell stays");
        let pi = Detail { harness: Some("pi".into()), ..Detail::default() };
        let again = agents.update(cx, |agents, cx| {
            agents.report_with(&task(), PaneId(0), Report::Working, pi, SystemTime::now(), cx)
        });
        assert!(again.is_ok(), "the next agent in that shell is heard");
        assert!(space.read_with(cx, |space, _| !space.agents.contains_key(&PaneId(0))), "nothing to resume");
    }

    #[gpui::test]
    fn an_agent_comes_back_by_its_own_resume_command_waiting_on_you(cx: &mut TestAppContext) {
        let (agent, _) = resumed(cx, false);
        assert_eq!(agent.report, atelier_core::agents::Report::Done, "back unseen: your move");
        assert!(!agent.seen);
        let typed = "CLAUDE_CONFIG_DIR=/Users/me/.claude-personal claude --resume abc123";
        assert_eq!(agent.resume_command().as_deref(), Some(typed), "kept for the next relaunch");
    }

    #[gpui::test]
    fn an_agent_whose_turn_you_had_seen_comes_back_quiet_and_stays_so(cx: &mut TestAppContext) {
        let (agent, kept) = resumed(cx, true);
        assert_eq!((agent.report, agent.lit()), (atelier_core::agents::Report::Done, None));
        assert!(kept.is_some_and(|kept| kept.seen), "saved seen again");
    }

    /// A space reopened with an agent to resume, its last turn seen or not: the agent as it comes
    /// back, and the session the space keeps for it.
    fn resumed(cx: &mut TestAppContext, seen: bool) -> (atelier_core::agents::Agent, Option<AgentSession>) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let agent = AgentSession {
            harness: Some("claude".into()),
            resume: "CLAUDE_CONFIG_DIR=/Users/me/.claude-personal claude --resume abc123".into(),
            seen,
        };
        let pane = SavedPane { agent: Some(agent), ..SavedPane::default() };
        let saved = SavedSpace { layout: Layout::default(), panes: [(PaneId(0), pane)].into(), arrange: None };
        space_file::save(&vault.0, &task(), &saved).unwrap();
        let program = with_keymap(cx);
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let agents = model.read_with(cx, |model, _| model.agents().clone());
        let (space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(loaded), window, cx)
        });
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).unwrap();
        let typed = "CLAUDE_CONFIG_DIR=/Users/me/.claude-personal claude --resume abc123";
        crate::test_support::until(|| {
            settle_quick(cx);
            terminal.read_with(cx, |terminal, _| terminal.screen_text().contains(typed))
        });
        // `cat` shows what was typed into it, as a shell would run it.
        assert!(terminal.read_with(cx, |terminal, _| terminal.screen_text().contains(typed)));
        settle_quick(cx);
        let agent = agents.read_with(cx, |agents, _| agents.agents().of_pane(&task(), PaneId(0)).cloned()).unwrap();
        (agent, space.read_with(cx, |space, _| space.agents.get(&PaneId(0)).cloned()))
    }

    #[gpui::test]
    fn a_command_running_in_a_pane_reaches_its_task(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        with_keymap(cx);
        let script = "printf '\\033]133;C;cmdline_url=cargo%%20test\\007'; sleep 5";
        let program = Some(("/bin/sh".to_string(), vec!["-c".into(), script.into()]));
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let agents = model.read_with(cx, |model, _| model.agents().clone());
        let (_space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(loaded), window, cx)
        });
        let line = |cx: &mut VisualTestContext| {
            agents.read_with(cx, |agents, _| agents.agents().running(&task()).and_then(|running| running.line.clone()))
        };
        crate::test_support::until(|| {
            settle_quick(cx);
            line(cx).is_some()
        });
        assert_eq!(line(cx).as_deref(), Some("cargo test"), "its task knows what runs");
    }

    #[gpui::test]
    fn a_command_running_in_a_hidden_tab_reaches_its_task(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        // The shell's tab behind the task file's, never drawn.
        let mut layout = Layout::default();
        let file = layout.new_tab();
        let panes = [(file, SavedPane { task_file: true, ..SavedPane::default() })].into();
        space_file::save(&vault.0, &task(), &SavedSpace { layout, panes, arrange: None }).unwrap();
        with_keymap(cx);
        let script = "printf '\\033]133;C;cmdline_url=cargo%%20test\\007'; sleep 5";
        let program = Some(("/bin/sh".to_string(), vec!["-c".into(), script.into()]));
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let agents = model.read_with(cx, |model, _| model.agents().clone());
        let (space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(loaded), window, cx)
        });
        assert_eq!(space.read_with(cx, |space, _| space.layout.shown()), [file], "the shell is hidden");
        let line = |cx: &mut VisualTestContext| {
            agents.read_with(cx, |agents, _| agents.agents().running(&task()).and_then(|running| running.line.clone()))
        };
        crate::test_support::until(|| {
            settle_quick(cx);
            line(cx).is_some()
        });
        assert_eq!(line(cx).as_deref(), Some("cargo test"), "drawn or not, its task knows what runs");
    }

    #[gpui::test]
    fn a_task_s_first_space_is_a_shell_and_its_file(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        assert_eq!(panes(&space, cx).len(), 2);
        let file = space.read_with(cx, |space, _| space.task_file().cloned()).expect("the task file");
        assert!(until_text(&file, cx, TASK), "showing the task");
        let right = cx.debug_bounds("pane-1").expect("the right pane");
        let file_bounds = cx.debug_bounds("task-file").expect("the task file pane");
        assert_eq!(file_bounds.origin.x, right.origin.x, "on the right");
    }

    #[gpui::test]
    fn the_toggle_closes_the_task_file_and_brings_it_back(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        space.update_in(cx, |space, window, cx| space.toggle_task_file(window, cx));
        settle(cx);
        assert!(space.read_with(cx, |space, _| space.task_file().is_none()));
        assert_eq!(panes(&space, cx).len(), 1);
        space.update_in(cx, |space, window, cx| space.toggle_task_file(window, cx));
        settle(cx);
        assert!(space.read_with(cx, |space, _| space.task_file().is_some()));
        assert_eq!(panes(&space, cx).len(), 2, "beside the focused pane");
    }

    #[gpui::test]
    fn closing_the_task_file_saves_it_first(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let file = space.read_with(cx, |space, _| space.task_file().cloned()).expect("the task file");
        assert!(until_text(&file, cx, TASK));
        let editor = file.read_with(cx, |file, _| file.editor().clone());
        editor.update_in(cx, |editor, window, cx| {
            let end = editor.value().len();
            editor.set_selected_range(end..end, cx);
            editor.insert("Typed, then closed.\n", window, cx);
        });
        // An agent holds the file's lock (until told, or a while): closing must not wait for it.
        let path = vault.0.join("boards/b/fix-auth.md");
        let lock = atelier_core::fs::lock(&path).unwrap();
        let hold = Duration::from_secs(5);
        let (let_go, told) = std::sync::mpsc::channel::<()>();
        let release = std::thread::spawn(move || {
            let _ = told.recv_timeout(hold);
            drop(lock);
        });
        let start = std::time::Instant::now();
        space.update_in(cx, |space, window, cx| space.toggle_task_file(window, cx));
        assert!(start.elapsed() < hold, "closed with the lock held: {:?}", start.elapsed());
        let_go.send(()).unwrap();
        release.join().unwrap();
        let saved = || std::fs::read_to_string(&path).unwrap().ends_with("Typed, then closed.\n");
        crate::test_support::until(|| {
            cx.run_until_parked();
            saved()
        });
        assert!(saved(), "saved once the lock was free");
    }

    /// Waits until the reader shows `expected`.
    fn until_read(space: &Entity<SpaceView>, cx: &mut VisualTestContext, expected: &str) -> bool {
        crate::test_support::until(|| {
            settle_quick(cx);
            // Any of the space's files reading it.
            space.read_with(cx, |space, cx| {
                space.readers().any(|(_, reader)| reader.read(cx).editor().read(cx).value() == expected)
            })
        })
    }

    fn numbered(lines: usize) -> String {
        (1..=lines).map(|n| format!("line {n}\n")).collect()
    }

    #[gpui::test]
    fn a_file_opens_in_the_reader_beside_its_pane_at_its_line(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        vault.write("work/notes.txt", &numbered(300));
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let path = vault.0.join("work/notes.txt");
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path.clone(), Some(120), None, window, cx));
        assert!(until_read(&space, cx, &numbered(300)));
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        let tab = space.read_with(cx, |space, _| space.readers().next().map(|(tab, _)| tab)).unwrap();
        let file = space.read_with(cx, |space, _| space.file_pane(false)).unwrap();
        assert_eq!(strips(&space, cx), [vec![0], vec![file.0, tab.0]], "a tab of the pane beside");
        let line = reader.read_with(cx, |reader, cx| reader.editor().read(cx).cursor_position().line);
        assert_eq!(line, 119, "at line 120");
        let focused = cx.update(|window, cx| reader.focus_handle(cx).is_focused(window));
        assert!(focused, "it takes the keyboard: ⌘W closes it");
        let (shell, read) = (cx.debug_bounds("pane-0").unwrap(), cx.debug_bounds("file-reader").unwrap());
        assert!(shell.right() <= read.left(), "beside the shell it was opened from");
    }

    #[gpui::test]
    fn a_file_clicked_in_the_only_pane_opens_in_a_pane_beside(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        vault.write("work/a.txt", "a\n");
        let (space, cx) = space(cx);
        let path = vault.0.join("work/a.txt");
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path, None, None, window, cx));
        assert!(until_read(&space, cx, "a\n"));
        let tab = focused(&space, cx);
        assert_eq!(strips(&space, cx), [vec![0], vec![tab]]);
    }

    #[gpui::test]
    fn files_open_as_tabs_beside_and_one_open_already_is_gone_to(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        vault.write("work/a.txt", "a\n");
        vault.write("work/b.txt", "b\n");
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let (a, b) = (vault.0.join("work/a.txt"), vault.0.join("work/b.txt"));
        let open = |path: &PathBuf, space: &Entity<SpaceView>, cx: &mut VisualTestContext| {
            let path = path.clone();
            space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path, Some(1), None, window, cx));
        };
        open(&a, &space, cx);
        assert!(until_read(&space, cx, "a\n"));
        let tab_a = focused(&space, cx);
        open(&b, &space, cx);
        assert!(until_read(&space, cx, "b\n"));
        let tab_b = focused(&space, cx);
        let file = space.read_with(cx, |space, _| space.file_pane(false)).unwrap().0;
        assert_eq!(strips(&space, cx), [vec![0], vec![file, tab_a, tab_b]], "a tab each");
        open(&a, &space, cx);
        settle(cx);
        assert_eq!(strips(&space, cx), [vec![0], vec![file, tab_a, tab_b]], "no second tab of a");
        assert_eq!(focused(&space, cx), tab_a);
        space.update(cx, |space, cx| space.save_now(cx));
        let saved = space_file::load(&vault.0, &task()).unwrap().unwrap();
        let files: Vec<_> = [tab_a, tab_b].iter().map(|tab| saved.panes[&PaneId(*tab)].file.clone()).collect();
        assert_eq!(files, [Some(a), Some(b)], "each remembered");
        cx.dispatch_action(CloseTab);
        settle(cx);
        assert_eq!(strips(&space, cx), [vec![0], vec![file, tab_b]]);
    }

    /// A space of one shell with `name` open in a tab beside it, holding `text`, the file focused.
    fn a_file_open<'a>(
        cx: &'a mut TestAppContext,
        vault: &TempDir,
        name: &str,
        text: &str,
    ) -> (Entity<SpaceView>, Entity<ReaderView>, PathBuf, &'a mut VisualTestContext) {
        vault.write(&format!("work/{name}"), text);
        let path = vault.0.join(format!("work/{name}"));
        let (space, cx) = space(cx);
        let opened = path.clone();
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), opened, None, None, window, cx));
        assert!(until_read(&space, cx, text));
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        (space, reader, path, cx)
    }

    #[gpui::test]
    fn a_file_opened_for_an_agent_opens_beside_it_and_leaves_the_keyboard_where_it_was(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        vault.write("docs/plan.md", "# Plan\n\none\ntwo\n");
        let path = vault.0.join("docs/plan.md");
        let (space, cx) = space(cx);
        let opened =
            space.update_in(cx, |space, window, cx| space.open_for(Some(PaneId(0)), path.clone(), Some(3), window, cx));
        assert!(matches!(&opened, Ok(Reply::Said { text }) if text.contains("plan.md")), "{opened:?}");
        settle(cx);
        assert!(space.read_with(cx, |space, cx| space.has_file_open(&path, cx)), "in a tab");
        assert_eq!(focused(&space, cx), 0, "the keyboard where it was: the agent's pane");
        let missing = space.update_in(cx, |space, window, cx| {
            space.open_for(Some(PaneId(0)), vault.0.join("nope.md"), None, window, cx)
        });
        assert!(missing.is_err_and(|refusal| refusal.message.contains("no file")));
    }

    #[gpui::test]
    fn a_space_not_shown_never_takes_the_keyboard(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-d");
        settle(cx);
        assert_eq!(focused(&space, cx), 1);
        // Another place shown, the keyboard there; an agent closes the space's focused pane.
        space.update(cx, |space, _| space.set_shown(false));
        let elsewhere = cx.update(|window, cx| {
            let handle = cx.focus_handle();
            window.focus(&handle, cx);
            handle
        });
        let closed = space.update_in(cx, |space, window, cx| space.close_pane_for(None, PaneId(1), window, cx));
        assert!(closed.is_ok());
        settle(cx);
        assert_eq!(cx.update(|window, cx| window.focused(cx)), Some(elsewhere), "the keyboard stays");
        assert_eq!(focused(&space, cx), 0, "its own focus moves on, for when it is shown");
    }

    #[gpui::test]
    fn a_closed_file_tab_lets_go_of_its_reader_and_its_watcher(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, reader, _path, cx) = a_file_open(cx, &vault, "plan.md", "# Plan\n");
        let weak = reader.downgrade();
        drop(reader);
        let file = space.read_with(cx, |space, _| space.file_pane(true)).unwrap();
        space.update_in(cx, |space, window, cx| space.close_by_you(file, window, cx));
        settle(cx);
        assert!(weak.upgrade().is_none(), "the reader, and the watcher it holds, gone");
    }

    #[gpui::test]
    fn a_link_command_clicked_in_a_file_opens_beside_it(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        vault.write("docs/plan.md", "# Plan\n");
        let (space, reader, _path, cx) = a_file_open(cx, &vault, "notes.md", "see docs/plan.md\n");
        let plan = vault.0.join("docs/plan.md");
        reader.update(cx, |_, cx| cx.emit(OpenFile { path: plan.clone(), line: None, column: None }));
        settle(cx);
        assert!(space.read_with(cx, |space, cx| space.has_file_open(&plan, cx)), "in a tab beside");
    }

    #[gpui::test]
    fn a_file_going_while_its_text_has_the_keyboard_leaves_its_keys_working(cx: &mut TestAppContext) {
        // Found with ⌘↑ (9 December 2026): its editor no longer drawn, the keyboard pointed at it.
        let vault = TempDir::new();
        let (space, _reader, path, cx) = a_file_open(cx, &vault, "plan.md", "# Plan\n");
        let file = space.read_with(cx, |space, _| space.file_pane(true)).unwrap();
        let pane = found(cx, format!("pane-{}", file.0)).unwrap();
        cx.simulate_click(pane.center(), Modifiers::default());
        settle(cx);
        crate::test_support::remove(&path);
        assert!(crate::test_support::until(|| {
            settle_quick(cx);
            found(cx, "reader-said".to_string()).is_some()
        }));
        // No click: ⌘W reaches the space as before.
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert!(space.read_with(cx, |space, _| space.file_pane(true).is_none()), "closed");
    }

    #[gpui::test]
    fn a_file_gone_from_disk_is_closed_as_any_tab(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, _reader, path, cx) = a_file_open(cx, &vault, "plan.md", "# Plan\n");
        let file = space.read_with(cx, |space, _| space.file_pane(true)).unwrap();
        crate::test_support::remove(&path);
        // Its reader says it is gone: no text to type in.
        assert!(crate::test_support::until(|| {
            settle_quick(cx);
            found(cx, "reader-said".to_string()).is_some()
        }));
        // Clicked, it has the keyboard; ⌘W closes it.
        let pane = found(cx, format!("pane-{}", file.0)).unwrap();
        cx.simulate_click(pane.center(), Modifiers::default());
        settle(cx);
        assert_eq!(focused(&space, cx), file.0, "the click gives it the keyboard");
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert!(space.read_with(cx, |space, _| space.file_pane(true).is_none()), "closed");
    }

    #[gpui::test]
    fn a_file_whose_folder_is_gone_is_closed_as_any_tab(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let path = vault.0.join("gone/docs/content-plan.md");
        let (space, cx) = space(cx);
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path, None, None, window, cx));
        assert!(
            crate::test_support::until(|| {
                settle_quick(cx);
                found(cx, "not-following".to_string()).is_some()
            }),
            "said as in the screenshot"
        );
        let file = space.read_with(cx, |space, _| space.file_pane(true)).unwrap();
        let pane = found(cx, format!("pane-{}", file.0)).unwrap();
        cx.simulate_click(pane.center(), Modifiers::default());
        settle(cx);
        // The keyboard on something drawn: in the window, where the space is not its root, keys
        // reach the space only from there.
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        let drawn = cx.update(|window, cx| reader.read(cx).focus_handle(cx).contains_focused(window, cx));
        assert!(drawn, "its keyboard on what it draws, not on its editor, which it does not");
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert!(space.read_with(cx, |space, _| space.file_pane(true).is_none()), "closed");
    }

    #[gpui::test]
    fn a_file_s_tab_in_a_strip_right_clicked_offers_to_show_it_in_finder(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, _reader, _path, cx) = a_file_open(cx, &vault, "drag.rs", "fn drag() {}\n");
        vault.write("work/plan.md", "# Plan\n");
        let second = vault.0.join("work/plan.md");
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), second.clone(), None, None, window, cx));
        settle(cx);
        let tabs = space.read_with(cx, |space, _| space.readers().map(|(tab, _)| tab).collect::<Vec<_>>());
        assert_eq!(tabs.len(), 2);
        assert!(found(cx, "tab-strip".to_string()).is_some(), "two files in one pane: its strip");
        let tab = found(cx, format!("tab-{}", tabs[0].0)).expect("a file's tab in the strip");
        cx.simulate_mouse_down(tab.center(), MouseButton::Right, Modifiers::default());
        settle(cx);
        assert!(found(cx, "tab-menu".to_string()).is_some(), "its menu");
        assert!(found(cx, "tab-show".to_string()).is_some());
    }

    #[gpui::test]
    fn a_file_s_tab_right_clicked_offers_to_show_it_in_finder(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, _reader, _path, cx) = a_file_open(cx, &vault, "drag.rs", "fn drag() {}\n");
        settle(cx);
        let file = space.read_with(cx, |space, _| space.file_pane(true)).unwrap();
        let top = |cx: &mut VisualTestContext, pane: PaneId| {
            let bounds = found(cx, format!("pane-{}", pane.0)).unwrap();
            point(bounds.origin.x + px(20.), bounds.origin.y + px(10.))
        };
        let at = top(cx, file);
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        settle(cx);
        assert!(found(cx, "tab-menu".to_string()).is_some(), "its menu, at the pointer");
        assert!(found(cx, "tab-show".to_string()).is_some(), "Show in Finder");
        cx.simulate_mouse_down(point(px(1.), px(1.)), MouseButton::Left, Modifiers::default());
        settle(cx);
        assert!(found(cx, "tab-menu".to_string()).is_none(), "a click elsewhere closes it");
        // A terminal's tab: no file to show.
        let at = top(cx, PaneId(0));
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        settle(cx);
        assert!(found(cx, "tab-menu".to_string()).is_none());
    }

    fn unsaved(space: &Entity<SpaceView>, cx: &mut VisualTestContext) -> bool {
        let tab = PaneId(focused(space, cx));
        space.read_with(cx, |space, cx| space.face(tab, cx)).unwrap().unsaved
    }

    #[gpui::test]
    fn a_file_is_edited_in_its_tab_and_command_s_saves_it(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, reader, path, cx) = a_file_open(cx, &vault, "drag.rs", "fn drag() {}\n");
        assert!(!unsaved(&space, cx));
        cx.simulate_input("// ");
        settle(cx);
        assert!(unsaved(&space, cx), "an asterisk, nothing louder");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fn drag() {}\n", "not written until you say");
        cx.simulate_keystrokes("cmd-s");
        let saved = crate::test_support::until(|| {
            settle_quick(cx);
            std::fs::read_to_string(&path).unwrap() == "// fn drag() {}\n"
        });
        assert!(saved);
        settle(cx);
        assert!(!unsaved(&space, cx));
        // Saved, it follows the disk again.
        crate::test_support::write(&path, "fn dragged() {}\n");
        assert!(until_read(&space, cx, "fn dragged() {}\n"));
        assert!(reader.read_with(cx, |reader, _| reader.clash().is_none()));
    }

    /// A reader of `path` opened afresh, as at the next launch, once it has read its file.
    fn reopened(path: &std::path::Path, cx: &mut VisualTestContext) -> Entity<ReaderView> {
        let reader = cx
            .update(|window, cx| cx.new(|cx| ReaderView::new(path.to_path_buf(), "f".into(), None, None, window, cx)));
        assert!(crate::test_support::until(|| {
            settle_quick(cx);
            reader.read_with(cx, |reader, _| reader.content().is_some())
        }));
        reader
    }

    /// Quitting, as far as the reader goes: what it keeps, kept.
    fn quit(reader: &Entity<ReaderView>, drafts: &TempDir, cx: &mut VisualTestContext) {
        reader.update(cx, |reader, cx| reader.keep_at_quit(cx)).detach();
        assert!(
            crate::test_support::until(|| {
                settle_quick(cx);
                std::fs::read_dir(&drafts.0).is_ok_and(|mut kept| kept.next().is_some())
            }),
            "kept as a draft"
        );
    }

    #[gpui::test]
    fn an_edit_not_saved_when_atelier_quits_comes_back_when_its_file_opens_again(cx: &mut TestAppContext) {
        let (vault, drafts) = (TempDir::new(), TempDir::new());
        cx.update(|cx| cx.set_global(crate::reader::DraftsDir(drafts.0.clone())));
        let (_space, reader, path, cx) = a_file_open(cx, &vault, "drag.rs", "fn drag() {}\n");
        cx.simulate_input("// ");
        settle(cx);
        quit(&reader, &drafts, cx);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fn drag() {}\n", "never written behind your back");
        let again = reopened(&path, cx);
        let (text, unsaved, clash) = again.read_with(cx, |reader, cx| {
            (reader.editor().read(cx).value().to_string(), reader.unsaved(), reader.clash().is_some())
        });
        assert_eq!((text.as_str(), unsaved, clash), ("// fn drag() {}\n", true, false), "yours, not saved yet");
        // Kept again, then the file changed meanwhile (an agent): back, and the change said.
        quit(&again, &drafts, cx);
        crate::test_support::write(&path, "fn dragged() {}\n");
        let third = reopened(&path, cx);
        let (text, clash) =
            third.read_with(cx, |reader, cx| (reader.editor().read(cx).value().to_string(), reader.clash().is_some()));
        assert_eq!((text.as_str(), clash), ("// fn drag() {}\n", true), "your text, and the change on disk said");
        // Kept again, and the same change saved elsewhere meanwhile: nothing left unsaved.
        quit(&third, &drafts, cx);
        crate::test_support::write(&path, "// fn drag() {}\n");
        let fourth = reopened(&path, cx);
        let (unsaved, clash) = fourth.read_with(cx, |reader, _| (reader.unsaved(), reader.clash().is_some()));
        assert_eq!((unsaved, clash), (false, false), "the file says it already");
    }

    #[gpui::test]
    fn an_agent_s_write_under_your_edit_is_said_and_written_over_only_when_you_say(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, reader, path, cx) = a_file_open(cx, &vault, "a.txt", "a\n");
        cx.simulate_input("mine ");
        settle(cx);
        crate::test_support::write(&path, "theirs\n");
        let said = crate::test_support::until(|| {
            settle_quick(cx);
            reader.read_with(cx, |reader, _| reader.clash().is_some())
        });
        assert!(said, "changed on disk, in coral");
        assert!(cx.debug_bounds("file-clash").is_some());
        let text = reader.read_with(cx, |reader, cx| reader.editor().read(cx).value().to_string());
        assert_eq!(text, "mine a\n", "your edit stays");
        cx.simulate_keystrokes("cmd-s");
        let written = crate::test_support::until(|| {
            settle_quick(cx);
            std::fs::read_to_string(&path).unwrap() == "mine a\n"
        });
        assert!(written, "⌘S, with the clash said, writes over it");
        settle(cx);
        assert!(!unsaved(&space, cx));
    }

    #[gpui::test]
    fn a_write_racing_an_agent_s_is_refused_and_the_second_command_s_writes(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (_space, reader, path, cx) = a_file_open(cx, &vault, "a.txt", "a\n");
        cx.simulate_input("mine ");
        settle(cx);
        // Written behind the reader's back, unseen yet: as if its watcher had not told it.
        reader.update(cx, |reader, _| reader.stop_following());
        crate::test_support::write(&path, "theirs\n");
        cx.simulate_keystrokes("cmd-s");
        let refused = crate::test_support::until(|| {
            settle_quick(cx);
            reader.read_with(cx, |reader, _| reader.clash().is_some())
        });
        assert!(refused);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs\n", "never written over unasked");
        cx.simulate_keystrokes("cmd-s");
        let written = crate::test_support::until(|| {
            settle_quick(cx);
            std::fs::read_to_string(&path).unwrap() == "mine a\n"
        });
        assert!(written);
    }

    #[gpui::test]
    fn command_w_on_unsaved_changes_says_so_and_closes_on_the_second(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, _reader, path, cx) = a_file_open(cx, &vault, "a.txt", "a\n");
        let tab = focused(&space, cx);
        cx.simulate_input("x");
        settle(cx);
        let agent = space.update_in(cx, |space, window, cx| space.close_pane_for(None, PaneId(tab), window, cx));
        assert!(agent.is_err(), "an agent never closes your unsaved changes");
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert!(strips(&space, cx).concat().contains(&tab), "still open");
        assert!(cx.debug_bounds("unsaved-warning").is_some());
        cx.simulate_keystrokes("cmd-w");
        settle(cx);
        assert!(!strips(&space, cx).concat().contains(&tab), "closed without saving");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a\n");
    }

    #[gpui::test]
    fn command_o_opens_the_file_chosen_in_a_tab(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        vault.write("work/a.txt", "a\n");
        let (space, cx) = space(cx);
        cx.simulate_keystrokes("cmd-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| None);
        settle(cx);
        assert_eq!(strips(&space, cx), [vec![0]], "nothing chosen, nothing opened");
        cx.simulate_keystrokes("cmd-o");
        let path = vault.0.join("work/a.txt");
        let chosen = path.clone();
        cx.simulate_path_prompt_response(move |options| {
            assert!(options.files && !options.directories && !options.multiple);
            Some(vec![chosen])
        });
        assert!(until_read(&space, cx, "a\n"));
        let tab = focused(&space, cx);
        assert_eq!(strips(&space, cx), [vec![0, tab]], "a tab of the focused pane");
    }

    #[gpui::test]
    fn a_tab_s_copied_selection_is_said_at_the_right_of_its_strip(cx: &mut TestAppContext) {
        let (space, cx) = space(cx);
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).unwrap();
        cx.simulate_input("copy this");
        crate::test_support::until(|| {
            settle_quick(cx);
            screen_of(&terminal, cx).contains("copy this")
        });
        // A second tab, then the first shown again: two tabs, a strip.
        cx.simulate_keystrokes("cmd-t");
        settle(cx);
        cx.simulate_keystrokes("ctrl-1");
        settle(cx);
        assert!(found(cx, "tab-strip".to_string()).is_some());
        let (from, to) = terminal.read_with(cx, |terminal, _| (terminal.cell_point(0, 0), terminal.cell_point(0, 3)));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(to.x + px(5.), to.y), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(point(to.x + px(5.), to.y), MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(found(cx, "pane-copied".to_string()).is_some(), "said at the right of the strip");
    }

    #[gpui::test]
    fn command_clicking_a_compiler_s_place_opens_it_at_its_line(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        dir.write("src/main.rs", &numbered(5));
        let script = format!("cd '{}' && printf '  --> src/main.rs:3:5' && exec cat", dir.0.display());
        let program = with_keymap(cx).map(|_| ("/bin/sh".to_string(), vec!["-c".to_string(), script]));
        let (space, cx) = cx.add_window_view(|window, cx| SpaceView::new(program, window, cx));
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).unwrap();
        crate::test_support::until(|| {
            settle_quick(cx);
            terminal.read_with(cx, |terminal, _| terminal.screen_text().contains("main.rs:3:5"))
        });
        let over = terminal.read_with(cx, |terminal, _| terminal.cell_point(0, 10));
        cx.simulate_modifiers_change(gpui::Modifiers::command());
        cx.simulate_mouse_move(over, None, gpui::Modifiers::command());
        crate::test_support::until(|| {
            settle_quick(cx);
            !terminal.read_with(cx, |terminal, _| terminal.link_spans()).is_empty()
        });
        cx.simulate_click(over, gpui::Modifiers::command());
        assert!(until_read(&space, cx, &numbered(5)), "the file, in the reader");
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        let at = reader.read_with(cx, |reader, cx| reader.editor().read(cx).cursor_position());
        assert_eq!((at.line, at.character), (2, 4), "at 3:5");
    }

    #[gpui::test]
    fn command_clicking_a_task_s_id_in_a_pane_asks_for_its_space(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK), ("boards/b/export-md.md", "# Export\n")]);
        let script = "printf 'next: b/export-md, then staff'; exec cat";
        let program = with_keymap(cx).map(|_| ("/bin/sh".to_string(), vec!["-c".to_string(), script.to_string()]));
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let (space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(loaded), window, cx)
        });
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = asked.clone();
        cx.update(|_, cx| {
            cx.subscribe(&space, move |_, open: &crate::board::OpenTask, _| heard.borrow_mut().push(open.0.to_string()))
                .detach()
        });
        let terminal = space.read_with(cx, |space, _| space.focused_terminal().cloned()).unwrap();
        crate::test_support::until(|| {
            settle_quick(cx);
            terminal.read_with(cx, |terminal, _| terminal.screen_text().contains("staff"))
        });
        let over = terminal.read_with(cx, |terminal, _| terminal.cell_point(0, 9));
        cx.simulate_modifiers_change(gpui::Modifiers::command());
        cx.simulate_mouse_move(over, None, gpui::Modifiers::command());
        crate::test_support::until(|| {
            settle_quick(cx);
            !terminal.read_with(cx, |terminal, _| terminal.link_spans()).is_empty()
        });
        assert_eq!(
            terminal.read_with(cx, |terminal, _| terminal.link_spans()),
            [(0, 6..17)],
            "`b/export-md`, its comma out"
        );
        cx.simulate_click(over, gpui::Modifiers::command());
        settle_quick(cx);
        assert_eq!(*asked.borrow(), ["export-md"]);
    }

    #[gpui::test]
    fn a_file_that_is_not_text_is_said_with_finder_offered(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        std::fs::create_dir_all(vault.0.join("work")).unwrap();
        std::fs::write(vault.0.join("work/logo.bin"), b"\0\x01\x02 a binary").unwrap();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let path = vault.0.join("work/logo.bin");
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path, None, None, window, cx));
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        crate::test_support::until(|| {
            settle_quick(cx);
            reader.read_with(cx, |reader, _| reader.content().is_some())
        });
        assert_eq!(reader.read_with(cx, |reader, _| reader.content().cloned()), Some(crate::reader::Content::NotText));
        assert!(cx.debug_bounds("reader-said").is_some() && cx.debug_bounds("show-in-finder").is_some());
    }

    /// A 40 x 20 PNG and a 20 x 40 one, as base64.
    const WIDE: &str = "iVBORw0KGgoAAAANSUhEUgAAACgAAAAUCAYAAAD/Rn+7AAAAM0lEQVR4nO3OMQ0AAAjAMOQgEYm4AhVkHDv6N7pyPgs6YNAgHTBokA4YNEgHDBqkAwavLRbbgkpofaoYAAAAAElFTkSuQmCC";
    const TALL: &str = "iVBORw0KGgoAAAANSUhEUgAAABQAAAAoCAYAAAD+MdrbAAAAKUlEQVR4nO3MMQEAAAQAMHFEFFErQnDu2LvI6vkUQqFQKBQKhUKhUHizRdiCSsPcRSUAAAAASUVORK5CYII=";

    fn png(base64: &str) -> Vec<u8> {
        atelier_terminal::graphics::base64(base64.as_bytes()).unwrap()
    }

    #[gpui::test]
    fn an_image_file_shows_at_its_size_on_this_screen_and_follows_its_file(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        std::fs::create_dir_all(vault.0.join("work")).unwrap();
        let path = vault.0.join("work/shot.png");
        std::fs::write(&path, png(WIDE)).unwrap();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path.clone(), None, None, window, cx));
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        let drawn = |cx: &mut VisualTestContext| {
            (0..300).find_map(|_| {
                settle_quick(cx);
                reader.read_with(cx, |reader, _| reader.image_drawn())
            })
        };
        let scale = cx.update(|window, _| window.scale_factor());
        let wide = drawn(cx).expect("drawn");
        let body = cx.debug_bounds("reader-image").expect("in the reader's body");
        assert_eq!(
            wide.origin,
            body.origin + point(px(crate::theme::space::S16), px(crate::theme::space::S16)),
            "top-left, the reader's padding"
        );
        assert_eq!(
            (wide.size.width, wide.size.height),
            (px(40.0 / scale), px(20.0 / scale)),
            "its size on this screen"
        );
        assert!(cx.debug_bounds("reader-said").is_none());
        // An agent takes the screenshot again: the tab follows.
        crate::test_support::write(&path, png(TALL));
        let followed = crate::test_support::until(|| {
            settle_quick(cx);
            reader
                .read_with(cx, |reader, _| reader.image_drawn())
                .is_some_and(|tall| tall.size.height > wide.size.height)
        });
        assert!(followed, "the new picture, once decoded");
    }

    #[gpui::test]
    fn an_image_that_cannot_be_decoded_is_said_with_finder_offered(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        std::fs::create_dir_all(vault.0.join("work")).unwrap();
        std::fs::write(vault.0.join("work/cut.png"), b"\x89PNG\r\n\x1a\n\0\0\0").unwrap();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let path = vault.0.join("work/cut.png");
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path, None, None, window, cx));
        let said = crate::test_support::until(|| {
            settle_quick(cx);
            cx.debug_bounds("reader-said").is_some()
        });
        assert!(said && cx.debug_bounds("show-in-finder").is_some());
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        let read_as = reader.read_with(cx, |reader, _| reader.content().cloned());
        assert!(matches!(read_as, Some(crate::reader::Content::Image(_, gpui::ImageFormat::Png))), "{read_as:?}");
    }

    #[gpui::test]
    fn an_agent_s_edit_leaves_you_where_you_were(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        vault.write("work/notes.txt", &numbered(300));
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let path = vault.0.join("work/notes.txt");
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path.clone(), Some(120), None, window, cx));
        assert!(until_read(&space, cx, &numbered(300)));
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        let place = |cx: &mut VisualTestContext| {
            reader.read_with(cx, |reader, cx| {
                let editor = reader.editor().read(cx);
                (editor.cursor_position().line, editor.scroll_offset().y)
            })
        };
        let before = place(cx);
        crate::test_support::write(&path, numbered(301));
        assert!(until_read(&space, cx, &numbered(301)));
        assert_eq!(place(cx), before, "the same line, the same scroll");
        assert!(before.1 < px(0.), "scrolled to line 120 in the first place");
    }

    #[gpui::test]
    fn a_reader_that_cannot_follow_its_file_says_so(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let path = vault.0.join("gone/away.txt");
        space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path, None, None, window, cx));
        settle(cx);
        let reader = space.read_with(cx, |space, _| space.reader().cloned()).unwrap();
        assert_eq!(reader.read_with(cx, |reader, _| reader.content().cloned()), Some(crate::reader::Content::Gone));
        assert!(cx.debug_bounds("not-following").is_some(), "the header says it does not follow changes");
    }

    #[gpui::test]
    fn the_reader_follows_the_file_and_comes_back_with_its_space(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        vault.write("work/live.txt", "before\n");
        let path = vault.0.join("work/live.txt");
        {
            let (space, cx) = saved_space(cx, &vault.0, &vault.0);
            space.update_in(cx, |space, window, cx| space.open_file(PaneId(0), path.clone(), None, None, window, cx));
            assert!(until_read(&space, cx, "before\n"));
            crate::test_support::write(&path, "after, by an agent\n");
            assert!(until_read(&space, cx, "after, by an agent\n"), "it follows the file");
            space.update(cx, |space, cx| space.save_now(cx));
        }
        let saved = space_file::load(&vault.0, &task()).unwrap().unwrap();
        assert!(saved.panes.values().any(|pane| pane.file.as_deref() == Some(path.as_path())), "remembered");
    }

    fn until_text(file: &Entity<TaskFileView>, cx: &mut VisualTestContext, expected: &str) -> bool {
        crate::test_support::until(|| {
            cx.run_until_parked();
            file.read_with(cx, |file, cx| file.editor().read(cx).value().to_string()) == expected
        })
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
        panes.insert(
            PaneId(0),
            SavedPane {
                cwd: Some("/gone/away".into()),
                agent: None,
                task_file: false,
                file: None,
                diff: false,
                preview: false,
            },
        );
        panes.insert(
            right,
            SavedPane {
                cwd: Some(api.clone()),
                agent: None,
                task_file: false,
                file: None,
                diff: false,
                preview: false,
            },
        );
        let saved = SavedSpace { layout: layout.clone(), panes, arrange: None };
        space_file::save(&vault.0, &task(), &saved).unwrap();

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
        assert_eq!(space.read_with(cx, |space, cx| space.trouble(cx)), None);
    }

    #[gpui::test]
    fn changes_are_saved_once_they_settle(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        let file = space_file::path(&vault.0, &task());
        after(2_000, cx);
        assert!(!file.exists(), "nothing changed, nothing written");
        cx.dispatch_action(SplitRight);
        after(300, cx);
        cx.dispatch_action(EvenOut);
        cx.dispatch_action(ResizeLeft);
        after(300, cx);
        assert!(!file.exists(), "still changing 300 ms ago");
        after(250, cx);
        let saved = space_file::load(&vault.0, &task()).unwrap().expect("saved");
        assert!(space.read_with(cx, |space, _| space.layout == saved.layout));
        let focused = space.read_with(cx, |space, _| space.layout.focused());
        let split_from = space.read_with(cx, |space, cx| space.folder_of(PaneId(0), cx));
        assert!(split_from.is_some());
        assert_eq!(saved.panes[&focused].cwd, split_from, "where its program works: the folder it was split from");
    }

    #[gpui::test]
    fn quitting_saves_at_once(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        cx.dispatch_action(SplitRight);
        after(0, cx);
        space.update(cx, |space, cx| space.save_now(cx));
        let saved = space_file::load(&vault.0, &task()).unwrap().expect("saved on quit, not 500 ms later");
        assert_eq!(saved.layout.tabs().len(), 3, "a shell and the task file, then a split");
    }

    #[gpui::test]
    fn a_file_it_cannot_read_is_left_alone_and_said(cx: &mut TestAppContext) {
        let vault = TempDir::new();
        let file = space_file::path(&vault.0, &task());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{\"schema\":1,").unwrap();
        let (space, cx) = saved_space(cx, &vault.0, &vault.0);
        assert_eq!(panes(&space, cx).len(), 1, "a fresh space");
        let trouble = space.read_with(cx, |space, cx| space.trouble(cx)).expect("said");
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
        let trouble = space.read_with(cx, |space, cx| space.trouble(cx)).expect("said");
        assert!(trouble.starts_with("layout not saved: "), "{trouble}");
    }

    /// The text on a pane's screen.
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
            cx.dispatch_action(CloseTab);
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
        crate::test_support::until(|| {
            settle_quick(cx);
            panes(&space, cx).len() == 1
        });
        assert_eq!(panes(&space, cx).len(), 1);
    }

    /// A space for `fix-auth` whose panes run the marking stand-in shell, with agents heard.
    fn marking_space<'a>(
        vault: &TempDir,
        cx: &'a mut TestAppContext,
    ) -> (Entity<SpaceView>, Entity<crate::agents_model::AgentsModel>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        with_keymap(cx);
        let program = Some(("/bin/sh".to_string(), vec!["-c".into(), crate::test_support::MARKING_SHELL.into()]));
        let store = Store { vault: vault.0.clone(), task: task() };
        let loaded = space_file::load_to_reopen(&vault.0, &task(), &vault.0);
        let model = model(cx, &vault.0);
        let agents = model.read_with(cx, |model, _| model.agents().clone());
        let (space, cx) = cx.add_window_view(move |window, cx| {
            SpaceView::reopen(program, store, model, Opened::bare(loaded), window, cx)
        });
        (space, agents, cx)
    }

    /// Runs `command` from pane 0's agent: its new pane.
    fn run_from_agent(space: &Entity<SpaceView>, command: &str, cx: &mut VisualTestContext) -> PaneId {
        let ran =
            space.update_in(cx, |space, window, cx| space.run(Some(PaneId(0)), None, ToRun::new(command), window, cx));
        match ran {
            Ok(Reply::Pane { pane }) => pane,
            other => panic!("{other:?}"),
        }
    }

    /// Asks to wait for `pane`: where the answer lands.
    fn wait(
        space: &Entity<SpaceView>,
        pane: PaneId,
        cx: &mut VisualTestContext,
    ) -> std::rc::Rc<RefCell<Option<Response>>> {
        let answer = std::rc::Rc::new(RefCell::new(None));
        let landed = answer.clone();
        space.update(cx, |space, cx| {
            space.wait_for_exit(pane, 60, Box::new(move |response| *landed.borrow_mut() = Some(response)), cx)
        });
        answer
    }

    fn said(answer: &RefCell<Option<Response>>, cx: &mut VisualTestContext) -> String {
        crate::test_support::until(|| {
            settle_quick(cx);
            answer.borrow().is_some()
        });
        match answer.borrow().clone() {
            Some(Ok(Reply::Said { text })) => text,
            other => panic!("{other:?}"),
        }
    }

    fn turn_ends(agents: &Entity<crate::agents_model::AgentsModel>, cx: &mut VisualTestContext) {
        for report in [Report::Working, Report::Done] {
            agents
                .update(cx, |agents, cx| agents.report(&task(), PaneId(0), report, std::time::SystemTime::now(), cx))
                .unwrap();
            settle_quick(cx);
        }
    }

    #[gpui::test]
    fn an_agent_s_panes_open_beside_it_alone_else_in_the_pane_next_to_it(cx: &mut TestAppContext) {
        // David, 9 December 2026: not a new pane each time, the pane next to it.
        let (space, cx) = space(cx);
        let shown = |cx: &mut VisualTestContext| space.read_with(cx, |space, _| space.layout.shown());
        let opened = space
            .update_in(cx, |space, window, cx| space.open_pane_beside(Some(PaneId(0)), false, None, None, window, cx));
        let Ok(Reply::Pane { pane: next }) = opened else { panic!("{opened:?}") };
        assert_eq!(shown(cx), [PaneId(0), next], "alone: a pane beside it");
        let ran = space
            .update_in(cx, |space, window, cx| space.run(Some(PaneId(0)), None, ToRun::new("sleep 30"), window, cx));
        let Ok(Reply::Pane { pane: run }) = ran else { panic!("{ran:?}") };
        cx.executor().advance_clock(atelier_core::runs::SHOW_AFTER);
        settle_quick(cx);
        assert_eq!(shown(cx), [PaneId(0), run], "two: shown in the pane next to it");
        let strip = space.read_with(cx, |space, _| space.layout.pane_of(run).unwrap().tabs().to_vec());
        assert_eq!(strip, [next, run]);
        let opened = space
            .update_in(cx, |space, window, cx| space.open_pane_beside(Some(PaneId(0)), false, None, None, window, cx));
        let Ok(Reply::Pane { pane: third }) = opened else { panic!("{opened:?}") };
        assert_eq!(shown(cx), [PaneId(0), third], "open_pane too: no third pane");
        assert_eq!(space.read_with(cx, |space, _| space.layout.focused()), PaneId(0), "the keyboard stays");
    }

    #[gpui::test]
    fn a_run_the_agent_shows_now_is_in_view_at_once(cx: &mut TestAppContext) {
        // A token to paste: no ten seconds' wait (David, 9 December 2026).
        let (space, cx) = space(cx);
        let ran = space.update_in(cx, |space, window, cx| {
            space.run(Some(PaneId(0)), None, ToRun::new("read -r token").named("Snyk token").now(), window, cx)
        });
        let Ok(Reply::Pane { pane }) = ran else { panic!("{ran:?}") };
        settle_quick(cx);
        assert_eq!(space.read_with(cx, |space, _| space.layout.shown()), [PaneId(0), pane], "at once, beside it");
        assert_eq!(space.read_with(cx, |space, _| space.layout.focused()), PaneId(0), "the keyboard where it was");
    }

    #[gpui::test]
    fn a_run_going_with_no_room_beside_its_agent_alone_shows_as_a_tab_of_its_pane(cx: &mut TestAppContext) {
        // No room beside: it was left out of view, still going, for good (David, 9 December 2026:
        // `I don't see the pane`).
        let (space, cx) = space(cx);
        cx.simulate_resize(gpui::size(px(layout::PANE_MIN.0 * 1.5), px(600.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let ran = space
            .update_in(cx, |space, window, cx| space.run(Some(PaneId(0)), None, ToRun::new("sleep 30"), window, cx));
        let Ok(Reply::Pane { pane }) = ran else { panic!("{ran:?}") };
        cx.executor().advance_clock(atelier_core::runs::SHOW_AFTER);
        settle_quick(cx);
        let strip = space.read_with(cx, |space, _| space.layout.pane_of(pane).map(|tabs| tabs.tabs().to_vec()));
        assert_eq!(strip, Some(vec![PaneId(0), pane]), "a tab beside its agent's, in view");
        assert_eq!(space.read_with(cx, |space, _| space.layout.focused()), PaneId(0), "without taking focus");
    }

    #[gpui::test]
    fn an_agent_s_run_shows_beside_it_after_ten_seconds_and_its_end_is_heard(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, agents, cx) = marking_space(&vault, cx);
        let gate = vault.0.join("gate");
        let pane =
            run_from_agent(&space, &format!("while [ ! -e '{}' ]; do sleep 0.05; done; exit 3", gate.display()), cx);
        let in_view = |cx: &mut VisualTestContext| space.read_with(cx, |space, _| space.layout.tabs().contains(&pane));
        assert!(!in_view(cx), "out of view at first");
        let answer = wait(&space, pane, cx);
        settle_quick(cx);
        assert!(answer.borrow().is_none(), "it waits");
        cx.executor().advance_clock(atelier_core::runs::SHOW_AFTER);
        settle_quick(cx);
        assert!(in_view(cx), "shown after ten seconds");
        assert_eq!(space.read_with(cx, |space, _| space.layout.focused()), PaneId(0), "without taking focus");
        crate::test_support::write(&gate, "");
        assert!(said(&answer, cx).starts_with("failed \u{b7} exit 3"));
        let terminal = space.read_with(cx, |space, _| space.panes[&pane].clone());
        assert!(terminal.read_with(cx, |terminal, _| terminal.header_failed()), "its header says so, in coral");
        turn_ends(&agents, cx);
        assert!(in_view(cx), "a failed run stays until you close it");

        // A quick one never flashes a pane, and is let go at the end of the turn.
        let quick = run_from_agent(&space, "true", cx);
        assert!(said(&wait(&space, quick, cx), cx).starts_with("ok \u{b7} exit 0"));
        assert!(!space.read_with(cx, |space, _| space.layout.tabs().contains(&quick)));
        turn_ends(&agents, cx);
        assert!(!space.read_with(cx, |space, _| space.panes.contains_key(&quick)), "let go");

        // An ok run that was shown folds away when the turn ends.
        crate::test_support::remove(&gate);
        let ok = run_from_agent(&space, &format!("while [ ! -e '{}' ]; do sleep 0.05; done", gate.display()), cx);
        cx.executor().advance_clock(atelier_core::runs::SHOW_AFTER);
        settle_quick(cx);
        assert!(space.read_with(cx, |space, _| space.layout.tabs().contains(&ok)));
        crate::test_support::write(&gate, "");
        assert!(said(&wait(&space, ok, cx), cx).starts_with("ok"));
        turn_ends(&agents, cx);
        assert!(!space.read_with(cx, |space, _| space.layout.tabs().contains(&ok)), "folded away");
    }

    #[gpui::test]
    fn an_agent_names_the_pane_it_opens_or_runs_in(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, _agents, cx) = marking_space(&vault, cx);
        let named = |space: &Entity<SpaceView>, pane: PaneId, cx: &mut VisualTestContext| {
            space.read_with(cx, |space, cx| (space.layout.name(pane).map(String::from), space.pane_line(pane, cx)))
        };
        let opened = space.update_in(cx, |space, window, cx| {
            space.open_pane_beside(Some(PaneId(0)), false, None, Some("Snyk token".into()), window, cx)
        });
        let Ok(Reply::Pane { pane }) = opened else { panic!("{opened:?}") };
        let (name, line) = named(&space, pane, cx);
        assert_eq!(name.as_deref(), Some("Snyk token"), "named as ⌘R names it");
        assert!(line.contains("Snyk token"), "and the agent reads it so: {line}");
        let ran = space.update_in(cx, |space, window, cx| {
            space.run(Some(PaneId(0)), None, ToRun::new("sleep 30").named("dev server"), window, cx)
        });
        let Ok(Reply::Pane { pane: run }) = ran else { panic!("{ran:?}") };
        assert_eq!(named(&space, run, cx).0.as_deref(), Some("dev server"));
        // No name: as before, the command says what it is.
        let ran = space
            .update_in(cx, |space, window, cx| space.run(Some(PaneId(0)), None, ToRun::new("sleep 31"), window, cx));
        let Ok(Reply::Pane { pane: unnamed }) = ran else { panic!("{ran:?}") };
        assert_eq!(named(&space, unnamed, cx).0, None);
    }

    #[gpui::test]
    fn a_run_typed_into_a_pane_never_joins_what_you_half_typed(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, _agents, cx) = marking_space(&vault, cx);
        let opened = space
            .update_in(cx, |space, window, cx| space.open_pane_beside(Some(PaneId(0)), false, None, None, window, cx));
        let Ok(Reply::Pane { pane }) = opened else { panic!("{opened:?}") };
        let terminal = space.read_with(cx, |space, _| space.panes[&pane].clone());
        crate::test_support::until(|| {
            settle_quick(cx);
            terminal.read_with(cx, |terminal, _| terminal.screen_text().contains("ready"))
        });
        terminal.update(cx, |terminal, _| terminal.type_into("echo half"));
        let ran =
            space.update_in(cx, |space, window, cx| space.run(None, Some(pane), ToRun::new("echo whole"), window, cx));
        assert_eq!(ran, Ok(Reply::Pane { pane }));
        assert!(said(&wait(&space, pane, cx), cx).starts_with("ok"));
        let read = space.read_with(cx, |space, cx| space.read_pane(None, Some(pane), 1, cx));
        assert_eq!(read, Ok(Reply::Said { text: "whole".into() }), "not `halfecho whole`");
        let several =
            space.update_in(cx, |space, window, cx| space.run(None, None, ToRun::new("true\nrm -r x"), window, cx));
        assert!(several.is_err_and(|refusal| refusal.message.contains("one line")));
    }

    #[gpui::test]
    fn runs_are_bounded_even_when_an_agent_never_says_its_turn_ended(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, _agents, cx) = marking_space(&vault, cx);
        // Quick runs, out of view, from an agent whose hooks never say done.
        let quick: Vec<PaneId> =
            (0..atelier_core::runs::MAX_RUNS).map(|_| run_from_agent(&space, "true", cx)).collect();
        for pane in &quick {
            said(&wait(&space, *pane, cx), cx);
        }
        let more = run_from_agent(&space, "sleep 30", cx);
        let kept = space.read_with(cx, |space, _| space.runs.len());
        assert_eq!(kept, atelier_core::runs::MAX_RUNS, "the oldest ended one let go to make room");
        assert!(!space.read_with(cx, |space, _| space.panes.contains_key(&quick[0])), "its shell with it");
        assert!(space.read_with(cx, |space, _| space.runs.contains_key(&more)));
        // All going at once: a new one is refused, in words.
        for _ in 1..atelier_core::runs::MAX_RUNS {
            run_from_agent(&space, "sleep 30", cx);
        }
        let refused =
            space.update_in(cx, |space, window, cx| space.run(Some(PaneId(0)), None, ToRun::new("ls"), window, cx));
        assert!(refused.is_err_and(|refusal| refusal.message.contains("runs are going")), "bounded");
    }

    #[gpui::test]
    fn a_run_you_stop_is_said_as_yours_and_an_agent_never_closes_its_own_pane(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, _agents, cx) = marking_space(&vault, cx);
        // Closed while it runs: stopped by you.
        let pane = run_from_agent(&space, "sleep 30", cx);
        let answer = wait(&space, pane, cx);
        let closed = space.update_in(cx, |space, window, cx| space.close_pane_for(Some(PaneId(0)), pane, window, cx));
        assert!(matches!(closed, Ok(Reply::Said { .. })), "{closed:?}");
        assert!(said(&answer, cx).starts_with("stopped by the user after"));
        assert!(!space.read_with(cx, |space, _| space.panes.contains_key(&pane)));
        let own = space.update_in(cx, |space, window, cx| space.close_pane_for(Some(PaneId(0)), PaneId(0), window, cx));
        assert!(own.is_err_and(|refusal| refusal.message.contains("your own")));

        // Ctrl-C in its pane, once shown.
        let pane = run_from_agent(&space, "echo started; sleep 30", cx);
        cx.executor().advance_clock(atelier_core::runs::SHOW_AFTER);
        settle_quick(cx);
        let answer = wait(&space, pane, cx);
        space.update_in(cx, |space, window, cx| space.focus_pane_at(pane, window, cx));
        // The stand-in reads its line, then runs it: once it says so, Ctrl-C reaches what it runs.
        let terminal = space.read_with(cx, |space, _| space.panes[&pane].clone());
        assert!(crate::test_support::until(|| {
            settle_quick(cx);
            terminal.read_with(cx, |terminal, _| terminal.screen_text()).contains("\nstarted")
        }));
        cx.simulate_keystrokes("ctrl-c");
        assert!(said(&answer, cx).starts_with("stopped by the user after"));
        let header = terminal.read_with(cx, |terminal, _| terminal.header_words()).1.unwrap_or_default();
        assert!(header.starts_with("stopped by you"), "{header}");
    }

    #[gpui::test]
    fn an_agent_opens_and_reads_panes_and_the_space_says_what_runs(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
        let (space, _agents, cx) = marking_space(&vault, cx);
        let alone = space.read_with(cx, |space, cx| space.read_pane(Some(PaneId(0)), None, 2, cx));
        assert!(alone.is_err_and(|refusal| refusal.message.contains("no other terminal")), "only its own");
        let opened = space
            .update_in(cx, |space, window, cx| space.open_pane_beside(Some(PaneId(0)), true, None, None, window, cx));
        let Ok(Reply::Pane { pane }) = opened else { panic!("{opened:?}") };
        let (panes, focused) = space.read_with(cx, |space, _| (space.layout.tabs(), space.layout.focused()));
        assert!(panes.contains(&pane) && focused == PaneId(0), "beside it, focus where it was");
        let ran = space.update_in(cx, |space, window, cx| {
            space.run(None, Some(pane), ToRun::new("echo one; echo two"), window, cx)
        });
        assert_eq!(ran, Ok(Reply::Pane { pane }), "typed into it");
        assert!(said(&wait(&space, pane, cx), cx).starts_with("ok"));
        let read = space.read_with(cx, |space, cx| space.read_pane(None, Some(pane), 2, cx));
        let Ok(Reply::Said { text }) = read else { panic!("{read:?}") };
        assert_eq!(text, "one\ntwo");
        // "Check the terminal": no pane named, the agent's other one, said first.
        let other = space.read_with(cx, |space, cx| space.read_pane(Some(PaneId(0)), None, 2, cx));
        let Ok(Reply::Said { text }) = other else { panic!("{other:?}") };
        assert!(text.starts_with(&format!("pane {} \u{b7} ", pane.0)) && text.ends_with("one\ntwo"), "{text}");
        let described = space.read_with(cx, |space, cx| space.describe(cx));
        assert!(described.contains("pane 0") && described.contains(&format!("pane {}", pane.0)), "{described}");
        assert!(described.contains("echo one; echo two"), "a run's pane by its command: {described}");
        let missing = space.read_with(cx, |space, cx| space.read_pane(None, Some(PaneId(99)), 5, cx));
        assert!(missing.is_err_and(|refusal| refusal.message.contains("no pane 99")));
        // Several others: which there are, to name one.
        let third = space
            .update_in(cx, |space, window, cx| space.open_pane_beside(Some(PaneId(0)), false, None, None, window, cx));
        assert!(third.is_ok(), "{third:?}");
        let several = space.read_with(cx, |space, cx| space.read_pane(Some(PaneId(0)), None, 2, cx));
        let Ok(Reply::Said { text }) = several else { panic!("{several:?}") };
        assert!(text.contains(&format!("pane {}", pane.0)) && text.contains("`pane`"), "{text}");
        assert!(!text.contains("one\ntwo"), "none read: {text}");
        assert!(!text.contains("pane 0 "), "only the others, its own left out: {text}");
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
        assert_eq!(pane_strength(true, 3, false), 1.0);
        assert_eq!(pane_strength(false, 3, false), UNFOCUSED_PANE_STRENGTH);
        assert_eq!(pane_strength(false, 1, false), 1.0, "a pane alone is never dimmed");
        assert_eq!(
            pane_strength(true, 2, true),
            colour::DRAGGED_TAB_STRENGTH,
            "dragged by its header: veiled as its tab"
        );
    }

    #[test]
    fn a_pane_splits_only_if_both_halves_fit() {
        assert!(can_split(401.0, 1.0, 200.0));
        assert!(!can_split(400.0, 1.0, 200.0));
    }
}
