//! A program on a PTY, as alacritty's event loop drives it, holding one file: the terminal's
//! controlling side. alacritty's own `tty` (which this follows, Apache-2.0) also holds a socket
//! pair per pane for SIGCHLD, so every pane's thread woke whenever any child of the app ended (each
//! git a card's code state runs), and a PTY cost 3 files where it needs 1. Here the program's end
//! is heard on the queue the reader thread already waits on (kqueue's `EVFILT_PROC`), its own and
//! no other's.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::num::NonZeroI32;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::Duration;

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{ChildEvent, EventedPty, EventedReadWrite};
use polling::os::kqueue::{PollerKqueueExt, Process, ProcessOps, Timer};
use polling::{Event, PollMode, Poller};

/// The keys alacritty's event loop reads its PTY's events by (`tty::unix`, private to it): the
/// terminal readable or writable, and the program ended.
const READ_WRITE: usize = 0;
const CHILD_EVENT: usize = 1;

/// What to start: a program and its arguments (`None`: your login shell, as Terminal.app starts
/// it), where, with what added to the environment.
pub struct Start<'a> {
    pub program: Option<&'a (String, Vec<String>)>,
    pub working_directory: Option<&'a Path>,
    pub env: &'a HashMap<String, String>,
}

pub struct Pty {
    child: Child,
    file: File,
}

impl Pty {
    pub fn child(&self) -> &Child {
        &self.child
    }

    pub fn file(&self) -> &File {
        &self.file
    }

    /// Its program's end, as a kqueue filter on the reader thread's queue.
    fn exit_filter(&self) -> Option<Process<'static>> {
        let pid = NonZeroI32::new(i32::try_from(self.child.id()).ok()?)?;
        // SAFETY: the pid is this PTY's child, not reaped before the filter goes (`deregister`,
        // then `Drop`'s wait).
        Some(unsafe { Process::from_pid(pid, ProcessOps::Exit) })
    }
}

