//! A task's folder and its worktrees (decisions.md §5, `docs/plans/task-folders.md`): one folder
//! per task, per machine, never versioned; in it one worktree per repo the task names, all on
//! `task/<task-id>`. What to make is planned here, purely; `prepare` makes it.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::git;
use crate::json::Json;
use crate::machine::Machine;
use crate::state::StateFileError;
use crate::task::TaskId;

/// The version of the clones file this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 1;

/// The longest a clone may take: big repos are slow, but nothing waits forever.
pub const CLONE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// A repo's name everywhere: `host/owner/repo`, as `github.com/org/api`, whatever form its remote
/// URL takes (`git@github.com:org/api.git`, `https://github.com/org/api`, `ssh://...`).
pub fn normalize(url: &str) -> Option<String> {
    normalize_with(url, |_| None)
}

/// `normalize`, an SSH remote's host first passed through `resolve`: an alias in `~/.ssh/config`
/// (`github.com-work`, one per account) names the host it stands for.
pub fn normalize_with(url: &str, mut resolve: impl FnMut(&str) -> Option<String>) -> Option<String> {
    let url = url.trim();
    let (host, path, ssh) = match url.split_once("://") {
        Some((scheme, rest)) => {
            let scheme = scheme.to_ascii_lowercase();
            if !matches!(scheme.as_str(), "https" | "http" | "ssh" | "git") {
                return None;
            }
            let (authority, path) = rest.split_once('/')?;
            // Credentials and a port are not the repo's name.
            let host = authority.rsplit('@').next()?.split(':').next()?;
            (host, path, scheme == "ssh")
        }
        None => match url.split_once(':') {
            // scp-like: `git@github.com:org/api.git`.
            Some((user_host, path)) if !user_host.contains('/') => (user_host.rsplit('@').next()?, path, true),
            _ => {
                let (host, path) = url.split_once('/')?;
                (host, path, false)
            }
        },
    };
    let resolved = ssh.then(|| resolve(host)).flatten();
    let host = resolved.as_deref().unwrap_or(host).to_ascii_lowercase();
    if !host.contains('.') || host.starts_with('.') {
        return None;
    }
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let segments: Vec<&str> = path.split('/').filter(|segment| !segment.is_empty()).collect();
    if segments.len() < 2 || segments.iter().any(|segment| *segment == "." || *segment == "..") {
        return None;
    }
    Some(format!("{host}/{}", segments.join("/")))
}

/// The host `ssh -G <alias>` says an alias stands for: its `hostname` line.
fn ssh_hostname(said: &str) -> Option<String> {
    said.lines().find_map(|line| line.strip_prefix("hostname ")).map(|host| host.trim().to_string())
}

/// What `host` stands for in this Mac's SSH config, as `ssh -G` reads it (`Include`, `Match` and
/// wildcards with it); `None` when it is no alias, or ssh cannot say within `git::TIMEOUT`.
fn ssh_alias(host: &str) -> Option<String> {
    // An option, not a host: never handed to ssh as one.
    if host.starts_with('-') {
        return None;
    }
    let mut ssh = std::process::Command::new("ssh");
    ssh.arg("-G").arg(host);
    let out = crate::process::output_within(ssh, git::TIMEOUT).ok()??;
    let real = ssh_hostname(&String::from_utf8_lossy(&out.stdout))?;
    (out.status.success() && !real.eq_ignore_ascii_case(host)).then_some(real)
}

/// The repo a clone is of, by its `origin`, an SSH alias read as the host it stands for.
pub fn origin_of(folder: &Path) -> Result<String, String> {
    let origin = git::run(folder, &["remote", "get-url", "origin"])
        .map_err(|e| format!("{} is not a clone with an origin: {e}", folder.display()))?;
    Ok(normalize_with(&origin, ssh_alias).unwrap_or(origin))
}

/// Where each repo's clone is on this machine, by normalized URL.
pub type Clones = BTreeMap<String, PathBuf>;

