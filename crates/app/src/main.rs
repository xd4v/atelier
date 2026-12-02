//! The Atelier desktop app. Thin GPUI wiring: all logic lives in `atelier-core`.

mod theme;

use gpui::{
    App, Bounds, Context, KeyBinding, Menu, MenuItem, TitlebarOptions, Window, WindowBounds, WindowOptions, actions,
    div, prelude::*, px, rgb, size,
};

actions!(atelier, [Quit]);

/// The window's root view. Empty until the chrome lands (M1.1).
struct Workspace;

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(theme::GROUND))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        gpui_base::init(cx);

        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([Menu::new("atelier").items([MenuItem::action("Quit", Quit)])]);

        let (width, height) = theme::WINDOW_SIZE;
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("atelier".into()), ..Default::default() }),
            ..Default::default()
        };
        cx.open_window(options, |_, cx| cx.new(|_| Workspace)).expect("open the main window");
        cx.activate(true);
    });
}
