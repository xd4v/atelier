//! This Mac's preferences (Settings › Boards, `atelier-settings-boards`), read where they apply:
//! a move asking before its hooks, a task arriving in a column with a layout, an agent started.
//! Kept in `settings.json` with this Mac's vaults; saved off the UI thread, one write at a time.

use std::path::PathBuf;

use atelier_core::settings::{Agents, Boards};
use gpui::App;

#[derive(Default)]
struct Prefs {
    boards: Boards,
    agents: Agents,
    /// Settings › Shortcuts: the keys you chose, by name, as the file keeps them.
    keys: Vec<(String, String)>,
    /// Where they are kept; `None`: not kept (no home folder).
    file: Option<PathBuf>,
    /// A write under way, and whether another was asked for meanwhile.
    writing: bool,
    again: bool,
    trouble: Option<String>,
}

impl gpui::Global for Prefs {}

/// What this Mac's settings say, at launch.
pub fn know(boards: Boards, file: Option<PathBuf>, cx: &mut App) {
    let keys = crate::keymap::names(&crate::keymap::chosen());
    cx.set_global(Prefs { boards, keys, file, ..Prefs::default() });
}

/// Settings › Boards as they stand: the defaults before any are known.
pub fn boards(cx: &App) -> Boards {
    cx.try_global::<Prefs>().map(|prefs| prefs.boards).unwrap_or_default()
}

/// Why the last write of them failed, until one works.
pub fn trouble(cx: &App) -> Option<String> {
    cx.try_global::<Prefs>().and_then(|prefs| prefs.trouble.clone())
}

/// Redraws `V` whenever they change, or a write of them ends.
pub fn observe<V: 'static>(cx: &mut gpui::Context<V>) -> gpui::Subscription {
    cx.observe_global::<Prefs>(|_, cx| cx.notify())
}

/// Settings › Agents as they stand: the defaults before any are known.
pub fn agents(cx: &App) -> Agents {
    cx.try_global::<Prefs>().map(|prefs| prefs.agents).unwrap_or_default()
}

/// What this Mac's settings say of agents, at launch.
pub fn know_agents(agents: Agents, cx: &mut App) {
    cx.default_global::<Prefs>().agents = agents;
}

/// Sets Settings › Agents: here at once (the app refuses what is off), then written, for the next
/// agent's `atl mcp` to read.
pub fn set_agents(agents: Agents, cx: &mut App) {
    cx.default_global::<Prefs>().agents = agents;
    write(cx);
}

/// Sets Settings › Boards: here at once, then written off the UI thread (`write`).
pub fn set_boards(boards: Boards, cx: &mut App) {
    cx.default_global::<Prefs>().boards = boards;
    write(cx);
}

/// Sets Settings › Shortcuts' keys: bound at once, every screen saying them, then written.
pub fn set_keys(chosen: Vec<(crate::keymap::Command, String)>, cx: &mut App) {
    cx.default_global::<Prefs>().keys = crate::keymap::names(&chosen);
    crate::keymap::choose(chosen);
    crate::keymap::apply(crate::command_action, cx);
    crate::set_menus(cx);
    write(cx);
}

/// Writes them off the UI thread, one write at a time: one asked for meanwhile writes what they
/// are by then, so the last word is the one kept.
fn write(cx: &mut App) {
    let prefs = cx.default_global::<Prefs>();
    if prefs.writing {
        prefs.again = true;
        return;
    }
    let Some(file) = prefs.file.clone() else { return };
    prefs.writing = true;
    let mut mine = (prefs.boards, prefs.agents, prefs.keys.clone());
    cx.spawn(async move |cx| {
        loop {
            let (file, (boards, agents, keys)) = (file.clone(), mine.clone());
            let written = cx
                .background_executor()
                .spawn(async move {
                    atelier_core::settings::set_boards(&file, boards)?;
                    atelier_core::settings::set_agents(&file, agents)?;
                    atelier_core::settings::set_keys(&file, &keys)
                })
                .await;
            let next = cx.update(|cx| {
                let prefs = cx.global_mut::<Prefs>();
                prefs.trouble = written.err().map(|why| format!("Settings could not be saved: {why}"));
                prefs.writing = std::mem::take(&mut prefs.again);
                prefs.writing.then(|| (prefs.boards, prefs.agents, prefs.keys.clone()))
            });
            match next {
                Some(newer) => mine = newer,
                None => break,
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use gpui::TestAppContext;

    fn confirming(on: bool) -> Boards {
        Boards { confirm_hooks: on, ..Boards::default() }
    }

    #[gpui::test]
    fn the_last_word_is_kept_and_a_write_that_fails_is_said_until_one_works(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let file = dir.0.join("settings.json");
        cx.update(|cx| {
            know(Boards::default(), Some(file.clone()), cx);
            set_boards(confirming(false), cx);
            set_boards(confirming(true), cx);
            set_boards(confirming(false), cx);
            set_boards(confirming(true), cx);
        });
        cx.run_until_parked();
        let kept = atelier_core::settings::load(&file).unwrap().boards;
        assert_eq!(kept, confirming(true), "written while the first was under way");
        std::fs::write(dir.0.join("blocked"), "a file, not a folder").unwrap();
        cx.update(|cx| {
            know(Boards::default(), Some(dir.0.join("blocked/settings.json")), cx);
            set_boards(confirming(false), cx);
        });
        cx.run_until_parked();
        assert!(cx.update(|cx| trouble(cx)).is_some_and(|why| why.starts_with("Settings could not be saved")));
        cx.update(|cx| {
            cx.global_mut::<Prefs>().file = Some(file.clone());
            set_boards(confirming(false), cx);
        });
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| trouble(cx)), None, "cleared once a write works");
        assert_eq!(cx.update(|cx| boards(cx)), confirming(false));
    }
}
