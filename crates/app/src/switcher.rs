//! The vault switcher at the top of the sidebar, and its menu (decisions.md §4 Several vaults,
//! `mockups/atelier-vault-menu.html`, `mockups/atelier-board.html`): the vault shown, a blue dot
//! when another waits on you; open, this Mac's vaults with their agents, the keys that switch.

use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{
    Context, Entity, FocusHandle, MouseButton, Pixels, Point, SharedString, Subscription, Window, deferred, div, px,
    svg,
};
use gpui_base::input::{Input, InputEvent, InputState};

use crate::dot::{DotState, dot};
use crate::menu;
use crate::theme::{colour, layout, text};
use crate::vaults::{self, Live, Vaults};

/// What the switcher asks of its window: Add vault… and Remove from Atelier… open their sheets
/// over the window.
pub enum SwitcherEvent {
    AddVault,
    Remove(PathBuf),
}

impl gpui::EventEmitter<SwitcherEvent> for Switcher {}

pub struct Switcher {
    open: bool,
    focus: FocusHandle,
    /// A vault's own menu (right-click its row): which row, and where the click was.
    row_menu: Option<(usize, Point<Pixels>)>,
    /// A vault being renamed in its row: its folder, its field.
    renaming: Option<(PathBuf, Entity<InputState>, Subscription)>,
    /// Every open vault's agents, followed: the dot is about the vaults not shown.
    _agents: Vec<Subscription>,
    _vaults: Subscription,
}

impl Switcher {
    pub fn new(cx: &mut Context<Self>) -> Switcher {
        // A vault opening (behind, or added) is followed too.
        let vaults = cx.observe_global::<Vaults>(|switcher, cx| {
            switcher.follow(cx);
            cx.notify();
        });
        let mut switcher = Switcher {
            open: false,
            focus: cx.focus_handle(),
            row_menu: None,
            renaming: None,
            _agents: Vec::new(),
            _vaults: vaults,
        };
        switcher.follow(cx);
        switcher
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let agents: Vec<_> = cx
            .try_global::<Vaults>()
            .map(|vaults| vaults.all().iter().map(|open| open.model.read(cx).agents().clone()).collect())
            .unwrap_or_default();
        self._agents = agents.iter().map(|agents| cx.observe(agents, |_, _, cx| cx.notify())).collect();
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = !self.open;
        if self.open {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.open || self.row_menu.is_some() {
            (self.open, self.row_menu) = (false, None);
            cx.notify();
        }
    }

    /// Rename…: the row's name becomes its field. Return or clicking away keeps it, Escape leaves
    /// it as it was.
    fn rename(&mut self, path: PathBuf, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        let field = cx.new(|cx| {
            let mut input = crate::form::input(InputState::new(window, cx));
            input.set_value(name, window, cx);
            input
        });
        let kept = cx.subscribe(&field, |switcher, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let name = field.read(cx).value().to_string();
                switcher.keep_name(name, cx);
            }
        });
        window.focus(&gpui::Focusable::focus_handle(field.read(cx), cx), cx);
        self.renaming = Some((path, field, kept));
        cx.notify();
    }

    fn keep_name(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some((path, _, _)) = self.renaming.take() {
            vaults::rename(&path, &name, cx);
            cx.notify();
        }
    }
}

/// What each open vault's agents and sync say, by its folder; and which vault is shown.
fn live(cx: &gpui::App) -> (Vec<(PathBuf, Live)>, Option<PathBuf>) {
    let Some(vaults) = cx.try_global::<Vaults>() else { return (Vec::new(), None) };
    let live = vaults
        .all()
        .iter()
        .map(|open| {
            let (working, waiting) = open.model.read(cx).agents().read(cx).agents().counts();
            (open.root.clone(), Live { working, waiting, syncs: open.git.read(cx).syncs() })
        })
        .collect();
    (live, vaults.shown().map(|open| open.root.clone()))
}

