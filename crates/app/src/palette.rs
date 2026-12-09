//! Go to (⌘P), commands (⇧⌘P) and search (⇧⌘F), one palette over the window (decisions.md §6,
//! `mockups/atelier-go-to.html`, `mockups/atelier-commands.html`, `mockups/atelier-search.html`,
//! `docs/plans/go-to-and-commands.md`): a field, then sections of rows, the selected one in the
//! hover grey (no `↵` beside it: David). What a row does is the workspace's to run; the palette
//! only says which was chosen.

use std::sync::Arc;

use atelier_core::board_view;
use atelier_core::fuzzy;
use atelier_core::goto::{self, Place};
use atelier_core::search::{self, Doc, Results};
use atelier_core::task::TaskId;
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Entity, EventEmitter, Focusable, HighlightStyle, MouseButton, SharedString, StyledText,
    Subscription, Task, Window, div, px,
};
use gpui_base::input::{Input, InputEvent, InputState};

use crate::dot::{DotState, dot};
use crate::form;
use crate::keymap::{self, Command, Scope};
use crate::theme::{colour, layout, text};
use crate::vault_model::VaultModel;

gpui::actions!(palette, [Up, Down, Run, Close]);

/// What a task's card in `column` says of its checks: its dot is violet or coral here as there.
fn card_checks(model: &VaultModel, task: &TaskId, column: &str) -> Option<atelier_core::checks::Card> {
    model.checks(task).and_then(|checks| checks.card(column))
}

/// Which list it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    GoTo,
    Commands,
    Search,
}

/// What a row does once chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Go(Place),
    Run(Command),
    /// A task found in a terminal: its space, that pane focused, the place shown there.
    Find {
        task: TaskId,
        pane: atelier_core::space::PaneId,
        phrase: String,
        nth: usize,
    },
}

/// The terminals search reads besides task files: open spaces' panes as they are (their readers,
/// read off the UI thread), and closed ones' as kept on this Mac (`core::histories`).
#[derive(Default)]
pub struct Terminals {
    pub live: std::collections::HashMap<TaskId, Vec<(u64, Arc<str>, atelier_terminal::session::Reader)>>,
    pub kept: Option<std::path::PathBuf>,
}

pub enum PaletteEvent {
    Chose(Choice),
    Closed,
}

impl EventEmitter<PaletteEvent> for Palette {}

struct Item {
    choice: Choice,
    name: String,
    detail: String,
    dot: Option<DotState>,
    /// Search's: the lines it was found on.
    lines: Vec<search::Line>,
}

struct Group {
    title: &'static str,
    items: Vec<Item>,
}

/// What its rows are made from.
enum Source {
    GoTo {
        model: Entity<VaultModel>,
        recent: Vec<TaskId>,
    },
    Commands {
        scopes: Vec<Scope>,
    },
    /// The vault's tasks once read (off the UI thread, as it opens), and what is being searched:
    /// a newer phrase drops the search before it.
    Search {
        model: Entity<VaultModel>,
        docs: Option<Arc<Vec<Doc>>>,
        counted: Option<String>,
        _reading: Task<()>,
        searching: Option<Task<()>>,
    },
}

pub struct Palette {
    mode: Mode,
    source: Source,
    field: Entity<InputState>,
    groups: Vec<Group>,
    selected: usize,
    _typing: Subscription,
}

impl Palette {
    /// Go to: the vault's tasks and boards, the ones you opened lately first.
    pub fn go_to(model: Entity<VaultModel>, recent: Vec<TaskId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Palette::new(Mode::GoTo, Source::GoTo { model, recent }, "Go to a task or board", window, cx)
    }

    /// Commands: what works where the focus was (`scopes`, innermost first).
    pub fn commands(scopes: Vec<Scope>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Palette::new(Mode::Commands, Source::Commands { scopes }, "Run a command", window, cx)
    }

    /// Search (⇧⌘F): every task, by what is written in it.
    pub fn search(
        model: Entity<VaultModel>,
        terminals: Terminals,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Where each task sits is taken here, where the vault is; its file is read elsewhere,
        // and so is what its terminals show.
        let (root, cards) = {
            let model = model.read(cx);
            (model.root().to_path_buf(), search::cards(model.vault()))
        };
        let reading = cx.background_executor().spawn(async move {
            let live = terminals
                .live
                .into_iter()
                .map(|(task, panes)| {
                    let panes = panes
                        .into_iter()
                        .map(|(pane, name, reader)| search::Pane { pane, name, lines: reader.lines() })
                        .collect();
                    (task, panes)
                })
                .collect();
            search::read_with_terminals(&root, &cards, terminals.kept.as_deref(), &live)
        });
        let read = cx.spawn(async move |palette, cx| {
            let docs = Arc::new(reading.await);
            let _ = palette.update(cx, |palette, cx| {
                if let Source::Search { docs: read, .. } = &mut palette.source {
                    *read = Some(docs);
                }
                palette.refresh(cx);
            });
        });
        let source = Source::Search { model, docs: None, counted: None, _reading: read, searching: None };
        Palette::new(Mode::Search, source, "Search all tasks in the vault", window, cx)
    }

