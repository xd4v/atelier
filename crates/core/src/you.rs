//! Who you are (decisions.md §3): the GitHub username a task you start is assigned to, and the one
//! sync knows as you. The first that gives one: your setting on this Mac, `git config user.name`
//! in the task's repo when it is a username, then the name its remote's host greets you by over
//! SSH.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::json::Json;
use crate::machine::Machine;
use crate::task::{EditError, FileError, Task, TaskId, Value};

/// The columns a task is started in: the two names boards give the working column.
pub const STARTED: [&str; 2] = ["ongoing", "in-progress"];

/// Whether moving a task to `status` starts it.
pub fn starts(status: &str) -> bool {
    STARTED.contains(&status.trim())
}

/// What a write did about a task's assignee.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Assigned {
    /// Not started, or someone's already: left as it was.
    Kept,
    /// Started with no assignee: now yours.
    You(String),
    /// Started with no assignee, and you are not known: left without one, to be said.
    Unknown,
}

/// Whether `task` was just started: its status became a started one (it was `was`) and it has no
/// assignee.
pub fn just_started(was: Option<&str>, task: &Task) -> bool {
    task.status().is_some_and(starts) && task.status() != was && task.assignee().is_none()
}

/// Assigns a task just started to `you`; `None`, not known, leaves it without one.
pub fn assign(task: &mut Task, you: Option<String>) -> Result<Assigned, EditError> {
    let Some(you) = you else { return Ok(Assigned::Unknown) };
    task.set_field("assignee", Value::Text(you.clone()))?;
    Ok(Assigned::You(you))
}

/// The username an SSH greeting names: GitHub's `Hi <user>!`, GitLab's `Welcome to GitLab,
/// @<user>!`. Anything else names nobody.
pub fn greeted(said: &str) -> Option<String> {
    said.lines().map(str::trim).find_map(|line| {
        if let Some(rest) = line.strip_prefix("Hi ") {
            let (name, rest) = rest.split_once('!')?;
            let authenticated = rest.starts_with(" You've successfully authenticated");
            return (authenticated && crate::avatars::handle(name).is_some()).then(|| name.to_string());
        }
        let name = line.strip_prefix("Welcome to GitLab, @")?.strip_suffix('!')?;
        let allowed = name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        (!name.is_empty() && allowed && !name.starts_with(['-', '.'])).then(|| name.to_string())
    })
}

/// Where git reaches a remote over SSH, as ssh is to be asked: `git@github.com-xd4v` for
/// `git@github.com-xd4v:xd4v/atelier.git` (its host alias kept), `ssh://git@host:2222` for an
/// `ssh://` URL. `None` for a remote git does not reach over SSH (HTTPS, a folder).
pub fn ssh_destination(remote: &str) -> Option<String> {
    let remote = remote.trim();
    // Never an option: ssh is handed it as its destination.
    let reachable = |user_host: &str| {
        let host = user_host.rsplit('@').next().unwrap_or_default();
        !user_host.starts_with('-') && !host.is_empty() && !host.starts_with('-')
    };
    if let Some((scheme, rest)) = remote.split_once("://") {
        let ssh = matches!(scheme.to_ascii_lowercase().as_str(), "ssh" | "git+ssh" | "ssh+git");
        let authority = rest.split('/').next().unwrap_or_default();
        return (ssh && reachable(authority)).then(|| format!("ssh://{authority}"));
    }
    // scp-like, as git reads it: a colon before any slash.
    let (user_host, path) = remote.split_once(':')?;
    (!user_host.contains('/') && !path.is_empty() && reachable(user_host)).then(|| user_host.to_string())
}

/// You, by the first that says: `setting`, else `git_name` when it is a username, else `ssh`
/// (asked only then).
pub fn first(setting: Option<&str>, git_name: Option<&str>, ssh: impl FnOnce() -> Option<String>) -> Option<String> {
    let bare = |name: &str| name.trim().trim_start_matches('@').to_string();
    let setting = setting.map(bare).filter(|name| !name.is_empty() && !name.contains(char::is_whitespace));
    let git_name = git_name.filter(|name| crate::avatars::handle(name).is_some()).map(bare);
    setting.or(git_name).or_else(ssh)
}

/// How long ssh may take to reach a host, and to answer at all.
pub const SSH_CONNECT: Duration = Duration::from_secs(5);
pub const SSH_TIMEOUT: Duration = Duration::from_secs(10);

/// Where what each host greeted you by is kept, in the vault's `.atelier/`.
pub const KEPT: &str = "greeted.json";

