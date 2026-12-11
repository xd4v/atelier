//! Reading `oyez`'s command line. Our own parser: a handful of subcommands and flags do not need a
//! dependency (CLAUDE.md).

use std::fmt;

pub use oyez_core::actions::{Action, Change};

pub const HELP: &str = "oyez: your boards and tasks, from a terminal

usage: oyez [--vault <path>] [--json] <command>

  board list                          boards, with their tasks per column
  board new <name> [--columns a,b,c]  a new board (columns default to todo, ongoing, review, done)
  task list [--board <b>] [--status <s>]
  task new <title> --board <b> [--status <s>] [--id <id>] [--spec <text>] [--repo <address>]...
                                      in a task's pane, its repos unless --repo names some
  task show [<task>]                  the task file; <task> is an id, board/id or a branch (task/<id>);
                                      none: this pane's task, else this branch's
  task path [<task>]                  the task file's path
  task section <name> [<task>]        one `## <name>` section of it, e.g. Implementation
  task move <task> [<status>] [--board <b>]
                                      to a column, another board, or both; on
                                      another board it keeps its column if it can,
                                      else lands in the first
  task edit <task> [--title <t>] [--set key=value]...
  setup                               this task's copies of its repos set up (repos.yml), and what
                                      they lack said; a new task's first pane runs it
  link <file>                         a file of your checkout linked into this copy, and into every
                                      task's (repos.yml), e.g. oyez link .env
  open <file> [--line <n>]            the file in a tab of this pane's space, beside it, e.g. oyez
                                      open docs/plan.md
  send <text>                         typed into this task's agent's pane and sent, as ⌘L does,
                                      e.g. from a column's hook: oyez send /quality-check
  status working|waiting|done         an agent's state, from its hooks, in a task's pane
  mcp                                 the MCP server, for an agent (its MCP config runs it)

  --vault <path>  the vault (default: $OYEZ_VAULT, then ~/oyez)
  --json          machine-readable output, for scripts and agents
";

#[derive(Debug, PartialEq, Eq)]
pub struct Cli {
    pub vault: Option<String>,
    pub json: bool,
    pub command: Command,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Act(Action),
    /// Serves MCP on stdin and stdout, for an agent.
    Mcp,
    /// Sets this pane's task's copies up (`repos.yml`), and says what they lack.
    Setup,
    /// Links a file from your checkout into this copy, and into every task's (`repos.yml`).
    Link(String),
    /// Opens a file in a tab of this pane's space, at a line if given.
    Open {
        path: String,
        line: Option<u32>,
    },
    /// Types a message into this task's agent's pane and sends it, as ⌘L does.
    Send(String),
}

/// A command line `oyez` cannot run, and why.
#[derive(Debug, PartialEq, Eq)]
pub struct Usage(pub String);

impl fmt::Display for Usage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (see `oyez help`)", self.0)
    }
}

pub fn parse(args: &[String]) -> Result<Cli, Usage> {
    let (mut vault, mut json, mut help) = (None, false, false);
    let mut words = Vec::new();
    let mut flags = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        match name {
            "--json" => json = true,
            "--help" | "-h" => help = true,
            flag if flag.starts_with("--") => {
                let value = match inline {
                    Some(value) => value,
                    None => args.next().cloned().ok_or_else(|| Usage(format!("`{flag}` needs a value")))?,
                };
                if flag == "--vault" {
                    vault = Some(value);
                } else {
                    flags.push((flag.to_string(), value));
                }
            }
            _ => words.push(arg.as_str()),
        }
    }
    let command = if help { Command::Help } else { command(&words, flags)? };
    Ok(Cli { vault, json, command })
}