    /// Search's footer count, once it has searched.
    #[cfg(test)]
    pub fn counted(&self) -> Option<String> {
        match &self.source {
            Source::Search { counted, .. } => counted.clone(),
            _ => None,
        }
    }

    /// What a search found, shown: the selection back on its first row.
    fn found(&mut self, results: Results, cx: &mut Context<Self>) {
        let Source::Search { model, counted, .. } = &mut self.source else { return };
        // Nothing typed says nothing; a phrase found nowhere says so.
        let typed = !self.field.read(cx).value().trim().is_empty();
        *counted = typed.then(|| search::counted(&results));
        let agents = model.read(cx).agents().read(cx).agents();
        let checks = |found: &search::Found| card_checks(model.read(cx), &found.card.id, &found.card.column);
        let items: Vec<Item> = results
            .found
            .into_iter()
            .map(|found| Item {
                dot: Some(
                    board_view::state(agents.of_task(&found.card.id).lit(), checks(&found).as_ref(), found.card.done)
                        .into(),
                ),
                detail: format!("{} \u{b7} {}", found.card.board, found.card.column),
                // Found in a terminal: opened on that pane, its first place there shown.
                choice: match found.lines.iter().find_map(|line| match &line.at {
                    search::At::Terminal { pane, nth, .. } => Some((*pane, *nth)),
                    _ => None,
                }) {
                    Some((pane, nth)) => Choice::Find {
                        task: found.card.id,
                        pane: atelier_core::space::PaneId(pane),
                        phrase: self.field.read(cx).value().trim().to_string(),
                        nth,
                    },
                    None => Choice::Go(Place::Task(found.card.id)),
                },
                name: found.name,
                lines: found.lines,
            })
            .collect();
        self.groups = if items.is_empty() { Vec::new() } else { vec![Group { title: "", items }] };
        self.selected = 0;
        cx.notify();
    }

    fn new(mode: Mode, source: Source, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| form::input(InputState::new(window, cx).placeholder(placeholder)));
        let typing = cx.subscribe(&field, |palette, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                palette.refresh(cx);
            }
        });
        let mut palette = Palette { mode, source, field, groups: Vec::new(), selected: 0, _typing: typing };
        palette.refresh(cx);
        palette
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The selected row, counted across sections.
    #[cfg(test)]
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Gives the keyboard to its field.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.field.read(cx).focus_handle(cx), cx);
    }

    /// The rows again for what is typed, the first selected.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = self.field.read(cx).value().to_string();
        self.groups = match &mut self.source {
            Source::GoTo { model, recent } => {
                let model = model.read(cx);
                let checks = |task: &TaskId, column: &str| card_checks(model, task, column);
                let others = crate::vaults::others(cx);
                goto::sections(model.vault(), model.agents().read(cx).agents(), &checks, &others, recent, &query)
                    .into_iter()
                    .map(|section| Group {
                        title: section.title,
                        items: section
                            .rows
                            .into_iter()
                            .map(|row| Item {
                                choice: Choice::Go(row.place),
                                name: row.name,
                                detail: row.detail,
                                dot: row.dot.map(DotState::from),
                                lines: Vec::new(),
                            })
                            .collect(),
                    })
                    .collect()
            }
            Source::Commands { scopes } => {
                let named = keymap::named(scopes);
                let items: Vec<Item> = fuzzy::rank(&query, &named, |(_, name)| name)
                    .into_iter()
                    .map(|(command, name)| Item {
                        choice: Choice::Run(*command),
                        name: name.to_string(),
                        detail: keymap::shown(*command),
                        dot: None,
                        lines: Vec::new(),
                    })
                    .collect();
                if items.is_empty() { Vec::new() } else { vec![Group { title: "commands", items }] }
            }
            Source::Search { docs, searching, .. } => {
                // Until the vault is read, nothing to search; then the latest phrase, off the UI
                // thread, its rows shown once found.
                let Some(docs) = docs.clone() else { return };
                let found = cx.background_executor().spawn(async move { search::search(&docs, &query) });
                *searching = Some(cx.spawn(async move |palette, cx| {
                    let results = found.await;
                    let _ = palette.update(cx, |palette, cx| palette.found(results, cx));
                }));
                return;
            }
        };
        self.selected = 0;
        cx.notify();
    }

    fn count(&self) -> usize {
        self.groups.iter().map(|group| group.items.len()).sum()
    }

    /// ↑ / ↓: the selection moves across sections, kept within them.
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let last = self.count().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(by).min(last);
        cx.notify();
    }

    /// Runs the row at `index`, counted across sections.
    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        let chosen = self.groups.iter().flat_map(|group| &group.items).nth(index).map(|item| item.choice.clone());
        if let Some(choice) = chosen {
            cx.emit(PaletteEvent::Chose(choice));
        }
    }
}