impl Render for Switcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (live, shown) = live(cx);
        let known = vaults::known(cx).to_vec();
        let real = |path: &Path| vaults::real_of(path, cx);
        let said = |path: &Path| {
            let root = real(path)?;
            live.iter().find(|(open, _)| *open == root).map(|(_, said)| *said)
        };
        let current =
            shown.as_ref().and_then(|shown| known.iter().find(|vault| real(&vault.path).as_ref() == Some(shown)));
        let name = current.map_or_else(
            || shown.as_deref().map(atelier_core::settings::name_of).unwrap_or_default(),
            |vault| vault.name.clone(),
        );
        // Another vault waits on you: what tells you to switch.
        let elsewhere = live.iter().any(|(root, said)| Some(root) != shown.as_ref() && said.waiting > 0);
        let reduce_motion = cx.reduce_motion();
        let (pad_y, pad_x) = layout::SWITCHER_PAD;
        let button = div()
            .id("vault-switcher")
            .debug_selector(|| "vault-switcher".into())
            .flex()
            .items_center()
            .gap(px(layout::SWITCHER_GAP))
            .py(px(pad_y))
            .px(px(pad_x))
            .rounded(px(layout::RADIUS))
            .cursor_pointer()
            .text_size(px(text::META))
            .text_color(if self.open { colour::TEXT } else { colour::TEXT_SECONDARY })
            .when(self.open, |button| button.bg(colour::HOVER))
            .on_click(cx.listener(|switcher, _, window, cx| switcher.toggle(window, cx)))
            .child(SharedString::from(name))
            .child(
                svg()
                    .path("icons/chevron-down.svg")
                    .size(px(layout::SWITCHER_CHEVRON))
                    .text_color(colour::TEXT_SECONDARY),
            )
            .children(elsewhere.then(|| {
                div().debug_selector(|| "vault-switcher-dot".into()).child(dot(
                    DotState::Waiting,
                    "vault-switcher-dot",
                    reduce_motion,
                ))
            }));
        // The menu's rows, read once for the menu and a row's own menu, and only while open.
        let current_path = current.map(|vault| vault.path.clone());
        let all_rows = match self.open {
            true => vaults::menu_rows(&known, &said, current_path.as_deref(), std::env::home_dir().as_deref()),
            false => Vec::new(),
        };
        let menu = self.open.then(|| {
            let rows = all_rows.clone();
            let row_count = rows.len();
            let rows = rows.into_iter().enumerate().map(|(at, row)| {
                let selector = format!("vault-row-{at}");
                let (item_y, item_x) = layout::MENU_ITEM_PAD;
                let count = |state, n: usize, id: String| {
                    (n > 0).then(|| {
                        let selector = id.clone();
                        div()
                            .debug_selector(move || selector)
                            .flex()
                            .items_center()
                            .gap(px(layout::VAULT_COUNT_GAP))
                            .child(dot(state, SharedString::from(id), reduce_motion))
                            .child(n.to_string())
                    })
                };
                let path = row.path.clone();
                let renaming = self.renaming.as_ref().filter(|(renamed, _, _)| *renamed == row.path);
                let name: gpui::AnyElement = match renaming {
                    Some((_, field, _)) => div()
                        .debug_selector(|| "vault-rename-field".into())
                        .text_size(px(text::BODY))
                        .on_key_down(cx.listener(|switcher, event: &gpui::KeyDownEvent, _, cx| {
                            if event.keystroke.key == "escape" {
                                switcher.renaming = None;
                                cx.notify();
                                cx.stop_propagation();
                            }
                        }))
                        .child(Input::new(field))
                        .into_any_element(),
                    None => div()
                        .text_size(px(text::BODY))
                        .text_color(colour::TEXT)
                        .child(row.name.clone())
                        .into_any_element(),
                };
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .flex()
                    .items_center()
                    .gap(px(layout::VAULT_ROW_GAP))
                    .py(px(item_y))
                    .px(px(item_x))
                    .rounded(px(layout::RADIUS))
                    .cursor_pointer()
                    .when(row.current, |row| row.bg(colour::HOVER))
                    .hover(|row| row.bg(colour::HOVER))
                    .on_click(cx.listener(move |switcher, _, window, cx| {
                        if switcher.renaming.is_none() {
                            switcher.close(cx);
                            vaults::switch(&path, window, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |switcher, event: &gpui::MouseDownEvent, _, cx| {
                            switcher.row_menu = Some((at, event.position));
                            cx.notify();
                            cx.stop_propagation();
                        }),
                    )
                    .child(div().flex_1().min_w_0().flex().flex_col().child(name).child(
                        div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child(row.folder.clone()),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(layout::VAULT_COUNT_GAP))
                            .text_size(px(text::META))
                            .text_color(colour::TEXT_SECONDARY)
                            .children(count(DotState::Thinking, row.working, format!("vault-working-{at}")))
                            .children(count(DotState::Waiting, row.waiting, format!("vault-waiting-{at}")))
                            .children(row.current.then(|| {
                                div().ml(px(layout::VAULT_CHECK_GAP)).text_color(colour::TEXT).child("\u{2713}")
                            })),
                    )
            });
            let add = menu::item("vault-add".into(), "Add vault\u{2026}", "", true, false).on_click(cx.listener(
                |switcher, _, _, cx| {
                    switcher.close(cx);
                    cx.emit(SwitcherEvent::AddVault);
                },
            ));
            let reveal = current_path.clone();
            let finder = menu::item("vault-show-in-finder".into(), "Show in Finder", "", true, false).on_click(
                cx.listener(move |switcher, _, _, cx| {
                    switcher.close(cx);
                    if let Some(folder) = reveal.clone() {
                        reveal_in_finder(folder, cx);
                    }
                }),
            );
            let hint = vaults::switch_hint(row_count).map(|hint| {
                div()
                    .py(px(layout::MENU_LABEL_PAD.0))
                    .px(px(layout::MENU_LABEL_PAD.1))
                    .text_size(px(text::META))
                    .text_color(colour::TEXT_SECONDARY)
                    .child(hint)
            });
            let panel = menu::panel(layout::VAULT_MENU_WIDTH)
                .debug_selector(|| "vault-menu".into())
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|switcher, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        switcher.close(cx);
                        cx.stop_propagation();
                    }
                }))
                // A vault's own menu open over it takes its clicks, wherever it falls: it closes
                // first, as a menu over a menu does.
                .on_mouse_down_out(cx.listener(|switcher, _, _, cx| {
                    if switcher.row_menu.is_none() {
                        switcher.close(cx);
                    }
                }))
                .child(menu::label("vaults"))
                .children(rows)
                .child(menu::rule())
                .child(add)
                .child(finder)
                .children(hint.map(|hint| div().child(menu::rule()).child(hint)));
            let below =
                gpui::point(px(0.0), px(text::META * text::LINE_HEIGHT + 2.0 * pad_y + layout::VAULT_MENU_BELOW));
            deferred(gpui::anchored().offset(below).snap_to_window_with_margin(px(layout::MENU_BELOW)).child(panel))
                .with_priority(2)
        });
        let row_menu = self.row_menu.filter(|_| self.open).and_then(|(at, position)| {
            let row = all_rows.get(at)?.clone();
            Some(self.row_menu_element(at, row, all_rows.len(), position, cx))
        });
        div()
            .relative()
            .flex()
            .child(button)
            .children(menu.map(|menu| div().absolute().top_0().left_0().child(menu)))
            .children(row_menu)
    }
}