/// The clones in `home`: each folder there whose git `origin` names a repo, the one named after
/// it when several are of one repo. Worktrees, hidden folders and those macOS asks before reading
/// are not looked in.
pub fn found_clones(home: &Path) -> Clones {
    // Each alias asked of ssh once, however many clones go through it.
    let mut aliases: HashMap<String, Option<String>> = HashMap::new();
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(home).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || ASKED_BEFORE_READING.contains(&name.as_ref()) {
            continue;
        }
        // Its config read, not git run: a home folder holds dozens. A worktree's `.git` is a file.
        let folder = entry.path();
        let Some(url) = std::fs::read_to_string(folder.join(".git/config")).ok().and_then(|c| origin_in(&c)) else {
            continue;
        };
        let resolve = |host: &str| aliases.entry(host.to_string()).or_insert_with(|| ssh_alias(host)).clone();
        if let Some(repo) = normalize_with(&url, resolve) {
            found.push((repo, folder));
        }
    }
    one_each(found)
}

/// The folders in a home folder macOS asks before an app reads them: never looked in.
const ASKED_BEFORE_READING: [&str; 9] =
    ["Applications", "Desktop", "Documents", "Downloads", "Library", "Movies", "Music", "Pictures", "Public"];

/// The `origin` remote's URL in a git config file.
fn origin_in(config: &str) -> Option<String> {
    let mut in_origin = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            in_origin = line == "[remote \"origin\"]";
        } else if in_origin
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "url"
        {
            return Some(value.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// One clone per repo: the folder named after it, else the first by name.
fn one_each(mut found: Vec<(String, PathBuf)>) -> Clones {
    found.sort_by(|a, b| a.1.cmp(&b.1));
    let named =
        |repo: &str, folder: &Path| folder.file_name().is_some_and(|name| repo.rsplit('/').next() == name.to_str());
    let mut clones = Clones::new();
    for (repo, folder) in found {
        let replace = clones.get(&repo).is_none_or(|had| !named(&repo, had) && named(&repo, &folder));
        if replace {
            clones.insert(repo, folder);
        }
    }
    clones
}

/// The clones this machine knows (`repos.json`) and those found in `home` it did not, found ones
/// remembered: a clone you linked is kept while its folder is there.
pub fn known_clones(path: &Path, home: Option<&Path>) -> Result<Clones, StateFileError> {
    let mut clones = load_clones(path)?;
    let Some(home) = home else { return Ok(clones) };
    let mut learned = false;
    for (repo, folder) in found_clones(home) {
        if clones.get(&repo).is_none_or(|had| !had.exists()) {
            clones.insert(repo, folder);
            learned = true;
        }
    }
    if learned {
        save_clones(path, &clones)?;
    }
    Ok(clones)
}

/// One worktree to have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub repo: String,
    pub clone: PathBuf,
    pub path: PathBuf,
}

/// What a task's folder should hold, and where its panes open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub dir: PathBuf,
    pub branch: String,
    pub worktrees: Vec<Planned>,
    /// Repos with no clone on this machine yet.
    pub missing: Vec<String>,
    /// Entries of `repos:` that name no repo.
    pub invalid: Vec<String>,
    pub open_in: PathBuf,
}

/// A task's folder on this Mac: `<work>/<board>/<task>/`, by its name, as its file is.
pub fn dir(work: &Path, board: &str, task: &TaskId) -> PathBuf {
    work.join(board).join(task.name())
}

/// Plans a task's folder: `<work>/<board>/<task>/`, a worktree per repo named after it (its owner
/// too, when two share a name), panes in the worktree when there is exactly one.
pub fn plan(work: &Path, board: &str, task: &TaskId, repos: &[&str], clones: &Clones) -> Plan {
    let dir = dir(work, board, task);
    let (mut valid, mut invalid) = (Vec::new(), Vec::new());
    for repo in repos {
        match normalize(repo) {
            Some(repo) if !valid.contains(&repo) => valid.push(repo),
            Some(_) => {}
            None => invalid.push(repo.to_string()),
        }
    }
    let segments = |repo: &str| repo.rsplit('/').take(2).map(String::from).collect::<Vec<_>>();
    let name = |repo: &str| {
        let parts = segments(repo);
        let shared = valid.iter().filter(|other| segments(other)[0] == parts[0]).count() > 1;
        if shared { format!("{}-{}", parts[1], parts[0]) } else { parts[0].clone() }
    };
    let (mut worktrees, mut missing) = (Vec::new(), Vec::new());
    for repo in &valid {
        match clones.get(repo) {
            Some(clone) => {
                worktrees.push(Planned { repo: repo.clone(), clone: clone.clone(), path: dir.join(name(repo)) })
            }
            None => missing.push(repo.clone()),
        }
    }
    let open_in = match (&worktrees[..], valid.len()) {
        ([only], 1) => only.path.clone(),
        _ => dir.clone(),
    };
    Plan { dir, branch: task.branch(), worktrees, missing, invalid, open_in }
}

