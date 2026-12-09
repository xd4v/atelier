//! One terminal pane: a `Session` from `atelier-terminal`, drawn as a grid by our own element
//! (decisions.md §13; Zed's terminal view is GPL and only a reference).
//!
//! Output wakes the view through the session's coalescing `Wakeup`, so a flood of output asks for at
//! most one repaint per frame. Each frame takes only the rows that changed, re-shapes just those,
//! and keeps the rest from before.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use atelier_terminal::keys::{self, Key, Modes, Mods, MouseAction, MouseButton as TermButton, MouseEvent, MouseMode};
use atelier_terminal::links::{self, Opens};
use atelier_terminal::screen::{self, CellPoint, Cursor, CursorShape, Found, Frame, Run, SelectionKind, Spans, Tile};
use atelier_terminal::session::{Options, Session};
use atelier_terminal::size::{self, GridSize};
use gpui::{
    App, AppContext, Bounds, ClipboardItem, ContentMask, Context, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font, FontStyle, GlobalElementId, Hsla,
    InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, Keystroke, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, RenderImage, ScrollDelta, ScrollEvent,
    ShapedLine, SharedString, StatefulInteractiveElement, StrikethroughStyle, Style, Styled, Subscription, Task,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, font, outline, point,
    prelude::FluentBuilder, px, relative, size as gpui_size,
};

use gpui_base::input::{Input, InputEvent, InputState};

use crate::dot::{DotState, dot};
use crate::images::{self, Cache, Decoded};
use crate::paste::Pasted;
use crate::shell::ShellStart;
use crate::socket_server::AppSocket;
use crate::theme::motion::RESIZE_SETTLE;
use crate::theme::{colour, hex, layout, terminal, text};
use atelier_core::agents::{self, Agent, Running};
use atelier_core::socket::SOCKET_ENV;
use atelier_terminal::drawn;

actions!(terminal, [Copy, Paste, ClearPane, ClearScreen, Find, FindNext, FindPrevious]);

/// The pane's program exited: a space closes the pane unless it is its last.
pub struct Exited;

/// The command running in the pane changed: started, ended, gone quiet or come back.
pub struct RunningChanged(pub Option<Running>);

impl EventEmitter<RunningChanged> for TerminalView {}

/// A command the shell ran in the pane ended (shell integration): its line, folder, exit code when
/// the shell said one, and how long it took. Told whether or not the pane is drawn: a run kept out
/// of view ends all the same.
pub struct CommandEnded(pub atelier_terminal::marks::Command);

impl EventEmitter<CommandEnded> for TerminalView {}

/// You pressed Ctrl-C in the pane.
pub struct Interrupted;

impl EventEmitter<Interrupted> for TerminalView {}

/// Enter, while the pane's agent asks a permission: you answered it.
pub struct Answered;

impl EventEmitter<Answered> for TerminalView {}

/// A file was ⌘-clicked: the space opens it in the reader, at its place.
pub struct OpenFile {
    pub path: PathBuf,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

impl EventEmitter<OpenFile> for TerminalView {}

/// ⌘V held an image that could not be saved to paste its path: why, for the status bar.
pub struct NotPasted(pub String);

impl EventEmitter<NotPasted> for TerminalView {}

/// A name typed for the pane (⌘R); empty clears it.
pub struct Renamed(pub String);

/// The program rang the bell (BEL). It never notifies (decisions.md §16 Terminal): its task's row
/// says `bell` while the space is out of view.
pub struct Bell;

/// A terminal pane: its session (or why it could not start), and what was last drawn.
pub struct TerminalView {
    session: Result<Session, String>,
    /// The shapes of the characters it draws itself, worked out once (`drawn::Cache`).
    drawn_shapes: atelier_terminal::drawn::Cache,
    /// Where an image ⌘V pastes is saved (`atelier_core::pasted::folder`).
    pasted_folder: PathBuf,
    focus: FocusHandle,
    /// One entry per line on screen: its runs, and their shaped text once shaped.
    rows: Vec<Row>,
    cursor: Option<Cursor>,
    modes: Modes,
    /// A cell's width, measured from the font once a window can measure it.
    cell_width: Option<f32>,
    /// Whether the cursor blinks now (see `blinks`), and whether it is in its shown half.
    blinking: bool,
    blink_shown: bool,
    exit_code: Option<i32>,
    /// Where the cursor was last drawn, for the input method's candidate window.
    cursor_bounds: Option<Bounds<Pixels>>,
    /// Where the grid was last laid out, and how many cells it holds: the mouse lands on cells.
    grid_bounds: Option<Bounds<Pixels>>,
    grid: GridSize,
    /// Text an input method is composing, shown at the cursor until it commits.
    marked: Option<String>,
    /// How many lines of history are in view.
    scrolled: usize,
    /// The selected columns of each line on screen.
    selection: Vec<(usize, Range<usize>)>,
    /// The button held down, and whether the program is being told about it (else it selects).
    pressed: Option<(TermButton, bool)>,
    scroll_lines: ScrollLines,
    /// The cell the pointer was last over: a move within one cell reports and repaints nothing.
    pointer: CellTracker,
    /// ⌘-click: the link under the pointer while ⌘ is held.
    link: LinkHover,
    /// What the pane's agent last said (decisions.md §7), shown in the header.
    agent: Option<Agent>,
    /// Draws the header again when the agent's own command's label next reads differently.
    _agent_tick: Option<Task<()>>,
    /// The command an agent runs in this pane (MCP `run`), shown in its header.
    run: Option<atelier_core::runs::Run>,
    /// Draws a running run's time again each second, while it runs.
    _run_tick: Option<Task<()>>,
    /// The command running, as shown and told: its start and last output as the session clocks
    /// them (to tell a change), and as shown.
    running: Option<(Instant, Instant, Running)>,
    /// Draws the header again when the running command's label next reads differently.
    _running_tick: Option<Task<()>>,
    /// A selection let go of was copied: its header says so for a moment (`COPIED_SAID`), until
    /// this ends.
    copied: Option<Task<()>>,
    /// How many times it has, for tests.
    #[cfg(test)]
    running_ticks: usize,
    /// What the header says: the program, or your shell, unless the pane was named.
    title: SharedString,
    name: Option<SharedString>,
    /// The header's field while the pane is being named.
    renaming: Option<(Entity<InputState>, Vec<Subscription>)>,
    /// One of two or more tabs in its pane: the strip is its header, and it draws none.
    in_strip: bool,
    /// The terminal text size of the window, and the row it makes.
    text_size: f32,
    row_height: f32,
    /// Grid sizes reach the program once settled; a timer looks again when one is due.
    settle: Settle,
    /// The timer for the pending size, and the instant it fires: armed again only if that moves.
    settle_timer: Option<(Instant, Task<()>)>,
    /// How many sizes reached the program: for tests, and the frame log.
    resizes: usize,
    log_frames: bool,
    /// Find in the pane, while its bar is open (⌘F, `atelier-find`); and its next look after
    /// output, while one waits.
    find: Option<FindBar>,
    refinding: Option<Task<()>>,
    /// The places find found on screen, each line's columns, and whether it is the one shown.
    found_lit: Vec<(usize, Range<usize>, bool)>,
    /// The images on screen, as the last frame found them; and those decoded, bounded.
    images_shown: Vec<ShownImage>,
    images: Cache<Arc<RenderImage>>,
    /// The cell's size in device pixels last told to the session, for what programs ask.
    cell_told: Option<(u16, u16)>,
    _wakeups: Option<Task<()>>,
    _blink: Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// ⌘-click (decisions.md §6 Space): what the pointer is over while ⌘ is held. The line's text is
/// read here, bounded; which name exists is asked of the disk off the UI thread, each question
/// numbered so a late answer never paints over a newer one.
#[derive(Default)]
struct LinkHover {
    command: bool,
    /// The cell under the pointer, while it is over the grid.
    at: Option<CellPoint>,
    asked: u64,
    /// The link found: where it is drawn, and what it opens.
    found: Option<(Spans, Opens)>,
    _finding: Option<Task<()>>,
}

impl LinkHover {
    /// Whether the found link covers a cell.
    fn covers(&self, at: CellPoint) -> bool {
        let line = at.line as i32;
        self.found.as_ref().is_some_and(|(spans, _)| spans.iter().any(|(l, r)| *l == line && r.contains(&at.column)))
    }
}

/// Find in a pane (`atelier-find`): its field, the places found, the one shown.
struct FindBar {
    input: Entity<InputState>,
    found: Vec<Found>,
    current: Option<usize>,
    /// The phrase the places are of: a new one shows its newest place; output only finds again.
    phrase: String,
    /// A search running, and whether another is due once it is done (typed, or output came).
    searching: bool,
    again: bool,
    _events: Subscription,
}

/// What find says beside its field: which of how many (`2 of 3`, `1 of 1000+` past the most it
/// keeps), or `no matches`; nothing before a phrase.
fn find_words(phrase: &str, found: usize, current: Option<usize>) -> String {
    match (phrase.is_empty(), current) {
        (true, _) => String::new(),
        (false, None) => "no matches".into(),
        (false, Some(at)) => {
            let more = if found >= screen::MAX_FOUND { "+" } else { "" };
            format!("{} of {found}{more}", at + 1)
        }
    }
}

#[derive(Default)]
struct Row {
    runs: Vec<Run>,
    /// Each run shaped, with its x offset in the row; `None` until shaped.
    shaped: Option<Vec<(Pixels, ShapedLine)>>,
    /// The characters drawn as shapes rather than from the font (`drawn`), each with its column and
    /// colour: taken out of the shaped text when it is shaped.
    drawn: Vec<(usize, char, u32)>,
    /// The image cells on it.
    tiles: Vec<Tile>,
}

/// An image on screen this frame: its key, where it is drawn (its cells, perhaps partly out of
/// view), and its decoded pixels when they are.
#[derive(Clone)]
struct ShownImage {
    key: u64,
    bounds: Bounds<Pixels>,
    decoded: Decoded<Arc<RenderImage>>,
}

impl TerminalView {
    /// A pane running `program`, or your login shell when `None`.
    #[cfg(test)]
    pub fn new(
        program: Option<(String, Vec<String>)>,
        cwd: Option<PathBuf>,
        extra_env: HashMap<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TerminalView {
        TerminalView::restored(program, cwd, extra_env, Vec::new(), None, window, cx)
    }

    /// As `new`, the pane starting with what it showed before (`core::histories`), its program's
    /// output below: shown, never run.
    ///
    /// `first`: a line run before the program, in its session, the program taking over after it
    /// (a new task's setup before your shell, `shell::SetupLine`).
    pub fn restored(
        program: Option<(String, Vec<String>)>,
        cwd: Option<PathBuf>,
        extra_env: HashMap<String, String>,
        restore: Vec<u8>,
        first: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TerminalView {
        let title = header_title(program.as_ref().map(|(name, _)| name.as_str()));
        // Your shell starts with the integration when the app prepared it (`shell::prepare`).
        // Whether it is your shell, reading Atelier's integration: a first line then waits for its
        // first prompt, after your startup files.
        let integrated = program.is_none() && cx.try_global::<ShellStart>().is_some_and(|start| start.integrated);
        let (program, mut env) = match (program, cx.try_global::<ShellStart>()) {
            (None, Some(start)) => (Some(start.program.clone()), start.env.clone()),
            // Tests never start your login shell: its startup files are yours, and slow to read.
            #[cfg(test)]
            (None, None) => (Some(("/bin/sh".to_string(), Vec::new())), HashMap::new()),
            (program, _) => (program, HashMap::new()),
        };
        let program = match (program, first) {
            (Some(program), Some(line)) => {
                let (program, handed) = atelier_terminal::integration::first(&program, integrated, &line);
                env.extend(handed);
                Some(program)
            }
            (program, _) => program,
        };
        // The task's own (`TASK_ID`, `TASK_DIR`, ...), for every program in its panes.
        env.extend(extra_env);
        // Which app owns the pane: `atl` in it reports there, even with two apps open.
        if let Some(socket) = cx.try_global::<AppSocket>() {
            env.insert(SOCKET_ENV.to_string(), socket.path().to_string_lossy().into_owned());
        }
        let session = Session::spawn(Options {
            program,
            working_directory: cwd,
            env,
            size: GridSize { columns: 80, lines: 24 },
            cell_width: 7,
            cell_height: terminal::ROW_HEIGHT as u16,
            scrollback: terminal::SCROLLBACK,
            restore,
            palette: terminal::PALETTE,
        })
        .map_err(|e| format!("could not start your shell: {e}"));

        let wakeups = session.as_ref().ok().map(|session| {
            let wakeup = session.wakeup();
            cx.spawn(async move |this, cx| {
                while wakeup.wait().await {
                    let woken = this.update(cx, |view, cx| {
                        if view.session.as_ref().is_ok_and(Session::take_bell) {
                            cx.emit(Bell);
                        }
                        // Read as output comes, drawn or not: a run kept out of view ends too.
                        let ended = view.session.as_ref().map(Session::take_commands).unwrap_or_default();
                        for command in ended {
                            cx.emit(CommandEnded(command));
                        }
                        // And what runs now, for its task: a tab out of view is never painted.
                        view.check_running(cx);
                        // Output came: what find found may have moved, or there is more of it.
                        view.refind_after_output(cx);
                        cx.notify();
                    });
                    if woken.is_err() {
                        return;
                    }
                }
                // Closed: the program exited.
                let _ = this.update(cx, |view, cx| {
                    view.exit_code = view.session.as_ref().ok().and_then(Session::exit_code);
                    view.blinking = false;
                    cx.emit(Exited);
                    cx.notify();
                });
            })
        });
        let blink = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(terminal::BLINK / 2).await;
                let ticked = this.update(cx, |view, cx| {
                    // A cursor that does not blink, or that the program wants steady, costs no repaint.
                    if view.blinking && view.cursor.is_some_and(|cursor| cursor.blinking) {
                        view.blink_shown = !view.blink_shown;
                        cx.notify();
                    }
                });
                if ticked.is_err() {
                    return;
                }
            }
        });

