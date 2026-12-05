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

/// The command that shows a sign-off's changes, every file.
const SHOW_CHANGES: &str = "Show changes \u{b7} all files";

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
    /// The task's changes on screen: one file (as the changes view shows it), or every file.
    Changes(Option<String>),
}

/// What a sign-off's task changed, offered among the commands (`atelier-diff-palette`): its
/// counts in all, and each file as it is shown, by name, with its counts.
#[derive(Clone, Debug, Default)]
pub struct TaskChanges {
    pub counts: String,
    pub files: Vec<(String, String, String)>,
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
        changes: Option<TaskChanges>,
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
    pub fn commands(
        scopes: Vec<Scope>,
        changes: Option<TaskChanges>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Palette::new(Mode::Commands, Source::Commands { scopes, changes }, "Run a command", window, cx)
    }

    /// Search (⇧⌘F): every task, by what is written in it.
    pub fn search(model: Entity<VaultModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Where each task sits is taken here, where the vault is; its file is read elsewhere.
        let (root, cards) = {
            let model = model.read(cx);
            (model.root().to_path_buf(), search::cards(model.vault()))
        };
        let reading = cx.background_executor().spawn(async move { search::read(&root, &cards) });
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
        let items: Vec<Item> = results
            .found
            .into_iter()
            .map(|found| Item {
                dot: Some(board_view::state(agents.of_task(&found.card.id).lit(), found.card.done).into()),
                detail: format!("{} \u{b7} {}", found.card.board, found.card.column),
                choice: Choice::Go(Place::Task(found.card.id)),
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
                goto::sections(model.vault(), model.agents().read(cx).agents(), recent, &query)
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
            Source::Commands { scopes, changes } => {
                let named = keymap::named(scopes);
                let mut items: Vec<Item> = Vec::new();
                // On a sign-off: its changes, first when asked for (`atelier-diff-palette`).
                let show = SHOW_CHANGES;
                let asked = query.trim().is_empty() || fuzzy::score(&query, show).is_some();
                if let Some(changes) = changes.as_ref().filter(|_| asked) {
                    items.push(Item {
                        choice: Choice::Changes(None),
                        name: show.into(),
                        detail: changes.counts.clone(),
                        dot: None,
                        lines: Vec::new(),
                    });
                }
                items.extend(fuzzy::rank(&query, &named, |(_, name)| name).into_iter().map(|(command, name)| Item {
                    choice: Choice::Run(*command),
                    name: name.to_string(),
                    detail: keymap::shown(*command),
                    dot: None,
                    lines: Vec::new(),
                }));
                let mut groups = Vec::new();
                if !items.is_empty() {
                    groups.push(Group { title: "commands", items });
                }
                // Its files: those whose name is typed, or all of them when its changes are.
                if let Some(changes) = changes.as_ref() {
                    let files: Vec<Item> = changes
                        .files
                        .iter()
                        .filter(|(_, name, _)| asked || fuzzy::score(&query, name).is_some())
                        .map(|(shown, name, words)| Item {
                            choice: Choice::Changes(Some(shown.clone())),
                            name: name.clone(),
                            detail: words.clone(),
                            dot: None,
                            lines: Vec::new(),
                        })
                        .collect();
                    if !files.is_empty() && !query.trim().is_empty() {
                        groups.push(Group { title: "changed in this task", items: files });
                    }
                }
                groups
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
    /// where it is (`body :8`) and the phrase in the primary tone.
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
                        .w(px(layout::SEARCH_LABEL_WIDTH))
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
            .child(div().ml_auto().child("titles \u{b7} bodies \u{b7} commands"))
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
            .child(
                div()
                    .text_size(px(text::META))
                    .text_color(colour::TEXT_SECONDARY)
                    .child(keymap::shown(Command::PaletteClose)),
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
                    .child(SharedString::from(item.name.clone()))
                    .child(
                        div()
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