/// What making a task's folder did: the worktrees added, and what went wrong (each said).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prepared {
    pub added: Vec<PathBuf>,
    pub errors: Vec<String>,
}

/// Makes a task's folder and its worktrees as `plan` says, only adding: a worktree already there
/// on the task's branch is kept, anything else in its place is said and left alone. Git runs here:
/// off the UI thread.
pub fn prepare(work: &Path, plan: &Plan) -> Prepared {
    let mut prepared = Prepared::default();
    let made = std::fs::create_dir_all(&plan.dir).and_then(|()| {
        // The work folder ignores itself, whatever git it sits in (the vault's).
        match crate::fs::write_new(&work.join(".gitignore"), b"*\n") {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
            _ => Ok(()),
        }
    });
    if let Err(e) = made {
        prepared.errors.push(format!("cannot make the task folder {}: {e}", plan.dir.display()));
        return prepared;
    }
    for worktree in &plan.worktrees {
        match ensure_worktree(worktree, &plan.branch) {
            Ok(true) => prepared.added.push(worktree.path.clone()),
            Ok(false) => {}
            Err(why) => prepared.errors.push(format!("{}: {why}", worktree.repo)),
        }
    }
    prepared
}

/// The worktree of `worktree.clone` at `worktree.path` on `branch`: added (`true`), or already
/// there (`false`). Only adds: the clone's own checkout is never touched.
fn ensure_worktree(worktree: &Planned, branch: &str) -> Result<bool, String> {
    let (clone, path) = (&worktree.clone, &worktree.path);
    let common = |dir: &Path| {
        git::run(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .map(|common| std::fs::canonicalize(common).unwrap_or_default())
    };
    let clone_common = common(clone).map_err(|e| format!("{} is not a git clone: {e}", clone.display()))?;
    if path.exists() {
        let ours = common(path).ok() == Some(clone_common)
            && git::run(path, &["rev-parse", "--show-toplevel"])
                .ok()
                .map(PathBuf::from)
                .and_then(|top| top.canonicalize().ok())
                == path.canonicalize().ok()
            && git::run(path, &["rev-parse", "--abbrev-ref", "HEAD"]).ok().as_deref() == Some(branch);
        return if ours {
            Ok(false)
        } else {
            Err(format!("{} is there but is not this repo on {branch}: left as it is", path.display()))
        };
    }
    let target = path.to_string_lossy().into_owned();
    // A copy whose folder went to the Trash with its task is forgotten first: git still counts
    // its branch as checked out there, and would refuse it.
    git::run(clone, &["worktree", "prune"])?;
    let branch_exists = git::run(clone, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok();
    if branch_exists {
        git::run(clone, &["worktree", "add", "--quiet", &target, branch])?;
    } else {
        let base = default_base(clone);
        git::run(clone, &["worktree", "add", "--quiet", "-b", branch, &target, &base])?;
    }
    Ok(true)
}

/// Where a new task branch starts: the clone's default branch as it is locally (its local branch
/// if there is one, else the remote's), else `main` or `master`.
fn default_base(clone: &Path) -> String {
    let has =
        |branch: &str| git::run(clone, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok();
    if let Some(local) = git::origin_default(clone) {
        return if has(&local) { local } else { format!("origin/{local}") };
    }
    // No word from the remote: the usual default names, never the clone's own checkout (a feature
    // branch you are on); only with neither, its current commit.
    ["main", "master"].into_iter().find(|branch| has(branch)).map_or_else(|| "HEAD".to_string(), String::from)
}

/// Remembers `folder` as this machine's clone of `repo`, once its `origin` says it is that repo.
/// A folder on this Mac, as the repo its `origin` names: linked as this Mac's clone of it, its
/// name returned (`github.com/org/api`). A folder with no remote, or one whose origin is no
/// address (a path on disk), is said.
pub fn link_folder(clones_path: &Path, folder: &Path) -> Result<String, String> {
    let origin = git::run(folder, &["remote", "get-url", "origin"])
        .map_err(|_| format!("{} has no remote: a task names a repo by its address", folder.display()))?;
    let repo = normalize_with(&origin, ssh_alias)
        .ok_or_else(|| format!("{}'s origin, {origin}, is not an address a task can name", folder.display()))?;
    link(clones_path, &repo, folder)?;
    Ok(repo)
}

pub fn link(clones_path: &Path, repo: &str, folder: &Path) -> Result<(), String> {
    let is = origin_of(folder)?;
    if is != repo {
        return Err(format!("{} is {is}, not {repo}", folder.display()));
    }
    let mut clones = load_clones(clones_path).map_err(|e| e.to_string())?;
    clones.insert(repo.to_string(), folder.to_path_buf());
    save_clones(clones_path, &clones).map_err(|e| e.to_string())
}

/// Clones `repo` (as written in `repos:`, or its normalized name) into `parent`, named after it,
/// and returns where. A clone takes as long as it takes, up to `CLONE_TIMEOUT`.
pub fn clone_into(repo: &str, parent: &Path) -> Result<PathBuf, String> {
    let name = match normalize(repo) {
        Some(normalized) => normalized.rsplit('/').next().unwrap_or_default().to_string(),
        None => Path::new(repo).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    let name = name.strip_suffix(".git").unwrap_or(&name).to_string();
    if name.is_empty() {
        return Err(format!("`{repo}` names no repo to clone"));
    }
    let dest = parent.join(&name);
    if dest.exists() {
        return Err(format!("{} is already there: link it instead", dest.display()));
    }
    let target = dest.to_string_lossy().into_owned();
    // `--`: whatever `repos:` says (agents write task files) is a URL, never an option.
    git::run_waiting(parent, &["clone", "--quiet", "--", &clone_url(repo), &target], CLONE_TIMEOUT)?;
    Ok(dest)
}

/// The URL to clone a repo from: as written when it is a URL, else HTTPS.
pub fn clone_url(repo: &str) -> String {
    let written_as_url = repo.contains("://") || repo.starts_with('/') || repo.starts_with('.') || repo.contains('@');
    match normalize(repo) {
        Some(normalized) if !written_as_url => format!("https://{normalized}.git"),
        _ => repo.to_string(),
    }
}

/// Where task folders live: `ATELIER_WORK` if set (a leading `~/` is the home folder), else `work/`
/// in the vault.
pub fn work_root(vault: &Path, override_root: Option<&str>, home: Option<&Path>) -> PathBuf {
    match override_root.filter(|root| !root.is_empty()) {
        Some(root) => match (root.strip_prefix("~/"), home) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => PathBuf::from(root),
        },
        None => vault.join("work"),
    }
}

/// Refuses a work folder inside a git repository other than the vault's: worktrees must never land
/// inside a code repo (on a case-insensitive disk `~/Atelier` is also `~/atelier`).
pub fn check_work_root(work: &Path, vault: &Path) -> Result<(), String> {
    let Some(existing) = work.ancestors().find(|ancestor| ancestor.is_dir()) else { return Ok(()) };
    let Ok(top) = git::run(existing, &["rev-parse", "--show-toplevel"]) else { return Ok(()) };
    let top = PathBuf::from(top).canonicalize().unwrap_or_default();
    if vault.canonicalize().ok().as_ref() == Some(&top) {
        return Ok(());
    }
    Err(format!(
        "task folders would land inside the git repository {}: set ATELIER_WORK to somewhere else",
        top.display()
    ))
}

/// The clones this machine knows, from `path`; none when there is no file yet.
pub fn load_clones(path: &Path) -> Result<Clones, StateFileError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Clones::new()),
        Err(e) => return Err(StateFileError::Io(e)),
    };
    let json = Json::parse(&text).map_err(StateFileError::Json)?;
    let schema =
        json.get("schema").and_then(Json::as_i64).ok_or_else(|| StateFileError::Invalid("no schema version".into()))?;
    if schema > SCHEMA {
        return Err(StateFileError::Newer(schema));
    }
    let Some(Json::Object(repos)) = json.get("repos") else { return Ok(Clones::new()) };
    Ok(repos.iter().filter_map(|(repo, clone)| Some((normalize(repo)?, PathBuf::from(clone.as_str()?)))).collect())
}

