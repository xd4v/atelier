//! Running git: never on the UI thread, never prompting (no terminal, no password asked), never
//! hanging (a timeout, after which it is stopped), its own words as the error.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// The longest a git call may take before it is stopped and said to have failed.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// The commit `dir`'s repository is at, read from its files, never by running git: `HEAD`, the ref
/// it names, or that ref packed away; a worktree's refs in its repository's common folder. `None`
/// outside a repository, or before its first commit.
pub fn head(dir: &Path) -> Option<String> {
    let git_dir = git_dir(dir)?;
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    let Some(name) = head.strip_prefix("ref: ") else { return is_sha(head).then(|| head.to_string()) };
    // A worktree keeps HEAD of its own and the refs in its repository's common folder.
    let common = match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(common) => git_dir.join(common.trim()),
        Err(_) => git_dir.clone(),
    };
    for base in [&git_dir, &common] {
        if let Ok(sha) = std::fs::read_to_string(base.join(name))
            && is_sha(sha.trim())
        {
            return Some(sha.trim().to_string());
        }
    }
    let packed = std::fs::read_to_string(common.join("packed-refs")).ok()?;
    packed.lines().find_map(|line| {
        let (sha, packed_name) = line.split_once(' ')?;
        (packed_name == name && is_sha(sha)).then(|| sha.to_string())
    })
}

/// The repository folder of `dir`: its `.git` folder, or the one a `.git` file points to (a
/// worktree), from `dir` up.
fn git_dir(dir: &Path) -> Option<std::path::PathBuf> {
    for folder in dir.ancestors() {
        let dot = folder.join(".git");
        if dot.is_dir() {
            return Some(dot);
        }
        if let Ok(text) = std::fs::read_to_string(&dot) {
            // A relative path is from the folder the file is in; an absolute one replaces it.
            return text.trim().strip_prefix("gitdir: ").map(|path| folder.join(path));
        }
    }
    None
}

/// A commit's full id: SHA-1 or SHA-256, in hex.
fn is_sha(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `git -C <dir> <args>`: its output, trimmed, or what it said went wrong.
pub fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    run_waiting(dir, args, TIMEOUT)
}

/// `run`, its output as git wrote it: for output whose spaces mean something
/// (`status --porcelain`).
pub fn run_untrimmed(dir: &Path, args: &[&str]) -> Result<String, String> {
    output(dir, args, TIMEOUT)
}

/// `run`, stopped after `timeout` instead: for what takes long by nature, a clone.
pub fn run_waiting(dir: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    output(dir, args, timeout).map(|out| out.trim().to_string())
}

fn output(dir: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        // SSH never asks either (a host key, a passphrase helper), unless you set its command.
        .env("GIT_SSH_COMMAND", std::env::var("GIT_SSH_COMMAND").unwrap_or_else(|_| "ssh -o BatchMode=yes".into()));
    match crate::process::output_within(git, timeout) {
        Ok(Some(out)) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Ok(Some(out)) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        Ok(None) => Err(format!("git {} took longer than {} s and was stopped", args.join(" "), timeout.as_secs())),
        Err(e) => Err(format!("cannot run git: {e}")),
    }
}
