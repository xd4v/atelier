//! Task folders and worktrees against throwaway repos: Atelier only ever adds to a clone.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use atelier_core::task::TaskId;
use atelier_core::task_folder::{
    self, Clones, check_work_root, clone_into, clone_url, link, load_clones, plan, prepare, save_clones, work_root,
};
use common::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A clone of `url` with one commit on `main` and a file in its working tree.
fn clone(root: &Path, name: &str, url: &str) -> PathBuf {
    let dir = root.join("src").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    std::fs::write(dir.join("README"), format!("{name}\n")).unwrap();
    git(&dir, &["add", "README"]);
    git(&dir, &["commit", "-q", "-m", "first"]);
    git(&dir, &["remote", "add", "origin", url]);
    dir
}

/// What must never change in a clone: its branch, its commit, its working tree.
fn state(clone: &Path) -> (String, String, String, String) {
    (
        git(clone, &["rev-parse", "--abbrev-ref", "HEAD"]),
        git(clone, &["rev-parse", "HEAD"]),
        git(clone, &["status", "--porcelain"]),
        std::fs::read_to_string(clone.join("README")).unwrap(),
    )
}

fn task() -> TaskId {
    TaskId::parse("fix-auth").unwrap()
}

#[test]
fn no_repo_is_a_folder_that_ignores_itself() {
    let dir = TempDir::new();
    let work = dir.0.join("work");
    let plan = plan(&work, "core", &task(), &[], &Clones::new());
    assert_eq!(prepare(&work, &plan), task_folder::Prepared::default());
    assert!(plan.dir.is_dir());
    assert_eq!(std::fs::read_to_string(work.join(".gitignore")).unwrap(), "*\n");
}

#[test]
fn one_repo_gets_a_worktree_on_the_task_branch_and_the_clone_is_untouched() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let before = state(&api);
    let work = dir.0.join("work");
    let clones = Clones::from([("github.com/org/api".to_string(), api.clone())]);
    let plan = plan(&work, "core", &task(), &["github.com/org/api"], &clones);
    let prepared = prepare(&work, &plan);
    assert_eq!(prepared.errors, Vec::<String>::new());
    let worktree = plan.dir.join("api");
    assert_eq!(prepared.added, std::slice::from_ref(&worktree));
    assert_eq!(plan.open_in, worktree);
    assert_eq!(git(&worktree, &["rev-parse", "--abbrev-ref", "HEAD"]), "task/fix-auth");
    assert_eq!(git(&worktree, &["rev-parse", "HEAD"]), before.1, "starts where the clone's main is");
    assert_eq!(state(&api), before, "the clone's branch, commit and files are as they were");

    let again = prepare(&work, &plan);
    assert_eq!(again, task_folder::Prepared::default(), "opening again changes nothing");
    assert_eq!(state(&api), before);
}

#[test]
fn a_task_made_again_after_its_folder_went_to_the_trash_gets_its_worktree_back() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let work = dir.0.join("work");
    let clones = Clones::from([("github.com/org/api".to_string(), api.clone())]);
    let plan = plan(&work, "core", &task(), &["github.com/org/api"], &clones);
    assert_eq!(prepare(&work, &plan).errors, Vec::<String>::new());
    let worktree = plan.dir.join("api");
    std::fs::write(worktree.join("done"), "work\n").unwrap();
    git(&worktree, &["add", "done"]);
    git(&worktree, &["commit", "-q", "-m", "work"]);
    // Deleted: its folder to the Trash, its branch kept in the clone.
    std::fs::rename(&plan.dir, dir.0.join("trashed")).unwrap();
    let again = prepare(&work, &plan);
    assert_eq!(again.errors, Vec::<String>::new(), "git forgets the copy whose folder is gone");
    assert_eq!(again.added, std::slice::from_ref(&worktree));
    assert!(worktree.join("done").exists(), "on its branch, its work there");
}

