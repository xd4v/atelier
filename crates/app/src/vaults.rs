//! The vaults the app has open (decisions.md §4 Several vaults, `docs/plans/multi-vault.md`): each
//! one thing, everything live about it (its files, agents, git, code state, and its workspace once
//! a window has shown it), found by its folder. A vault not on screen still follows its files,
//! commits, syncs and hears its agents.

use std::path::{Path, PathBuf};

use atelier_core::protocol::Refusal;
use atelier_core::settings::KnownVault;
use atelier_core::vault::Vault;
use gpui::{AnyWindowHandle, App, AppContext, Entity, Global, SharedString, Window};

use crate::code_model::CodeModel;
use crate::vault_git::Committer;
use crate::vault_model::VaultModel;
use crate::workspace::{Machine, Workspace};

/// A vault the app has open.
pub struct Open {
    /// Its folder, its real path: what requests and switching name it by.
    pub root: PathBuf,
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

/// Every vault the app has open, in the order opened; the vaults this Mac knows, in the
/// switcher's order; and the one the window shows.
#[derive(Default)]
pub struct Vaults {
    open: Vec<Open>,
    known: Vec<KnownVault>,
    /// This Mac's settings, where the vault shown is remembered for the next launch.
    settings: Option<PathBuf>,
    shown: Option<usize>,
    /// What went wrong remembering the vault shown, said in the status bar.
    trouble: Option<SharedString>,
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

