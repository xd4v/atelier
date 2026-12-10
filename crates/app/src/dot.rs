//! The dot: one 6 px dot, six meanings, used everywhere (decisions.md §7,
//! `mockups/atelier-task-states.html`).

use gpui::{
    Animation, AnimationExt, AnyElement, ElementId, InteractiveElement, IntoElement, ParentElement, Rgba, Styled, div,
    px,
};

use atelier_core::agents::{Agent, Lit};
use atelier_core::board_view::RowState;

use crate::theme::colour;
use crate::theme::motion::BREATH_FLOOR;
use crate::theme::{layout, motion};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DotState {
    /// Queued. No agent yet: a hollow grey ring.
    Idle,
    /// An agent is working: lime, breathing slowly.
    Thinking,
    /// Stuck on you, or its turn over and not seen yet: your move, blue.
    Waiting,
    /// Done: in the last column, it goes quiet: solid dark grey.
    Done,
    /// A check failed: solid coral (`atelier-task-states`, revamp items 6 and 8).
    Failed,
    /// Its column's hooks are running: violet, breathing (§16: violet means automation).
    Automating,
}

impl From<Lit> for DotState {
    /// An agent's dot: working breathes lime, waiting on you is blue.
    fn from(lit: Lit) -> DotState {
        match lit {
            Lit::Working => DotState::Thinking,
            Lit::Waiting => DotState::Waiting,
        }
    }
}

impl From<RowState> for DotState {
    /// A task's dot, as its row (or go to) says it.
    fn from(state: RowState) -> DotState {
        match state {
            RowState::Idle => DotState::Idle,
            RowState::Working => DotState::Thinking,
            RowState::Waiting => DotState::Waiting,
            RowState::Done => DotState::Done,
            RowState::Failed => DotState::Failed,
            RowState::Automating => DotState::Automating,
        }
    }
}

impl DotState {
    /// A pane's agent: lit as it says, or, its turn over and seen, the quiet ring.
    pub fn of_agent(agent: &Agent) -> DotState {
        agent.lit().map_or(DotState::Idle, DotState::from)
    }
}

/// How a dot is drawn: a fill or a ring, and whether it breathes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DotStyle {
    pub fill: Option<Rgba>,
    pub ring: Option<Rgba>,
    pub breathes: bool,
}

impl DotState {
    pub fn style(self) -> DotStyle {
        let fill = |colour| DotStyle { fill: Some(colour), ring: None, breathes: false };
        match self {
            DotState::Idle => DotStyle { fill: None, ring: Some(colour::IDLE_RING), breathes: false },
            DotState::Thinking => DotStyle { breathes: true, ..fill(colour::AGENT) },
            DotState::Waiting => fill(colour::YOU),
            DotState::Done => fill(colour::QUIET),
            DotState::Failed => fill(colour::FAILED),
            DotState::Automating => DotStyle { breathes: true, ..fill(colour::AUTOMATION) },
        }
    }
}

/// A dot. `id` keeps a breathing dot's animation across frames. Every breathing dot follows one
/// shared clock, so they rise and fall together; with reduced motion they hold still at full.
/// Agents as a row of dots, a dot each, working ones first and eight at most: a board's in the
/// sidebar, a vault's in its menu. Each found as `<selector>-<index>`.
pub fn agent_dots(selector: &str, lit: &[Lit], reduce_motion: bool) -> AnyElement {
    let dots = lit.iter().take(layout::SIDEBAR_MAX_DOTS).enumerate().map(|(index, lit)| {
        let found = format!("{selector}-{index}");
        let id = ElementId::Name(format!("{selector}-{index}").into());
        div().debug_selector(move || found).child(dot(DotState::from(*lit), id, reduce_motion))
    });
    div().flex().gap(px(layout::DOT_GAP)).children(dots).into_any_element()
}

pub fn dot(state: DotState, id: impl Into<ElementId>, reduce_motion: bool) -> AnyElement {
    let style = state.style();
    let mut dot = div().flex_none().size(px(layout::DOT)).rounded_full();
    if let Some(fill) = style.fill {
        dot = dot.bg(fill);
    }
    if let Some(ring) = style.ring {
        dot = dot.border(px(layout::HAIRLINE)).border_color(ring);
    }
    if !style.breathes || reduce_motion {
        return dot.into_any_element();
    }
    let breath = Animation::new(motion::BREATH).repeat_synced().with_max_fps(motion::BREATH_FPS);
    dot.with_animation(id, breath, |dot, t| dot.opacity(breath_opacity(t))).into_any_element()
}

