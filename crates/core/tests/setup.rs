//! The setup script, run by real shells.

use std::path::{Path, PathBuf};
use std::process::Command;

use atelier_core::board::Hook;
use atelier_core::setup::{Copy, script};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("atelier-setup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy(root: &Path, name: &str, cmds: &[&str]) -> Copy {
    let dir = root.join("task").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let setup = cmds.iter().map(|cmd| Hook { name: None, cmd: cmd.to_string() }).collect();
    Copy { name: name.into(), dir, main_checkout: root.join("code").join(name), setup }
}

/// What `shell -c script` printed, and whether it succeeded.
fn run(shell: &str, script: &str) -> (String, bool) {
    let out = Command::new(shell).arg("-c").arg(script).output().unwrap();
    (String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr), out.status.success())
}

#[test]
fn each_copy_runs_its_commands_in_order_in_its_folder_announced() {
    for shell in ["/bin/sh", "/bin/zsh"] {
        let root = temp(&format!("order-{}", shell.rsplit('/').next().unwrap()));
        let a = copy(&root, "a", &["echo \"$MAIN_CHECKOUT\" > main.txt", "printf '%s' \"it's $REPO\" > q.txt"]);
        let b = copy(&root, "b", &["touch two"]);
        let (said, ok) = run(shell, &script(&[a.clone(), b.clone()]).expect("commands to run"));
        assert!(ok, "{shell}: {said}");
        assert_eq!(std::fs::read_to_string(a.dir.join("main.txt")).unwrap().trim(), a.main_checkout.to_str().unwrap());
        assert_eq!(std::fs::read_to_string(a.dir.join("q.txt")).unwrap(), "it's a", "quotes kept");
        assert!(b.dir.join("two").exists(), "in its own folder");
        let order: Vec<_> = ["a \u{b7} echo", "a \u{b7} printf", "b \u{b7} touch two", "setup done"]
            .iter()
            .map(|words| said.find(words).unwrap_or_else(|| panic!("{shell}: `{words}` in {said}")))
            .collect();
        assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{shell}: in order: {said}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[test]
fn a_failure_stops_its_copy_said_with_its_exit_and_the_others_still_run() {
    for shell in ["/bin/sh", "/bin/zsh"] {
        let root = temp(&format!("fail-{}", shell.rsplit('/').next().unwrap()));
        let a = copy(&root, "a", &["exit 3", "touch never"]);
        let b = copy(&root, "b", &["touch still"]);
        let (said, ok) = run(shell, &script(&[a.clone(), b.clone()]).unwrap());
        assert!(!ok, "{shell}: failed overall");
        assert!(said.contains("a \u{b7} exit 3 failed (exit 3)"), "{shell}: {said}");
        assert!(!a.dir.join("never").exists(), "{shell}: stopped there");
        assert!(b.dir.join("still").exists(), "{shell}: the next copy ran");
        assert!(said.contains("setup failed") && !said.contains("setup done"), "{shell}: {said}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[test]
fn a_command_that_does_not_parse_fails_alone() {
    let root = temp("parse");
    let a = copy(&root, "a", &["echo 'unclosed"]);
    let b = copy(&root, "b", &["touch fine"]);
    let (said, ok) = run("/bin/zsh", &script(&[a, b.clone()]).unwrap());
    assert!(!ok && b.dir.join("fine").exists(), "{said}");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn nothing_to_run_is_no_script() {
    let root = temp("none");
    assert_eq!(script(&[copy(&root, "a", &[])]), None);
    assert_eq!(script(&[]), None);
    std::fs::remove_dir_all(&root).unwrap();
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
    let offered = atelier_core::setup::missing_in(&main, &task, &[]).unwrap();
    assert_eq!(offered, [".env", "config/secrets.yml"]);
    // A link there already, even one pointing nowhere: yours, not offered again.
    std::os::unix::fs::symlink(root.join("moved-away"), task.join(".env")).unwrap();
    assert_eq!(atelier_core::setup::missing_in(&main, &task, &[]).unwrap(), ["config/secrets.yml"]);
    assert!(atelier_core::setup::missing_in(&root.join("nowhere"), &task, &[]).is_err(), "no checkout: said");
    std::fs::remove_dir_all(&root).unwrap();
}
