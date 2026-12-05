//! Which agents your terminal finds, asked once of your login shell off the UI thread: what the new
//! task sheet offers to start.

use atelier_core::agents::Harness;
use gpui::Global;

/// Which agents your terminal finds, once asked (`None` until it answers).
#[derive(Default)]
pub struct Installed(pub Option<Vec<(Harness, bool)>>);

impl Global for Installed {}

/// Asks once which agents your terminal finds (your login shell's PATH, off the UI thread); the
/// task it returns, if this was the first ask, ends once `Installed` says.
pub fn ask_installed(cx: &mut gpui::App) -> Option<gpui::Task<()>> {
    if cx.has_global::<Installed>() {
        return None;
    }
    cx.set_global(Installed(None));
    let shell = std::env::var_os("SHELL").map_or_else(|| std::path::PathBuf::from("/bin/zsh"), Into::into);
    // Tests never run your login shell: its startup files are yours, and slow to read.
    let shell = if cfg!(test) { std::path::PathBuf::from("/bin/sh") } else { shell };
    let finding = cx.background_executor().spawn(async move { atelier_core::connect::installed(&shell) });
    Some(cx.spawn(async move |cx| {
        let found = finding.await;
        cx.update(|cx| cx.set_global(Installed(Some(found))));
    }))
}

/// The agents a new task can start with: those your terminal finds, every one until that is known.
pub fn offered(installed: Option<&[(Harness, bool)]>) -> Vec<Harness> {
    let found = |harness: &Harness| installed.is_none_or(|installed| installed.contains(&(*harness, true)));
    Harness::ALL.into_iter().filter(found).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_task_offers_the_agents_this_mac_has_or_all_until_known() {
        assert_eq!(offered(None), Harness::ALL);
        let found = [(Harness::Claude, false), (Harness::Pi, true), (Harness::Codex, true)];
        assert_eq!(offered(Some(&found)), [Harness::Pi, Harness::Codex]);
    }
}
