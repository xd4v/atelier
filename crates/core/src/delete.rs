//! Deleting a task (decisions.md §6 Board, `docs/plans/task-menu.md`): everything goes, its file,
//! state and folder to the Trash, its branch deleted; whether to ask first, and how each is said.
//! Pure, but for `facts`, which looks at the disk and git, `run`, which is given the Trash to
//! call, and `drop_branches`, which runs git.

use std::io;
use std::path::{Path, PathBuf};

use crate::agents::Harness;
use crate::task::TaskId;

/// What is on disk for a task, beyond its file: read off the UI thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// Its saved layout (`.atelier/spaces/<task>.json`), if there is one.
    pub layout: Option<PathBuf>,
    /// The files you marked viewed in its diff (`.atelier/looked/<task>.json`), if any.
    pub looked: Option<PathBuf>,
    /// Its checks as they last ran (`.atelier/checks/<task>.json`), if any.
    pub checks: Option<PathBuf>,
    /// What its branch brought to its repos (`.atelier/kept/<task>.json`), if kept.
    pub kept: Option<PathBuf>,
    /// Its task folder, if there is one.
    pub folder: Option<PathBuf>,
    /// Where each of its copies' branches lives: the repo's git folder, where `task/<id>` is
    /// deleted once the folder has gone (David: everything goes).
    pub branches: Vec<PathBuf>,
}

/// Looks at what a task has on disk beside its file: its layout, what you viewed in its diff, its
/// folder under `work`
/// and the worktrees in it. Disk work: off the UI thread.
pub fn facts(vault: &Path, work: &Path, board: &str, task: &TaskId) -> Facts {
    let there = |path: PathBuf| path.is_file().then_some(path);
    let folder = work.join(board).join(task.as_str());
    // A copy is a folder whose `.git` is a file naming its clone; git says where its branch lives.
    let common = |copy: PathBuf| {
        let said = crate::git::run(&copy, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok()?;
        std::fs::canonicalize(said).ok()
    };
    let branches = std::fs::read_dir(&folder)
        .map(|entries| {
            let copies = entries.flatten().map(|entry| entry.path()).filter(|path| path.join(".git").is_file());
            copies.filter_map(common).collect()
        })
        .unwrap_or_default();
    Facts {
        layout: there(crate::space_file::path(vault, task)),
        looked: there(crate::looked::path(vault, task)),
        checks: there(crate::checks::path(vault, task)),
        kept: there(crate::kept::path(vault, task)),
        folder: folder.is_dir().then_some(folder),
        branches,
    }
}

/// A task's deletion, planned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// To the Trash, in order: the task's file first, then its layout and what you viewed, then
    /// its task folder with the copies of its repos (David, 6 December 2026): Put Back brings
    /// back what they held; their branches stay in the repos.
    pub trash: Vec<PathBuf>,
    pub facts: Facts,
}

/// Plans deleting the task whose file is `file`, from what is on disk.
pub fn plan(file: PathBuf, facts: Facts) -> Plan {
    let mut trash = vec![file];
    trash.extend(
        facts.layout.iter().chain(&facts.looked).chain(&facts.checks).chain(&facts.kept).chain(&facts.folder).cloned(),
    );
    Plan { trash, facts }
}

impl Plan {
    /// What goes, as the dialog says it: `drag-cards.md · saved layout · files viewed`.
    pub fn goes(&self) -> String {
        let mut goes = vec![self.file_name()];
        goes.extend(self.facts.layout.as_ref().map(|_| "saved layout".to_string()));
        goes.extend(self.facts.looked.as_ref().map(|_| "files viewed".to_string()));
        goes.extend(self.facts.checks.as_ref().map(|_| "checks".to_string()));
        goes.extend(self.facts.kept.as_ref().map(|_| "kept diff".to_string()));
        goes.extend(self.facts.folder.as_ref().map(|_| "task folder".to_string()));
        goes.extend(match self.facts.branches.len() {
            0 => None,
            1 => Some("its branch".to_string()),
            n => Some(format!("its {n} branches")),
        });
        goes.join(" \u{b7} ")
    }

