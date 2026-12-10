//! The done timeline (`mockups/atelier-done-timeline.html`, `atelier-done-range`): a board's tasks
//! in its last column, a day at a time, newest first, within a range; ↑ and ↓ go through them, ↵
//! opens one (`core::timeline`). When each got there is read from the vault's history off the UI
//! thread, again only when the tasks there or the range change.

use std::collections::HashMap;
use std::time::SystemTime;

use atelier_core::task::TaskId;
use atelier_core::timeline::{self, Day, Range};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, ListAlignment, ListState, SharedString,
    Subscription, Task, Window, div, list, px,
};
use gpui_base::input::{InputEvent, InputState};

use crate::board::{Deselect, OpenSelected, SelectBottom, SelectDown, SelectTop, SelectUp};
use crate::dot::{DotState, dot};
use crate::theme::{colour, layout, text};
use crate::vault_model::VaultModel;

/// What the timeline asks of the workspace.
pub enum TimelineEvent {
    /// ↵ or a click: the task's space.
    Open(TaskId),
}

impl EventEmitter<TimelineEvent> for TimelineView {}

/// A line of the timeline: a day's heading, or a task done on it.
#[derive(Clone)]
enum Line {
    Day { title: String, count: usize },
    Task { id: TaskId, title: String, time: String, code: Option<String>, assignee: Option<String> },
}

