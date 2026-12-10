//! The vaults the app has open (decisions.md §4 Several vaults, `docs/plans/multi-vault.md`): each
//! one thing, everything live about it (its files, agents, git, code state, and its workspace once
//! a window has shown it), found by its folder. A vault not on screen still follows its files,
//! commits, syncs and hears its agents.

use std::path::{Path, PathBuf};

use atelier_core::agents::Lit;
use atelier_core::protocol::Refusal;
use atelier_core::settings::KnownVault;
use atelier_core::vault::Vault;
use gpui::{AnyWindowHandle, App, AppContext, Entity, Global, SharedString, Window};

use crate::code_model::CodeModel;
use crate::vault_git::Committer;
use crate::vault_model::{Entered, VaultModel};
use crate::workspace::Workspace;
use atelier_core::machine::Machine;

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
    /// Tasks landed while its workspace is being made behind the window, handed to it once it is.
    pub arriving: Option<Vec<Entered>>,
}

/// Every vault the app has open, in the order opened; the vaults this Mac knows, in the
/// switcher's order; and the one the window shows.
#[derive(Default)]
pub struct Vaults {
    open: Vec<Open>,
    known: Vec<KnownVault>,
    /// Each known vault's real path, in the same order: what an open vault's folder is matched
    /// against, read once, never on a frame.
    real: Vec<PathBuf>,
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

    /// Where the vault settings name `path` is among this Mac's vaults.
    fn known_at(&self, path: &Path) -> Option<usize> {
        self.known.iter().position(|vault| vault.path == path)
    }

    /// The vault the window shows.
    pub fn shown(&self) -> Option<&Open> {
        self.shown.and_then(|shown| self.open.get(shown))
    }

    /// Where the vault at `root` (its real path) is in the list.
    pub fn find(&self, root: &Path) -> Option<usize> {
        self.open.iter().position(|open| open.root == root)
    }
}

/// The work folders whose links moves left were taken away this launch.
#[derive(Default)]
struct Swept(std::collections::HashSet<PathBuf>);

impl gpui::Global for Swept {}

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
    let done = done_tasks(&vault);
    let model = cx.new(|cx| VaultModel::new(root.clone(), vault, cx));
    cx.subscribe(&model, |model, entered: &Entered, cx| arrived_behind(&model, entered, cx)).detach();
    let git = cx.new(|cx| Committer::new(model.clone(), cx));
    let machine = machine_for(&root);
    // The links moves left for what ran in their tasks' old folders (`task_folder::move_task`): what
    // ran there ended with the Atelier that started it. Once a launch for each work folder, so a
    // vault added later never takes one another's agents still use.
    if cx.default_global::<Swept>().0.insert(machine.work.clone()) {
        let work = machine.work.clone();
        cx.background_executor().spawn(async move { atelier_core::task_folder::sweep_links(&work) }).detach();
    }
    let code = cx.new(|cx| CodeModel::new(machine.work.clone(), machine.clones.clone(), root.clone(), done, cx));
    // Mutable through GPUI, which tells what follows the list (the switcher).
    let vaults = cx.default_global::<Vaults>();
    vaults.open.push(Open { root, model, git, code, machine, workspace: None, notes, arriving: None });
    vaults.open.len() - 1
}

/// Each board's tasks in its last column, with their board and repos: what they brought is looked
/// for in git when nothing of it is kept (`core::kept::backfill`).
fn done_tasks(vault: &Vault) -> Vec<(String, atelier_core::task::TaskId, Vec<String>)> {
    vault
        .boards()
        .flat_map(|board| {
            let done = board.config().done().unwrap_or_default();
            let there = board.tasks().filter(move |task| board.column_of(task) == done);
            there.map(|task| (board.name().to_string(), task.id.clone(), task.repos.clone()))
        })
        .collect()
}

