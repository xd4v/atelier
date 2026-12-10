//! A task's code, read only (decisions.md §12 Code): each worktree's branch, how far ahead of and
//! behind its default branch it is, and what it changed, said on the task's card
//! (`pane-layout · +184 −22 · done 6m ago`) and in its space's status bar
//! (`task/drag-cards · 2 ahead · 1 behind main`). Refreshed from file events, never polled.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::changes::{Changes, counts_words};
use crate::task::TaskId;

/// A task's code is read again once its files have held still this long,
pub const CODE_SETTLE: Duration = Duration::from_millis(500);

/// or at most this long into a burst that never stops (an agent's build writing all the while).
pub const CODE_MAX_WAIT: Duration = Duration::from_secs(5);

/// How long until a burst's code is read, given how long since its first and its last event.
pub fn wait(since_first: Duration, since_last: Duration) -> Duration {
    crate::burst::wait(CODE_SETTLE, CODE_MAX_WAIT, since_first, since_last)
}

/// One worktree of a task: the repo's name in the task folder (`api`), its changes, and the git
/// folder of the clone it is a worktree of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoCode {
    pub repo: String,
    pub changes: Changes,
    pub clone: Option<PathBuf>,
}

/// The clone's git folder a worktree's `.git` file points into
/// (`gitdir: /code/api/.git/worktrees/api` is `/code/api/.git`).
pub fn clone_of(dot_git: &str) -> Option<PathBuf> {
    let gitdir = Path::new(dot_git.trim().strip_prefix("gitdir:")?.trim());
    let worktrees = gitdir.parent()?;
    (worktrees.file_name()? == "worktrees").then(|| worktrees.parent().map(Path::to_path_buf))?
}

/// The tasks with a worktree of the clone whose git folder is `git`: what its base moving changes.
pub fn of_clone<'a>(code: impl IntoIterator<Item = (&'a TaskId, &'a [RepoCode])>, git: &Path) -> Vec<TaskId> {
    code.into_iter()
        .filter(|(_, repos)| repos.iter().any(|repo| repo.clone.as_deref() == Some(git)))
        .map(|(task, _)| task.clone())
        .collect()
}

/// The card's word for a task's code: every worktree's lines added and removed (`+184 −22`);
/// nothing while it has changed nothing.
pub fn card_words(code: &[RepoCode]) -> Option<String> {
    let (added, removed) = code.iter().map(|repo| repo.changes.totals()).fold((0, 0), |(a, r), (x, y)| (a + x, r + y));
    (added + removed > 0).then(|| counts_words(Some(added), Some(removed)))
}

/// The space's status bar words: per worktree, its branch and how it stands against its default
/// branch (`task/drag-cards · 2 ahead · 1 behind main`), its repo named first when there are
/// several (`api: task/x · 2 ahead`).
pub fn status_words(code: &[RepoCode]) -> Vec<String> {
    let several = code.len() > 1;
    code.iter()
        .map(|RepoCode { repo, changes, .. }| {
            let ahead = (changes.commits > 0).then(|| format!("{} ahead", changes.commits));
            let behind = (changes.behind > 0).then(|| format!("{} behind {}", changes.behind, changes.base));
            let parts: Vec<String> = [Some(changes.branch.clone()), ahead, behind].into_iter().flatten().collect();
            let words = parts.join(" \u{b7} ");
            if several { format!("{repo}: {words}") } else { words }
        })
        .collect()
}

/// What a file event changes the code of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Affected {
    /// One task's: a file in its worktree, or its branch moving.
    Task(TaskId),
    /// Every task's from that clone (its git folder): its default branch, or its packed refs, moved.
    Clone(PathBuf),
    /// Every task's: the system lost track of what changed.
    All,
    Nothing,
}

