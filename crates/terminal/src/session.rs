//! A shell on a PTY, emulated on alacritty's reader thread. The thread reads and parses output while
//! holding the emulator only in short leases, and signals a `Wakeup` after each batch; the view then
//! takes a `Frame`. Input and resizes go to the thread's queue, so neither ever blocks the UI.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::tty::{ChildEvent, EventedPty, EventedReadWrite};
use alacritty_terminal::vte::ansi::Rgb;
use polling::{Event as PollEvent, PollMode, Poller};

use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

use crate::graphics::{self, Pane, Seen};
use crate::keys;
use crate::marks::{CLEAR_KEY, ClearWatch, Command, Mark, Scanner, Tracker};
use crate::pty::{self, Pty};
use crate::screen::{self, CellPoint, Frame, Palette, SelectionKind};
use crate::size::GridSize;
use crate::wakeup::Wakeup;

/// What to run, where, and how big.
#[derive(Clone, Debug)]
pub struct Options {
    /// A program and its arguments; `None` is your login shell, the way Terminal.app starts it.
    pub program: Option<(String, Vec<String>)>,
    pub working_directory: Option<PathBuf>,
    /// Added to the environment (`TERM` and `COLORTERM` are always set).
    pub env: HashMap<String, String>,
    pub size: GridSize,
    /// A cell's size in pixels, which programs can ask for.
    pub cell_width: u16,
    pub cell_height: u16,
    /// Lines kept above the screen.
    pub scrollback: usize,
    /// What the pane showed before, read before its program starts (`screen::history`): its old
    /// output above, the program's first prompt below. Never run, only shown.
    pub restore: Vec<u8>,
    pub palette: Palette,
}

pub struct Session {
    pid: u32,
    term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    state: Arc<Mutex<State>>,
    wakeup: Wakeup,
    size: GridSize,
    palette: Palette,
    /// Whether history may be scrolled into view: typing then returns to the live screen. Most
    /// keystrokes find it false and leave the emulator unlocked.
    scrolled: AtomicBool,
    clearing: Arc<Clearing>,
    /// The next frame carries every row: set after an edit alacritty's damage does not see.
    redraw_all: AtomicBool,
    /// The images its program placed, shared with the reader thread.
    images: Arc<Mutex<graphics::Store>>,
}

/// What the reader thread reports, read by the view between frames.
struct State {
    title: Option<String>,
    bell: bool,
    exit_code: Option<i32>,
    /// To answer a program's questions (cursor position, colours, size) on its input.
    sender: Option<EventLoopSender>,
    palette: Palette,
    window: WindowSize,
    /// Commands run at the prompt, not yet taken; the oldest dropped past `MAX_COMMANDS`.
    commands: VecDeque<Command>,
    shell_cwd: Option<PathBuf>,
    /// The shell is at one of our prompts, as its marks say.
    at_prompt: bool,
    /// When the clear key was sent (⌘K).
    clear_asked_at: Option<Instant>,
    /// The command running at the prompt: its line and start.
    running: Option<(Option<String>, Instant)>,
    /// When the program last wrote anything.
    last_output: Instant,
}

/// A command running now: its line, when it started, and when the pane last had output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub line: Option<String>,
    pub started: Instant,
    pub last_output: Instant,
}

/// The most read from the PTY in one pass through the image filter: placing images adds bytes
/// (about 50 a row for a 30-byte command), so this bounds what one pass can grow into.
const MAX_TAKEN: usize = 64 * 1024;

/// Commands kept for a reader that has not come for them.
const MAX_COMMANDS: usize = 256;

/// The PTY as alacritty's event loop drives it, every byte read passing the mark scanner on its
/// way to the emulator. Marks are a few per prompt: the state is locked only for one. Images are
/// taken out on the way (`graphics::Filter`), each placed one replaced by its placeholders.
struct Tapped {
    pty: Pty,
    scanner: Scanner,
    tracker: Tracker,
    state: Arc<Mutex<State>>,
    clearing: Arc<Clearing>,
    watch: ClearWatch,
    filter: graphics::Filter,
    images: Arc<Mutex<graphics::Store>>,
    /// Whether the program has autowrap on: an image's placeholders turn it off, then back.
    autowrap: bool,
    /// Whether the last read held a prompt's start: the keyboard is the shell's again.
    prompted: bool,
    /// What the emulator reads next, from what was read; `sent` of it given already. Placing an
    /// image adds bytes, so a read may leave some for the next.
    queue: Vec<u8>,
    sent: usize,
}

