//! The vault's auto-commit against a real repository: a burst is one commit saying each change,
//! an agent's files are its own commit, and a file being rewritten is only ever committed whole.

mod common;

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use atelier_core::autocommit::{commit_all, pending};
use common::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// A vault: a repository with one board and one task committed, git's identity set for it.
fn vault() -> TempDir {
    let dir = TempDir::new();
    git(&dir.0, &["init", "-q"]);
    git(&dir.0, &["config", "user.name", "David"]);
    git(&dir.0, &["config", "user.email", "david@example.com"]);
    git(&dir.0, &["config", "commit.gpgsign", "false"]);
    fs::create_dir_all(dir.0.join("boards/b")).unwrap();
    fs::write(dir.0.join("boards/b/board.yml"), "columns: [todo, doing, done]\n").unwrap();
    fs::write(dir.0.join("boards/b/old.md"), "---\nstatus: todo\n---\n# Old\n").unwrap();
    fs::create_dir_all(dir.0.join("work/b/old")).unwrap();
    fs::write(dir.0.join("work/b/old/scratch"), "not the board's").unwrap();
    git(&dir.0, &["add", "boards"]);
    git(&dir.0, &["commit", "-q", "-m", "first"]);
    dir
}

#[test]
fn a_burst_of_changes_is_one_commit_saying_each() {
    let vault = vault();
    fs::write(vault.0.join("boards/b/old.md"), "---\nstatus: doing\n---\n# Old\n").unwrap();
    for n in 0..20 {
        fs::write(vault.0.join(format!("boards/b/new-{n}.md")), "---\nstatus: todo\n---\n# New\n").unwrap();
    }
    let changes = pending(&vault.0).unwrap();
    assert_eq!(changes.len(), 21, "the board's files only, not work/");
    commit_all(&vault.0, &changes, &HashMap::new()).unwrap();
    assert_eq!(git(&vault.0, &["rev-list", "--count", "HEAD"]).trim(), "2", "one commit");
    let message = git(&vault.0, &["log", "-1", "--format=%B"]);
    assert!(message.starts_with("21 tasks: "), "{message}");
    assert!(
        message.contains("\nold: todo \u{2192} doing\n") && message.contains("\nnew-7: created in todo\n"),
        "{message}"
    );
    assert!(message.contains("\nTask-Id: old\n") && message.contains("\nTask-Id: new-19\n"), "{message}");
    assert!(pending(&vault.0).unwrap().is_empty(), "nothing left");
    assert!(!git(&vault.0, &["ls-files"]).contains("work/"), "a task folder is never committed");
}

#[test]
fn an_agent_s_files_are_its_own_commit_authored_by_it() {
    let vault = vault();
    fs::write(vault.0.join("boards/b/old.md"), "---\nstatus: doing\n---\n# Old\n").unwrap();
    fs::write(vault.0.join("boards/b/mine.md"), "---\nstatus: todo\n---\n# Mine\n").unwrap();
    let agents = HashMap::from([("boards/b/old.md".to_string(), "Claude Code".to_string())]);
    commit_all(&vault.0, &pending(&vault.0).unwrap(), &agents).unwrap();
    let log = git(&vault.0, &["log", "-2", "--format=%an <%ae> | %cn | %s"]);
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "David <david@example.com> | David | mine: created in todo",
            "Claude Code <david@example.com> | David | old: todo \u{2192} doing"
        ]
    );
    fs::remove_file(vault.0.join("boards/b/mine.md")).unwrap();
    commit_all(&vault.0, &pending(&vault.0).unwrap(), &HashMap::new()).unwrap();
    assert_eq!(git(&vault.0, &["log", "-1", "--format=%s"]).trim(), "mine: deleted");
}

#[test]
fn a_file_being_rewritten_is_only_ever_committed_whole() {
    let vault = vault();
    let path = vault.0.join("boards/b/old.md");
    let writer = {
        let path = path.clone();
        std::thread::spawn(move || {
            for n in 0..400 {
                let text = format!("---\nstatus: todo\nround: {n}\n---\n# Old\n{}\nend\n", "line\n".repeat(200));
                atelier_core::fs::write_atomic(&path, text.as_bytes()).unwrap();
            }
        })
    };
    while !writer.is_finished() {
        let changes = pending(&vault.0).unwrap();
        if !changes.is_empty() {
            commit_all(&vault.0, &changes, &HashMap::new()).unwrap();
        }
    }
    writer.join().unwrap();
    let shas = git(&vault.0, &["rev-list", "HEAD"]);
    assert!(shas.lines().count() > 2, "it committed while the file was written");
    for sha in shas.lines() {
        let text = git(&vault.0, &["show", &format!("{sha}:boards/b/old.md")]);
        assert!(text.ends_with("end\n") || text.ends_with("# Old\n"), "a half-written file in {sha}");
    }
    let files = git(&vault.0, &["log", "--name-only", "--format="]);
    assert!(!files.contains("atelier-tmp"), "never a temp file: {files}");
}