        let focus = cx.focus_handle();
        let subscriptions = vec![
            // A pane gone frees the images it decoded from every window's atlas.
            cx.on_release(|view: &mut TerminalView, cx| {
                for image in view.images.drain() {
                    cx.drop_image(image, None);
                }
            }),
            cx.on_focus(&focus, window, Self::refresh_blink),
            cx.on_blur(&focus, window, Self::refresh_blink),
            cx.observe_window_activation(window, Self::refresh_blink),
        ];

        TerminalView {
            session,
            drawn_shapes: Default::default(),
            pasted_folder: atelier_core::pasted::folder(),
            focus,
            rows: Vec::new(),
            cursor: None,
            modes: Modes::default(),
            cell_width: None,
            blinking: false,
            blink_shown: true,
            exit_code: None,
            cursor_bounds: None,
            grid_bounds: None,
            grid: size::MIN,
            marked: None,
            scrolled: 0,
            selection: Vec::new(),
            pressed: None,
            scroll_lines: ScrollLines::default(),
            pointer: CellTracker::default(),
            link: LinkHover::default(),
            agent: None,
            _agent_tick: None,
            run: None,
            _run_tick: None,
            running: None,
            _running_tick: None,
            copied: None,
            #[cfg(test)]
            running_ticks: 0,
            title,
            name: None,
            renaming: None,
            in_strip: false,
            text_size: terminal::TEXT_SIZE,
            row_height: terminal::ROW_HEIGHT,
            settle: Settle::default(),
            settle_timer: None,
            resizes: 0,
            log_frames: std::env::var_os("ATELIER_FRAME_LOG").is_some(),
            find: None,
            refinding: None,
            found_lit: Vec::new(),
            images_shown: Vec::new(),
            images: Cache::default(),
            cell_told: None,
            _wakeups: wakeups,
            _blink: blink,
            _subscriptions: subscriptions,
        }
    }

    /// Decides again whether the cursor blinks, after focus or the window's activation changed.
    fn refresh_blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let running = self.session.is_ok() && self.exit_code.is_none();
        self.blinking = blinks(self.focus.is_focused(window), window.is_window_active(), cx.reduce_motion(), running);
        // At rest, the cursor shows.
        self.blink_shown |= !self.blinking;
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Keys pressed in a field of the pane, like its name in the header, are not the program's.
        if !self.focus.is_focused(window) {
            return;
        }
        if let Some(bytes) = caret_key(&event.keystroke) {
            self.send(bytes.to_vec());
            return cx.stop_propagation();
        }
        let Some((key, mods)) = terminal_key(&event.keystroke) else { return };
        let Some(bytes) = keys::encode(key, mods, self.modes) else { return };
        self.send(bytes);
        cx.stop_propagation();
        let ctrl = gpui::Modifiers { control: true, ..gpui::Modifiers::default() };
        if event.keystroke.key == "c" && event.keystroke.modifiers == ctrl {
            cx.emit(Interrupted);
        }
        // Only Enter answers, as only sending a message starts a turn: typing is not an answer.
        let enter = event.keystroke.key == "enter" && event.keystroke.modifiers == gpui::Modifiers::default();
        if enter
            && self
                .agent
                .as_ref()
                .is_some_and(|agent| agent.report == agents::Report::NeedsYou && agent.asks_permission())
        {
            cx.emit(Answered);
        }
    }

    /// Sends input to the program and shows the cursor, as typing should.
    fn send(&mut self, bytes: Vec<u8>) {
        if let Ok(session) = &self.session {
            session.write(bytes);
        }
        self.blink_shown = true;
    }

    /// Takes in what changed since the last frame.
    /// Takes a frame's changes; whether any row changed.
    fn apply(&mut self, frame: Frame) -> bool {
        let changed = frame.full || !frame.rows.is_empty();
        if frame.full || self.rows.len() != frame.lines {
            self.rows.clear();
            self.rows.resize_with(frame.lines, Row::default);
        }
        for ((line, runs), (_, tiles)) in frame.rows.into_iter().zip(frame.tiles) {
            if let Some(row) = self.rows.get_mut(line) {
                *row = Row { runs, shaped: None, drawn: Vec::new(), tiles };
            }
        }
        self.cursor = frame.cursor;
        self.modes = frame.modes;
        self.selection = frame.selection;
        self.scrolled = frame.scrolled;
        changed
    }

    /// The window's terminal text size: cells are measured again, rows reshaped, and the program
    /// told once the new grid settles.
    pub fn set_text_size(&mut self, size: f32, cx: &mut Context<Self>) {
        if size == self.text_size {
            return;
        }
        self.text_size = size;
        self.row_height = terminal::row_height(size);
        self.cell_width = None;
        for row in &mut self.rows {
            row.shaped = None;
        }
        cx.notify();
    }

    /// The pane's name, shown in its header in place of its program.
    /// The program's process while it runs, to ask for its folder.
    pub fn pid(&self) -> Option<u32> {
        self.session.as_ref().ok().and_then(Session::pid)
    }

