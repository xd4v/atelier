//! `atl`: boards and tasks from the command line (decisions.md §10). Thin: it reads the command
//! line, runs one operation from `atelier-core`, and prints the result.

mod args;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use args::{Cli, Command};
use atelier_core::actions::{self, Action};
use atelier_core::agents::{self, Detail, Report};
use atelier_core::board::Hook;
use atelier_core::date::today;
use atelier_core::json::Json;
use atelier_core::machine::Machine;
use atelier_core::protocol::{Reply, Request, Sent};
use atelier_core::settings;
use atelier_core::setup::{self, Answer, Copy, Ended, Ink, Setup};
use atelier_core::socket::{self, ClientError};
use atelier_core::space::PaneId;
use atelier_core::task::TaskId;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Run by agents' hooks, on every turn: it never fails one (a hook's failure can block an
    // agent), so it is read apart from every other command.
    if args.first().map(String::as_str) == Some("status") {
        status(&args[1..]);
        return ExitCode::SUCCESS;
    }
    let cli = match args::parse(&args) {
        Ok(cli) => cli,
        Err(usage) => {
            eprintln!("atl: {usage}");
            return ExitCode::from(2);
        }
    };
    if cli.command == Command::Help {
        print!("{}", args::HELP);
        return ExitCode::SUCCESS;
    }
    if cli.command == Command::Mcp {
        return mcp(cli.vault.as_deref());
    }
    let done = match &cli.command {
        Command::Setup => Some(setup(cli.vault.as_deref())),
        Command::Link(file) => Some(link(cli.vault.as_deref(), file)),
        Command::Open { path, line } => Some(open(path, *line)),
        Command::Send(text) => Some(send(text)),
        _ => None,
    };
    if let Some(done) = done {
        return match done {
            Ok(code) => code,
            Err(message) => {
                eprintln!("atl: {message}");
                ExitCode::from(1)
            }
        };
    }
    match vault_root(cli.vault.as_deref()).and_then(|root| run(&root, cli)) {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("atl: {message}");
            ExitCode::from(1)
        }
    }
}

/// `atl mcp`: answers an agent's MCP messages on stdin and stdout until it hangs up. In a task's
/// pane, that task is the one its tools act on when they name none.
fn mcp(vault: Option<&str>) -> ExitCode {
    let root = match vault_root(vault) {
        Ok(root) => root,
        Err(message) => {
            eprintln!("atl mcp: {message}");
            return ExitCode::from(1);
        }
    };
    let here = std::env::var("TASK_ID").ok().filter(|task| !task.is_empty());
    // The agent's pane, for the live tools: what it runs shows beside it.
    let pane = std::env::var(socket::PANE_ENV).ok().and_then(|pane| pane.parse().ok()).map(PaneId);
    let mut server = atelier_mcp::Server::new(root, today, here).with_app(app_socket(), pane);
    // Settings › Agents, as the agent starts: off, no tool to open a pane; an unreadable file, on.
    let settings = home().and_then(|home| settings::load(&settings::file(&home)).ok());
    if settings.is_some_and(|settings| !settings.agents.open_panes) {
        server = server.without_panes();
    }
    match atelier_mcp::serve(std::io::stdin().lock(), std::io::stdout().lock(), &mut server) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("atl mcp: {e}");
            ExitCode::from(1)
        }
    }
}

/// The task this pane is in: `TASK_ID`, else the branch checked out where it runs.
fn here() -> Option<String> {
    let branch = std::env::current_dir().ok().and_then(|dir| atelier_core::git::branch(&dir));
    actions::here(std::env::var("TASK_ID").ok().as_deref(), branch.as_deref())
}

/// Your home folder, to say paths under it as `~/`.
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// This pane's task's copies, made where missing, with what went wrong on the way.
fn task_copies(root: &Path) -> Result<(Machine, Vec<Copy>, Vec<String>), String> {
    let task = here().ok_or("run it in a task's pane, or in a copy on its branch (task/<id>)")?;
    let machine = Machine::here(root);
    let (copies, trouble) = setup::of_task(root, &machine, &task, home().as_deref())?;
    Ok((machine, copies, trouble))
}

