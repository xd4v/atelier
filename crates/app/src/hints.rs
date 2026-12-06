//! Shortcut hints (`mockups/atelier-tip-rules.html`): a quiet reminder of a control's keys for
//! people who linger. The rules, kept apart from drawing: a hint shows once the pointer has rested
//! `DELAY` on a control with a shortcut; after one, the next control shows its at once, until the
//! pointer has been off controls for `WARM`; a click, a key or a scroll hides it.

use std::time::{Duration, Instant};

/// How long the pointer rests on a control before its hint shows (David: 2 s, not 3).
pub const DELAY: Duration = Duration::from_secs(2);

/// How long after leaving a control with its hint shown the next one shows its at once.
pub const WARM: Duration = Duration::from_secs(1);

/// Where the pointer is among hinted controls, and which hint shows.
#[derive(Debug, Default)]
pub struct Hints {
    /// The control under the pointer, and since when.
    hovered: Option<(String, Instant)>,
    shown: Option<String>,
    /// Until when the next control shows its hint at once.
    warm_until: Option<Instant>,
    /// A click, key or scroll hid the hint over this control: none shows until the pointer is on
    /// another (off and on this one again is a jitter, not a choice).
    quiet: Option<String>,
}

impl Hints {
    /// The pointer onto a hinted control.
    pub fn enter(&mut self, control: &str, now: Instant) {
        // Told again it is on the control it is on: nothing changes.
        if self.hovered.as_ref().is_some_and(|(hovered, _)| hovered == control) {
            return;
        }
        self.hovered = Some((control.to_string(), now));
        if self.quiet.as_deref() != Some(control) {
            self.quiet = None;
        }
        let warm = self.warm_until.is_some_and(|until| now <= until);
        self.shown = warm.then(|| control.to_string());
    }

    /// The pointer off a hinted control.
    pub fn leave(&mut self, control: &str, now: Instant) {
        if self.hovered.as_ref().is_some_and(|(hovered, _)| hovered == control) {
            self.hovered = None;
        }
        if self.shown.as_deref() == Some(control) {
            self.shown = None;
            self.warm_until = Some(now + WARM);
        }
    }

    /// A click, a key or a scroll: the hint hides, and stays hidden over this control.
    pub fn dismiss(&mut self) {
        let here = self.hovered.as_ref().map(|(control, _)| control.clone());
        (self.shown, self.warm_until, self.quiet) = (None, None, here);
    }

    /// The hint showing at `now`, if any: a rest long enough shows it.
    pub fn shown(&mut self, now: Instant) -> Option<&str> {
        if self.shown.is_none()
            && let Some((control, since)) = &self.hovered
            && self.quiet.as_ref() != Some(control)
            && now.duration_since(*since) >= DELAY
        {
            self.shown = Some(control.clone());
        }
        self.shown.as_deref()
    }

    /// The hint showing, as last looked.
    pub fn showing(&self) -> Option<&str> {
        self.shown.as_deref()
    }

    /// When a hint is next due to show, to look again then.
    pub fn due(&self) -> Option<Instant> {
        let waiting = |control: &String| self.shown.is_none() && self.quiet.as_ref() != Some(control);
        self.hovered.as_ref().filter(|(control, _)| waiting(control)).map(|(_, since)| *since + DELAY)
    }
}

/// What hints know in the app: the rules, each hinted control's place as last drawn, the timer
/// that shows a hint when due.
#[derive(Default)]
struct State {
    hints: Hints,
    places: std::collections::HashMap<String, (gpui::Bounds<gpui::Pixels>, crate::keymap::Command)>,
    _due: Option<gpui::Task<()>>,
}

impl gpui::Global for State {}

/// What the hint showing says (`Toggle sidebar ⌘B`), if one is.
#[cfg(test)]
pub fn showing_words(cx: &gpui::App) -> Option<String> {
    let (title, keys) = showing(cx)?.1;
    Some(format!("{title} {keys}"))
}