/// Saves the clones this machine knows, atomically.
pub fn save_clones(path: &Path, clones: &Clones) -> Result<(), StateFileError> {
    let repos = clones.iter().map(|(repo, clone)| (repo.clone(), Json::str(clone.to_string_lossy())));
    let json = Json::object([("schema", Json::Int(SCHEMA)), ("repos", Json::Object(repos.collect()))]);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(StateFileError::Io)?;
    }
    crate::fs::write_atomic(path, format!("{json}\n").as_bytes()).map_err(StateFileError::Io)
}

/// How a task's folder stands: repos to link or clone, and what went wrong making it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    pub missing: Vec<String>,
    /// Repos being cloned, said meanwhile.
    pub cloning: Vec<String>,
    pub errors: Vec<String>,
    /// The copies made this time, not there before: what a new task's first pane sets up.
    pub added: Vec<PathBuf>,
}

/// Makes a task's folder and its worktrees as this machine's clones allow (git: run it off the UI
/// thread):
/// the plan, how the folder stands, and where its panes open.
pub fn make(root: &Path, machine: &Machine, board: &str, task: &TaskId, repos: &[String]) -> (Plan, Folder, PathBuf) {
    // Its copies being taken away (a done task's, landed): made again once they have gone.
    crate::lighten::wait_for(&machine.work, task);
    let mut folder = Folder::default();
    let unreadable = |e: StateFileError| format!("the clones this Mac knows are unreadable: {e}");
    let mut clones = load_clones(&machine.clones).unwrap_or_else(|e| {
        folder.errors.push(unreadable(e));
        Clones::new()
    });
    let repos: Vec<&str> = repos.iter().map(String::as_str).collect();
    let mut plan = plan(&machine.work, board, task, &repos, &clones);
    // A repo not linked is looked for in the home folder before you are asked where it is.
    if !plan.missing.is_empty()
        && folder.errors.is_empty()
        && let Some(home) = &machine.found_in
    {
        match known_clones(&machine.clones, Some(home)) {
            Ok(known) => clones = known,
            Err(e) => folder.errors.push(unreadable(e)),
        }
        plan = self::plan(&machine.work, board, task, &repos, &clones);
    }
    folder.missing = plan.missing.clone();
    folder.errors.extend(plan.invalid.iter().map(|repo| format!("`{repo}` in repos: names no repo")));
    let fallback = match check_work_root(&machine.work, root) {
        Ok(()) => {
            // Its file moved to this board some way Atelier did not see: its folder follows now.
            if let Some(from) = left_on(&machine.work, board, task)
                && let Err(why) = move_task(&machine.work, &from, board, task)
            {
                folder.errors.push(format!("its folder stayed on {from}: {why}"));
            }
            let prepared = prepare(&machine.work, &plan);
            folder.added = prepared.added;
            folder.errors.extend(prepared.errors);
            plan.open_in.clone()
        }
        Err(why) => {
            folder.errors.push(why);
            std::env::home_dir().unwrap_or_else(|| "/".into())
        }
    };
    (plan, folder, fallback)
}