    /// Where the vault at `root` (its real path) is in the list.
    pub fn find(&self, root: &Path) -> Option<usize> {
        self.open.iter().position(|open| open.root == root)
    }
}

/// Opens the vault at `root`, or finds it open: its files read (before the window first draws, as
/// one vault always was), watched, committed and synced from now. Where it is in the list.
pub fn open(root: &Path, cx: &mut App) -> usize {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    cx.default_global::<Vaults>();
    if let Some(index) = cx.global::<Vaults>().find(&root) {
        return index;
    }
    let loaded = Vault::load(&root);
    opened(root, loaded, cx)
}

/// A vault read: open from now, its watcher, git and code with it. Where it is in the list.
fn opened(root: PathBuf, loaded: std::io::Result<Vault>, cx: &mut App) -> usize {
    if let Some(index) = cx.default_global::<Vaults>().find(&root) {
        return index;
    }
    let mut notes = Vec::new();
    let vault = loaded.unwrap_or_else(|e| {
        notes.push(format!("cannot read the vault at {}: {e}", root.display()).into());
        Vault::default()
    });
    let model = cx.new(|cx| VaultModel::new(root.clone(), vault, cx));
    let git = cx.new(|cx| Committer::new(model.clone(), cx));
    let machine = Machine::here(&root);
    let code = cx.new(|cx| CodeModel::new(machine.work.clone(), machine.clones.clone(), cx));
    let vaults = cx.default_global::<Vaults>();
    vaults.open.push(Open { root, model, git, code, machine, workspace: None, notes });
    vaults.open.len() - 1
}

/// This Mac's vaults, in the switcher's order, and where they are remembered: at launch.
pub fn know(known: Vec<KnownVault>, settings: Option<PathBuf>, cx: &mut App) {
    let vaults = cx.default_global::<Vaults>();
    (vaults.known, vaults.settings) = (known, settings);
}

/// This Mac's vaults, in the switcher's order.
pub fn known(cx: &App) -> &[KnownVault] {
    cx.try_global::<Vaults>().map_or(&[], |vaults| &vaults.known)
}

/// Whether the vault at `root` is open but not the one the window shows: its agents' turns are not
/// seen there (decisions.md §7), whatever its workspace last showed.
pub fn is_hidden(root: &Path, cx: &App) -> bool {
    let Some(vaults) = cx.try_global::<Vaults>() else { return false };
    let shown = vaults.shown.and_then(|shown| vaults.open.get(shown));
    shown.is_some_and(|shown| shown.model.read(cx).root() != root)
}

/// The window shows the vault at `index` of the open ones: the vault it showed before sees no
/// more of its agents' turns.
pub fn showing(index: usize, cx: &mut App) {
    let vaults = cx.default_global::<Vaults>();
    // The vault shown is known, as the first run's or ATELIER_VAULT's is from the start.
    let root = vaults.open[index].root.clone();
    if !vaults.known.iter().any(|known| known.path.canonicalize().ok().as_deref() == Some(&root)) {
        let name = atelier_core::settings::name_of(&root);
        vaults.known.push(KnownVault { name, path: root });
    }
    let before = vaults.shown.replace(index).filter(|before| *before != index);
    if let Some(left) = before.and_then(|before| vaults.open.get(before)).map(|open| open.model.clone()) {
        let agents = left.read(cx).agents().clone();
        agents.update(cx, |agents, cx| agents.look(None, cx));
    }
}

/// What went wrong remembering the vault shown.
pub fn trouble(cx: &App) -> Option<SharedString> {
    cx.try_global::<Vaults>().and_then(|vaults| vaults.trouble.clone())
}

/// ⌃⌘1 to ⌃⌘9: the window shows this Mac's `nth` vault, in the switcher's order.
pub fn switch_to_nth(nth: usize, window: &mut Window, cx: &mut App) {
    if let Some(path) = known(cx).get(nth).map(|vault| vault.path.clone()) {
        switch(&path, window, cx);
    }
}

/// The window shows the vault at `path`: its workspace as it was if it showed before, its spaces
/// having run behind; nothing reloaded. Remembered, off the UI thread, for the next launch.
pub fn switch(path: &Path, window: &mut Window, cx: &mut App) {
    let index = open(path, cx);
    let vaults = cx.global::<Vaults>();
    if vaults.shown == Some(index) {
        return;
    }
    let root = vaults.open[index].model.read(cx).root().to_path_buf();
    if let Some(settings) = vaults.settings.clone() {
        let remembered = root.clone();
        let writing =
            cx.background_executor().spawn(async move { atelier_core::settings::remember(&settings, &remembered) });
        cx.spawn(async move |cx| {
            let said = writing.await.err().map(|e| format!("which vault is shown is not kept for next time: {e}"));
            cx.update(|cx| {
                cx.default_global::<Vaults>().trouble = said.map(SharedString::from);
                cx.refresh_windows();
            });
        })
        .detach();
    }
    // Once what asked for it is done: the window's root is what draws it.
    window.defer(cx, move |window, cx| {
        window.replace_root(cx, |window, cx| crate::window::board_window(&root, None, window, cx));
    });
}

/// Opens this Mac's other vaults, each read off the UI thread, so a vault not shown follows its
/// files, commits, syncs and hears its agents from launch.
pub fn open_others(cx: &mut App) {
    let others: Vec<PathBuf> = known(cx).iter().map(|vault| vault.path.clone()).collect();
    for path in others {
        let reading = cx.background_executor().spawn(async move {
            // What is not a vault (a folder moved, a disk not mounted) stays known, not open.
            let root = path.canonicalize().ok().filter(|root| atelier_core::vault::is_vault(root))?;
            let loaded = Vault::load(&root);
            Some((root, loaded))
        });
        cx.spawn(async move |cx| {
            if let Some((root, loaded)) = reading.await {
                cx.update(|cx| opened(root, loaded, cx));
            }
        })
        .detach();
    }
}

/// The open vault at `root`'s code state, its git: for what has the folder and not the vault.
pub fn code(root: &Path, cx: &App) -> Option<Entity<CodeModel>> {
    let vaults = cx.try_global::<Vaults>()?;
    vaults.find(root).and_then(|index| vaults.get(index)).map(|open| open.code.clone())
}

pub fn git(root: &Path, cx: &App) -> Option<Entity<Committer>> {
    let vaults = cx.try_global::<Vaults>()?;
    vaults.find(root).and_then(|index| vaults.get(index)).map(|open| open.git.clone())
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