/// The hint showing: its control's place, and its words (the name and keys Settings › Shortcuts
/// gives the command, so they follow a change of keys). None for a command with no keys.
fn showing(cx: &gpui::App) -> Option<(gpui::Bounds<gpui::Pixels>, (&'static str, String))> {
    let state = cx.try_global::<State>()?;
    let (bounds, command) = *state.places.get(state.hints.showing()?)?;
    let keys = crate::keymap::shown(command);
    (!keys.is_empty()).then(|| (bounds, (command.title().unwrap_or_default(), keys)))
}

/// `control` hints `command`'s keys: the pointer resting on it is told to the rules, and its place
/// kept for the hint, as it is drawn.
pub fn hinted(
    control: gpui::Stateful<gpui::Div>,
    key: impl Into<String>,
    command: crate::keymap::Command,
) -> gpui::Stateful<gpui::Div> {
    use gpui::prelude::*;
    let key: String = key.into();
    let placed = key.clone();
    control.on_hover(move |hovered, _, cx| hover(&key, *hovered, cx)).child(
        gpui::canvas(
            move |bounds, _, cx| {
                cx.default_global::<State>().places.insert(placed, (bounds, command));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full(),
    )
}

/// The pointer onto or off a hinted control.
fn hover(key: &str, on: bool, cx: &mut gpui::App) {
    let now = cx.background_executor().now();
    let state = cx.default_global::<State>();
    if on {
        state.hints.enter(key, now)
    } else {
        state.hints.leave(key, now)
    }
    schedule(cx);
    cx.refresh_windows();
}

/// Looks again when a hint is due: one timer, the next.
fn schedule(cx: &mut gpui::App) {
    let now = cx.background_executor().now();
    let due = cx.default_global::<State>().hints.due();
    let timer = due.map(|due| {
        let wait = due.saturating_duration_since(now);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(wait).await;
            cx.update(|cx| {
                let now = cx.background_executor().now();
                cx.default_global::<State>().hints.shown(now);
                cx.refresh_windows();
            });
        })
    });
    cx.default_global::<State>()._due = timer;
}

/// A click, a key or a scroll: no hint shows now, nor waits to.
pub fn dismiss(cx: &mut gpui::App) {
    let Some(state) = cx.try_global::<State>() else { return };
    if state.hints.showing().is_none() && state.hints.due().is_none() {
        return;
    }
    let state = cx.default_global::<State>();
    state.hints.dismiss();
    state._due = None;
    cx.refresh_windows();
}

/// The hint showing, over the window (`.tip`): below its control, its left edge on the control's;
/// above it when there is no room below. And a scroll anywhere dismisses it.
pub fn overlay(window: &gpui::Window, cx: &gpui::App) -> gpui::AnyElement {
    use crate::theme::{colour, layout, text};
    use gpui::prelude::*;
    use gpui::{div, px};
    let scrolls = gpui::canvas(
        |_, _, _| (),
        |_, _, window, _| {
            window.on_mouse_event(|_: &gpui::ScrollEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    dismiss(cx);
                }
            })
        },
    )
    .absolute()
    .size_0();
    let Some((bounds, (title, keys))) = showing(cx) else { return scrolls.into_any_element() };
    let below = bounds.bottom() + px(layout::HINT_BELOW);
    let room = below + px(layout::HINT_HEIGHT) <= window.viewport_size().height;
    let top = if room { below } else { bounds.top() - px(layout::HINT_BELOW + layout::HINT_HEIGHT) };
    let (down, blur, strength) = layout::HINT_SHADOW;
    let tip = div()
        .debug_selector(|| "shortcut-hint".into())
        .absolute()
        .top(top)
        .left(bounds.left())
        .h(px(layout::HINT_HEIGHT))
        .flex()
        .items_center()
        .gap(px(layout::HINT_GAP))
        .px(px(layout::HINT_PAD))
        .bg(colour::HOVER)
        .border(px(layout::HAIRLINE))
        .border_color(colour::BORDER)
        .rounded(px(layout::RADIUS))
        .shadow(vec![gpui::BoxShadow {
            color: gpui::Hsla::black().opacity(strength),
            offset: gpui::point(px(0.), px(down)),
            blur_radius: px(blur),
            spread_radius: px(0.),
            inset: false,
        }])
        .whitespace_nowrap()
        .text_size(px(text::META))
        .text_color(colour::TEXT)
        .child(title)
        .child(div().text_color(colour::TEXT_SECONDARY).child(keys));
    div().child(scrolls).child(gpui::deferred(tip).with_priority(4)).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_pass_shows_nothing_a_rest_of_two_seconds_shows_the_hint() {
        let (mut hints, t0) = (Hints::default(), Instant::now());
        hints.enter("sidebar", t0);
        assert_eq!(hints.shown(t0 + Duration::from_millis(1900)), None, "a pass");
        assert_eq!(hints.due(), Some(t0 + DELAY));
        assert_eq!(hints.shown(t0 + DELAY), Some("sidebar"), "two seconds");
        hints.leave("sidebar", t0 + DELAY + Duration::from_millis(10));
        assert_eq!(hints.shown(t0 + DELAY + Duration::from_millis(10)), None, "the pointer gone, the hint with it");
        let (mut passing, t0) = (Hints::default(), Instant::now());
        passing.enter("sidebar", t0);
        passing.leave("sidebar", t0 + Duration::from_millis(500));
        passing.enter("settings", t0 + Duration::from_millis(600));
        assert_eq!(passing.shown(t0 + Duration::from_millis(2100)), None, "its own two seconds start over");
        assert_eq!(passing.shown(t0 + Duration::from_millis(2600)), Some("settings"));
    }

    #[test]
    fn after_one_hint_the_next_shows_at_once_until_the_pointer_has_been_off_controls_a_second() {
        let (mut hints, t0) = (Hints::default(), Instant::now());
        hints.enter("sidebar", t0);
        assert_eq!(hints.shown(t0 + DELAY), Some("sidebar"));
        let off = t0 + DELAY + Duration::from_millis(100);
        hints.leave("sidebar", off);
        hints.enter("settings", off + Duration::from_millis(900));
        assert_eq!(hints.shown(off + Duration::from_millis(900)), Some("settings"), "at once");
        hints.leave("settings", off + Duration::from_secs(2));
        hints.enter("file", off + Duration::from_secs(4));
        assert_eq!(hints.shown(off + Duration::from_secs(4)), None, "off controls past a second: cold again");
    }

    #[test]
    fn a_click_a_key_or_a_scroll_hides_it_until_the_pointer_comes_onto_a_control_again() {
        let (mut hints, t0) = (Hints::default(), Instant::now());
        hints.enter("sidebar", t0);
        assert_eq!(hints.shown(t0 + DELAY), Some("sidebar"));
        hints.dismiss();
        assert_eq!(hints.shown(t0 + DELAY * 3), None, "resting on, it stays hidden");
        hints.enter("sidebar", t0 + DELAY * 3);
        assert_eq!(hints.shown(t0 + DELAY * 5), None, "told again it is there: still the same rest");
        // The pointer off and on it again (a jitter): still quiet there.
        hints.leave("sidebar", t0 + DELAY * 5);
        hints.enter("sidebar", t0 + DELAY * 5);
        assert_eq!(hints.shown(t0 + DELAY * 7), None, "dismissed on this control: not here again");
        assert_eq!(hints.due(), None);
        hints.leave("sidebar", t0 + DELAY * 3);
        hints.enter("settings", t0 + DELAY * 3);
        assert_eq!(hints.shown(t0 + DELAY * 3), None, "not warm after a dismissal");
        assert_eq!(hints.shown(t0 + DELAY * 4), Some("settings"), "another control: its own rest");
    }
}