pub struct TimelineView {
    model: Entity<VaultModel>,
    board: String,
    range: Range,
    /// When each task got there, as the vault's history says; and the tasks and range it was read
    /// for, so it is read again only when either changes.
    times: HashMap<TaskId, i64>,
    read_for: Option<(Vec<TaskId>, Range)>,
    /// Shared with each frame's list, never copied.
    lines: std::rc::Rc<Vec<Line>>,
    /// The vault changed since it was laid out: laid out again when next drawn, never out of view.
    stale: bool,
    /// The tasks shown, in order, and which is selected.
    tasks: Vec<TaskId>,
    selected: usize,
    list: ListState,
    /// The range menu, while open, and its custom range's fields.
    menu: bool,
    from: Entity<InputState>,
    to: Entity<InputState>,
    custom_refused: bool,
    /// Where the range button is, as the breadcrumb drew it: a press there toggles the menu, any
    /// other closes it.
    pub button: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    focus: FocusHandle,
    #[cfg(test)]
    layouts: usize,
    _reading: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl TimelineView {
    pub fn new(model: Entity<VaultModel>, board: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let from = cx.new(|cx| crate::form::input(InputState::new(window, cx)));
        let to = cx.new(|cx| crate::form::input(InputState::new(window, cx)));
        let applying = |view: &mut TimelineView, _, event: &InputEvent, cx: &mut Context<TimelineView>| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.apply_custom(cx);
            }
        };
        let mut subscriptions = vec![
            cx.observe(&model, |view, _, cx| {
                view.stale = true;
                cx.notify();
            }),
            cx.subscribe(&from, applying),
            cx.subscribe(&to, applying),
        ];
        // What each task's code changed, read and kept off the UI thread, arrives after it.
        if let Some(code) = crate::vaults::code(model.read(cx).root(), cx) {
            subscriptions.push(cx.observe(&code, |view, _, cx| {
                view.stale = true;
                cx.notify();
            }));
        }
        let mut view = TimelineView {
            model,
            board,
            range: Range::Days(28),
            times: HashMap::new(),
            read_for: None,
            lines: std::rc::Rc::default(),
            stale: false,
            tasks: Vec::new(),
            selected: 0,
            list: ListState::new(0, ListAlignment::Top, px(layout::LIST_OVERDRAW)),
            menu: false,
            from,
            to,
            custom_refused: false,
            button: std::rc::Rc::default(),
            focus: cx.focus_handle(),
            #[cfg(test)]
            layouts: 0,
            _reading: None,
            _subscriptions: subscriptions,
        };
        view.refresh(cx);
        view
    }

    /// The board it shows the done tasks of: another one starts over.
    pub fn show_board(&mut self, board: &str, cx: &mut Context<Self>) {
        if board != self.board {
            (self.board, self.selected, self.read_for) = (board.to_string(), 0, None);
            self.times.clear();
            self.refresh(cx);
        }
    }

    /// Its last column's name, as the breadcrumb says it.
    pub fn column(&self, cx: &App) -> String {
        let vault = self.model.read(cx).vault();
        vault.board(&self.board).and_then(|board| board.config().done().map(String::from)).unwrap_or_default()
    }

    pub fn range(&self) -> Range {
        self.range
    }

    /// How many tasks it shows.
    pub fn count(&self) -> usize {
        self.tasks.len()
    }

    /// How many times it has laid itself out.
    #[cfg(test)]
    pub fn layouts(&self) -> usize {
        self.layouts
    }

    /// The first day's heading.
    #[cfg(test)]
    pub fn first_day(&self) -> Option<String> {
        self.lines.iter().find_map(|line| match line {
            Line::Day { title, .. } => Some(title.clone()),
            Line::Task { .. } => None,
        })
    }

    /// What a task's row says its code changed.
    #[cfg(test)]
    pub fn code_shown(&self, task: &TaskId) -> Option<String> {
        self.lines.iter().find_map(|line| match line {
            Line::Task { id, code, .. } if id == task => code.clone(),
            _ => None,
        })
    }

    /// The tasks shown, in order, each with whether it is selected.
    #[cfg(test)]
    pub fn rows_shown(&self) -> Vec<(TaskId, bool)> {
        self.tasks.iter().enumerate().map(|(at, task)| (task.clone(), at == self.selected)).collect()
    }

    /// Lays out what the vault holds now, and draws it.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.layout(cx);
        cx.notify();
    }

    /// Lays out what the vault holds now with the times known; reads them again when the tasks
    /// there or the range changed since.
    fn layout(&mut self, cx: &mut Context<Self>) {
        self.stale = false;
        #[cfg(test)]
        {
            self.layouts += 1;
        }
        let now = unix(SystemTime::now());
        let offset = local_offset(now);
        let model = self.model.read(cx);
        let vault = model.vault();
        let Some(board) = vault.board(&self.board) else {
            (self.lines, self.tasks) = (std::rc::Rc::default(), Vec::new());
            return;
        };
        let column = board.config().done().map(String::from).unwrap_or_default();
        let there: Vec<_> = board.tasks().filter(|task| board.column_of(task) == column).collect();
        // When each got there: the history's, else its file's time.
        let done: Vec<(TaskId, i64)> = there
            .iter()
            .map(|task| {
                let at = self.times.get(&task.id).copied().or_else(|| task.modified.map(unix)).unwrap_or(0);
                (task.id.clone(), at)
            })
            .collect();
        let by_id: HashMap<&TaskId, _> = there.iter().map(|task| (&task.id, *task)).collect();
        let code = crate::vaults::code(model.root(), cx);
        let mut lines = Vec::new();
        let mut tasks = Vec::new();
        for Day { title, tasks: day } in timeline::days(&done, self.range, now, offset) {
            lines.push(Line::Day { title, count: day.len() });
            for (id, time) in day {
                let task = by_id.get(&id);
                let code = code.as_ref().and_then(|code| code.read(cx).words(&id));
                lines.push(Line::Task {
                    title: task.and_then(|task| task.title.clone()).unwrap_or_else(|| id.to_string()),
                    assignee: task.and_then(|task| task.assignee.clone()),
                    id: id.clone(),
                    time,
                    code,
                });
                tasks.push(id);
            }
        }
        let read_for = (there.iter().map(|task| task.id.clone()).collect::<Vec<_>>(), self.range);
        let root = model.root().to_path_buf();
        if self.read_for.as_ref() != Some(&read_for) {
            let (board, since) = (self.board.clone(), self.range.bounds(now, offset).0);
            let reading =
                cx.background_executor().spawn(async move { timeline::read_done_times(&root, &board, &column, since) });
            self._reading = Some(cx.spawn(async move |view, cx| {
                let times = reading.await;
                let _ = view.update(cx, |view, cx| {
                    view.times = times;
                    view.refresh(cx);
                });
            }));
            self.read_for = Some(read_for);
        }
        if lines.len() != self.lines.len() {
            self.list.reset(lines.len());
        }
        self.selected = self.selected.min(tasks.len().saturating_sub(1));
        (self.lines, self.tasks) = (std::rc::Rc::new(lines), tasks);
    }

    /// The range shown from now: the menu closes.
    pub fn set_range(&mut self, range: Range, cx: &mut Context<Self>) {
        (self.range, self.menu, self.selected, self.custom_refused) = (range, false, 0, false);
        self.refresh(cx);
    }

    /// The range menu opened or closed; opened, its custom fields say the range shown.
    pub fn toggle_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = !self.menu;
        if self.menu {
            let now = unix(SystemTime::now());
            let offset = local_offset(now);
            let (start, end) = self.range.bounds(now, offset);
            let from = timeline::date_of(start.unwrap_or(now), offset);
            let to = timeline::date_of(end.unwrap_or(now), offset);
            self.from.update(cx, |input, cx| input.set_value(timeline::date_words(from), window, cx));
            self.to.update(cx, |input, cx| input.set_value(timeline::date_words(to), window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// ↵ in a custom field: both read as days, that range; else they say they could not be.
    fn apply_custom(&mut self, cx: &mut Context<Self>) {
        let read = |input: &Entity<InputState>, cx: &App| timeline::parse_date(&input.read(cx).value());
        match (read(&self.from, cx), read(&self.to, cx)) {
            (Some(from), Some(to)) if from <= to => self.set_range(Range::Custom { from, to }, cx),
            _ => {
                self.custom_refused = true;
                cx.notify();
            }
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let last = self.tasks.len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(by).min(last);
        self.reveal();
        cx.notify();
    }

    fn select_end(&mut self, last: bool, cx: &mut Context<Self>) {
        self.selected = if last { self.tasks.len().saturating_sub(1) } else { 0 };
        self.reveal();
        cx.notify();
    }

    /// The selected task's line in view.
    fn reveal(&mut self) {
        let Some(task) = self.tasks.get(self.selected) else { return };
        let at = self.lines.iter().position(|line| matches!(line, Line::Task { id, .. } if id == task));
        if let Some(at) = at {
            self.list.scroll_to_reveal_item(at);
        }
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.tasks.get(self.selected).cloned() {
            cx.emit(TimelineEvent::Open(task));
        }
    }

    /// The range menu (`atelier-done-range`), its presets and custom range, under the breadcrumb.
    pub fn menu_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.menu {
            return None;
        }
        let current = self.range;
        let presets = timeline::PRESETS.iter().enumerate().map(|(at, range)| {
            let range = *range;
            let chosen = range == current;
            crate::menu::item(format!("range-{at}"), range.label(), if chosen { "\u{2713}" } else { "" }, true, chosen)
                .on_click(cx.listener(move |view, _, _, cx| view.set_range(range, cx)))
        });
        let field = |label: &'static str, input: &Entity<InputState>| {
            div()
                .flex()
                .items_center()
                .gap(px(layout::TIMELINE_FIELD_GAP))
                .h(px(layout::TIMELINE_FIELD_HEIGHT))
                .px(px(layout::TIMELINE_FIELD_PAD))
                .border(px(layout::HAIRLINE))
                .border_color(colour::BORDER)
                .rounded(px(layout::RADIUS))
                .text_size(px(text::META))
                .child(div().w(px(layout::TIMELINE_FIELD_LABEL)).text_color(colour::TEXT_SECONDARY).child(label))
                .child(div().flex_1().text_color(colour::TEXT).child(gpui_base::input::Input::new(input)))
        };
        let custom = div()
            .py(px(layout::TIMELINE_CUSTOM_PAD.0))
            .px(px(layout::TIMELINE_CUSTOM_PAD.1))
            .flex()
            .flex_col()
            .gap(px(layout::TIMELINE_CUSTOM_GAP))
            .child(div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child("custom range"))
            .child(field("from", &self.from))
            .child(field("to", &self.to))
            .children(self.custom_refused.then(|| {
                div()
                    .debug_selector(|| "range-refused".into())
                    .text_size(px(text::META))
                    .text_color(colour::FAILED)
                    .child("a day reads 8 nov 2026, from before to")
            }));
        let menu = crate::menu::panel(layout::TIMELINE_MENU_WIDTH)
            .id("range-menu")
            .debug_selector(|| "range-menu".into())
            .capture_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    view.toggle_menu(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down_out(cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                let on_button = view.button.get().is_some_and(|button| button.contains(&event.position));
                if view.menu && !on_button {
                    view.toggle_menu(window, cx);
                }
            }))
            .children(presets)
            .child(crate::menu::rule())
            .child(custom);
        Some(menu.into_any_element())
    }
}

