//! A hook's output when it failed after a move (`mockups/atelier-check-failed.html`, revamp item
//! 6): a tab beside the agent, its last lines, how it ended, and `send to <agent> ⌘L`, which types
//! what failed and its output into the agent's pane.

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::dot::DotState;
use crate::keymap::Scope;
use crate::pane;
use crate::theme::{colour, layout, terminal, text};

gpui::actions!(check_pane, [SendOutput]);

/// What the pane asks of its space: a message for its agent.
pub enum CheckEvent {
    Send(String),
}

impl EventEmitter<CheckEvent> for CheckPane {}

pub struct CheckPane {
    /// The hook, as its tab says it.
    title: SharedString,
    output: String,
    /// How it ended: `exit 101 · 6.2s`.
    ended: String,
    /// What the agent is sent: what failed, then its output.
    message: String,
    /// The space's agent, by its tab's name; none in the space, none.
    agent: Option<SharedString>,
    in_strip: bool,
    focus: FocusHandle,
}

impl CheckPane {
    pub fn new(title: String, output: String, ended: String, message: String, cx: &mut Context<Self>) -> CheckPane {
        CheckPane {
            title: title.into(),
            output,
            ended,
            message,
            agent: None,
            in_strip: false,
            focus: cx.focus_handle(),
        }
    }

    /// What the hook printed, its last lines (`read_pane` reads it).
    pub fn output(&self) -> &str {
        &self.output
    }

    /// The agent its output goes to, by its tab's name, as the space says.
    pub fn set_agent(&mut self, agent: Option<SharedString>, cx: &mut Context<Self>) {
        if self.agent != agent {
            self.agent = agent;
            cx.notify();
        }
    }

    pub fn set_in_strip(&mut self, in_strip: bool, cx: &mut Context<Self>) {
        if in_strip != self.in_strip {
            self.in_strip = in_strip;
            cx.notify();
        }
    }

    /// Its tab: the hook, after a coral dot.
    pub fn face(&self) -> pane::Face {
        pane::Face { label: self.title.clone(), dot: Some(DotState::Failed), unsaved: false }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.agent.is_some() {
            cx.emit(CheckEvent::Send(self.message.clone()));
        }
    }
}

impl Focusable for CheckPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for CheckPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = (!self.in_strip).then(|| pane::header().child(pane::name(self.title.clone())));
        let lines =
            self.output.lines().map(|line| div().whitespace_nowrap().child(SharedString::from(line.to_string())));
        let (pad_y, pad_x) = layout::CHECK_PAD;
        let body = div()
            .id("check-output")
            .debug_selector(|| "check-output".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py(px(pad_y))
            .px(px(pad_x))
            .font_family(text::FAMILY)
            .text_size(px(terminal::TEXT_SIZE))
            .line_height(px(terminal::ROW_HEIGHT))
            .text_color(colour::TEXT)
            .children(lines);
        let send = match &self.agent {
            Some(agent) => div()
                .id("check-send")
                .debug_selector(|| "check-send".into())
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(layout::STATUS_NOTE_GAP))
                .cursor_pointer()
                .text_color(colour::YOU)
                .hover(|link| link.text_color(colour::YOU_HOVER))
                .on_click(cx.listener(|pane, _, _, cx| pane.send(cx)))
                .child(format!("send to {agent}"))
                .child(crate::chrome::key_hint(crate::keymap::shown(crate::keymap::Command::SendOutput)))
                .into_any_element(),
            None => div().ml_auto().child("no agent in this space").into_any_element(),
        };
        let (foot_y, foot_x) = layout::CHECK_FOOT_PAD;
        let foot = div()
            .flex()
            .items_center()
            .py(px(foot_y))
            .px(px(foot_x))
            .border_t(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .child(self.ended.clone())
            .child(send);
        div()
            .id("check-pane")
            .debug_selector(|| "check-pane".into())
            .key_context(Scope::Check.context().unwrap_or_default())
            .track_focus(&self.focus)
            .on_action(cx.listener(|pane, _: &SendOutput, _, cx| pane.send(cx)))
            .size_full()
            .flex()
            .flex_col()
            .children(header)
            .child(body)
            .child(foot)
    }
}
