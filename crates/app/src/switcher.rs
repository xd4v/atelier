//! The vault switcher at the top of the sidebar, and its menu (decisions.md §4 Several vaults,
//! `mockups/atelier-vault-menu.html`, `mockups/atelier-board.html`): the vault shown, a blue dot
//! when another waits on you; open, this Mac's vaults with their agents, the keys that switch.
//! A vault row drags among the others to reorder them, its key following its place.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Bounds, Context, Entity, FocusHandle, Hsla, MouseButton, Pixels, Point, SharedString, Subscription, WeakEntity,
    Window, canvas, deferred, div, px, relative, svg,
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
    /// Open a folder…: the system's panel, then the folder as a vault.
    OpenFolder,
    Remove(PathBuf),
}

impl gpui::EventEmitter<SwitcherEvent> for Switcher {}

pub struct Switcher {
    open: bool,
    focus: FocusHandle,
    /// Where the keyboard was when the menu opened: given back when it closes from the keys or
    /// the switcher, so the window's keys never point at a menu no longer drawn.
    keyboard: Option<FocusHandle>,
    /// A vault's own menu (right-click its row): which row, and where the click was.
    row_menu: Option<(usize, Point<Pixels>)>,
    /// A vault being renamed in its row: its folder, its field.
    renaming: Option<(PathBuf, Entity<InputState>, Subscription)>,
    /// The vault row being dragged, while it is.
    dragging: Option<usize>,
    /// Where it lands if let go now: the gap before the row there (the count, after the last).
    landing: Option<usize>,
    /// Each vault row's place as last painted: where a drag lands, how wide its copy is.
    rows: Rc<RefCell<Vec<Bounds<Pixels>>>>,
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
            keyboard: None,
            row_menu: None,
            renaming: None,
            dragging: None,
            landing: None,
            rows: Rc::default(),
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
        if self.open {
            return self.give_back(window, cx);
        }
        self.open = true;
        self.keyboard = window.focused(cx).filter(|focused| *focused != self.focus);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Closes the menu and gives the keyboard back where it was.
    fn give_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        if let Some(keyboard) = self.keyboard.take() {
            window.focus(&keyboard, cx);
        }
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
        let kept = cx.subscribe_in(&field, window, |switcher, field, event: &InputEvent, window, cx| {
            let name = field.read(cx).value().to_string();
            match event {
                // Kept from the keys: the menu has them again. Clicking away, what was clicked does.
                InputEvent::PressEnter { .. } => {
                    switcher.keep_name(name, cx);
                    window.focus(&switcher.focus, cx);
                }
                InputEvent::Blur => switcher.keep_name(name, cx),
                _ => {}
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

    /// Where the vault row dragged from `from` would land, the pointer at `pointer`: among the
    /// vault rows while it is over the menu, nowhere outside it.
    fn drag_over(&mut self, from: usize, pointer: Point<Pixels>, menu: Bounds<Pixels>, cx: &mut Context<Self>) {
        let middles: Vec<f32> = self.rows.borrow().iter().map(|row| f32::from(row.center().y)).collect();
        let landing = menu.contains(&pointer).then(|| landing(from, f32::from(pointer.y), &middles)).flatten();
        if landing != self.landing {
            self.landing = landing;
            cx.notify();
        }
    }

    /// A dragged vault let go over the menu: it goes where the hairline showed; the menu stays.
    fn drop_vault(&mut self, from: usize, cx: &mut Context<Self>) {
        if let Some(slot) = self.landing.take() {
            vaults::reorder(from, slot, cx);
        }
        cx.notify();
    }
}

/// A vault row being dragged in the switcher's menu: its place in it.
#[derive(Clone, Copy, Debug)]
pub struct DraggedVault(usize);

/// A dragged vault row's copy, under the pointer, as wide as its row.
struct VaultPreview {
    row: vaults::MenuRow,
    width: Pixels,
}

impl Render for VaultPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (item_y, item_x) = layout::MENU_ITEM_PAD;
        div()
            .w(self.width)
            .flex()
            .items_center()
            .gap(px(layout::VAULT_ROW_GAP))
            .py(px(item_y))
            .px(px(item_x))
            .rounded(px(layout::RADIUS))
            .bg(colour::SHEET)
            .border(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .font_family(text::FAMILY)
            .text_size(px(text::BODY))
            .line_height(relative(text::LINE_HEIGHT))
            .text_color(colour::TEXT)
            .child(div().flex_1().min_w_0().child(self.row.name.clone()))
            .child(row_end(&self.row, "vault-copy", None, cx.reduce_motion()))
    }
}

/// A vault row's end (`atelier-vault-menu`): a dot an agent, its key, the current one checked;
/// found by its place `at` when it is the menu's, not a copy's.
fn row_end(row: &vaults::MenuRow, id: &str, at: Option<usize>, reduce_motion: bool) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(layout::VAULT_COUNT_GAP))
        .text_size(px(text::META))
        .text_color(colour::TEXT_SECONDARY)
        .child(crate::dot::agent_dots(id, &row.dots, reduce_motion))
        .children(row.key.clone().map(|key| {
            let found = at.map(|at| format!("vault-key-{at}"));
            div().when_some(found, |key, found| key.debug_selector(move || found)).child(key)
        }))
        .children(row.current.then(|| {
            let found = at.map(|at| format!("vault-check-{at}"));
            div()
                .when_some(found, |check, found| check.debug_selector(move || found))
                .text_color(colour::TEXT)
                .child("\u{2713}")
        }))
}

