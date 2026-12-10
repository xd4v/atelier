//! Moving a task on (revamp item 6, `mockups/atelier-move-confirm.html`; decisions.md §9): a
//! column's hooks run hook by hook once a task has landed in it, each asked about first until you
//! trust it (David: per hook, asked again once its command changes). Whoever moved it (you, an
//! agent, `atl`, a pull, an editor), the move is written first and its hooks run after; one that
//! fails takes the task back where it came from.

use std::collections::BTreeSet;
use std::sync::Arc;

use atelier_core::board::Hook;
use atelier_core::hook_trust::Trust;
use atelier_core::hooks::{Prepared, Ran};
use atelier_core::task::TaskId;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::form::{self, Cancel, Confirm};
use crate::keymap::{self, Command, Scope};
use crate::theme::{colour, layout, text};

/// A move whose hooks are running, or about to.
pub struct Moving {
    /// Which move of its task this is: what comes back for an older one is not its.
    pub id: u64,
    pub board: String,
    pub task: TaskId,
    /// The task's title, as the confirmation says it.
    pub title: String,
    /// Made here (a drag, the menu, ⌥← →): you are expecting its confirmation, which takes the keys.
    pub yours: bool,
    /// The column it came from: where a hook that fails takes it back to.
    pub from: String,
    pub to: String,
    /// Whether the hooks are the board's own (`board.yml`) or this Mac's defaults.
    pub from_board: bool,
    /// Its hooks, prepared where the task works; `None` while that is under way.
    pub prepared: Option<Arc<Prepared>>,
    pub trust: Trust,
    /// The hook next to run, and how many ran before it.
    pub at: usize,
    /// Hooks you said to run this time.
    pub confirmed: BTreeSet<usize>,
    /// Whether to ask before an untrusted hook (Settings › Boards), as it was when the move began.
    pub confirm: bool,
    /// Waiting for the confirmation another move holds.
    pub waiting: bool,
}

impl Moving {
    /// The hook next to run, if any is left.
    pub fn hook(&self) -> Option<&Hook> {
        self.prepared.as_ref()?.hooks.get(self.at)
    }

    /// Whether the next hook runs without asking: trusted, said to run this time, or with asking
    /// turned off.
    pub fn unasked(&self) -> bool {
        let Some(hook) = self.hook() else { return true };
        self.confirmed.contains(&self.at) || !self.trust.asks(self.confirm, &self.board, &self.to, &hook.cmd)
    }
}

/// A move whose hook failed: what it was, how the hook ended, and the column it took the task
/// back to (none when the task had moved on since, or had nowhere to go back to).
pub struct Stopped {
    pub moving: Moving,
    pub ran: Ran,
    pub back: Option<String>,
}

impl Stopped {
    /// What failed, as the status bar says it: `tests failed`.
    pub fn failed(&self) -> String {
        let title = self.moving.hook().map(|hook| hook.title().to_string()).unwrap_or_default();
        atelier_core::moving::failed_words(&title, &self.ran)
    }

    /// What it is headed by: `Not moved to done:`, or `In done:` where the task stayed.
    pub fn heading(&self) -> String {
        atelier_core::moving::failed_heading(&self.moving.to, self.back.is_some())
    }

    /// What it left: `back in review · nothing else ran`.
    pub fn left(&self) -> String {
        atelier_core::moving::left_words(self.back.as_deref(), self.moving.at)
    }
}

/// What you said of the hook asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookChoice {
    Run { trust: bool },
    Cancel,
}

impl EventEmitter<HookChoice> for ConfirmHook {}

/// The confirmation before a hook runs: the move, the hook (its place among the column's, its
/// name and command), what a failure does, and `Don't ask again` for that hook alone.
pub struct ConfirmHook {
    heading: String,
    line: String,
    number: usize,
    count: usize,
    from_board: bool,
    hook: Hook,
    /// Its command as the sheet shows it (`shown`), made once.
    command: SharedString,
    after: String,
    trust: bool,
    focus: FocusHandle,
}

impl ConfirmHook {
    pub fn new(moving: &Moving, cx: &mut Context<Self>) -> ConfirmHook {
        let count = moving.prepared.as_ref().map_or(0, |prepared| prepared.hooks.len());
        let heading = format!("Moved to {}", moving.to);
        let line = format!("{} \u{b7} {}", moving.title, moving.task);
        let after = format!("If it fails, the task goes back to {} and the rest don\u{2019}t run.", moving.from);
        ConfirmHook {
            heading,
            line,
            number: moving.at + 1,
            count,
            from_board: moving.from_board,
            command: moving.hook().map(shown).unwrap_or_default().into(),
            hook: moving.hook().cloned().unwrap_or_else(|| Hook { name: None, cmd: String::new() }),
            after,
            trust: false,
            focus: cx.focus_handle(),
        }
    }

    /// The hook asked about, as it says it: `2 of 3 · tests`.
    #[cfg(test)]
    pub fn asking(&self) -> String {
        format!("{} of {} \u{b7} {}", self.number, self.count, self.hook.title())
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        cx.emit(HookChoice::Run { trust: self.trust });
    }
}

/// A hook's command as the confirmation shows it: as written (`Hook::written`), a tab four
/// spaces, as the sheet draws no tab stops.
fn shown(hook: &Hook) -> String {
    hook.written().replace('\t', "    ")
}

