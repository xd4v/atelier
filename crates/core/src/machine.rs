//! This Mac's own: where its task folders and its clones are, the shell its hooks run in and its
//! default hooks (decisions.md §5, §11). Never in a vault: a vault is shared, these are per machine.

use std::path::{Path, PathBuf};

use crate::task_folder;

/// Where this machine keeps what is its own: task folders, and where its clones are.
#[derive(Clone, Debug)]
pub struct Machine {
    /// Task folders: `ATELIER_WORK`, or `work/` in the vault.
    pub work: PathBuf,
    /// The clones this machine knows (`repos.json`).
    pub clones: PathBuf,
    /// The shell lifecycle hooks run in, and what it is given before a hook: your login shell, so
    /// a hook has your PATH.
    pub hooks_shell: Vec<String>,
    /// The app's default hooks (`hooks.yml` in Atelier's folder).
    pub hook_defaults: PathBuf,
    /// Where clones are found without being linked: your home folder.
    pub found_in: Option<PathBuf>,
}

impl Machine {
    /// This machine's, for the vault at `vault`.
    pub fn here(vault: &Path) -> Machine {
        let home = std::env::home_dir();
        let work = task_folder::work_root(vault, std::env::var("ATELIER_WORK").ok().as_deref(), home.as_deref());
        // With no home folder, the vault's own state folder: never a path relative to wherever
        // the app was started.
        let support = match &home {
            Some(home) => crate::settings::support_dir(home),
            None => vault.join(crate::state::STATE_DIR),
        };
        let shell = std::env::var("SHELL").ok().filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
        Machine {
            work,
            clones: support.join("repos.json"),
            hooks_shell: vec![shell, "-l".into(), "-c".into()],
            hook_defaults: support.join("hooks.yml"),
            found_in: home,
        }
    }
}