/// A task landed in a column of a vault no window has shown yet: its workspace is made behind the
/// window, on the place it last had, to run the column's hooks as any vault's (asking waits until
/// it is shown). A vault with a workspace hears its own.
fn arrived_behind(model: &Entity<VaultModel>, entered: &Entered, cx: &mut App) {
    let root = model.read(cx).root().to_path_buf();
    // Read first: a vault with its workspace, nearly always, changes nothing here.
    let Some(vaults) = cx.try_global::<Vaults>() else { return };
    let Some(at) = vaults.find(&root).filter(|at| vaults.get(*at).is_some_and(|open| open.workspace.is_none())) else {
        return;
    };
    let Some(handle) = vaults.all().iter().find_map(|open| open.workspace.as_ref().map(|(handle, _)| *handle)) else {
        return;
    };
    let Some(open) = cx.global_mut::<Vaults>().get_mut(at) else { return };
    // Being made: this one waits with the others.
    if let Some(arriving) = &mut open.arriving {
        return arriving.push(entered.clone());
    }
    open.arriving = Some(vec![entered.clone()]);
    let (model, machine) = (model.clone(), open.machine.clone());
    let reading = cx.background_executor().spawn({
        let root = root.clone();
        async move { atelier_core::windows::load(&root).ok().and_then(|saved| saved.into_iter().next()) }
    });
    cx.spawn(async move |cx| {
        let start = reading.await;
        let made = handle.update(cx, |_, window, cx| {
            let workspace = cx.new(|cx| Workspace::behind(model, machine, start, window, cx));
            let vaults = cx.global_mut::<Vaults>();
            let Some(open) = vaults.find(&root).and_then(|at| vaults.get_mut(at)) else { return };
            open.workspace = Some((handle, workspace.clone()));
            let arrived = open.arriving.take().unwrap_or_default();
            workspace.update(cx, |workspace, cx| {
                for entered in &arrived {
                    workspace.entered(entered, window, cx);
                }
            });
        });
        // The window gone meanwhile: what waited goes with it, and the next landing tries again
        // rather than waiting behind it for good.
        if made.is_err() {
            cx.update(|cx| {
                let vaults = cx.global_mut::<Vaults>();
                if let Some(open) = vaults.find(&root).and_then(|at| vaults.get_mut(at)) {
                    open.arriving = None;
                }
            });
        }
    })
    .detach();
}

/// This Mac's vaults, in the switcher's order, and where they are remembered: at launch.
pub fn know(known: Vec<KnownVault>, settings: Option<PathBuf>, cx: &mut App) {
    let real = known.iter().map(|vault| vault.path.canonicalize().unwrap_or_else(|_| vault.path.clone())).collect();
    let vaults = cx.default_global::<Vaults>();
    (vaults.known, vaults.real, vaults.settings) = (known, real, settings);
}

/// The vault at `root` as the switcher names it, else after its folder: matched against the
/// real paths read at launch, as it is drawn on a frame.
pub fn display_name(root: &Path, cx: &App) -> String {
    let named = cx.try_global::<Vaults>().and_then(|vaults| {
        let at = vaults.known.iter().zip(&vaults.real).position(|(vault, real)| vault.path == root || real == root)?;
        Some(vaults.known[at].name.clone())
    });
    named.unwrap_or_else(|| atelier_core::settings::name_of(root))
}

/// This Mac's vaults' real paths: what is known already, not added twice.
pub fn reals(cx: &App) -> Vec<PathBuf> {
    cx.try_global::<Vaults>().map(|vaults| vaults.real.clone()).unwrap_or_default()
}

/// Where this Mac remembers its vaults, when it does (not with ATELIER_VAULT).
pub fn settings_file(cx: &App) -> Option<PathBuf> {
    cx.try_global::<Vaults>().and_then(|vaults| vaults.settings.clone())
}

/// A vault added (Add vault…, remembered already): known from now, in the switcher, and shown.
pub fn added(root: &Path, name: &str, window: &mut Window, cx: &mut App) {
    let real = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let vaults = cx.default_global::<Vaults>();
    if !vaults.real.contains(&real) {
        vaults.known.push(KnownVault { name: name.to_string(), path: root.to_path_buf() });
        vaults.real.push(real);
    }
    switch(root, window, cx);
}