    /// What the status bar says once it is done (David: simply): `drag-cards deleted`.
    pub fn done(&self) -> String {
        let name = self.file_name();
        format!("{} deleted", name.strip_suffix(".md").unwrap_or(&name))
    }

    /// What the status bar says once it is done, and what failed of it: the thing at `stayed`
    /// that would not go to the Trash, and why; or why its branch would not go (`unbranched`).
    /// Its folder staying is said with where it is.
    pub fn said(
        &self,
        stayed: Option<(&Path, String)>,
        unbranched: Option<String>,
        home: Option<&Path>,
    ) -> (String, Option<String>) {
        let failed = match (stayed, unbranched) {
            (Some((path, why)), _) if self.facts.folder.as_deref() == Some(path) => {
                Some(format!("its folder stayed at {}: {why}", crate::paths::tilde(path, home)))
            }
            (Some((path, why)), _) => {
                let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                Some(format!("{name} stayed in .atelier: {why}"))
            }
            (None, Some(why)) => Some(format!("its branch stayed: {why}")),
            (None, None) => None,
        };
        (self.done(), failed)
    }

    /// The task's file, which goes first.
    pub fn file(&self) -> &[PathBuf] {
        &self.trash[..1]
    }

    /// What goes once the task's file has: its layout and what you viewed.
    pub fn rest(&self) -> &[PathBuf] {
        &self.trash[1..]
    }

    /// The task file's name: `export-md.md`.
    pub fn file_name(&self) -> String {
        self.trash[0].file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// A board's deletion, planned: its folder (its tasks' files and `board.yml`) to the Trash first,
/// then each task's state, folder and branch, as a deleted task's (David: everything goes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardPlan {
    pub board: String,
    pub folder: PathBuf,
    pub tasks: Vec<(TaskId, Plan)>,
}

impl BoardPlan {
    /// What goes, as the dialog says it: `the core folder · 12 tasks · their folders · 3 branches`.
    pub fn goes(&self) -> String {
        let mut goes = vec![format!("the {} folder", self.board)];
        if !self.tasks.is_empty() {
            goes.push(crate::words::count(self.tasks.len(), "task"));
        }
        if self.tasks.iter().any(|(_, plan)| plan.facts.folder.is_some()) {
            goes.push("their folders".to_string());
        }
        let branches: usize = self.tasks.iter().map(|(_, plan)| plan.facts.branches.len()).sum();
        match branches {
            0 => {}
            1 => goes.push("1 branch".to_string()),
            n => goes.push(format!("{n} branches")),
        }
        goes.join(" \u{b7} ")
    }

    /// What goes once the board's folder has: every task's state and folder (their files went
    /// with it).
    pub fn rest(&self) -> Vec<PathBuf> {
        self.tasks.iter().flat_map(|(_, plan)| plan.rest().iter().cloned()).collect()
    }

