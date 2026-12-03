//! `atl`: boards and tasks from the command line (decisions.md §10). Thin: it reads the command
//! line, runs one operation from `atelier-core`, and prints the result.

mod args;
mod output;

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use args::{Cli, Command, EditArg};
use atelier_core::agents::{self, Detail, Report};
use atelier_core::date::today;
use atelier_core::json::Json;
use atelier_core::ops::{self, Edit, NewTask};
use atelier_core::protocol::Request;
use atelier_core::settings;
use atelier_core::socket::{self, ClientError};
use atelier_core::space::PaneId;
use atelier_core::task::{Task, TaskId, Value};
use atelier_core::vault::Vault;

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
        let slot = match flag.as_str() {
            "--harness" => &mut said.harness,
            "--session" => &mut said.session,
            "--message" => &mut said.message,
            "--command" => &mut said.command,
            other => {
                eprintln!("atl status: `{other}` is not one of --harness, --session, --message, --command");
                return;
            }
        };
        *slot = flags.next().cloned();
    }
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let (Some(task), Some(pane)) = (var("TASK_ID"), var("ATELIER_PANE")) else { return };
    let (Ok(task), Ok(pane)) = (TaskId::parse(&task), pane.parse::<u64>()) else {
        eprintln!("atl status: TASK_ID `{task}` and ATELIER_PANE `{pane}` do not name a pane");
        return;
    };
    let path = var(socket::SOCKET_ENV).map(PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let support = home.map_or_else(std::env::temp_dir, |home| settings::support_dir(&home));
        socket::default_path(&support, &std::env::temp_dir())
    });
    // What the hook sent on stdin (Claude Code and Codex send JSON); what was said with flags wins.
    let payload = hook_payload();
    // A notification that does not wait on you (Claude's idle reminder) changes nothing.
    if report == Report::NeedsYou && payload.as_ref().is_some_and(|payload| !agents::waits_on_you(payload)) {
        return;
    }
    let payload = payload.map(|payload| agents::from_payload(&payload)).unwrap_or_default();
    let harness = said.harness.or(payload.harness);
    let profile = harness.as_deref().and_then(agents::Harness::parse).map(agents::Harness::profile_var).and_then(var);
    // A command is the one starting (`running`); after a tool runs, its payload still names it.
    let command = said.command.or(payload.command).filter(|_| running);
    let detail = Detail {
        harness,
        session: said.session.or(payload.session),
        profile,
        message: said.message.or(payload.message),
        command,
    };
    let request = Request::Status { task, pane: PaneId(pane), report, detail };
    match socket::call(&path, &request, STATUS_TIMEOUT) {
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
        .and_then(|settings| settings.vault);
    settings::locate_vault(flag.or(env.as_deref()), remembered.as_deref(), home.as_deref())
        .ok_or_else(|| "cannot find your home folder: pass --vault <path>".to_string())
}

fn run(root: &Path, cli: Cli) -> Result<String, String> {
    let json = cli.json;
    let vault = match Vault::load(root) {
        Ok(vault) => vault,
        // `board new` makes the first board of a new vault.
        Err(e) if e.kind() == io::ErrorKind::NotFound && matches!(cli.command, Command::BoardNew { .. }) => {
            Vault::default()
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(format!(
                "no vault at {}: create a board with `atl board new <name>`, or set ATELIER_VAULT",
                root.display()
            ));
        }
        Err(e) => return Err(format!("cannot read the vault at {}: {e}", root.display())),
    };
    if let Some(problems) = output::problems(&vault) {
        eprint!("{problems}");
    }

    match cli.command {
        Command::Help => Ok(args::HELP.to_string()),
        Command::BoardList => Ok(output::boards(&vault, json)),
        Command::BoardNew { name, columns } => {
            let (path, columns) =
                ops::create_board(root, &vault, &name, columns.as_deref()).map_err(|e| e.to_string())?;
            Ok(output::created_board(&name, &columns, &path, json))
        }
        Command::TaskList { board, status } => output::tasks(&vault, board.as_deref(), status.as_deref(), json)
            .ok_or_else(|| format!("no board `{}` in this vault", board.unwrap_or_default())),
        Command::TaskNew { title, board, status, id, spec } => {
            let created = today();
            let new = NewTask {
                board: &board,
                title: &title,
                status: status.as_deref(),
                id: id.as_deref(),
                spec: spec.as_deref().unwrap_or_default(),
                created: &created,
                repos: &[],
            };
            let (id, path) = ops::create_task(root, &vault, &new).map_err(|e| e.to_string())?;
            let task = Task::load(&path).map_err(|e| e.to_string())?;
            Ok(output::created_task(&board, &id, task.status().unwrap_or_default(), &path, json))
        }
        Command::TaskShow { task } => {
            let (board, summary) = vault.resolve(&task).map_err(|e| format!("`{task}`: {e}"))?;
            let path = ops::task_path(root, board.name(), &summary.id);
            let loaded = Task::load(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(output::task(board.name(), &summary.id, &path, &loaded, json))
        }
        Command::TaskMove { task, status } => {
            let (board, summary) = vault.resolve(&task).map_err(|e| format!("`{task}`: {e}"))?;
            let moved = ops::move_task(root, &vault, &task, &status).map_err(|e| e.to_string())?;
            let path = ops::task_path(root, board.name(), &summary.id);
            Ok(output::changed("moved", board.name(), &summary.id, &path, &moved, json))
        }
        Command::TaskEdit { task, edits } => {
            let (board, summary) = vault.resolve(&task).map_err(|e| format!("`{task}`: {e}"))?;
            let today = today();
            let edits = edits
                .into_iter()
                .map(|edit| match edit {
                    EditArg::Title(title) => Ok(Edit::Title(title)),
                    EditArg::Set(key, value) => Value::parse_inline(&value)
                        .map(|value| Edit::Field(key.clone(), value))
                        .map_err(|e| format!("--set {key}: {}", e.message)),
                    EditArg::Decision(text) => Ok(Edit::Decision { date: today.clone(), text }),
                })
                .collect::<Result<Vec<_>, String>>()?;
            let edited = ops::edit_task(root, &vault, &task, &edits).map_err(|e| e.to_string())?;
            let path = ops::task_path(root, board.name(), &summary.id);
            Ok(output::changed("edited", board.name(), &summary.id, &path, &edited, json))
        }
    }
}
