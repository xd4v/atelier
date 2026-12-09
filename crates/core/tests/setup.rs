//! What a setup finds a copy lacks, read from real repos.

use std::path::{Path, PathBuf};
use std::process::Command;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("atelier-setup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn what_is_offered_is_read_from_the_checkout_and_the_copy() {
    let root = temp("missing");
    let (main, task) = (root.join("code/b"), root.join("task/b"));
    std::fs::create_dir_all(main.join("config")).unwrap();
    std::fs::create_dir_all(main.join("node_modules/x")).unwrap();
    std::fs::create_dir_all(&task).unwrap();
    let git = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&main).args(args).status().unwrap().success());
    git(&["init", "-q"]);
    std::fs::write(main.join(".gitignore"), ".env\n.env.local\nconfig/secrets.yml\nnode_modules/\n").unwrap();
    for (path, text) in [(".env", "KEY=1\n"), (".env.local", "X=1\n"), ("config/secrets.yml", "k: v\n")] {
        std::fs::write(main.join(path), text).unwrap();
    }
    std::fs::write(main.join("node_modules/x/index.js"), "").unwrap();
    std::fs::write(main.join("tracked.txt"), "").unwrap();
    std::fs::write(task.join(".env.local"), "linked already\n").unwrap();
    let offered = atelier_core::setup::missing_in(&main, &task).unwrap();
    assert_eq!(offered, [".env", "config/secrets.yml"]);
    // A link there already, even one pointing nowhere: yours, not offered again.
    std::os::unix::fs::symlink(root.join("moved-away"), task.join(".env")).unwrap();
    assert_eq!(atelier_core::setup::missing_in(&main, &task).unwrap(), ["config/secrets.yml"]);
    assert!(atelier_core::setup::missing_in(&root.join("nowhere"), &task).is_err(), "no checkout: said");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_task_s_copies_are_made_and_come_with_their_setup_and_what_went_wrong() {
    let root = temp("of-task");
    let (vault, home) = (root.join("vault"), root.join("home"));
    let api = root.join("code/api");
    std::fs::create_dir_all(&api).unwrap();
    let git = |dir: &Path, args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=T", "-c", "user.email=t@e", "-c", "init.defaultBranch=main"])
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&api, &["init", "-q"]);
    std::fs::write(api.join("README"), "api\n").unwrap();
    git(&api, &["add", "README"]);
    git(&api, &["commit", "-q", "-m", "first"]);
    std::fs::create_dir_all(vault.join("boards/b")).unwrap();
    let task = "---\nstatus: todo\nrepos: [github.com/org/api, github.com/org/gone]\n---\n# Fix\n";
    std::fs::write(vault.join("boards/b/fix.md"), task).unwrap();
    std::fs::write(vault.join("repos.yml"), "github.com/org/api:\n  setup: [npm install]\nnotes: x\n").unwrap();
    let machine = atelier_core::machine::Machine {
        work: vault.join("work"),
        clones: root.join("repos.json"),
        hooks_shell: vec!["/bin/sh".into(), "-c".into()],
        hook_defaults: root.join("hooks.yml"),
        found_in: None,
    };
    let clones = atelier_core::task_folder::Clones::from([("github.com/org/api".to_string(), api.clone())]);
    atelier_core::task_folder::save_clones(&machine.clones, &clones).unwrap();
    let (copies, trouble) = atelier_core::setup::of_task(&vault, &machine, "task/fix", Some(&home)).unwrap();
    assert_eq!(copies.len(), 1);
    assert!(copies[0].dir.join("README").is_file(), "the copy made");
    assert_eq!(copies[0].setup[0].cmd, "npm install");
    assert_eq!(copies[0].main_checkout, api);
    assert!(trouble.iter().any(|why| why.contains("github.com/org/gone")), "{trouble:?}");
    assert!(trouble.iter().any(|why| why.contains("repos.yml line 3")), "{trouble:?}");
    assert!(atelier_core::setup::of_task(&vault, &machine, "nothing", None).is_err(), "no such task: said");
    std::fs::remove_dir_all(&root).unwrap();
}
