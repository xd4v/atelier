//! The vault's sync with its remote (decisions.md §12, `docs/plans/sync.md`): pull and push in the
//! background, never prompting, and what the status bar says of it, only when something is off.

use std::path::Path;
use std::time::Duration;

use crate::git;
use crate::task::Task;
use crate::you::Finder;

/// How often the vault syncs on its own: a remote cannot be watched.
pub const SYNC_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Window focus syncs at most this often, so switching apps does not hammer the remote.
pub const SYNC_FOCUS_GAP: Duration = Duration::from_secs(30);

/// A sync is said (`pushing 2 changes…`) only once it has run this long.
pub const SYNCING_AFTER: Duration = Duration::from_secs(1);

/// How long `pulled 2 changes`, or a clash, stays once the window is in front to see it.
pub const PULLED_FADE: Duration = Duration::from_secs(10);

/// What a sync is doing, for the status bar while it takes long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Pulling,
    Pushing(usize),
}

/// What a clash was: both sides changed the same lines of a file, or one deleted it as the other
/// changed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClashKind {
    BothChanged,
    /// They deleted it; you changed it.
    TheyDeleted,
    /// You deleted it; they changed it.
    YouDeleted,
}

/// A file a pull clashed on, and who changed it on the other side: yours kept (the lines you both
/// changed), or the file kept (a delete against a change). Theirs stays in the vault's history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    pub file: String,
    pub who: String,
    pub kind: ClashKind,
}

/// What a sync came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The vault has no remote: nothing to sync, nothing said.
    NoRemote,
    /// Pushed and pulled what there was (`pulled` commits brought), the tasks the pull assigned to
    /// you, by id, and the files it clashed on.
    Synced { pushed: usize, pulled: usize, assigned: Vec<String>, clashed: Vec<Clash> },
    /// The remote cannot be reached; `waiting` commits are not pushed.
    Offline { waiting: usize },
    /// The merge stopped on a file (vault-relative), and was undone.
    Conflict { file: String },
    /// Anything else, in git's words.
    Failed { why: String },
}

/// What the status bar says of the vault's sync, if anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Syncing(Phase),
    Offline {
        waiting: usize,
    },
    Pulled {
        changes: usize,
        assigned: Vec<String>,
    },
    Conflict {
        file: String,
    },
    Failed {
        why: String,
    },
    /// A pull clashed on these files: yours kept, said until you have seen it.
    Clashed(Vec<Clash>),
}

impl Said {
    /// What the last sync leaves to say: nothing when all is well.
    pub fn after(outcome: &Outcome) -> Option<Said> {
        match outcome {
            Outcome::NoRemote => None,
            Outcome::Synced { clashed, .. } if !clashed.is_empty() => Some(Said::Clashed(clashed.clone())),
            Outcome::Synced { pulled: 0, .. } => None,
            Outcome::Synced { pulled, assigned, .. } => {
                Some(Said::Pulled { changes: *pulled, assigned: assigned.clone() })
            }
            Outcome::Offline { waiting: 0 } => None,
            Outcome::Offline { waiting } => Some(Said::Offline { waiting: *waiting }),
            Outcome::Conflict { file } => Some(Said::Conflict { file: file.clone() }),
            Outcome::Failed { why } => Some(Said::Failed { why: why.clone() }),
        }
    }

    /// Its words, the link apart (`1 task assigned to you`, `assigned_words`).
    pub fn words(&self) -> String {
        match self {
            Said::Syncing(Phase::Pulling) => "pulling\u{2026}".to_string(),
            Said::Syncing(Phase::Pushing(count)) => format!("pushing {}\u{2026}", changes(*count)),
            Said::Offline { waiting } => format!("{} not pushed \u{b7} offline", changes(*waiting)),
            Said::Pulled { changes: count, .. } => format!("pulled {}", changes(*count)),
            Said::Conflict { file } => {
                format!("conflict in {}", file.rsplit('/').next().unwrap_or(file))
            }
            Said::Failed { why } => format!("sync failed: {}", why.lines().next().unwrap_or_default().trim()),
            Said::Clashed(clashes) => {
                let Some(Clash { file, who, kind }) = clashes.first() else { return String::new() };
                let file = file.rsplit('/').next().unwrap_or(file);
                let what = match kind {
                    ClashKind::BothChanged => format!("you and {who} changed the same lines; yours kept"),
                    ClashKind::TheyDeleted => format!("{who} deleted it as you changed it; kept"),
                    ClashKind::YouDeleted => format!("you deleted it as {who} changed it; kept, with {who}'s change"),
                };
                match clashes.len() - 1 {
                    0 => format!("{file}: {what}"),
                    1 => format!("{file}: {what} (and 1 more file)"),
                    more => format!("{file}: {what} (and {more} more files)"),
                }
            }
        }
    }
}

