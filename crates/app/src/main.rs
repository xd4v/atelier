//! The Atelier desktop app. Thin GPUI wiring: all logic lives in `atelier-core`.

mod assets;
mod board;
mod chrome;
mod dot;
mod gallery;
mod keymap;
mod shell;
mod space_view;
mod terminal_view;
#[cfg(test)]
mod test_support;
mod theme;
mod vault_model;
mod window;

use std::borrow::Cow;

use gpui::{
    App, AppContext, Bounds, Focusable, IntoElement, Menu, MenuItem, ParentElement, SharedString, Styled,
    TitlebarOptions, WindowBounds, WindowOptions, actions, div, point, px, size,
};

use assets::{Assets, FONTS};
use atelier_core::{space_file, vault};
use chrome::Chrome;
use space_view::{SpaceView, Store};

actions!(atelier, [Quit, FullScreen]);

/// The action each command of the keymap dispatches.
fn command_action(command: keymap::Command) -> Box<dyn gpui::Action> {
    use keymap::Command::*;
    match command {
        Quit => Box::new(self::Quit),
        FullScreen => Box::new(self::FullScreen),
        ToggleSidebar => Box::new(chrome::ToggleSidebar),
        MoveTaskLeft => Box::new(board::MoveTaskLeft),
        MoveTaskRight => Box::new(board::MoveTaskRight),
        Board1 => Box::new(board::OpenBoard1),
        Board2 => Box::new(board::OpenBoard2),
        Board3 => Box::new(board::OpenBoard3),
        Board4 => Box::new(board::OpenBoard4),
        Board5 => Box::new(board::OpenBoard5),
        Board6 => Box::new(board::OpenBoard6),
        Board7 => Box::new(board::OpenBoard7),
        Board8 => Box::new(board::OpenBoard8),
        Board9 => Box::new(board::OpenBoard9),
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
        ClearPane => Box::new(terminal_view::ClearPane),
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

        // Before the first pane starts a shell.
        let (shell_start, shell_note) = shell::prepare();
        if let Some(start) = shell_start {
            cx.set_global(start);
        }
        let shell_note = shell_note.map(SharedString::from);

        let show_gallery = std::env::var_os("ATELIER_GALLERY").is_some();
        // Until a task opens its space (M2.3), the space this milestone's work lives in stays one
        // switch away, for development.
        let show_space = std::env::var_os("ATELIER_SPACE").is_some();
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
                return cx.new(|_| Chrome { main: Some(gallery::slot()), ..Chrome::default() });
            }
            // Atelier never makes a vault behind your back (first run makes one): with none, the
            // status bar says so.
            let home = std::env::home_dir();
            let vault = vault::default_root(std::env::var("ATELIER_VAULT").ok().as_deref(), home.as_deref());
            if !show_space {
                return match vault.filter(|vault| vault::is_vault(vault)) {
                    Some(vault) => {
                        let note = shell_note.map(String::from);
                        cx.new(|cx| window::board_window(&vault, note, window, cx))
                    }
                    None => {
                        let why: SharedString =
                            "no vault: set ATELIER_VAULT, or make a board with `atl board new <name>`".into();
                        let status: chrome::Slot = Box::new(move |_, _| {
                            div().text_color(theme::colour::FAILED).child(why.clone()).into_any_element()
                        });
                        cx.new(|_| Chrome { status: Some(status), ..Chrome::default() })
                    }
                };
            }
            let fallback = std::env::current_dir().ok().or(home).unwrap_or_else(|| "/".into());
            let (space, unsaved) = match vault.filter(|vault| vault::is_vault(vault)) {
                Some(vault) => {
                    // Read before the first window draws, so there is no UI thread to block yet;
                    // opening a task's space (M2.3) reads on the background executor.
                    let loaded = space_file::load_to_reopen(&vault, None, &fallback);
                    let store = Store { vault, task: None };
                    (cx.new(|cx| SpaceView::reopen(None, store, loaded, window, cx)), None)
                }
                None => {
                    let why = "layout not saved: no vault (set ATELIER_VAULT, or `atl board new <name>`)";
                    (cx.new(|cx| SpaceView::new(None, window, cx)), Some(SharedString::from(why)))
                }
            };
            if let Some(terminal) = space.read(cx).focused_terminal() {
                window.focus(&terminal.focus_handle(cx), cx);
            }
            let main = space.clone();
            let status: chrome::Slot = Box::new(move |_, cx| {
                let trouble = space.read(cx).trouble().or_else(|| unsaved.clone());
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(theme::layout::STATUS_BAR_GAP))
                    .text_color(theme::colour::FAILED)
                    .children(trouble)
                    .children(shell_note.clone())
                    .into_any_element()
            });
            cx.new(|_| Chrome {
                main: Some(Box::new(move |_, _| main.clone().into_any_element())),
                status: Some(status),
                padded: false,
                ..Chrome::default()
            })
        })
        .expect("open the main window");
        cx.activate(true);
    });
}