/// How long the PTY's processes are given to end once hung up, before they are killed; and how
/// long that is kept at before alacritty is left to wait (a `login` still starting cannot be
/// signalled until it has dropped to your user).
const HANG_UP_GRACE: Duration = Duration::from_millis(500);
const HANG_UP_GIVE_UP: Duration = Duration::from_secs(30);

impl Drop for Tapped {
    /// alacritty hangs up the program it started and waits for it, all before closing the PTY. A
    /// shell started through `login` outlives that: `login` ignores the hangup until its shell is
    /// up, then waits for it, and the shell, its terminal never closed, never hears one. So the
    /// PTY's own processes are hung up first, as a terminal window closing does (the foreground
    /// job, and the program's children, each in its own group), again until they end or the grace
    /// is out, and what lingers is killed, until it is gone: no pane leaves a shell or an agent
    /// running unseen. On alacritty's reader thread, never the UI's, which would otherwise wait
    /// on `login` for ever.
    ///
    /// That thread reads no output while it waits here, so the PTY's output is drained each
    /// round: a shell writing as it starts would otherwise block on a full terminal, and `login`,
    /// its session leader, could not finish exiting until that output drained, all of them
    /// waiting on this thread (seen under load: `login` exiting, its shell stuck, for seconds).
    fn drop(&mut self) {
        let Ok(leader) = libc::pid_t::try_from(self.pty.child().id()) else { return };
        let tty = std::os::fd::AsRawFd::as_raw_fd(self.pty.file());
        // SAFETY: flags of a descriptor this session holds open; it is being let go.
        unsafe {
            libc::fcntl(tty, libc::F_SETFL, libc::fcntl(tty, libc::F_GETFL) | libc::O_NONBLOCK);
        }
        let started = Instant::now();
        let mut pause = Duration::from_millis(10);
        let _ = hang_up_session(leader);
        while !exited(leader) && started.elapsed() < HANG_UP_GIVE_UP {
            drain(tty);
            let signal = if started.elapsed() < HANG_UP_GRACE { libc::SIGHUP } else { libc::SIGKILL };
            // SAFETY: plain calls on a PTY this session holds open, and signals to the processes
            // it started and their children.
            unsafe {
                let foreground = libc::tcgetpgrp(tty);
                if foreground > 0 {
                    libc::killpg(foreground, signal);
                }
                for child in children(leader) {
                    libc::killpg(libc::getpgid(child), signal);
                    libc::kill(child, signal);
                }
                if signal == libc::SIGKILL {
                    libc::kill(leader, signal);
                }
            }
            std::thread::sleep(pause);
            if signal == libc::SIGKILL {
                pause = (pause * 2).min(Duration::from_millis(200));
            }
        }
        // What its shell left running, some of it started as it went (a prompt's workers).
        let ended = Instant::now();
        while hang_up_session(leader) && ended.elapsed() < HANG_UP_GRACE {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Reads and drops what waits on a non-blocking PTY, at most `DRAIN_MAX` bytes a round, so its
/// programs never block writing to it.
fn drain(tty: libc::c_int) {
    let mut buf = [0u8; 8192];
    let mut read = 0;
    while read < DRAIN_MAX {
        // SAFETY: `buf` is ours, its length given.
        let got = unsafe { libc::read(tty, buf.as_mut_ptr().cast(), buf.len()) };
        if got <= 0 {
            return;
        }
        read += got as usize;
    }
}

/// The most of a letting-go program's output drained in one round of its hang-up.
const DRAIN_MAX: usize = 1 << 20;

/// Whether `pid`, a child of this process, has exited (it is not reaped: alacritty does that).
fn exited(pid: libc::pid_t) -> bool {
    // SAFETY: `info` is plain data the call fills; WNOWAIT leaves the child to be waited for.
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        let asked =
            libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT);
        asked != 0 || info.si_pid == pid
    }
}

/// Hangs up all that runs in the sessions these panes' programs lead (`Session::pid`): at quit,
/// once their space is saved, as closing each pane would. The app's process ending hangs up only
/// each pane's program and its foreground job, and the rest ran on for ever.
pub fn hang_up_sessions(programs: &[u32]) {
    let leaders: Vec<libc::pid_t> = programs.iter().filter_map(|pid| libc::pid_t::try_from(*pid).ok()).collect();
    let _ = hang_up(|session| leaders.contains(&session));
}

/// Hangs up everything in the session the PTY's program leads, as the system does to a closed
/// window's: a shell's background jobs and prompt workers, each in a group of its own, would
/// otherwise run on unseen, holding the terminal for ever (macOS has 511 in all). Found by session,
/// which they keep once the program has ended and the terminal is no longer theirs. What ignores
/// the hangup (`nohup`) runs on, as it asked. Whether any was left to hang up.
fn hang_up_session(leader: libc::pid_t) -> bool {
    hang_up(|session| session == leader)
}

/// Hangs up every process whose session `of` names. Whether any was there.
fn hang_up(of: impl Fn(libc::pid_t) -> bool) -> bool {
    let mut pids = vec![0 as libc::pid_t; 16_384];
    let size = libc::c_int::try_from(std::mem::size_of_val(pids.as_slice())).unwrap_or(libc::c_int::MAX);
    // SAFETY: the kernel writes at most `size` bytes into `pids`.
    let listed = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
    pids.truncate(usize::try_from(listed).unwrap_or(0).min(pids.len()));
    let mut any = false;
    // SAFETY: plain queries by pid, and a hangup to the processes of sessions this process started.
    unsafe {
        for pid in pids.into_iter().filter(|pid| *pid > 0 && of(libc::getsid(*pid))) {
            any |= libc::kill(pid, libc::SIGHUP) == 0;
        }
    }
    any
}

/// The processes whose parent is `pid`, as the kernel lists them (a few: a shell's).
fn children(pid: libc::pid_t) -> Vec<libc::pid_t> {
    let mut pids = vec![0 as libc::pid_t; 64];
    let size = libc::c_int::try_from(std::mem::size_of_val(pids.as_slice())).unwrap_or(libc::c_int::MAX);
    // SAFETY: the kernel writes at most `size` bytes into `pids`.
    let listed = unsafe { libc::proc_listchildpids(pid, pids.as_mut_ptr().cast(), size) };
    pids.truncate(usize::try_from(listed).unwrap_or(0).min(pids.len()));
    pids.retain(|pid| *pid > 0);
    pids
}

impl io::Read for Tapped {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // A read that was all image comes to nothing: the PTY is read again, until it has
        // something for the emulator or would block.
        while self.sent == self.queue.len() {
            let room = buf.len().min(MAX_TAKEN);
            let read = self.read_pty(&mut buf[..room])?;
            if read == 0 {
                return Ok(0);
            }
            self.queue.clear();
            self.sent = 0;
            self.take_images(&buf[..read]);
            if std::mem::take(&mut self.prompted) {
                // Whatever pushed the kitty keyboard protocol has ended (pi killed before it
                // popped it): every mode popped, so Ctrl-C is Ctrl-C at the prompt again.
                self.queue.extend_from_slice(b"\x1b[<65535u");
            }
        }
        let given = (self.queue.len() - self.sent).min(buf.len());
        buf[..given].copy_from_slice(&self.queue[self.sent..self.sent + given]);
        self.sent += given;
        Ok(given)
    }
}