/// Starts dragging the vault row at `at`: veiled where it is, its copy under the pointer.
fn start_drag(
    switcher: &WeakEntity<Switcher>,
    row: vaults::MenuRow,
    at: usize,
    cx: &mut gpui::App,
) -> Entity<VaultPreview> {
    let width = switcher
        .upgrade()
        .and_then(|switcher| switcher.read(cx).rows.borrow().get(at).map(|bounds| bounds.size.width))
        .unwrap_or(px(layout::VAULT_MENU_WIDTH));
    let copy = cx.new(|_| VaultPreview { row, width });
    let switcher = switcher.clone();
    let _ = switcher.update(cx, |switcher, cx| {
        switcher.dragging = Some(at);
        cx.notify();
    });
    // However the drag ends (a drop, Escape, a release anywhere), its copy goes.
    cx.observe_release(&copy, move |_, cx| {
        let _ = switcher.update(cx, |switcher, cx| {
            (switcher.dragging, switcher.landing) = (None, None);
            cx.notify();
        });
    })
    .detach();
    copy
}

/// Where the vault row dragged from `from` lands with the pointer at height `y`, the vault rows'
/// middles at `middles`: the gap before the first row whose middle is below the pointer, else after
/// the last; `None` where letting go would leave it where it is.
fn landing(from: usize, y: f32, middles: &[f32]) -> Option<usize> {
    let slot = middles.iter().position(|middle| y < *middle).unwrap_or(middles.len());
    atelier_core::settings::moved_to(from, slot, middles.len()).map(|_| slot)
}

