//! `atl`: boards and tasks from the command line (decisions.md §10). Thin: it reads the command
//! line, runs one operation from `atelier-core`, and prints the result.

mod args;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use args::{Cli, Command};
use atelier_core::actions::{self, Action};
use atelier_core::agents::{self, Detail, Report};
use atelier_core::date::today;
use atelier_core::json::Json;
use atelier_core::protocol::{Request, Sent};
use atelier_core::settings;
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
    match atelier_mcp::serve(std::io::stdin().lock(), std::io::stdout().lock(), &mut server) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("atl mcp: {e}");
            ExitCode::from(1)
        }
    }
}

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
                    "atl status: `{other}` is not one of --harness, --session, --resume, --message, --command, --cwd, --ended, --exit, --duration-ms"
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
    let detail = Detail {
        harness,
        session: said.session.or(payload.session),
        resume: said.resume,
        message: said.message.or(payload.message),
        command,
        ended: said.ended.or(payload.ended),
        exit: said.exit.or(payload.exit),
        duration_ms: said.duration_ms.or(payload.duration_ms),
    };
    let request = Request::Status { task, pane: PaneId(pane), report, detail };
    // Its pane's vault: the app finds the agent there, then its task and pane (several vaults).
    let sent = Sent { vault: var("ATELIER_VAULT").map(PathBuf::from), request };
    match socket::call(&path, &sent, STATUS_TIMEOUT) {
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
        .and_then(|home| settings::load(&settings::support_dir(home).join("settings.json")).ok())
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
        action => action,
    };
    let done = actions::perform(root, action, cli.json, &today())?;
    if let Some(problems) = done.problems {
        eprint!("{problems}");
    }
    Ok(done.out)
}