fn command(words: &[&str], flags: Vec<(String, String)>) -> Result<Command, Usage> {
    let usage = |message: &str| Err(Usage(message.to_string()));
    Ok(match words {
        [] | ["help"] => Command::Help,
        ["mcp"] => {
            options(&flags, "mcp", &[])?;
            Command::Mcp
        }
        ["setup"] => {
            options(&flags, "setup", &[])?;
            Command::Setup
        }
        ["link"] => return usage("`link` needs a file from your checkout, like `oyez link .env`"),
        ["link", file] => {
            options(&flags, "link", &[])?;
            Command::Link(file.to_string())
        }
        ["open"] => return usage("`open` needs a file, like `oyez open docs/plan.md`"),
        ["open", file] => {
            let mut line = None;
            for (_, value) in options(&flags, "open", &["--line"])? {
                line = Some(value.parse().map_err(|_| Usage(format!("--line is a line number, not `{value}`")))?);
            }
            Command::Open { path: file.to_string(), line }
        }
        ["send"] => return usage("`send` needs what to send, like `oyez send /quality-check`"),
        ["send", text @ ..] => {
            options(&flags, "send", &[])?;
            Command::Send(text.join(" "))
        }
        ["board"] => return usage("`board` needs a subcommand: board list, board new <name>"),
        ["board", "list"] => {
            options(&flags, "board list", &[])?;
            Command::Act(Action::BoardList)
        }
        ["board", "new"] => return usage("`board new` needs a name"),
        ["board", "new", name] => {
            let mut columns = None;
            for (flag, value) in options(&flags, "board new", &["--columns"])? {
                if flag == "--columns" {
                    columns =
                        Some(value.split(',').map(str::trim).filter(|c| !c.is_empty()).map(String::from).collect());
                }
            }
            Command::Act(Action::BoardNew { name: name.to_string(), columns })
        }
        ["task"] => return usage("`task` needs a subcommand: list, new, show, path, section, move, edit"),
        ["task", "list"] => {
            let (mut board, mut status) = (None, None);
            for (flag, value) in options(&flags, "task list", &["--board", "--status"])? {
                match flag.as_str() {
                    "--board" => board = Some(value),
                    _ => status = Some(value),
                }
            }
            Command::Act(Action::TaskList { board, status })
        }
        ["task", "new", title @ ..] => {
            let title = title.join(" ");
            if title.trim().is_empty() {
                return usage("`task new` needs a title");
            }
            let (mut board, mut status, mut id, mut spec, mut repos) = (None, None, None, None, Vec::new());
            for (flag, value) in options(&flags, "task new", &["--board", "--status", "--id", "--spec", "--repo"])? {
                match flag.as_str() {
                    "--board" => board = Some(value),
                    "--status" => status = Some(value),
                    "--id" => id = Some(value),
                    "--repo" => repos.push(value),
                    _ => spec = Some(value),
                }
            }
            let Some(board) = board else { return usage("`task new` needs --board <board>") };
            let repos = (!repos.is_empty()).then_some(repos);
            Command::Act(Action::TaskNew { title, board, status, id, spec, repos, from: None })
        }
        ["task", "show"] => {
            options(&flags, "task show", &[])?;
            Command::Act(Action::TaskShow { task: None })
        }
        ["task", "show", task] => {
            options(&flags, "task show", &[])?;
            Command::Act(Action::TaskShow { task: Some(task.to_string()) })
        }
        ["task", "path"] => {
            options(&flags, "task path", &[])?;
            Command::Act(Action::TaskPath { task: None })
        }
        ["task", "path", task] => {
            options(&flags, "task path", &[])?;
            Command::Act(Action::TaskPath { task: Some(task.to_string()) })
        }
        ["task", "section"] => return usage("`task section` needs a name: task section Implementation"),
        ["task", "section", name, task @ ..] if task.len() <= 1 => {
            options(&flags, "task section", &[])?;
            let task = task.first().map(|task| task.to_string());
            Command::Act(Action::TaskSection { name: name.to_string(), task })
        }
        ["task", "move", task, status @ ..] if status.len() <= 1 => {
            let (mut board, mut status) = (None, status.first().map(|status| status.to_string()));
            for (flag, value) in options(&flags, "task move", &["--board", "--status"])? {
                match flag.as_str() {
                    "--board" => board = Some(value),
                    _ if status.is_some() => return usage("`task move` takes one status"),
                    _ => status = Some(value),
                }
            }
            if status.is_none() && board.is_none() {
                return usage("`task move` needs a status, a board or both: task move <task> <status> [--board <b>]");
            }
            Command::Act(Action::TaskMove { task: task.to_string(), status, board })
        }
        ["task", "edit", task] => {
            let mut edits = Vec::new();
            for (flag, value) in options(&flags, "task edit", &["--title", "--set"])? {
                edits.push(match flag.as_str() {
                    "--title" => Change::Title(value),
                    _ => match value.split_once('=') {
                        Some((key, value)) => Change::Set(key.to_string(), value.to_string()),
                        None => return usage("`--set` takes key=value"),
                    },
                });
            }
            if edits.is_empty() {
                return usage("nothing to edit: use --title or --set key=value");
            }
            Command::Act(Action::TaskEdit { task: task.to_string(), edits, board: None })
        }
        ["board" | "task", sub, ..]
            if !matches!(*sub, "list" | "new" | "show" | "path" | "section" | "move" | "edit") =>
        {
            return Err(Usage(format!("unknown command `{} {sub}`", words[0])));
        }
        ["board" | "task", _, rest @ ..] => {
            return Err(Usage(format!("unexpected `{}`", rest.last().copied().unwrap_or_default())));
        }
        [word, ..] => return Err(Usage(format!("unknown command `{word}`"))),
    })
}

