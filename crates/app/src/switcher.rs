//! The vault switcher at the top of the sidebar, and its menu (decisions.md §4 Several vaults,
//! `mockups/atelier-vault-menu.html`, `mockups/atelier-board.html`): the vault shown, a blue dot
//! when another waits on you; open, this Mac's vaults with their agents, the keys that switch.

use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{Context, FocusHandle, SharedString, Subscription, Window, deferred, div, px, svg};

use crate::dot::{DotState, dot};
use crate::menu;
use crate::theme::{colour, layout, text};
use crate::vaults::{self, Live, Vaults};

/// What the switcher asks of its window: Add vault… opens its sheet over the window.
pub enum SwitcherEvent {
    AddVault,
}

impl gpui::EventEmitter<SwitcherEvent> for Switcher {}

pub struct Switcher {
    open: bool,
    focus: FocusHandle,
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
        let mut switcher = Switcher { open: false, focus: cx.focus_handle(), _agents: Vec::new(), _vaults: vaults };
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
        if self.open {
            self.open = false;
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
        let menu = self.open.then(|| {
            let home = std::env::home_dir();
            let current_path = current.map(|vault| vault.path.clone());
            let rows = vaults::menu_rows(&known, &said, current_path.as_deref(), home.as_deref());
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
                        switcher.close(cx);
                        vaults::switch(&path, window, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(text::BODY)).text_color(colour::TEXT).child(row.name.clone()))
                            .child(
                                div()
                                    .text_size(px(text::META))
                                    .text_color(colour::TEXT_SECONDARY)
                                    .child(row.folder.clone()),
                            ),
                    )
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
                .on_mouse_down_out(cx.listener(|switcher, _, _, cx| switcher.close(cx)))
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
        div().relative().flex().child(button).children(menu.map(|menu| div().absolute().top_0().left_0().child(menu)))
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
