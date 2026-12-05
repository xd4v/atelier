//! Deleting a task (decisions.md §6 Board, `docs/plans/task-menu.md`): what goes to the Trash,
//! what stays, whether to ask first, and how each is said. Pure, but for `facts`, which looks at
//! the disk, and `run`, which is given the Trash to call.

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
    /// Its task folder, if there is one, and how many worktrees are in it.
    pub folder: Option<PathBuf>,
    pub worktrees: usize,
}

/// Looks at what a task has on disk beside its file: its layout, what you viewed in its diff, its
/// folder under `work`
/// and the worktrees in it. Disk work: off the UI thread.
pub fn facts(vault: &Path, work: &Path, board: &str, task: &TaskId) -> Facts {
    let there = |path: PathBuf| path.is_file().then_some(path);
    let folder = work.join(board).join(task.as_str());
    // A worktree is a folder whose `.git` is a file naming its clone.
    let worktrees = std::fs::read_dir(&folder)
        .map(|entries| entries.flatten().filter(|entry| entry.path().join(".git").is_file()).count())
        .unwrap_or(0);
    Facts {
        layout: there(crate::space_file::path(vault, task)),
        looked: there(crate::looked::path(vault, task)),
        checks: there(crate::checks::path(vault, task)),
        folder: folder.is_dir().then_some(folder),
        worktrees,
    }
}

/// A task's deletion, planned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// To the Trash, in order: the task's file first, then its layout and what you viewed.
    pub trash: Vec<PathBuf>,
    pub facts: Facts,
}

/// Plans deleting the task whose file is `file`, from what is on disk.
pub fn plan(file: PathBuf, facts: Facts) -> Plan {
    let mut trash = vec![file];
    trash.extend(facts.layout.iter().chain(&facts.looked).chain(&facts.checks).cloned());
    Plan { trash, facts }
}

impl Plan {
    /// What goes, as the dialog says it: `drag-cards.md · saved layout · files viewed`.
    pub fn goes(&self) -> String {
        let mut goes = vec![self.file_name()];
        goes.extend(self.facts.layout.as_ref().map(|_| "saved layout".to_string()));
        goes.extend(self.facts.looked.as_ref().map(|_| "files viewed".to_string()));
        goes.extend(self.facts.checks.as_ref().map(|_| "checks".to_string()));
        goes.join(" \u{b7} ")
    }

    /// What stays, as the dialog says it: `task folder · worktree · its branch`; `None` when there
    /// is nothing.
    pub fn stays(&self) -> Option<String> {
        self.facts.folder.as_ref()?;
        let stays = match self.facts.worktrees {
            0 => vec!["task folder".to_string()],
            1 => vec!["task folder".into(), "worktree".into(), "its branch".into()],
            n => vec!["task folder".into(), format!("{n} worktrees"), "their branches".into()],
        };
        Some(stays.join(" \u{b7} "))
    }

    /// What the status bar says once it is done: `export-md.md is in the Trash · its folder stays
    /// at ~/atelier-vault/work/b/export-md`.
    pub fn done(&self, home: Option<&Path>) -> String {
        let gone = format!("{} is in the Trash", self.file_name());
        match &self.facts.folder {
            Some(folder) => format!("{gone} \u{b7} its folder stays at {}", crate::paths::tilde(folder, home)),
            None => gone,
        }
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
    use super::*;
    use std::cell::RefCell;

    fn task() -> TaskId {
        TaskId::parse("drag-cards").unwrap()
    }

    fn file() -> PathBuf {
        PathBuf::from("/v/boards/b/drag-cards.md")
    }

    #[test]
    fn the_file_goes_first_then_what_else_there_is() {
        let none = plan(file(), Facts::default());
        assert_eq!(none.trash, [file()]);
        assert_eq!((none.goes(), none.stays()), ("drag-cards.md".into(), None));
        let all = Facts {
            layout: Some("/v/.atelier/spaces/drag-cards.json".into()),
            looked: Some("/v/.atelier/looked/drag-cards.json".into()),
            checks: Some("/v/.atelier/checks/drag-cards.json".into()),
            folder: Some("/v/work/b/drag-cards".into()),
            worktrees: 1,
        };
        let plan = plan(file(), all.clone());
        let rest = [all.layout.clone().unwrap(), all.looked.clone().unwrap(), all.checks.clone().unwrap()];
        assert_eq!(plan.trash, [vec![file()], rest.to_vec()].concat());
        assert_eq!(plan.goes(), "drag-cards.md \u{b7} saved layout \u{b7} files viewed \u{b7} checks");
        assert_eq!(plan.stays().as_deref(), Some("task folder \u{b7} worktree \u{b7} its branch"));
        assert_eq!(plan.file_name(), "drag-cards.md");
    }

    #[test]
    fn what_stays_is_counted() {
        let facts = |worktrees| Facts { folder: Some("/v/work/b/t".into()), worktrees, ..Facts::default() };
        assert_eq!(plan(file(), facts(0)).stays().as_deref(), Some("task folder"));
        assert_eq!(
            plan(file(), facts(2)).stays().as_deref(),
            Some("task folder \u{b7} 2 worktrees \u{b7} their branches")
        );
    }

    #[test]
    fn done_says_where_the_folder_stays() {
        let home = Path::new("/Users/me");
        let kept = Facts { folder: Some("/Users/me/vault/work/b/drag-cards".into()), ..Facts::default() };
        assert_eq!(
            plan(file(), kept).done(Some(home)),
            "drag-cards.md is in the Trash \u{b7} its folder stays at ~/vault/work/b/drag-cards"
        );
        assert_eq!(plan(file(), Facts::default()).done(Some(home)), "drag-cards.md is in the Trash");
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
        for file in [&layout, &looked, &checks] {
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
            folder: Some(folder),
            worktrees: 1,
        };
        assert_eq!(found, facts);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
