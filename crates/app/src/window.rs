//! What a window shows when it opens (decisions.md §6): the workspace (a board, or a task's
//! space), with the sidebar's boards, the breadcrumb and the status bar around it.

use std::path::Path;

use atelier_core::task::TaskId;
use atelier_core::vault::Vault;
use atelier_core::windows::{self, Location};
use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::chrome::{Chrome, Slot};
use crate::theme::{colour, layout, text};
use crate::vault_model::VaultModel;
use crate::workspace::{Folder, Workspace};

/// A window on the vault at `root`, where it last was (a board or a space) or on the first board;
/// `note` (why something is off at launch, like the shell integration) joins the status bar. The
/// vault is read before the window first draws, so no frame waits on it.
pub fn board_window(root: &Path, note: Option<String>, window: &mut Window, cx: &mut Context<Chrome>) -> Chrome {
    let mut notes: Vec<SharedString> = note.into_iter().map(SharedString::from).collect();
    let vault = Vault::load(root).unwrap_or_else(|e| {
        notes.push(format!("cannot read the vault at {}: {e}", root.display()).into());
        Vault::default()
    });
    let start = match windows::load(root) {
        Ok(saved) => saved.into_iter().next(),
        Err(e) => {
            notes.push(format!("where this window was is lost: {e}").into());
            None
        }
    };
    let model = cx.new(|cx| VaultModel::new(root.to_path_buf(), vault, cx));
    let machine = crate::workspace::Machine::here(root);
    let workspace = cx.new(|cx| Workspace::new(model.clone(), machine, start, window, cx));
    // The slots read the workspace, its board and the vault: the chrome draws again when they change.
    let board = workspace.read(cx).board().clone();
    cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
    cx.observe(&board, |_, _, cx| cx.notify()).detach();
    cx.observe(&model, |_, _, cx| cx.notify()).detach();

    let main: Slot = {
        let workspace = workspace.clone();
        Box::new(move |_, _| workspace.clone().into_any_element())
    };
    let sidebar: Slot = {
        let (model, workspace) = (model.clone(), workspace.clone());
        Box::new(move |_, cx| {
            let shown = workspace.read(cx).board().read(cx).board().map(String::from);
            let names: Vec<String> = model.read(cx).vault().boards().map(|b| b.name().to_string()).collect();
            let entries = names.into_iter().map(|name| {
                let selected = shown.as_deref() == Some(name.as_str());
                let (workspace, open, selector) = (workspace.clone(), name.clone(), format!("sidebar-{name}"));
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .py(px(layout::SIDEBAR_ITEM_PAD.0))
                    .px(px(layout::SIDEBAR_ITEM_PAD.1))
                    .rounded(px(layout::RADIUS))
                    .cursor_pointer()
                    .text_color(if selected { colour::TEXT } else { colour::TEXT_SECONDARY })
                    .when(selected, |entry| entry.bg(colour::SELECTED))
                    .on_click(move |_, window, cx| workspace.update(cx, |w, cx| w.open_board(&open, window, cx)))
                    .child(SharedString::from(name))
            });
            div().flex().flex_col().text_size(px(text::BODY)).children(entries).into_any_element()
        })
    };
    let breadcrumb: Slot = {
        let workspace = workspace.clone();
        Box::new(move |_, cx| breadcrumb(&workspace, cx))
    };
    let actions: Slot = {
        let workspace = workspace.clone();
        Box::new(move |_, cx| {
            let Location::Space(task) = workspace.read(cx).current().clone() else { return div().into_any_element() };
            let Some(space) = workspace.read(cx).space(&task).cloned() else { return div().into_any_element() };
            let open = space.read(cx).task_file().is_some();
            crate::chrome::toggle_button("toggle-task-file", "icons/file.svg", open)
                .on_click(move |_, window, cx| space.update(cx, |space, cx| space.toggle_task_file(window, cx)))
                .into_any_element()
        })
    };
    let status: Slot = Box::new(move |_, cx| {
        let space = match workspace.read(cx).current() {
            Location::Space(task) => workspace.read(cx).space(task).cloned(),
            Location::Board(_) => None,
        };
        let vault = model.read(cx);
        let folder = match workspace.read(cx).current() {
            Location::Space(task) => workspace.read(cx).folder(task).cloned().map(|folder| (task.clone(), folder)),
            Location::Board(_) => None,
        };
        let folder_errors: Vec<SharedString> =
            folder.iter().flat_map(|(_, folder)| folder.errors.iter().cloned().map(SharedString::from)).collect();
        let said = [vault.trouble(), vault.problems(), workspace.read(cx).trouble()]
            .into_iter()
            .chain([space.and_then(|space| space.read(cx).trouble(cx))])
            .flatten()
            .chain(folder_errors);
        let repos = folder.map(|(task, folder)| repo_lines(&workspace, &task, &folder)).unwrap_or_default();
        div()
            .flex()
            .flex_wrap()
            .gap(px(layout::STATUS_BAR_GAP))
            .children(repos)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(layout::STATUS_BAR_GAP))
                    .text_color(colour::FAILED)
                    .children(said)
                    .children(notes.clone()),
            )
            .into_any_element()
    });
    Chrome {
        main: Some(main),
        sidebar: Some(sidebar),
        breadcrumb: Some(breadcrumb),
        actions: Some(actions),
        status: Some(status),
        padded: false,
        ..Chrome::default()
    }
}