#[test]
fn clones_in_the_home_folder_are_found_by_their_origin() {
    let dir = TempDir::new();
    let home = dir.0.join("src");
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    // Two of one repo: the one named after it; a worktree is not a clone.
    let web = clone(&dir.0, "web", "https://github.com/org/web.git");
    clone(&dir.0, "old-web", "https://github.com/org/web.git");
    git(&api, &["worktree", "add", "-q", home.join("api-fix").to_str().unwrap()]);
    // No origin, no git, hidden, or a folder macOS asks before reading: not looked in.
    clone(&dir.0, "notes", "/tmp/somewhere");
    git(&home.join("notes"), &["remote", "remove", "origin"]);
    std::fs::create_dir_all(home.join("plain")).unwrap();
    clone(&dir.0, ".hidden", "https://github.com/org/hidden.git");
    clone(&dir.0, "Documents", "https://github.com/org/private.git");
    assert_eq!(
        task_folder::found_clones(&home),
        Clones::from([("github.com/org/api".to_string(), api), ("github.com/org/web".to_string(), web)])
    );
}

#[test]
fn a_clone_found_is_known_from_then_on_and_one_linked_kept_while_there() {
    let dir = TempDir::new();
    let home = dir.0.join("src");
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let web = clone(&dir.0, "web", "https://github.com/org/web.git");
    let path = dir.0.join("repos.json");
    let linked = dir.0.join("elsewhere/api");
    std::fs::create_dir_all(&linked).unwrap();
    let gone = dir.0.join("gone/web");
    save_clones(
        &path,
        &Clones::from([("github.com/org/api".into(), linked.clone()), ("github.com/org/web".into(), gone)]),
    )
    .unwrap();
    let known = task_folder::known_clones(&path, Some(&home)).unwrap();
    let expected = Clones::from([("github.com/org/api".to_string(), linked), ("github.com/org/web".to_string(), web)]);
    assert_eq!(known, expected, "yours kept; one whose folder went, found again");
    assert_eq!(load_clones(&path).unwrap(), expected, "remembered");
    assert_eq!(task_folder::known_clones(&path, None).unwrap(), expected, "no home: what is remembered");
    let _ = api;
}

#[test]
fn a_task_s_repo_not_linked_is_found_in_the_home_folder() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let vault = dir.0.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let machine = atelier_core::machine::Machine {
        work: dir.0.join("work"),
        clones: dir.0.join("repos.json"),
        hooks_shell: vec!["/bin/sh".into(), "-c".into()],
        hook_defaults: dir.0.join("hooks.yml"),
        found_in: Some(dir.0.join("src")),
    };
    let repos = ["github.com/org/api".to_string()];
    let (plan, folder, _) = task_folder::make(&vault, &machine, "core", &task(), &repos);
    assert_eq!(folder.missing, Vec::<String>::new(), "not to link: found");
    assert_eq!(folder.added, [plan.dir.join("api")]);
    assert_eq!(load_clones(&machine.clones).unwrap(), Clones::from([("github.com/org/api".to_string(), api)]));
}

#[test]
fn making_a_task_s_folder_says_the_copies_it_just_made_and_only_then() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let vault = dir.0.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let machine = atelier_core::machine::Machine {
        work: dir.0.join("work"),
        clones: dir.0.join("repos.json"),
        hooks_shell: vec!["/bin/sh".into(), "-c".into()],
        hook_defaults: dir.0.join("hooks.yml"),
        found_in: None,
    };
    save_clones(&machine.clones, &Clones::from([("github.com/org/api".to_string(), api)])).unwrap();
    let repos = ["github.com/org/api".to_string()];
    let (plan, folder, _) = task_folder::make(&vault, &machine, "core", &task(), &repos);
    assert_eq!(folder.added, [plan.dir.join("api")], "made now: its setup runs");
    let (_, again, _) = task_folder::make(&vault, &machine, "core", &task(), &repos);
    assert_eq!(again.added, Vec::<PathBuf>::new(), "there already: nothing to set up");
}

#[test]
fn deleting_a_task_deletes_its_branch_once_its_folder_has_gone() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let before = state(&api);
    let work = dir.0.join("work");
    let clones = Clones::from([("github.com/org/api".to_string(), api.clone())]);
    let plan = plan(&work, "core", &task(), &["github.com/org/api"], &clones);
    assert_eq!(prepare(&work, &plan).errors, Vec::<String>::new());
    let vault = dir.0.join("vault");
    let facts = atelier_core::delete::facts(&vault, &work, "core", &task());
    let common = std::fs::canonicalize(api.join(".git")).unwrap();
    assert_eq!(facts.branches, [common], "where its branch lives");
    // Its folder to the Trash, then its branch.
    std::fs::rename(&plan.dir, dir.0.join("trashed")).unwrap();
    atelier_core::delete::drop_branches(&facts.branches, &task().branch()).unwrap();
    let branches = git(&api, &["branch", "--list", "task/*"]);
    assert_eq!(branches, "", "task/fix-auth gone");
    assert_eq!(state(&api), before, "the clone's own branch and files as they were");
    atelier_core::delete::drop_branches(&facts.branches, &task().branch()).unwrap();
}