/// `1 change`, `2 changes`.
fn changes(count: usize) -> String {
    crate::words::count(count, "change")
}

/// `1 task assigned to you`, `2 tasks assigned to you`.
pub fn assigned_words(count: usize) -> String {
    format!("{} assigned to you", crate::words::count(count, "task"))
}

/// What git and ssh say when the remote cannot be reached: no network, no such host, nobody
/// answering. Anything else (a refusal, a missing repo) is a failure to say as it is.
const OUT_OF_REACH: [&str; 8] = [
    "could not resolve host",
    "could not resolve hostname",
    "couldn't connect to server",
    "network is unreachable",
    "timed out",
    "no route to host",
    "connection refused",
    // Ours, for git stopped past its timeout.
    "took longer than",
];

/// Whether git's words say the remote could not be reached, rather than refused.
pub fn is_offline(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    OUT_OF_REACH.iter().any(|words| said.contains(words))
}

/// Whether `assignee` is you: who Atelier knows you as (`you`, a username: its `@` dropped), your
/// git name, or your email's name before the `@`, without case.
pub fn is_me(assignee: &str, you: Option<&str>, name: Option<&str>, email: Option<&str>) -> bool {
    let assignee = assignee.trim();
    let username = assignee.strip_prefix('@').unwrap_or(assignee);
    let local = email.and_then(|email| email.split('@').next());
    let you = you.is_some_and(|you| you.trim().trim_start_matches('@').eq_ignore_ascii_case(username));
    let named = [name, local].into_iter().flatten().any(|named| named.trim().eq_ignore_ascii_case(assignee));
    !assignee.is_empty() && (you || named)
}

/// Whether a pull assigned a task to you: its assignee is you after, and was not before.
pub fn newly_assigned(before: Option<&str>, after: Option<&str>, me: &dyn Fn(&str) -> bool) -> bool {
    let assignee = |raw: Option<&str>| raw.and_then(|raw| Task::from_raw(raw).assignee().map(String::from));
    let (before, after) = (assignee(before), assignee(after));
    after.is_some_and(|after| me(&after)) && !before.is_some_and(|before| me(&before))
}

/// Syncs the vault with its remote: fetches, merges what came, pushes what waits; `phase` hears
/// what it is doing. Git off the UI thread, never prompting.
pub fn run(vault: &Path, you: &Finder, phase: &dyn Fn(Phase)) -> Outcome {
    let git = |args: &[&str]| git::run(vault, args);
    let Some(remote) = remote_of(vault) else { return Outcome::NoRemote };
    let Ok(branch) = git(&["symbolic-ref", "--quiet", "--short", "HEAD"]) else {
        return Outcome::Failed { why: "the vault is on no branch: nothing is pulled or pushed".into() };
    };
    let count = |range: &[&str]| {
        let args: Vec<&str> = ["rev-list", "--count"].iter().chain(range).copied().collect();
        git(&args).ok().and_then(|count| count.parse::<usize>().ok()).unwrap_or(0)
    };
    let waiting = || waiting(vault, &remote);
    let unreachable = |why: String| match is_offline(&why) {
        true => Outcome::Offline { waiting: waiting() },
        false => Outcome::Failed { why },
    };
    let upstream = format!("{remote}/{branch}");
    let mut pulled = 0;
    let mut assigned = Vec::new();
    let mut clashed = Vec::new();
    // A push refused because the remote moved meanwhile pulls again, once.
    for _ in 0..2 {
        phase(Phase::Pulling);
        if let Err(why) = git(&["fetch", "--quiet", &remote]) {
            return unreachable(why);
        }
        let known = git(&["rev-parse", "--verify", "--quiet", &format!("refs/remotes/{upstream}")]).is_ok();
        let behind = if known { count(&[&format!("HEAD..{upstream}")]) } else { 0 };
        if behind > 0 {
            let before = git(&["rev-parse", "HEAD"]).unwrap_or_default();
            match merge(vault, &upstream, behind) {
                Ok(clashes) => clashed.extend(clashes),
                Err(outcome) => return outcome,
            }
            pulled += behind;
            assigned.extend(assigned_by(vault, &before, you));
        }
        let ahead = if known { count(&[&format!("{upstream}..HEAD")]) } else { waiting() };
        if ahead == 0 {
            return Outcome::Synced { pushed: 0, pulled, assigned, clashed };
        }
        phase(Phase::Pushing(ahead));
        match git(&["push", "--quiet", "-u", &remote, &branch]) {
            Ok(_) => return Outcome::Synced { pushed: ahead, pulled, assigned, clashed },
            Err(why) if is_offline(&why) => return Outcome::Offline { waiting: ahead },
            Err(why) if !moved_meanwhile(&why) => return Outcome::Failed { why },
            Err(_) => {}
        }
    }
    Outcome::Failed { why: "the remote kept moving while the vault pushed: it tries again at the next sync".into() }
}