impl Palette {
    /// A row of search: its task's dot, name and place, then the lines it was found on, each with
    /// where it is (`spec :8`) and the phrase in the primary tone.
    fn search_row(
        &self,
        item: &Item,
        this: usize,
        selected: bool,
        reduce_motion: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (row_y, row_x) = layout::PALETTE_ROW_PAD;
        let marked = HighlightStyle { color: Some(colour::TEXT.into()), ..HighlightStyle::default() };
        let head = div()
            .flex()
            .items_center()
            .gap(px(layout::PALETTE_ROW_GAP))
            .text_size(px(text::META))
            .children(
                item.dot.map(|state| dot(state, SharedString::from(format!("palette-dot-{this}")), reduce_motion)),
            )
            .child(div().min_w_0().truncate().font_weight(text::SEMIBOLD).child(SharedString::from(item.name.clone())))
            .child(
                div()
                    .ml_auto()
                    .flex_none()
                    .text_color(colour::TEXT_SECONDARY)
                    .child(SharedString::from(item.detail.clone())),
            );
        let lines = item.lines.iter().enumerate().map(|(at, line)| {
            let selector = format!("search-line-{this}-{at}");
            let marks = line.marks.iter().map(|mark| (mark.clone(), marked));
            div()
                .flex()
                .gap(px(layout::PALETTE_ROW_GAP))
                .pl(px(layout::SEARCH_LINE_INSET))
                .text_size(px(text::META))
                .text_color(colour::TEXT_SECONDARY)
                .child(
                    div()
                        .debug_selector(move || selector)
                        .flex_none()
                        .min_w(px(layout::SEARCH_LABEL_WIDTH))
                        .child(line.at.label()),
                )
                .child(div().min_w_0().truncate().child(StyledText::new(line.text.clone()).with_highlights(marks)))
        });
        let selector = format!("palette-row-{this}");
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .flex()
            .flex_col()
            .gap(px(layout::SEARCH_ROW_SPACING))
            .py(px(row_y))
            .px(px(row_x))
            .rounded(px(layout::PALETTE_ROW_RADIUS))
            .cursor_pointer()
            .when(selected, |row| row.bg(colour::HOVER))
            .hover(|row| row.bg(colour::HOVER))
            .on_click(cx.listener(move |palette, _, _, cx| palette.choose(this, cx)))
            .child(head)
            .children(lines)
            .into_any_element()
    }