impl Tapped {
    /// `bytes` on their way to the emulator, its images taken out and placed, what they ask
    /// answered.
    fn take_images(&mut self, bytes: &[u8]) {
        let Tapped { filter, images, state, autowrap, queue, .. } = self;
        filter.feed(bytes, queue, &mut |seen, out| match seen {
            Seen::Graphics(command) => {
                let window = lock(state).window;
                let pane = Pane {
                    lines: u32::from(window.num_lines),
                    cell_width: u32::from(window.cell_width),
                    cell_height: u32::from(window.cell_height),
                };
                let (placed, reply) = graphics::respond(&mut lock(images), command, pane, *autowrap);
                out.extend_from_slice(&placed);
                if let Some(reply) = reply {
                    answer(&lock(state), reply);
                }
            }
            Seen::CellSizeAsked => {
                let state = lock(state);
                let window = state.window;
                answer(&state, format!("\x1b[6;{};{}t", window.cell_height, window.cell_width).into_bytes());
            }
            Seen::Autowrap(on) => *autowrap = on,
        });
    }

    /// Reads the PTY, every byte passing the mark scanner and the clear watch.
    fn read_pty(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = io::Read::read(self.pty.reader(), buf)?;
        if self.clearing.asked.load(Ordering::Relaxed) {
            let answered = self.watch.sees_clear(&buf[..read]);
            let late = lock(&self.state).clear_asked_at.is_none_or(|at| at.elapsed() > CLEAR_ANSWER);
            if answered || late {
                self.clearing.asked.store(false, Ordering::Relaxed);
                self.clearing.seen.store(answered && !late, Ordering::Relaxed);
                self.watch = ClearWatch::default();
            }
        }
        let Tapped { scanner, tracker, state, prompted, .. } = self;
        let now = Instant::now();
        if read > 0 {
            lock(state).last_output = now;
        }
        scanner.scan(&buf[..read], &mut |mark| {
            *prompted |= matches!(mark, Mark::PromptStart { .. });
            let cwd = match &mark {
                Mark::Cwd(path) => Some(path.clone()),
                _ => None,
            };
            let finished = tracker.mark(mark, now);
            let mut state = lock(state);
            state.at_prompt = tracker.at_our_prompt();
            state.running = tracker.running().map(|command| (command.line.clone(), command.started));
            if let Some(cwd) = cwd {
                state.shell_cwd = Some(cwd);
            }
            if let Some(command) = finished {
                if state.commands.len() == MAX_COMMANDS {
                    state.commands.pop_front();
                }
                state.commands.push_back(command);
            }
        });
        Ok(read)
    }
}