impl Switcher {
    /// A vault's own menu, where its row was right-clicked (`atelier-vault-remove-menu`).
    fn row_menu_element(
        &self,
        at: usize,
        row: vaults::MenuRow,
        count: usize,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use crate::keymap::Command::*;
        let keys = [Vault1, Vault2, Vault3, Vault4, Vault5, Vault6, Vault7, Vault8, Vault9];
        let key = keys.get(at).map(|key| crate::keymap::shown(*key)).unwrap_or_default();
        let dimmed = |item: gpui::Stateful<gpui::Div>, enabled: bool| match enabled {
            true => item,
            false => item.text_color(colour::TEXT_SECONDARY),
        };
        let (switch_to, reveal, renamed, removed) =
            (row.path.clone(), row.path.clone(), row.path.clone(), row.path.clone());
        let name = row.name.clone();
        let switch = dimmed(menu::item("vault-switch-to".into(), "Switch to", key, !row.current, false), !row.current)
            .when(!row.current, |item| {
                item.on_click(cx.listener(move |switcher, _, window, cx| {
                    switcher.close(cx);
                    vaults::switch(&switch_to, window, cx);
                }))
            });
        let finder = menu::item("vault-show".into(), "Show in Finder", "", true, false).on_click(cx.listener(
            move |switcher, _, _, cx| {
                switcher.close(cx);
                reveal_in_finder(reveal.clone(), cx);
            },
        ));
        let rename = menu::item("vault-rename".into(), "Rename\u{2026}", "", true, false).on_click(
            cx.listener(move |switcher, _, window, cx| switcher.rename(renamed.clone(), name.clone(), window, cx)),
        );
        // The last vault stays: there is always one to show.
        let removable = count > 1;
        let remove =
            dimmed(menu::destructive("vault-remove".into(), "Remove from Atelier\u{2026}", "", removable), removable)
                .when(removable, |item| {
                    item.on_click(cx.listener(move |switcher, _, _, cx| {
                        switcher.close(cx);
                        cx.emit(SwitcherEvent::Remove(removed.clone()));
                    }))
                });
        let panel = menu::panel(layout::VAULT_ROW_MENU_WIDTH)
            .debug_selector(|| "vault-row-menu".into())
            .on_mouse_down_out(cx.listener(|switcher, _, _, cx| {
                switcher.row_menu = None;
                cx.notify();
            }))
            .child(switch)
            .child(finder)
            .child(rename)
            .child(menu::rule())
            .child(remove);
        let corner = gpui::anchored().position_mode(gpui::AnchoredPositionMode::Window).position(position);
        deferred(corner.snap_to_window_with_margin(px(layout::MENU_BELOW)).child(panel))
            .with_priority(3)
            .into_any_element()
    }
}

/// Opens a vault's folder in Finder, off the UI thread; what fails is said in the status bar.
fn reveal_in_finder(folder: PathBuf, cx: &mut Context<Switcher>) {
    let opening = cx.background_executor().spawn({
        let folder = folder.clone();
        async move { std::process::Command::new("open").arg(&folder).status() }
    });
    cx.spawn(async move |_, cx| {
        let failed = match opening.await {
            Ok(status) if status.success() => None,
            Ok(status) => Some(format!("Finder could not show {} ({status})", folder.display())),
            Err(e) => Some(format!("Finder could not show {}: {e}", folder.display())),
        };
        if let Some(said) = failed {
            cx.update(|cx| vaults::say(said, cx));
        }
    })
    .detach();
}