/// This Mac's vaults but the one shown, as Go to lists them (`atelier-go-to`): each one's boards
/// and agents waiting on you, as its open model says (one not open yet says none).
pub fn others(cx: &App) -> Vec<atelier_core::goto::OtherVault> {
    let Some(vaults) = cx.try_global::<Vaults>() else { return Vec::new() };
    let shown = vaults.shown().map(|open| open.root.clone());
    vaults
        .known
        .iter()
        .zip(&vaults.real)
        .filter(|(_, real)| Some(*real) != shown.as_ref())
        .map(|(known, real)| {
            let open = vaults.find(real).and_then(|at| vaults.get(at));
            let boards = open.map_or(0, |open| open.model.read(cx).vault().boards().count());
            let waiting = open.map_or(0, |open| open.model.read(cx).agents().read(cx).agents().counts().1);
            atelier_core::goto::OtherVault { name: known.name.clone(), path: known.path.clone(), boards, waiting }
        })
        .collect()
}

/// Open a folder… (`atelier-vault-menu`): a vault, or an empty folder made one; this Mac knows
/// it, named after its folder, and the window switches to it. A folder holding other files is
/// not made one: said in the status bar.
pub fn open_folder(folder: PathBuf, window: &mut Window, cx: &mut App) {
    let settings = settings_file(cx);
    let making = cx.background_executor().spawn(async move {
        atelier_core::ops::create_vault(&folder, crate::first_run::FIRST_BOARD).map_err(|e| e.to_string())?;
        let name = atelier_core::settings::name_of(&folder);
        if let Some(settings) = settings {
            atelier_core::settings::remember(&settings, &folder, Some(&name))
                .map_err(|e| format!("the vault is there, but this Mac could not remember it: {e}"))?;
        }
        Ok::<_, String>((folder, name))
    });
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let made = making.await;
        let _ = handle.update(cx, |_, window, cx| {
            match made {
                Ok((root, name)) => added(&root, &name, window, cx),
                Err(why) => say(why, cx),
            }
            window.refresh();
        });
    })
    .detach();
}

/// Removes the vault at `path` (as settings name it) from Atelier: forgotten, its folder left
/// where it is. Everything live about it goes, its spaces' programs hung up as a closed pane's
/// are; shown, the window shows the next vault first. The last vault stays.
pub fn remove(path: &Path, window: &mut Window, cx: &mut App) {
    let Some(vaults) = cx.try_global::<Vaults>() else { return };
    let Some(at) = vaults.known_at(path) else { return };
    let Some(next) = next_after(vaults.known.len(), at).map(|next| vaults.known[next].path.clone()) else { return };
    let real = vaults.real[at].clone();
    if vaults.shown().is_some_and(|shown| shown.root == real) {
        switch(&next, window, cx);
    }
    let vaults = cx.default_global::<Vaults>();
    vaults.known.remove(at);
    vaults.real.remove(at);
    if let Some(workspace) = vaults.find(&real).and_then(|open| vaults.open[open].workspace.clone()) {
        // Nothing typed is lost with it: its task files save, as closing their tabs does.
        workspace.1.update(cx, |workspace, cx| workspace.save_files(cx));
    }
    let vaults = cx.default_global::<Vaults>();
    if let Some(open) = vaults.find(&real) {
        // What the window shows is found again by its folder once it has switched.
        vaults.shown =
            vaults.shown.filter(|shown| *shown != open).map(|shown| if shown > open { shown - 1 } else { shown });
        vaults.open.remove(open);
    }
    if let Some(settings) = vaults.settings.clone() {
        let forgotten = path.to_path_buf();
        let writing =
            cx.background_executor().spawn(async move { atelier_core::settings::forget(&settings, &forgotten) });
        cx.spawn(async move |cx| {
            if let Err(e) = writing.await {
                cx.update(|cx| say(format!("this Mac could not forget the vault: {e}"), cx));
            }
        })
        .detach();
    }
}