    #[cfg(test)]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn set_name(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.name = name.map(SharedString::from);
        cx.notify();
    }

    /// Turns the header into a field for naming the pane: Return or clicking away keeps the name,
    /// Escape leaves it as it was.
    pub fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.name.clone().unwrap_or_else(|| self.title.clone());
        let input = cx.new(|cx| InputState::new(window, cx));
        // Selected, so typing replaces it.
        input.update(cx, |input, cx| {
            input.set_value(current, window, cx);
            input.select_all(window, cx);
        });
        let subscriptions = vec![cx.subscribe_in(&input, window, |view, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                view.finish_rename(true, window, cx);
            }
        })];
        window.focus(&input.focus_handle(cx), cx);
        self.renaming = Some((input, subscriptions));
        cx.notify();
    }

    fn finish_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = self.renaming.take() else { return };
        if keep {
            cx.emit(Renamed(input.read(cx).value().to_string()));
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// ⌘K: see `Session::clear`.
    fn clear_pane(&mut self, _: &ClearPane, _: &mut Window, cx: &mut Context<Self>) {
        if let Ok(session) = &self.session {
            session.clear();
        }
        cx.notify();
    }

    fn clear_screen(&mut self, _: &ClearScreen, _: &mut Window, cx: &mut Context<Self>) {
        if let Ok(session) = &self.session {
            session.clear_keep_scrollback();
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn text_size(&self) -> f32 {
        self.text_size
    }

    #[cfg(test)]
    #[cfg(test)]
    pub fn in_strip(&self) -> bool {
        self.in_strip
    }

    /// One of two or more tabs in its pane (`true`), whose strip says what its header would, or
    /// alone in it, drawing its header.
    pub fn set_in_strip(&mut self, in_strip: bool, cx: &mut Context<Self>) {
        if in_strip != self.in_strip {
            self.in_strip = in_strip;
            cx.notify();
        }
    }

    /// What its tab shows: the header's name, and its agent's dot.
    pub fn face(&self) -> crate::pane::Face {
        crate::pane::Face {
            label: self.header_name(),
            dot: self.agent.as_ref().map(DotState::of_agent),
            unsaved: false,
        }
    }

    /// Whether it is being named (⌘R).
    pub fn is_renaming(&self) -> bool {
        self.renaming.is_some()
    }

    /// The field its name is typed into (⌘R), while it is being named: Escape leaves the name as
    /// it was, before the field sees it.
    pub fn rename_field(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (input, _) = self.renaming.as_ref()?;
        let field = div()
            .flex_1()
            .text_color(colour::TEXT)
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    view.finish_rename(false, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(Input::new(input));
        Some(field.into_any_element())
    }

    /// What its header says at the right: what its agent is doing, else the command running at
    /// the prompt; a run that failed in coral.
    pub fn header_right_element(&self) -> Option<gpui::AnyElement> {
        let failed = self.run_words().is_some_and(|(_, tone)| tone == atelier_core::runs::Tone::Failed);
        self.header_right().map(|(words, running)| {
            let right = div().ml_auto().when(failed, |right| right.text_color(colour::FAILED)).child(words);
            let right = match (running, self.copied.is_some()) {
                (true, _) => right.debug_selector(|| "pane-running".into()),
                (false, true) => right.debug_selector(|| "pane-copied".into()),
                (false, false) => right,
            };
            right.into_any_element()
        })
    }

    /// The text on screen, row by row.
    #[cfg(test)]
    pub fn screen_text(&self) -> String {
        let row = |row: &Row| row.runs.iter().map(|run| run.text.as_str()).collect::<String>();
        self.rows.iter().map(row).collect::<Vec<_>>().join("\n")
    }

    /// The window position just inside a cell's left edge, at its vertical middle: where a test
    /// points at it.
    #[cfg(test)]
    pub fn cell_point(&self, line: usize, column: usize) -> gpui::Point<Pixels> {
        let bounds = self.grid_bounds.expect("drawn");
        let cell_width = self.cell_width.expect("measured");
        point(
            bounds.origin.x + px(cell_width * column as f32 + 1.0),
            bounds.origin.y + px(self.row_height * (line as f32 + 0.5)),
        )
    }

    /// What the pane's agent last said, shown in its header.
    #[cfg(test)]
    pub fn agent(&self) -> Option<atelier_core::agents::Report> {
        self.agent.as_ref().map(|agent| agent.report)
    }

    /// Shows what the pane's agent said (`None`: no agent), in the header; while it runs a command
    /// of its own, its count is drawn again as it ticks.
    pub fn set_agent(&mut self, agent: Option<Agent>, cx: &mut Context<Self>) {
        if agent == self.agent {
            return;
        }
        self.agent = agent;
        self.tick_agent(cx);
        cx.notify();
    }

    /// Arms one timer for when the agent's command's label next reads differently.
    fn tick_agent(&mut self, cx: &mut Context<Self>) {
        let started = self.agent.as_ref().and_then(|agent| agent.command.as_ref()).map(|(_, started)| *started);
        self._agent_tick = started.map(|started| {
            // Its output is the agent's to see, not the pane's: it is never said to be quiet.
            let now = SystemTime::now();
            let wait = agents::until_label_changes(started, now, now);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |view, cx| {
                    view.tick_agent(cx);
                    cx.notify();
                });
            })
        });
    }

    /// Shows the run in this pane (`None`: none): its header names the command and says how it
    /// goes.
    pub fn set_run(&mut self, run: Option<atelier_core::runs::Run>, cx: &mut Context<Self>) {
        if run == self.run {
            return;
        }
        self.run = run;
        self.tick_run(cx);
        cx.notify();
    }

    /// One timer while the run runs, drawing its time again a second later.
    fn tick_run(&mut self, cx: &mut Context<Self>) {
        let running = self.run.as_ref().is_some_and(|run| run.ended.is_none());
        self._run_tick = running.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(crate::theme::motion::RUN_TICK).await;
                let _ = this.update(cx, |view, cx| {
                    view.tick_run(cx);
                    cx.notify();
                });
            })
        });
    }

    /// What the run in this pane says at the right of its header, and how.
    fn run_words(&self) -> Option<(String, atelier_core::runs::Tone)> {
        let run = self.run.as_ref()?;
        // Quiet since its last output, once a minute has gone by without any.
        let quiet =
            self.running.as_ref().filter(|(_, _, shown)| shown.quiet_since.is_some()).map(|(_, output, _)| *output);
        Some(run.header(Instant::now(), quiet))
    }

    /// Whether the header says something failed, in coral.
    #[cfg(test)]
    pub fn header_failed(&self) -> bool {
        self.run_words().is_some_and(|(_, tone)| tone == atelier_core::runs::Tone::Failed)
    }

    /// Sends `text` to the program as a message: pasted (one paste, its lines kept together where
    /// the program asks for bracketed paste, as agents do), then Return.
    pub fn send_message(&self, text: &str) {
        if let Ok(session) = &self.session {
            session.paste(text);
            session.write(b"\r".to_vec());
        }
    }

    /// Types `text` into the program, as if from the keyboard (a resume command into a shell).
    pub fn type_into(&self, text: &str) {
        if let Ok(session) = &self.session {
            session.write(text.as_bytes().to_vec());
        }
    }

    /// Whether a command runs at its prompt, as shell integration says.
    pub fn is_running(&self) -> bool {
        self.session.as_ref().is_ok_and(|session| session.running().is_some())
    }

    /// Its last `lines` lines, scrollback included, as text (MCP `read_pane`).
    /// What is selected in it, as a copy takes it.
    #[cfg(test)]
    pub fn selected_text(&self) -> Option<String> {
        self.session.as_ref().ok().and_then(Session::selected_text)
    }

    /// What reads its text off the UI thread, while it runs.
    pub fn reader(&self) -> Option<atelier_terminal::session::Reader> {
        self.session.as_ref().ok().map(Session::reader)
    }

    /// What it shows and its history, as bytes it can start with again (`screen::history`).
    /// Reads the whole history: done as Atelier quits.
    pub fn history(&self) -> Vec<u8> {
        self.session.as_ref().map(|session| session.reader().history()).unwrap_or_default()
    }

    pub fn tail_text(&self, lines: usize) -> String {
        self.session.as_ref().map(|session| session.tail_text(lines)).unwrap_or_default()
    }

    /// Stops what runs in its foreground at once (a second Ctrl-C insisting); never its shell.
    pub fn stop_foreground(&self) -> bool {
        self.session.as_ref().is_ok_and(Session::stop_foreground)
    }

    /// What the header says: its name, and what it says at the right.
    pub fn header_words(&self) -> (String, Option<String>) {
        (self.header_name().to_string(), self.header_right().map(|(words, _)| words))
    }

    /// The header's name: one you gave the pane, else the agent in it, else its program.
    fn header_name(&self) -> SharedString {
        let harness = self.agent.as_ref().and_then(|agent| agent.harness.as_deref());
        let run = self.run.as_ref().map(|run| SharedString::from(run.command.clone()));
        self.name.clone().or(run).unwrap_or_else(|| {
            // An agent Atelier does not know by name is called what it calls itself.
            harness.map_or_else(
                || self.title.clone(),
                |harness| match agents::Harness::parse(harness) {
                    Some(known) => known.title().into(),
                    None => harness.to_string().into(),
                },
            )
        })
    }

    /// What the header says at the right, and whether it is a command running: the agent's own
    /// command (`running cargo test · 1m 04s`), else what it said (`needs permission`), else the
    /// command running at the prompt (`cargo test · 4m`).
    fn header_right(&self) -> Option<(String, bool)> {
        if self.copied.is_some() {
            return Some(("copied".into(), false));
        }
        if let Some((words, _)) = self.run_words() {
            return Some((words, self.run.as_ref().is_some_and(|run| run.ended.is_none())));
        }
        let now = SystemTime::now();
        match (&self.agent, &self.running) {
            (Some(agent), _) => Some(match agent.command.clone() {
                Some((line, started)) => {
                    let running = Running { line: Some(line), started, quiet_since: None };
                    (format!("running {}", running.label(now)), true)
                }
                None => (agent.words().to_string(), false),
            }),
            (None, Some((_, _, running))) => Some((running.label(now), true)),
            (None, None) => None,
        }
    }

    /// Whether the pane's program has ended.
    #[cfg(test)]
    pub fn exited(&self) -> bool {
        self.exit_code.is_some()
    }

    /// What the header says of the command running, if one is.
    #[cfg(test)]
    pub fn running_label(&self) -> Option<String> {
        self.running.as_ref().map(|(_, _, running)| running.label(SystemTime::now()))
    }

    /// Looks at the command running: tells the space when what it shows changes (a new command,
    /// one ended, quiet, or back), and arms one timer for when its label next reads differently.
    fn check_running(&mut self, cx: &mut Context<Self>) {
        let Ok(session) = &self.session else { return };
        let (now, clock) = (SystemTime::now(), Instant::now());
        let wall = |instant: Instant| now - clock.saturating_duration_since(instant);
        let current = session.running().map(|running| {
            // Read from the session's clock once per command, so what is shown does not jitter.
            let started = match &self.running {
                Some((started, _, shown)) if *started == running.started => shown.started,
                _ => wall(running.started),
            };
            let last_output = wall(running.last_output);
            let quiet_since = match &self.running {
                Some((_, output, shown)) if *output == running.last_output && shown.quiet_since.is_some() => {
                    shown.quiet_since
                }
                _ => agents::quiet_since(last_output, now),
            };
            let shown = Running { line: running.line, started, quiet_since };
            (running.started, running.last_output, shown, last_output)
        });
        let changed =
            current.as_ref().map(|(_, _, shown, _)| shown) != self.running.as_ref().map(|(_, _, shown)| shown);
        // One timer pending at a time, not one per frame of output: armed when there is none, or
        // what is shown changed. When it fires it looks again, and arms the next.
        if changed || self._running_tick.is_none() {
            self._running_tick = current.as_ref().map(|(_, _, shown, last_output)| {
                let wait = agents::until_label_changes(shown.started, *last_output, now);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |view, cx| {
                        #[cfg(test)]
                        {
                            view.running_ticks += 1;
                        }
                        view._running_tick = None;
                        view.check_running(cx);
                        cx.notify();
                    });
                })
            });
        }
        self.running = current.map(|(started, output, shown, _)| (started, output, shown));
        if changed {
            cx.emit(RunningChanged(self.running.as_ref().map(|(_, _, shown)| shown.clone())));
            cx.notify();
        }
    }

    /// The folder what the pane shows is relative to (see `Session::folder`).
    pub fn folder(&self) -> Option<PathBuf> {
        self.session.as_ref().ok().and_then(Session::folder)
    }

    /// The stretches of screen underlined as a link while ⌘ is held.
    #[cfg(test)]
    pub fn link_spans(&self) -> Spans {
        self.link.found.as_ref().map(|(spans, _)| spans.clone()).unwrap_or_default()
    }

    /// How many grid sizes have reached the program.
    pub fn resizes(&self) -> usize {
        self.resizes
    }

    /// Fits the program to `grid` once that size has settled (`Settle`), arming a timer to look again
    /// when a size is pending. Meanwhile the grid keeps its size, clipped to the pane.
    fn fit(&mut self, grid: GridSize, cx: &mut Context<Self>) {
        let now = Instant::now();
        let settled = match self.settle.propose(grid, now) {
            Proposal::Apply(size) => Some(size),
            Proposal::Wait(at) => {
                if self.settle_timer.as_ref().is_none_or(|(armed, _)| *armed != at) {
                    let delay = at.saturating_duration_since(now);
                    let timer = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(delay).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                    self.settle_timer = Some((at, timer));
                }
                self.settle.due(now)
            }
            Proposal::Nothing => None,
        };
        if let (Some(size), Ok(session)) = (settled, &mut self.session) {
            session.resize(size);
            self.resizes += 1;
            self.settle_timer = None;
        }
        self.grid = self.settle.applied.unwrap_or(grid);
    }

    /// The cell under a window position, if the grid has been laid out.
    fn cell(&self, position: gpui::Point<Pixels>) -> Option<CellPoint> {
        let bounds = self.grid_bounds?;
        let local = position - bounds.origin;
        let cell_width = self.cell_width?;
        let (x, y) = (f32::from(local.x), f32::from(local.y));
        Some(cell_at(x, y, cell_width, self.row_height, self.grid.columns, self.grid.lines))
    }

    /// ⌘ pressed or let go: the link under the pointer is looked for, or no longer shown.
    fn modifiers_changed(&mut self, modifiers: gpui::Modifiers, cx: &mut Context<Self>) {
        let held = modifiers.platform;
        if held == self.link.command {
            return;
        }
        self.link.command = held;
        if held {
            self.look_for_link(false, cx);
        } else if self.link.found.take().is_some() {
            cx.notify();
        }
    }

    /// Asks what the pointer is over, unless the link shown already covers it (or `again`, when
    /// the screen changed under it). The answer replaces the link shown when it comes.
    fn look_for_link(&mut self, again: bool, cx: &mut Context<Self>) {
        let (Some(at), Ok(session)) = (self.link.at, &self.session) else { return };
        if !self.link.command || (!again && self.link.covers(at)) {
            return;
        }
        let text = session.text_line(at.line);
        let Some(index) = text.index_at(at.line as i32, at.column) else {
            if self.link.found.take().is_some() {
                cx.notify();
            }
            return;
        };
        let (folder, home) = (session.folder(), std::env::home_dir());
        self.link.asked += 1;
        let asked = self.link.asked;
        let finding = cx.background_executor().spawn(async move {
            let link = links::find(&text, index, folder.as_deref(), home.as_deref(), links::kind_on_disk)?;
            Some((text.spans(link.chars), link.opens))
        });
        self.link._finding = Some(cx.spawn(async move |this, cx| {
            let found = finding.await;
            let _ = this.update(cx, |view, cx| {
                if view.link.asked == asked && view.link.command && view.link.found != found {
                    view.link.found = found;
                    cx.notify();
                }
            });
        }));
    }

    /// Opens what a link names: a folder in Finder, a URL in the browser, a file in the reader
    /// beside the pane (the space opens it).
    fn open_link(&self, opens: &Opens, cx: &mut Context<Self>) {
        match opens {
            Opens::Folder(path) => cx.open_with_system(path),
            Opens::Url(url) => cx.open_url(url),
            Opens::File { path, line, column } => {
                cx.emit(OpenFile { path: path.clone(), line: *line, column: *column })
            }
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.button == MouseButton::Left {
            window.focus(&self.focus, cx);
        }
        // ⌘-click on a link opens it, and is nothing else: no selection, nothing told the program.
        if event.button == MouseButton::Left
            && event.modifiers.platform
            && let Some(at) = self.cell(event.position)
            && self.link.covers(at)
            && let Some((_, opens)) = &self.link.found
        {
            self.open_link(opens, cx);
            return;
        }
        let (Some(at), Some(button)) = (self.cell(event.position), term_button(event.button)) else { return };
        let Ok(session) = &self.session else { return };
        self.pointer.moved_to(at);
        let mods = mods_of(event.modifiers);
        if reports_mouse(self.modes, event.modifiers.shift) {
            let report = MouseEvent { action: MouseAction::Press(button), line: at.line, column: at.column, mods };
            if let Some(bytes) = keys::mouse(report, self.modes) {
                session.write(bytes);
            }
            self.pressed = Some((button, true));
        } else if button == TermButton::Left {
            session.select(at, selection_kind(event.click_count));
            self.pressed = Some((button, false));
            cx.notify();
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        // A move carries the modifiers too: ⌘ pressed while another app had the keyboard counts.
        self.modifiers_changed(event.modifiers, cx);
        let Some(at) = self.cell(event.position) else { return };
        if !self.pointer.moved_to(at) {
            return;
        }
        self.link.at = Some(at);
        self.look_for_link(false, cx);
        let Ok(session) = &self.session else { return };
        let mods = mods_of(event.modifiers);
        let report = |action| keys::mouse(MouseEvent { action, line: at.line, column: at.column, mods }, self.modes);
        match self.pressed {
            Some((button, true)) => {
                if let Some(bytes) = report(MouseAction::Drag(button)) {
                    session.write(bytes);
                }
            }
            Some((_, false)) => {
                session.extend_selection(at);
                cx.notify();
            }
            None if self.modes.mouse == MouseMode::Motion => {
                if let Some(bytes) = report(MouseAction::Move) {
                    session.write(bytes);
                }
            }
            None => {}
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((button, reported)) = self.pressed.take() else { return };
        let Ok(session) = &self.session else { return };
        if reported {
            let at = self.cell(event.position).unwrap_or(CellPoint { line: 0, column: 0, right_half: false });
            let mods = mods_of(event.modifiers);
            let release = MouseEvent { action: MouseAction::Release(button), line: at.line, column: at.column, mods };
            if let Some(bytes) = keys::mouse(release, self.modes) {
                session.write(bytes);
            }
        } else {
            match session.selected_text() {
                // A selection let go of is copied, as in pi (David, 9 December 2026): no ⌘C.
                Some(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.copied = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(crate::theme::motion::COPIED_SAID).await;
                        let _ = this.update(cx, |view, cx| {
                            view.copied = None;
                            cx.notify();
                        });
                    }));
                    cx.notify();
                }
                // A click without a drag selects nothing: it clears what was selected.
                None => {
                    session.clear_selection();
                    cx.notify();
                }
            }
        }
    }

    fn scroll_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Ok(session)) = (self.cell(event.position), &self.session) else { return };
        let pixels = match event.delta {
            ScrollDelta::Pixels(delta) => f32::from(delta.y),
            ScrollDelta::Lines(delta) => delta.y * self.row_height,
        };
        let lines = self.scroll_lines.take(pixels, self.row_height);
        match wheel(lines, at, mods_of(event.modifiers), self.modes) {
            Wheel::Report(bytes) | Wheel::Keys(bytes) => {
                session.write(bytes);
            }
            Wheel::Scroll(0) => {}
            Wheel::Scroll(lines) => {
                session.scroll(lines);
                cx.notify();
            }
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.session.as_ref().ok().and_then(Session::selected_text) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// ⌘V: text as it is, copied files as their paths, an image as the path of a file holding it,
    /// saved off the UI thread (`crate::paste`).
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        match cx.read_from_clipboard().and_then(crate::paste::of) {
            Some(Pasted::Text(text)) => self.paste_text(&text),
            Some(Pasted::Image(image)) => {
                let folder = self.pasted_folder.clone();
                let saving = cx.background_executor().spawn(async move {
                    atelier_core::pasted::save(&image.bytes, image.format.extension(), image.id, &folder)
                });
                cx.spawn(async move |this, cx| {
                    let saved = saving.await;
                    this.update(cx, |view, cx| match saved {
                        Ok(path) => view.paste_text(&atelier_core::pasted::line(&[path])),
                        Err(why) => cx.emit(NotPasted(format!("could not save it: {why}"))),
                    })
                })
                .detach();
            }
            None => {}
        }
    }

    fn paste_text(&mut self, text: &str) {
        if let Ok(session) = &self.session {
            session.paste(text);
            self.blink_shown = true;
        }
    }

    /// What find says beside its field (`2 of 3`, `no matches`), while it is open.
    #[cfg(test)]
    pub fn find_said(&self) -> Option<String> {
        self.find.as_ref().map(|bar| find_words(&bar.phrase, bar.found.len(), bar.current))
    }

    /// ⌘F: opens find, or gives its field the keyboard again, its phrase selected.
    fn open_find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            let input = cx.new(|cx| crate::form::input(InputState::new(window, cx).placeholder("find")));
            let events = cx.subscribe(&input, |view, _, event: &InputEvent, cx| match event {
                InputEvent::Change => view.search(cx),
                InputEvent::PressEnter { shift, .. } => view.step(!*shift, cx),
                _ => {}
            });
            self.find = Some(FindBar {
                input,
                found: Vec::new(),
                current: None,
                phrase: String::new(),
                searching: false,
                again: false,
                _events: events,
            });
        }
        if let Some(bar) = &self.find {
            let input = bar.input.clone();
            input.update(cx, |input, cx| input.select_all(window, cx));
            window.focus(&input.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    /// Shows `phrase`'s `nth` place (oldest first), as search found it there: selected, and
    /// brought into view when it is out of it; no find bar. Found off the UI thread.
    pub fn show_at(&mut self, phrase: &str, nth: usize, cx: &mut Context<Self>) {
        let Some(reader) = self.reader() else { return };
        let phrase = phrase.to_string();
        let finding = cx.background_executor().spawn(async move { reader.find(&phrase) });
        cx.spawn(async move |view, cx| {
            let found = finding.await;
            let _ = view.update(cx, |view, cx| {
                // Output since search read it may have moved it on: the nearest there is.
                let (Ok(session), Some(last)) = (&view.session, found.len().checked_sub(1)) else { return };
                session.show_found(&found[nth.min(last)]);
                cx.notify();
            });
        })
        .detach();
    }

    /// Escape or its ×: find closes, the place shown kept selected, the keyboard back to the pane.
    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.found_lit.clear();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Output came with find open: it finds again once `REFIND` has passed, however much output
    /// came meanwhile.
    fn refind_after_output(&mut self, cx: &mut Context<Self>) {
        if self.find.is_none() || self.refinding.is_some() {
            return;
        }
        self.refinding = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(crate::theme::motion::REFIND).await;
            let _ = view.update(cx, |view, cx| {
                view.refinding = None;
                view.search(cx);
            });
        }));
    }

    /// Finds the phrase off the UI thread: one search at a time, and one more after it for
    /// whatever changed meanwhile.
    fn search(&mut self, cx: &mut Context<Self>) {
        let (Some(bar), Ok(session)) = (&mut self.find, &self.session) else { return };
        if bar.searching {
            bar.again = true;
            return;
        }
        bar.searching = true;
        let phrase = bar.input.read(cx).value().to_string();
        let finder = session.reader();
        let finding = cx.background_executor().spawn({
            let phrase = phrase.clone();
            async move { finder.find(&phrase) }
        });
        cx.spawn(async move |view, cx| {
            let found = finding.await;
            let _ = view.update(cx, |view, cx| view.found(phrase, found, cx));
        })
        .detach();
    }

    /// A search done: a new phrase shows its newest place; the same phrase, found again after
    /// output, keeps its place and the view where it is.
    fn found(&mut self, phrase: String, found: Vec<Found>, cx: &mut Context<Self>) {
        let (Some(bar), Ok(session)) = (&mut self.find, &self.session) else { return };
        bar.searching = false;
        let new_phrase = phrase != bar.phrase;
        bar.current = match bar.current {
            _ if found.is_empty() => None,
            Some(at) if !new_phrase => Some(at.min(found.len() - 1)),
            _ => Some(found.len() - 1),
        };
        (bar.found, bar.phrase) = (found, phrase);
        if new_phrase {
            match bar.current {
                Some(at) => session.show_found(&bar.found[at]),
                None => session.clear_selection(),
            }
        }
        let again = std::mem::take(&mut bar.again);
        cx.notify();
        if again {
            self.search(cx);
        }
    }

    /// The next place found (`forward`, ⌘G, ↵) or the one before (⌥⌘G, ⇧↵), round at either end.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (Some(bar), Ok(session)) = (&mut self.find, &self.session) else { return };
        let count = bar.found.len();
        if count == 0 {
            return;
        }
        let at = match bar.current {
            None => count - 1,
            Some(at) if forward => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
        };
        bar.current = Some(at);
        session.show_found(&bar.found[at]);
        cx.notify();
    }

    /// Find's bar, over the pane's top right (`atelier-find`).
    fn find_bar(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let bar = self.find.as_ref()?;
        fn button(selector: &'static str, icon: &'static str) -> gpui::Stateful<gpui::Div> {
            crate::chrome::icon_button_sized(selector.into(), selector.into(), icon, layout::FIND_ICON)
        }
        let bar = div()
            .id("find-bar")
            .debug_selector(|| "find-bar".into())
            .absolute()
            .top(px(layout::FIND_TOP))
            .right(px(layout::FIND_RIGHT))
            .flex()
            .items_center()
            .gap(px(layout::FIND_GAP))
            .py(px(layout::FIND_PAD.0))
            .pl(px(layout::FIND_PAD.1))
            .pr(px(layout::FIND_PAD.0))
            .bg(colour::SELECTED)
            .border(px(layout::HAIRLINE))
            .border_color(colour::BORDER)
            .rounded(px(layout::FIND_RADIUS))
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            // A click on it is not a selection in the pane under it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    view.close_find(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().w(px(layout::FIND_FIELD_WIDTH)).text_color(colour::TEXT).child(Input::new(&bar.input)))
            .child(div().debug_selector(|| "find-count".into()).child(find_words(
                &bar.phrase,
                bar.found.len(),
                bar.current,
            )))
            .child(
                div()
                    .flex()
                    .child(
                        crate::hints::hinted(
                            button("find-previous", "icons/chevron-up.svg"),
                            "find-previous",
                            crate::keymap::Command::FindPrevious,
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.step(false, cx))),
                    )
                    .child(
                        crate::hints::hinted(
                            button("find-next", "icons/chevron-down.svg"),
                            "find-next",
                            crate::keymap::Command::FindNext,
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.step(true, cx))),
                    )
                    .child(
                        button("find-close", "icons/close.svg")
                            .on_click(cx.listener(|view, _, window, cx| view.close_find(window, cx))),
                    ),
            );
        Some(bar.into_any_element())
    }

    /// The images drawn this frame: where, and whether decoded (`ready`, `decoding`, `failed`).
    #[cfg(test)]
    fn images_drawn(&self) -> Vec<(Bounds<Pixels>, &'static str)> {
        let state = |decoded: &Decoded<_>| match decoded {
            Decoded::Ready(_) => "ready",
            Decoded::Decoding => "decoding",
            Decoded::Failed => "failed",
        };
        self.images_shown.iter().map(|shown| (shown.bounds, state(&shown.decoded))).collect()
    }

    /// The images on screen now, from the rows' image cells: where each is drawn, its pixels
    /// decoded off the UI thread the first time it shows. Nothing to do without image cells.
    fn show_images(&mut self, grid: Bounds<Pixels>, cell_width: f32, cx: &mut Context<Self>) {
        self.images_shown.clear();
        let Ok(session) = &self.session else { return };
        let rows = self.rows.iter().enumerate().map(|(line, row)| (line, row.tiles.as_slice()));
        for anchor in images::anchors(rows) {
            // A placement or image no longer kept draws nothing; its cells are blank.
            let Some(placed) = session.placed(anchor.placement) else { continue };
            let key = placed.image.key;
            if self.images.start(key) {
                decode(key, placed.image.png.clone(), cx);
            }
            let origin = point(
                grid.origin.x + px(cell_width * anchor.column as f32),
                grid.origin.y + px(self.row_height * anchor.line as f32),
            );
            let size = gpui_size(px(cell_width * placed.columns as f32), px(self.row_height * placed.rows as f32));
            let decoded = self.images.get(key).unwrap_or(Decoded::Decoding);
            self.images_shown.push(ShownImage { key, bounds: Bounds::new(origin, size), decoded });
        }
    }

    /// The places find found that show on screen now, the one shown marked: lit from find's own
    /// state, so a line the program redraws (a shell's line editor clears it, and the emulator's
    /// selection with it) stays lit.
    fn show_found(&mut self) {
        self.found_lit.clear();
        let Some(bar) = &self.find else { return };
        let spans = screen::found_on_screen(&bar.found, self.scrolled, self.rows.len(), self.grid.columns);
        self.found_lit = spans.into_iter().map(|(at, line, span)| (line, span, Some(at) == bar.current)).collect();
    }

    /// Tells the session a cell's size in device pixels when it changes: what a program asking
    /// learns, and what it sizes images by.
    fn tell_cell_size(&mut self, cell_width: f32, scale: f32) {
        let Ok(session) = &self.session else { return };
        let device = |logical: f32| (logical * scale).round().clamp(1.0, f32::from(u16::MAX)) as u16;
        let told = (device(cell_width), device(self.row_height));
        if self.cell_told != Some(told) {
            self.cell_told = Some(told);
            session.set_cell_size(told.0, told.1);
        }
    }

    fn cell_width(&mut self, window: &mut Window) -> f32 {
        *self.cell_width.get_or_insert_with(|| {
            let font_id = window.text_system().resolve_font(&font(text::FAMILY));
            let size = px(self.text_size);
            window
                .text_system()
                .advance(font_id, size, 'm')
                .map_or(self.text_size * crate::theme::text::ADVANCE, |advance| f32::from(advance.width))
        })
    }
}