/// A task's repos not on this Mac, each with what to do (link a folder, clone), and those being
/// cloned (decisions.md §5).
fn repo_lines(workspace: &Entity<Workspace>, task: &TaskId, folder: &Folder) -> Vec<gpui::AnyElement> {
    let mut lines = Vec::new();
    for repo in &folder.missing {
        let name = repo.rsplit('/').next().unwrap_or(repo);
        if folder.cloning.contains(repo) {
            lines.push(
                div()
                    .text_color(colour::TEXT_SECONDARY)
                    .child(SharedString::from(format!("cloning {name}\u{2026}")))
                    .into_any_element(),
            );
            continue;
        }
        let action = |kind: &'static str, label: &'static str| {
            let (workspace, task, repo) = (workspace.clone(), task.clone(), repo.clone());
            let id = format!("{kind}-{repo}");
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id)
                .cursor_pointer()
                .text_color(colour::YOU)
                .on_click(move |_, window, cx| {
                    workspace.update(cx, |workspace, cx| match kind {
                        "clone" => workspace.ask_to_clone(&task, &repo, window, cx),
                        _ => workspace.ask_to_link(&task, &repo, window, cx),
                    })
                })
                .child(label)
        };
        let selector = format!("missing-{repo}");
        lines.push(
            div()
                .debug_selector(move || selector)
                .flex()
                .gap(px(layout::BREADCRUMB_GAP))
                .child(SharedString::from(format!("{repo} is not on this Mac")))
                .child(action("link", "link a folder"))
                .child(action("clone", "clone"))
                .into_any_element(),
        );
    }
    lines
}