impl TimelineView {
    /// The custom range's fields typed in, the keyboard in the second (tests).
    #[cfg(test)]
    pub fn type_custom(&mut self, from: &str, to: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (from, to) = (from.to_string(), to.to_string());
        self.from.update(cx, |input, cx| input.set_value(from, window, cx));
        self.to.update(cx, |input, cx| input.set_value(to, window, cx));
        window.focus(&self.to.read(cx).focus_handle(cx), cx);
    }
}

/// The id column's width: the longest id shown, at least the mockup's 12 characters.
fn id_column<'a>(ids: impl IntoIterator<Item = &'a TaskId>) -> f32 {
    let longest = ids.into_iter().map(|id| id.as_str().chars().count()).max().unwrap_or(0);
    (longest as f32 * text::ADVANCE * text::META).max(layout::TIMELINE_ID_COLUMN)
}

/// An instant as seconds since 1970.
fn unix(at: SystemTime) -> i64 {
    at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

/// How many seconds east of UTC this Mac's clock is at `at`, summer time included.
fn local_offset(at: i64) -> i64 {
    let time = at as libc::time_t;
    // SAFETY: `localtime_r` fills the zeroed struct it is given, and reads only `time`.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&time, &mut tm).is_null() { 0 } else { tm.tm_gmtoff }
    }
}