/// Moves board `from`'s task folders under `work` to `to`'s, a board renamed: git told where each
/// copy went (`git worktree repair`), so it is still a copy and its branch still checked out
/// there. None there: nothing to do. Git: off the UI thread.
pub fn move_board(work: &Path, from: &str, to: &str) -> Result<(), String> {
    let (old, new) = (work.join(from), work.join(to));
    if !old.exists() {
        return Ok(());
    }
    if new.exists() {
        return Err(format!("{} is already there", new.display()));
    }
    std::fs::rename(&old, &new).map_err(|e| format!("{} could not move: {e}", old.display()))?;
    let tasks = std::fs::read_dir(&new).into_iter().flatten().flatten().map(|task| task.path());
    tasks.filter_map(|task| repair(&task).err()).next().map_or(Ok(()), Err)
}

/// Tells git where each copy in a task's folder is now: a copy is a folder whose `.git` is a
/// file naming its clone. The first that could not be told, said.
fn repair(task: &Path) -> Result<(), String> {
    let mut trouble = None;
    for copy in copies(task) {
        if let Err(e) = crate::git::run(&copy, &["worktree", "repair"]) {
            trouble.get_or_insert(format!("git lost track of {}: {e}", copy.display()));
        }
    }
    trouble.map_or(Ok(()), Err)
}

