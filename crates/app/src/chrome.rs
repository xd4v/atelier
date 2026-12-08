//! The window chrome: title bar, sidebar, main area and status bar, at the measures of
//! `mockups/atelier-board.html`. Their contents are slots filled by later milestones.

use gpui::{
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, MouseButton, NavigationDirection,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, actions, div,
    prelude::FluentBuilder, px, relative, svg,
};

use crate::theme::{colour, layout::*, text};

/// The window's frame. `main` is what the main area shows; the other slots are empty until the
/// milestones that fill them (breadcrumb, boards, status).
pub struct Chrome {
    pub main: Option<Slot>,
    /// What the status bar says.
    pub status: Option<Slot>,
    /// The sidebar's list: the boards.
    pub sidebar: Option<Slot>,
    /// The title bar's breadcrumb: where you are.
    pub breadcrumb: Option<Slot>,
    /// The title bar's right end: what acts on the place shown (the task file's toggle).
    pub actions: Option<Slot>,
    /// A board's padding around the main area; a space's panes run edge to edge.
    pub padded: bool,
    /// Shown, or hidden with ⌘B.
    pub sidebar_visible: bool,
    /// Only the title bar (its traffic lights) over the main area: the first run, before any
    /// vault; Settings.
    pub bare: bool,
    /// What a bare window is, said after its traffic lights (`Settings`).
    pub title: Option<SharedString>,
    /// The `+` menu (`atelier-new-menu`): open while the pointer is on it or its button.
    pub new_menu: NewMenu,
}

/// The title bar's `+` menu: whether the pointer is on its button or on it, and the close that
/// waits for it to come back.
#[derive(Default)]
pub struct NewMenu {
    on_button: bool,
    on_menu: bool,
    open: bool,
    _closing: Option<gpui::Task<()>>,
}

actions!(chrome, [ToggleSidebar]);

impl Default for Chrome {
    /// Empty slots around a padded main area, the sidebar shown.
    fn default() -> Chrome {
        Chrome {
            main: None,
            status: None,
            sidebar: None,
            breadcrumb: None,
            actions: None,
            padded: true,
            sidebar_visible: true,
            bare: false,
            title: None,
            new_menu: NewMenu::default(),
        }
    }
}

/// Draws a slot's contents each frame.
pub type Slot = Box<dyn Fn(&mut Window, &mut Context<Chrome>) -> AnyElement>;

impl Render for Chrome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let main = self.main.as_ref().map(|main| main(window, cx));
        let status = self.status.as_ref().map(|status| status(window, cx));
        let boards = self.sidebar.as_ref().map(|sidebar| sidebar(window, cx));
        let breadcrumb = self.breadcrumb.as_ref().map(|breadcrumb| breadcrumb(window, cx));
        let actions = self.actions.as_ref().map(|actions| actions(window, cx));
        let visible = self.sidebar_visible;
        let hint = crate::hints::overlay(window, cx);
        div()
            .debug_selector(|| "chrome".into())
            // A click or a key anywhere hides a shortcut hint (`atelier-tip-rules`); first, before
            // what it reaches.
            .capture_any_mouse_down(|_, _, cx| crate::hints::dismiss(cx))
            .capture_key_down(|_, _, cx| crate::hints::dismiss(cx))
            // The window's text selection (a preview's text, selected and copied): first, as it
            // asks to be.
            .child(gpui_base::TextSelectionLayer)
            .child(hint)
            .on_action(|_: &crate::FullScreen, window, _| window.toggle_fullscreen())
            // A mouse's back and forward buttons (and three-finger swipes, when macOS sends them
            // as such) go back and forward from anywhere in the window, like ⌘[ and ⌘].
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), |_, window, cx| {
                window.dispatch_action(Box::new(crate::workspace::GoBack), cx)
            })
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Forward), |_, window, cx| {
                window.dispatch_action(Box::new(crate::workspace::GoForward), cx)
            })
            .on_action(cx.listener(|chrome, _: &ToggleSidebar, _, cx| {
                chrome.sidebar_visible = !chrome.sidebar_visible;
                cx.notify();
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(colour::GROUND)
            .text_color(colour::TEXT)
            .font_family(text::FAMILY)
            .text_size(px(text::BODY))
            .line_height(relative(text::LINE_HEIGHT))
            .child(title_bar(breadcrumb, actions, self.bare, self.title.clone(), self.new_button(cx)))
            .child(
                div().flex_1().min_h_0().flex().when(visible && !self.bare, |row| row.child(sidebar(boards))).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .debug_selector(|| "main".into())
                                .flex_1()
                                .min_h_0()
                                .when(self.padded, |main| main.pt(px(MAIN_PAD.0)).px(px(MAIN_PAD.1)).pb(px(MAIN_PAD.2)))
                                .children(main),
                        )
                        .when(!self.bare, |column| column.child(status_bar(status))),
                ),
            )
    }
}

