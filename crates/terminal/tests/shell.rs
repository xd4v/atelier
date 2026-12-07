//! Shell integration on real shells: each one, started as a pane starts it, reports the commands
//! run at its prompt, and still reads the user's own startup files.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::{env, fs};

use atelier_terminal::integration::{self, FILES};
use atelier_terminal::marks::Command;
use atelier_terminal::screen::Palette;
use atelier_terminal::session::{Options, Session};
use atelier_terminal::size::GridSize;

/// A home of its own, with the integration's scripts installed in it; removed when dropped.
struct Home(PathBuf);

impl Home {
    fn new(files: &[(&str, &str)]) -> Home {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("atelier-shell-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let home = env::temp_dir().join(name);
        for (path, text) in files {
            write(&home.join(path), text);
        }
        for (path, text) in FILES {
            write(&home.join("integration").join(path), text);
        }
        // Its real path: the temp folder is behind a symlink, and a shell reports where it is.
        Home(home.canonicalize().unwrap())
    }

    fn integration(&self) -> PathBuf {
        self.0.join("integration")
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `shell` started as a pane starts it (without `login`, which would reset the home).
fn start(shell: &str, home: &Home) -> Session {
    start_with(shell, home, &[])
}

/// As `start`, `extra` added to its environment.
fn start_with(shell: &str, home: &Home, extra: &[(&str, &str)]) -> Session {
    let major = integration::bash_major(shell);
    let launch = integration::plan(shell, major, Some(&home.integration()), |_| None);
    let mut env: HashMap<String, String> = launch.env;
    env.extend(extra.iter().map(|(key, value)| (key.to_string(), value.to_string())));
    env.insert("HOME".into(), home.0.to_string_lossy().into_owned());
    // The test's own history and prompt settings stay out of the shell under test.
    env.insert("HISTFILE".into(), home.0.join(".history").to_string_lossy().into_owned());
    Session::spawn(Options {
        program: Some(("/bin/zsh".into(), vec!["-fc".into(), launch.exec])),
        working_directory: Some(home.0.clone()),
        env,
        size: GridSize { columns: 100, lines: 30 },
        cell_width: 7,
        cell_height: 20,
        scrollback: 200,
        restore: Vec::new(),
        palette: Palette { ansi: [0; 16], foreground: 0, background: 0, dim_foreground: 0 },
    })
    .unwrap()
}

/// Types `line` and waits for the command it runs.
fn run(session: &Session, line: &str) -> Command {
    assert!(session.write(format!("{line}\r").into_bytes()));
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let mut commands = session.take_commands();
        if !commands.is_empty() {
            sleep(Duration::from_millis(100));
            commands.extend(session.take_commands());
            assert_eq!(commands.len(), 1, "one line, one command: {commands:?}");
            return commands.remove(0);
        }
        sleep(Duration::from_millis(10));
    }
    panic!("`{line}` was never reported");
}

/// Waits up to five seconds for the screen to show `text`; the screen as last seen.
fn shows(session: &Session, text: &str) -> Result<(), String> {
    screen_where(session, |screen| screen.contains(text))
}

/// Waits up to five seconds for the screen, its trailing blank rows dropped, to pass `done`.
fn screen_where(session: &Session, done: impl Fn(&str) -> bool) -> Result<(), String> {
    // A frame carries the rows that changed since the last one: kept here, row by row.
    let mut rows = BTreeMap::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let frame = session.frame();
        if frame.full {
            rows.clear();
        }
        for (line, runs) in frame.rows {
            rows.insert(line, runs.iter().map(|run| run.text.as_str()).collect::<String>());
        }
        let screen = rows.values().cloned().collect::<Vec<_>>().join("\n").trim_end().to_string();
        if done(&screen) {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(screen);
        }
        sleep(Duration::from_millis(10));
    }
}

/// The same session in every shell: a `cd`, a failure (`failing` exits 3), a slow command, and the
/// user's rc file.
fn reports_commands(shell: &str, rc: (&str, &str), failing: &str) -> Session {
    let home = Home::new(&[rc]);
    let session = start(shell, &home);
    let home_path = home.0.clone();

    let cd = run(&session, "cd /usr");
    assert_eq!((cd.line.as_deref(), cd.cwd.as_deref(), cd.exit), (Some("cd /usr"), Some(home_path.as_path()), Some(0)));
    let failed = run(&session, failing);
    assert_eq!(failed.line.as_deref(), Some(failing));
    assert_eq!((failed.cwd.as_deref(), failed.exit), (Some(Path::new("/usr")), Some(3)));
    let slow = run(&session, "sleep 0.3");
    assert!(slow.duration >= Duration::from_millis(250), "{:?}", slow.duration);
    let echo = run(&session, "echo \"rc=$ATELIER_TEST_RC zd=${ZDOTDIR-unset} env=${ENV-unset} \u{e9}\"");
    assert_eq!(echo.line.as_deref(), Some("echo \"rc=$ATELIER_TEST_RC zd=${ZDOTDIR-unset} env=${ENV-unset} \u{e9}\""));
    assert_eq!(echo.exit, Some(0));
    if let Err(screen) = shows(&session, "rc=yes zd=unset env=unset \u{e9}") {
        panic!("the user's rc file ran, and nothing of ours is left:\n{screen}");
    }
    run(&session, "echo \"hook=${MINE:+ran}\"");
    if let Err(screen) = shows(&session, "hook=ran") {
        panic!("the user's own prompt hook still runs:\n{screen}");
    }
    clears_to_the_prompt(&session);
    session
}

/// ⌘K: the prompt alone on the screen, and no scrollback left behind it.
fn clears_to_the_prompt(session: &Session) {
    session.clear();
    if let Err(screen) = screen_where(session, |screen| screen == "$") {
        panic!("only the prompt is left:\n{screen}");
    }
    session.scroll(20);
    if let Err(screen) = screen_where(session, |screen| screen == "$") {
        panic!("and no scrollback:\n{screen}");
    }
    session.scroll(-20);
}

#[test]
fn zsh_reports_its_commands() {
    let session = reports_commands(
        "/bin/zsh",
        (".zshrc", "export ATELIER_TEST_RC=yes\nPS1='$ '\n_mine() { MINE=1 }\nprecmd_functions+=(_mine)\n"),
        "(exit 3)",
    );
    // In vi mode the key starts like Escape; zsh still reads it whole.
    run(&session, "bindkey -v");
    clears_to_the_prompt(&session);
}

/// A line given to the shell's first prompt runs once, after the user's startup files: what it
/// sees is what they set, and it is gone from the environment by then (a subshell never runs it).
fn runs_a_line_after_the_startup_files(shell: &str, rc: (&str, &str)) {
    let home = Home::new(&[rc]);
    let line = "echo \"first:$ATELIER_TEST_RC:${ATELIER_FIRST_PROMPT-gone}\"";
    let session = start_with(shell, &home, &[(integration::FIRST_PROMPT, line)]);
    shows(&session, "first:yes:gone").unwrap_or_else(|screen| panic!("{shell}: {screen}"));
    let again = run(&session, "echo \"again:${ATELIER_FIRST_PROMPT-gone}\"");
    assert_eq!(again.exit, Some(0));
    shows(&session, "again:gone").unwrap_or_else(|screen| panic!("{shell}: {screen}"));
    let text = session.reader().lines().join("\n");
    assert_eq!(text.matches("first:yes").count(), 1, "{shell}: once\n{text}");
}

#[test]
fn zsh_runs_a_line_after_zshrc() {
    runs_a_line_after_the_startup_files("/bin/zsh", (".zshrc", "export ATELIER_TEST_RC=yes\nPS1='$ '\n"));
}

#[test]
fn zsh_runs_the_line_on_the_terminal_whatever_a_prompt_did_with_its_output() {
    // As Powerlevel10k's instant prompt does: the output of .zshrc to a file, input from nowhere,
    // given back by a precmd of its own, which runs after Atelier's (registered before .zshrc).
    let zshrc = concat!(
        "exec {saved}>&1\n",
        "exec >$HOME/captured 2>&1 </dev/null\n",
        "_give_back() { exec >&$saved 2>&1 </dev/tty; precmd_functions=(${precmd_functions:#_give_back}) }\n",
        "precmd_functions+=(_give_back)\n",
        "export ATELIER_TEST_RC=yes\nPS1='$ '\n",
    );
    let home = Home::new(&[(".zshrc", zshrc)]);
    let line = "read -t 1 answer; echo \"first:$ATELIER_TEST_RC:${answer:-none}\"";
    let session = start_with("/bin/zsh", &home, &[(integration::FIRST_PROMPT, line)]);
    sleep(Duration::from_millis(300));
    assert!(session.write(b"typed\r".as_slice()));
    shows(&session, "first:yes:typed").unwrap_or_else(|screen| panic!("on the terminal, read from it: {screen}"));
    let captured = fs::read_to_string(home.0.join("captured")).unwrap_or_default();
    assert!(!captured.contains("first:"), "never into the prompt's capture: {captured}");
}

#[test]
fn bash_3_runs_a_line_after_its_profile() {
    runs_a_line_after_the_startup_files("/bin/bash", (".bash_profile", "export ATELIER_TEST_RC=yes\nPS1='$ '\n"));
}

#[test]
fn bash_5_runs_a_line_after_its_profile() {
    let bash = "/opt/homebrew/bin/bash";
    if !Path::new(bash).exists() {
        assert!(env::var_os("CI").is_none(), "CI must have {bash}");
        eprintln!("skipped: no {bash} (brew install bash)");
        return;
    }
    runs_a_line_after_the_startup_files(bash, (".bash_profile", "export ATELIER_TEST_RC=yes\nPS1='$ '\n"));
}

#[test]
fn bash_3_reports_its_commands() {
    assert_eq!(integration::bash_major("/bin/bash"), Some(3));
    let profile = "export ATELIER_TEST_RC=yes\nPS1='$ '\n_mine() { MINE=$((MINE+1)); }\nPROMPT_COMMAND=_mine\n";
    let session = reports_commands("/bin/bash", (".bash_profile", profile), "sh -c 'exit 3'");
    // Its DEBUG trap never sees a line that is only a subshell: that line is not reported, and
    // the next one is reported right.
    assert!(session.write(b"(exit 4)\r".as_slice()));
    let next = run(&session, "true");
    assert_eq!((next.line.as_deref(), next.exit), (Some("true"), Some(0)));
    // In vi mode, where Ctrl-L is not bound, ⌘K still keeps the prompt.
    run(&session, "set -o vi");
    clears_to_the_prompt(&session);
}

#[test]
fn bash_5_reports_its_commands() {
    let bash = "/opt/homebrew/bin/bash";
    if !Path::new(bash).exists() {
        // CI installs it; on a Mac without it the test says so rather than passing quietly.
        assert!(env::var_os("CI").is_none(), "CI must have {bash}");
        eprintln!("skipped: no {bash} (brew install bash)");
        return;
    }
    assert!(integration::bash_major(bash).is_some_and(|major| major >= 5));
    let profile = "export ATELIER_TEST_RC=yes\nPS1='$ '\n_mine() { MINE=$((MINE+1)); }\nPROMPT_COMMAND=_mine\n";
    reports_commands(bash, (".bash_profile", profile), "(exit 3)");
}