impl EventEmitter<Exited> for TerminalView {}
impl EventEmitter<Renamed> for TerminalView {}
impl EventEmitter<Bell> for TerminalView {}

/// The header's name for a pane: the program's file name, or your shell's when it runs the login
/// shell.
fn header_title(program: Option<&str>) -> SharedString {
    let shell = std::env::var("SHELL").ok();
    let path = program.or(shell.as_deref()).unwrap_or("shell");
    path.rsplit('/').next().unwrap_or(path).to_string().into()
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The pane's agent: its dot before the name, what it said at the right (`thinking`).
        let agent_dot = self.agent.as_ref().map(|agent| {
            let state = DotState::of_agent(agent);
            let id = SharedString::from(format!("pane-agent-{}", cx.entity_id()));
            div().debug_selector(|| "pane-agent".into()).child(dot(state, id, cx.reduce_motion()))
        });
        // In a strip of tabs, the strip says all this.
        let header = (!self.in_strip).then(|| {
            let header = crate::pane::header()
                .on_mouse_down(MouseButton::Left, cx.listener(|view, _, window, cx| window.focus(&view.focus, cx)))
                .children(agent_dot);
            match self.rename_field(cx) {
                Some(field) => header.child(field),
                // At the right: what its agent is doing, else the command running at the prompt.
                None => header.child(crate::pane::name(self.header_name())).children(self.header_right_element()),
            }
        });
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .p(px(terminal::PADDING))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .when(self.link.found.is_some(), |body| body.cursor_pointer())
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            // A button released outside the pane still ends its press, or the program would keep
            // seeing it held.
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll_wheel))
            .relative();
        let find_bar = self.find_bar(cx);
        let body = match &self.session {
            Err(why) => body.child(div().text_color(colour::FAILED).text_size(px(text::META)).child(why.clone())),
            Ok(_) => body.child(Grid { view: cx.entity() }).children(self.exit_code.map(|code| {
                div()
                    .flex_none()
                    .text_size(px(text::META))
                    .line_height(relative(text::LINE_HEIGHT))
                    .text_color(colour::TEXT_SECONDARY)
                    .child(format!("exited · {code}"))
            })),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colour::GROUND)
            .track_focus(&self.focus)
            .key_context("Terminal")
            .on_key_down(cx.listener(Self::key_down))
            // Modifier changes travel the focus path: heard here, at the pane's root. A pane
            // without the keyboard hears ⌘ with the pointer's next move.
            .on_modifiers_changed(cx.listener(|view, event: &gpui::ModifiersChangedEvent, _, cx| {
                view.modifiers_changed(event.modifiers, cx)
            }))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::clear_pane))
            .on_action(cx.listener(Self::clear_screen))
            .on_action(cx.listener(Self::open_find))
            .on_action(cx.listener(|view, _: &FindNext, _, cx| view.step(true, cx)))
            .on_action(cx.listener(|view, _: &FindPrevious, _, cx| view.step(false, cx)))
            .children(header)
            .child(body.children(find_bar))
    }
}

/// The grid itself: sized by its parent, it fits the terminal to its bounds and paints the rows.
struct Grid {
    view: Entity<TerminalView>,
}

impl Element for Grid {
    type RequestLayoutState = ();
    type PrepaintState = Option<Instant>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_grow = 1.;
        style.min_size.height = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Instant> {
        let started = Instant::now();
        self.view.update(cx, |view, cx| {
            let cell_width = view.cell_width(window);
            let grid =
                size::fit(f32::from(bounds.size.width), f32::from(bounds.size.height), cell_width, view.row_height);
            view.grid_bounds = Some(bounds);
            view.fit(grid, cx);
            view.tell_cell_size(cell_width, window.scale_factor());
            let Ok(session) = &mut view.session else { return };
            let frame = session.frame();
            if view.apply(frame) {
                // What is on screen moved under a link being shown: it is looked for again.
                if view.link.command {
                    view.look_for_link(true, cx);
                }
                // Output, or a command's start or end: what runs may have changed.
                view.check_running(cx);
            }
            for row in &mut view.rows {
                if row.shaped.is_none() {
                    let text_size = view.text_size;
                    // What fills its cell is drawn, not shaped: out of the text, kept with its colour.
                    let mut drawn = Vec::new();
                    let shaped = row.runs.iter().map(|run| {
                        let (text, taken) = atelier_terminal::drawn::take_out(&run.text, run.column, run.wide);
                        drawn.extend(taken.into_iter().map(|(column, c)| (column, c, run.foreground)));
                        shape(run, text, cell_width, text_size, window)
                    });
                    row.shaped = Some(shaped.collect());
                    row.drawn = drawn;
                }
            }
            view.show_images(bounds, cell_width, cx);
            view.show_found();
        });
        self.view.read(cx).log_frames.then_some(started)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint_started: &mut Option<Instant>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // A size still settling keeps the old grid: it must not paint into the next pane.
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.paint_rows(bounds, prepaint_started, window, cx);
        });
    }
}

impl Grid {
    fn paint_rows(
        &mut self,
        bounds: Bounds<Pixels>,
        prepaint_started: &mut Option<Instant>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let painting = Instant::now();
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);

        // Painting text needs the app mutably, so the rows leave the view while they are painted,
        // and go back after: no copy.
        let (rows, selection, cursor, cell_width, blink_shown, exit_code, marked) = self.view.update(cx, |view, _| {
            let cell_width = view.cell_width.unwrap_or(view.text_size * crate::theme::text::ADVANCE);
            let (rows, selection) = (std::mem::take(&mut view.rows), std::mem::take(&mut view.selection));
            (rows, selection, view.cursor, cell_width, view.blink_shown, view.exit_code, view.marked.clone())
        });
        let mut drawn_shapes = self.view.update(cx, |view, _| std::mem::take(&mut view.drawn_shapes));
        let (text_size, row_height) = self.view.read_with(cx, |view, _| (view.text_size, px(view.row_height)));
        let cursor_height = px(terminal::cursor_height(text_size));
        let cell = |line: usize, column: usize, columns: usize| {
            Bounds::new(
                point(bounds.origin.x + px(cell_width * column as f32), bounds.origin.y + row_height * line as f32),
                gpui_size(px(cell_width * columns as f32), row_height),
            )
        };