/// Starts `start` on a new PTY of `window`'s size.
pub fn spawn(start: &Start, window: WindowSize) -> io::Result<Pty> {
    let (controller, user) = open(window)?;
    // Typed text is UTF-8.
    // SAFETY: `termios` is plain data the call fills, for a descriptor this function holds.
    unsafe {
        let mut termios: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(controller.as_raw_fd(), &mut termios) == 0 {
            termios.c_iflag |= libc::IUTF8;
            libc::tcsetattr(controller.as_raw_fd(), libc::TCSANOW, &termios);
        }
    }
    let you = You::here()?;
    let mut command = match start.program {
        Some((program, args)) => {
            let mut command = Command::new(program);
            command.args(args);
            command
        }
        None => login_shell(&you),
    };
    let (user_fd, controller_fd) = (user.as_raw_fd(), controller.as_raw_fd());
    // Its user side lives in the program only, once `command` goes.
    command.stdin(user.try_clone()?).stderr(user.try_clone()?).stdout(user);
    command.env("USER", &you.name).env("HOME", &you.home).envs(start.env);
    let working_directory = start.working_directory.and_then(|dir| CString::new(dir.as_os_str().as_bytes()).ok());
    // SAFETY: between fork and exec, only calls safe there (setsid, chdir, ioctl, close, signal),
    // on memory made before the fork.
    unsafe {
        command.pre_exec(move || {
            // Its own session, the PTY its terminal.
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            // A folder that is not there leaves it where it is, as a terminal does.
            if let Some(dir) = &working_directory {
                libc::chdir(dir.as_ptr());
            }
            if libc::ioctl(user_fd, libc::TIOCSCTTY as _, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            libc::close(user_fd);
            libc::close(controller_fd);
            for signal in [libc::SIGCHLD, libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGALRM] {
                libc::signal(signal, libc::SIG_DFL);
            }
            Ok(())
        });
    }
    let child = command.spawn().map_err(|e| {
        io::Error::new(e.kind(), format!("cannot start {}: {e}", command.get_program().to_string_lossy()))
    })?;
    drop(command);
    // SAFETY: flags of a descriptor this function holds.
    unsafe {
        let fd = controller.as_raw_fd();
        libc::fcntl(fd, libc::F_SETFL, libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK);
    }
    Ok(Pty { child, file: File::from(controller) })
}

/// A new PTY: its controlling side and its user's, neither inherited by a program started meanwhile.
fn open(window: WindowSize) -> io::Result<(OwnedFd, OwnedFd)> {
    let mut size = winsize(window);
    let (mut controller, mut user) = (0, 0);
    // SAFETY: the call writes two descriptors and reads `size`; nothing else is passed.
    if unsafe { libc::openpty(&mut controller, &mut user, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both were just opened by `openpty`, and are owned from here.
    let (controller, user) = unsafe { (OwnedFd::from_raw_fd(controller), OwnedFd::from_raw_fd(user)) };
    for fd in [&controller, &user] {
        // SAFETY: a flag on a descriptor held here.
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok((controller, user))
}

fn winsize(window: WindowSize) -> libc::winsize {
    let (rows, columns) = (window.num_lines, window.num_cols);
    libc::winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: columns.saturating_mul(window.cell_width),
        ws_ypixel: rows.saturating_mul(window.cell_height),
    }
}

/// Who runs the shell: from the environment, else the system's account.
struct You {
    name: String,
    home: String,
    shell: String,
}

impl You {
    fn here() -> io::Result<You> {
        let from_env = |key: &str| std::env::var(key).ok();
        if let (Some(name), Some(home), Some(shell)) = (from_env("USER"), from_env("HOME"), from_env("SHELL")) {
            return Ok(You { name, home, shell });
        }
        let account = account()?;
        Ok(You {
            name: from_env("USER").unwrap_or(account.name),
            home: from_env("HOME").unwrap_or(account.home),
            shell: from_env("SHELL").unwrap_or(account.shell),
        })
    }
}

/// This user's account, as the system has it.
fn account() -> io::Result<You> {
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = [0 as libc::c_char; 4096];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: the call fills `entry`, pointing into `buf`, both alive while read below.
    let status = unsafe { libc::getpwuid_r(libc::getuid(), &mut entry, buf.as_mut_ptr(), buf.len(), &mut found) };
    if status != 0 || found.is_null() {
        return Err(io::Error::other("this user's account is not found"));
    }
    // SAFETY: filled by the call above, each a C string in `buf`.
    let text = |ptr: *const libc::c_char| unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
    Ok(You { name: text(entry.pw_name), home: text(entry.pw_dir), shell: text(entry.pw_shell) })
}

/// Your login shell as Terminal.app starts it: through `login`, so it is a tty session, in the
/// folder it is started in (`-l`), its name led by `-` so it reads your login files. `-q` when you
/// silenced the login message in your home folder, which `login` looks for in the folder it starts
/// in only. zsh's `exec -a` gives the name.
fn login_shell(you: &You) -> Command {
    let name = you.shell.rsplit('/').next().unwrap_or(&you.shell);
    let exec = format!("exec -a -{name} {}", you.shell);
    let quiet = PathBuf::from(&you.home).join(".hushlogin").exists();
    let mut login = Command::new("/usr/bin/login");
    login.args([if quiet { "-qflp" } else { "-flp" }, &you.name, "/bin/zsh", "-fc", &exec]);
    login
}

impl EventedReadWrite for Pty {
    type Reader = File;
    type Writer = File;

    unsafe fn register(&mut self, poller: &Arc<Poller>, mut interest: Event, mode: PollMode) -> io::Result<()> {
        interest.key = READ_WRITE;
        // SAFETY: the file lives in `self`, as long as the event loop that registered it.
        unsafe { poller.add_with_mode(&self.file, interest, mode)? };
        let exit = self.exit_filter().ok_or_else(|| io::Error::other("no program to follow"))?;
        match poller.add_filter(exit, CHILD_EVENT, PollMode::Oneshot) {
            // Ended already (the kernel no longer watches a program that has): said at once.
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => poller.add_filter(
                Timer { id: CHILD_EVENT, timeout: Duration::from_millis(1) },
                CHILD_EVENT,
                PollMode::Oneshot,
            ),
            added => added,
        }
    }

    fn reregister(&mut self, poller: &Arc<Poller>, mut interest: Event, mode: PollMode) -> io::Result<()> {
        interest.key = READ_WRITE;
        poller.modify_with_mode(&self.file, interest, mode)
    }

    fn deregister(&mut self, poller: &Arc<Poller>) -> io::Result<()> {
        // Its end, once heard, is no longer watched: gone already, nothing to take off.
        if let Some(exit) = self.exit_filter() {
            let _ = poller.delete_filter(exit);
        }
        poller.delete(&self.file)
    }

    fn reader(&mut self) -> &mut File {
        &mut self.file
    }

    fn writer(&mut self) -> &mut File {
        &mut self.file
    }
}

impl EventedPty for Pty {
    /// Heard only once the program has ended: its status, waited for (at once, it has exited).
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        let status = match self.child.try_wait() {
            Ok(Some(status)) => Some(status),
            _ => self.child.wait().ok(),
        };
        Some(ChildEvent::Exited(status))
    }
}

impl OnResize for Pty {
    fn on_resize(&mut self, window: WindowSize) {
        let size = winsize(window);
        // SAFETY: the window size of a terminal this PTY holds, read from `size`. A resize that
        // fails leaves the old size, which the program keeps drawing at.
        unsafe { libc::ioctl(self.file.as_raw_fd(), libc::TIOCSWINSZ, &size) };
    }
}

impl Drop for Pty {
    /// Hangs up its program and waits for it (`Tapped` saw that its processes ended first).
    fn drop(&mut self) {
        // Only while it runs: once waited for, its pid may be another program's.
        if let (Ok(None), Ok(pid)) = (self.child.try_wait(), libc::pid_t::try_from(self.child.id())) {
            // SAFETY: a signal to the program this PTY started, not yet waited for.
            unsafe { libc::kill(pid, libc::SIGHUP) };
        }
        let _ = self.child.wait();
    }
}