#[test]
fn several_repos_get_one_worktree_each() {
    let dir = TempDir::new();
    let (api, web) =
        (clone(&dir.0, "api", "https://github.com/org/api"), clone(&dir.0, "web", "https://github.com/org/web.git"));
    let (api_before, web_before) = (state(&api), state(&web));
    let work = dir.0.join("work");
    let clones = Clones::from([
        ("github.com/org/api".to_string(), api.clone()),
        ("github.com/org/web".to_string(), web.clone()),
    ]);
    let plan = plan(&work, "core", &task(), &["github.com/org/api", "github.com/org/web"], &clones);
    let prepared = prepare(&work, &plan);
    assert_eq!(prepared.errors, Vec::<String>::new());
    assert_eq!(prepared.added.len(), 2);
    assert_eq!(plan.open_in, plan.dir, "several repos: the task folder");
    for name in ["api", "web"] {
        assert_eq!(git(&plan.dir.join(name), &["rev-parse", "--abbrev-ref", "HEAD"]), "task/fix-auth");
    }
    assert_eq!((state(&api), state(&web)), (api_before, web_before));
}

#[test]
fn a_branch_already_there_is_checked_out_as_it_is() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "github.com/org/api");
    git(&api, &["branch", "task/fix-auth"]);
    git(&api, &["checkout", "-q", "task/fix-auth"]);
    std::fs::write(api.join("NOTES"), "mine\n").unwrap();
    git(&api, &["add", "NOTES"]);
    git(&api, &["commit", "-q", "-m", "work in progress"]);
    let tip = git(&api, &["rev-parse", "HEAD"]);
    git(&api, &["checkout", "-q", "main"]);
    let before = state(&api);
    let work = dir.0.join("work");
    let plan = plan(
        &work,
        "core",
        &task(),
        &["github.com/org/api"],
        &Clones::from([("github.com/org/api".to_string(), api.clone())]),
    );
    assert_eq!(prepare(&work, &plan).errors, Vec::<String>::new());
    assert_eq!(git(&plan.dir.join("api"), &["rev-parse", "HEAD"]), tip, "its own commits, not main's");
    assert_eq!(state(&api), before);
}

#[test]
fn something_else_in_a_worktree_s_place_is_said_and_left_alone() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "github.com/org/api");
    let work = dir.0.join("work");
    let plan = plan(
        &work,
        "core",
        &task(),
        &["github.com/org/api"],
        &Clones::from([("github.com/org/api".to_string(), api.clone())]),
    );
    std::fs::create_dir_all(plan.dir.join("api")).unwrap();
    std::fs::write(plan.dir.join("api/mine.txt"), "not a worktree\n").unwrap();
    let prepared = prepare(&work, &plan);
    assert!(prepared.added.is_empty());
    assert_eq!(prepared.errors.len(), 1, "{:?}", prepared.errors);
    assert_eq!(std::fs::read_to_string(plan.dir.join("api/mine.txt")).unwrap(), "not a worktree\n");
}

#[test]
fn a_work_folder_inside_another_repository_is_refused() {
    let dir = TempDir::new();
    let code = clone(&dir.0, "atelier", "github.com/me/atelier");
    let error = check_work_root(&code.join("work"), &dir.0.join("vault")).unwrap_err();
    assert!(error.contains(&code.canonicalize().unwrap().display().to_string()), "{error}");
    let vault = dir.0.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    git(&vault, &["init", "-q"]);
    assert_eq!(check_work_root(&vault.join("work"), &vault), Ok(()), "inside the vault: it ignores itself");
    assert_eq!(check_work_root(&dir.0.join("elsewhere/work"), &vault), Ok(()));
}