/// The copies of repos in a task's folder, by name: each folder whose `.git` is a file naming its
/// clone. None when it is not there.
pub fn copies(task: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(task).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut copies: Vec<PathBuf> = entries.filter(|path| path.join(".git").is_file()).collect();
    copies.sort();
    copies
}

/// The board whose folder holds `task`'s copies, when its own board's holds nothing: its file
/// moved there by hand. Known by its copies being on its branch: another board's task of the same
/// name is never taken. Reads a few files, no git.
fn left_on(work: &Path, board: &str, task: &TaskId) -> Option<String> {
    if dir(work, board, task).symlink_metadata().is_ok() {
        return None;
    }
    let branch = format!("ref: refs/heads/{}", task.branch());
    let on_branch = |copy: &Path| {
        let git = std::fs::read_to_string(copy.join(".git")).ok()?;
        let dir = PathBuf::from(git.trim().strip_prefix("gitdir: ")?);
        let head = std::fs::read_to_string(dir.join("HEAD")).ok()?;
        Some(head.trim() == branch)
    };
    let boards = std::fs::read_dir(work).ok()?.flatten().filter(|entry| entry.file_name() != board);
    boards.filter_map(|entry| entry.file_name().into_string().ok()).find(|other| {
        let dir = dir(work, other, task);
        !is_link(&dir)
            && std::fs::read_dir(&dir).into_iter().flatten().flatten().any(|copy| on_branch(&copy.path()) == Some(true))
    })
}

/// Whether `path` is a link (one a move left), not a folder.
fn is_link(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink())
}

/// Moves `task`'s folder under `work` from board `from`'s to `to`'s, its task moved there: git
/// told where each copy went, and a link left where it was, so what runs there still (an agent,
/// a shell) keeps working until Atelier next starts (`sweep_links`). `false`: nothing to move
/// (never made, or moved already). Git: off the UI thread.
pub fn move_task(work: &Path, from: &str, to: &str, task: &TaskId) -> Result<bool, String> {
    crate::lighten::wait_for(work, task);
    let (old, new) = (dir(work, from, task), dir(work, to, task));
    if is_link(&old) || !old.is_dir() {
        return Ok(false);
    }
    // A link an earlier move left there (to where this one comes from) is no folder in its way.
    if is_link(&new) {
        std::fs::remove_file(&new).map_err(|e| format!("{} could not be taken away: {e}", new.display()))?;
    }
    if new.symlink_metadata().is_ok() {
        return Err(format!("{} is already there", new.display()));
    }
    let board = work.join(to);
    std::fs::create_dir_all(&board).map_err(|e| format!("{} could not be made: {e}", board.display()))?;
    std::fs::rename(&old, &new).map_err(|e| format!("{} could not move: {e}", old.display()))?;
    let left = std::os::unix::fs::symlink(Path::new("..").join(to).join(task.name()), &old)
        .err()
        .map(|e| format!("what runs in {} lost its folder: {e}", old.display()));
    repair(&new).and(left.map_or(Ok(()), Err)).map(|()| true)
}

