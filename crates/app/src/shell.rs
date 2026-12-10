//! Your shell in a pane, with Atelier's shell integration (decisions.md §8,
//! `docs/plans/shell-integration.md`): the scripts installed at launch, and how each pane starts
//! the shell.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use atelier_terminal::integration::{self, FILES};
use gpui::Global;

/// How a pane starts your shell: the program and what it adds to the environment.
pub struct ShellStart {
    pub program: (String, Vec<String>),
    pub env: HashMap<String, String>,
    /// Whether the shell reads Atelier's integration: then a first line waits for its first
    /// prompt, after your startup files (`integration::first`).
    pub integrated: bool,
}

impl Global for ShellStart {}

/// The line a new task's first pane runs before your shell (`atl setup`, the `atl` beside this
/// app): set at launch. None, nothing runs first.
pub struct SetupLine(pub String);

impl Global for SetupLine {}

/// The `atl` beside this app: what panes find first on their `PATH`, connected hooks run, and a
/// new task's first pane runs.
pub fn atl() -> std::path::PathBuf {
    let here = std::env::current_exe().ok().and_then(|app| app.parent().map(Path::to_path_buf));
    here.unwrap_or_default().join("atl")
}

/// `PATH` with the `atl` beside this app first, for what the app starts (panes, hooks): `inherited`,
/// else the app's own.
fn path_with_atl(inherited: Option<&str>) -> Option<String> {
    let bin = atl().parent().filter(|bin| !bin.as_os_str().is_empty())?.to_path_buf();
    Some(integration::path_with(&bin, inherited))
}

/// What a column's hook is handed beyond its task's environment, as a pane is: the `atl` beside
/// this app on its `PATH` (a login shell keeps an entry it is handed), and this app's socket.
pub fn hook_env(cx: &gpui::App) -> Vec<(String, String)> {
    let path = path_with_atl(std::env::var("PATH").ok().as_deref()).map(|path| ("PATH".to_string(), path));
    path.into_iter().chain(crate::socket_server::env(cx)).collect()
}

/// Writes the scripts into `folder`, each only if it differs, so a shell starting meanwhile never
/// reads half of one.
pub fn install(folder: &Path) -> io::Result<()> {
    for (path, text) in FILES {
        let path = folder.join(path);
        if std::fs::read(&path).is_ok_and(|bytes| bytes == text.as_bytes()) {
            continue;
        }
        std::fs::create_dir_all(path.parent().expect("a script is in a folder"))?;
        atelier_core::fs::write_atomic(&path, text.as_bytes())?;
    }
    Ok(())
}

/// At launch, before the first pane: the scripts installed, and how panes start your shell.
/// `None` leaves it to the terminal's own login shell; the text says why the integration is off,
/// for the status bar. Runs before any window exists, so there is no UI to block; asking a bash
/// its version is a few milliseconds, and only for bash.
pub fn prepare() -> (Option<ShellStart>, Option<String>) {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let (Some(user), Some(home), Some(shell)) = (var("USER"), var("HOME"), var("SHELL")) else {
        return (None, Some("shell integration off: USER, HOME or SHELL is not set".into()));
    };
    let home = Path::new(&home);
    let folder = atelier_core::settings::support_dir(home).join("shell");
    let (folder, note) = match install(&folder) {
        Ok(()) => (Some(folder), None),
        Err(e) => (None, Some(format!("shell integration off: its scripts could not be written ({e})"))),
    };
    // Asked of the bash itself: a child of Atelier, started as every one is (`process::spawning`).
    let bash_major = shell.ends_with("/bash").then(|| {
        let _spawning = atelier_core::process::spawning();
        integration::bash_major(&shell)
    });
    let bash_major = bash_major.flatten();
    let launch = integration::plan(&shell, bash_major, folder.as_deref(), var);
    let program = integration::login_command(&launch, &user, home.join(".hushlogin").exists());
    let mut env = launch.env;
    // `atl` within reach in every pane: the one beside this app (`login -p` keeps the environment,
    // and macOS's login setup keeps an entry it is handed).
    if let Some(path) = path_with_atl(var("PATH").as_deref()) {
        env.insert("PATH".into(), path);
    }
    let integrated = launch.integrated;
    (Some(ShellStart { program, env, integrated }), note.or_else(|| version_note(&shell, bash_major)))
}

/// Why the integration is off for a shell that was asked its version and did not answer.
fn version_note(shell: &str, bash_major: Option<u32>) -> Option<String> {
    (shell.ends_with("/bash") && bash_major.is_none())
        .then(|| format!("shell integration off: {shell} did not say its version"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn a_bash_that_does_not_say_its_version_is_said() {
        assert_eq!(version_note("/bin/zsh", None), None);
        assert_eq!(version_note("/bin/bash", Some(3)), None);
        let note = version_note("/opt/homebrew/bin/bash", None).expect("said");
        assert!(note.starts_with("shell integration off: ") && note.contains("/opt/homebrew/bin/bash"), "{note}");
    }

    #[test]
    fn the_scripts_are_written_once_and_kept_up_to_date() {
        let dir = crate::test_support::TempDir::new();
        let folder = dir.0.join("shell");
        install(&folder).unwrap();
        for (path, text) in FILES {
            assert_eq!(fs::read_to_string(folder.join(path)).unwrap(), text, "{path}");
        }
        let inode = |path: &str| fs::metadata(folder.join(path)).unwrap().ino();
        let (kept, stale) = (FILES[0].0, FILES[1].0);
        let before = inode(kept);
        fs::write(folder.join(stale), "old").unwrap();
        install(&folder).unwrap();
        assert_eq!(inode(kept), before, "the same script is not written again");
        assert_eq!(fs::read_to_string(folder.join(stale)).unwrap(), FILES[1].1, "a changed one is");
    }
}
