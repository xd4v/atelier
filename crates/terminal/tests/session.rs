//! A real program on a real PTY.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use atelier_terminal::screen::{CellPoint, Palette, Run, SelectionKind};
use atelier_terminal::session::{Options, Session, hang_up_sessions, working_directory};
use atelier_terminal::size::GridSize;

const PALETTE: Palette = Palette {
    ansi: [
        0x000000, 0xaa0000, 0x00aa00, 0xaaaa00, 0x0000aa, 0xaa00aa, 0x00aaaa, 0xaaaaaa, 0x555555, 0xff5555, 0x55ff55,
        0xffff55, 0x5555ff, 0xff55ff, 0x55ffff, 0xffffff,
    ],
    foreground: 0xe6e6ea,
    background: 0x0e0f13,
    dim_foreground: 0x8b8d98,
};

fn options(program: &str, args: &[&str]) -> Options {
    Options {
        program: Some((program.into(), args.iter().map(|a| a.to_string()).collect())),
        working_directory: None,
        env: HashMap::new(),
        size: GridSize { columns: 40, lines: 6 },
        cell_width: 7,
        cell_height: 20,
        scrollback: 100,
        restore: Vec::new(),
        palette: PALETTE,
    }
}

/// The screen as the view would hold it: each line's runs, kept up to date frame by frame.
#[derive(Default)]
struct Screen(BTreeMap<usize, Vec<Run>>);

