//! What each task brought to its repos (decisions.md §6 The done timeline, §9 The diff), kept as a
//! pointer into git, never a copy: per task and repo, the commit its branch forked from the
//! default branch at and its tip, its diff always `git diff <fork> <tip>`. Kept as its code is
//! read while its branch is ahead, so a `bring main in` merge moves the fork and the range stays
//! its own; frozen once it is not (landed, or its worktree gone). Its counts kept beside them, for
//! when git has let the commits go (a squash merge, the branch deleted). This Mac's
//! (`.atelier/kept/<task>.json`), trashed with the task. Pure, but for the functions that say
//! they run git or touch the disk.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::code_state::RepoCode;
use crate::git;
use crate::json::Json;
use crate::state::{self, STATE_DIR, StateFileError};
use crate::task::TaskId;
use crate::task_folder::Clones;

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 1;

/// One repo's range: what the task's branch brought there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    /// The repo's folder in the task folder (`api`), as `RepoCode` names it.
    pub repo: String,
    /// The clone's git folder, where its commits are.
    pub git: PathBuf,
    pub fork: String,
    pub tip: String,
    /// Lines added and removed between them, counted once.
    pub added: u64,
    pub removed: u64,
}

/// Whether a worktree's own work now is its code: its branch ahead, or work not committed.
/// Otherwise what was kept of it is.
pub fn live_wins(code: &RepoCode) -> bool {
    code.changes.commits > 0 || code.changes.uncommitted
}

/// A task's lines added and removed: each repo's live work while it has any, else what was kept
/// of it.
pub fn totals(live: &[RepoCode], kept: &[Range]) -> (u64, u64) {
    let kept_of = |repo: &str| kept.iter().find(|range| range.repo == repo);
    let from_live = live.iter().map(|code| match kept_of(&code.repo) {
        Some(range) if !live_wins(code) => (range.added, range.removed),
        _ => code.changes.totals(),
    });
    // A repo kept and no worktree of it now: what it brought.
    let unread = kept.iter().filter(|range| !live.iter().any(|code| code.repo == range.repo));
    from_live
        .chain(unread.map(|range| (range.added, range.removed)))
        .fold((0, 0), |(added, removed), (a, r)| (added + a, removed + r))
}

/// The card's and the timeline row's words for a task's code (`+184 −22`), nothing while it has
/// changed nothing.
pub fn words(live: &[RepoCode], kept: &[Range]) -> Option<String> {
    let (added, removed) = totals(live, kept);
    (added + removed > 0).then(|| crate::changes::counts_words(Some(added), Some(removed)))
}

/// The repos of a task's code whose range is to be kept anew: ahead of their default branch, their
/// fork or tip not the ones kept.
pub fn moved<'a>(kept: &[Range], live: &'a [RepoCode]) -> Vec<&'a RepoCode> {
    let same = |code: &RepoCode, range: &Range| {
        range.repo == code.repo && range.fork == code.changes.fork && range.tip == code.changes.tip
    };
    live.iter()
        .filter(|code| code.changes.commits > 0 && code.clone.is_some())
        .filter(|code| !kept.iter().any(|range| same(code, range)))
        .collect()
}

/// `kept` with `new` in place of the ranges of the same repos, by repo.
pub fn with(kept: &[Range], new: Vec<Range>) -> Vec<Range> {
    let mut all: Vec<Range> =
        kept.iter().filter(|range| !new.iter().any(|newer| newer.repo == range.repo)).cloned().collect();
    all.extend(new);
    all.sort_by(|a, b| a.repo.cmp(&b.repo));
    all
}

/// Where each task branch landed on the default branch, by branch (`task/x`): its range, read
/// from the main checkout's reflog of that branch (`git log -g --format='%H %gs'`, newest first:
/// `merge task/x: Fast-forward`, `commit (merge): Merge branch 'task/x'`), each entry's range from
/// the one before it; else from a merge commit on it (`git log --merges --format='%H %P%x09%s'`:
/// `Merge branch 'task/x'`, `Merge pull request #12 from owner/task/x`), from its first parent. The latest landing of a branch is its range.
pub fn landings(reflog: &str, merges: &str, default: &str) -> HashMap<String, (String, String)> {
    let mut found = HashMap::new();
    let entries: Vec<(&str, &str)> = reflog.lines().filter_map(|line| line.split_once(' ')).collect();
    for (at, (tip, said)) in entries.iter().enumerate() {
        let branch = said
            .strip_prefix("merge ")
            .and_then(|said| said.split_once(':'))
            .map(|(branch, _)| branch)
            .or_else(|| said.strip_prefix("commit (merge): ").and_then(|subject| merged(subject, default)));
        if let (Some(branch), Some((fork, _))) =
            (branch.filter(|branch| branch.starts_with("task/")), entries.get(at + 1))
        {
            found.entry(branch.to_string()).or_insert_with(|| (fork.to_string(), tip.to_string()));
        }
    }
    for line in merges.lines() {
        let Some((commits, subject)) = line.split_once('\t') else { continue };
        let mut commits = commits.split(' ');
        let (Some(tip), Some(fork)) = (commits.next(), commits.next()) else { continue };
        if let Some(branch) = merged(subject, default).filter(|branch| branch.starts_with("task/")) {
            found.entry(branch.to_string()).or_insert_with(|| (fork.to_string(), tip.to_string()));
        }
    }
    found
}