/// A key in a chip, beside what it does (`↵ send`, `atelier-review-comment`).
pub fn key_hint(key: impl Into<SharedString>) -> Div {
    key_chip(key, KEY_HINT_HEIGHT, KEY_HINT_PAD_X)
}

/// A key in a chip `height` tall, `pad` either side of it: a hint's, or a shortcut's in Settings.
pub fn key_chip(key: impl Into<SharedString>, height: f32, pad: f32) -> Div {
    div()
        .h(px(height))
        .px(px(pad))
        .flex()
        .items_center()
        .justify_center()
        .border(px(HAIRLINE))
        .border_color(colour::BORDER)
        .rounded(px(RADIUS))
        .text_size(px(text::META))
        .text_color(colour::TEXT)
        .child(key.into())
}

/// Where the native traffic lights sit: at the title bar's left padding, centred in its height.
pub fn traffic_light_position() -> (f32, f32) {
    (TITLE_BAR_PAD_LEFT, (TITLE_BAR_HEIGHT - TRAFFIC_LIGHT) / 2.0)
}

impl Chrome {
    /// The `+`: a click is a new task; under the pointer, its menu (Task, Board), each with its
    /// key, as the keymap has it.
    fn new_button(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.new_menu.open;
        let button = icon_button("new-task", "icons/plus.svg")
            .when(open, |button| button.bg(colour::HOVER))
            .on_hover(cx.listener(|chrome, hovered: &bool, _, cx| chrome.hover_new(Some(*hovered), None, cx)))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::workspace::NewTask), cx));
        let item = |selector: &str, title: &'static str, command: crate::keymap::Command| {
            crate::menu::item(selector.to_string(), title, crate::keymap::shown(command), true, false).on_click(
                cx.listener(move |chrome, _, window, cx| {
                    chrome.new_menu = NewMenu::default();
                    let action: Box<dyn gpui::Action> = match command {
                        crate::keymap::Command::NewBoard => Box::new(crate::workspace::NewBoard),
                        _ => Box::new(crate::workspace::NewTask),
                    };
                    window.dispatch_action(action, cx);
                    cx.notify();
                }),
            )
        };
        let menu = open.then(|| {
            let panel = crate::menu::panel(NEW_MENU_WIDTH)
                .id("new-menu")
                .debug_selector(|| "new-menu".into())
                .absolute()
                .top(px(ICON_BUTTON + NEW_MENU_BELOW))
                .left(px(NEW_MENU_LEFT))
                .on_hover(cx.listener(|chrome, hovered: &bool, _, cx| chrome.hover_new(None, Some(*hovered), cx)))
                .child(item("new-menu-task", "Task", crate::keymap::Command::NewTask))
                .child(item("new-menu-board", "Board", crate::keymap::Command::NewBoard));
            gpui::deferred(panel).with_priority(2)
        });
        div().relative().child(button).children(menu).into_any_element()
    }

    /// The pointer on or off the `+` or its menu: open while on either; off both, closed once
    /// `NEW_MENU_GRACE` has passed (coming back meanwhile drops the close, and with it its timer).
    fn hover_new(&mut self, button: Option<bool>, menu: Option<bool>, cx: &mut Context<Self>) {
        let state = &mut self.new_menu;
        state.on_button = button.unwrap_or(state.on_button);
        state.on_menu = menu.unwrap_or(state.on_menu);
        if state.on_button || state.on_menu {
            (state.open, state._closing) = (true, None);
            return cx.notify();
        }
        state._closing = Some(cx.spawn(async move |chrome, cx| {
            cx.background_executor().timer(crate::theme::motion::NEW_MENU_GRACE).await;
            let _ = chrome.update(cx, |chrome, cx| {
                chrome.new_menu.open = false;
                cx.notify();
            });
        }));
    }
}