impl Screen {
    fn text(&self) -> String {
        self.0
            .values()
            .map(|runs| runs.iter().map(|r| r.text.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Takes frames until `done` holds for the screen, for up to five seconds.
fn wait_for(session: &Session, screen: &mut Screen, done: impl Fn(&Screen) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let frame = session.frame();
        if frame.full {
            screen.0.clear();
        }
        screen.0.extend(frame.rows);
        if done(screen) {
            return true;
        }
        sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn a_shell_s_folder_follows_its_cd() {
    let start = std::env::temp_dir().canonicalize().unwrap();
    let mut options = options("/bin/sh", &[]);
    options.working_directory = Some(start.clone());
    let session = Session::spawn(options).unwrap();
    let pid = session.pid().expect("a running shell has a process");
    assert_eq!(working_directory(pid), Some(start));
    assert!(session.write(b"cd /usr\r".as_slice()));
    let deadline = Instant::now() + Duration::from_secs(5);
    while working_directory(pid) != Some(PathBuf::from("/usr")) && Instant::now() < deadline {
        sleep(Duration::from_millis(10));
    }
    assert_eq!(working_directory(pid), Some(PathBuf::from("/usr")));
    assert_eq!(working_directory(u32::MAX), None, "no such process");
}

#[test]
fn a_pane_s_folder_is_its_foreground_program_s() {
    let shell_folder = std::env::temp_dir().canonicalize().unwrap();
    let mut options = options("/bin/sh", &["-i"]);
    options.working_directory = Some(shell_folder.clone());
    let session = Session::spawn(options).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains('$')), "a prompt");
    assert_eq!(session.folder(), Some(shell_folder.clone()), "at the prompt, the shell's");
    // A foreground job elsewhere: what it prints is relative to its folder, not the shell's.
    assert!(session.write(b"(cd /usr && exec sleep 10)\r".as_slice()));
    let deadline = Instant::now() + Duration::from_secs(5);
    while session.folder() != Some(PathBuf::from("/usr")) && Instant::now() < deadline {
        sleep(Duration::from_millis(10));
    }
    assert_eq!(session.folder(), Some(PathBuf::from("/usr")));
}

#[test]
fn shell_integration_marks_become_commands() {
    let script = "printf '\\033]7;file://mac/tmp/my%%20dir\\007\\033]133;C;cmdline_url=make%%20it\\007'; \
                  sleep 0.2; printf 'built\\033]133;D;3\\033\\\\'; sleep 5";
    let session = Session::spawn(options("/bin/sh", &["-c", script])).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut commands = Vec::new();
    while commands.is_empty() && Instant::now() < deadline {
        commands = session.take_commands();
        sleep(Duration::from_millis(10));
    }
    let [command] = &commands[..] else { panic!("one command: {commands:?}") };
    assert_eq!(command.line.as_deref(), Some("make it"));
    assert_eq!(command.cwd, Some(PathBuf::from("/tmp/my dir")));
    assert_eq!(command.exit, Some(3));
    assert!(command.duration >= Duration::from_millis(150), "{:?}", command.duration);
    assert_eq!(session.shell_cwd(), Some(PathBuf::from("/tmp/my dir")));
    assert!(session.take_commands().is_empty(), "taken once");
    let mut screen = Screen::default();
    assert!(
        wait_for(&session, &mut screen, |s| s.text().trim() == "built"),
        "marks never reach the screen: {:?}",
        screen.text()
    );
}

#[test]
fn a_running_command_and_its_last_output_are_known() {
    let script = "printf '\\033]133;C;cmdline_url=cargo%%20test\\007first'; sleep 0.3; printf 'second'; sleep 5";
    let session = Session::spawn(options("/bin/sh", &["-c", script])).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut running = None;
    while running.is_none() && Instant::now() < deadline {
        running = session.running();
        sleep(Duration::from_millis(10));
    }
    let first = running.expect("a command runs");
    assert_eq!(first.line.as_deref(), Some("cargo test"));
    sleep(Duration::from_millis(500));
    let later = session.running().expect("still running");
    assert_eq!(later.started, first.started, "the same command");
    assert!(later.last_output >= first.last_output + Duration::from_millis(250), "its second output: {later:?}");
}

/// Output, then a two-line prompt (marked `ours` or not) that clears the screen and redraws itself
/// on the clear key, as a line editor with the integration's binding does.
fn prompt(mark: &str) -> String {
    format!(
        "for i in 1 2 3 4 5 6 7 8; do echo out $i; done; \
         printf '\\033]133;{mark}\\007two-line\\r\\nprompt$ '; stty raw -echo; \
         key=$(dd bs=1 count=7 2>/dev/null | od -An -tx1 | tr -d ' \\n'); \
         [ \"$key\" = 1b5b393939397e ] && printf '\\033[H\\033[2Jtwo-line\\r\\nprompt$ '; sleep 5"
    )
}

#[test]
fn clearing_at_a_prompt_keeps_the_whole_prompt() {
    let session = Session::spawn(options("/bin/sh", &["-c", &prompt("A;atelier")])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("prompt$")), "{}", screen.text());
    // The same screen throughout: a row that is not cleared stays in it.
    session.clear();
    let cleared = |s: &Screen| s.text().trim_end() == "two-line\nprompt$";
    assert!(wait_for(&session, &mut screen, cleared), "{:?}", screen.text());
    session.scroll(10);
    assert!(wait_for(&session, &mut screen, cleared), "no scrollback left: {:?}", screen.text());
}

#[test]
fn clearing_at_a_prompt_that_is_not_ours_keeps_the_cursor_s_line() {
    let session = Session::spawn(options("/bin/sh", &["-c", &prompt("A")])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("prompt$")), "{}", screen.text());
    session.clear();
    assert!(wait_for(&session, &mut screen, |s| s.text().trim_end() == "prompt$"), "{:?}", screen.text());
}

#[test]
fn clearing_elsewhere_keeps_the_cursor_s_line() {
    let script = "for i in 1 2 3 4 5 6 7 8; do echo out $i; done; printf 'working'; sleep 5";
    let session = Session::spawn(options("/bin/sh", &["-c", script])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("working")), "{}", screen.text());
    session.clear();
    assert!(wait_for(&session, &mut screen, |s| s.text().trim_end() == "working"), "{:?}", screen.text());
}

#[test]
fn output_reaches_the_grid_with_its_style() {
    let session = Session::spawn(options("/bin/sh", &["-c", "printf '\\033[1mhi\\033[0m there'; sleep 5"])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("hi there")), "{}", screen.text());
    let line = &screen.0[&0];
    assert!(line[0].bold && line[0].text == "hi", "{line:?}");
}

#[test]
fn a_program_asking_for_the_kitty_keyboard_protocol_is_told_it_has_it() {
    // As pi starts: push its flags, ask which are on, and read the answer.
    let script = "stty raw -echo; printf '\\033[>7u\\033[?u'; \
                  r=$(dd bs=1 count=5 2>/dev/null | od -An -c | tr -d ' \\n'); stty sane; printf 'reply:%s.' \"$r\"; sleep 5";
    let session = Session::spawn(options("/bin/sh", &["-c", script])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("reply:033[?1u.")), "{}", screen.text());
    assert!(session.frame().modes.disambiguate);
}