/// Takes away the links moves left under `work` (`move_task`), and the board folders they leave
/// empty: what ran there ended with the Atelier that started it. Only a link to a task folder
/// beside it (`../<board>/<task>`), as a move makes, is taken. Disk: off the UI thread.
pub fn sweep_links(work: &Path) {
    let ours = |link: &Path| {
        let to = std::fs::read_link(link).ok()?;
        let parts: Vec<_> = to.components().collect();
        Some(matches!(parts[..], [std::path::Component::ParentDir, _, _]))
    };
    for board in std::fs::read_dir(work).into_iter().flatten().flatten().map(|entry| entry.path()) {
        let tasks = std::fs::read_dir(&board).into_iter().flatten().flatten().map(|entry| entry.path());
        let links: Vec<PathBuf> = tasks.filter(|task| is_link(task) && ours(task) == Some(true)).collect();
        if !links.is_empty() && links.iter().all(|link| std::fs::remove_file(link).is_ok()) {
            // Empty now: gone too; one holding anything else stays.
            let _ = std::fs::remove_dir(&board);
        }
    }
}

/// A task's environment, for its panes and its hooks: `TASK_ID`, `TASK_FILE`, `TASK_DIR`,
/// `TASK_BRANCH` (its name cleaned up for git where it must be), `BOARD`, and the vault it is in,
/// for `atl` and `atl mcp` run there (decisions.md §10).
pub fn env(root: &Path, board: &str, task: &TaskId, plan: &Plan) -> HashMap<String, String> {
    HashMap::from([
        ("TASK_ID".to_string(), task.to_string()),
        ("TASK_FILE".to_string(), root.join(crate::vault::task_path(board, task)).to_string_lossy().into_owned()),
        ("TASK_DIR".to_string(), plan.dir.to_string_lossy().into_owned()),
        ("TASK_BRANCH".to_string(), plan.branch.clone()),
        ("BOARD".to_string(), board.to_string()),
        ("ATELIER_VAULT".to_string(), root.to_string_lossy().into_owned()),
    ])
}