    /// What the status bar says once it is done: `board core deleted`.
    pub fn done(&self) -> String {
        format!("board {} deleted", self.board)
    }
}

/// Plans deleting board `board`, its folder `folder` under the vault, from its tasks' facts.
/// Disk work: off the UI thread.
pub fn board_plan(vault: &Path, work: &Path, board: &str, tasks: &[TaskId]) -> BoardPlan {
    let folder = vault.join("boards").join(board);
    let tasks = tasks
        .iter()
        .map(|task| {
            let file = folder.join(format!("{task}.md"));
            (task.clone(), plan(file, facts(vault, work, board, task)))
        })
        .collect();
    BoardPlan { board: board.to_string(), folder, tasks }
}

/// Deletes `branch` (a task's, `task/<id>`) in each repo of `branches` (their git folders), once
/// its copies' folder has gone: git first forgets the copies whose folder is gone, which still
/// held it. One not there counts as gone. Git: off the UI thread.
pub fn drop_branches(branches: &[PathBuf], branch: &str) -> Result<(), String> {
    for git_dir in branches {
        let repo = |why: String| format!("{}: {why}", git_dir.parent().unwrap_or(git_dir).display());
        crate::git::run(git_dir, &["worktree", "prune"]).map_err(repo)?;
        let named = format!("refs/heads/{branch}");
        if crate::git::run(git_dir, &["show-ref", "--verify", "--quiet", &named]).is_ok() {
            crate::git::run(git_dir, &["branch", "-D", branch]).map_err(repo)?;
        }
    }
    Ok(())
}

/// The agents live in a task, named as the dialog says them, by their harnesses (`claude`,
/// `pi`, as reported; `None` when unsaid): `Claude Code and pi`, `2 Claude Code agents`. `None`
/// with no agent, when deleting asks nothing.
pub fn agents_named(harnesses: &[Option<&str>]) -> Option<String> {
    if harnesses.is_empty() {
        return None;
    }
    // Known harnesses in their own order, then others as they call themselves, then the unsaid.
    let mut kinds: Vec<(Option<&str>, usize)> = Vec::new();
    let known = |name: Option<&str>| name.and_then(Harness::parse);
    let rank = |name: Option<&str>| match (name, known(name)) {
        (_, Some(harness)) => Harness::ALL.iter().position(|h| *h == harness).unwrap_or(0),
        (Some(_), None) => Harness::ALL.len(),
        (None, None) => Harness::ALL.len() + 1,
    };
    for name in harnesses {
        match kinds.iter_mut().find(|(kind, _)| kind == name) {
            Some((_, count)) => *count += 1,
            None => kinds.push((*name, 1)),
        }
    }
    kinds.sort_by_key(|(name, _)| rank(*name));
    let words: Vec<String> = kinds
        .iter()
        .map(|(name, count)| {
            let title = known(*name).map_or_else(|| name.map(String::from), |harness| Some(harness.title().into()));
            match (title, count) {
                (Some(title), 1) => title,
                (None, 1) => "an agent".into(),
                (Some(title), n) => format!("{n} {title} agents"),
                (None, n) => format!("{n} agents"),
            }
        })
        .collect();
    let named = match words.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => return None,
    };
    let one = harnesses.len() == 1;
    Some(format!("{named} {}", if one { "is" } else { "are" }))
}

/// Why a file could not go to the Trash, in a few words: `permission denied`.
pub fn why(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".into(),
        _ => error.to_string(),
    }
}

/// A file that would not go to the Trash, and why.
#[derive(Debug)]
pub struct Failed {
    pub path: PathBuf,
    pub error: io::Error,
}