#[test]
fn the_work_folder_is_the_vault_s_unless_set() {
    let (vault, home) = (Path::new("/v"), Some(Path::new("/Users/me")));
    assert_eq!(work_root(vault, None, home), PathBuf::from("/v/work"));
    assert_eq!(work_root(vault, Some(""), home), PathBuf::from("/v/work"));
    assert_eq!(work_root(vault, Some("~/atelier-work"), home), PathBuf::from("/Users/me/atelier-work"));
    assert_eq!(work_root(vault, Some("/w"), home), PathBuf::from("/w"));
}

#[test]
fn the_clones_this_machine_knows_are_kept() {
    let dir = TempDir::new();
    let path = dir.0.join("repos.json");
    assert_eq!(load_clones(&path).unwrap(), Clones::new());
    let clones = Clones::from([("github.com/org/api".to_string(), PathBuf::from("/src/api"))]);
    save_clones(&path, &clones).unwrap();
    assert_eq!(load_clones(&path).unwrap(), clones);
}

#[test]
fn a_folder_is_linked_only_if_it_is_that_repo() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let path = dir.0.join("repos.json");
    let error = link(&path, "github.com/org/web", &api).unwrap_err();
    assert!(error.contains("github.com/org/api"), "says what it is instead: {error}");
    assert_eq!(load_clones(&path).unwrap(), Clones::new(), "nothing remembered");
    link(&path, "github.com/org/api", &api).unwrap();
    assert_eq!(load_clones(&path).unwrap()["github.com/org/api"], api);
    assert!(link(&path, "github.com/org/api", &dir.0.join("nowhere")).is_err(), "not a clone at all");
}

#[test]
fn a_repo_is_cloned_into_the_folder_chosen() {
    let dir = TempDir::new();
    let origin = clone(&dir.0, "origin-api", "github.com/org/api");
    let parent = dir.0.join("code");
    std::fs::create_dir_all(&parent).unwrap();
    let cloned = clone_into(&origin.to_string_lossy(), &parent).unwrap();
    assert_eq!(cloned, parent.join("origin-api"));
    assert_eq!(std::fs::read_to_string(cloned.join("README")).unwrap(), "origin-api\n");
    assert!(clone_into(&origin.to_string_lossy(), &parent).is_err(), "never over a folder already there");
}

#[test]
fn a_repo_is_cloned_from_its_url_as_written_or_over_https() {
    assert_eq!(clone_url("github.com/org/api"), "https://github.com/org/api.git");
    assert_eq!(clone_url("git@github.com:org/api.git"), "git@github.com:org/api.git");
    assert_eq!(clone_url("https://github.com/org/api"), "https://github.com/org/api");
}

#[test]
fn a_new_branch_starts_at_the_default_branch_not_at_what_the_clone_has_checked_out() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "github.com/org/api");
    let main = git(&api, &["rev-parse", "HEAD"]);
    git(&api, &["checkout", "-q", "-b", "my-feature"]);
    std::fs::write(api.join("FEATURE"), "half done\n").unwrap();
    git(&api, &["add", "FEATURE"]);
    git(&api, &["commit", "-q", "-m", "half done"]);
    let before = state(&api);
    let work = dir.0.join("work");
    let plan = plan(
        &work,
        "core",
        &task(),
        &["github.com/org/api"],
        &Clones::from([("github.com/org/api".to_string(), api.clone())]),
    );
    assert_eq!(prepare(&work, &plan).errors, Vec::<String>::new());
    assert_eq!(git(&plan.dir.join("api"), &["rev-parse", "HEAD"]), main, "from main, not from my-feature");
    assert_eq!(state(&api), before, "still on my-feature, as it was");
}

#[test]
fn the_remote_s_default_branch_comes_first() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "github.com/org/api");
    git(&api, &["checkout", "-q", "-b", "trunk"]);
    std::fs::write(api.join("TRUNK"), "the real default\n").unwrap();
    git(&api, &["add", "TRUNK"]);
    git(&api, &["commit", "-q", "-m", "trunk"]);
    let trunk = git(&api, &["rev-parse", "HEAD"]);
    git(&api, &["update-ref", "refs/remotes/origin/trunk", &trunk]);
    git(&api, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk"]);
    git(&api, &["checkout", "-q", "main"]);
    let work = dir.0.join("work");
    let plan = plan(
        &work,
        "core",
        &task(),
        &["github.com/org/api"],
        &Clones::from([("github.com/org/api".to_string(), api.clone())]),
    );
    assert_eq!(prepare(&work, &plan).errors, Vec::<String>::new());
    assert_eq!(git(&plan.dir.join("api"), &["rev-parse", "HEAD"]), trunk, "origin/HEAD says trunk");
}