/// The colours `atl` writes its lines in: a terminal's where one shows them, none for an agent or
/// a script reading the output.
fn ink() -> Ink {
    use std::io::IsTerminal;
    if std::io::stdout().is_terminal() { Ink::terminal() } else { Ink::plain() }
}

/// Runs a setup command in its copy through your login shell, as hooks run, in this terminal:
/// what it prints shows as it prints it, and it can ask you things.
fn exec(machine: &Machine, copy: &Copy, hook: &Hook) -> Ended {
    let started = std::time::Instant::now();
    let Some((shell, args)) = machine.hooks_shell.split_first() else {
        return Ended { exit: Err("no shell to run it in".into()), took: started.elapsed() };
    };
    let status = std::process::Command::new(shell)
        .args(args)
        .arg(&hook.cmd)
        .current_dir(&copy.dir)
        .env("MAIN_CHECKOUT", &copy.main_checkout)
        .env("REPO", &copy.name)
        .status();
    let exit = status.map(|status| status.code()).map_err(|e| format!("{shell}: {e}"));
    Ended { exit, took: started.elapsed() }
}

/// `atl setup`: sets this pane's task's copies up as `repos.yml` says, before your eyes, and says
/// what they lack; a new task's first pane runs it before your shell. A command never trusted is
/// asked about here, and skipped where nothing can be asked. Fails when a command did.
fn setup(vault: Option<&str>) -> Result<ExitCode, String> {
    use std::io::{BufRead, IsTerminal, Write};
    let root = vault_root(vault)?;
    let (machine, copies, mut trouble) = task_copies(&root)?;
    let trust = atelier_core::hook_trust::load(&root).unwrap_or_else(|e| {
        trouble.push(format!("the commands you trusted cannot be read ({e}): each is asked about"));
        Default::default()
    });
    let ink = ink();
    let bar = setup::bar(&ink);
    let terminal = std::io::stdin().is_terminal();
    let ask = |copy: &Copy, hook: &Hook, out: &mut dyn Write| {
        let secondary = (&ink.secondary, &ink.reset);
        if !terminal {
            let _ = writeln!(out, "{bar} {}not asked: no terminal to ask in, so not run{}", secondary.0, secondary.1);
            return Answer::No;
        }
        let _ = write!(out, "{bar} {}new here: run it? y yes \u{b7} a always \u{b7} n no{} ", secondary.0, secondary.1);
        let _ = out.flush();
        let mut said = String::new();
        let _ = std::io::stdin().lock().read_line(&mut said);
        match said.trim() {
            "a" | "always" => {
                let trusted = atelier_core::hook_trust::Trusted::setup(&copy.repo, &hook.cmd);
                if let Err(e) = atelier_core::hook_trust::trust(&root, &trusted) {
                    let _ = writeln!(out, "{bar} {}\u{d7} not kept as trusted: {e}{}", ink.failed, ink.reset);
                }
                Answer::Always
            }
            "y" | "yes" => Answer::Yes,
            _ => Answer::No,
        }
    };
    let lacks = |copy: &Copy| {
        setup::missing_in(&copy.main_checkout, &copy.dir).unwrap_or_else(|why| {
            eprintln!("atl setup: what {} lacks cannot be read: {why}", copy.name);
            Vec::new()
        })
    };
    let trusted = |copy: &Copy, hook: &Hook| trust.trusts_setup(&copy.repo, &hook.cmd);
    let mut out = std::io::stdout().lock();
    let repos_file = atelier_core::paths::tilde(&root.join(atelier_core::repos_file::FILE), home().as_deref());
    let task = Setup { copies: &copies, trouble: &trouble, repos_file: &repos_file };
    let done = setup::run(&task, &ink, trusted, ask, |copy, hook| exec(&machine, copy, hook), lacks, &mut out)
        .map_err(|e| format!("cannot write: {e}"))?;
    Ok(if done.failed > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS })
}