/// What an event at `path` affects: under `work` (`<board>/<task>/...`), that task; in a clone's
/// git folder (one of `clones`, each a `.git`), its `task/<id>` branch's task, or all of that
/// clone's tasks when another ref moves. Objects and the rest of git's own files are nothing.
pub fn affected(path: &Path, work: &Path, clones: &[PathBuf]) -> Affected {
    if let Ok(inside) = path.strip_prefix(work) {
        let mut parts = inside.components().skip(1);
        let task = parts.next().and_then(|task| TaskId::parse(&task.as_os_str().to_string_lossy()).ok());
        return task.map_or(Affected::Nothing, Affected::Task);
    }
    let Some((clone, inside)) =
        clones.iter().find_map(|clone| path.strip_prefix(clone).ok().map(|inside| (clone, inside)))
    else {
        return Affected::Nothing;
    };
    let inside = inside.to_string_lossy();
    let refs = inside.strip_prefix("logs/").unwrap_or(&inside);
    match refs.strip_prefix("refs/heads/task/") {
        Some(id) => TaskId::parse(id).map_or(Affected::Nothing, Affected::Task),
        None if refs.starts_with("refs/") || inside == "packed-refs" => Affected::Clone(clone.clone()),
        None => Affected::Nothing,
    }
}

/// A task's worktrees, read from its folder (`<work>/<board>/<task>/<repo>`), by repo name. A
/// worktree git cannot read (its repo has no default branch) is left off: its card says nothing,
/// and its diff says why.
pub fn read_task(dir: &Path) -> Vec<RepoCode> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut code: Vec<RepoCode> = entries
        .flatten()
        .filter(|entry| entry.path().join(".git").exists())
        .filter_map(|entry| {
            let changes = crate::changes::read(&entry.path()).ok()?;
            // As file events name it: its real path.
            let clone = std::fs::read_to_string(entry.path().join(".git"))
                .ok()
                .and_then(|dot_git| clone_of(&dot_git))
                .map(|git| git.canonicalize().unwrap_or(git));
            Some(RepoCode { repo: entry.file_name().to_string_lossy().into_owned(), changes, clone })
        })
        .collect();
    code.sort_by(|a, b| a.repo.cmp(&b.repo));
    code
}