/// What each open vault's agents and sync say, by its folder; and which vault is shown.
fn live(cx: &gpui::App) -> (Vec<(PathBuf, Live)>, Option<PathBuf>) {
    let Some(vaults) = cx.try_global::<Vaults>() else { return (Vec::new(), None) };
    let live = vaults
        .all()
        .iter()
        .map(|open| {
            let (working, waiting) = open.model.read(cx).agents().read(cx).agents().counts();
            (open.root.clone(), Live { working, waiting })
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
            .child(SharedString::from(name.clone()))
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
            true => vaults::menu_rows(&known, &said, current_path.as_deref()),
            false => Vec::new(),
        };
        let menu = self.open.then(|| {
            let rows = all_rows.clone();
            let count = rows.len();
            self.rows.borrow_mut().resize(count, Bounds::default());
            let rows = rows.into_iter().enumerate().map(|(at, row)| {
                let selector = format!("vault-row-{at}");
                let (item_y, item_x) = layout::MENU_ITEM_PAD;
                let path = row.path.clone();
                let renaming = self.renaming.as_ref().filter(|(renamed, _, _)| *renamed == row.path);
                let name: gpui::AnyElement = match renaming {
                    Some((_, field, _)) => div()
                        .debug_selector(|| "vault-rename-field".into())
                        .text_size(px(text::BODY))
                        .on_key_down(cx.listener(|switcher, event: &gpui::KeyDownEvent, window, cx| {
                            if event.keystroke.key == "escape" {
                                switcher.renaming = None;
                                window.focus(&switcher.focus, cx);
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
                // Being renamed, a press in its row selects in the field, never drags.
                let draggable = self.renaming.is_none();
                let (switcher, copied, measured) = (cx.entity().downgrade(), row.clone(), self.rows.clone());
                let ground = if row.current { colour::HOVER } else { colour::SHEET };
                // The blue hairline where it lands: over this row, or under the last.
                let line = match self.landing {
                    Some(slot) if slot == at => Some(true),
                    Some(slot) if slot == count && at + 1 == count => Some(false),
                    _ => None,
                };
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .relative()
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
                    .when(draggable, |item| {
                        item.on_drag(DraggedVault(at), move |_, _, _, cx| start_drag(&switcher, copied.clone(), at, cx))
                    })
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                if let Some(row) = measured.borrow_mut().get_mut(at) {
                                    *row = bounds;
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(div().flex_1().min_w_0().child(name))
                    .child(row_end(&row, &format!("vault-dot-{at}"), Some(at), reduce_motion))
                    .when(self.dragging == Some(at), |item| {
                        // A veil of the row's own ground over it, as the board veils a dragged row.
                        let veil = Hsla::from(ground).opacity(1.0 - colour::DRAGGED_ROW_STRENGTH);
                        item.child(
                            div()
                                .debug_selector(|| "vault-veil".into())
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .rounded(px(layout::RADIUS))
                                .bg(veil),
                        )
                    })
                    .children(line.map(|over| {
                        let line = div().debug_selector(|| "vault-landing".into()).absolute().left_0().right_0();
                        let line = if over { line.top_0() } else { line.bottom_0() };
                        line.h(px(layout::HAIRLINE)).bg(colour::YOU)
                    }))
            });
            let open = menu::item("vault-open-folder".into(), "Open a folder\u{2026}", "", true, false).on_click(
                cx.listener(|switcher, _, _, cx| {
                    switcher.close(cx);
                    cx.emit(SwitcherEvent::OpenFolder);
                }),
            );
            let clone = menu::item("vault-clone".into(), "Clone a vault\u{2026}", "", true, false).on_click(
                cx.listener(|switcher, _, _, cx| {
                    switcher.close(cx);
                    cx.emit(SwitcherEvent::AddVault);
                }),
            );
            let reveal = current_path.clone();
            let finder = menu::item("vault-show-in-finder".into(), format!("Show {name} in Finder"), "", true, false)
                .on_click(cx.listener(move |switcher, _, window, cx| {
                    switcher.give_back(window, cx);
                    if let Some(folder) = reveal.clone() {
                        reveal_in_finder(folder, cx);
                    }
                }));
            let panel = menu::panel(layout::VAULT_MENU_WIDTH)
                .debug_selector(|| "vault-menu".into())
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|switcher, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        // A vault being dragged is let go of where it started; the menu stays.
                        if cx.has_active_drag() {
                            cx.stop_active_drag(window);
                        } else {
                            switcher.give_back(window, cx);
                        }
                        cx.stop_propagation();
                    }
                }))
                .on_drag_move(cx.listener(|switcher, event: &gpui::DragMoveEvent<DraggedVault>, _, cx| {
                    let from = event.drag(cx).0;
                    switcher.drag_over(from, event.event.position, event.bounds, cx);
                }))
                .on_drop(cx.listener(|switcher, dragged: &DraggedVault, _, cx| switcher.drop_vault(dragged.0, cx)))
                // A vault's own menu open over it takes its clicks, wherever it falls: it closes
                // first, as a menu over a menu does.
                // Given back before what the press lands on takes the keyboard, if it does.
                .on_mouse_down_out(cx.listener(|switcher, _, window, cx| {
                    if switcher.row_menu.is_none() {
                        switcher.give_back(window, cx);
                    }
                }))
                .children(rows)
                .child(menu::rule())
                .child(open)
                .child(clone)
                .child(finder);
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
            move |switcher, _, window, cx| {
                switcher.give_back(window, cx);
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
    let mut open = std::process::Command::new("open");
    open.arg(&folder);
    let opening =
        cx.background_executor().spawn(async move { atelier_core::process::output(&mut open).map(|out| out.status) });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_vault_lands_in_the_gap_the_pointer_is_nearest() {
        // Three rows, 30 px each: their middles.
        let middles = [15.0, 45.0, 75.0];
        assert_eq!(landing(2, 10.0, &middles), Some(0), "over the first row's top half: above it");
        assert_eq!(landing(2, 40.0, &middles), Some(1), "between the first and the second");
        assert_eq!(landing(0, 80.0, &middles), Some(3), "past the last row's middle: after it");
        assert_eq!(landing(0, 400.0, &middles), Some(3), "below the rows, over Open a folder: after the last");
        assert_eq!(landing(1, 20.0, &middles), None, "the gap over itself: nothing moves");
        assert_eq!(landing(1, 50.0, &middles), None, "the gap under itself: nothing moves");
        assert_eq!(landing(0, -20.0, &middles), None);
    }
}