/// Renames the vault at `path`: in the switcher at once, in settings off the UI thread.
pub fn rename(path: &Path, name: &str, cx: &mut App) {
    let name = name.trim();
    let vaults = cx.default_global::<Vaults>();
    let Some(known) = vaults.known.iter_mut().find(|vault| vault.path == path) else { return };
    if name.is_empty() || known.name == name {
        return;
    }
    known.name = name.to_string();
    if let Some(settings) = vaults.settings.clone() {
        let (renamed, name) = (path.to_path_buf(), name.to_string());
        let writing =
            cx.background_executor().spawn(async move { atelier_core::settings::rename(&settings, &renamed, &name) });
        cx.spawn(async move |cx| {
            if let Err(e) = writing.await {
                cx.update(|cx| say(format!("this Mac could not keep the vault's new name: {e}"), cx));
            }
        })
        .detach();
    }
}

/// The vault at `from` in the switcher's order, let go at `slot` (the gap before the vault there):
/// this Mac's vaults in their new order at once, their keys with them (the menu, ⌃⌘1 to ⌃⌘9);
/// written to settings off the UI thread. Where it was, nothing is written; an order that cannot
/// be written goes back, and says why.
pub fn reorder(from: usize, slot: usize, cx: &mut App) {
    let vaults = cx.default_global::<Vaults>();
    let Some(to) = atelier_core::settings::moved_to(from, slot, vaults.known.len()) else { return };
    let before = order_of(vaults);
    let known = vaults.known.remove(from);
    vaults.known.insert(to, known);
    let real = vaults.real.remove(from);
    vaults.real.insert(to, real);
    let Some(settings) = vaults.settings.clone() else { return };
    let written = order_of(vaults);
    let order = written.clone();
    let writing = cx.background_executor().spawn(async move { atelier_core::settings::order(&settings, &order) });
    cx.spawn(async move |cx| {
        if let Err(e) = writing.await {
            cx.update(|cx| {
                let vaults = cx.default_global::<Vaults>();
                // Unless another drop has ordered them since: that one is what you see.
                if order_of(vaults) == written {
                    put_in_order(vaults, &before);
                }
                say(format!("this Mac could not keep the vaults' order: {e}"), cx);
            });
        }
    })
    .detach();
}

/// This Mac's vaults' folders, in the switcher's order.
fn order_of(vaults: &Vaults) -> Vec<PathBuf> {
    vaults.known.iter().map(|vault| vault.path.clone()).collect()
}

/// This Mac's vaults in `order` (by folder), each with its real path; one it does not name (added
/// since) keeps its place after them.
fn put_in_order(vaults: &mut Vaults, order: &[PathBuf]) {
    let mut both: Vec<_> = vaults.known.drain(..).zip(vaults.real.drain(..)).collect();
    both.sort_by_key(|(known, _)| atelier_core::settings::place_in(order, &known.path));
    (vaults.known, vaults.real) = both.into_iter().unzip();
}

/// What removing a vault needs: its name, its real path, and its agents and git when it is open.
pub struct Removing {
    pub name: String,
    pub real: PathBuf,
    pub agents: Option<Entity<crate::agents_model::AgentsModel>>,
    pub git: Option<Entity<Committer>>,
}

/// What removing the vault at `path` (as settings name it) needs.
pub fn removing(path: &Path, cx: &App) -> Option<Removing> {
    let vaults = cx.try_global::<Vaults>()?;
    let at = vaults.known_at(path)?;
    let real = vaults.real[at].clone();
    let open = vaults.find(&real).and_then(|open| vaults.get(open));
    let agents = open.map(|open| open.model.read(cx).agents().clone());
    Some(Removing { name: vaults.known[at].name.clone(), real, agents, git: open.map(|open| open.git.clone()) })
}

/// A known vault's real path, from its path as settings name it.
pub fn real_of(path: &Path, cx: &App) -> Option<PathBuf> {
    let vaults = cx.try_global::<Vaults>()?;
    vaults.known_at(path).and_then(|at| vaults.real.get(at)).cloned()
}

