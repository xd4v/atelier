//! The Atelier desktop app. Thin GPUI wiring: all logic lives in `atelier-core`.

mod assets;
mod chrome;
mod dot;
mod gallery;
mod keymap;
mod space_view;
mod terminal_view;
mod theme;

use std::borrow::Cow;

use gpui::{
    App, AppContext, Bounds, Focusable, IntoElement, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions,
    actions, point, px, size,
};

use assets::{Assets, FONTS};
use chrome::Chrome;
use space_view::SpaceView;

actions!(atelier, [Quit, FullScreen]);

/// The action each command of the keymap dispatches.
fn command_action(command: keymap::Command) -> Box<dyn gpui::Action> {
    use keymap::Command::*;
    match command {
        Quit => Box::new(self::Quit),
        FullScreen => Box::new(self::FullScreen),
        SplitRight => Box::new(space_view::SplitRight),
        SplitDown => Box::new(space_view::SplitDown),
        ClosePane => Box::new(space_view::ClosePane),
        FocusLeft => Box::new(space_view::FocusLeft),
        FocusRight => Box::new(space_view::FocusRight),
        FocusUp => Box::new(space_view::FocusUp),
        FocusDown => Box::new(space_view::FocusDown),
        ResizeLeft => Box::new(space_view::ResizeLeft),
        ResizeDown => Box::new(space_view::ResizeDown),
        ResizeUp => Box::new(space_view::ResizeUp),
        ResizeRight => Box::new(space_view::ResizeRight),
        EvenOut => Box::new(space_view::EvenOut),
        RenamePane => Box::new(space_view::RenamePane),
        TextBigger => Box::new(space_view::TextBigger),
        TextSmaller => Box::new(space_view::TextSmaller),
        TextReset => Box::new(space_view::TextReset),
        Copy => Box::new(terminal_view::Copy),
        Paste => Box::new(terminal_view::Paste),
        ClearScreen => Box::new(terminal_view::ClearScreen),
    }
}

fn main() {
    gpui_platform::application().with_assets(Assets).run(|cx: &mut App| {
        gpui_base::init(cx);
        *gpui_base::Theme::global_mut(cx) = theme::base_theme();
        if let Err(e) = cx.text_system().add_fonts(FONTS.map(Cow::Borrowed).to_vec()) {
            // No window exists yet to show it in; the app still runs on the system's fallback font.
            eprintln!("atelier: could not load the bundled JetBrains Mono: {e}");
        }

        cx.on_action(|_: &Quit, cx| cx.quit());
        let bindings = keymap::key_bindings(command_action, cx);
        cx.bind_keys(bindings);
        cx.set_menus([Menu::new("atelier").items([MenuItem::action("Quit", Quit)])]);

        let show_gallery = std::env::var_os("ATELIER_GALLERY").is_some();
        let (width, height) = theme::layout::WINDOW_SIZE;
        let (min_width, min_height) = theme::layout::WINDOW_MIN_SIZE;
        let (light_x, light_y) = chrome::traffic_light_position();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(width), px(height)), cx))),
            titlebar: Some(TitlebarOptions {
                title: Some("atelier".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(light_x), px(light_y))),
            }),
            window_min_size: Some(size(px(min_width), px(min_height))),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            if show_gallery {
                return cx.new(|_| Chrome { main: Some(gallery::slot()), padded: true });
            }
            let space = cx.new(|cx| SpaceView::new(None, window, cx));
            if let Some(terminal) = space.read(cx).focused_terminal() {
                window.focus(&terminal.focus_handle(cx), cx);
            }
            cx.new(|_| Chrome { main: Some(Box::new(move |_, _| space.clone().into_any_element())), padded: false })
        })
        .expect("open the main window");
        cx.activate(true);
    });
}