    /// Search's footer: what it found, and where it looks.
    fn search_footer(&self) -> impl IntoElement {
        let counted = match &self.source {
            Source::Search { counted, .. } => counted.clone().unwrap_or_default(),
            _ => String::new(),
        };
        let (pad_y, pad_x) = layout::SEARCH_FOOTER_PAD;
        div()
            .debug_selector(|| "search-footer".into())
            .flex()
            .gap(px(layout::SEARCH_FOOTER_GAP))
            .py(px(pad_y))
            .px(px(pad_x))
            .border_t(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .child(counted)
            .child(div().ml_auto().child("titles \u{b7} task files \u{b7} terminals"))
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let search = self.mode == Mode::Search;
        let widest = if search { layout::SEARCH_WIDTH } else { layout::PALETTE_WIDTH };
        let width = widest.min(f32::from(viewport.width) - 2.0 * layout::SHEET_MARGIN).max(0.0);
        let field = div()
            .debug_selector(|| "palette-field".into())
            .h(px(layout::PALETTE_FIELD_HEIGHT))
            .px(px(layout::PALETTE_FIELD_PAD_X))
            .flex()
            .items_center()
            .gap(px(layout::PALETTE_FIELD_GAP))
            .border_b(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .child(div().text_color(colour::YOU).child("\u{203A}"))
            .child(div().flex_1().child(Input::new(&self.field)))
            // Escape closes it too, never printed (revamp item 12e).
            .child(
                crate::chrome::icon_button_sized(
                    "palette-close".into(),
                    "palette-close".into(),
                    "icons/close.svg",
                    layout::SHEET_CLOSE_ICON,
                )
                .mr(px(layout::SHEET_CLOSE_MARGIN))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Closed))),
            );
        let (title_y, title_x) = layout::PALETTE_TITLE_PAD;
        let (row_y, row_x) = layout::PALETTE_ROW_PAD;
        let reduce_motion = cx.reduce_motion();
        let mut index = 0;
        let mut sections = Vec::new();
        for (at, group) in self.groups.iter().enumerate() {
            if at > 0 {
                sections.push(
                    div()
                        .h(px(layout::HAIRLINE))
                        .mx(px(layout::PALETTE_RULE_INSET))
                        .bg(colour::HAIRLINE)
                        .into_any_element(),
                );
            }
            let rows = group.items.iter().map(|item| {
                let this = index;
                index += 1;
                let selected = this == self.selected;
                if search {
                    return self.search_row(item, this, selected, reduce_motion, cx);
                }
                let selector = format!("palette-row-{this}");
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .flex()
                    .items_center()
                    .gap(px(layout::PALETTE_ROW_GAP))
                    .py(px(row_y))
                    .px(px(row_x))
                    .rounded(px(layout::PALETTE_ROW_RADIUS))
                    .cursor_pointer()
                    .when(selected, |row| row.bg(colour::HOVER))
                    .hover(|row| row.bg(colour::HOVER))
                    .on_click(cx.listener(move |palette, _, _, cx| palette.choose(this, cx)))
                    .children(
                        item.dot
                            .map(|state| dot(state, SharedString::from(format!("palette-dot-{this}")), reduce_motion)),
                    )
                    // A long name is cut, never its place: the board and column stay whole.
                    .child(div().min_w_0().truncate().child(SharedString::from(item.name.clone())))
                    .child(
                        div()
                            .debug_selector(move || format!("palette-detail-{this}"))
                            .flex_none()
                            .ml_auto()
                            .text_size(px(text::META))
                            .text_color(colour::TEXT_SECONDARY)
                            .child(SharedString::from(item.detail.clone())),
                    )
                    .into_any_element()
            });
            let title = (!group.title.is_empty()).then(|| {
                div()
                    .py(px(title_y))
                    .px(px(title_x))
                    .text_size(px(text::META))
                    .text_color(colour::TEXT_SECONDARY)
                    .child(group.title)
            });
            let rows: Vec<AnyElement> = rows.collect();
            let spaced = if search { layout::SEARCH_ROW_SPACING } else { 0.0 };
            sections.push(div().flex().flex_col().gap(px(spaced)).children(title).children(rows).into_any_element());
        }
        // Search's footer says what it found, nothing found included.
        if self.groups.is_empty() && !search {
            sections.push(
                div()
                    .py(px(title_y))
                    .px(px(title_x))
                    .text_size(px(text::META))
                    .text_color(colour::TEXT_SECONDARY)
                    .child("nothing matches")
                    .into_any_element(),
            );
        }
        let panel = form::sheet()
            .id("palette")
            .debug_selector(|| "palette".into())
            .key_context("Palette")
            .on_action(cx.listener(|palette, _: &Up, _, cx| palette.step(-1, cx)))
            .on_action(cx.listener(|palette, _: &Down, _, cx| palette.step(1, cx)))
            .on_action(cx.listener(|palette, _: &Run, _, cx| palette.choose(palette.selected, cx)))
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(PaletteEvent::Closed)))
            // A click inside is the panel's, not the backdrop's.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .top(px(layout::PALETTE_TOP))
            .left(px(((f32::from(viewport.width) - width) / 2.0).max(0.0)))
            .w(px(width))
            .text_size(px(text::BODY))
            .text_color(colour::TEXT)
            .child(field)
            .when(!sections.is_empty(), |panel| {
                panel.child(
                    div().p(px(layout::PALETTE_PAD)).flex().flex_col().gap(px(layout::PALETTE_PAD)).children(sections),
                )
            })
            .when(search, |panel| panel.child(self.search_footer()));
        form::backdrop("palette-backdrop", viewport)
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Closed)))
            .child(panel)
    }
}