/// Says what went wrong with the vaults (remembering the one shown, showing one in Finder).
pub fn say(trouble: String, cx: &mut App) {
    cx.default_global::<Vaults>().trouble = Some(trouble.into());
    cx.refresh_windows();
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
    if !vaults.real.contains(&root) {
        let name = atelier_core::settings::name_of(&root);
        vaults.known.push(KnownVault { name, path: root.clone() });
        vaults.real.push(root);
    }
    let before = vaults.shown.replace(index).filter(|before| *before != index);
    if let Some(left) = before.and_then(|before| vaults.open.get(before)).map(|open| open.model.clone()) {
        let agents = left.read(cx).agents().clone();
        agents.update(cx, |agents, cx| agents.look(None, cx));
    }
    // Banners and the badge are the shown vault's (§4 Several vaults).
    crate::notifications::follow(cx);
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
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if let Some(index) = cx.default_global::<Vaults>().find(&real) {
        return show(index, path, window, cx);
    }
    // Not open yet (switched to before it opened behind): its files read off the UI thread first.
    let (handle, path) = (window.window_handle(), path.to_path_buf());
    let reading = cx.background_executor().spawn({
        let real = real.clone();
        async move { Vault::load(&real) }
    });
    cx.spawn(async move |cx| {
        let loaded = reading.await;
        cx.update(|cx| {
            let index = opened(real, loaded, cx);
            let _ = cx.update_window(handle, |_, window, cx| show(index, &path, window, cx));
        });
    })
    .detach();
}