impl EventedReadWrite for Tapped {
    type Reader = Tapped;
    type Writer = std::fs::File;

    unsafe fn register(&mut self, poller: &Arc<Poller>, event: PollEvent, mode: PollMode) -> io::Result<()> {
        // SAFETY: the PTY's sources live in `self`, as long as the event loop that registered them.
        unsafe { self.pty.register(poller, event, mode) }
    }

    fn reregister(&mut self, poller: &Arc<Poller>, event: PollEvent, mode: PollMode) -> io::Result<()> {
        self.pty.reregister(poller, event, mode)
    }

    fn deregister(&mut self, poller: &Arc<Poller>) -> io::Result<()> {
        self.pty.deregister(poller)
    }

    fn reader(&mut self) -> &mut Tapped {
        self
    }

    fn writer(&mut self) -> &mut std::fs::File {
        self.pty.writer()
    }
}

impl EventedPty for Tapped {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.pty.next_child_event()
    }
}

impl OnResize for Tapped {
    fn on_resize(&mut self, size: WindowSize) {
        self.pty.on_resize(size);
    }
}

/// Hears the emulator on the reader thread. It may be called while the emulator is locked, so it
/// never touches the emulator itself.
#[derive(Clone)]
struct Listener {
    wakeup: Wakeup,
    state: Arc<Mutex<State>>,
    clearing: Arc<Clearing>,
}

/// ⌘K at one of our prompts, from the key sent to the history emptied. The shell's screen clear
/// pushes the old screen into history as it is parsed, so the history is emptied after that: the
/// reader sees the clear go by, alacritty's wakeup (sent only once a batch is parsed) makes it due,
/// and the next frame empties the history.
#[derive(Default)]
struct Clearing {
    asked: AtomicBool,
    seen: AtomicBool,
    due: AtomicBool,
}

/// How long a shell has to answer the clear key; past it, a later screen clear (`clear` typed by
/// hand) keeps the history it pushes.
const CLEAR_ANSWER: Duration = Duration::from_secs(1);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        // The hottest path, once per batch of output during a flood: one atomic load, no lock.
        if matches!(event, Event::Wakeup) {
            if self.clearing.seen.load(Ordering::Relaxed) && self.clearing.seen.swap(false, Ordering::Relaxed) {
                self.clearing.due.store(true, Ordering::Relaxed);
            }
            self.wakeup.signal();
            return;
        }
        let mut state = lock(&self.state);
        let reply = |state: &State, text: String| answer(state, text.into_bytes());
        match event {
            Event::Title(title) => state.title = Some(title),
            Event::ResetTitle => state.title = None,
            Event::PtyWrite(text) => reply(&state, crate::keys::honest_reply(text)),
            Event::ColorRequest(index, format) => {
                let colour = colour_at(&state.palette, index);
                reply(&state, format(colour));
            }
            Event::TextAreaSizeRequest(format) => reply(&state, format(state.window)),
            Event::ChildExit(status) => {
                state.exit_code = Some(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)));
                drop(state);
                self.wakeup.signal();
                self.wakeup.close();
                return;
            }
            Event::Bell => state.bell = true,
            Event::Wakeup // handled above
            | Event::Exit
            | Event::MouseCursorDirty
            | Event::CursorBlinkingChange
            | Event::ClipboardStore(..)
            | Event::ClipboardLoad(..) => {}
        }
        drop(state);
        self.wakeup.signal();
    }
}