#[test]
fn a_prompt_takes_back_the_kitty_keyboard_protocol_a_program_left_on() {
    // A program that pushed it and died without popping it (pi killed), then the shell's prompt:
    // Ctrl-C must reach the shell as Ctrl-C again.
    let script = "printf '\\033[>1u'; sleep 0.3; printf 'gone\\033]133;A\\007$ '; sleep 5";
    let session = Session::spawn(options("/bin/sh", &["-c", script])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |_| session.frame().modes.disambiguate), "pushed");
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("gone")), "{}", screen.text());
    assert!(wait_for(&session, &mut screen, |_| !session.frame().modes.disambiguate), "taken back at the prompt");
}

#[test]
fn typed_bytes_reach_the_program() {
    let session = Session::spawn(options("/bin/cat", &[])).unwrap();
    assert!(session.write(b"typed\r".as_slice()));
    let mut screen = Screen::default();
    // The PTY echoes the line, then `cat` prints it back.
    assert!(wait_for(&session, &mut screen, |s| s.text().matches("typed").count() == 2), "{}", screen.text());
}

#[test]
fn a_resize_reaches_the_program() {
    let mut session = Session::spawn(options("/bin/sh", &["-c", "read x; stty size; sleep 5"])).unwrap();
    session.resize(GridSize { columns: 50, lines: 7 });
    assert!(session.write(b"\r".as_slice()));
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("7 50")), "{}", screen.text());
}

#[test]
fn the_environment_and_working_directory_are_passed() {
    let mut opts = options("/bin/sh", &["-c", "printf '%s %s' \"$ATELIER_CHECK\" \"$(pwd -P)\"; sleep 5"]);
    opts.env.insert("ATELIER_CHECK".into(), "passed".into());
    let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    opts.working_directory = Some(PathBuf::from(&dir));
    // Wide enough that the temp path does not wrap.
    opts.size = GridSize { columns: 200, lines: 6 };
    let session = Session::spawn(opts).unwrap();
    let mut screen = Screen::default();
    let expected = format!("passed {}", dir.display());
    assert!(wait_for(&session, &mut screen, |s| s.text().contains(&expected)), "{}", screen.text());
}

#[test]
fn a_pane_says_it_is_atelier_and_adds_no_other_terminal_s_variables() {
    let script = "printf '[%s|%s|%s]' \"$TERM_PROGRAM\" \"${ALACRITTY_WINDOW_ID-none}\" \"${WINDOWID-none}\"; sleep 5";
    let session = Session::spawn(options("/bin/sh", &["-c", script])).unwrap();
    let mut screen = Screen::default();
    // What this test inherited passes on (the app drops it at launch); nothing is added.
    let inherited = |key: &str| std::env::var(key).unwrap_or_else(|_| "none".into());
    let expected = format!("[Atelier|{}|{}]", inherited("ALACRITTY_WINDOW_ID"), inherited("WINDOWID"));
    assert!(wait_for(&session, &mut screen, |s| s.text().contains(&expected)), "{}", screen.text());
}

/// A 1 x 1 PNG, as base64.
const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

#[test]
fn an_image_a_program_prints_is_kept_and_placed_where_it_printed_it() {
    let script = format!("printf 'ab\\033_Ga=T,f=100,c=3,r=2,i=4,q=2;{DOT}\\033\\\\cd'; sleep 5");
    let session = Session::spawn(options("/bin/sh", &["-c", &script])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("cd")), "{}", screen.text());
    assert_eq!(screen.text().trim_end(), "ab\n     cd", "the image's cells blank, the text after it past them");
    let placed = session.placed(1).expect("kept, as placement 1");
    assert_eq!((placed.columns, placed.rows, placed.image.width), (3, 2, 1));
}

#[test]
fn a_program_asking_a_cell_s_size_or_about_images_is_answered() {
    let script = format!("printf '\\033[16t'; sleep 0.2; printf '\\033_Ga=q,i=31,f=100;{DOT}\\033\\\\'; sleep 5");
    let session = Session::spawn(options("/bin/sh", &["-c", &script])).unwrap();
    let mut screen = Screen::default();
    // The answers come back as input, which the PTY echoes.
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("[6;20;7t")), "{}", screen.text());
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("_Gi=31;OK")), "{}", screen.text());
    assert!(session.placed(1).is_none(), "a question keeps nothing");
}