/// Sends `paths` to the Trash with `trash`, in order, stopping at the first that will not go. A
/// file already gone counts as gone. The task's file goes alone first (`Plan::file`): once it
/// has, its space is let go, and then the rest (`Plan::rest`), so the space cannot save its
/// layout again behind the Trash's back.
pub fn run(paths: &[PathBuf], trash: impl Fn(&Path) -> io::Result<()>) -> Result<(), Failed> {
    for path in paths {
        match trash(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(Failed { path: path.clone(), error });
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_board_s_deletion_says_what_goes_and_sends_its_folder_first() {
        let task = |id: &str| TaskId::parse(id).unwrap();
        let with = |id: &str, folder: bool, branches: usize| {
            let facts = Facts {
                layout: Some(PathBuf::from(format!("/v/.atelier/spaces/{id}.json"))),
                folder: folder.then(|| PathBuf::from(format!("/w/core/{id}"))),
                branches: vec![PathBuf::from("/c/.git"); branches],
                ..Facts::default()
            };
            (task(id), plan(PathBuf::from(format!("/v/boards/core/{id}.md")), facts))
        };
        let board = BoardPlan {
            board: "core".into(),
            folder: "/v/boards/core".into(),
            tasks: vec![with("a", true, 1), with("b", true, 2), with("c", false, 0)],
        };
        assert_eq!(board.goes(), "the core folder \u{b7} 3 tasks \u{b7} their folders \u{b7} 3 branches");
        assert_eq!(board.done(), "board core deleted");
        let rest = board.rest();
        assert!(
            !rest.iter().any(|path| path.extension().is_some_and(|ext| ext == "md")),
            "the files went with the folder"
        );
        assert!(
            rest.contains(&PathBuf::from("/w/core/a")) && rest.contains(&PathBuf::from("/v/.atelier/spaces/c.json"))
        );
        let empty = BoardPlan { board: "web".into(), folder: "/v/boards/web".into(), tasks: Vec::new() };
        assert_eq!(empty.goes(), "the web folder");
    }

    use super::*;
    use std::cell::RefCell;

    fn task() -> TaskId {
        TaskId::parse("drag-cards").unwrap()
    }

    fn file() -> PathBuf {
        PathBuf::from("/v/boards/b/drag-cards.md")
    }

    #[test]
    fn the_file_goes_first_then_what_else_there_is_and_its_branch() {
        let none = plan(file(), Facts::default());
        assert_eq!(none.trash, [file()]);
        assert_eq!(none.goes(), "drag-cards.md");
        let all = Facts {
            layout: Some("/v/.atelier/spaces/drag-cards.json".into()),
            looked: Some("/v/.atelier/looked/drag-cards.json".into()),
            checks: Some("/v/.atelier/checks/drag-cards.json".into()),
            kept: Some("/v/.atelier/kept/drag-cards.json".into()),
            folder: Some("/v/work/b/drag-cards".into()),
            branches: vec!["/code/api/.git".into()],
        };
        let plan = plan(file(), all.clone());
        let rest = [
            all.layout.clone().unwrap(),
            all.looked.clone().unwrap(),
            all.checks.clone().unwrap(),
            all.kept.clone().unwrap(),
            all.folder.clone().unwrap(),
        ];
        assert_eq!(plan.trash, [vec![file()], rest.to_vec()].concat(), "its folder too, last (David)");
        assert_eq!(
            plan.goes(),
            "drag-cards.md \u{b7} saved layout \u{b7} files viewed \u{b7} checks \u{b7} kept diff \u{b7} task folder \u{b7} its branch",
            "everything goes (David)"
        );
        let two = Facts { branches: vec!["/code/api/.git".into(), "/code/web/.git".into()], ..all };
        assert!(super::plan(file(), two).goes().ends_with("task folder \u{b7} its 2 branches"));
        assert_eq!(plan.file_name(), "drag-cards.md");
    }

    #[test]
    fn done_is_said_in_two_words() {
        let all =
            Facts { folder: Some("/v/work/b/drag-cards".into()), branches: vec!["/c/.git".into()], ..Facts::default() };
        assert_eq!(plan(file(), all).done(), "drag-cards deleted");
        assert_eq!(plan(file(), Facts::default()).done(), "drag-cards deleted");
    }

    #[test]
    fn what_would_not_go_is_said_where_it_stayed() {
        let home = Path::new("/Users/me");
        let folder = PathBuf::from("/Users/me/vault/work/b/drag-cards");
        let layout = PathBuf::from("/Users/me/vault/.atelier/spaces/drag-cards.json");
        let facts = Facts {
            folder: Some(folder.clone()),
            layout: Some(layout.clone()),
            branches: vec!["/c/.git".into()],
            ..Facts::default()
        };
        let plan = plan(file(), facts);
        assert_eq!(plan.said(None, None, Some(home)), ("drag-cards deleted".into(), None));
        assert_eq!(
            plan.said(Some((&folder, "in use".into())), None, Some(home)),
            ("drag-cards deleted".into(), Some("its folder stayed at ~/vault/work/b/drag-cards: in use".into()))
        );
        assert_eq!(
            plan.said(Some((&layout, "permission denied".into())), None, Some(home)),
            ("drag-cards deleted".into(), Some("drag-cards.json stayed in .atelier: permission denied".into()))
        );
        assert_eq!(
            plan.said(None, Some("api: not a git repository".into()), Some(home)),
            ("drag-cards deleted".into(), Some("its branch stayed: api: not a git repository".into()))
        );
    }

    #[test]
    fn agents_are_named_by_harness_and_counted() {
        assert_eq!(agents_named(&[]), None, "no agent: nothing to ask");
        assert_eq!(agents_named(&[Some("claude")]).as_deref(), Some("Claude Code is"));
        assert_eq!(agents_named(&[Some("claude"), Some("pi")]).as_deref(), Some("Claude Code and pi are"));
        assert_eq!(agents_named(&[Some("claude"), Some("claude")]).as_deref(), Some("2 Claude Code agents are"));
        assert_eq!(
            agents_named(&[Some("codex"), Some("claude"), Some("pi"), Some("claude")]).as_deref(),
            Some("2 Claude Code agents, pi and Codex are"),
            "in the harnesses' order"
        );
        assert_eq!(agents_named(&[None, Some("aider")]).as_deref(), Some("aider and an agent are"), "the unsaid last");
        assert_eq!(agents_named(&[None, None]).as_deref(), Some("2 agents are"));
    }

    #[test]
    fn why_is_said_in_a_few_words() {
        assert_eq!(why(&io::Error::from(io::ErrorKind::PermissionDenied)), "permission denied");
        assert_eq!(why(&io::Error::other("the disk is full")), "the disk is full");
    }

    #[test]
    fn the_trash_is_called_in_order_and_stops_at_the_first_refusal() {
        let all = Facts { layout: Some("/v/.atelier/spaces/drag-cards.json".into()), ..Facts::default() };
        let plan = plan(file(), all);
        let called = RefCell::new(Vec::new());
        let fine = |path: &Path| {
            called.borrow_mut().push(path.to_path_buf());
            Ok(())
        };
        assert!(run(plan.file(), fine).is_ok() && run(plan.rest(), fine).is_ok());
        assert_eq!(*called.borrow(), plan.trash, "the file, then the rest");
        assert_eq!(plan.file(), [file()]);
        // One will not go: those after it are not tried.
        called.borrow_mut().clear();
        let refused = run(&plan.trash, |path| {
            called.borrow_mut().push(path.to_path_buf());
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        })
        .unwrap_err();
        assert_eq!((refused.path.clone(), called.borrow().len()), (file(), 1));
        // Gone already counts as gone.
        assert!(run(&plan.trash, |_| Err(io::Error::from(io::ErrorKind::NotFound))).is_ok());
    }

    #[test]
    fn facts_are_what_the_disk_holds() {
        let root = std::env::temp_dir().join(format!("atl-delete-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (vault, work) = (root.join("vault"), root.join("work"));
        std::fs::create_dir_all(&vault).unwrap();
        assert_eq!(facts(&vault, &work, "b", &task()), Facts::default(), "nothing beside its file");
        let layout = crate::space_file::path(&vault, &task());
        let looked = crate::looked::path(&vault, &task());
        let checks = crate::checks::path(&vault, &task());
        let kept = crate::kept::path(&vault, &task());
        for file in [&layout, &looked, &checks, &kept] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "{}").unwrap();
        }
        let folder = work.join("b/drag-cards");
        std::fs::create_dir_all(folder.join("api")).unwrap();
        std::fs::write(folder.join("api/.git"), "gitdir: /clones/api/.git/worktrees/drag-cards\n").unwrap();
        std::fs::create_dir_all(folder.join("notes")).unwrap();
        let found = facts(&vault, &work, "b", &task());
        let facts = Facts {
            layout: Some(layout),
            looked: Some(looked),
            checks: Some(checks),
            kept: Some(kept),
            folder: Some(folder),
            branches: vec![],
        };
        assert_eq!(found, facts, "a folder that is no repo's copy has no branch to delete");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
