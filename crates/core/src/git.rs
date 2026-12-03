//! Running git: never on the UI thread, never prompting (no terminal, no password asked), never
//! hanging (a timeout, after which it is stopped), its own words as the error.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// The longest a git call may take before it is stopped and said to have failed.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// `git -C <dir> <args>`: its output, trimmed, or what it said went wrong.
pub fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    run_waiting(dir, args, TIMEOUT)
}

/// `run`, stopped after `timeout` instead: for what takes long by nature, a clone.
pub fn run_waiting(dir: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        // SSH never asks either (a host key, a passphrase helper), unless you set its command.
        .env("GIT_SSH_COMMAND", std::env::var("GIT_SSH_COMMAND").unwrap_or_else(|_| "ssh -o BatchMode=yes".into()));
    match crate::process::output_within(git, timeout) {
        Ok(Some(out)) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).trim().to_string()),
        Ok(Some(out)) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        Ok(None) => Err(format!("git {} took longer than {} s and was stopped", args.join(" "), timeout.as_secs())),
        Err(e) => Err(format!("cannot run git: {e}")),
    }
}