/// The colour a program asks about (OSC 4, 10, 11, 12): from the palette.
fn colour_at(palette: &Palette, index: usize) -> Rgb {
    let packed = match index {
        0..=15 => palette.ansi[index],
        257 => palette.background,
        _ => palette.foreground,
    };
    Rgb { r: (packed >> 16) as u8, g: (packed >> 8) as u8, b: packed as u8 }
}

fn lock<T>(state: &Mutex<T>) -> MutexGuard<'_, T> {
    state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Answers the program on its input: a question it asked (cursor, colours, sizes, images).
fn answer(state: &State, bytes: Vec<u8>) {
    if let Some(sender) = &state.sender {
        // The program may already be gone; there is no one left to answer.
        let _ = sender.send(Msg::Input(Cow::Owned(bytes)));
    }
}

/// Whether variable `key` says which terminal a program runs in, and that terminal is another
/// one: Atelier launched from Ghostty, cmux, kitty or tmux inherits theirs, and a pane passing it
/// on tells a program it can draw what Atelier cannot (pi reserved rows for Ghostty's images).
/// Atelier drops them at launch; a pane says `TERM_PROGRAM=Atelier`.
pub fn another_terminal_s(key: &str) -> bool {
    const NAMED: [&str; 12] = [
        "TERM_PROGRAM",
        "TERM_PROGRAM_VERSION",
        "TERM_SESSION_ID",
        "TERMINAL_EMULATOR",
        "LC_TERMINAL",
        "LC_TERMINAL_VERSION",
        "VTE_VERSION",
        "WT_SESSION",
        "WINDOWID",
        "TMUX",
        "TMUX_PANE",
        "STY",
    ];
    const FAMILIES: [&str; 9] =
        ["GHOSTTY_", "KITTY_", "WEZTERM_", "ITERM_", "WARP_", "KONSOLE_", "ALACRITTY_", "CMUX_", "VSCODE_"];
    NAMED.contains(&key) || FAMILIES.iter().any(|family| key.starts_with(family))
}

/// The folder process `pid` is working in, as the kernel knows it: a shell's `cd` included, with
/// no help from the shell. A few microseconds; `None` once the process is gone.
#[cfg(target_os = "macos")]
pub fn working_directory(pid: u32) -> Option<PathBuf> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let pid = i32::try_from(pid).ok()?;
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let mut info = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    // SAFETY: the kernel writes at most `size` bytes into `info`, which holds exactly that many.
    let written = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, info.as_mut_ptr().cast(), size) };
    if written != size {
        return None;
    }
    // SAFETY: zeroed, then filled in full by the call above; every field is plain data.
    let info = unsafe { info.assume_init() };
    let path: Vec<u8> =
        info.pvi_cdir.vip_path.as_flattened().iter().map(|c| *c as u8).take_while(|byte| *byte != 0).collect();
    (!path.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(&path)))
}

#[cfg(not(target_os = "macos"))]
pub fn working_directory(_pid: u32) -> Option<PathBuf> {
    None
}

fn window_size(size: GridSize, cell_width: u16, cell_height: u16) -> WindowSize {
    let cells = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    WindowSize { num_lines: cells(size.lines), num_cols: cells(size.columns), cell_width, cell_height }
}

