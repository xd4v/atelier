//! Removing a vault from Atelier (decisions.md §4 Several vaults, `mockups/atelier-vault-remove.html`):
//! Atelier forgets it, its folder stays. The sheet says what stays on disk, the agents it would
//! stop and what it has not pushed, each line only when it has something to say.

use std::path::Path;

use gpui::prelude::*;
use gpui::{App, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window, div, px};

use crate::agents_model::AgentsModel;
use crate::delete_sheet::ConfirmDelete;
use crate::dot::{DotState, dot};
use crate::form::{self, Cancel};
use crate::keymap::{self, Command, Scope};
use crate::theme::{colour, layout, text};

/// `~/Work/whimsical-vault, with git`: what stays on disk.
pub fn stays_words(folder: &Path, home: Option<&Path>, git: bool) -> String {
    let folder = atelier_core::paths::tilde(folder, home);
    if git { format!("{folder}, with git") } else { folder }
}

/// `1 waiting on you · it will be stopped`; nothing with no agent.
pub fn agents_words(working: usize, waiting: usize) -> Option<String> {
    let parts: Vec<String> = [
        (working > 0).then(|| format!("{working} working")),
        (waiting > 0).then(|| format!("{waiting} waiting on you")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let they = if working + waiting == 1 { "it" } else { "they" };
    (!parts.is_empty()).then(|| format!("{} \u{b7} {they} will be stopped", parts.join(", ")))
}

/// `2 changes`; nothing when all is pushed.
pub fn unpushed_words(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 change".into()),
        n => Some(format!("{n} changes")),
    }
}

/// What the sheet asks of its window.
pub enum RemoveChoice {
    Remove,
    PushFirst,
    Cancel,
}

impl EventEmitter<RemoveChoice> for RemoveVaultSheet {}

pub struct RemoveVaultSheet {
    name: String,
    /// What stays on disk, once read (its folder, with git or not).
    stays: Option<String>,
    agents: Entity<AgentsModel>,
    /// What it has not pushed, once counted; `None` while counting (or pushing).
    unpushed: Option<usize>,
    pushing: bool,
    focus: FocusHandle,
    _agents: Subscription,
}

impl RemoveVaultSheet {
    pub fn new(name: String, agents: Entity<AgentsModel>, cx: &mut Context<Self>) -> RemoveVaultSheet {
        let followed = cx.observe(&agents, |_, _, cx| cx.notify());
        RemoveVaultSheet {
            name,
            stays: None,
            agents,
            unpushed: None,
            pushing: false,
            focus: cx.focus_handle(),
            _agents: followed,
        }
    }

    /// What was read off the UI thread: what stays on disk, what is not pushed.
    pub fn read(&mut self, stays: String, unpushed: usize, cx: &mut Context<Self>) {
        (self.stays, self.unpushed, self.pushing) = (Some(stays), Some(unpushed), false);
        cx.notify();
    }

    /// "push first": its sync under way, counted again once done.
    pub fn pushing(&mut self, cx: &mut Context<Self>) {
        self.pushing = true;
        cx.notify();
    }
}

impl Focusable for RemoveVaultSheet {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for RemoveVaultSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let (working, waiting) = self.agents.read(cx).agents().counts();
        let reduce_motion = cx.reduce_motion();
        let agents = agents_words(working, waiting).map(|words| {
            let state = if waiting > 0 { DotState::Waiting } else { DotState::Thinking };
            form::dialog_line(
                "agents",
                div()
                    .debug_selector(|| "remove-vault-agents".into())
                    .flex()
                    .items_center()
                    .gap(px(layout::STATUS_DOT_GAP))
                    .child(dot(state, "remove-vault-dot", reduce_motion))
                    .child(words),
            )
        });
        let unpushed = match (self.pushing, self.unpushed.and_then(unpushed_words)) {
            (true, _) => Some(form::dialog_line(
                "not pushed",
                div().debug_selector(|| "remove-vault-pushing".into()).child("pushing\u{2026}"),
            )),
            (false, Some(words)) => Some(form::dialog_line(
                "not pushed",
                div().debug_selector(|| "remove-vault-unpushed".into()).flex().child(format!("{words} \u{b7} ")).child(
                    div()
                        .id("remove-vault-push")
                        .debug_selector(|| "remove-vault-push".into())
                        .cursor_pointer()
                        .text_color(colour::YOU)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(RemoveChoice::PushFirst)))
                        .child("push first"),
                ),
            )),
            (false, None) => None,
        };
        let lines = form::dialog_lines()
            .child(form::dialog_line("stays on disk", self.stays.clone().unwrap_or_default()))
            .children(agents)
            .children(unpushed);
        let cancel = form::cancel_button("remove-vault-cancel")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(RemoveChoice::Cancel)));
        let remove =
            form::solid_button("remove-vault-confirm", "Remove vault", Some(keymap::shown(Command::ConfirmDelete)))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(RemoveChoice::Remove)));
        let dialog = form::dialog(viewport)
            .id("remove-vault")
            .debug_selector(|| "remove-vault".into())
            .key_context(Scope::Dialog.context().unwrap_or_default())
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &ConfirmDelete, _, cx| cx.emit(RemoveChoice::Remove)))
            .child(div().font_weight(text::SEMIBOLD).child(format!("Remove {} from Atelier?", self.name)))
            .child(div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child(
                "Atelier forgets it. Nothing is deleted: you can add it back with Add vault \u{203A} Open folder.",
            ))
            .child(lines)
            .child(div().flex().justify_end().items_center().gap(px(layout::SHEET_GAP)).child(cancel).child(remove));
        form::backdrop("remove-vault-backdrop", viewport)
            .key_context(Scope::Form.context().unwrap_or_default())
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(RemoveChoice::Cancel)))
            .child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_says_what_stays_what_stops_and_what_is_not_pushed() {
        let home = Some(Path::new("/Users/me"));
        assert_eq!(
            stays_words(Path::new("/Users/me/Work/whimsical-vault"), home, true),
            "~/Work/whimsical-vault, with git"
        );
        assert_eq!(stays_words(Path::new("/Users/me/oss"), home, false), "~/oss");
        assert_eq!(agents_words(0, 0), None);
        assert_eq!(agents_words(0, 1).as_deref(), Some("1 waiting on you \u{b7} it will be stopped"));
        assert_eq!(agents_words(2, 0).as_deref(), Some("2 working \u{b7} they will be stopped"));
        assert_eq!(agents_words(1, 2).as_deref(), Some("1 working, 2 waiting on you \u{b7} they will be stopped"));
        assert_eq!(unpushed_words(0), None);
        assert_eq!(unpushed_words(1).as_deref(), Some("1 change"));
        assert_eq!(unpushed_words(2).as_deref(), Some("2 changes"));
    }
}