#[test]
fn a_repo_that_looks_like_an_option_is_never_one() {
    let dir = TempDir::new();
    let marker = dir.0.join("ran");
    let evil = format!("--upload-pack=touch {}", marker.display());
    assert!(clone_into(&evil, &dir.0).is_err());
    assert!(!marker.exists(), "nothing ran");
}

#[test]
fn a_folder_on_this_mac_is_linked_as_the_repo_its_origin_names() {
    let dir = TempDir::new();
    let clones = dir.0.join("repos.json");
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    assert_eq!(atelier_core::task_folder::link_folder(&clones, &api).as_deref(), Ok("github.com/org/api"));
    assert_eq!(load_clones(&clones).unwrap().get("github.com/org/api"), Some(&api), "known to this Mac from now");
    let plain = dir.0.join("notes");
    std::fs::create_dir_all(&plain).unwrap();
    git(&plain, &["init", "-q"]);
    let said = atelier_core::task_folder::link_folder(&clones, &plain).unwrap_err();
    assert!(said.contains("no remote"), "{said}");
    let odd = clone(&dir.0, "odd", "/somewhere/on/disk");
    let said = atelier_core::task_folder::link_folder(&clones, &odd).unwrap_err();
    assert!(said.contains("/somewhere/on/disk"), "an origin that is no address, said: {said}");
}

#[test]
fn a_board_renamed_takes_its_tasks_copies_along_and_git_follows_them() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let work = dir.0.join("work");
    let clones = Clones::from([("github.com/org/api".to_string(), api.clone())]);
    let plan = plan(&work, "core", &task(), &["github.com/org/api"], &clones);
    assert_eq!(prepare(&work, &plan).errors, Vec::<String>::new());
    task_folder::move_board(&work, "core", "engine").unwrap();
    let moved = work.join("engine").join(task().as_str()).join("api");
    assert!(!work.join("core").exists() && moved.is_dir());
    assert_eq!(git(&moved, &["rev-parse", "--abbrev-ref", "HEAD"]), "task/fix-auth", "a copy git still knows");
    let listed = git(&api, &["worktree", "list", "--porcelain"]);
    let moved = moved.canonicalize().unwrap();
    assert!(listed.contains(moved.to_str().unwrap()), "the clone knows where it went: {listed}");
    // Opening the task again, under its new board, finds its copy: nothing to make.
    let again = task_folder::plan(&work, "engine", &task(), &["github.com/org/api"], &clones);
    assert_eq!(prepare(&work, &again).errors, Vec::<String>::new());
    // No copies: nothing to move; a folder already there: left alone, and said.
    task_folder::move_board(&work, "nothing", "else").unwrap();
    std::fs::create_dir_all(work.join("taken")).unwrap();
    assert!(task_folder::move_board(&work, "engine", "taken").is_err());
    assert!(work.join("engine").is_dir());
}