impl Session {
    pub fn spawn(options: Options) -> io::Result<Session> {
        let window = window_size(options.size, options.cell_width, options.cell_height);
        let mut env = options.env;
        env.insert("TERM".into(), "xterm-256color".into());
        env.insert("COLORTERM".into(), "truecolor".into());
        env.insert("TERM_PROGRAM".into(), "Atelier".into());
        // pi learns what a terminal draws from its environment only, and knows no `Atelier`: a pane
        // draws its images and opens its hyperlinks (OSC 8, on a ⌘-click), so a markdown link is
        // its text, not `text (url)`.
        env.insert("PI_IMAGE_PROTOCOL".into(), "kitty".into());
        env.insert("PI_HYPERLINKS".into(), "1".into());
        let start = pty::Start {
            program: options.program.as_ref(),
            working_directory: options.working_directory.as_deref(),
            env: &env,
        };
        let pty = pty::spawn(&start, window)?;
        let pid = pty.child().id();

        let wakeup = Wakeup::new();
        let state = Arc::new(Mutex::new(State {
            title: None,
            bell: false,
            exit_code: None,
            sender: None,
            palette: options.palette,
            window,
            commands: VecDeque::new(),
            shell_cwd: None,
            at_prompt: false,
            clear_asked_at: None,
            running: None,
            last_output: Instant::now(),
        }));
        let clearing = Arc::new(Clearing::default());
        let listener = Listener { wakeup: wakeup.clone(), state: state.clone(), clearing: clearing.clone() };
        let mut term = screen::new_term(options.size.columns, options.size.lines, options.scrollback, listener.clone());
        // What it showed before, read before the program starts: nothing of it reaches the program.
        if !options.restore.is_empty() {
            Processor::<StdSyncHandler>::new().advance(&mut term, &options.restore);
        }
        let term = Arc::new(FairMutex::new(term));
        let images = Arc::new(Mutex::new(graphics::Store::default()));
        let pty = Tapped {
            pty,
            scanner: Scanner::default(),
            tracker: Tracker::default(),
            state: state.clone(),
            clearing: clearing.clone(),
            watch: ClearWatch::default(),
            filter: graphics::Filter::default(),
            images: images.clone(),
            autowrap: true,
            prompted: false,
            queue: Vec::new(),
            sent: 0,
        };
        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let sender = event_loop.channel();
        lock(&state).sender = Some(sender.clone());
        event_loop.spawn();
        Ok(Session {
            pid,
            term,
            sender,
            state,
            wakeup,
            size: options.size,
            palette: options.palette,
            scrolled: AtomicBool::new(false),
            clearing,
            redraw_all: AtomicBool::new(false),
            images,
        })
    }

    /// The program's process, while it runs: its folder can be asked of it ([`working_directory`]).
    pub fn pid(&self) -> Option<u32> {
        self.exit_code().is_none().then_some(self.pid)
    }