/// CSS's `ease-in-out`, `cubic-bezier(0.42, 0, 0.58, 1)`: the curve the mockup breathes with.
pub fn css_ease_in_out(x: f32) -> f32 {
    const P1: (f32, f32) = (0.42, 0.0);
    const P2: (f32, f32) = (0.58, 1.0);
    let bezier = |s: f32, p1: f32, p2: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * p1 + 3.0 * r * s * s * p2 + s * s * s
    };
    // Find the curve parameter whose x is `x` (x rises with it), then read its y.
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if bezier(mid, P1.0, P2.0) < x.clamp(0.0, 1.0) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bezier((lo + hi) / 2.0, P1.1, P2.1)
}

/// The dot's opacity at `t` (0 to 1) through one breath: up from the floor to full, eased, then
/// back down, as the mockup's `breathe` keyframes (0% .3, 50% 1, 100% .3).
pub fn breath_opacity(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let rise = if t <= 0.5 { css_ease_in_out(t * 2.0) } else { 1.0 - css_ease_in_out(t * 2.0 - 1.0) };
    BREATH_FLOOR + (1.0 - BREATH_FLOOR) * rise
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_pane_s_agent_done_is_blue_until_seen_then_the_quiet_ring() {
        let mut agents = atelier_core::agents::Agents::default();
        let (task, pane) = (atelier_core::task::TaskId::parse("a").unwrap(), atelier_core::space::PaneId(0));
        let state = |agents: &atelier_core::agents::Agents| DotState::of_agent(agents.of_pane(&task, pane).unwrap());
        agents.report(&task, pane, atelier_core::agents::Report::Done, std::time::SystemTime::now());
        assert_eq!(state(&agents), DotState::Waiting, "unread (David, 7 December 2026)");
        agents.look(&task, &[pane]);
        assert_eq!(state(&agents), DotState::Idle, "read");
    }

    #[test]
    fn six_states_six_looks() {
        let style = DotState::style;
        assert_eq!(
            style(DotState::Automating),
            DotStyle { fill: Some(colour::AUTOMATION), ring: None, breathes: true },
            "violet, breathing as lime does"
        );
        assert_eq!(DotState::from(RowState::Automating), DotState::Automating);
        assert_eq!(style(DotState::Idle), DotStyle { fill: None, ring: Some(colour::IDLE_RING), breathes: false });
        assert_eq!(style(DotState::Thinking), DotStyle { fill: Some(colour::AGENT), ring: None, breathes: true });
        assert_eq!(style(DotState::Waiting), DotStyle { fill: Some(colour::YOU), ring: None, breathes: false });
        assert_eq!(style(DotState::Done), DotStyle { fill: Some(colour::QUIET), ring: None, breathes: false });
        assert_eq!(style(DotState::Failed), DotStyle { fill: Some(colour::FAILED), ring: None, breathes: false });
    }

    #[test]
    fn the_ease_is_css_ease_in_out() {
        assert!(close(css_ease_in_out(0.0), 0.0) && close(css_ease_in_out(1.0), 1.0));
        assert!(close(css_ease_in_out(0.5), 0.5));
        // Known values of cubic-bezier(0.42, 0, 0.58, 1).
        assert!(close(css_ease_in_out(0.25), 0.1291), "{}", css_ease_in_out(0.25));
        assert!(close(css_ease_in_out(0.75), 0.8709), "{}", css_ease_in_out(0.75));
        let samples: Vec<f32> = (0..=100).map(|i| css_ease_in_out(i as f32 / 100.0)).collect();
        assert!(samples.windows(2).all(|w| w[1] >= w[0]), "the curve only rises");
    }

    #[test]
    fn a_breath_rises_to_full_and_falls_back_to_the_floor() {
        assert!(close(breath_opacity(0.0), BREATH_FLOOR));
        assert!(close(breath_opacity(0.5), 1.0));
        assert!(close(breath_opacity(1.0), BREATH_FLOOR));
        assert!(close(breath_opacity(0.25), (BREATH_FLOOR + 1.0) / 2.0));
        for i in 0..=50 {
            let t = i as f32 / 100.0;
            assert!(close(breath_opacity(t), breath_opacity(1.0 - t)), "symmetric at {t}");
        }
    }
}