/// Drags the window like a native title bar; a double click zooms it, as macOS does.
/// Bare, only the traffic lights' room.
fn title_bar(
    breadcrumb: Option<AnyElement>,
    actions: Option<AnyElement>,
    bare: bool,
    title: Option<SharedString>,
    new_button: AnyElement,
) -> impl IntoElement {
    div()
        .id("title-bar")
        .debug_selector(|| "title-bar".into())
        .flex_none()
        .h(px(TITLE_BAR_HEIGHT))
        .flex()
        .items_center()
        .gap(px(TITLE_BAR_GAP))
        .pl(px(TITLE_BAR_PAD_LEFT))
        .pr(px(TITLE_BAR_PAD_RIGHT))
        .border_b(px(HAIRLINE))
        .border_color(colour::HAIRLINE)
        .text_size(px(text::META))
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count == 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
        // The native traffic lights draw over this space.
        .child(div().flex_none().w(px(TRAFFIC_LIGHTS_WIDTH)))
        // A bare window says what it is (`Settings`).
        .children(title.filter(|_| bare).map(|title| {
            div()
                .debug_selector(|| "window-title".into())
                .ml(px(BARE_TITLE_INSET))
                .text_color(colour::TEXT)
                .child(title)
        }))
        .when(!bare, |bar| {
            bar.child(div().flex_none().w(px(AFTER_TRAFFIC_LIGHTS))).child(
                div()
                    .flex()
                    .gap(px(ICON_GAP))
                    .child(
                        crate::hints::hinted(
                            icon_button("toggle-sidebar", "icons/sidebar.svg"),
                            "toggle-sidebar",
                            crate::keymap::Command::ToggleSidebar,
                        )
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx)),
                    )
                    .child(new_button),
            )
        })
        .when(!bare, |bar| {
            bar.child(
                div()
                    .debug_selector(|| "breadcrumb".into())
                    .ml(px(BREADCRUMB_INSET))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(BREADCRUMB_GAP))
                    .children(breadcrumb),
            )
            .child(div().ml_auto().flex().gap(px(ICON_GAP)).children(actions))
        })
}

fn sidebar(boards: Option<AnyElement>) -> impl IntoElement {
    div()
        .debug_selector(|| "sidebar".into())
        .flex_none()
        .w(px(SIDEBAR_WIDTH))
        .flex()
        .flex_col()
        .border_r(px(HAIRLINE))
        .border_color(colour::HAIRLINE)
        .child(
            div()
                .debug_selector(|| "boards".into())
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .pt(px(SIDEBAR_PAD.0))
                .px(px(SIDEBAR_PAD.1))
                .pb(px(SIDEBAR_PAD.2))
                .children(boards),
        )
        .child(
            div()
                .debug_selector(|| "sidebar-footer".into())
                .flex_none()
                .flex()
                .border_t(px(HAIRLINE))
                .border_color(colour::HAIRLINE)
                .py(px(SIDEBAR_FOOTER_PAD.0))
                .px(px(SIDEBAR_FOOTER_PAD.1))
                .child(crate::hints::hinted(
                    icon_button("settings", "icons/settings.svg"),
                    "settings",
                    crate::keymap::Command::Settings,
                )),
        )
}

/// One line of meta text tall even when it has nothing to say, so it meets the sidebar's bottom row.
fn status_bar(said: Option<AnyElement>) -> impl IntoElement {
    div()
        .debug_selector(|| "status-bar".into())
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(STATUS_BAR_GAP))
        .min_h(px(HAIRLINE + STATUS_BAR_PAD.0 * 2.0 + text::META * text::LINE_HEIGHT))
        .py(px(STATUS_BAR_PAD.0))
        .px(px(STATUS_BAR_PAD.1))
        .border_t(px(HAIRLINE))
        .border_color(colour::HAIRLINE)
        .text_size(px(text::META))
        .children(said)
}

/// A 28 px icon button: secondary until hovered, then primary on a quiet fill. It keeps its click
/// from reaching the title bar, so pressing it never drags the window.
/// A 28 px icon button that turns something on and off: its glyph primary while on, secondary when
/// off, as the mockup's edit and preview buttons.
pub fn toggle_button(id: &'static str, icon: &'static str, on: bool) -> Stateful<Div> {
    toggle_button_sized(id, icon, on, (ICON_BUTTON, ICON))
}