/// What `assign` says when you are not known, and where to say who you are.
pub const UNKNOWN: &str = "no assignee set: Atelier does not know your GitHub username; \
                           set it as \"username\" in ~/Library/Application Support/Atelier/settings.json";

/// Runs ssh with these arguments: what it said (out, then err) whatever its exit, `None` when it
/// could not run or took too long. A stand-in in tests: real ssh never runs there.
pub type Ssh = dyn Fn(&[String]) -> Option<String> + Send + Sync;

/// What ssh is asked to greet you at `destination`: no command, never prompting, briefly.
pub fn ssh_args(destination: &str) -> Vec<String> {
    let connect = format!("ConnectTimeout={}", SSH_CONNECT.as_secs());
    ["-T", "-o", "BatchMode=yes", "-o", &connect, destination].map(String::from).to_vec()
}

/// The system's ssh, within `SSH_TIMEOUT`. Off the UI thread.
pub fn ask_ssh(args: &[String]) -> Option<String> {
    let mut ssh = std::process::Command::new("ssh");
    ssh.args(args);
    let out = crate::process::output_within(ssh, SSH_TIMEOUT).ok()??;
    Some(format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

/// Finds you for a vault's tasks, on this Mac: git and ssh run, so off the UI thread. Each host is
/// asked once a launch; what it greeted you by is kept in the vault's `.atelier/`.
pub struct Finder {
    root: PathBuf,
    machine: Machine,
    /// Atelier's settings on this Mac, read each time: your `username` there, edited, is heard.
    settings: Option<PathBuf>,
    ssh: Box<Ssh>,
    /// What a host greeted you by before is used before asking it (`atl`, the MCP server: a
    /// process a command long); else it is asked, and what was kept used only when it says nothing
    /// (the app, once a launch).
    trust_kept: bool,
    /// What each host greeted you by this launch, by destination.
    asked: Mutex<HashMap<String, Option<String>>>,
}

impl Finder {
    pub fn new(root: &Path, machine: Machine, settings: Option<PathBuf>, ssh: Box<Ssh>, trust_kept: bool) -> Finder {
        Finder { root: root.to_path_buf(), machine, settings, ssh, trust_kept, asked: Mutex::new(HashMap::new()) }
    }

    /// This Mac's, for the vault at `root`: Atelier's settings, the system's ssh.
    pub fn here(root: &Path, trust_kept: bool) -> Finder {
        let settings = std::env::home_dir().map(|home| crate::settings::support_dir(&home).join("settings.json"));
        Finder::new(root, Machine::here(root), settings, Box::new(ask_ssh), trust_kept)
    }

    /// You, as the repo at `dir` knows you (its `user.name`, its remote): see `first`.
    pub fn in_dir(&self, dir: &Path) -> Option<String> {
        let settings = self.settings.as_deref().and_then(|path| crate::settings::load(path).ok());
        let git_name = crate::git::run(dir, &["config", "user.name"]).ok();
        first(settings.and_then(|settings| settings.username).as_deref(), git_name.as_deref(), || self.greeted_at(dir))
    }

    /// You, for task `id` of `board`: as its first repo knows you, in its copy, else its clone,
    /// else (no repo, or none here) as the vault does.
    pub fn of(&self, board: &str, id: &TaskId, task: &Task) -> Option<String> {
        self.in_dir(&self.repo_of(board, id, task))
    }

    /// Where task `id` of `board` is asked who you are: its first repo's copy, else its clone,
    /// else (no repo, or none here) the vault.
    pub fn repo_of(&self, board: &str, id: &TaskId, task: &Task) -> PathBuf {
        let repos = task.repos();
        let clones = crate::task_folder::load_clones(&self.machine.clones).unwrap_or_default();
        let plan = crate::task_folder::plan(&self.machine.work, board, id, &repos[..repos.len().min(1)], &clones);
        let repo =
            plan.worktrees.into_iter().next().map(|copy| if copy.path.exists() { copy.path } else { copy.clone });
        repo.unwrap_or_else(|| self.root.clone())
    }

    /// The name the host of `dir`'s remote greets you by over SSH, as git reaches it.
    fn greeted_at(&self, dir: &Path) -> Option<String> {
        let destination = ssh_destination(&remote_of(dir)?)?;
        // Held while ssh answers: two writes at once ask a host once.
        let mut asked = self.asked.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(said) = asked.get(&destination) {
            return said.clone();
        }
        let kept = || kept(&self.root, &destination);
        let ask = || {
            let said = (self.ssh)(&ssh_args(&destination)).as_deref().and_then(greeted);
            // Not kept, it is asked again next time: a failure to keep it needs no saying.
            if let Some(name) = &said {
                let _ = keep(&self.root, &destination, name);
            }
            said
        };
        let said = match self.trust_kept {
            true => kept().or_else(ask),
            false => ask().or_else(kept),
        };
        asked.insert(destination, said.clone());
        said
    }
}

/// The URL of the remote of the repo at `dir`, as git uses it: `origin`, else its first.
fn remote_of(dir: &Path) -> Option<String> {
    let remotes = crate::git::run(dir, &["remote"]).ok()?;
    let names: Vec<&str> = remotes.lines().collect();
    let name = names.iter().find(|name| **name == "origin").or(names.first())?;
    crate::git::run(dir, &["remote", "get-url", name]).ok()
}

/// What `destination` greeted you by when last asked, kept in the vault at `root`.
fn kept(root: &Path, destination: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join(crate::state::STATE_DIR).join(KEPT)).ok()?;
    Json::parse(&text).ok()?.get(destination)?.as_str().map(String::from)
}

/// Keeps what `destination` greeted you by, beside what others did.
fn keep(root: &Path, destination: &str, name: &str) -> std::io::Result<()> {
    let path = crate::state::prepare(root, Path::new(KEPT))?;
    let mut hosts = match std::fs::read_to_string(&path).ok().and_then(|text| Json::parse(&text).ok()) {
        Some(Json::Object(hosts)) => hosts,
        _ => Vec::new(),
    };
    hosts.retain(|(host, _)| host != destination);
    hosts.push((destination.to_string(), Json::str(name)));
    crate::fs::write_atomic(&path, format!("{}\n", Json::Object(hosts)).as_bytes())
}

/// Edits the task file at `path` as `edit` says (`Task::edit_file`), and assigns it to `you` in
/// the same write when it starts it: what `you` says, asked only then, and before the file is
/// locked (ssh may take a moment).
pub fn edit_file(
    path: &Path,
    edit: impl Fn(&mut Task) -> Result<(), EditError>,
    you: &dyn Fn(&Task) -> Option<String>,
) -> Result<(Task, Assigned), FileError> {
    let before = Task::load(path)?;
    let mut trial = before.clone();
    let asked = match edit(&mut trial) {
        Ok(()) if just_started(before.status(), &trial) => Some(you(&trial)),
        _ => None,
    };
    let mut assigned = Assigned::Kept;
    let task = Task::edit_file(path, |task| {
        let was = task.status().map(String::from);
        edit(task)?;
        if just_started(was.as_deref(), task) {
            // Started meanwhile by this write alone (the file changed since it was read): asked now.
            let you = asked.clone().unwrap_or_else(|| you(task));
            assigned = assign(task, you)?;
        }
        Ok(())
    })?;
    Ok((task, assigned))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODO: &str = "---\nstatus: todo # where it is\ntags: [a]\n---\n\n# Undo moves\n\nBody.\n";

    fn moved(raw: &str, status: &str, you: Option<&str>) -> (String, Assigned) {
        let mut task = Task::from_raw(raw);
        let was = task.status().map(String::from);
        task.set_status(status).unwrap();
        let assigned = match just_started(was.as_deref(), &task) {
            true => assign(&mut task, you.map(String::from)).unwrap(),
            false => Assigned::Kept,
        };
        (task.to_raw().to_string(), assigned)
    }

    #[test]
    fn a_task_moved_to_ongoing_with_no_assignee_becomes_yours_in_one_more_line() {
        let (raw, assigned) = moved(TODO, "ongoing", Some("xd4v"));
        assert_eq!(assigned, Assigned::You("xd4v".into()));
        assert_eq!(
            raw,
            "---\nstatus: ongoing # where it is\ntags: [a]\nassignee: xd4v\n---\n\n# Undo moves\n\nBody.\n"
        );
        let (raw, assigned) = moved(TODO, "in-progress", Some("xd4v"));
        assert_eq!(assigned, Assigned::You("xd4v".into()), "in-progress too");
        assert!(raw.contains("assignee: xd4v\n"), "{raw}");
        let empty = TODO.replace("tags: [a]\n", "assignee:\n");
        let (raw, _) = moved(&empty, "ongoing", Some("xd4v"));
        assert_eq!(raw, empty.replace("assignee:\n", "assignee: xd4v\n").replace("todo", "ongoing"), "its empty line");
    }

    #[test]
    fn another_column_an_assignee_or_a_task_already_started_writes_nothing_more() {
        let (raw, assigned) = moved(TODO, "review", Some("xd4v"));
        assert_eq!((raw.contains("assignee"), assigned), (false, Assigned::Kept));
        let sams = TODO.replace("tags: [a]", "assignee: sam");
        let (raw, assigned) = moved(&sams, "ongoing", Some("xd4v"));
        assert_eq!((raw.contains("assignee: sam\n"), assigned), (true, Assigned::Kept), "never taken from them");
        let started = TODO.replace("status: todo", "status: ongoing");
        let (raw, assigned) = moved(&started, "ongoing", Some("xd4v"));
        assert_eq!((raw, assigned), (started.clone(), Assigned::Kept), "it did not become ongoing");
        let back = TODO.replace("tags: [a]", "assignee: xd4v").replace("status: todo", "status: ongoing");
        let (raw, _) = moved(&back, "todo", None);
        assert!(raw.contains("assignee: xd4v\n"), "moving back out keeps it");
    }

    #[test]
    fn with_you_unknown_the_status_still_changes_and_it_is_said() {
        let (raw, assigned) = moved(TODO, "ongoing", None);
        assert_eq!(assigned, Assigned::Unknown);
        assert_eq!(raw, TODO.replace("status: todo", "status: ongoing"));
    }

    #[test]
    fn github_and_gitlab_greetings_name_you_and_nothing_else_does() {
        let github = "Hi xd4v! You've successfully authenticated, but GitHub does not provide shell access.\n";
        assert_eq!(greeted(github).as_deref(), Some("xd4v"));
        assert_eq!(greeted("Welcome to GitLab, @Marie-C!\n").as_deref(), Some("Marie-C"));
        for nobody in [
            "",
            "git@github.com: Permission denied (publickey).",
            "Hi there! Welcome",
            "Hi ../etc! You've successfully authenticated",
            "Welcome to GitLab, @!",
            "ssh: Could not resolve hostname github.com-xd4v",
        ] {
            assert_eq!(greeted(nobody), None, "{nobody:?}");
        }
        let warned = "Warning: Permanently added 'github.com' (ED25519) to the list of known hosts.\r\nHi xd4v! You've successfully authenticated";
        assert_eq!(greeted(warned).as_deref(), Some("xd4v"), "a line before it");
    }

    #[test]
    fn a_remote_is_asked_at_its_own_host_alias_as_git_reaches_it() {
        let destination = |remote: &str| ssh_destination(remote);
        assert_eq!(destination("git@github.com-xd4v:xd4v/atelier.git").as_deref(), Some("git@github.com-xd4v"));
        assert_eq!(destination("github.com-work:org/api").as_deref(), Some("github.com-work"));
        assert_eq!(destination("ssh://git@github.com/org/api.git").as_deref(), Some("ssh://git@github.com"));
        assert_eq!(
            destination("ssh://git@git.example.com:2222/org/api").as_deref(),
            Some("ssh://git@git.example.com:2222")
        );
        assert_eq!(destination("git+ssh://git@github.com/org/api").as_deref(), Some("ssh://git@github.com"));
        for not in [
            "https://github.com/org/api.git",
            "http://github.com/org/api",
            "git://github.com/org/api",
            "/srv/git/api.git",
            "./api",
            "file:///srv/api",
            "-oProxyCommand=x:org/api",
            "ssh://-oProxyCommand=x/org/api",
            "",
        ] {
            assert_eq!(destination(not), None, "{not:?}");
        }
    }

    #[test]
    fn your_setting_wins_then_a_git_name_that_is_a_username_then_ssh() {
        let asked = std::cell::Cell::new(0);
        let ssh = |answer: Option<&'static str>| {
            let asked = &asked;
            move || {
                asked.set(asked.get() + 1);
                answer.map(String::from)
            }
        };
        assert_eq!(first(Some(" xd4v "), Some("sam"), ssh(Some("dw"))).as_deref(), Some("xd4v"));
        assert_eq!(first(Some("@xd4v"), None, ssh(None)).as_deref(), Some("xd4v"), "its @ dropped");
        assert_eq!(first(None, Some("xd4v"), ssh(Some("dw"))).as_deref(), Some("xd4v"));
        assert_eq!(asked.get(), 0, "ssh asked only when nothing else says");
        assert_eq!(
            first(Some(""), Some("David Baussart"), ssh(Some("xd4v"))).as_deref(),
            Some("xd4v"),
            "falls through"
        );
        assert_eq!(first(None, None, ssh(None)), None);
        assert_eq!(asked.get(), 2);
    }
}