impl Focusable for TimelineView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TimelineView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.stale {
            self.layout(cx);
        }
        let lines = self.lines.clone();
        let selected = self.tasks.get(self.selected).cloned();
        let this = cx.entity().downgrade();
        let reduce_motion = cx.reduce_motion();
        let id_width = id_column(&self.tasks);
        let body = if lines.is_empty() {
            div()
                .debug_selector(|| "timeline-empty".into())
                .pt(px(layout::TIMELINE_DAY_TOP))
                .text_size(px(text::META))
                .text_color(colour::TEXT_SECONDARY)
                .child(format!("nothing done in {}", self.range.label()))
                .into_any_element()
        } else {
            list(self.list.clone(), move |at, _, cx| match &lines[at] {
                Line::Day { title, count } => {
                    let nth = lines[..at].iter().filter(|line| matches!(line, Line::Day { .. })).count();
                    day_line(title, *count, nth)
                }
                Line::Task { id, title, time, code, assignee } => {
                    let avatar = crate::avatars::avatar(assignee.as_deref(), cx);
                    let on = selected.as_ref() == Some(id);
                    let shown = Shown { on, reduce_motion, id_width };
                    task_line(id, title, time, code.as_deref(), avatar, shown, this.clone())
                }
            })
            .size_full()
            .into_any_element()
        };
        div()
            .id("timeline")
            .debug_selector(|| "timeline".into())
            .track_focus(&self.focus)
            .key_context("Board")
            .on_action(cx.listener(|view, _: &SelectUp, _, cx| view.step(-1, cx)))
            .on_action(cx.listener(|view, _: &SelectDown, _, cx| view.step(1, cx)))
            .on_action(cx.listener(|view, _: &SelectTop, _, cx| view.select_end(false, cx)))
            .on_action(cx.listener(|view, _: &SelectBottom, _, cx| view.select_end(true, cx)))
            .on_action(cx.listener(|view, _: &OpenSelected, _, cx| view.open_selected(cx)))
            // Escape, the keyboard still here: the range menu closes.
            .on_action(cx.listener(|view, _: &Deselect, window, cx| {
                if view.menu {
                    view.toggle_menu(window, cx);
                }
            }))
            .size_full()
            .bg(colour::GROUND)
            .font_family(text::FAMILY)
            .text_size(px(text::META))
            .text_color(colour::TEXT)
            .pt(px(layout::TIMELINE_PAD.0))
            .px(px(layout::TIMELINE_PAD.1))
            // Rows reach past the measure by their padding (the mockup's `margin: 0 -12px`): the
            // list is that much wider, headings padded back in.
            .child(
                div()
                    .size_full()
                    .ml(px(-layout::TIMELINE_ROW_PAD.1))
                    .max_w(px(layout::TIMELINE_MAX_WIDTH + 2.0 * layout::TIMELINE_ROW_PAD.1))
                    .child(body),
            )
    }
}