/// The task folders under `work` (`<board>/<task>`) holding a worktree, by task.
pub fn task_folders(work: &Path) -> Vec<(TaskId, PathBuf)> {
    let read = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path());
    let boards = read(work).filter(|board| board.is_dir());
    let tasks = boards.flat_map(|board| read(&board).collect::<Vec<_>>());
    // A link a move left (`task_folder::move_task`) is its task's folder seen twice.
    let folder = |task: &PathBuf| task.symlink_metadata().is_ok_and(|meta| meta.is_dir());
    tasks
        .filter(folder)
        .filter(|task| read(task).any(|repo| repo.join(".git").exists()))
        .filter_map(|task| {
            let id = TaskId::parse(&task.file_name()?.to_string_lossy()).ok()?;
            Some((id, task))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str, ahead: u64, behind: u64, lines: (u64, u64)) -> RepoCode {
        let files =
            vec![crate::changes::FileChange { path: "a.rs".into(), added: Some(lines.0), removed: Some(lines.1) }];
        let changes = Changes {
            branch: "task/drag-cards".into(),
            base: "main".into(),
            commits: ahead,
            behind,
            files: if lines == (0, 0) { vec![] } else { files },
            uncommitted: false,
        };
        RepoCode { repo: name.into(), changes, clone: Some(PathBuf::from(format!("/code/{name}/.git"))) }
    }

    #[test]
    fn a_worktree_names_its_clone_and_a_clone_its_tasks() {
        assert_eq!(clone_of("gitdir: /code/api/.git/worktrees/api\n"), Some(PathBuf::from("/code/api/.git")));
        assert_eq!(clone_of("gitdir: /code/api/.git/worktrees/api1"), Some(PathBuf::from("/code/api/.git")));
        assert_eq!(clone_of("gitdir: /code/api/.git"), None, "a clone's own checkout");
        assert_eq!(clone_of("not git"), None);
        let (a, b) = (TaskId::parse("a").unwrap(), TaskId::parse("b").unwrap());
        let (of_a, of_b) =
            (vec![repo("api", 0, 0, (0, 0))], vec![repo("web", 0, 0, (0, 0)), repo("api", 0, 0, (0, 0))]);
        let code = [(&a, of_a.as_slice()), (&b, of_b.as_slice())];
        assert_eq!(of_clone(code, Path::new("/code/api/.git")), [a.clone(), b.clone()]);
        assert_eq!(of_clone(code, Path::new("/code/web/.git")), std::slice::from_ref(&b));
        assert_eq!(of_clone(code, Path::new("/code/other/.git")), Vec::<TaskId>::new());
    }

    #[test]
    fn a_card_says_what_the_task_s_code_changed_and_nothing_before_it_has() {
        assert_eq!(card_words(&[]), None);
        assert_eq!(card_words(&[repo("api", 0, 0, (0, 0))]), None);
        assert_eq!(card_words(&[repo("api", 2, 0, (184, 22))]).as_deref(), Some("+184 \u{2212}22"));
        let both = [repo("api", 1, 0, (100, 2)), repo("web", 1, 0, (84, 20))];
        assert_eq!(card_words(&both).as_deref(), Some("+184 \u{2212}22"), "summed over its repos");
    }

    #[test]
    fn the_status_bar_says_each_worktree_s_branch_and_how_it_stands() {
        assert_eq!(status_words(&[repo("api", 2, 1, (1, 1))]), ["task/drag-cards \u{b7} 2 ahead \u{b7} 1 behind main"]);
        assert_eq!(status_words(&[repo("api", 2, 0, (1, 1))]), ["task/drag-cards \u{b7} 2 ahead"]);
        assert_eq!(status_words(&[repo("api", 0, 3, (0, 0))]), ["task/drag-cards \u{b7} 3 behind main"]);
        assert_eq!(status_words(&[repo("api", 0, 0, (0, 0))]), ["task/drag-cards"]);
        let both = [repo("api", 2, 0, (1, 1)), repo("web", 0, 0, (0, 0))];
        assert_eq!(status_words(&both), ["api: task/drag-cards \u{b7} 2 ahead", "web: task/drag-cards"]);
    }

    #[test]
    fn an_event_concerns_its_task_its_clone_or_nothing() {
        let work = Path::new("/v/work");
        let clones = [PathBuf::from("/code/api/.git"), PathBuf::from("/code/web/.git")];
        let task = |id: &str| Affected::Task(TaskId::parse(id).unwrap());
        let of = |path: &str| affected(Path::new(path), work, &clones);
        assert_eq!(of("/v/work/b/drag-cards/api/src/lib.rs"), task("drag-cards"), "a file in its worktree");
        assert_eq!(of("/v/work/b/drag-cards"), task("drag-cards"), "its folder");
        assert_eq!(of("/v/work/b"), Affected::Nothing, "a board's folder");
        assert_eq!(of("/v/work/.gitignore"), Affected::Nothing);
        assert_eq!(of("/code/api/.git/refs/heads/task/drag-cards"), task("drag-cards"), "its branch moved");
        assert_eq!(of("/code/api/.git/logs/refs/heads/task/drag-cards"), task("drag-cards"));
        assert_eq!(of("/code/api/.git/refs/heads/main"), Affected::Clone(clones[0].clone()), "the base moved");
        assert_eq!(of("/code/web/.git/refs/remotes/origin/main"), Affected::Clone(clones[1].clone()));
        assert_eq!(of("/code/web/.git/packed-refs"), Affected::Clone(clones[1].clone()));
        assert_eq!(of("/code/api/.git/objects/ab/cdef"), Affected::Nothing, "git's own churn");
        assert_eq!(of("/code/api/.git/worktrees/api/index"), Affected::Nothing);
        assert_eq!(of("/code/api/src/main.rs"), Affected::Nothing, "the clone's own checkout");
        assert_eq!(of("/elsewhere/x"), Affected::Nothing);
    }

    #[test]
    fn code_is_read_once_its_files_hold_still_or_a_burst_has_gone_on_too_long() {
        let ms = Duration::from_millis;
        assert_eq!(wait(ms(0), ms(0)), CODE_SETTLE);
        assert_eq!(wait(ms(300), ms(100)), ms(400), "the settle from the last event");
        assert_eq!(wait(ms(4_800), ms(100)), ms(200), "the burst's cap");
        assert_eq!(wait(ms(6_000), ms(0)), Duration::ZERO);
    }
}