/// How many commits the vault has that its remote does not: what removing it would leave unpushed.
/// None without a remote (nothing is pushed there, nothing waits to be).
pub fn unpushed(vault: &Path) -> usize {
    remote_of(vault).map_or(0, |remote| waiting(vault, &remote))
}

/// The remote the vault syncs with: `origin`, else its first.
fn remote_of(vault: &Path) -> Option<String> {
    let remotes = git::run(vault, &["remote"]).ok()?;
    let names: Vec<&str> = remotes.lines().collect();
    names.iter().find(|name| **name == "origin").or(names.first()).map(|name| name.to_string())
}

/// Commits on the vault's branch that `remote` has none of.
fn waiting(vault: &Path, remote: &str) -> usize {
    let counted = git::run(vault, &["rev-list", "--count", "HEAD", "--not", &format!("--remotes={remote}")]);
    counted.ok().and_then(|count| count.parse().ok()).unwrap_or(0)
}

/// Whether a push was refused because the remote has commits the vault does not.
fn moved_meanwhile(said: &str) -> bool {
    ["[rejected]", "fetch first", "non-fast-forward"].iter().any(|words| said.contains(words))
}

/// Merges `behind` commits of `upstream`: a fast-forward when it can be, else a merge commit. A
/// merge that stops is undone, so the vault stays as it was and every card readable.
fn merge(vault: &Path, upstream: &str, behind: usize) -> Result<Vec<Clash>, Outcome> {
    let git = |args: &[&str]| git::run(vault, args);
    if git(&["merge", "--ff-only", "--quiet", upstream]).is_ok() {
        return Ok(Vec::new());
    }
    let message = format!("sync: merged {} from origin", changes(behind));
    let Err(why) = git(&["merge", "--no-edit", "--quiet", "-m", &message, upstream]) else { return Ok(Vec::new()) };
    // What clashed, and with whom, before the merge is undone.
    let status = git::run_untrimmed(vault, &["status", "--porcelain", "-z"]).unwrap_or_default();
    let clashes: Vec<Clash> = clashes_in(&status)
        .into_iter()
        .map(|(file, kind)| {
            let who = git(&["log", "-1", "--format=%an", upstream, "--", &file]).unwrap_or_default();
            Clash { file, who, kind }
        })
        .collect();
    undo(vault)?;
    if clashes.is_empty() {
        return Err(Outcome::Failed { why });
    }
    // Again, your side of the lines you both changed kept; everything else taken.
    if git(&["merge", "--no-edit", "--quiet", "-X", "ours", "-m", &message, upstream]).is_ok() {
        return Ok(clashes);
    }
    // What is left is a file deleted on one side as the other changed it: kept, changed.
    let left = git(&["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
    let deletes = |file: &str| clashes.iter().any(|clash| clash.file == file && clash.kind != ClashKind::BothChanged);
    let settled = left.lines().all(deletes)
        && left.lines().all(|file| git(&["add", "--", file]).is_ok())
        && git(&["commit", "--no-edit", "--quiet"]).is_ok();
    if settled {
        return Ok(clashes);
    }
    undo(vault)?;
    Err(Outcome::Conflict { file: left.lines().next().unwrap_or(&clashes[0].file).to_string() })
}

/// Undoes a merge left in progress, so the vault stays as it was and every card readable.
fn undo(vault: &Path) -> Result<(), Outcome> {
    let git = |args: &[&str]| git::run(vault, args);
    match git(&["rev-parse", "--verify", "--quiet", "MERGE_HEAD"]) {
        Ok(_) => git(&["merge", "--abort"])
            .map(|_| ())
            .map_err(|abort| Outcome::Failed { why: format!("a merge stopped and could not be undone: {abort}") }),
        Err(_) => Ok(()),
    }
}

/// The files a stopped merge clashed on, from `git status --porcelain -z`: both changed (`UU`,
/// `AA`, `AU`, `UA`), deleted by them (`UD`), deleted by you (`DU`).
fn clashes_in(status: &str) -> Vec<(String, ClashKind)> {
    status
        .split('\0')
        .filter_map(|entry| {
            let (code, file) = (entry.get(..2)?, entry.get(3..)?);
            let kind = match code {
                "UU" | "AA" | "AU" | "UA" => ClashKind::BothChanged,
                "UD" => ClashKind::TheyDeleted,
                "DU" => ClashKind::YouDeleted,
                _ => return None,
            };
            Some((file.to_string(), kind))
        })
        .collect()
}

/// The tasks a pull from `before` to now assigned to you, by id: you as Atelier knows you for
/// each (`you`), or by your git name or email.
fn assigned_by(vault: &Path, before: &str, you: &Finder) -> Vec<String> {
    let git = |args: &[&str]| git::run(vault, args);
    let name = git(&["config", "user.name"]).ok();
    let email = git(&["config", "user.email"]).ok();
    let changed = git(&["diff", "--name-only", before, "HEAD", "--", "boards"]).unwrap_or_default();
    let tasks: Vec<&str> = changed.lines().filter(|path| path.ends_with(".md")).collect();
    let specs = |at: &str| tasks.iter().map(|path| format!("{at}:{path}")).collect::<Vec<_>>();
    let (Ok(befores), Ok(afters)) = (git::show_many(vault, &specs(before)), git::show_many(vault, &specs("HEAD")))
    else {
        return Vec::new();
    };
    // Who you are, by repo: a pull of many tasks asks git once per repo, not once per task.
    let by_repo = std::cell::RefCell::new(std::collections::HashMap::new());
    tasks
        .iter()
        .zip(befores.iter().zip(&afters))
        .filter(|(path, (before, after))| {
            // Who you are for this task, asked only once it has an assignee to be.
            let known = std::cell::OnceCell::new();
            let me = |assignee: &str| {
                let you = known.get_or_init(|| {
                    // `boards/<board>/<id>.md`, as git names it.
                    let (board, file) = path.strip_prefix("boards/")?.split_once('/')?;
                    let id = crate::task::TaskId::parse(file.strip_suffix(".md")?).ok()?;
                    let repo = you.repo_of(board, &id, &Task::from_raw(after.as_deref()?));
                    by_repo.borrow_mut().entry(repo).or_insert_with_key(|repo| you.in_dir(repo)).clone()
                });
                is_me(assignee, you.as_deref(), name.as_deref(), email.as_deref())
            };
            newly_assigned(before.as_deref(), after.as_deref(), &me)
        })
        .filter_map(|(path, _)| Path::new(path).file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_state_says_what_the_mockup_says_and_in_sync_says_nothing() {
        let said = |outcome: Outcome| Said::after(&outcome).map(|said| said.words());
        assert_eq!(said(Outcome::NoRemote), None);
        assert_eq!(said(Outcome::Synced { pushed: 3, pulled: 0, assigned: vec![], clashed: vec![] }), None, "in sync");
        assert_eq!(
            said(Outcome::Synced { pushed: 0, pulled: 2, assigned: vec![], clashed: vec![] }).as_deref(),
            Some("pulled 2 changes")
        );
        assert_eq!(
            said(Outcome::Synced { pushed: 0, pulled: 1, assigned: vec![], clashed: vec![] }).as_deref(),
            Some("pulled 1 change")
        );
        assert_eq!(said(Outcome::Offline { waiting: 3 }).as_deref(), Some("3 changes not pushed \u{b7} offline"));
        assert_eq!(said(Outcome::Offline { waiting: 0 }), None, "nothing waits: nothing to say");
        assert_eq!(
            said(Outcome::Conflict { file: "boards/b/drag-cards.md".into() }).as_deref(),
            Some("conflict in drag-cards.md")
        );
        let failed = Outcome::Failed { why: "remote: Permission denied\nfatal: could not read".into() };
        assert_eq!(said(failed).as_deref(), Some("sync failed: remote: Permission denied"));
        assert_eq!(Said::Syncing(Phase::Pushing(2)).words(), "pushing 2 changes\u{2026}");
        assert_eq!(Said::Syncing(Phase::Pushing(1)).words(), "pushing 1 change\u{2026}");
        assert_eq!(Said::Syncing(Phase::Pulling).words(), "pulling\u{2026}");
        let pulled =
            Said::after(&Outcome::Synced { pushed: 0, pulled: 2, assigned: vec!["fix-auth".into()], clashed: vec![] });
        assert_eq!(pulled, Some(Said::Pulled { changes: 2, assigned: vec!["fix-auth".into()] }));
        assert_eq!(assigned_words(1), "1 task assigned to you");
        assert_eq!(assigned_words(2), "2 tasks assigned to you");
    }

    #[test]
    fn a_clash_says_the_file_who_and_what_was_kept() {
        let clash = |file: &str, kind| Clash { file: format!("boards/b/{file}"), who: "Sam".into(), kind };
        let said = |clashes: Vec<Clash>| Said::Clashed(clashes).words();
        assert_eq!(
            said(vec![clash("drag-cards.md", ClashKind::BothChanged)]),
            "drag-cards.md: you and Sam changed the same lines; yours kept"
        );
        assert_eq!(
            said(vec![clash("export-md.md", ClashKind::TheyDeleted)]),
            "export-md.md: Sam deleted it as you changed it; kept"
        );
        assert_eq!(
            said(vec![clash("export-md.md", ClashKind::YouDeleted)]),
            "export-md.md: you deleted it as Sam changed it; kept, with Sam's change"
        );
        let several = vec![
            clash("a.md", ClashKind::BothChanged),
            clash("b.md", ClashKind::BothChanged),
            clash("c.md", ClashKind::TheyDeleted),
        ];
        assert_eq!(said(several), "a.md: you and Sam changed the same lines; yours kept (and 2 more files)");
        let outcome = Outcome::Synced {
            pushed: 1,
            pulled: 1,
            assigned: vec![],
            clashed: vec![clash("a.md", ClashKind::BothChanged)],
        };
        assert!(matches!(Said::after(&outcome), Some(Said::Clashed(_))), "said over the pull");
    }

    #[test]
    fn a_remote_out_of_reach_is_offline_and_a_refusal_is_not() {
        for offline in [
            "fatal: unable to access 'https://x.invalid/v.git/': Could not resolve host: x.invalid",
            "ssh: Could not resolve hostname github.com: nodename nor servname provided, or not known",
            "fatal: unable to access 'http://127.0.0.1:9/v.git/': Failed to connect to 127.0.0.1 port 9 after 0 ms: Couldn't connect to server",
            "ssh: connect to host github.com port 22: Network is unreachable",
            "ssh: connect to host github.com port 22: Operation timed out",
            "ssh: connect to host 10.0.0.1 port 22: No route to host",
        ] {
            assert!(is_offline(offline), "{offline}");
        }
        for refused in [
            "git@github.com: Permission denied (publickey).",
            "remote: Repository not found.",
            "error: failed to push some refs to 'origin'",
        ] {
            assert!(!is_offline(refused), "{refused}");
        }
    }

    #[test]
    fn you_are_who_atelier_knows_you_as_your_git_name_or_your_email_s_name() {
        let (name, email) = (Some("David Baussart"), Some("david@example.com"));
        assert!(is_me("xd4v", Some("xd4v"), name, email), "the you a task you start is assigned to");
        assert!(is_me("@XD4V", Some("xd4v"), None, None), "as a username: its @, without case");
        assert!(is_me("David Baussart", None, name, email));
        assert!(is_me("david", None, name, email), "the email's name");
        assert!(is_me("DAVID", None, name, email), "without case");
        assert!(!is_me("dav", Some("xd4v"), name, email));
        assert!(!is_me("", None, None, None));
    }

    #[test]
    fn a_pull_assigns_a_task_to_you_when_its_assignee_becomes_you() {
        let me = |who: &str| who == "david";
        let task = |assignee: &str| format!("---\nstatus: todo\nassignee: {assignee}\n---\n# T\n");
        assert!(newly_assigned(Some(&task("sam")), Some(&task("david")), &me));
        assert!(newly_assigned(None, Some(&task("david")), &me), "made for you");
        assert!(!newly_assigned(Some(&task("david")), Some(&task("david")), &me), "yours already");
        assert!(!newly_assigned(Some(&task("david")), Some(&task("sam")), &me));
        assert!(!newly_assigned(Some(&task("sam")), None, &me), "deleted");
    }
}
