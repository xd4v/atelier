//! What a window shows when it opens: a board of the vault (decisions.md §6 Board), with the
//! sidebar's boards, the breadcrumb and the status bar around it.

use std::path::Path;

use atelier_core::vault::Vault;
use atelier_core::windows::{self, Location};
use gpui::{
    AppContext, Context, Focusable, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::board::BoardView;
use crate::chrome::{Chrome, Slot};
use crate::theme::{colour, layout, text};
use crate::vault_model::VaultModel;

/// A window on the vault at `root`: the board it last showed, or the first; `note` (why something
/// is off at launch, like the shell integration) joins the status bar. The vault is read before
/// the window first draws, so no frame waits on it.
pub fn board_window(root: &Path, note: Option<String>, window: &mut Window, cx: &mut Context<Chrome>) -> Chrome {
    let mut notes: Vec<SharedString> = note.into_iter().map(SharedString::from).collect();
    let vault = Vault::load(root).unwrap_or_else(|e| {
        notes.push(format!("cannot read the vault at {}: {e}", root.display()).into());
        Vault::default()
    });
    let saved = match windows::load(root) {
        Ok(saved) => saved.into_iter().find_map(|location| match location {
            Location::Board(board) => Some(board),
            Location::Space(_) => None,
        }),
        Err(e) => {
            notes.push(format!("where this window was is lost: {e}").into());
            None
        }
    };
    let model = cx.new(|cx| VaultModel::new(root.to_path_buf(), vault, cx));
    let board = cx.new(|cx| BoardView::new(model.clone(), saved, cx));
    window.focus(&board.focus_handle(cx), cx);
    // The slots read the board and the vault: the chrome draws again when either changes.
    cx.observe(&board, |_, _, cx| cx.notify()).detach();
    cx.observe(&model, |_, _, cx| cx.notify()).detach();

    let main: Slot = {
        let board = board.clone();
        Box::new(move |_, _| board.clone().into_any_element())
    };
    let sidebar: Slot = {
        let (model, board) = (model.clone(), board.clone());
        Box::new(move |_, cx| {
            let shown = board.read(cx).board().map(String::from);
            let names: Vec<String> = model.read(cx).vault().boards().map(|b| b.name().to_string()).collect();
            let entries = names.into_iter().map(|name| {
                let selected = shown.as_deref() == Some(name.as_str());
                let (board, open, selector) = (board.clone(), name.clone(), format!("sidebar-{name}"));
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .py(px(layout::SIDEBAR_ITEM_PAD.0))
                    .px(px(layout::SIDEBAR_ITEM_PAD.1))
                    .rounded(px(layout::RADIUS))
                    .cursor_pointer()
                    .text_color(if selected { colour::TEXT } else { colour::TEXT_SECONDARY })
                    .when(selected, |entry| entry.bg(colour::SELECTED))
                    .on_click(move |_, _, cx| board.update(cx, |board, cx| board.open(&open, cx)))
                    .child(SharedString::from(name))
            });
            div().flex().flex_col().text_size(px(text::BODY)).children(entries).into_any_element()
        })
    };
    let breadcrumb: Slot = {
        let board = board.clone();
        Box::new(move |_, cx| {
            let board = board.read(cx);
            let Some(name) = board.board().map(String::from) else { return div().into_any_element() };
            let count = board.task_count();
            let tasks = if count == 1 { "1 task".to_string() } else { format!("{count} tasks") };
            let (name_selector, count_selector) = (format!("crumb-{name}"), format!("crumb-count-{count}"));
            div()
                .flex()
                .gap(px(layout::BREADCRUMB_GAP))
                .child(div().debug_selector(move || name_selector).child(SharedString::from(name)))
                .child(
                    div()
                        .debug_selector(move || count_selector)
                        .text_color(colour::TEXT_SECONDARY)
                        .child(SharedString::from(tasks)),
                )
                .into_any_element()
        })
    };
    let status: Slot = Box::new(move |_, cx| {
        let (vault, shown) = (model.read(cx), board.read(cx));
        let said = [vault.trouble(), vault.problems(), shown.trouble()].into_iter().flatten();
        div()
            .flex()
            .flex_wrap()
            .gap(px(layout::STATUS_BAR_GAP))
            .text_color(colour::FAILED)
            .children(said)
            .children(notes.clone())
            .into_any_element()
    });
    Chrome {
        main: Some(main),
        sidebar: Some(sidebar),
        breadcrumb: Some(breadcrumb),
        status: Some(status),
        ..Chrome::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault_model::tests::TempVault;
    use atelier_core::windows::{self, Location};
    use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};

    const FILES: &[(&str, &str)] = &[
        ("boards/alpha/one.md", "---\nstatus: todo\n---\n# One\n"),
        ("boards/beta/two.md", "---\nstatus: todo\n---\n# Two\n"),
        ("boards/beta/three.md", "---\nstatus: done\n---\n# Three\n"),
    ];

    fn open<'a>(cx: &'a mut TestAppContext, vault: &TempVault) -> &'a mut VisualTestContext {
        cx.executor().allow_parking();
        let root = vault.0.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| board_window(&root, None, window, cx));
        redraw(cx);
        cx
    }

    fn redraw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Option<Bounds<Pixels>> {
        cx.debug_bounds(selector)
    }

    #[gpui::test]
    fn a_window_opens_on_the_board_it_last_showed(cx: &mut TestAppContext) {
        let vault = TempVault::new(FILES);
        windows::save(&vault.0, &[Location::Board("beta".into())]).unwrap();
        let cx = open(cx, &vault);
        assert!(bounds(cx, "crumb-beta").is_some(), "the breadcrumb names it");
        assert!(bounds(cx, "crumb-count-2").is_some(), "with its tasks");
        assert!(bounds(cx, "sidebar-alpha").is_some() && bounds(cx, "sidebar-beta").is_some());
    }

    #[gpui::test]
    fn a_board_in_the_sidebar_opens_on_a_click(cx: &mut TestAppContext) {
        let vault = TempVault::new(FILES);
        let cx = open(cx, &vault);
        assert!(bounds(cx, "crumb-alpha").is_some(), "nothing saved: the first board");
        let beta = bounds(cx, "sidebar-beta").expect("beta in the sidebar");
        cx.simulate_click(beta.center(), Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "crumb-beta").is_some());
    }
}