    /// Bytes for the program, in order. Typing returns the screen to its live end, as in any
    /// terminal. `false` once the program has exited.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) -> bool {
        if self.exit_code().is_some() {
            return false;
        }
        if self.scrolled.swap(false, Ordering::Relaxed) {
            screen::scroll_to_bottom(&mut self.term.lock());
        }
        self.sender.send(Msg::Input(bytes.into())).is_ok()
    }

    /// Fits the terminal and the program to a new grid. Nothing happens if the size is the same.
    pub fn resize(&mut self, size: GridSize) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.term.lock().resize(TermSize::new(size.columns, size.lines));
        let window = {
            let mut state = lock(&self.state);
            state.window = window_size(size, state.window.cell_width, state.window.cell_height);
            state.window
        };
        // A program that already exited has no size to learn.
        let _ = self.sender.send(Msg::Resize(window));
    }

    /// A cell's size in pixels, as the view measured it: what a program asking is told, and what
    /// an image's size in cells is worked out with.
    pub fn set_cell_size(&self, width: u16, height: u16) {
        let window = {
            let mut state = lock(&self.state);
            if (state.window.cell_width, state.window.cell_height) == (width, height) {
                return;
            }
            (state.window.cell_width, state.window.cell_height) = (width, height);
            state.window
        };
        // The PTY's size carries it too; a program that already exited has none to learn.
        let _ = self.sender.send(Msg::Resize(window));
    }

    /// An image's placement, by the number its placeholder cells carry, while it is kept.
    pub fn placed(&self, placement: u32) -> Option<graphics::Placed> {
        lock(&self.images).placed(placement)
    }

    /// What changed since the last frame.
    pub fn frame(&self) -> Frame {
        let mut term = self.term.lock();
        if self.clearing.due.swap(false, Ordering::Relaxed) {
            screen::clear_history(&mut term);
            self.redraw_all.store(true, Ordering::Relaxed);
        }
        match self.redraw_all.swap(false, Ordering::Relaxed) {
            true => screen::frame_all(&mut term, &self.palette),
            false => screen::frame(&mut term, &self.palette),
        }
    }

    /// Clears the screen and keeps the scrollback (⇧⌘K); see `screen::clear_keep_scrollback`.
    pub fn clear_keep_scrollback(&self) {
        if screen::clear_keep_scrollback(&mut self.term.lock()) {
            self.redraw_all.store(true, Ordering::Relaxed);
            self.scrolled.store(false, Ordering::Relaxed);
            self.wakeup.signal();
        }
    }

    /// Signals after each batch of output; closes once the program has exited.
    pub fn wakeup(&self) -> Wakeup {
        self.wakeup.clone()
    }

    /// The window title the program set, if any.
    pub fn title(&self) -> Option<String> {
        lock(&self.state).title.clone()
    }

    /// The commands run at the prompt since the last call, oldest first (shell integration).
    pub fn take_commands(&self) -> Vec<Command> {
        lock(&self.state).commands.drain(..).collect()
    }

    /// The folder what the pane shows is relative to: the shell's, as shell integration reports it
    /// (OSC 7), else the foreground program's, as the kernel knows it. A few microseconds.
    pub fn folder(&self) -> Option<PathBuf> {
        if let Some(folder) = self.shell_cwd() {
            return Some(folder);
        }
        let pid = self.pid()?;
        self.foreground().and_then(working_directory).or_else(|| working_directory(pid))
    }

    /// Stops the job running in the foreground at once (SIGKILL to its process group): a second
    /// Ctrl-C insisting. Never the shell itself, at its prompt. Whether a job was stopped.
    pub fn stop_foreground(&self) -> bool {
        let (Some(job), Some(shell)) = (self.foreground(), self.pid()) else { return false };
        if job == shell {
            return false;
        }
        let Ok(job) = libc::pid_t::try_from(job) else { return false };
        // SAFETY: a signal to a process group this pane's shell started, by its id.
        unsafe { libc::killpg(job, libc::SIGKILL) == 0 }
    }

    /// The last `lines` lines it printed, scrollback included, as text (`screen::tail_text`).
    pub fn tail_text(&self, lines: usize) -> String {
        screen::tail_text(&self.term.lock(), lines)
    }

    /// The process leading the foreground job: the program running, or the shell at its prompt.
    /// Asked of the kernel about its program (its terminal's foreground group), not of the
    /// terminal: no second handle on it held for the asking.
    fn foreground(&self) -> Option<u32> {
        let pid = i32::try_from(self.pid()?).ok()?;
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        // SAFETY: the kernel writes at most `size` bytes into `info`, which holds exactly that many.
        let written = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
        if written != size {
            return None;
        }
        // SAFETY: zeroed, then filled in full by the call above; every field is plain data.
        let group = unsafe { info.assume_init() }.e_tpgid;
        Some(group).filter(|group| *group > 0)
    }

    /// A screen line as text, with the lines it wraps into: what ⌘-click reads.
    pub fn text_line(&self, line: usize) -> screen::TextLine {
        screen::text_line(&self.term.lock(), line)
    }

    /// The command running at the prompt, as shell integration says, and when output last came.
    pub fn running(&self) -> Option<Running> {
        let state = lock(&self.state);
        let (line, started) = state.running.clone()?;
        Some(Running { line, started, last_output: state.last_output })
    }

    /// The folder the shell last reported (OSC 7), when it reports one.
    pub fn shell_cwd(&self) -> Option<PathBuf> {
        lock(&self.state).shell_cwd.clone()
    }

    /// The program's exit code once it has exited.
    pub fn exit_code(&self) -> Option<i32> {
        lock(&self.state).exit_code
    }

    /// Pastes text the way the program asked for pastes (bracketed or not).
    pub fn paste(&self, text: &str) -> bool {
        let modes = screen::modes(*self.term.lock().mode());
        self.write(keys::paste(text, modes))
    }

    /// Whether the bell rang since the last call.
    pub fn take_bell(&self) -> bool {
        std::mem::take(&mut lock(&self.state).bell)
    }

    pub fn select(&self, at: CellPoint, kind: SelectionKind) {
        screen::select(&mut self.term.lock(), at, kind);
    }

    pub fn extend_selection(&self, to: CellPoint) {
        screen::extend_selection(&mut self.term.lock(), to);
    }

    pub fn clear_selection(&self) {
        screen::clear_selection(&mut self.term.lock());
    }

    pub fn selected_text(&self) -> Option<String> {
        screen::selected_text(&self.term.lock())
    }

    /// Clears the pane, screen and scrollback, keeping the prompt being typed on (⌘K). At one of
    /// our prompts the shell is sent `CLEAR_KEY` and redraws the prompt whole, however many lines
    /// it has (`Clearing` empties the history after); elsewhere the cursor's line is kept. A
    /// full-screen program is left alone.
    pub fn clear(&self) {
        let at_prompt = lock(&self.state).at_prompt;
        let mut term = self.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        if at_prompt {
            // The shell clears and redraws; the history it pushes is emptied once parsed.
            drop(term);
            lock(&self.state).clear_asked_at = Some(Instant::now());
            self.clearing.asked.store(true, Ordering::Relaxed);
            self.write(CLEAR_KEY);
        } else if screen::clear_all_but_cursor_line(&mut term) {
            drop(term);
            self.redraw_all.store(true, Ordering::Relaxed);
            self.scrolled.store(false, Ordering::Relaxed);
            self.wakeup.signal();
        }
    }

    /// What reads this pane's screen and history on any thread: a search of a long history, or
    /// all of it to keep, is not the UI thread's to wait for.
    pub fn reader(&self) -> Reader {
        Reader(self.term.clone())
    }

    /// Selects a place found and brings it into view when it is out of it.
    pub fn show_found(&self, found: &screen::Found) {
        let mut term = self.term.lock();
        screen::show_found(&mut term, found);
        self.scrolled.store(term.grid().display_offset() > 0, Ordering::Relaxed);
    }

    /// Scrolls through history: positive is up, into older lines.
    pub fn scroll(&self, lines: i32) {
        let mut term = self.term.lock();
        screen::scroll(&mut term, lines);
        self.scrolled.store(term.grid().display_offset() > 0, Ordering::Relaxed);
    }
}