impl Focusable for ConfirmHook {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ConfirmHook {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let source = if self.from_board { "from board.yml" } else { "from your defaults" };
        let quiet = || div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY);
        let (head_top, head_side, head_bottom) = layout::HOOK_CONFIRM_HEAD_PAD;
        let header = div()
            .pt(px(head_top))
            .px(px(head_side))
            .pb(px(head_bottom))
            .flex()
            .flex_col()
            .gap(px(layout::HOOK_CONFIRM_HEAD_GAP))
            .child(SharedString::from(self.heading.clone()))
            .child(quiet().child(self.line.clone()));
        // The hook: its number, its name, its command as written under it; with no name, the
        // command alone. Every line of it, as you trust all of it; a long one scrolls.
        let command = div()
            .id("hook-confirm-command")
            .debug_selector(|| "hook-confirm-command".into())
            .max_h(px(layout::HOOK_CONFIRM_COMMAND_MAX))
            .overflow_y_scroll()
            .when(self.hook.name.is_some(), |command| command.text_color(colour::TEXT_SECONDARY))
            .child(self.command.clone());
        let hook = div()
            .debug_selector(|| "hook-confirm-hook".into())
            .flex()
            .gap(px(layout::HOOK_CONFIRM_NUMBER_GAP))
            .py(px(layout::HOOK_CONFIRM_ROW_PAD))
            .child(
                div()
                    .flex_none()
                    .w(px(layout::HOOK_CONFIRM_NUMBER_WIDTH))
                    .text_color(colour::TEXT_SECONDARY)
                    .child(self.number.to_string()),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .children(self.hook.name.clone().map(SharedString::from))
                    .child(command),
            );
        let (body_y, body_x) = layout::HOOK_CONFIRM_BODY_PAD;
        let body = div()
            .py(px(body_y))
            .px(px(body_x))
            .flex()
            .flex_col()
            .gap(px(layout::HOOK_CONFIRM_HEAD_GAP))
            .text_size(px(text::META))
            .child(
                div()
                    .pb(px(layout::HOOK_CONFIRM_LABEL_PAD))
                    .mb(px(layout::HOOK_CONFIRM_ROW_PAD))
                    .border_b(px(layout::HAIRLINE))
                    .border_color(colour::HAIRLINE)
                    .text_color(colour::TEXT_SECONDARY)
                    .child(format!("hook {} of {} \u{b7} {source}", self.number, self.count)),
            )
            .child(hook)
            .child(quiet().pt(px(layout::HOOK_CONFIRM_LABEL_PAD)).child(self.after.clone()));
        let check = div()
            .flex_none()
            .size(px(layout::CHECKBOX))
            .rounded(px(layout::CHECKBOX_RADIUS))
            .border(px(layout::HAIRLINE))
            .border_color(if self.trust { colour::YOU } else { colour::IDLE_RING })
            .when(self.trust, |check| check.bg(colour::YOU));
        let trust = div()
            .id("hook-confirm-trust")
            .debug_selector(|| "hook-confirm-trust".into())
            .flex()
            .items_center()
            .gap(px(layout::CHECKBOX_GAP))
            .cursor_pointer()
            .text_size(px(text::META))
            .text_color(if self.trust { colour::TEXT } else { colour::TEXT_SECONDARY })
            .on_click(cx.listener(|view, _, _, cx| {
                view.trust = !view.trust;
                cx.notify();
            }))
            .child(check)
            .child("Don\u{2019}t ask again for this hook");
        let cancel =
            form::cancel_button("hook-confirm-cancel").on_click(cx.listener(|_, _, _, cx| cx.emit(HookChoice::Cancel)));
        let run = form::solid_button("hook-confirm-run", "Run", Some(keymap::shown(Command::Confirm)))
            .on_click(cx.listener(|view, _, _, cx| view.run(cx)));
        let (foot_y, foot_x) = layout::HOOK_CONFIRM_FOOT_PAD;
        let foot = div()
            .py(px(foot_y))
            .px(px(foot_x))
            .flex()
            .items_center()
            .gap(px(layout::SHEET_GAP))
            .border_t(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .child(trust)
            .child(div().ml_auto().flex().gap(px(layout::HOOK_CONFIRM_BUTTON_GAP)).child(cancel).child(run));
        let width = layout::HOOK_CONFIRM_WIDTH.min(f32::from(viewport.width) - 2.0 * layout::SHEET_MARGIN).max(0.0);
        let dialog = form::sheet()
            .id("hook-confirm")
            .debug_selector(|| "hook-confirm".into())
            .key_context(Scope::Dialog.context().unwrap_or_default())
            // Asked without your keys (an agent's move): a click in it gives them, as it tracks
            // its focus.
            .track_focus(&self.focus)
            .absolute()
            .top(px(layout::HOOK_CONFIRM_TOP))
            .left(px(((f32::from(viewport.width) - width) / 2.0).max(0.0)))
            .w(px(width))
            .child(header)
            .child(body)
            .child(foot);
        form::backdrop("hook-confirm-backdrop", viewport)
            .key_context(Scope::Form.context().unwrap_or_default())
            .on_action(cx.listener(|view, _: &Confirm, _, cx| view.run(cx)))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(HookChoice::Cancel)))
            .child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_shown_as_written_without_its_last_line_break() {
        let shown = |cmd: &str| shown(&Hook { name: None, cmd: cmd.into() });
        assert_eq!(shown("git push"), "git push");
        assert_eq!(shown("for i in 1 2; do\n\techo $i\ndone\n\n"), "for i in 1 2; do\n    echo $i\ndone");
    }
}