/// A toggle drawn at `(button, icon)` sizes: a pane header's (`PANE_ICON_BUTTON`, `PANE_ICON`).
pub fn toggle_button_sized(
    id: &'static str,
    icon: &'static str,
    on: bool,
    (button, size): (f32, f32),
) -> Stateful<Div> {
    let group = format!("{id}-group");
    div()
        .id(id)
        .debug_selector(move || id.into())
        .group(group.clone())
        .flex_none()
        .size(px(button))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS))
        .cursor_pointer()
        .hover(|style| style.bg(colour::HOVER))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            svg()
                .path(icon)
                .size(px(size))
                .text_color(if on { colour::TEXT } else { colour::TEXT_SECONDARY })
                .group_hover(group, |style| style.text_color(colour::TEXT)),
        )
}

fn icon_button(id: &'static str, icon: &'static str) -> Stateful<Div> {
    icon_button_sized(id.into(), id.into(), icon, ICON)
}

/// An icon button (the mockups' `.ic`) drawing its icon at `size`, found in tests by `selector`.
pub fn icon_button_sized(id: ElementId, selector: String, icon: &'static str, size: f32) -> Stateful<Div> {
    let group = format!("{selector}-group");
    div()
        .id(id)
        .debug_selector(move || selector)
        .group(group.clone())
        .flex_none()
        .size(px(ICON_BUTTON))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS))
        .cursor_pointer()
        .hover(|style| style.bg(colour::HOVER))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            svg()
                .path(icon)
                .size(px(size))
                .text_color(colour::TEXT_SECONDARY)
                .group_hover(group, |style| style.text_color(colour::TEXT)),
        )
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, Pixels, TestAppContext, px};

    use super::*;

    #[test]
    fn the_traffic_lights_sit_where_the_mockup_draws_them() {
        assert_eq!(traffic_light_position(), (TITLE_BAR_PAD_LEFT, 14.0));
    }

    fn bounds(cx: &mut gpui::VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(selector).unwrap_or_else(|| panic!("no element `{selector}`"))
    }

    #[gpui::test]
    fn the_chrome_lays_out_at_the_mockup_s_measures(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Chrome::default());
        cx.run_until_parked();
        let window = bounds(cx, "chrome");

        let title = bounds(cx, "title-bar");
        assert_eq!(
            (title.origin.y, title.size.height, title.size.width),
            (px(0.), px(TITLE_BAR_HEIGHT), window.size.width)
        );

        let sidebar = bounds(cx, "sidebar");
        assert_eq!(
            (sidebar.origin.x, sidebar.origin.y, sidebar.size.width),
            (px(0.), px(TITLE_BAR_HEIGHT), px(SIDEBAR_WIDTH))
        );
        assert_eq!(sidebar.bottom(), window.bottom());

        let main = bounds(cx, "main");
        assert_eq!((main.origin.x, main.origin.y), (px(SIDEBAR_WIDTH), px(TITLE_BAR_HEIGHT)));
        assert_eq!(main.right(), window.right());

        // Both bottom rows are 34 px plus their hairline, and meet the same line.
        let footer = bounds(cx, "sidebar-footer");
        let status = bounds(cx, "status-bar");
        assert_eq!((footer.size.height, status.size.height), (px(35.), px(35.)));
        assert_eq!((footer.bottom(), status.bottom()), (window.bottom(), window.bottom()));
        assert_eq!((status.origin.x, status.right()), (px(SIDEBAR_WIDTH), window.right()));
        assert_eq!(main.bottom(), status.origin.y);
    }

    #[gpui::test]
    fn a_bare_chrome_is_a_title_bar_over_the_main_area(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Chrome { bare: true, ..Chrome::default() });
        cx.run_until_parked();
        let (window, title, main) = (bounds(cx, "chrome"), bounds(cx, "title-bar"), bounds(cx, "main"));
        assert_eq!(title.size.height, px(TITLE_BAR_HEIGHT));
        assert_eq!((main.origin, main.size.width), (gpui::point(px(0.), px(TITLE_BAR_HEIGHT)), window.size.width));
        assert_eq!(main.bottom(), window.bottom());
        for gone in ["sidebar", "status-bar", "toggle-sidebar", "new-task"] {
            assert!(cx.debug_bounds(gone).is_none(), "{gone}");
        }
    }

    #[gpui::test]
    fn a_bare_chrome_can_say_what_window_it_is(cx: &mut TestAppContext) {
        let (_, cx) =
            cx.add_window_view(|_, _| Chrome { bare: true, title: Some("Settings".into()), ..Chrome::default() });
        cx.run_until_parked();
        let title = bounds(cx, "window-title");
        assert_eq!(
            title.origin.x,
            px(TITLE_BAR_PAD_LEFT + TRAFFIC_LIGHTS_WIDTH + TITLE_BAR_GAP + BARE_TITLE_INSET),
            "24 px after the lights"
        );
    }

    #[gpui::test]
    fn the_status_slot_is_drawn_in_the_status_bar(cx: &mut TestAppContext) {
        let status: Slot = Box::new(|_, _| div().debug_selector(|| "said".into()).child("said").into_any_element());
        let (_, cx) = cx.add_window_view(|_, _| Chrome { status: Some(status), ..Chrome::default() });
        cx.run_until_parked();
        let (bar, said) = (bounds(cx, "status-bar"), bounds(cx, "said"));
        assert!(bar.contains(&said.origin) && said.size.width > px(0.), "{said:?} in {bar:?}");
    }

    #[gpui::test]
    fn the_sidebar_hides_and_the_main_area_takes_its_place(cx: &mut TestAppContext) {
        // Keys reach the chrome from what has the focus inside it, as the board does in the app.
        let focus = cx.update(|cx| cx.focus_handle());
        let inside = focus.clone();
        let main: Slot = Box::new(move |_, _| div().size_full().track_focus(&inside).into_any_element());
        let (_, cx) = cx.add_window_view(|_, _| Chrome { main: Some(main), ..Chrome::default() });
        cx.update(|window, cx| window.focus(&focus, cx));
        cx.run_until_parked();
        assert_eq!(bounds(cx, "main").origin.x, px(SIDEBAR_WIDTH));
        let redraw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        };
        cx.dispatch_action(ToggleSidebar);
        redraw(cx);
        assert!(cx.debug_bounds("sidebar").is_none());
        assert_eq!(bounds(cx, "main").origin.x, px(0.));
        let toggle = bounds(cx, "toggle-sidebar");
        cx.simulate_click(toggle.center(), gpui::Modifiers::default());
        redraw(cx);
        assert_eq!(bounds(cx, "main").origin.x, px(SIDEBAR_WIDTH), "the title bar's button too");
    }

    #[gpui::test]
    fn the_sidebar_and_breadcrumb_slots_are_drawn_in_their_places(cx: &mut TestAppContext) {
        let slot = |name: &'static str| -> Slot {
            Box::new(move |_, _| div().debug_selector(move || name.into()).child(name).into_any_element())
        };
        let (_, cx) = cx.add_window_view(|_, _| Chrome {
            sidebar: Some(slot("a-board")),
            breadcrumb: Some(slot("a-crumb")),
            ..Chrome::default()
        });
        cx.run_until_parked();
        assert!(bounds(cx, "boards").contains(&bounds(cx, "a-board").origin));
        assert!(bounds(cx, "breadcrumb").contains(&bounds(cx, "a-crumb").origin));
    }

    #[gpui::test]
    fn the_title_bar_leaves_room_for_the_traffic_lights_then_the_icons(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Chrome::default());
        cx.run_until_parked();
        // 20 padding, 52 of traffic lights, 16 gap, 4 spacer, 16 gap: the first icon at 108.
        let toggle = bounds(cx, "toggle-sidebar");
        assert_eq!(
            (toggle.origin.x, toggle.size.width, toggle.size.height),
            (px(108.), px(ICON_BUTTON), px(ICON_BUTTON))
        );
        assert_eq!(toggle.origin.y, px((TITLE_BAR_HEIGHT - HAIRLINE - ICON_BUTTON) / 2.0));
        let new_task = bounds(cx, "new-task");
        assert_eq!(new_task.origin.x, px(108. + ICON_BUTTON + ICON_GAP));
        let breadcrumb = bounds(cx, "breadcrumb");
        assert_eq!(breadcrumb.origin.x, new_task.right() + px(TITLE_BAR_GAP + BREADCRUMB_INSET));
    }
}