/// Makes a task's folder and worktrees (git: off the UI thread), and reads its space's layout,
/// its panes falling back to where the task's work is: the task's environment, and how its folder
/// stands.
pub fn open(
    root: &Path,
    machine: &Machine,
    board: &str,
    task: &TaskId,
    repos: &[String],
) -> (Result<crate::space_file::SavedSpace, crate::state::StateFileError>, HashMap<String, String>, Folder) {
    let (plan, folder, fallback) = make(root, machine, board, task, repos);
    let env = env(root, board, task, &plan);
    (crate::space_file::load_to_reopen(root, task, &fallback), env, folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_s_origin_is_read_from_its_config_whatever_comes_before() {
        let config = "[core]\n\tbare = false\n[remote \"upstream\"]\n\turl = git@github.com:up/api.git\n\
                      [remote \"origin\"]\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n\turl = \"git@github.com-me:org/api.git\"\n";
        assert_eq!(origin_in(config).as_deref(), Some("git@github.com-me:org/api.git"));
        assert_eq!(origin_in("[remote \"upstream\"]\n\turl = x\n"), None);
    }

    #[test]
    fn an_ssh_alias_names_the_host_it_stands_for() {
        let resolve = |host: &str| match host {
            "github.com-xd4v" | "gh" => Some("github.com".to_string()),
            _ => None,
        };
        let named = |url: &str| normalize_with(url, resolve);
        assert_eq!(named("github.com-xd4v:xd4v/atelier.git").as_deref(), Some("github.com/xd4v/atelier"));
        assert_eq!(named("git@gh:xd4v/atelier.git").as_deref(), Some("github.com/xd4v/atelier"), "dotless too");
        assert_eq!(named("ssh://git@github.com-xd4v:22/xd4v/atelier").as_deref(), Some("github.com/xd4v/atelier"));
        assert_eq!(
            named("https://github.com-xd4v/xd4v/atelier").as_deref(),
            Some("github.com-xd4v/xd4v/atelier"),
            "https is no ssh"
        );
        assert_eq!(named("git@gitlab.com:org/api.git").as_deref(), Some("gitlab.com/org/api"), "no alias: as it is");
    }

    #[test]
    fn ssh_says_the_host_an_alias_stands_for() {
        let said = "user git\nhostname github.com\nport 22\nidentityfile ~/.ssh/id_xd4v\n";
        assert_eq!(ssh_hostname(said).as_deref(), Some("github.com"));
        assert_eq!(ssh_hostname("port 22\n"), None);
    }

    #[test]
    fn every_form_of_a_remote_url_names_one_repo() {
        for url in [
            "github.com/org/api",
            "https://github.com/org/api",
            "https://github.com/org/api.git",
            "https://github.com/org/api/",
            "http://GitHub.com/org/api",
            "git@github.com:org/api.git",
            "ssh://git@github.com/org/api.git",
            "ssh://git@github.com:22/org/api",
            "https://user:token@github.com/org/api.git",
        ] {
            assert_eq!(normalize(url).as_deref(), Some("github.com/org/api"), "{url}");
        }
        assert_eq!(normalize("gitlab.com/group/sub/repo.git").as_deref(), Some("gitlab.com/group/sub/repo"));
        for bad in ["", "api", "github.com", "https://github.com/", "file:///tmp/x", "../x"] {
            assert_eq!(normalize(bad), None, "{bad:?}");
        }
    }

    fn clones(repos: &[&str]) -> Clones {
        repos
            .iter()
            .map(|r| (r.to_string(), PathBuf::from(format!("/src/{}", r.rsplit('/').next().unwrap()))))
            .collect()
    }

    fn task() -> TaskId {
        TaskId::parse("fix-auth").unwrap()
    }

    #[test]
    fn no_repo_is_a_folder_to_work_in() {
        let plan = plan(Path::new("/w"), "core", &task(), &[], &Clones::new());
        assert_eq!(plan.dir, PathBuf::from("/w/core/fix-auth"));
        assert_eq!(plan.branch, "task/fix-auth");
        assert!(plan.worktrees.is_empty());
        assert_eq!(plan.open_in, plan.dir);
        let notes = TaskId::parse("My notes").unwrap();
        let plan = plan_for(Path::new("/w"), "core", &notes);
        assert_eq!(plan.branch, "task/my-notes", "a name git takes");
        let env = env(Path::new("/v"), "core", &notes, &plan);
        assert_eq!((env["TASK_ID"].as_str(), env["TASK_BRANCH"].as_str()), ("My notes", "task/my-notes"));
        assert_eq!(env["TASK_FILE"], "/v/boards/core/My notes.md");
        let readme = TaskId::parse("core/README").unwrap();
        let plan = plan_for(Path::new("/w"), "core", &readme);
        assert_eq!((plan.dir.as_path(), plan.branch.as_str()), (Path::new("/w/core/README"), "task/core-readme"));
        assert_eq!(super::env(Path::new("/v"), "core", &readme, &plan)["TASK_FILE"], "/v/boards/core/README.md");
    }

    fn plan_for(root: &Path, board: &str, task: &TaskId) -> Plan {
        plan(root, board, task, &[], &Clones::new())
    }

    #[test]
    fn one_repo_opens_in_its_worktree() {
        let plan =
            plan(Path::new("/w"), "core", &task(), &["git@github.com:org/api.git"], &clones(&["github.com/org/api"]));
        let api = Planned {
            repo: "github.com/org/api".into(),
            clone: "/src/api".into(),
            path: "/w/core/fix-auth/api".into(),
        };
        assert_eq!(plan.worktrees, std::slice::from_ref(&api));
        assert_eq!(plan.open_in, api.path);
    }

    #[test]
    fn several_repos_open_in_the_task_folder_named_apart() {
        let repos = ["github.com/org/api", "github.com/org/web", "github.com/other/api"];
        let plan = plan(Path::new("/w"), "core", &task(), &repos, &clones(&repos));
        let paths: Vec<_> = plan.worktrees.iter().map(|w| w.path.clone()).collect();
        assert_eq!(
            paths,
            [
                PathBuf::from("/w/core/fix-auth/org-api"),
                "/w/core/fix-auth/web".into(),
                "/w/core/fix-auth/other-api".into()
            ]
        );
        assert_eq!(plan.open_in, plan.dir);
    }

    #[test]
    fn a_repo_not_on_this_machine_or_not_a_repo_is_said() {
        let plan = plan(Path::new("/w"), "core", &task(), &["github.com/org/api", "nonsense"], &Clones::new());
        assert_eq!(plan.missing, ["github.com/org/api"]);
        assert_eq!(plan.invalid, ["nonsense"]);
        assert_eq!(plan.open_in, plan.dir, "its worktree is not there yet");
    }
}