/// The branch a merge commit's subject merged into `default`: `Merge branch 'task/x'`, or with
/// ` into main`; none for one merged elsewhere.
fn merged<'a>(subject: &'a str, default: &str) -> Option<&'a str> {
    // A pull request merged on GitHub: `Merge pull request #12 from owner/task/x`.
    if let Some(rest) = subject.strip_prefix("Merge pull request #") {
        let (_, from) = rest.split_once(" from ")?;
        return from.split_once('/').map(|(_, branch)| branch);
    }
    let rest = subject.strip_prefix("Merge branch '")?;
    let (branch, after) = rest.split_once('\'')?;
    (after.is_empty() || after.strip_prefix(" into ") == Some(default)).then_some(branch)
}

pub fn to_json(ranges: &[Range]) -> Json {
    let count = |count: u64| Json::Int(i64::try_from(count).unwrap_or(i64::MAX));
    let repos = ranges.iter().map(|range| {
        Json::object([
            ("repo", Json::str(&range.repo)),
            ("git", Json::str(range.git.to_string_lossy())),
            ("fork", Json::str(&range.fork)),
            ("tip", Json::str(&range.tip)),
            ("added", count(range.added)),
            ("removed", count(range.removed)),
        ])
    });
    Json::object([("schema", Json::Int(SCHEMA)), ("repos", Json::Array(repos.collect()))])
}

/// Ranges as written; an entry missing what it needs is left out.
pub fn from_json(json: &Json) -> Result<Vec<Range>, StateFileError> {
    let schema = json.get("schema").and_then(Json::as_i64);
    let schema = schema.ok_or_else(|| StateFileError::Invalid("not a task's kept diff: no schema version".into()))?;
    if schema > SCHEMA {
        return Err(StateFileError::Newer(schema));
    }
    let range = |entry: &Json| {
        let text = |key: &str| entry.get(key).and_then(Json::as_str).map(String::from);
        let count = |key: &str| entry.get(key).and_then(Json::as_i64).and_then(|count| u64::try_from(count).ok());
        Some(Range {
            repo: text("repo")?,
            git: PathBuf::from(text("git")?),
            fork: text("fork")?,
            tip: text("tip")?,
            added: count("added")?,
            removed: count("removed")?,
        })
    };
    Ok(json.get("repos").and_then(Json::as_array).unwrap_or_default().iter().filter_map(range).collect())
}

/// Where a task's ranges are kept.
pub fn path(vault: &Path, task: &TaskId) -> PathBuf {
    vault.join(STATE_DIR).join(relative(task))
}

fn relative(task: &TaskId) -> PathBuf {
    Path::new("kept").join(format!("{task}.json"))
}

