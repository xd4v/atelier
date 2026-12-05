//! The `+` menu of a pane's strip (`atelier-tabs`): what a new tab can be, a terminal, a file, the
//! task file or an agent, each with its key or what it says at the right.

use atelier_core::agents::Harness;
use gpui::Global;

use crate::keymap::{Command, shown};

/// What a row of the menu opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Terminal,
    File,
    TaskFile,
    Agent(Harness),
}

/// A row: an item (`pick` is `None` when it cannot be chosen), a rule, or a section's label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Item { pick: Option<Pick>, title: String, right: String },
    Rule,
    Label(&'static str),
}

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

/// The menu's rows: Terminal, File…, the task file (named) when there is a task, then the agents,
/// each `not installed` when your terminal would not find it. Until that is known, all are offered.
pub fn rows(task_file: Option<&str>, installed: Option<&[(Harness, bool)]>) -> Vec<Row> {
    let item = |pick, title: &str, right: String| Row::Item { pick: Some(pick), title: title.into(), right };
    let mut rows = vec![
        item(Pick::Terminal, "Terminal", shown(Command::NewTab)),
        item(Pick::File, "File\u{2026}", shown(Command::OpenFile)),
    ];
    rows.extend(task_file.map(|name| item(Pick::TaskFile, "Task file", name.to_string())));
    rows.extend([Row::Rule, Row::Label("agent")]);
    rows.extend(Harness::ALL.into_iter().map(|harness| {
        let found = installed.is_none_or(|installed| installed.contains(&(harness, true)));
        let key = match harness {
            Harness::Claude => shown(Command::NewAgentTab),
            Harness::Pi | Harness::Codex => String::new(),
        };
        match found {
            true => item(Pick::Agent(harness), harness.title(), key),
            false => Row::Item { pick: None, title: harness.title().into(), right: "not installed".into() },
        }
    }));
    rows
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

    fn item(pick: Option<Pick>, title: &str, right: &str) -> Row {
        Row::Item { pick, title: title.into(), right: right.into() }
    }

    #[test]
    fn the_rows_are_the_mockup_s() {
        let found = [(Harness::Claude, true), (Harness::Pi, true), (Harness::Codex, false)];
        let expected = vec![
            item(Some(Pick::Terminal), "Terminal", "\u{2318}T"),
            item(Some(Pick::File), "File\u{2026}", "\u{2318}O"),
            item(Some(Pick::TaskFile), "Task file", "drag-cards.md"),
            Row::Rule,
            Row::Label("agent"),
            item(Some(Pick::Agent(Harness::Claude)), "Claude Code", "\u{2325}\u{2318}T"),
            item(Some(Pick::Agent(Harness::Pi)), "pi", ""),
            item(None, "Codex", "not installed"),
        ];
        assert_eq!(rows(Some("drag-cards.md"), Some(&found)), expected);
    }

    #[test]
    fn no_task_no_task_file_and_agents_are_offered_until_known() {
        let rows = rows(None, None);
        assert!(!rows.iter().any(|row| matches!(row, Row::Item { pick: Some(Pick::TaskFile), .. })));
        let agents: Vec<_> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Item { pick: Some(Pick::Agent(harness)), .. } => Some(*harness),
                _ => None,
            })
            .collect();
        assert_eq!(agents, Harness::ALL);
    }
}