#[test]
fn a_task_moved_to_another_board_takes_its_copies_and_leaves_a_way_to_them() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let work = dir.0.join("work");
    let clones = Clones::from([("github.com/org/api".to_string(), api.clone())]);
    let plan = plan(&work, "core", &task(), &["github.com/org/api"], &clones);
    assert_eq!(prepare(&work, &plan).errors, Vec::<String>::new());
    std::fs::write(plan.dir.join("api/notes.txt"), "not committed\n").unwrap();

    assert_eq!(task_folder::move_task(&work, "core", "web", &task()), Ok(true));
    let moved = work.join("web/fix-auth/api");
    assert_eq!(git(&moved, &["rev-parse", "--abbrev-ref", "HEAD"]), "task/fix-auth", "a copy git still knows");
    assert_eq!(std::fs::read_to_string(moved.join("notes.txt")).unwrap(), "not committed\n", "work kept");
    let listed = git(&api, &["worktree", "list", "--porcelain"]);
    assert!(listed.contains(moved.canonicalize().unwrap().to_str().unwrap()), "the clone knows: {listed}");
    // What still runs there (an agent, a shell) finds its folder by the old path.
    let old = work.join("core/fix-auth");
    assert!(old.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_to_string(old.join("api/notes.txt")).unwrap(), "not committed\n");
    // Opening it on its new board finds its copy: nothing to make.
    let again = task_folder::plan(&work, "web", &task(), &["github.com/org/api"], &clones);
    assert_eq!(prepare(&work, &again), task_folder::Prepared::default());

    // Moved again, back: the link left there is no folder in its way.
    assert_eq!(task_folder::move_task(&work, "web", "core", &task()), Ok(true));
    assert!(work.join("core/fix-auth/api").is_dir() && !old.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(git(&work.join("core/fix-auth/api"), &["rev-parse", "--abbrev-ref", "HEAD"]), "task/fix-auth");
    // Moved already (by another way in), or never made: nothing to do.
    assert_eq!(task_folder::move_task(&work, "web", "core", &task()), Ok(false));
    assert_eq!(task_folder::move_task(&work, "nowhere", "core", &TaskId::parse("other").unwrap()), Ok(false));
    // A folder of its own name already there is left alone, and said.
    std::fs::create_dir_all(work.join("taken/fix-auth")).unwrap();
    assert!(task_folder::move_task(&work, "core", "taken", &task()).is_err());
    assert!(work.join("core/fix-auth/api").is_dir());
}

#[test]
fn a_task_whose_file_moved_by_hand_finds_its_copies_on_its_new_board() {
    let dir = TempDir::new();
    let api = clone(&dir.0, "api", "git@github.com:org/api.git");
    let vault = dir.0.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let machine = atelier_core::machine::Machine {
        work: dir.0.join("work"),
        clones: dir.0.join("repos.json"),
        hooks_shell: vec!["/bin/sh".into(), "-c".into()],
        hook_defaults: dir.0.join("hooks.yml"),
        found_in: None,
    };
    save_clones(&machine.clones, &Clones::from([("github.com/org/api".to_string(), api.clone())])).unwrap();
    let repos = ["github.com/org/api".to_string()];
    let (_, made, _) = task_folder::make(&vault, &machine, "core", &task(), &repos);
    assert_eq!(made.errors, Vec::<String>::new());
    // Another task of the same name elsewhere, on no branch of this one's: not taken.
    let other = machine.work.join("ideas/fix-auth");
    std::fs::create_dir_all(&other).unwrap();

    // Its file moved to `web` (Finder, an editor) while Atelier was not there to follow it.
    let (plan, folder, open_in) = task_folder::make(&vault, &machine, "web", &task(), &repos);
    assert_eq!(folder.errors, Vec::<String>::new(), "its branch is checked out in its own copy, moved");
    assert!(folder.added.is_empty(), "nothing made: its copy came with it");
    assert_eq!(open_in, machine.work.join("web/fix-auth/api"));
    assert_eq!(git(&plan.worktrees[0].path, &["rev-parse", "--abbrev-ref", "HEAD"]), "task/fix-auth");
    assert!(other.is_dir(), "a folder of another task's stays");
}

#[test]
fn the_links_moves_left_go_once_nothing_can_be_running_there() {
    let dir = TempDir::new();
    let work = dir.0.join("work");
    std::fs::create_dir_all(work.join("core/fix-auth/api")).unwrap();
    std::fs::create_dir_all(work.join("core/stays")).unwrap();
    assert_eq!(task_folder::move_task(&work, "core", "web", &task()), Ok(true));
    std::fs::create_dir_all(work.join("ideas")).unwrap();
    task_folder::move_task(&work, "web", "ideas", &task()).unwrap();
    assert!(work.join("web/fix-auth").symlink_metadata().is_ok());
    task_folder::sweep_links(&work);
    assert!(work.join("core/fix-auth").symlink_metadata().is_err() && work.join("web").symlink_metadata().is_err());
    assert!(work.join("core/stays").is_dir() && work.join("ideas/fix-auth/api").is_dir(), "folders stay");
    // The code read finds each task's folder once: never through a link.
    task_folder::move_task(&work, "ideas", "web", &task()).unwrap();
    std::fs::write(work.join("web/fix-auth/api/.git"), "gitdir: /nowhere\n").unwrap();
    let found = atelier_core::code_state::task_folders(&work);
    assert_eq!(found, [(task(), work.join("web/fix-auth"))]);
}