/// A day's heading: its name in the primary tone, how many at its right, a hairline under it.
fn day_line(title: &str, count: usize, nth: usize) -> AnyElement {
    let heading = div()
        .debug_selector(move || format!("timeline-day-{nth}"))
        .w_full()
        .pt(px(layout::TIMELINE_DAY_TOP))
        .pb(px(layout::TIMELINE_DAY_BELOW))
        .flex()
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .text_color(colour::TEXT_SECONDARY)
        .child(div().text_color(colour::TEXT).child(SharedString::from(title.to_string())))
        .child(div().debug_selector(move || format!("timeline-day-count-{nth}")).ml_auto().child(count.to_string()));
    div()
        .w_full()
        .px(px(layout::TIMELINE_ROW_PAD.1))
        .pb(px(layout::TIMELINE_DAY_BELOW))
        .child(heading)
        .into_any_element()
}

/// How a task's line is drawn beyond its task.
#[derive(Clone, Copy)]
struct Shown {
    on: bool,
    reduce_motion: bool,
    id_width: f32,
}

/// A task done: when, its quiet dot on the day's rail, its title, id, what its code changed, its
/// assignee; selected on the selected grey. A click opens it.
fn task_line(
    id: &TaskId,
    title: &str,
    time: &str,
    code: Option<&str>,
    avatar: Option<crate::avatars::Avatar>,
    shown: Shown,
    view: gpui::WeakEntity<TimelineView>,
) -> AnyElement {
    let Shown { on, reduce_motion, id_width } = shown;
    let selector = format!("timeline-row-{id}");
    let task = id.clone();
    let rail = div()
        .relative()
        .w(px(layout::TIMELINE_DOT_COLUMN))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .top(px(-layout::TIMELINE_ROW_PAD.0))
                .bottom(px(-layout::TIMELINE_ROW_PAD.0))
                .left(px((layout::DOT - layout::HAIRLINE) / 2.0 + (layout::TIMELINE_DOT_COLUMN - layout::DOT) / 2.0))
                .w(px(layout::HAIRLINE))
                .bg(colour::HAIRLINE),
        )
        .child(dot(DotState::Done, SharedString::from(format!("timeline-dot-{id}")), reduce_motion));
    // At least as wide as the mockup's columns; a longer id widens its own.
    let quiet = |child: String, width: f32| {
        div().flex_none().min_w(px(width)).text_color(colour::TEXT_SECONDARY).whitespace_nowrap().child(child)
    };
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector)
        .flex()
        .items_center()
        .gap(px(layout::TIMELINE_GAP))
        .w_full()
        .py(px(layout::TIMELINE_ROW_PAD.0))
        .px(px(layout::TIMELINE_ROW_PAD.1))
        .rounded(px(layout::RADIUS))
        .cursor_pointer()
        .when(on, |row| row.bg(colour::SELECTED))
        .hover(|style| style.bg(colour::SELECTED))
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, |view, cx| {
                if let Some(at) = view.tasks.iter().position(|shown| *shown == task) {
                    view.selected = at;
                }
                view.open_selected(cx);
            });
        })
        .child(quiet(time.to_string(), layout::TIMELINE_TIME_COLUMN))
        .child(rail)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(text::SEMIBOLD)
                .child(SharedString::from(title.to_string())),
        )
        .child({
            let selector = format!("timeline-id-{id}");
            quiet(id.to_string(), id_width).debug_selector(move || selector)
        })
        .child(quiet(code.unwrap_or_default().to_string(), layout::TIMELINE_ID_COLUMN).flex().justify_end())
        .child(
            div()
                .flex_none()
                .size(px(layout::AVATAR))
                .children(avatar.map(|avatar| crate::board::avatar_circle(avatar, &id.to_string()))),
        )
        .into_any_element()
}

#[cfg(test)]
pub mod tests_support {
    /// The day `days` ago, as the fields say it.
    pub fn date_days_ago(days: i64) -> String {
        let now = super::unix(std::time::SystemTime::now()) - days * 86_400;
        atelier_core::timeline::date_words(atelier_core::timeline::date_of(now, super::local_offset(now)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_column_is_as_wide_as_the_longest_id_shown_and_never_narrower_than_twelve() {
        let id = |id: &str| TaskId::parse(id).unwrap();
        let char = text::ADVANCE * text::META;
        assert_eq!(id_column(&[id("m1-7"), id("m4-2")]), layout::TIMELINE_ID_COLUMN);
        assert_eq!(id_column(&[id("m1-7"), id("clicking-task-name")]), 18.0 * char);
        assert_eq!(id_column(&[]), layout::TIMELINE_ID_COLUMN);
    }
}