/// The window shows the open vault at `index`, known to settings as `path`.
fn show(index: usize, path: &Path, window: &mut Window, cx: &mut App) {
    let vaults = cx.global::<Vaults>();
    if vaults.shown == Some(index) {
        return;
    }
    let root = vaults.open[index].root.clone();
    // Its root replaced, the keyboard would point at nothing drawn: kept for its return.
    let leaving = vaults.shown().and_then(|open| open.workspace.as_ref()).map(|(_, workspace)| workspace.clone());
    let keyboard = window.focused(cx);
    if let Some(settings) = vaults.settings.clone() {
        // As settings name it, so it is the vault they know, not a second one by another path.
        let remembered = path.to_path_buf();
        let writing = cx
            .background_executor()
            .spawn(async move { atelier_core::settings::remember(&settings, &remembered, None) });
        cx.spawn(async move |cx| {
            if let Err(e) = writing.await {
                cx.update(|cx| say(format!("which vault is shown is not kept for next time: {e}"), cx));
            }
        })
        .detach();
    }
    // Once what asked for it is done (a workspace, Go to's): the window's root is what draws it.
    window.defer(cx, move |window, cx| {
        if let Some(leaving) = leaving {
            leaving.update(cx, |workspace, cx| workspace.hidden(keyboard, cx));
        }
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
/// This Mac's clones changed (one linked, for any vault): each open vault follows them from now.
pub fn clones_changed(cx: &mut App) {
    let codes: Vec<Entity<CodeModel>> = cx
        .try_global::<Vaults>()
        .map(|vaults| vaults.all().iter().map(|open| open.code.clone()).collect())
        .unwrap_or_default();
    for code in codes {
        code.update(cx, |code, cx| code.clones_changed(cx));
    }
}

pub fn code(root: &Path, cx: &App) -> Option<Entity<CodeModel>> {
    let vaults = cx.try_global::<Vaults>()?;
    vaults.find(root).and_then(|index| vaults.get(index)).map(|open| open.code.clone())
}

pub fn git(root: &Path, cx: &App) -> Option<Entity<Committer>> {
    let vaults = cx.try_global::<Vaults>()?;
    vaults.find(root).and_then(|index| vaults.get(index)).map(|open| open.git.clone())
}

/// What the switcher's menu knows of an open vault: its agents working and waiting on you.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Live {
    pub working: usize,
    pub waiting: usize,
}

/// A row of the switcher's menu (`atelier-vault-menu`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRow {
    pub name: String,
    pub path: PathBuf,
    pub current: bool,
    /// A dot an agent, working ones first, as the sidebar's.
    pub dots: Vec<Lit>,
    /// The key that switches to it (`⌃⌘2`), but for the current one.
    pub key: Option<String>,
}

/// The menu's rows: this Mac's vaults, in the switcher's order, each with what `live` says of it
/// (a vault not open yet says nothing), the `current` one checked, the others with their key.
pub fn menu_rows(known: &[KnownVault], live: &dyn Fn(&Path) -> Option<Live>, current: Option<&Path>) -> Vec<MenuRow> {
    use crate::keymap::Command::*;
    let keys = [Vault1, Vault2, Vault3, Vault4, Vault5, Vault6, Vault7, Vault8, Vault9];
    known
        .iter()
        .enumerate()
        .map(|(at, vault)| {
            let said = live(&vault.path).unwrap_or_default();
            let current = current == Some(vault.path.as_path());
            let dots = [Lit::Working].repeat(said.working).into_iter().chain([Lit::Waiting].repeat(said.waiting));
            MenuRow {
                name: vault.name.clone(),
                path: vault.path.clone(),
                current,
                dots: dots.collect(),
                key: keys.get(at).filter(|_| !current).map(|key| crate::keymap::shown(*key)),
            }
        })
        .collect()
}

/// The vault shown once the one at `removed` of this Mac's (in the switcher's order) is removed:
/// the next, else the one before; none when it was the last.
pub fn next_after(count: usize, removed: usize) -> Option<usize> {
    match removed + 1 < count {
        true => Some(removed + 1),
        false => removed.checked_sub(1),
    }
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

/// This Mac's, for the vault at `root`; in tests, all of it in the vault: a test never reads or
/// writes the real clones and hooks, finds clones in the real home folder, or runs your shell's
/// configuration.
fn machine_for(root: &Path) -> Machine {
    let machine = Machine::here(root);
    #[cfg(test)]
    let machine = Machine {
        clones: root.join("clones.json"),
        hooks_shell: vec!["/bin/sh".into(), "-c".into()],
        hook_defaults: root.join("hooks.yml"),
        found_in: None,
        ..machine
    };
    machine
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vault_opened_in_a_test_never_reaches_this_mac_s_own_files() {
        // Its clones, its hooks and where clones are found: in the vault, never the real home.
        let root = Path::new("/tmp/a-vault");
        let machine = machine_for(root);
        assert!(machine.clones.starts_with(root) && machine.hook_defaults.starts_with(root), "{machine:?}");
        assert_eq!(machine.found_in, None);
        assert_eq!(machine.hooks_shell, ["/bin/sh", "-c"], "not your login shell");
    }

    #[gpui::test]
    fn the_links_moves_left_go_as_a_vault_opens(cx: &mut gpui::TestAppContext) {
        // What ran in them ended with the Atelier that moved their tasks.
        let vault = crate::test_support::TempDir::vault(&[("boards/web/fix.md", "---\nstatus: todo\n---\n")]);
        let work = vault.0.join("work");
        std::fs::create_dir_all(work.join("web/fix")).unwrap();
        std::fs::create_dir_all(work.join("core")).unwrap();
        std::os::unix::fs::symlink("../web/fix", work.join("core/fix")).unwrap();
        cx.update(|cx| open(&vault.0, cx));
        let swept = crate::test_support::until(|| {
            cx.run_until_parked();
            work.join("core/fix").symlink_metadata().is_err()
        });
        assert!(swept && work.join("web/fix").is_dir());
    }

    #[gpui::test]
    fn a_done_task_s_row_says_what_it_brought_its_branch_landed_and_its_worktree_gone(cx: &mut gpui::TestAppContext) {
        use crate::test_support::Run;
        let vault = crate::test_support::TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, done]\n"),
            ("boards/b/landed.md", "---\nstatus: done\nrepos: [github.com/org/api]\n---\n# Landed\n"),
        ]);
        // Done before Atelier kept anything: fast-forwarded into main, its worktree long gone.
        let clone = vault.0.join("src/api");
        std::fs::create_dir_all(&clone).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&clone)
                .args(["-c", "user.name=T", "-c", "user.email=t@x", "-c", "init.defaultBranch=main"])
                .args(args)
                .run();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-q"]);
        std::fs::write(clone.join("README"), "x\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "first"]);
        git(&["checkout", "-q", "-b", "task/landed"]);
        std::fs::write(clone.join("README"), "x\ny\n").unwrap();
        git(&["commit", "-q", "-am", "y"]);
        git(&["checkout", "-q", "main"]);
        git(&["merge", "-q", "--ff-only", "task/landed"]);
        let clones = [("github.com/org/api".to_string(), clone.clone())].into();
        atelier_core::task_folder::save_clones(&vault.0.join("clones.json"), &clones).unwrap();
        let at = cx.update(|cx| open(&vault.0, cx));
        let model = cx.update(|cx| cx.global::<Vaults>().get(at).unwrap().model.clone());
        let (timeline, cx) =
            cx.add_window_view(|window, cx| crate::timeline::TimelineView::new(model, "b".into(), window, cx));
        let task = atelier_core::task::TaskId::parse("landed").unwrap();
        let code = |cx: &mut gpui::VisualTestContext| timeline.read_with(cx, |view, _| view.code_shown(&task));
        let said = crate::test_support::until(|| {
            cx.run_until_parked();
            code(cx).is_some()
        });
        assert!(said, "found in git after the row was laid out, and shown");
        assert_eq!(code(cx).as_deref(), Some("+1"));
    }

    #[gpui::test]
    fn a_vault_is_named_as_the_switcher_names_it_by_any_of_its_paths(cx: &mut gpui::TestAppContext) {
        let dir = crate::test_support::TempDir::new();
        let real = dir.0.join("notes-vault");
        std::fs::create_dir_all(&real).unwrap();
        let link = dir.0.join("linked");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        cx.update(|cx| {
            know(vec![KnownVault { name: "notes".into(), path: link.clone() }], None, cx);
            assert_eq!(display_name(&link, cx), "notes", "by the path it was added by");
            assert_eq!(display_name(&real.canonicalize().unwrap(), cx), "notes", "by its real path");
            assert_eq!(display_name(&dir.0.join("other"), cx), "other", "unknown: after its folder");
        });
    }

    #[test]
    fn the_menu_lists_this_mac_s_vaults_with_their_agents_and_the_current_one_checked() {
        let known = |name: &str, path: &str| KnownVault { name: name.into(), path: path.into() };
        let known = [
            known("personal", "/Users/me/Atelier"),
            known("whimsical", "/Users/me/Work/whimsical-vault"),
            known("oss", "/Users/me/Code/oss-vault"),
        ];
        let live = |path: &Path| match path.to_str() {
            Some("/Users/me/Atelier") => Some(Live { working: 3, waiting: 4 }),
            Some("/Users/me/Work/whimsical-vault") => Some(Live { working: 0, waiting: 1 }),
            _ => None,
        };
        let rows = menu_rows(&known, &live, Some(Path::new("/Users/me/Atelier")));
        let shown: Vec<(&str, usize, Option<&str>, bool)> =
            rows.iter().map(|r| (r.name.as_str(), r.dots.len(), r.key.as_deref(), r.current)).collect();
        assert_eq!(
            shown,
            [
                ("personal", 7, None, true),
                ("whimsical", 1, Some("\u{2303}\u{2318}2"), false),
                ("oss", 0, Some("\u{2303}\u{2318}3"), false),
            ],
            "`atelier-vault-menu`: its name, a dot an agent, its key; the current one checked"
        );
        assert_eq!(rows[0].dots[..4], [Lit::Working, Lit::Working, Lit::Working, Lit::Waiting], "working first");
        let many: Vec<KnownVault> =
            (0..12).map(|n| KnownVault { name: format!("v{n}"), path: format!("/v/{n}").into() }).collect();
        let keys = menu_rows(&many, &|_| None, None).iter().filter(|row| row.key.is_some()).count();
        assert_eq!(keys, 9, "nine keys at most");
    }

    #[test]
    fn removing_the_vault_shown_shows_the_next_else_the_one_before() {
        assert_eq!(next_after(3, 0), Some(1), "the next");
        assert_eq!(next_after(3, 1), Some(2));
        assert_eq!(next_after(3, 2), Some(1), "the last: the one before");
        assert_eq!(next_after(1, 0), None, "the only one stays");
    }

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