/// Reads a pane's screen and history from any thread.
pub struct Reader(Arc<FairMutex<Term<Listener>>>);

impl Reader {
    /// Where a phrase is (`screen::find`), read a slice at a time (`screen::FIND_SLICE`): the
    /// terminal let go between slices, so its reader and the frame are never kept waiting the
    /// whole read. Lines scrolling meanwhile can shift what is found by as many, until the next
    /// find; with no output meanwhile, it is exact.
    pub fn find(&self, phrase: &str) -> Vec<screen::Found> {
        use alacritty_terminal::grid::Dimensions;
        let mut found = Vec::new();
        let mut from = self.0.lock().grid().topmost_line();
        loop {
            let next = screen::find_from(&self.0.lock(), phrase, from, screen::FIND_SLICE, &mut found);
            match next {
                Some(next) => from = next,
                None => return found,
            }
        }
    }

    /// All of it as lines of text, oldest first, a wrapped line as one: what search reads.
    pub fn lines(&self) -> Vec<String> {
        let text = screen::tail_text(&self.0.lock(), usize::MAX);
        text.split('\n').map(String::from).collect()
    }

    /// All of it as bytes to read back (`screen::history`).
    pub fn history(&self) -> Vec<u8> {
        screen::history(&self.0.lock())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // The reader thread may have stopped already, with the program.
        let _ = self.sender.send(Msg::Shutdown);
        self.wakeup.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_terminal_s_variables_are_told_from_the_user_s() {
        for key in [
            "GHOSTTY_RESOURCES_DIR",
            "GHOSTTY_BIN_DIR",
            "TERM_PROGRAM_VERSION",
            "KITTY_WINDOW_ID",
            "WEZTERM_PANE",
            "ITERM_SESSION_ID",
            "LC_TERMINAL",
            "WARP_SESSION_ID",
            "CMUX_SOCKET_PATH",
            "TMUX",
            "TMUX_PANE",
            "STY",
            "VTE_VERSION",
            "WT_SESSION",
            "TERM_SESSION_ID",
            "ALACRITTY_SOCKET",
        ] {
            assert!(another_terminal_s(key), "{key}");
        }
        for key in ["PATH", "HOME", "LANG", "SHELL", "TERM", "EDITOR", "KITTY", "TMUXINATOR_CONFIG", "MY_GHOSTTY_NOTES"]
        {
            assert!(!another_terminal_s(key), "{key}: the user's");
        }
    }
}