/// Where you are: on a board, its name and how many tasks; in a space, `board / task title`, the
/// board a way back to it.
fn breadcrumb(workspace: &Entity<Workspace>, cx: &mut gpui::App) -> gpui::AnyElement {
    let here = workspace.read(cx).current().clone();
    let board_view = workspace.read(cx).board().read(cx);
    let Some(board) = board_view.board().map(String::from) else { return div().into_any_element() };
    match here {
        Location::Board(_) => {
            let count = board_view.task_count();
            let tasks = if count == 1 { "1 task".to_string() } else { format!("{count} tasks") };
            let (name_selector, count_selector) = (format!("crumb-{board}"), format!("crumb-count-{count}"));
            div()
                .flex()
                .gap(px(layout::BREADCRUMB_GAP))
                .child(div().debug_selector(move || name_selector).child(SharedString::from(board)))
                .child(
                    div()
                        .debug_selector(move || count_selector)
                        .text_color(colour::TEXT_SECONDARY)
                        .child(SharedString::from(tasks)),
                )
                .into_any_element()
        }
        Location::Space(task) => {
            let title = workspace.read(cx).model().read(cx).vault().find(&task).ok().and_then(|(_, t)| t.title.clone());
            let title = title.unwrap_or_else(|| task.to_string());
            let (board_selector, title_selector) = (format!("crumb-{board}"), format!("crumb-title-{task}"));
            let (workspace, open) = (workspace.clone(), board.clone());
            div()
                .flex()
                .gap(px(layout::BREADCRUMB_GAP))
                .child(
                    div()
                        .id("crumb-board")
                        .debug_selector(move || board_selector)
                        .cursor_pointer()
                        .text_color(colour::TEXT_SECONDARY)
                        .on_click(move |_, window, cx| workspace.update(cx, |w, cx| w.open_board(&open, window, cx)))
                        .child(SharedString::from(board)),
                )
                .child(div().text_color(colour::QUIET).child("/"))
                .child(div().debug_selector(move || title_selector).child(SharedString::from(title)))
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use atelier_core::windows::{self, Location};
    use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};

    const FILES: &[(&str, &str)] = &[
        ("boards/alpha/one.md", "---\nstatus: todo\n---\n# One\n"),
        ("boards/beta/two.md", "---\nstatus: todo\n---\n# Two\n"),
        ("boards/beta/three.md", "---\nstatus: done\n---\n# Three\n"),
    ];

    fn open<'a>(cx: &'a mut TestAppContext, vault: &TempDir) -> &'a mut VisualTestContext {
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
        let vault = TempDir::vault(FILES);
        windows::save(&vault.0, &[Location::Board("beta".into())]).unwrap();
        let cx = open(cx, &vault);
        assert!(bounds(cx, "crumb-beta").is_some(), "the breadcrumb names it");
        assert!(bounds(cx, "crumb-count-2").is_some(), "with its tasks");
        assert!(bounds(cx, "sidebar-alpha").is_some() && bounds(cx, "sidebar-beta").is_some());
    }

    #[gpui::test]
    fn in_a_space_the_title_bar_toggles_its_task_file(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        assert!(bounds(cx, "toggle-task-file").is_none(), "on a board: no task file to toggle");
        let row = bounds(cx, "row-one").expect("a task");
        cx.simulate_click(row.center(), Modifiers::default());
        for _ in 0..50 {
            redraw(cx);
            if bounds(cx, "task-file").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(bounds(cx, "task-file").is_some(), "the space opens with its task file");
        let toggle = bounds(cx, "toggle-task-file").expect("the toggle, in a space");
        let title_bar = bounds(cx, "title-bar").unwrap();
        assert_eq!(toggle.right(), title_bar.right() - gpui::px(layout::TITLE_BAR_PAD_RIGHT), "at the top right");
        cx.simulate_click(toggle.center(), Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "task-file").is_none(), "closed");
        cx.simulate_click(toggle.center(), Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "task-file").is_some(), "back");
    }

    #[gpui::test]
    fn a_repo_not_on_this_mac_is_said_with_what_to_do(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[(
            "boards/alpha/one.md",
            "---\nstatus: todo\nrepos: [github.com/org/nowhere-at-all]\n---\n# One\n",
        )]);
        let cx = open(cx, &vault);
        let row = bounds(cx, "row-one").expect("a task");
        cx.simulate_click(row.center(), Modifiers::default());
        for _ in 0..100 {
            redraw(cx);
            if bounds(cx, "missing-github.com/org/nowhere-at-all").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let status = bounds(cx, "status-bar").unwrap();
        let missing = bounds(cx, "missing-github.com/org/nowhere-at-all").expect("said in the status bar");
        assert!(status.contains(&missing.origin));
        assert!(bounds(cx, "link-github.com/org/nowhere-at-all").is_some(), "link a folder");
        assert!(bounds(cx, "clone-github.com/org/nowhere-at-all").is_some(), "clone");
    }

    #[gpui::test]
    fn a_board_in_the_sidebar_opens_on_a_click(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        assert!(bounds(cx, "crumb-alpha").is_some(), "nothing saved: the first board");
        let beta = bounds(cx, "sidebar-beta").expect("beta in the sidebar");
        cx.simulate_click(beta.center(), Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "crumb-beta").is_some());
    }
}