/// A task's ranges as kept; none when it has none.
pub fn load(vault: &Path, task: &TaskId) -> Result<Vec<Range>, StateFileError> {
    match std::fs::read_to_string(path(vault, task)) {
        Ok(text) => from_json(&Json::parse(&text).map_err(StateFileError::Json)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(StateFileError::Io(e)),
    }
}

/// Keeps a task's ranges, atomically.
fn save(vault: &Path, task: &TaskId, ranges: &[Range]) -> Result<(), String> {
    let path = state::prepare(vault, &relative(task)).map_err(|e| e.to_string())?;
    crate::fs::write_atomic(&path, format!("{}\n", to_json(ranges)).as_bytes()).map_err(|e| e.to_string())
}

/// Every task's ranges in a vault, by task; a file that cannot be read is left out, and said.
pub fn load_all(vault: &Path) -> (BTreeMap<TaskId, Vec<Range>>, Vec<String>) {
    let (mut all, mut said) = (BTreeMap::new(), Vec::new());
    for (task, path) in state::task_files(vault, "kept") {
        let read = std::fs::read_to_string(&path)
            .map_err(StateFileError::Io)
            .and_then(|text| Json::parse(&text).map_err(StateFileError::Json))
            .and_then(|json| from_json(&json));
        match read {
            Ok(ranges) => {
                all.insert(task, ranges);
            }
            Err(why) => said.push(format!("{task}'s kept diff is not read: {why}")),
        }
    }
    (all, said)
}

/// Keeps the ranges of `live` (a task's code, as read) that moved since `kept`: each counted once,
/// in its clone, then written. The task's ranges now, or `None` when none moved. Git and a write:
/// off the UI thread.
pub fn record(vault: &Path, task: &TaskId, live: &[RepoCode], kept: &[Range]) -> Result<Option<Vec<Range>>, String> {
    let moved = moved(kept, live);
    if moved.is_empty() {
        return Ok(None);
    }
    let mut new = Vec::new();
    for code in moved {
        let Some(git) = code.clone.clone() else { continue };
        let (fork, tip) = (code.changes.fork.clone(), code.changes.tip.clone());
        let (added, removed) = count(&git, &fork, &tip).map_err(|why| format!("{}: {why}", code.repo))?;
        new.push(Range { repo: code.repo.clone(), git, fork, tip, added, removed });
    }
    let ranges = with(kept, new);
    save(vault, task, &ranges)?;
    Ok(Some(ranges))
}

/// The lines `tip` added and removed since `fork`, as the card counts them. Git.
fn count(git: &Path, fork: &str, tip: &str) -> Result<(u64, u64), String> {
    let files = crate::changes::parse_numstat(&git::run_untrimmed(git, &["diff", "--numstat", fork, tip])?);
    Ok(crate::changes::totals(&files))
}

/// Whether git has let a range's commits go (a squash merge, its branch deleted, collected): its
/// diff cannot be read, its counts are what is left. Git: off the UI thread.
pub fn gone(range: &Range) -> bool {
    let there = |commit: &str| git::run(&range.git, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_ok();
    !(there(&range.fork) && there(&range.tip))
}

/// Ranges found in git for tasks that have none kept (`tasks`: each one's board, id and repos as
/// its file names them), each repo's clone as this Mac knows it (`clones`): its latest landing on
/// the default branch (`landings`), else its branch as it stands while it is ahead. Each counted,
/// then written. What was found, by task, and what went wrong. Git: off the UI thread.
pub fn backfill(
    vault: &Path,
    work: &Path,
    clones: &Clones,
    tasks: &[(String, TaskId, Vec<String>)],
) -> (Vec<(TaskId, Vec<Range>)>, Vec<String>) {
    let (mut found, mut said) = (Vec::new(), Vec::new());
    // Each clone's landings, read once.
    let mut read: HashMap<PathBuf, Option<Landed>> = HashMap::new();
    for (board, task, repos) in tasks {
        let repos: Vec<&str> = repos.iter().map(String::as_str).collect();
        let plan = crate::task_folder::plan(work, board, task, &repos, clones);
        let mut ranges = Vec::new();
        for planned in &plan.worktrees {
            let landed = read.entry(planned.clone.clone()).or_insert_with(|| match Landed::read(&planned.clone) {
                Ok(landed) => Some(landed),
                Err(why) => {
                    said.push(format!("{}: landings not read: {why}", planned.repo));
                    None
                }
            });
            let Some(landed) = landed else { continue };
            let branch = task.branch();
            let Some((fork, tip)) = landed.landings.get(&branch).cloned().or_else(|| landed.ahead(&branch)) else {
                continue;
            };
            let repo = planned.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            match count(&landed.git, &fork, &tip) {
                Ok((added, removed)) => {
                    ranges.push(Range { repo, git: landed.git.clone(), fork, tip, added, removed });
                }
                Err(why) => said.push(format!("{task}: {why}")),
            }
        }
        if ranges.is_empty() {
            continue;
        }
        ranges.sort_by(|a, b| a.repo.cmp(&b.repo));
        match save(vault, task, &ranges) {
            Ok(()) => found.push((task.clone(), ranges)),
            Err(why) => said.push(format!("{task}'s kept diff is not written: {why}")),
        }
    }
    (found, said)
}

/// How many reflog entries and merge commits are read back for landings: the latest.
const LOOKED_BACK: usize = 5000;

/// What a clone's git says of task branches landed on its default branch.
struct Landed {
    git: PathBuf,
    default: String,
    landings: HashMap<String, (String, String)>,
    /// Its task branches and their tips (`task/x`), read in one go.
    branches: HashMap<String, String>,
}

impl Landed {
    /// Reads them: the default branch's reflog, and its latest merge commits (bounded). Git.
    fn read(clone: &Path) -> Result<Landed, String> {
        let default = crate::changes::default_branch(clone)?;
        // Where landings happen: the local branch (`main`), whatever it tracks.
        let local = default.strip_prefix("origin/").unwrap_or(&default).to_string();
        let heads = format!("refs/heads/{local}");
        let has_local = git::run(clone, &["rev-parse", "--verify", "--quiet", &heads]).is_ok();
        let looked_back = format!("--max-count={LOOKED_BACK}");
        let reflog = match has_local {
            true => {
                git::run_untrimmed(clone, &["log", "-g", &looked_back, "--format=%H %gs", &heads]).unwrap_or_default()
            }
            false => String::new(),
        };
        let mut args = vec!["log", "--merges", &looked_back, "--format=%H %P%x09%s"];
        args.extend(has_local.then_some(heads.as_str()));
        args.extend((!has_local || local != default).then_some(default.as_str()));
        let merges = git::run_untrimmed(clone, &args)?;
        let dot_git = clone.join(".git");
        let git = match dot_git.is_dir() {
            true => dot_git.canonicalize().unwrap_or(dot_git),
            false => clone.to_path_buf(),
        };
        let refs = git::run(clone, &["for-each-ref", "--format=%(refname:short) %(objectname)", "refs/heads/task/"])?;
        let branches = refs
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(branch, tip)| (branch.to_string(), tip.to_string()))
            .collect();
        Ok(Landed { git, default, landings: landings(&reflog, &merges, &local), branches })
    }

    /// A branch still there and ahead of the default branch: where it forked, and its tip.
    fn ahead(&self, branch: &str) -> Option<(String, String)> {
        let tip = self.branches.get(branch)?.clone();
        let fork = git::run(&self.git, &["merge-base", &self.default, &tip]).ok()?;
        (fork != tip).then_some((fork, tip))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{Changes, FileChange};

    fn live(repo: &str, ahead: u64, uncommitted: bool, lines: (u64, u64), fork: &str, tip: &str) -> RepoCode {
        let files = vec![FileChange { path: "a.rs".into(), added: Some(lines.0), removed: Some(lines.1) }];
        let changes = Changes {
            branch: "task/x".into(),
            base: "main".into(),
            commits: ahead,
            behind: 0,
            fork: fork.into(),
            tip: tip.into(),
            files: if lines == (0, 0) { vec![] } else { files },
            uncommitted,
        };
        RepoCode { repo: repo.into(), changes, clone: Some(PathBuf::from(format!("/code/{repo}/.git"))) }
    }

    fn range(repo: &str, fork: &str, tip: &str, added: u64, removed: u64) -> Range {
        let git = PathBuf::from(format!("/code/{repo}/.git"));
        Range { repo: repo.into(), git, fork: fork.into(), tip: tip.into(), added, removed }
    }

    #[test]
    fn a_task_s_code_is_its_live_work_while_it_has_any_else_what_was_kept() {
        let kept = [range("api", "f", "t", 950, 20)];
        assert_eq!(words(&[], &kept).as_deref(), Some("+950 \u{2212}20"), "its worktree gone");
        assert_eq!(
            words(&[live("api", 0, false, (0, 0), "t", "t")], &kept).as_deref(),
            Some("+950 \u{2212}20"),
            "landed"
        );
        assert_eq!(
            words(&[live("api", 2, false, (12, 3), "f", "u")], &kept).as_deref(),
            Some("+12 \u{2212}3"),
            "ahead"
        );
        assert_eq!(
            words(&[live("api", 0, true, (4, 0), "t", "t")], &kept).as_deref(),
            Some("+4"),
            "work not committed"
        );
        assert_eq!(words(&[live("api", 0, false, (0, 0), "t", "t")], &[]), None, "nothing, ever");
        let both = [live("api", 0, false, (0, 0), "t", "t"), live("web", 1, false, (5, 1), "g", "h")];
        assert_eq!(words(&both, &kept).as_deref(), Some("+955 \u{2212}21"), "each repo its own, summed");
        let gone = [live("web", 1, false, (5, 1), "g", "h")];
        assert_eq!(words(&gone, &kept).as_deref(), Some("+955 \u{2212}21"), "a repo kept with no worktree now");
    }

    #[test]
    fn a_range_is_kept_anew_only_when_a_branch_ahead_forked_or_moved_elsewhere() {
        let kept = [range("api", "f", "t", 1, 0)];
        let same = [live("api", 2, false, (1, 0), "f", "t")];
        assert!(moved(&kept, &same).is_empty(), "as kept");
        let on = [live("api", 3, false, (2, 0), "f", "u")];
        assert_eq!(moved(&kept, &on).len(), 1, "a commit since");
        let brought = [live("api", 4, false, (2, 0), "g", "v")];
        assert_eq!(moved(&kept, &brought).len(), 1, "main brought in: the fork moved");
        let landed = [live("api", 0, false, (0, 0), "v", "v")];
        assert!(moved(&kept, &landed).is_empty(), "not ahead: frozen");
        let new = [live("web", 1, false, (1, 0), "a", "b")];
        assert_eq!(moved(&kept, &new).len(), 1, "a repo never kept");
        let mut cloneless = live("web", 1, false, (1, 0), "a", "b");
        cloneless.clone = None;
        assert!(moved(&kept, &[cloneless]).is_empty(), "no clone to count in");
    }

    #[test]
    fn a_range_kept_anew_replaces_its_repo_s_and_no_other() {
        let kept = [range("web", "a", "b", 1, 0), range("api", "f", "t", 1, 0)];
        let new = vec![range("api", "g", "u", 3, 1), range("docs", "c", "d", 2, 0)];
        assert_eq!(
            with(&kept, new),
            [range("api", "g", "u", 3, 1), range("docs", "c", "d", 2, 0), range("web", "a", "b", 1, 0)]
        );
    }

    #[test]
    fn ranges_are_written_and_read_back_unknown_entries_left_out() {
        let ranges = vec![range("api", "f", "t", 950, 20), range("web", "a", "b", 0, 3)];
        let json = to_json(&ranges);
        assert_eq!(json.get("schema").and_then(Json::as_i64), Some(SCHEMA));
        assert_eq!(from_json(&json).unwrap(), ranges);
        let text = r#"{"schema":1,"repos":[{"repo":"api"},{"repo":"web","git":"/g","fork":"a","tip":"b","added":1,"removed":2}]}"#;
        assert_eq!(
            from_json(&Json::parse(text).unwrap()).unwrap(),
            [Range { repo: "web".into(), git: "/g".into(), fork: "a".into(), tip: "b".into(), added: 1, removed: 2 }]
        );
        assert!(matches!(from_json(&Json::parse(r#"{"schema":2}"#).unwrap()), Err(StateFileError::Newer(2))));
        assert!(from_json(&Json::parse("{}").unwrap()).is_err(), "no schema");
    }

    #[test]
    fn landings_are_read_from_the_reflog_and_merge_commits_the_latest_of_each() {
        let reflog = "\
c7 merge task/bigger-preview-title: Fast-forward
d8 commit: chore: a fix straight on main
02 merge task/hooks-run-after-move: Merge made by the 'ort' strategy.
ff merge task/move-task-to-board: Fast-forward
bf commit (merge): Merge branch 'task/cmd-click-task-id'
4b merge task/move-task-to-board: Fast-forward
a1 merge task/oldest: Fast-forward
";
        let merges = "\
02 01 0x\tMerge branch 'task/hooks-run-after-move'
75 74 7x\tMerge branch 'task/replace-esc-new'
88 87 8x\tMerge branch 'main' into task/replace-esc-new
99 98 9x\tMerge branch 'task/elsewhere' into task/other
66 65 6x\tMerge branch 'task/into-main' into main
55 54 5x\tMerge pull request #12 from xd4v/task/from-github
";
        let found = landings(reflog, merges, "main");
        let range = |branch: &str| found.get(branch).map(|(fork, tip)| (fork.as_str(), tip.as_str()));
        assert_eq!(range("task/bigger-preview-title"), Some(("d8", "c7")), "a fast-forward: main before and after");
        assert_eq!(range("task/hooks-run-after-move"), Some(("ff", "02")), "a merge, from the reflog");
        assert_eq!(range("task/cmd-click-task-id"), Some(("4b", "bf")), "a merge committed by hand");
        assert_eq!(range("task/move-task-to-board"), Some(("bf", "ff")), "landed twice: the latest");
        assert_eq!(range("task/oldest"), None, "the reflog's first entry has no before");
        assert_eq!(range("task/replace-esc-new"), Some(("74", "75")), "a merge commit, its first parent");
        assert_eq!(range("task/into-main"), Some(("65", "66")), "merged `into main`");
        assert_eq!(range("task/elsewhere"), None, "merged into another branch");
        assert_eq!(range("task/from-github"), Some(("54", "55")), "a pull request merged on GitHub");
        assert_eq!(range("main"), None);
        assert_eq!(found.len(), 7);
    }
}