/// `atl link <file>`: links `file` of your checkout into the copy you are in (the task's only one,
/// elsewhere in its pane), and adds the line that does it to `repos.yml`, trusted, so every task's
/// copy of that repo gets it. Said as setup says what it runs.
fn link(vault: Option<&str>, file: &str) -> Result<ExitCode, String> {
    use std::io::Write;
    let root = vault_root(vault)?;
    let (machine, copies, _) = task_copies(&root)?;
    let cwd = std::env::current_dir().map_err(|e| format!("cannot tell where this is: {e}"))?;
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let inside = copies.iter().find(|copy| cwd.starts_with(real(&copy.dir)));
    let copy = match (inside, copies.as_slice()) {
        (Some(copy), _) | (None, [copy]) => copy,
        (None, []) => return Err("this task has no copy of a repo".into()),
        (None, _) => {
            let names: Vec<&str> = copies.iter().map(|copy| copy.name.as_str()).collect();
            return Err(format!("run it in the copy it is for: {}", names.join(", ")));
        }
    };
    // Named from where you are in the copy, as the shell would.
    let below = cwd.strip_prefix(real(&copy.dir)).unwrap_or(Path::new(""));
    let named = below.join(file);
    let inside =
        named.components().all(|part| matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir));
    if !inside {
        return Err(format!("{file}: name a file inside the repo, like .env or config/keys.json"));
    }
    let file = named.to_string_lossy().into_owned();
    if !copy.main_checkout.join(&file).exists() {
        return Err(format!("no {file} in {}", copy.main_said));
    }
    let line = setup::link_line(&file);
    atelier_core::repos_file::add_setup(&root, &copy.repo, &line)?;
    let trusted = atelier_core::hook_trust::Trusted::setup(&copy.repo, &line);
    atelier_core::hook_trust::trust(&root, &trusted).map_err(|e| format!("cannot keep it as trusted: {e}"))?;
    let hook = Hook { name: None, cmd: line };
    let ink = ink();
    let mut out = std::io::stdout().lock();
    let written = |out: &mut std::io::StdoutLock, text: &str| {
        out.write_all(text.as_bytes()).map_err(|e| format!("cannot write: {e}"))
    };
    written(&mut out, &setup::announced(&ink, copy, &hook))?;
    out.flush().map_err(|e| format!("cannot write: {e}"))?;
    let (ended, ok) = setup::ended_line(&ink, &exec(&machine, copy, &hook));
    written(&mut out, &ended)?;
    let repos_file = atelier_core::paths::tilde(&root.join(atelier_core::repos_file::FILE), home().as_deref());
    let (bar, secondary, reset) = (setup::bar(&ink), &ink.secondary, &ink.reset);
    let said = format!("{bar} {secondary}every new copy of {} links it:{reset} {repos_file}\n\n", copy.name);
    written(&mut out, &said)?;
    Ok(if ok { ExitCode::SUCCESS } else { ExitCode::from(1) })
}

/// Opens `path` in a tab of this pane's space (`atl open`): read from where `atl` runs, refused if
/// it is not there or outside a task's pane.
fn open(path: &str, line: Option<u32>) -> Result<ExitCode, String> {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let outside = "atl open shows a file in a task's space: run it in a task's pane in Atelier";
    let task = var("TASK_ID").and_then(|task| TaskId::parse(&task).ok()).ok_or(outside)?;
    let caller = var(socket::PANE_ENV).and_then(|pane| pane.parse::<u64>().ok()).map(PaneId);
    let here = std::env::current_dir().map_err(|e| format!("where atl runs cannot be read: {e}"))?;
    let path = here.join(path);
    if !path.is_file() {
        return Err(format!("no file at {}", path.display()));
    }
    let request =
        Request::OpenFile { task, caller, path: path.to_string_lossy().into_owned(), line: line.map(u64::from) };
    ask_app(request)
}

/// Types `text` into this task's agent's pane and sends it (`atl send`), from its pane or a
/// column's hook: refused outside a task, and failing when it could not, so a hook says so.
fn send(text: &str) -> Result<ExitCode, String> {
    let outside = "atl send types into a task's agent: run it in a task's pane or hook in Atelier";
    let task = std::env::var("TASK_ID").ok().and_then(|task| TaskId::parse(&task).ok()).ok_or(outside)?;
    ask_app(Request::Send { task, text: text.to_string() })
}

