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

/// The branch `dir`'s repository has checked out (`task/drag-cards`), read from its files; `None`
/// when detached, or outside a repository.
pub fn branch(dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir(dir)?.join("HEAD")).ok()?;
    head.trim().strip_prefix("ref: refs/heads/").map(String::from)
}

/// The branch `origin/HEAD` names as the remote's default (`main`), for `dir`'s repository; `None`
/// when it names none (no remote, or never told).
pub fn origin_default(dir: &Path) -> Option<String> {
    let remote = run(dir, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]).ok()?;
    Some(remote.strip_prefix("origin/").unwrap_or(&remote).to_string())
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

/// The contents of many `revision:path`s in one `git cat-file --batch`: each's text, or `None`
/// for one that is not there (a file new since `HEAD`, a repository with no commit yet).
pub fn show_many(dir: &Path, specs: &[String]) -> Result<Vec<Option<String>>, String> {
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let mut git = Command::new("git");
    git.arg("-C").arg(dir).args(["cat-file", "--batch"]).env("GIT_TERMINAL_PROMPT", "0");
    let input: String = specs.iter().map(|spec| format!("{spec}\n")).collect();
    match crate::process::output_given(git, Some(input.into_bytes()), TIMEOUT) {
        Ok(Some(out)) if out.status.success() => parse_batch(&out.stdout, specs.len()),
        Ok(Some(out)) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        Ok(None) => Err(format!("git cat-file took longer than {} s and was stopped", TIMEOUT.as_secs())),
        Err(e) => Err(format!("cannot run git: {e}")),
    }
}

/// `git cat-file --batch`'s output for `count` objects asked: each `<sha> <type> <size>\n`, its
/// bytes and a newline, or `<spec> missing\n`.
fn parse_batch(bytes: &[u8], count: usize) -> Result<Vec<Option<String>>, String> {
    let short = || "git cat-file answered short".to_string();
    let mut read = Vec::with_capacity(count);
    let mut at = 0;
    while read.len() < count {
        let end = at + bytes[at..].iter().position(|byte| *byte == b'\n').ok_or_else(short)?;
        let header = String::from_utf8_lossy(&bytes[at..end]);
        at = end + 1;
        if header.ends_with(" missing") {
            read.push(None);
            continue;
        }
        let size: usize = header.rsplit(' ').next().and_then(|size| size.parse().ok()).ok_or_else(short)?;
        let object = bytes.get(at..at + size).ok_or_else(short)?;
        read.push(Some(String::from_utf8_lossy(object).into_owned()));
        // Its bytes, then a newline.
        at += size + 1;
    }
    Ok(read)
}

/// `run`, stopped after `timeout` instead: for what takes long by nature, a clone.
pub fn run_waiting(dir: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    output(dir, args, timeout).map(|out| out.trim().to_string())
}

/// `run`, `input` given to git as it reads (`git patch-id`).
pub fn run_given(dir: &Path, args: &[&str], input: Vec<u8>) -> Result<String, String> {
    output_given(dir, args, Some(input), TIMEOUT).map(|out| out.trim().to_string())
}

fn output(dir: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    output_given(dir, args, None, timeout)
}

fn output_given(dir: &Path, args: &[&str], input: Option<Vec<u8>>, timeout: Duration) -> Result<String, String> {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        // SSH never asks either (a host key, a passphrase helper), unless you set its command.
        .env("GIT_SSH_COMMAND", std::env::var("GIT_SSH_COMMAND").unwrap_or_else(|_| "ssh -o BatchMode=yes".into()));
    match crate::process::output_given(git, input, timeout) {
        Ok(Some(out)) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Ok(Some(out)) => {
            let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
            // Some commands answer by their exit alone: a failure is never said as nothing.
            let exit = out.status.code().map_or_else(|| "stopped".to_string(), |code| format!("exit {code}"));
            Err(if said.is_empty() { format!("git {} failed ({exit})", args.join(" ")) } else { said })
        }
        Ok(None) => Err(format!("git {} took longer than {} s and was stopped", args.join(" "), timeout.as_secs())),
        Err(e) => Err(format!("cannot run git: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_git_says_nothing_about_is_still_said() {
        let dir = std::env::temp_dir().join(format!("oyez-git-quiet-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        run(&dir, &["init", "-q"]).unwrap();
        let why = run(&dir, &["rev-parse", "--verify", "--quiet", "nothing"]).unwrap_err();
        assert_eq!(why, "git rev-parse --verify --quiet nothing failed (exit 1)");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_batch_s_objects_and_misses_are_read_in_order() {
        let mut out = b"5a1b blob 7\nline 1\n\nHEAD:boards/b/new.md missing\n9c2d blob 0\n\n".to_vec();
        out.extend(b"7e3f blob 3\nx\ny\n");
        let read = parse_batch(&out, 4).unwrap();
        assert_eq!(read, [Some("line 1".to_string() + "\n"), None, Some(String::new()), Some("x\ny".into())]);
        assert!(parse_batch(b"5a1b blob 60\nshort\n", 1).is_err(), "cut short: said");
        assert!(parse_batch(b"", 1).is_err(), "fewer than asked: said");
    }
}
