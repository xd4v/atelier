//! The vaults the app has open (decisions.md §4 Several vaults, `docs/plans/multi-vault.md`): each
//! one thing, everything live about it (its files, agents, git, code state, and its workspace once
//! a window has shown it), found by its folder. A vault not on screen still follows its files,
//! commits, syncs and hears its agents.

use std::path::{Path, PathBuf};

use atelier_core::protocol::Refusal;
use atelier_core::vault::Vault;
use gpui::{AnyWindowHandle, App, AppContext, Entity, Global, SharedString};

use crate::code_model::CodeModel;
use crate::vault_git::Committer;
use crate::vault_model::VaultModel;
use crate::workspace::{Machine, Workspace};

/// A vault the app has open.
pub struct Open {
    pub model: Entity<VaultModel>,
    pub git: Entity<Committer>,
    pub code: Entity<CodeModel>,
    pub machine: Machine,
    /// Its workspace once a window has shown it, and that window: kept while another vault is
    /// shown, its spaces and agents running behind.
    pub workspace: Option<(AnyWindowHandle, Entity<Workspace>)>,
    /// What went wrong opening it (its files unreadable), said once it shows.
    pub notes: Vec<SharedString>,
}

/// Every vault the app has open, in the order opened.
#[derive(Default)]
pub struct Vaults {
    open: Vec<Open>,
}

impl Global for Vaults {}

impl Vaults {
    pub fn all(&self) -> &[Open] {
        &self.open
    }

    pub fn get(&self, index: usize) -> Option<&Open> {
        self.open.get(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut Open> {
        self.open.get_mut(index)
    }

    /// Where the vault at `root` is in the list.
    pub fn find(&self, root: &Path, cx: &App) -> Option<usize> {
        self.open.iter().position(|open| open.model.read(cx).root() == root)
    }
}

/// Opens the vault at `root`, or finds it open: its files read (before the window first draws, as
/// one vault always was), watched, committed and synced from now. Where it is in the list.
pub fn open(root: &Path, cx: &mut App) -> usize {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    cx.default_global::<Vaults>();
    if let Some(index) = cx.global::<Vaults>().find(&root, cx) {
        return index;
    }
    let mut notes = Vec::new();
    let vault = Vault::load(&root).unwrap_or_else(|e| {
        notes.push(format!("cannot read the vault at {}: {e}", root.display()).into());
        Vault::default()
    });
    let model = cx.new(|cx| VaultModel::new(root.clone(), vault, cx));
    let git = cx.new(|cx| Committer::new(model.clone(), cx));
    let machine = Machine::here(&root);
    let code = cx.new(|cx| CodeModel::new(machine.work.clone(), machine.clones.clone(), cx));
    let vaults = cx.default_global::<Vaults>();
    vaults.open.push(Open { model, git, code, machine, workspace: None, notes });
    vaults.open.len() - 1
}

/// The open vault at `root`'s code state, its git: for what has the folder and not the vault.
pub fn code(root: &Path, cx: &App) -> Option<Entity<CodeModel>> {
    let vaults = cx.try_global::<Vaults>()?;
    vaults.find(root, cx).and_then(|index| vaults.get(index)).map(|open| open.code.clone())
}

pub fn git(root: &Path, cx: &App) -> Option<Entity<Committer>> {
    let vaults = cx.try_global::<Vaults>()?;
    vaults.find(root, cx).and_then(|index| vaults.get(index)).map(|open| open.git.clone())
}

/// Which of the open vaults (by folder) a request is for: the one it names; naming none (an `atl`
/// from before several vaults), the one open, else it cannot be told.
pub fn route(open: &[PathBuf], named: Option<&Path>) -> Result<usize, Refusal> {
    match (named, open) {
        (Some(named), _) => open
            .iter()
            .position(|root| root == named)
            .ok_or_else(|| Refusal::failed(format!("the vault at {} is not open in this Atelier", named.display()))),
        (None, [_]) => Ok(0),
        (None, []) => Err(Refusal::failed("Atelier has no vault open")),
        (None, _) => Err(Refusal::failed("this atl names no vault, and several are open: update atl")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_goes_to_the_vault_it_names_or_the_only_one() {
        let open = [PathBuf::from("/a/personal"), PathBuf::from("/b/whimsical")];
        assert_eq!(route(&open, Some(Path::new("/b/whimsical"))), Ok(1));
        assert_eq!(route(&open, Some(Path::new("/a/personal/"))), Ok(0), "a trailing slash is the same folder");
        let unknown = route(&open, Some(Path::new("/c/oss"))).unwrap_err();
        assert!(unknown.message.contains("/c/oss"), "{}", unknown.message);
        assert_eq!(route(&open[..1], None), Ok(0), "an atl from before, one vault open");
        let unsaid = route(&open, None).unwrap_err();
        assert!(unsaid.message.contains("update"), "{}", unsaid.message);
        assert!(route(&[], None).is_err(), "nothing open");
    }
}