/// Asks the app that owns this pane (`atl open`, `atl send`), from its task's vault: done, or why
/// not.
fn ask_app(request: Request) -> Result<ExitCode, String> {
    let vault = std::env::var("ATELIER_VAULT").ok().filter(|vault| !vault.is_empty()).map(PathBuf::from);
    match socket::call(&app_socket(), &Sent { vault, request }, APP_WAIT) {
        Ok(Ok(_)) => Ok(ExitCode::SUCCESS),
        Ok(Err(refused)) => Err(refused.message),
        Err(ClientError::NotRunning) => Err("Atelier is not running: open it, then again".into()),
        Err(failed) => Err(failed.to_string()),
    }
}

/// How long `atl open` and `atl send` wait for the app to answer: it answers at once.
const APP_WAIT: Duration = Duration::from_secs(5);

/// Where the app that owns this pane listens: `ATELIER_SOCKET`, else where an app listens by
/// default.
fn app_socket() -> PathBuf {
    std::env::var(socket::SOCKET_ENV).ok().filter(|path| !path.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let support = home.map_or_else(std::env::temp_dir, |home| settings::support_dir(&home));
        socket::default_path(&support, &std::env::temp_dir())
    })
}

/// The most of a hook's payload `atl status` reads, and how long it waits for it: a hook that
/// sends nothing, or never closes stdin, does not hold it up.
const MAX_PAYLOAD: u64 = 64 * 1024;
const PAYLOAD_WAIT: Duration = Duration::from_millis(100);

/// The JSON an agent's hook sent on stdin, if it sent any: never read from a terminal.
fn hook_payload() -> Option<Json> {
    use std::io::{IsTerminal, Read};
    if std::io::stdin().is_terminal() {
        return None;
    }
    let (sent, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::stdin().take(MAX_PAYLOAD).read_to_string(&mut text);
        let _ = sent.send(text);
    });
    let text = read.recv_timeout(PAYLOAD_WAIT).ok()?;
    Json::parse(text.trim()).ok()
}

/// How long `atl status` waits for the app: a stuck app never stalls an agent's hook.
const STATUS_TIMEOUT: Duration = Duration::from_millis(200);

