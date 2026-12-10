//! What panes cost in open files, and that hundreds of them fit beside the vault's reads
//! (decisions.md §13): counted in this process, which holds its panes as the app holds them. The
//! tests take turns, each counting the same process's files.

use std::collections::HashMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use atelier_core::vault::Vault;
use atelier_terminal::screen::Palette;
use atelier_terminal::session::{Options, Session};
use atelier_terminal::size::GridSize;

/// What one pane holds open in the app, at most: its terminal, and the queue its reader thread
/// waits on.
const PER_PANE: usize = 2;

/// A space's two panes, a hundred spaces open.
const PANES: usize = 200;
const AGENTS: usize = 20;
const TASKS: usize = 500;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const PALETTE: Palette = Palette { ansi: [0; 16], foreground: 0xffffff, background: 0, dim_foreground: 0x888888 };

/// The files this process holds open now, as the kernel lists them.
fn open_now() -> usize {
    let entry = std::mem::size_of::<libc::proc_fdinfo>();
    let mut fds = vec![libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 }; 32_768];
    let size = libc::c_int::try_from(fds.len() * entry).unwrap();
    // SAFETY: the kernel writes at most `size` bytes into `fds`, which holds exactly that many.
    let written =
        unsafe { libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), size) };
    usize::try_from(written).expect("this process's files listed") / entry
}

/// A pane whose program waits, as an idle shell does.
fn pane() -> Session {
    Session::spawn(Options {
        program: Some(("/bin/sh".into(), vec!["-c".into(), "exec sleep 600".into()])),
        working_directory: None,
        env: HashMap::new(),
        size: GridSize { columns: 80, lines: 24 },
        cell_width: 7,
        cell_height: 20,
        scrollback: 100,
        restore: Vec::new(),
        palette: PALETTE,
    })
    .expect("a pane starts")
}

/// A fresh folder, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("atelier-open-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir.canonicalize().unwrap())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) {
    let ran = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(ran.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ran.stderr));
}

/// A task's worktree as code state reads it: a branch one commit ahead of main, and an edit.
fn worktree(dir: &Path) -> PathBuf {
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["config", "user.name", "T"]);
    std::fs::write(repo.join("a.rs"), "fn a() {}\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "a"]);
    git(&repo, &["checkout", "-qb", "task/t"]);
    std::fs::write(repo.join("b.rs"), "fn b() {}\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "b"]);
    std::fs::write(repo.join("a.rs"), "fn a() { b() }\n").unwrap();
    repo
}

#[test]
fn a_pane_holds_a_few_files_open_and_gives_them_back_when_it_closes() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let before = open_now();
    let panes: Vec<Session> = (0..20).map(|_| pane()).collect();
    let held = open_now().saturating_sub(before);
    assert!(held <= 20 * PER_PANE, "20 panes hold {held} files: {:.1} each", held as f64 / 20.0);
    drop(panes);
    let deadline = Instant::now() + Duration::from_secs(10);
    while open_now() > before {
        assert!(Instant::now() < deadline, "closed, they still hold {} files", open_now() - before);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_hundred_spaces_and_a_vault_of_five_hundred_tasks_never_run_out_of_files() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // As the app does first thing (a test run from a pane would inherit it anyway).
    atelier_core::limits::raise_open_files().expect("the limit raised");
    let before = open_now();
    let panes: Vec<Session> = (0..PANES).map(|_| pane()).collect();
    // Agents waiting on an answer (`wait_for_exit` holds its connection): both ends here, the
    // app's and the agent's.
    let dir = TempDir::new("scale");
    let listener = UnixListener::bind(dir.0.join("s")).unwrap();
    let agents: Vec<(UnixStream, UnixStream)> = (0..AGENTS)
        .map(|_| {
            let agent = UnixStream::connect(dir.0.join("s")).unwrap();
            (agent, listener.accept().unwrap().0)
        })
        .collect();
    let at_rest = open_now().saturating_sub(before);

    // On top, all at once: the vault read whole, and every task's code state read with git on as
    // many threads as the background has.
    for i in 0..TASKS {
        let task = format!("---\nstatus: todo\n---\n\n# Task {i}\n");
        let path = dir.0.join(format!("vault/boards/b{}/task-{i}.md", i % 5));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, task).unwrap();
    }
    let repo = worktree(&dir.0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let (busy, peak) = (AtomicBool::new(true), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while busy.load(Ordering::Relaxed) {
                peak.fetch_max(open_now(), Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let reading = scope.spawn(|| {
            (0..5)
                .map(|_| Vault::load(&dir.0.join("vault")).map(|vault| (vault.problems(), vault.boards().count())))
                .collect::<Vec<_>>()
        });
        let code: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| (0..100 / threads + 1).map(|_| atelier_core::changes::read(&repo)).collect::<Vec<_>>())
            })
            .collect();
        for read in reading.join().unwrap() {
            let (problems, boards) = read.expect("the vault read");
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(boards, 5);
        }
        for read in code.into_iter().flat_map(|thread| thread.join().unwrap()) {
            let changes = read.expect("code state read");
            assert_eq!((changes.commits, changes.uncommitted), (1, true));
        }
        busy.store(false, Ordering::Relaxed);
    });
    let peak = peak.into_inner().saturating_sub(before);
    // Each pane its few, each agent its two ends here, and the bursts beside them: a pipe or two
    // per git a thread runs, a file per thread reading the vault.
    let budget = PANES * PER_PANE + AGENTS * 2 + threads * 8;
    assert!(peak <= budget, "{PANES} panes and {AGENTS} agents: {at_rest} at rest, {peak} at most, over {budget}");
    assert!(budget < atelier_core::limits::WANTED as usize / 4, "room to spare under the raised limit");
    drop((panes, agents));
}
