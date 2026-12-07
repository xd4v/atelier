//! A board's menu (`docs/plans/board-menu.md`), drawn as a vault's (`atelier-vault-remove-menu`):
//! a right-click on its name in the title bar, or on its row in the sidebar, opens it at the
//! pointer. Rename… makes its name a field where the title bar says it; Show in Finder; a
//! hairline; Delete board….

use gpui::prelude::*;
use gpui::{Context, Entity, Pixels, Point, Window, deferred, px};

use crate::crumb_title::CrumbTitle;
use crate::menu;
use crate::theme::layout;
use crate::workspace::Workspace;

pub struct BoardMenu {
    workspace: Entity<Workspace>,
    title: Entity<CrumbTitle>,
    /// The board it is open for, and where it was asked.
    open: Option<(String, Point<Pixels>)>,
}

impl BoardMenu {
    pub fn new(workspace: Entity<Workspace>, title: Entity<CrumbTitle>) -> BoardMenu {
        BoardMenu { workspace, title, open: None }
    }

    /// Opens it for `board`, at the pointer.
    pub fn open(&mut self, board: String, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.open = Some((board, at));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        cx.notify();
    }
}

impl Render for BoardMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((board, at)) = self.open.clone() else { return gpui::div().into_any_element() };
        let (renamed, shown, deleted) = (board.clone(), board.clone(), board);
        let rename = menu::item("board-rename".into(), "Rename\u{2026}", "", true, false).on_click(cx.listener(
            move |menu, _, window, cx| {
                menu.close(cx);
                // On its board, its name a field where the title bar says it.
                menu.workspace.update(cx, |w, cx| w.open_board(&renamed, window, cx));
                menu.title.update(cx, |title, cx| title.start_renaming(window, cx));
            },
        ));
        let finder = menu::item("board-show".into(), "Show in Finder", "", true, false).on_click(cx.listener(
            move |menu, _, _, cx| {
                menu.close(cx);
                let root = menu.workspace.read(cx).model().read(cx).root().to_path_buf();
                cx.reveal_path(&root.join("boards").join(&shown));
            },
        ));
        let delete = menu::destructive("board-delete".into(), "Delete board\u{2026}", "", true).on_click(cx.listener(
            move |menu, _, window, cx| {
                menu.close(cx);
                menu.workspace.update(cx, |w, cx| w.delete_board(&deleted, window, cx));
            },
        ));
        let panel = menu::panel(layout::BOARD_MENU_WIDTH)
            .debug_selector(|| "board-menu".into())
            .on_mouse_down_out(cx.listener(|menu, _, _, cx| menu.close(cx)))
            .child(rename)
            .child(finder)
            .child(menu::rule())
            .child(delete);
        let corner = gpui::anchored().position_mode(gpui::AnchoredPositionMode::Window).position(at);
        deferred(corner.snap_to_window_with_margin(px(layout::MENU_BELOW)).child(panel))
            .with_priority(3)
            .into_any_element()
    }
}