        // Backgrounds on whole device pixels across: side by side, they meet on a pixel's edge,
        // so no ground shows between them where a column's edge falls inside a pixel.
        let scale = window.scale_factor();
        for (line, row) in rows.iter().enumerate() {
            for run in &row.runs {
                if let Some(background) = run.background {
                    let at = cell(line, run.column, run.columns);
                    let (left, right) = drawn::pixel_span(f32::from(at.origin.x), f32::from(at.right()), scale);
                    let at = Bounds::new(point(px(left), at.origin.y), gpui_size(px(right - left), at.size.height));
                    window.paint_quad(fill(at, colour_of(background)));
                }
            }
        }
        // What find found: the place shown in the selection's wash, the others quieter.
        let found = self.view.read(cx).found_lit.clone();
        for (line, columns, current) in &found {
            let wash = if *current { terminal::SELECTION } else { terminal::FOUND };
            window.paint_quad(fill(cell(*line, columns.start, columns.len()), wash));
        }
        // Images over their cells' backgrounds, under the selection and text, as kitty draws them.
        let images = self.view.read(cx).images_shown.clone();
        for shown in &images {
            match &shown.decoded {
                Decoded::Ready(image) => {
                    // Its drawing is the atlas's; one that fails leaves its cells blank this frame.
                    let _ = window.paint_image(bounds, shown.bounds, Default::default(), image.clone(), 0, false);
                }
                Decoded::Failed => {
                    let top = shown.bounds.origin.y.max(bounds.origin.y);
                    let note = image_note(text_size, window);
                    let _ =
                        note.paint(point(shown.bounds.origin.x, top), row_height, TextAlign::Left, None, window, cx);
                }
                Decoded::Decoding => {}
            }
        }
        for (line, columns) in &selection {
            window.paint_quad(fill(cell(*line, columns.start, columns.len()), terminal::SELECTION));
        }
        for (line, row) in rows.iter().enumerate() {
            for (x, shaped) in row.shaped.iter().flatten() {
                let origin = point(bounds.origin.x + *x, bounds.origin.y + row_height * line as f32);
                // A glyph the font cannot draw leaves its cell empty; nothing to report per frame.
                let _ = shaped.paint(origin, row_height, TextAlign::Left, None, window, cx);
            }
            for (column, c, foreground) in &row.drawn {
                paint_drawn(*c, cell(line, *column, 1), colour_of(*foreground), &mut drawn_shapes, window);
            }
        }

        // ⌘ held over a link: a blue hairline at the foot of its text, on each line it covers.
        let link = self.view.read(cx).link.found.as_ref().map(|(spans, _)| spans.clone()).unwrap_or_default();
        let foot = (row_height + cursor_height) / 2. - px(layout::HAIRLINE);
        for (line, columns) in link {
            let Ok(line) = usize::try_from(line) else { continue };
            if line < rows.len() {
                let under = cell(line, columns.start, columns.len());
                let hairline = Bounds::new(
                    point(under.origin.x, under.origin.y + foot),
                    gpui_size(under.size.width, px(layout::HAIRLINE)),
                );
                window.paint_quad(fill(hairline, colour::YOU));
            }
        }

        let focused = focus.is_focused(window);
        // A program can ask for a steady cursor; it then never blinks.
        let blinking_off = !blink_shown && cursor.is_some_and(|cursor| cursor.blinking);
        let mut cursor_bounds = None;
        if let Some(cursor) = cursor.filter(|_| exit_code.is_none() && !blinking_off) {
            let wide = rows.get(cursor.line).is_some_and(|row| {
                row.runs.iter().any(|run| run.wide && (run.column..run.column + run.columns).contains(&cursor.column))
            });
            let cell = cell(cursor.line, cursor.column, if wide { 2 } else { 1 });
            let block_top = cell.origin.y + (row_height - cursor_height) / 2.;
            let block = Bounds::new(point(cell.origin.x, block_top), gpui_size(cell.size.width, cursor_height));
            let cursor_colour = Hsla::from(colour::YOU);
            match (cursor.shape, focused) {
                (CursorShape::Block, true) => window.paint_quad(fill(block, cursor_colour)),
                (CursorShape::Beam, true) => window.paint_quad(fill(
                    Bounds::new(block.origin, gpui_size(px(terminal::CURSOR_BAR), block.size.height)),
                    cursor_colour,
                )),
                (CursorShape::Underline, true) => window.paint_quad(fill(
                    Bounds::new(
                        point(block.origin.x, block.bottom() - px(terminal::CURSOR_BAR)),
                        gpui_size(block.size.width, px(terminal::CURSOR_BAR)),
                    ),
                    cursor_colour,
                )),
                // Unfocused, or a program asked for it: a hollow block.
                _ => window.paint_quad(outline(block, cursor_colour, gpui::BorderStyle::Solid)),
            }
            cursor_bounds = Some(cell);
        }
        // What an input method is composing sits at the cursor, underlined, until it commits.
        if let (Some(text), Some(cursor)) = (marked, cursor) {
            let run = Run {
                column: cursor.column,
                columns: text.chars().count(),
                text,
                foreground: terminal::PALETTE.foreground,
                background: None,
                bold: false,
                italic: false,
                underline: true,
                strikeout: false,
                wide: false,
            };
            window.paint_quad(fill(cell(cursor.line, run.column, run.columns), colour::GROUND));
            let (x, shaped) = shape(&run, run.text.clone(), cell_width, text_size, window);
            let origin = point(bounds.origin.x + x, bounds.origin.y + row_height * cursor.line as f32);
            let _ = shaped.paint(origin, row_height, TextAlign::Left, None, window, cx);
        }

        if let Some(started) = prepaint_started {
            let prepare = painting.duration_since(*started);
            let resizes = self.view.read(cx).resizes();
            eprintln!("atelier: frame prepare {prepare:?}, paint {:?}, {resizes} resizes so far", painting.elapsed());
        }
        self.view.update(cx, |view, _| {
            view.rows = rows;
            view.drawn_shapes = drawn_shapes;
            view.selection = selection;
            view.cursor_bounds = cursor_bounds;
        });
    }
}

/// A character that fills its cell, drawn as its shapes (`atelier_terminal::drawn`) in `cell`.
fn paint_drawn(c: char, cell: Bounds<Pixels>, colour: Hsla, kept: &mut drawn::Cache, window: &mut Window) {
    use atelier_terminal::drawn::Shape;
    let sized = drawn::Cell {
        origin: (f32::from(cell.origin.x), f32::from(cell.origin.y)),
        width: f32::from(cell.size.width),
        height: f32::from(cell.size.height),
        scale: window.scale_factor(),
        line: terminal::BOX_LINE,
    };
    let at = |(x, y): (f32, f32)| point(cell.origin.x + px(x), cell.origin.y + px(y));
    for shape in kept.get(c, sized).iter() {
        let path = match shape.clone() {
            Shape::Rect { x, y, width, height } => {
                window.paint_quad(fill(Bounds::new(at((x, y)), gpui_size(px(width), px(height))), colour));
                continue;
            }
            Shape::Shade(strength) => {
                window.paint_quad(fill(cell, Hsla { a: colour.a * strength, ..colour }));
                continue;
            }
            Shape::Polygon(corners) => {
                let mut path = gpui::PathBuilder::fill();
                path.add_polygon(&corners.into_iter().map(at).collect::<Vec<_>>(), true);
                path
            }
            Shape::Line { points, width } => {
                let mut path = gpui::PathBuilder::stroke(px(width));
                path.add_polygon(&points.into_iter().map(at).collect::<Vec<_>>(), false);
                path
            }
        };
        // A shape the path builder cannot take is left out of this frame; nothing to report.
        if let Ok(path) = path.build() {
            window.paint_path(path, colour);
        }
    }
}

/// One run as shaped text, every glyph pinned to its cells: `text`, the run's with its drawn
/// characters taken out.
fn shape(run: &Run, text: String, cell_width: f32, text_size: f32, window: &mut Window) -> (Pixels, ShapedLine) {
    let foreground = colour_of(run.foreground);
    let line = |thickness: f32| (px(thickness), Some(foreground));
    let text_run = TextRun {
        len: text.len(),
        font: Font {
            weight: if run.bold { text::SEMIBOLD } else { text::REGULAR },
            style: if run.italic { FontStyle::Italic } else { FontStyle::Normal },
            ..font(text::FAMILY)
        },
        color: foreground,
        background_color: None,
        underline: run.underline.then(|| {
            let (thickness, color) = line(layout::HAIRLINE);
            UnderlineStyle { thickness, color, wavy: false }
        }),
        strikethrough: run.strikeout.then(|| {
            let (thickness, color) = line(layout::HAIRLINE);
            StrikethroughStyle { thickness, color }
        }),
    };
    let glyph_width = px(cell_width * if run.wide { 2.0 } else { 1.0 });
    let shaped =
        window.text_system().shape_line(SharedString::from(text), px(text_size), &[text_run], Some(glyph_width));
    (px(cell_width * run.column as f32), shaped)
}

fn term_button(button: MouseButton) -> Option<TermButton> {
    match button {
        MouseButton::Left => Some(TermButton::Left),
        MouseButton::Middle => Some(TermButton::Middle),
        MouseButton::Right => Some(TermButton::Right),
        _ => None,
    }
}

fn mods_of(modifiers: gpui::Modifiers) -> Mods {
    Mods { shift: modifiers.shift, alt: modifiers.alt, ctrl: modifiers.control }
}

/// What an image that could not be decoded says in its cells, quiet.
fn image_note(text_size: f32, window: &mut Window) -> ShapedLine {
    let note = "image could not be shown";
    let run = TextRun {
        len: note.len(),
        font: font(text::FAMILY),
        color: colour::TEXT_SECONDARY.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().shape_line(note.into(), px(text_size), &[run], None)
}

/// Decodes an image's PNG off the UI thread, then keeps it; what that pushes out of the cache is
/// freed from the atlas.
fn decode(key: u64, png: Arc<[u8]>, cx: &mut Context<TerminalView>) {
    let renderer = cx.svg_renderer();
    let decoding = cx.background_executor().spawn(async move {
        // One that would decode past the pane's bound is not decoded: its cells say so.
        let size = atelier_terminal::graphics::png_size(&png)?;
        images::decodes_within_bound(size).then(|| images::decode(&png, gpui::ImageFormat::Png, renderer))?
    });
    cx.spawn(async move |view, cx| {
        let decoded = decoding.await;
        let _ = view.update(cx, |view, cx| {
            let on_screen: Vec<u64> = view.images_shown.iter().map(|shown| shown.key).collect();
            for freed in view.images.finish(key, decoded, &on_screen) {
                cx.drop_image(freed, None);
            }
            cx.notify();
        });
    })
    .detach();
}

fn colour_of(rgb: u32) -> Hsla {
    Hsla::from(hex(rgb))
}

/// Text from the keyboard and the input method goes straight to the program. A terminal has no
/// editable text of its own, so there is nothing to select or mark.
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        // The only text a terminal has to give an input method is what it is composing.
        self.marked.as_deref().and_then(|marked| utf16_slice(marked, range))
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        self.send(text.as_bytes().to_vec());
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An input method is composing: shown at the cursor, sent when it commits.
        self.marked = (!text.is_empty()).then(|| text.to_string());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// The cell under a point of the grid (in pixels from its top left), and which half of it; points
/// outside the grid land on its nearest cell.
fn cell_at(x: f32, y: f32, cell_width: f32, row_height: f32, columns: usize, lines: usize) -> CellPoint {
    let index =
        |pixels: f32, size: f32, count: usize| ((pixels / size).max(0.0).floor() as usize).min(count.saturating_sub(1));
    let column = index(x, cell_width, columns);
    CellPoint { line: index(y, row_height, lines), column, right_half: x >= (column as f32 + 0.5) * cell_width }
}

/// Turns scroll distances in pixels into whole lines, carrying what is left over to the next one,
/// so a slow trackpad scroll still moves.
#[derive(Default)]
struct ScrollLines {
    remainder: f32,
}

impl ScrollLines {
    /// Lines to scroll for `pixels` of scrolling: positive is up, into history.
    fn take(&mut self, pixels: f32, row_height: f32) -> i32 {
        let total = self.remainder + pixels / row_height;
        let lines = total.trunc();
        self.remainder = total - lines;
        lines as i32
    }
}

/// Remembers the last cell the pointer was over, so each move off a cell happens once: macOS sends
/// many moves per cell, and programs expect a report only when the cell changes.
#[derive(Default)]
struct CellTracker {
    last: Option<CellPoint>,
}

impl CellTracker {
    /// Whether `at` differs from the last cell (halves included: a selection edge moves with them).
    fn moved_to(&mut self, at: CellPoint) -> bool {
        self.last.replace(at) != Some(at)
    }
}

/// The part of `text` between two UTF-16 offsets, as macOS's input methods count: `None` when an
/// offset falls outside the text or inside a character.
fn utf16_slice(text: &str, range: Range<usize>) -> Option<String> {
    // Byte offsets of every character boundary, with its UTF-16 offset.
    let mut boundaries = text.char_indices().scan(0, |units, (byte, c)| {
        let at = (*units, byte);
        *units += c.len_utf16();
        Some(at)
    });
    let ends = text.encode_utf16().count();
    let mut byte_at = |units: usize| match units == ends {
        true => Some(text.len()),
        false => boundaries.find(|(at, _)| *at == units).map(|(_, byte)| byte),
    };
    let start = byte_at(range.start)?;
    let end = byte_at(range.end)?;
    (start <= end).then(|| text[start..end].to_string())
}

/// What a turn of the wheel does.
#[derive(Debug, PartialEq, Eq)]
enum Wheel {
    /// The program asked for the mouse: it gets the wheel too.
    Report(Vec<u8>),
    /// A full-screen program without the mouse (`less`, `vim`): arrow keys, as in other terminals.
    Keys(Vec<u8>),
    /// History scrolls.
    Scroll(i32),
}

fn wheel(lines: i32, at: CellPoint, mods: Mods, modes: Modes) -> Wheel {
    let count = lines.unsigned_abs() as usize;
    if lines != 0 && modes.mouse != MouseMode::Off {
        let button = if lines > 0 { TermButton::WheelUp } else { TermButton::WheelDown };
        let event = MouseEvent { action: MouseAction::Press(button), line: at.line, column: at.column, mods };
        return Wheel::Report(keys::mouse(event, modes).unwrap_or_default().repeat(count));
    }
    if lines != 0 && modes.alt_screen && modes.alternate_scroll {
        let arrow = if lines > 0 { Key::Up } else { Key::Down };
        return Wheel::Keys(keys::encode(arrow, Mods::default(), modes).unwrap_or_default().repeat(count));
    }
    Wheel::Scroll(lines)
}

/// One click selects by character, two by word, three by line.
fn selection_kind(clicks: usize) -> SelectionKind {
    match clicks {
        0 | 1 => SelectionKind::Simple,
        2 => SelectionKind::Word,
        _ => SelectionKind::Line,
    }
}

/// Whether the mouse goes to the program: when it asked, unless Shift is held to select.
fn reports_mouse(modes: Modes, shift: bool) -> bool {
    modes.mouse != MouseMode::Off && !shift
}

/// When a grid size reaches the program: the first one at once, every later one once it has held
/// still for `motion::RESIZE_SETTLE`. A divider dragged across many cells, or a window resized
/// live, then costs the program one resize rather than one per cell crossed.
#[derive(Default)]
struct Settle {
    applied: Option<GridSize>,
    pending: Option<(GridSize, Instant)>,
}

#[derive(Debug, PartialEq, Eq)]
enum Proposal {
    /// Resize now.
    Apply(GridSize),
    /// Look again at this instant.
    Wait(Instant),
    /// Nothing to do.
    Nothing,
}

impl Settle {
    fn propose(&mut self, size: GridSize, now: Instant) -> Proposal {
        match (self.applied, self.pending) {
            (None, _) => {
                self.applied = Some(size);
                Proposal::Apply(size)
            }
            (Some(applied), _) if applied == size => {
                self.pending = None;
                Proposal::Nothing
            }
            (_, Some((pending, since))) if pending == size => Proposal::Wait(since + RESIZE_SETTLE),
            _ => {
                self.pending = Some((size, now));
                Proposal::Wait(now + RESIZE_SETTLE)
            }
        }
    }

    /// The size to apply now, if one has settled.
    fn due(&mut self, now: Instant) -> Option<GridSize> {
        let (size, since) = self.pending?;
        if now < since + RESIZE_SETTLE {
            return None;
        }
        self.pending = None;
        self.applied = Some(size);
        Some(size)
    }
}

/// Whether the cursor blinks: only where you would see it blink. Anything else holds it still, and
/// costs no repaint.
fn blinks(focused: bool, window_active: bool, reduce_motion: bool, running: bool) -> bool {
    focused && window_active && !reduce_motion && running
}

/// The terminal key a keystroke names, if any. Command combinations are the app's shortcuts.
/// ⌥← / ⌥→ and ⌘← / ⌘→ move the caret and ⌘⌫ deletes to the line's start, as in any Mac terminal
/// (`keys::line_editing`), with only that modifier held: ⌥⌘← / ⌥⌘→ stay the space's (focus a pane).
fn caret_key(keystroke: &Keystroke) -> Option<&'static [u8]> {
    let held = keystroke.modifiers;
    if held.shift || held.control || held.function {
        return None;
    }
    keys::line_editing(named_key(&keystroke.key)?, held.alt, held.platform)
}