#[test]
fn a_cell_s_size_is_the_one_the_view_measured() {
    let session = Session::spawn(options("/bin/sh", &["-c", "sleep 0.3; printf '\\033[16t'; sleep 5"])).unwrap();
    session.set_cell_size(17, 40);
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("[6;40;17t")), "{}", screen.text());
}

#[test]
fn a_phrase_is_found_off_the_ui_thread_then_selected_and_shown() {
    let script = "echo Needle here; for i in $(seq 1 20); do echo after $i; done; sleep 5";
    let session = Session::spawn(options("/bin/sh", &["-c", script])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("after 20")), "{}", screen.text());
    let finder = session.reader();
    let found = std::thread::spawn(move || finder.find("needle")).join().unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    session.show_found(&found[0]);
    assert_eq!(session.selected_text().as_deref(), Some("Needle"));
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("Needle here")), "scrolled to it: {}", screen.text());
}

#[test]
fn a_pane_starts_with_what_it_showed_before_its_program_s_output_below() {
    let shown =
        Session::spawn(options("/bin/sh", &["-c", "printf 'old \\033[31mred\\033[0m line\\n'; sleep 5"])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&shown, &mut screen, |s| s.text().contains("old red line")), "{}", screen.text());
    let kept = std::thread::spawn({
        let reader = shown.reader();
        move || reader.history()
    })
    .join()
    .unwrap();
    assert!(String::from_utf8_lossy(&kept).contains("\x1b[0;31mred"), "its colour kept");
    let mut again = options("/bin/sh", &["-c", "echo new; sleep 5"]);
    again.restore = kept;
    let session = Session::spawn(again).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("new")), "{}", screen.text());
    let text = screen.text();
    let (old, new) = (text.find("old red line"), text.find("new"));
    assert!(old.is_some() && old < new, "the old above the new: {text}");
}

#[test]
fn pi_is_told_a_pane_draws_kitty_images_and_opens_hyperlinks() {
    // Hyperlinks (David, 9 December 2026): told none, pi writes `text (url)` and the text opens nothing.
    let said = "printf '<%s %s>' \"$PI_IMAGE_PROTOCOL\" \"$PI_HYPERLINKS\"; sleep 5";
    let session = Session::spawn(options("/bin/sh", &["-c", said])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("<kitty 1>")), "{}", screen.text());
}

#[test]
fn the_exit_code_is_reported() {
    let session = Session::spawn(options("/bin/sh", &["-c", "exit 3"])).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while session.exit_code().is_none() && Instant::now() < deadline {
        sleep(Duration::from_millis(10));
    }
    assert_eq!(session.exit_code(), Some(3));
    assert!(!session.write(b"x".as_slice()));
}

#[test]
fn a_program_s_question_gets_an_answer() {
    // `ESC [6n` asks where the cursor is; the answer comes back as input, which the PTY echoes.
    let session = Session::spawn(options("/bin/sh", &["-c", "printf '\\033[6n'; sleep 5"])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("[1;1R")), "{}", screen.text());
}

#[test]
fn the_title_a_program_sets_is_kept() {
    let session = Session::spawn(options("/bin/sh", &["-c", "printf '\\033]0;building\\007'; sleep 5"])).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while session.title().is_none() && Instant::now() < deadline {
        let _ = session.frame();
        sleep(Duration::from_millis(10));
    }
    assert_eq!(session.title().as_deref(), Some("building"));
}

#[test]
fn the_bell_is_reported_once() {
    let session = Session::spawn(options("/bin/sh", &["-c", "printf '\\a'; sleep 5"])).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !session.take_bell() {
        assert!(Instant::now() < deadline, "the bell never rang");
        sleep(Duration::from_millis(10));
    }
    assert!(!session.take_bell(), "taken once");
}

#[test]
fn a_bracketed_paste_reaches_the_program_wrapped() {
    // `cat -v` shows the escape bytes: the program sees the paste markers, and only those.
    let session = Session::spawn(options("/bin/sh", &["-c", "printf '\\033[?2004h'; exec cat -v"])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |_| true));
    sleep(Duration::from_millis(100));
    assert!(session.paste("hi\x1b[201~there\n"));
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("^[[200~hi[201~there")), "{}", screen.text());
}