/// `atl status working | waiting | done` (decisions.md §7): tells the app that owns this pane
/// what its agent is doing. Outside a task's pane, or with no app running, it does nothing, at
/// once, silently: the hooks are global. What is wrong is said on stderr, never as a failure.
/// At a turn's start, what the app answers (its task's news) is printed for the harness to read.
fn status(args: &[String]) {
    let Some((word, flags)) = args.split_first() else {
        eprintln!("atl status: say working, waiting or done");
        return;
    };
    // `running`: a command the agent runs in its own shell; it is working, with that command.
    let running = word == "running";
    let Some(report) = (if running { Some(Report::Working) } else { Report::parse(word) }) else {
        eprintln!("atl status: say working, waiting or done, not `{word}`");
        return;
    };
    let mut said = Detail::default();
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        // A turn starts (pi's `before_agent_start`): its task's news is printed. Takes no value.
        if flag == "--turn" {
            said.turn = true;
            continue;
        }
        let value = flags.next().cloned();
        let number = || {
            let read = value.as_deref().and_then(|value| value.parse::<i64>().ok());
            if read.is_none() {
                eprintln!("atl status: {flag} takes a number, not {}", value.as_deref().unwrap_or("nothing"));
            }
            read
        };
        match flag.as_str() {
            "--harness" => said.harness = value,
            "--session" => said.session = value,
            // How to bring the session back, `{session}` for it: what Atelier types after a relaunch.
            "--resume" => said.resume = value,
            "--message" => said.message = value,
            "--command" => said.command = value,
            // Said by a pi extension written before the command log went (revamp item 3): let be.
            "--cwd" => {}
            "--ended" => said.ended = value,
            "--exit" => said.exit = number().and_then(|exit| i32::try_from(exit).ok()),
            "--duration-ms" => said.duration_ms = number().and_then(|ms| u64::try_from(ms).ok()),
            other => {
                eprintln!(
                    "atl status: `{other}` is not one of --harness, --session, --resume, --message, --command, --cwd, --ended, --exit, --duration-ms, --turn"
                );
                return;
            }
        }
    }
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let (Some(task), Some(pane)) = (var("TASK_ID"), var(socket::PANE_ENV)) else { return };
    let (Ok(task), Ok(pane)) = (TaskId::parse(&task), pane.parse::<u64>()) else {
        eprintln!("atl status: TASK_ID `{task}` and ATELIER_PANE `{pane}` do not name a pane");
        return;
    };
    let path = app_socket();
    // What the hook sent on stdin (Claude Code and Codex send JSON); what was said with flags wins.
    let payload = hook_payload();
    // A notification that does not wait on you (Claude's idle reminder) changes nothing.
    if report == Report::NeedsYou && payload.as_ref().is_some_and(|payload| !agents::waits_on_you(payload)) {
        return;
    }
    let payload = payload.map(|payload| agents::from_payload(&payload)).unwrap_or_default();
    let harness = said.harness.or(payload.harness);
    // A command is the one starting (`running`); after a tool runs, its payload still names it.
    let command = said.command.or(payload.command).filter(|_| running);
    // At a turn's start, its task's news comes back, printed as the harness reads it.
    let turn = said.turn || payload.turn;
    let printed_for = harness.clone();
    let detail = Detail {
        harness,
        session: said.session.or(payload.session),
        // atl runs in its agent's environment: the profiles it was started in come back with it.
        resume: said.resume.map(|resume| agents::in_profiles(&resume, var)),
        message: said.message.or(payload.message),
        command,
        ended: said.ended.or(payload.ended),
        exit: said.exit.or(payload.exit),
        duration_ms: said.duration_ms.or(payload.duration_ms),
        turn,
    };
    let request = Request::Status { task, pane: PaneId(pane), report, detail };
    // Its pane's vault: the app finds the agent there, then its task and pane (several vaults).
    let sent = Sent { vault: var("ATELIER_VAULT").map(PathBuf::from), request };
    match socket::call(&path, &sent, STATUS_TIMEOUT) {
        Ok(Ok(Reply::Said { text })) if turn => {
            print!("{}", atelier_core::news::for_harness(printed_for.as_deref(), &text))
        }
        Ok(Ok(_)) | Err(ClientError::NotRunning) => {}
        Ok(Err(refused)) => eprintln!("atl status: {refused}"),
        Err(failed) => eprintln!("atl status: {failed}"),
    }
}

/// `--vault`, else `ATELIER_VAULT`, else `~/Atelier`.
fn vault_root(flag: Option<&str>) -> Result<PathBuf, String> {
    let env = std::env::var("ATELIER_VAULT").ok();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    // The vault chosen at the app's first run, so `atl` and the app agree.
    let remembered = home
        .as_deref()
        .and_then(|home| settings::load(&settings::file(home)).ok())
        .and_then(|settings| settings.current().map(PathBuf::from));
    settings::locate_vault(flag.or(env.as_deref()), remembered.as_deref(), home.as_deref())
        .ok_or_else(|| "cannot find your home folder: pass --vault <path>".to_string())
}

fn run(root: &Path, cli: Cli) -> Result<String, String> {
    let Command::Act(action) = cli.command else { return Ok(args::HELP.to_string()) };
    // A task command naming none: the task of the pane it runs in, else of the branch checked out
    // there.
    let here = || {
        let branch = std::env::current_dir().ok().and_then(|dir| atelier_core::git::branch(&dir));
        actions::here(std::env::var("TASK_ID").ok().as_deref(), branch.as_deref())
    };
    let action = match action {
        Action::TaskShow { task: None } => Action::TaskShow { task: here() },
        Action::TaskPath { task: None } => Action::TaskPath { task: here() },
        Action::TaskSection { name, task: None } => Action::TaskSection { name, task: here() },
        Action::TaskNew { title, board, status, id, spec, repos, from: None } => {
            Action::TaskNew { title, board, status, id, spec, repos, from: here() }
        }
        action => action,
    };
    let done = actions::perform(root, action, cli.json, &today())?;
    if let Some(problems) = done.problems {
        eprint!("{problems}");
    }
    Ok(done.out)
}