fn terminal_key(keystroke: &Keystroke) -> Option<(Key, Mods)> {
    let modifiers = keystroke.modifiers;
    if modifiers.platform {
        return None;
    }
    let key = named_key(&keystroke.key)?;
    Some((key, Mods { shift: modifiers.shift, alt: modifiers.alt, ctrl: modifiers.control }))
}

/// The terminal key a keystroke's key name stands for (`left`, `f5`, `a`); `None` for one the
/// terminal does not send.
fn named_key(name: &str) -> Option<Key> {
    Some(match name {
        "enter" => Key::Enter,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "escape" => Key::Escape,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "insert" => Key::Insert,
        "delete" => Key::Delete,
        "space" => Key::Char(' '),
        name => match name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
            Some(n @ 1..=12) => Key::F(n),
            Some(_) => return None,
            None => {
                let mut chars = name.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Key::Char(c),
                    _ => return None,
                }
            }
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use std::time::Duration;

    /// The text on screen, row by row, as the view last took it in.
    fn screen(view: &Entity<TerminalView>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |view, _| {
            view.rows
                .iter()
                .map(|row| row.runs.iter().map(|run| run.text.as_str()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// Lets the program run and the window redraw until `done` holds, for up to five seconds.
    fn wait_for(
        view: &Entity<TerminalView>,
        cx: &mut VisualTestContext,
        done: impl Fn(&Entity<TerminalView>, &mut VisualTestContext) -> bool,
    ) -> bool {
        for _ in 0..500 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if done(view, cx) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[gpui::test]
    fn an_integrated_shell_is_handed_the_first_line_to_run_after_its_startup_files(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        // A shell that reads the integration: here one that says what it was handed.
        let program = (
            "/bin/sh".to_string(),
            vec!["-c".to_string(), "echo \"handed $ATELIER_FIRST_PROMPT\"; sleep 5".to_string()],
        );
        cx.update(|cx| cx.set_global(ShellStart { program, env: HashMap::new(), integrated: true }));
        let (view, cx) = cx.add_window_view(|window, cx| {
            TerminalView::restored(None, None, HashMap::new(), Vec::new(), Some("atl setup".into()), window, cx)
        });
        let handed = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.screen_text().contains("handed atl setup"))
        };
        assert!(wait_for(&view, cx, handed), "{}", view.read_with(cx, |view, _| view.screen_text()));
    }

    #[gpui::test]
    fn your_shell_starts_the_way_the_app_prepared_it(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let program = ("/bin/sh".to_string(), vec!["-c".to_string(), "echo \"started $HOW\"; sleep 5".to_string()]);
        let env = [("HOW".to_string(), "prepared".to_string())].into();
        cx.update(|cx| cx.set_global(ShellStart { program, env, integrated: false }));
        let (view, cx) = cx.add_window_view(|window, cx| TerminalView::new(None, None, HashMap::new(), window, cx));
        let started = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.screen_text().contains("started prepared"))
        };
        assert!(wait_for(&view, cx, started), "{}", view.read_with(cx, |view, _| view.screen_text()));
        assert_eq!(view.read_with(cx, |view, _| view.title.clone()), header_title(None), "the header names your shell");
    }

    #[gpui::test]
    fn the_program_gets_the_task_s_environment(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let program =
            Some(("/bin/sh".to_string(), vec!["-c".to_string(), "echo \"task=$TASK_ID\"; sleep 5".to_string()]));
        let env = HashMap::from([("TASK_ID".to_string(), "fix-auth".to_string())]);
        let (view, cx) = cx.add_window_view(|window, cx| TerminalView::new(program, None, env, window, cx));
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains("task=fix-auth")), "{}", screen(&view, cx));
    }

    #[gpui::test]
    fn a_program_knows_which_app_s_socket_its_pane_reports_to(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = crate::test_support::SocketDir::new();
        let socket = crate::socket_server::AppSocket::start(&dir.socket()).unwrap();
        cx.update(|cx| cx.set_global(socket));
        let program =
            Some(("/bin/sh".to_string(), vec!["-c".to_string(), "echo \"at=$ATELIER_SOCKET\"; sleep 5".into()]));
        let (view, cx) = cx.add_window_view(|window, cx| TerminalView::new(program, None, HashMap::new(), window, cx));
        let expected = format!("at={}", dir.socket().display());
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains(&expected)), "{}", screen(&view, cx));
    }

    #[gpui::test]
    fn a_running_command_is_in_the_header_and_told_to_the_space(cx: &mut TestAppContext) {
        // Output keeps coming after it starts: frames, each one a look at what runs.
        let script = "printf ready; sleep 0.3; printf '\\033]133;C;cmdline_url=cargo%%20test\\007'; \
                      for i in 1 2 3 4 5; do printf .; sleep 0.05; done; sleep 5";
        let (view, cx) = pane(script, "ready", cx);
        let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = told.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, changed: &RunningChanged, _| heard.borrow_mut().push(changed.0.clone()))
                .detach()
        });
        let shown = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.running_label())
        };
        assert!(wait_for(&view, cx, |view, cx| shown(view, cx).is_some_and(|label| label.starts_with("cargo test"))));
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains(".....")));
        assert!(cx.debug_bounds("pane-running").is_some());
        let told = told.borrow();
        assert_eq!(told.len(), 1, "told once, not every frame: {told:?}");
        assert_eq!(told[0].as_ref().and_then(|running| running.line.as_deref()), Some("cargo test"));
    }

    #[gpui::test]
    fn a_running_command_s_count_moves_on_with_no_output_to_draw_it(cx: &mut TestAppContext) {
        let script = "printf 'ready\\033]133;C;cmdline_url=sleep\\007'; sleep 5";
        let (view, cx) = pane(script, "ready", cx);
        let label = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.running_label())
        };
        assert!(wait_for(&view, cx, |view, cx| label(view, cx).is_some()));
        // Nothing more comes out: only the header's own timer draws it again, each second.
        let ticks = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.running_ticks);
        let before = ticks(cx);
        // Timers run on the test's clock: moved on as real time is.
        for _ in 0..22 {
            std::thread::sleep(Duration::from_millis(100));
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
        assert!(ticks(cx) >= before + 2, "drawn again at 1s and 2s: {} ticks", ticks(cx) - before);
    }

    #[gpui::test]
    fn a_bell_is_heard(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf ready; sleep 0.2; printf '\\a'; sleep 5", "ready", cx);
        let rang = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = rang.clone();
        cx.update(|_, cx| cx.subscribe(&view, move |_, _: &Bell, _| count.set(count.get() + 1)).detach());
        assert!(wait_for(&view, cx, |_, _| rang.get() > 0), "rang");
        assert_eq!(rang.get(), 1, "once");
    }

    /// A pane running `sh -c script`, focused, drawn once the screen shows `ready`.
    #[gpui::test]
    fn a_command_s_end_and_your_ctrl_c_are_told_even_unseen(cx: &mut TestAppContext) {
        let (view, cx) = pane(crate::test_support::MARKING_SHELL, "ready", cx);
        let ended = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let interrupted = std::rc::Rc::new(std::cell::Cell::new(0));
        let (heard, ctrl_c) = (ended.clone(), interrupted.clone());
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, ended: &CommandEnded, _| heard.borrow_mut().push(ended.0.exit)).detach();
            cx.subscribe(&view, move |_, _: &Interrupted, _| ctrl_c.set(ctrl_c.get() + 1)).detach();
        });
        view.update(cx, |view, _| view.type_into("exit 3\r"));
        // Never drawn meanwhile: a run kept out of view ends all the same.
        for _ in 0..300 {
            cx.run_until_parked();
            if !ended.borrow().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*ended.borrow(), [Some(3)]);
        cx.simulate_keystrokes("x ctrl-c");
        assert_eq!(interrupted.get(), 1, "only Ctrl-C");
    }

    #[gpui::test]
    fn a_run_s_pane_is_named_for_its_command_and_says_how_it_went(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf ready; sleep 5", "ready", cx);
        let start = std::time::Instant::now();
        let mut run = atelier_core::runs::Run::new("cargo test --workspace", None, start);
        view.update(cx, |view, cx| view.set_run(Some(run.clone()), cx));
        let (name, right) = view.read_with(cx, |view, _| view.header_words());
        assert_eq!(name, "cargo test --workspace");
        assert!(right.as_deref().is_some_and(|right| right.ends_with('s')), "its time: {right:?}");
        run.end(Some(101), start + Duration::from_millis(6_200));
        view.update(cx, |view, cx| view.set_run(Some(run.clone()), cx));
        assert_eq!(view.read_with(cx, |view, _| view.header_words()).1.as_deref(), Some("failed \u{b7} exit 101"));
        assert!(view.read_with(cx, |view, _| view.header_failed()), "in coral");
    }

    /// A 1 x 1 PNG, as base64; and a PNG's header with nothing after it, which no decoder takes.
    const DOT: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    const BROKEN: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAAAAAA";

    #[gpui::test]
    fn an_image_a_program_prints_is_drawn_over_its_cells_and_scrolls_with_them(cx: &mut TestAppContext) {
        // 2 x 2 cells after `ab`; then the screen scrolls up a line (`CSI S`).
        let script = format!(
            "printf 'ab\\033_Ga=T,f=100,c=2,r=2,q=2;{DOT}\\033\\\\done'; sleep 0.5; printf '\\033[Smoved'; sleep 5"
        );
        let (view, cx) = pane(&script, "done", cx);
        let drawn =
            |view: &Entity<TerminalView>, cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.images_drawn());
        assert!(wait_for(&view, cx, |view, cx| drawn(view, cx).first().is_some_and(|(_, state)| *state == "ready")));
        let (cell_width, row_height, grid) =
            view.read_with(cx, |view, _| (view.cell_width.unwrap(), view.row_height, view.grid_bounds.unwrap()));
        let expected = |line: f32| {
            Bounds::new(
                point(grid.origin.x + px(cell_width * 2.0), grid.origin.y + px(row_height * line)),
                gpui_size(px(cell_width * 2.0), px(row_height * 2.0)),
            )
        };
        assert_eq!(drawn(&view, cx), [(expected(0.0), "ready")], "over its cells, as many as it asked");
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains("moved")));
        assert_eq!(drawn(&view, cx), [(expected(-1.0), "ready")], "up a line with them, half out of view");
    }

    #[gpui::test]
    fn a_program_asking_a_cell_s_size_learns_the_one_measured_in_device_pixels(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf ready; sleep 0.5; printf '\\033[16t'; sleep 5", "ready", cx);
        let (cell_width, row_height) = view.read_with(cx, |view, _| (view.cell_width.unwrap(), view.row_height));
        let scale = cx.update(|window, _| window.scale_factor());
        let answer = format!("[6;{};{}t", (row_height * scale).round(), (cell_width * scale).round());
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains(&answer)), "{}", screen(&view, cx));
    }

    #[gpui::test]
    fn an_image_that_cannot_be_decoded_says_so_in_its_cells(cx: &mut TestAppContext) {
        let script = format!("printf '\\033_Ga=T,f=100,c=4,r=1,q=2;{BROKEN}\\033\\\\done'; sleep 5");
        let (view, cx) = pane(&script, "done", cx);
        let failed = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.images_drawn().iter().any(|(_, state)| *state == "failed"))
        };
        assert!(wait_for(&view, cx, failed));
    }

    #[gpui::test]
    fn an_image_refused_says_so_in_its_cells_even_when_its_program_asked_for_quiet(cx: &mut TestAppContext) {
        // `not a png`, base64.
        let script = "printf '\\033_Ga=T,f=100,c=4,r=1,q=2;bm90IGEgcG5n\\033\\\\done'; sleep 5";
        let (view, cx) = pane(script, "done", cx);
        let failed = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.images_drawn().iter().any(|(_, state)| *state == "failed"))
        };
        assert!(wait_for(&view, cx, failed));
    }

    fn pane<'a>(
        script: &str,
        ready: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<TerminalView>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        let program = Some(("/bin/sh".to_string(), vec!["-c".to_string(), script.to_string()]));
        let (view, cx) = cx.add_window_view(|window, cx| TerminalView::new(program, None, HashMap::new(), window, cx));
        cx.update(|window, cx| window.focus(&view.focus_handle(cx), cx));
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains(ready)), "{}", screen(&view, cx));
        (view, cx)
    }

    /// The window position of a cell's left edge, vertical middle.
    fn cell_position(
        view: &Entity<TerminalView>,
        cx: &mut VisualTestContext,
        line: usize,
        column: usize,
    ) -> gpui::Point<Pixels> {
        view.read_with(cx, |view, _| view.cell_point(line, column))
    }

    fn link_spans(view: &Entity<TerminalView>, cx: &mut VisualTestContext) -> Spans {
        view.read_with(cx, |view, _| view.link_spans())
    }

    #[gpui::test]
    fn holding_command_underlines_a_folder_that_exists_and_only_that(cx: &mut TestAppContext) {
        // `cat` runs in /usr: names on screen are relative to its folder.
        let (view, cx) = pane("cd /usr; printf 'see bin nothing-here /etc/hosts'; exec cat", "hosts", cx);
        let over_bin = cell_position(&view, cx, 0, 5);
        cx.simulate_mouse_move(over_bin, None, Modifiers::default());
        cx.simulate_modifiers_change(Modifiers::command());
        assert!(wait_for(&view, cx, |view, cx| link_spans(view, cx) == [(0, 4..7)]), "{:?}", link_spans(&view, cx));
        cx.simulate_modifiers_change(Modifiers::default());
        assert!(wait_for(&view, cx, |view, cx| link_spans(view, cx).is_empty()), "gone with the key");

        let over_nothing = cell_position(&view, cx, 0, 10);
        cx.simulate_modifiers_change(Modifiers::command());
        cx.simulate_mouse_move(over_nothing, None, Modifiers::command());
        for _ in 0..20 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(link_spans(&view, cx).is_empty(), "a name that is not there never lights up");
        // A file is a link too: a click asks the space to open it in the reader.
        let over_hosts = cell_position(&view, cx, 0, 24);
        cx.simulate_mouse_move(over_hosts, None, Modifiers::command());
        assert!(wait_for(&view, cx, |view, cx| link_spans(view, cx) == [(0, 21..31)]), "{:?}", link_spans(&view, cx));
        let asked = std::rc::Rc::new(std::cell::RefCell::new(None));
        let heard = asked.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, open: &OpenFile, _| *heard.borrow_mut() = Some(open.path.clone())).detach()
        });
        cx.simulate_click(over_hosts, Modifiers::command());
        assert_eq!(asked.borrow().as_deref(), Some(std::path::Path::new("/etc/hosts")));
    }

    #[gpui::test]
    fn command_click_opens_a_url_and_selects_nothing(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf 'go https://example.com/x now'; exec cat", "now", cx);
        let over = cell_position(&view, cx, 0, 8);
        cx.simulate_modifiers_change(Modifiers::command());
        cx.simulate_mouse_move(over, None, Modifiers::command());
        assert!(wait_for(&view, cx, |view, cx| !link_spans(view, cx).is_empty()));
        cx.simulate_click(over, Modifiers::command());
        assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/x"));
        assert_eq!(view.read_with(cx, |view, _| view.session.as_ref().ok().and_then(Session::selected_text)), None);
    }

    #[gpui::test]
    fn a_drag_selects_and_command_c_copies(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf 'copy this'; exec cat", "copy this", cx);
        let (from, to) = (cell_position(&view, cx, 0, 0), cell_position(&view, cx, 0, 3));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(to.x + px(5.), to.y), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(point(to.x + px(5.), to.y), MouseButton::Left, Modifiers::default());
        cx.dispatch_action(Copy);
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("copy"));
    }

    #[gpui::test]
    fn a_selection_let_go_of_is_copied_and_said(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf 'copy this'; exec cat", "copy this", cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
        // A click selects nothing: the clipboard stays.
        let from = cell_position(&view, cx, 0, 0);
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(from, MouseButton::Left, Modifiers::default());
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("before"));
        // A drag let go of: copied, no ⌘C (David, 9 December 2026), and said where the header says.
        let to = cell_position(&view, cx, 0, 3);
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(to.x + px(5.), to.y), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(point(to.x + px(5.), to.y), MouseButton::Left, Modifiers::default());
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("copy"));
        assert_eq!(
            view.read_with(cx, |view, _| view.header_right()).map(|(words, _)| words).as_deref(),
            Some("copied")
        );
        // A while later, the header says what it said before.
        cx.executor().advance_clock(crate::theme::motion::COPIED_SAID * 2);
        cx.run_until_parked();
        assert_ne!(
            view.read_with(cx, |view, _| view.header_right()).map(|(words, _)| words).as_deref(),
            Some("copied")
        );
    }

    #[gpui::test]
    fn command_v_pastes_into_the_program(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf 'ready'; exec cat", "ready", cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted\n".into()));
        cx.dispatch_action(Paste);
        assert!(
            wait_for(&view, cx, |view, cx| screen(view, cx).matches("pasted").count() == 2),
            "{}",
            screen(&view, cx)
        );
    }

    #[gpui::test]
    fn command_v_pastes_an_image_as_the_path_of_its_file(cx: &mut TestAppContext) {
        // The program reads the line it is given as a shell would, and shows the file it names.
        let (view, cx) = pane("printf 'ready'; read -r line; eval \"set -- $line\"; cat \"$1\"", "ready", cx);
        let folder = std::env::temp_dir().join(format!("atelier-paste-test-{}", std::process::id()));
        view.update(cx, |view, _| view.pasted_folder = folder.join("pasted images"));
        let image = gpui::Image { format: gpui::ImageFormat::Png, bytes: b"the image itself".to_vec(), id: 1 };
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        cx.dispatch_action(Paste);
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains("pasted-")), "{}", screen(&view, cx));
        view.read_with(cx, |view, _| view.session.as_ref().unwrap().write(b"\r".to_vec()));
        let shown = wait_for(&view, cx, |view, cx| screen(view, cx).contains("the image itself"));
        let _ = std::fs::remove_dir_all(&folder);
        assert!(shown, "{}", screen(&view, cx));
    }

    #[gpui::test]
    fn an_image_that_cannot_be_saved_is_said(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf 'ready'; exec cat", "ready", cx);
        let taken = std::env::temp_dir().join(format!("atelier-paste-taken-{}", std::process::id()));
        std::fs::write(&taken, "a file").unwrap();
        view.update(cx, |view, _| view.pasted_folder = taken.join("pasted"));
        let said = std::rc::Rc::new(std::cell::RefCell::new(None));
        let heard = said.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &NotPasted, _| *heard.borrow_mut() = Some(event.0.clone())).detach()
        });
        let image = gpui::Image { format: gpui::ImageFormat::Png, bytes: b"x".to_vec(), id: 2 };
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        cx.dispatch_action(Paste);
        let told = wait_for(&view, cx, |_, _| said.borrow().is_some());
        let _ = std::fs::remove_file(&taken);
        assert!(told, "the failure reaches the status bar");
    }

    #[gpui::test]
    fn a_powerline_arrow_is_drawn_the_row_s_height_not_shaped_from_a_font(cx: &mut TestAppContext) {
        // p10k's segment end, U+E0B0, between two letters.
        let (view, cx) = pane("printf 'ab\\356\\202\\260c'; exec cat", "ab", cx);
        let row = view.read_with(cx, |view, _| {
            let shaped: String = view.rows[0].shaped.iter().flatten().map(|(_, line)| line.text.to_string()).collect();
            (shaped, view.rows[0].drawn.clone())
        });
        assert_eq!(row.0.trim_end(), "ab c", "a space where it was: c keeps its column");
        assert_eq!(row.1.iter().map(|(column, c, _)| (*column, *c)).collect::<Vec<_>>(), [(2, '\u{e0b0}')]);
    }

    #[gpui::test]
    fn the_wheel_scrolls_history(cx: &mut TestAppContext) {
        let (view, cx) = pane("seq 1 300; exec cat", "300", cx);
        let position = cell_position(&view, cx, 1, 1);
        cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Lines(point(0., 3.)),
            ..Default::default()
        });
        assert!(wait_for(&view, cx, |view, cx| view.read_with(cx, |view, _| view.scrolled) == 3));
    }

    #[gpui::test]
    fn an_input_method_shows_its_composition_then_commits(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf 'ready'; exec cat", "ready", cx);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.replace_and_mark_text_in_range(None, "ni", None, window, cx));
        });
        assert_eq!(view.read_with(cx, |view, _| view.marked.clone()).as_deref(), Some("ni"));
        cx.update(|window, cx| view.update(cx, |view, cx| view.replace_text_in_range(None, "\u{4f60}", window, cx)));
        assert_eq!(view.read_with(cx, |view, _| view.marked.clone()), None);
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains('\u{4f60}')), "{}", screen(&view, cx));
    }

    #[gpui::test]
    fn clearing_keeps_the_prompt_and_moves_the_rest_into_history(cx: &mut TestAppContext) {
        let (view, cx) = pane("printf 'one\\ntwo\\nprompt'; exec cat", "prompt", cx);
        cx.dispatch_action(ClearScreen);
        assert!(
            wait_for(&view, cx, |view, cx| screen(view, cx).lines().next() == Some("prompt")),
            "{}",
            screen(&view, cx)
        );
        assert!(!screen(&view, cx).contains("one"), "{}", screen(&view, cx));
    }

    /// A pane whose screen says `ready`, the app's keys bound.
    fn bound_pane<'a>(
        script: &str,
        ready: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<TerminalView>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        pane(script, ready, cx)
    }

    #[gpui::test]
    fn command_f_finds_in_the_pane_and_command_g_steps_through_what_it_found(cx: &mut TestAppContext) {
        let script = "echo Needle one; echo x; echo needle two; echo NEEDLE three; echo ready; sleep 5";
        let (view, cx) = bound_pane(script, "ready", cx);
        let said =
            |view: &Entity<TerminalView>, cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.find_said());
        let selected = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.session.as_ref().ok().and_then(Session::selected_text))
        };
        cx.simulate_keystrokes("cmd-f");
        assert!(wait_for(&view, cx, |view, cx| said(view, cx).is_some()), "the bar opens");
        assert!(cx.debug_bounds("find-bar").is_some());
        cx.simulate_input("needle");
        assert!(wait_for(&view, cx, |view, cx| said(view, cx).as_deref() == Some("3 of 3")), "{:?}", said(&view, cx));
        assert_eq!(selected(&view, cx).as_deref(), Some("NEEDLE"), "the newest first, selected");
        let lit = view.read_with(cx, |view, _| view.found_lit.clone());
        let others: Vec<_> = lit.iter().filter(|(_, _, current)| !current).collect();
        assert_eq!(others.len(), 2, "the others washed: {lit:?}");
        for (keys, words, text) in [
            ("cmd-g", "1 of 3", "Needle"),
            ("alt-cmd-g", "3 of 3", "NEEDLE"),
            ("alt-cmd-g", "2 of 3", "needle"),
            ("enter", "3 of 3", "NEEDLE"),
            ("shift-enter", "2 of 3", "needle"),
        ] {
            cx.simulate_keystrokes(keys);
            assert!(
                wait_for(&view, cx, |view, cx| said(view, cx).as_deref() == Some(words)),
                "{keys}: {:?}",
                said(&view, cx)
            );
            assert_eq!(selected(&view, cx).as_deref(), Some(text), "{keys}");
        }
        cx.simulate_keystrokes("escape");
        assert!(wait_for(&view, cx, |view, cx| said(view, cx).is_none()), "Escape closes it");
        assert!(cx.update(|window, cx| view.focus_handle(cx).is_focused(window)), "the keyboard back to the pane");
    }

    #[gpui::test]
    fn a_line_typed_at_the_prompt_is_found(cx: &mut TestAppContext) {
        // Typed once zsh draws its prompt: typed before, the terminal echoes it and zsh draws it again.
        let (view, cx) = bound_pane("PS1='ready%% ' exec /bin/zsh -f -i", "ready%", cx);
        cx.simulate_input("nvm use 22");
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains("nvm use 22")), "{}", screen(&view, cx));
        let said =
            |view: &Entity<TerminalView>, cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.find_said());
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("nvm");
        assert!(wait_for(&view, cx, |view, cx| said(view, cx).as_deref() == Some("1 of 1")), "{:?}", said(&view, cx));
    }

    #[gpui::test]
    fn the_place_shown_stays_lit_when_its_line_is_redrawn(cx: &mut TestAppContext) {
        // As a shell's line editor does: the line cleared (`CSI K`) and written again, which takes
        // the emulator's selection with it.
        let script = "printf 'ready\\n%% nvm use 22'; sleep 0.6; printf '\\r\\033[K%% nvm use 22'; sleep 5";
        let (view, cx) = bound_pane(script, "ready", cx);
        let said =
            |view: &Entity<TerminalView>, cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.find_said());
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("nvm");
        assert!(wait_for(&view, cx, |view, cx| said(view, cx).as_deref() == Some("1 of 1")), "{:?}", said(&view, cx));
        let lit = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| {
                view.found_lit.iter().any(|(line, columns, current)| *line == 1 && *current && columns.start == 2)
            })
        };
        assert!(lit(&view, cx), "lit where it is");
        std::thread::sleep(std::time::Duration::from_millis(700));
        let redrawn = wait_for(&view, cx, |view, cx| {
            cx.executor().advance_clock(crate::theme::motion::REFIND);
            view.read_with(cx, |view, _| view.session.as_ref().ok().and_then(Session::selected_text)).is_none()
        });
        assert!(redrawn, "the redraw took the selection");
        assert!(wait_for(&view, cx, lit), "still lit: {:?}", view.read_with(cx, |view, _| view.found_lit.clone()));
    }

    #[gpui::test]
    fn output_that_comes_while_find_is_open_is_found_too(cx: &mut TestAppContext) {
        let script = "echo needle one; echo ready; sleep 0.5; echo needle two; sleep 5";
        let (view, cx) = bound_pane(script, "ready", cx);
        let said =
            |view: &Entity<TerminalView>, cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.find_said());
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("needle");
        assert!(wait_for(&view, cx, |view, cx| said(view, cx).as_deref() == Some("1 of 1")), "{:?}", said(&view, cx));
        let found_again = wait_for(&view, cx, |view, cx| {
            cx.executor().advance_clock(crate::theme::motion::REFIND);
            said(view, cx).as_deref() == Some("1 of 2")
        });
        assert!(found_again, "the place shown kept, the new one counted: {:?}", said(&view, cx));
    }

    #[gpui::test]
    fn a_resize_finds_again_where_the_lines_rewrapped(cx: &mut TestAppContext) {
        let script = "printf '%060d needle\\n' 0; echo ready; sleep 5";
        let (view, cx) = bound_pane(script, "ready", cx);
        let places = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.find.as_ref().map(|bar| bar.found.clone()).unwrap_or_default())
        };
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("needle");
        assert!(wait_for(&view, cx, |view, cx| places(view, cx).len() == 1));
        let before = places(&view, cx);
        cx.simulate_resize(gpui::size(px(300.), px(400.)));
        let moved = wait_for(&view, cx, |view, cx| {
            cx.executor().advance_clock(crate::theme::motion::REFIND);
            places(view, cx).first().is_some_and(|after| Some(after) != before.first())
        });
        assert!(moved, "{before:?} then {:?}", places(&view, cx));
    }

    #[test]
    fn find_says_which_of_how_many_and_when_it_stopped_counting() {
        assert_eq!(find_words("", 0, None), "", "nothing typed: nothing said");
        assert_eq!(find_words("zzz", 0, None), "no matches");
        assert_eq!(find_words("a", 3, Some(1)), "2 of 3");
        assert_eq!(find_words("a", screen::MAX_FOUND, Some(0)), "1 of 1000+", "it keeps no more");
    }

    #[gpui::test]
    fn search_shows_the_place_it_found_in_a_pane_without_its_find_bar(cx: &mut TestAppContext) {
        let script = "echo Needle one; echo x; echo needle two; echo NEEDLE three; echo ready; sleep 5";
        let (view, cx) = bound_pane(script, "ready", cx);
        let lines = view.read_with(cx, |view, _| view.session.as_ref().unwrap().reader().lines());
        assert!(lines.iter().any(|line| line == "needle two"), "{lines:?}");
        view.update_in(cx, |view, _, cx| view.show_at("needle", 1, cx));
        let selected = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.session.as_ref().ok().and_then(Session::selected_text))
        };
        assert!(
            wait_for(&view, cx, |view, cx| selected(view, cx).as_deref() == Some("needle")),
            "the second, as search found it: {:?}",
            selected(&view, cx)
        );
        assert!(view.read_with(cx, |view, _| view.find.is_none()), "no find bar");
    }

    #[gpui::test]
    fn find_says_when_nothing_is_found(cx: &mut TestAppContext) {
        let (view, cx) = bound_pane("echo ready; sleep 5", "ready", cx);
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("zzz");
        let said =
            |view: &Entity<TerminalView>, cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.find_said());
        assert!(
            wait_for(&view, cx, |view, cx| said(view, cx).as_deref() == Some("no matches")),
            "{:?}",
            said(&view, cx)
        );
    }

    #[gpui::test]
    fn the_caret_keys_reach_the_program_past_the_app_s_bindings(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let cat = Some(("/bin/cat".into(), vec!["-v".to_string()]));
            TerminalView::new(cat, None, HashMap::new(), window, cx)
        });
        cx.update(|window, cx| window.focus(&view.focus_handle(cx), cx));
        cx.simulate_keystrokes("alt-left alt-right cmd-left cmd-right enter");
        // `cat -v` says each byte it read: ESC b, ESC f, ⌃A, ⌃E.
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).contains("^[b^[f^A^E")), "{}", screen(&view, cx));
        // ⌘⌫ is ⌃U, which deletes the line typed so far: here the PTY's own line editing does, so
        // `cat` only ever reads what came after it.
        cx.simulate_input("gone");
        cx.simulate_keystrokes("cmd-backspace");
        cx.simulate_input("kept");
        cx.simulate_keystrokes("enter");
        assert!(wait_for(&view, cx, |view, cx| screen(view, cx).matches("kept").count() == 2), "{}", screen(&view, cx));
        assert!(!screen(&view, cx).contains("gonekept"), "{}", screen(&view, cx));
    }

    #[gpui::test]
    fn typing_reaches_the_program_and_its_output_reaches_the_screen(cx: &mut TestAppContext) {
        // A real program on a real PTY: its reader thread wakes the view from outside the scheduler.
        cx.executor().allow_parking();
        let (view, cx) = cx.add_window_view(|window, cx| {
            TerminalView::new(Some(("/bin/cat".into(), Vec::new())), None, HashMap::new(), window, cx)
        });
        cx.update(|window, cx| window.focus(&view.focus_handle(cx), cx));
        cx.simulate_input("hello");
        cx.simulate_keystrokes("enter");
        // The PTY echoes the line as typed, then `cat` prints it back.
        assert!(
            wait_for(&view, cx, |view, cx| screen(view, cx).matches("hello").count() == 2),
            "{}",
            screen(&view, cx)
        );
        cx.simulate_keystrokes("ctrl-d");
        assert!(
            wait_for(&view, cx, |view, cx| view.read_with(cx, |view, _| view.exit_code) == Some(0)),
            "cat should exit on ctrl-d"
        );
    }

    fn key(text: &'static str) -> Option<(Key, Mods)> {
        terminal_key(&Keystroke::parse(text).unwrap())
    }

    const NONE: Mods = Mods { shift: false, alt: false, ctrl: false };

    #[test]
    fn the_cell_under_the_pointer_and_its_half() {
        let cell = |x, y| cell_at(x, y, 7.2, 20.0, 80, 24);
        assert_eq!(cell(0.0, 0.0), CellPoint { line: 0, column: 0, right_half: false });
        assert_eq!(cell(10.9, 25.0), CellPoint { line: 1, column: 1, right_half: true });
        assert_eq!(cell(10.0, 25.0), CellPoint { line: 1, column: 1, right_half: false });
        assert_eq!(cell(-5.0, -5.0), CellPoint { line: 0, column: 0, right_half: false });
        assert_eq!(cell(10_000.0, 10_000.0), CellPoint { line: 23, column: 79, right_half: true });
    }

    #[test]
    fn scrolling_in_pixels_moves_whole_lines_and_keeps_the_rest() {
        let mut lines = ScrollLines::default();
        assert_eq!(lines.take(30.0, 20.0), 1);
        assert_eq!(lines.take(15.0, 20.0), 1);
        assert_eq!(lines.take(4.0, 20.0), 0);
        assert_eq!(lines.take(-30.0, 20.0), -1);
        assert_eq!(lines.take(-20.0, 20.0), -1);
    }

    #[test]
    fn the_wheel_scrolls_reports_or_sends_arrows() {
        let at = CellPoint { line: 2, column: 4, right_half: false };
        let none = Mods::default();
        assert_eq!(wheel(3, at, none, Modes::default()), Wheel::Scroll(3));
        let full_screen = Modes { alt_screen: true, alternate_scroll: true, ..Modes::default() };
        assert_eq!(wheel(2, at, none, full_screen), Wheel::Keys(b"\x1b[A\x1b[A".to_vec()));
        assert_eq!(wheel(-1, at, none, Modes { app_cursor: true, ..full_screen }), Wheel::Keys(b"\x1bOB".to_vec()));
        let reported = Modes { mouse: MouseMode::Click, sgr_mouse: true, alt_screen: true, ..full_screen };
        assert_eq!(wheel(2, at, none, reported), Wheel::Report(b"\x1b[<64;5;3M\x1b[<64;5;3M".to_vec()));
        assert_eq!(wheel(0, at, none, Modes::default()), Wheel::Scroll(0));
    }

    #[test]
    fn a_move_counts_only_when_the_cell_changes() {
        let at = |column, right_half| CellPoint { line: 0, column, right_half };
        let mut tracker = CellTracker::default();
        assert!(tracker.moved_to(at(3, false)));
        assert!(!tracker.moved_to(at(3, false)));
        assert!(tracker.moved_to(at(3, true)));
        assert!(tracker.moved_to(at(4, true)));
        assert!(!tracker.moved_to(at(4, true)));
    }

    #[test]
    fn composing_text_is_sliced_as_input_methods_count() {
        // Two CJK characters are one UTF-16 unit each; the musical symbol is two.
        let text = "\u{4f60}\u{597d}\u{1D11E}x";
        assert_eq!(utf16_slice(text, 0..1).as_deref(), Some("\u{4f60}"));
        assert_eq!(utf16_slice(text, 1..4).as_deref(), Some("\u{597d}\u{1D11E}"));
        assert_eq!(utf16_slice(text, 4..5).as_deref(), Some("x"));
        assert_eq!(utf16_slice(text, 3..4), None, "inside a character");
        assert_eq!(utf16_slice(text, 0..9), None, "past the end");
    }

    #[test]
    fn clicks_choose_what_to_select() {
        assert_eq!(
            [1, 2, 3, 5].map(selection_kind),
            [SelectionKind::Simple, SelectionKind::Word, SelectionKind::Line, SelectionKind::Line]
        );
    }

    #[test]
    fn the_mouse_goes_to_the_program_unless_shift_is_held() {
        let asked = Modes { mouse: MouseMode::Click, ..Modes::default() };
        assert!(reports_mouse(asked, false));
        assert!(!reports_mouse(asked, true));
        assert!(!reports_mouse(Modes::default(), false));
    }

    #[test]
    fn a_new_size_reaches_the_program_once_it_holds_still() {
        let size = |columns| GridSize { columns, lines: 24 };
        let start = Instant::now();
        let mut settle = Settle::default();
        assert_eq!(settle.propose(size(80), start), Proposal::Apply(size(80)), "the first size at once");
        assert_eq!(settle.propose(size(80), start), Proposal::Nothing);

        // Dragged through 79, 78, 77: each change waits, from its own moment.
        let step = Duration::from_millis(10);
        assert_eq!(settle.propose(size(79), start), Proposal::Wait(start + RESIZE_SETTLE));
        assert_eq!(settle.propose(size(78), start + step), Proposal::Wait(start + step + RESIZE_SETTLE));
        assert_eq!(settle.propose(size(77), start + step * 2), Proposal::Wait(start + step * 2 + RESIZE_SETTLE));
        assert_eq!(settle.propose(size(77), start + step * 3), Proposal::Wait(start + step * 2 + RESIZE_SETTLE));
        assert_eq!(settle.due(start + step * 2 + RESIZE_SETTLE - step), None, "not yet");
        assert_eq!(settle.due(start + step * 2 + RESIZE_SETTLE), Some(size(77)), "once, settled");
        assert_eq!(settle.due(start + step * 2 + RESIZE_SETTLE * 2), None);
        assert_eq!(settle.propose(size(77), start + step * 20), Proposal::Nothing);

        // Back to the applied size before settling: nothing to send.
        assert!(matches!(settle.propose(size(90), start + step * 30), Proposal::Wait(_)));
        assert_eq!(settle.propose(size(77), start + step * 31), Proposal::Nothing);
        assert_eq!(settle.due(start + step * 40 + RESIZE_SETTLE), None);
    }

    #[test]
    fn the_cursor_blinks_only_where_you_would_see_it() {
        assert!(blinks(true, true, false, true));
        assert!(!blinks(false, true, false, true), "another pane has focus");
        assert!(!blinks(true, false, false, true), "Atelier is in the background");
        assert!(!blinks(true, true, true, true), "motion is reduced");
        assert!(!blinks(true, true, false, false), "the program exited");
    }

    #[test]
    fn named_keys() {
        assert_eq!(key("enter"), Some((Key::Enter, NONE)));
        assert_eq!(key("backspace"), Some((Key::Backspace, NONE)));
        assert_eq!(key("escape"), Some((Key::Escape, NONE)));
        assert_eq!(key("pageup"), Some((Key::PageUp, NONE)));
        assert_eq!(key("insert"), Some((Key::Insert, NONE)));
        assert_eq!(key("f12"), Some((Key::F(12), NONE)));
        assert_eq!(key("shift-tab"), Some((Key::Tab, Mods { shift: true, ..NONE })));
        assert_eq!(key("alt-left"), Some((Key::Left, Mods { alt: true, ..NONE })));
    }

    #[test]
    fn characters_and_control() {
        assert_eq!(key("ctrl-c"), Some((Key::Char('c'), Mods { ctrl: true, ..NONE })));
        assert_eq!(key("space"), Some((Key::Char(' '), NONE)));
        assert_eq!(key("a"), Some((Key::Char('a'), NONE)));
    }

    #[test]
    fn the_caret_moves_as_in_any_mac_terminal() {
        let caret = |text: &'static str| caret_key(&Keystroke::parse(text).unwrap());
        assert_eq!(caret("alt-left"), Some(&b"\x1bb"[..]));
        assert_eq!(caret("alt-right"), Some(&b"\x1bf"[..]));
        assert_eq!(caret("cmd-left"), Some(&b"\x01"[..]));
        assert_eq!(caret("cmd-right"), Some(&b"\x05"[..]));
        assert_eq!(caret("cmd-backspace"), Some(&b"\x15"[..]));
        for others in ["alt-cmd-left", "shift-alt-left", "ctrl-alt-left", "left", "alt-up"] {
            assert_eq!(caret(others), None, "{others}");
        }
    }

    #[test]
    fn command_belongs_to_the_app() {
        assert_eq!(key("cmd-c"), None);
        assert_eq!(key("cmd-left"), None);
        assert_eq!(key("f13"), None);
    }
}