#[test]
fn a_plain_paste_sends_returns() {
    let session = Session::spawn(options("/bin/cat", &[])).unwrap();
    assert!(session.paste("one\ntwo\n"));
    let mut screen = Screen::default();
    // Each line is echoed as typed, then printed back by `cat`.
    assert!(wait_for(&session, &mut screen, |s| s.text().matches("two").count() == 2), "{}", screen.text());
}

#[test]
fn typing_returns_to_the_live_screen() {
    let session = Session::spawn(options("/bin/sh", &["-c", "seq 1 100; exec cat"])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("100")), "{}", screen.text());
    session.scroll(10);
    assert_eq!(session.frame().scrolled, 10);
    session.write(b"x".as_slice());
    assert_eq!(session.frame().scrolled, 0);
}

#[test]
fn a_selection_copies_from_the_screen() {
    let session = Session::spawn(options("/bin/sh", &["-c", "printf 'copy me'; sleep 5"])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains("copy me")), "{}", screen.text());
    session.select(CellPoint { line: 0, column: 0, right_half: false }, SelectionKind::Line);
    assert_eq!(session.selected_text().as_deref(), Some("copy me"));
    session.clear_selection();
    assert_eq!(session.selected_text(), None);
}

#[test]
fn stopping_the_foreground_job_ends_it_and_never_the_shell() {
    let session = Session::spawn(options("/bin/sh", &["-i"])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |s| s.text().contains('$')), "a prompt");
    assert!(!session.stop_foreground(), "at its prompt the shell is the job: never stopped");
    // A job that ignores Ctrl-C: insisting stops it anyway.
    assert!(session.write(b"sh -c \"trap '' INT; sleep 30; echo slept\"\r".as_slice()));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !session.stop_foreground() && Instant::now() < deadline {
        sleep(Duration::from_millis(10));
    }
    // What the shell prints, a line of its own: not the command line echoed as typed.
    let printed = |screen: &Screen, words: &str| screen.text().lines().any(|line| line.trim_end() == words);
    assert!(session.write(b"echo still-here\r".as_slice()));
    assert!(wait_for(&session, &mut screen, |s| printed(s, "still-here")), "{}", screen.text());
    assert!(!printed(&screen, "slept"), "the job was stopped, not let finish");
    let tail = session.tail_text(2);
    assert!(tail.starts_with("still-here\n") && tail.ends_with('$'), "read back as text: {tail:?}");
}

