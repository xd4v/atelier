//! Go to (⌘P) and commands (⇧⌘P), one palette over the window (decisions.md §6,
//! `mockups/atelier-go-to.html`, `mockups/atelier-commands.html`,
//! `docs/plans/go-to-and-commands.md`): a field, then sections of rows, the selected one marked
//! `↵`. What a row does is the workspace's to run; the palette only says which was chosen.

use atelier_core::fuzzy;
use atelier_core::goto::{self, Place};
use atelier_core::task::TaskId;
use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, Focusable, MouseButton, SharedString, Subscription, Window, div, px};
use gpui_base::input::{Input, InputEvent, InputState};

use crate::agents_model::AgentsHandle;
use crate::dot::{DotState, dot};
use crate::form;
use crate::keymap::{self, Command, Scope};
use crate::theme::{colour, layout, text};
use crate::vault_model::VaultModel;

gpui::actions!(palette, [Up, Down, Run, Close]);

/// Which list it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    GoTo,
    Commands,
}

/// What a row does once chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Go(Place),
    Run(Command),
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
}

struct Group {
    title: &'static str,
    items: Vec<Item>,
}

/// What its rows are made from.
enum Source {
    GoTo { model: Entity<VaultModel>, recent: Vec<TaskId> },
    Commands { scopes: Vec<Scope> },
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
        self.groups = match &self.source {
            Source::GoTo { model, recent } => {
                let none = atelier_core::agents::Agents::default();
                let agents = cx.try_global::<AgentsHandle>().map_or(&none, |handle| handle.0.read(cx).agents());
                goto::sections(model.read(cx).vault(), agents, recent, &query)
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
                    })
                    .collect();
                if items.is_empty() { Vec::new() } else { vec![Group { title: "commands", items }] }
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

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = layout::PALETTE_WIDTH.min(f32::from(viewport.width) - 2.0 * layout::SHEET_MARGIN).max(0.0);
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
                    .when(selected, |row| {
                        row.child(
                            div()
                                .text_size(px(text::META))
                                .text_color(colour::YOU)
                                .child(keymap::shown(Command::PaletteRun)),
                        )
                    })
                    .into_any_element()
            });
            let title = div()
                .py(px(title_y))
                .px(px(title_x))
                .text_size(px(text::META))
                .text_color(colour::TEXT_SECONDARY)
                .child(group.title);
            sections.push(div().flex().flex_col().child(title).children(rows.collect::<Vec<_>>()).into_any_element());
        }
        if self.groups.is_empty() {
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
            .child(div().p(px(layout::PALETTE_PAD)).flex().flex_col().gap(px(layout::PALETTE_PAD)).children(sections));
        form::backdrop("palette-backdrop", viewport)
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Closed)))
            .child(panel)
    }
}