/// `flags`, if each is one `command` takes.
fn options(flags: &[(String, String)], command: &str, allowed: &[&str]) -> Result<Vec<(String, String)>, Usage> {
    match flags.iter().find(|(flag, _)| !allowed.contains(&flag.as_str())) {
        Some((flag, _)) => Err(Usage(format!("`{flag}` is not an option of `{command}`"))),
        None => Ok(flags.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(line: &str) -> Result<Cli, Usage> {
        parse(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    fn command(line: &str) -> Command {
        cli(line).unwrap().command
    }

    fn usage(line: &str) -> String {
        cli(line).unwrap_err().0
    }

    #[test]
    fn no_command_or_help_is_help() {
        assert_eq!(command(""), Command::Help);
        assert_eq!(command("help"), Command::Help);
        assert_eq!(command("--help"), Command::Help);
        assert_eq!(command("task -h"), Command::Help);
    }

    #[test]
    fn mcp_serves_agents() {
        assert_eq!(command("mcp"), Command::Mcp);
        assert_eq!(cli("mcp --vault /v").unwrap().vault.as_deref(), Some("/v"));
        assert!(cli("mcp now").is_err());
    }

    #[test]
    fn setup_and_link_set_a_task_s_copies_up() {
        assert_eq!(command("setup"), Command::Setup);
        assert_eq!(command("link .env"), Command::Link(".env".into()));
        assert_eq!(command("open docs/plan.md"), Command::Open { path: "docs/plan.md".into(), line: None });
        assert_eq!(command("open a.yml --line 12"), Command::Open { path: "a.yml".into(), line: Some(12) });
        assert!(usage("open").contains("a file"), "{}", usage("open"));
        assert!(usage("open a --line x").contains("line number"));
        assert!(usage("link").contains("a file"), "{}", usage("link"));
        assert!(cli("setup now").is_err());
    }

    #[test]
    fn send_joins_its_words_as_echo_does() {
        assert_eq!(
            command("send /quality-check and add your report"),
            Command::Send("/quality-check and add your report".into())
        );
        let words = ["send", "two  spaces", "kept"].map(String::from);
        assert_eq!(parse(&words).unwrap().command, Command::Send("two  spaces kept".into()), "quoted, as written");
        assert!(usage("send").contains("what to send"), "{}", usage("send"));
        assert!(usage("send hi --task x").contains("--task"));
    }

    #[test]
    fn global_flags_go_anywhere() {
        let parsed = cli("task --json list --vault ~/vault").unwrap();
        assert_eq!((parsed.vault.as_deref(), parsed.json), (Some("~/vault"), true));
        assert_eq!(cli("--vault=/v board list").unwrap().vault.as_deref(), Some("/v"));
    }

    #[test]
    fn board_commands() {
        assert_eq!(command("board list"), Command::Act(Action::BoardList));
        assert_eq!(command("board new core"), Command::Act(Action::BoardNew { name: "core".into(), columns: None }));
        assert_eq!(
            command("board new core --columns todo,doing,,done"),
            Command::Act(Action::BoardNew {
                name: "core".into(),
                columns: Some(vec!["todo".into(), "doing".into(), "done".into()])
            })
        );
    }

    #[test]
    fn task_new_joins_the_title_words() {
        assert_eq!(
            command("task new Undo for task moves --board core --id undo --status todo --spec=Moves"),
            Command::Act(Action::TaskNew {
                title: "Undo for task moves".into(),
                board: "core".into(),
                status: Some("todo".into()),
                id: Some("undo".into()),
                spec: Some("Moves".into()),
                repos: None,
                from: None,
            })
        );
        let Command::Act(Action::TaskNew { repos, .. }) = command("task new Site --board web --repo a/b --repo c/d")
        else {
            panic!()
        };
        assert_eq!(repos, Some(vec!["a/b".to_string(), "c/d".to_string()]), "--repo, as often as it works in");
    }

    #[test]
    fn task_commands() {
        assert_eq!(
            command("task list --board core"),
            Command::Act(Action::TaskList { board: Some("core".into()), status: None })
        );
        assert_eq!(command("task show core/undo"), Command::Act(Action::TaskShow { task: Some("core/undo".into()) }));
        assert_eq!(command("task show"), Command::Act(Action::TaskShow { task: None }), "this pane's, or branch's");
        assert_eq!(command("task path"), Command::Act(Action::TaskPath { task: None }), "this pane's, or branch's");
        assert_eq!(command("task path core/undo"), Command::Act(Action::TaskPath { task: Some("core/undo".into()) }));
        assert_eq!(
            command("task section Implementation"),
            Command::Act(Action::TaskSection { name: "Implementation".into(), task: None })
        );
        let words = ["task", "section", "Open questions", "undo"].map(String::from);
        assert_eq!(
            parse(&words).unwrap().command,
            Command::Act(Action::TaskSection { name: "Open questions".into(), task: Some("undo".into()) }),
            "a name of several words, quoted"
        );
        assert!(usage("task section").contains("Implementation"), "names one");
        let moving = |status: Option<&str>, board: Option<&str>| {
            Command::Act(Action::TaskMove {
                task: "undo".into(),
                status: status.map(String::from),
                board: board.map(String::from),
            })
        };
        assert_eq!(command("task move undo done"), moving(Some("done"), None));
        assert_eq!(command("task move undo --board web"), moving(None, Some("web")), "its column, if web has it");
        assert_eq!(command("task move undo --board web --status done"), moving(Some("done"), Some("web")));
        assert_eq!(command("task move undo done --board web"), moving(Some("done"), Some("web")));
        assert_eq!(
            command("task edit undo --set assignee=david --title New --set tags=[a]"),
            Command::Act(Action::TaskEdit {
                task: "undo".into(),
                edits: vec![
                    Change::Set("assignee".into(), "david".into()),
                    Change::Title("New".into()),
                    Change::Set("tags".into(), "[a]".into()),
                ],
                board: None,
            })
        );
        // The work log and decisions are gone (revamp item 3): the agent writes the file itself.
        assert!(usage("task edit undo --log done").contains("--log"));
        assert!(usage("task edit undo --decision kept").contains("--decision"));
    }

    #[test]
    fn says_what_is_wrong() {
        assert!(usage("board").contains("board list"));
        assert!(usage("bord list").contains("bord"));
        assert!(usage("board new").contains("name"));
        assert!(usage("task new Title").contains("--board"));
        assert!(usage("task new --board core").contains("title"));
        assert!(usage("task move undo").contains("status") && usage("task move undo").contains("--board"));
        assert!(usage("task move undo done --status review").contains("one status"));
        assert!(usage("task show a b").contains("b"));
        assert!(usage("task list --nope x").contains("--nope"));
        assert!(usage("task list --board").contains("--board"));
        assert!(usage("task edit undo").contains("nothing to edit"));
        assert!(usage("task edit undo --set novalue").contains("key=value"));
    }
}