/// Whether a process is still there (a zombie not yet reaped counts as gone).
fn alive(pid: u32) -> bool {
    let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

/// The pids whose parent is `parent`.
fn children(parent: u32) -> Vec<u32> {
    let out = std::process::Command::new("pgrep").args(["-P", &parent.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|line| line.trim().parse().ok()).collect()
}

#[test]
fn a_session_let_go_ends_login_its_shell_and_what_runs_in_it() {
    // As the app starts your shell: through `login`, which waits for its shell and ignores the
    // hangup alacritty sends it, the shell in its own process group, a job in the foreground.
    let user = std::env::var("USER").unwrap();
    let args = ["-qflp", &user, "/bin/zsh", "-fc", "exec /bin/zsh -f -i"];
    let session = Session::spawn(options("/usr/bin/login", &args)).unwrap();
    let login = session.pid().unwrap();
    let mut screen = Screen::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while children(login).is_empty() && Instant::now() < deadline {
        sleep(Duration::from_millis(20));
    }
    let shell = children(login)[0];
    session.write(b"sleep 60\r".to_vec());
    let job = loop {
        let _ = wait_for(&session, &mut screen, |_| true);
        if let Some(job) = children(shell).first().copied() {
            break job;
        }
        assert!(Instant::now() < deadline, "the job started");
        sleep(Duration::from_millis(20));
    };
    drop(session);
    let deadline = Instant::now() + Duration::from_secs(5);
    while [login, shell, job].iter().any(|pid| alive(*pid)) && Instant::now() < deadline {
        sleep(Duration::from_millis(20));
    }
    let left: Vec<u32> = [login, shell, job].into_iter().filter(|pid| alive(*pid)).collect();
    // Never left behind, even when this fails.
    for pid in &left {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
    assert!(left.is_empty(), "still running: {left:?} of login {login}, shell {shell}, job {job}");
}

#[test]
fn a_session_let_go_hangs_up_all_that_runs_on_its_terminal_as_a_closed_window_does() {
    // A shell's prompt workers (powerlevel10k's) and anything else it left in the background, in
    // a group of their own: left running, each held the pane's terminal, of macOS's 511, for ever.
    let script =
        "(set -m; sleep 600 & echo \"left $!\"; (trap '' HUP; exec sleep 600) & echo \"kept $!\"); exec sleep 600";
    let session = Session::spawn(options("/bin/sh", &["-c", script])).unwrap();
    let mut screen = Screen::default();
    let started = |s: &Screen| s.text().contains("left ") && s.text().contains("kept ");
    assert!(wait_for(&session, &mut screen, started), "{}", screen.text());
    let pid = |word: &str| -> u32 {
        let text = screen.text();
        let line = text.lines().find_map(|line| line.trim().strip_prefix(word)).unwrap();
        line.trim().parse().unwrap()
    };
    let (left, kept) = (pid("left "), pid("kept "));
    drop(session);
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(left) && Instant::now() < deadline {
        sleep(Duration::from_millis(20));
    }
    let (left_alive, kept_alive) = (alive(left), alive(kept));
    for pid in [left, kept] {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
    assert!(!left_alive, "{left}, in the background, still running");
    assert!(kept_alive, "{kept} ignores the hangup, as `nohup` asks: kept, as a terminal keeps it");
}

#[test]
fn quitting_hangs_up_what_a_pane_left_in_the_background() {
    // As the app quits: its process ending hangs up only each pane's program and its foreground,
    // and a prompt's workers, each in a group of its own, ran on for ever, each holding a terminal.
    let script = "(set -m; sleep 600 & echo \"left $!\"); exec sleep 600";
    let session = Session::spawn(options("/bin/sh", &["-c", script])).unwrap();
    let program = session.pid().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let left = loop {
        let text = session.tail_text(5);
        if let Some(pid) = text.lines().find_map(|line| line.trim().strip_prefix("left ")) {
            break pid.trim().parse::<u32>().unwrap();
        }
        assert!(Instant::now() < deadline, "started: {text:?}");
        std::thread::sleep(Duration::from_millis(10));
    };
    hang_up_sessions(&[program]);
    while (alive(left) || alive(program)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let (left_alive, program_alive) = (alive(left), alive(program));
    let _ = std::process::Command::new("kill").args(["-9", &left.to_string()]).status();
    assert!(!left_alive, "{left}, in the background, still running");
    assert!(!program_alive, "the pane's program {program} still running");
    drop(session);
}

#[test]
fn a_session_let_go_as_soon_as_it_starts_ends_login() {
    let user = std::env::var("USER").unwrap();
    // Without your startup files: a test never starts your prompt's workers, which a shell
    // killed as it starts leaves running.
    let args = ["-flp", &user, "/bin/zsh", "-fc", "exec -a -zsh /bin/zsh -f"];
    let session = Session::spawn(options("/usr/bin/login", &args)).unwrap();
    let login = session.pid().unwrap();
    sleep(Duration::from_millis(30));
    drop(session);
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(login) && Instant::now() < deadline {
        sleep(Duration::from_millis(20));
    }
    let shells = children(login);
    let left = alive(login);
    for pid in shells.iter().chain([login].iter()) {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
    assert!(!left, "login {login} still running, with {shells:?}");
}

#[test]
fn a_program_that_ends_lets_go_of_its_terminal_while_its_pane_stays() {
    // macOS has a few hundred terminals in all: a pane whose program ended (its view kept, or
    // never let go of, as a test's) must not hold one.
    let session = Session::spawn(options("/bin/sh", &["-c", "tty; read x"])).unwrap();
    let mut screen = Screen::default();
    assert!(wait_for(&session, &mut screen, |screen| screen.text().contains("/dev/ttys")));
    let tty = screen.text().lines().find(|line| line.starts_with("/dev/ttys")).unwrap().trim().to_string();
    assert!(std::path::Path::new(&tty).exists());
    session.write(b"\n".to_vec());
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::path::Path::new(&tty).exists() && Instant::now() < deadline {
        sleep(Duration::from_millis(10));
    }
    assert!(session.exit_code().is_some(), "it ended");
    assert!(!std::path::Path::new(&tty).exists(), "{tty} let go of, the session still here");
    drop(session);
}
