//! What a window shows when it opens (decisions.md §6): the workspace (a board, or a task's
//! space), with the sidebar's boards, the breadcrumb and the status bar around it.

use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use oyez_core::task::TaskId;
use oyez_core::windows::{self, Location};

use crate::agents_model::AgentsModel;
use crate::board::DraggedTask;
use crate::chrome::{Chrome, Slot};
use crate::dot::{DotState, dot};
use crate::first_run::{FirstRun, VaultReady};
use crate::theme::{colour, layout, text};
use crate::workspace::{Note, Workspace};
use oyez_core::agents::Lit;
use oyez_core::code_state;
use oyez_core::sync::{self, Said};
use oyez_core::task_folder::Folder;

/// A window on the vault at `root`, where it last was (a board or a space) or on the first board;
/// `note` (why something is off at launch, like the shell integration) joins the status bar. The
/// vault is read before the window first draws, so no frame waits on it.
pub fn board_window(root: &Path, note: Option<String>, window: &mut Window, cx: &mut Context<Chrome>) -> Chrome {
    let mut notes: Vec<SharedString> = note.into_iter().map(SharedString::from).collect();
    // The vault, opened once for the app (several vaults): its files, agents, git and code.
    let index = crate::vaults::open(root, cx);
    crate::vaults::showing(index, cx);
    let open = &cx.global::<crate::vaults::Vaults>().all()[index];
    let (model, committer, code, machine) =
        (open.model.clone(), open.git.clone(), open.code.clone(), open.machine.clone());
    notes.extend(open.notes.iter().cloned());
    let root = model.read(cx).root().to_path_buf();
    // The vault's changes committed as they settle (decisions.md §12); held by the status bar,
    // which says what could not be.
    cx.observe(&committer, |_, _, cx| cx.notify()).detach();
    // The window to the front: the vault syncs (at most once in a while).
    let focused = committer.clone();
    cx.observe_window_activation(window, move |_, window, cx| {
        let active = window.is_window_active();
        focused.update(cx, |committer, cx| committer.activated(active, cx));
    })
    .detach();
    cx.observe(&code, |_, _, cx| cx.notify()).detach();
    // Its workspace: the one it had if this window showed it before, its spaces still running;
    // else a new one where this window was. What agents ask of its spaces comes to it.
    let shown = cx.global::<crate::vaults::Vaults>().all()[index].workspace.clone();
    let workspace = match shown {
        // Made behind (a task landed in it) or shown before: its place, and what waited to ask.
        Some((_, workspace)) => {
            let showing = workspace.clone();
            window.defer(cx, move |window, cx| showing.update(cx, |w, cx| w.shown(window, cx)));
            workspace
        }
        None => {
            let start = match windows::load(&root) {
                Ok(saved) => saved.into_iter().next(),
                Err(e) => {
                    notes.push(format!("where this window was is lost: {e}").into());
                    None
                }
            };
            let workspace = cx.new(|cx| Workspace::new(model.clone(), machine, start, window, cx));
            if let Some(open) = cx.global_mut::<crate::vaults::Vaults>().get_mut(index) {
                open.workspace = Some((window.window_handle(), workspace.clone()));
            }
            workspace
        }
    };
    // The slots read the workspace, its board and the vault: the chrome draws again when they change.
    let board = workspace.read(cx).board().clone();
    cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
    cx.observe(&board, |_, _, cx| cx.notify()).detach();
    cx.observe(&model, |_, _, cx| cx.notify()).detach();
    let agents = model.read(cx).agents().clone();
    cx.observe(&agents, |_, _, cx| cx.notify()).detach();

    let main: Slot = {
        let workspace = workspace.clone();
        Box::new(move |_, _| workspace.clone().into_any_element())
    };
    // The vault switcher at the sidebar's top (decisions.md §4 Several vaults).
    let switcher = cx.new(crate::switcher::Switcher::new);
    let adding = workspace.clone();
    cx.subscribe_in(&switcher, window, move |_, _, event: &crate::switcher::SwitcherEvent, window, cx| match event {
        crate::switcher::SwitcherEvent::AddVault => adding.update(cx, |w, cx| w.open_add_vault(window, cx)),
        crate::switcher::SwitcherEvent::OpenFolder => {
            // The system's panel; New Folder in it makes an empty one, made a vault.
            let options = gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
            let asked = cx.prompt_for_paths(options);
            window
                .spawn(cx, async move |cx| {
                    let picked = asked.await.ok().and_then(Result::ok).flatten().and_then(|mut paths| paths.pop());
                    if let Some(folder) = picked {
                        let _ = cx.update(|window, cx| crate::vaults::open_folder(folder, window, cx));
                    }
                })
                .detach();
        }
        crate::switcher::SwitcherEvent::Remove(path) => {
            adding.update(cx, |w, cx| w.open_remove_vault(path, window, cx))
        }
    })
    .detach();
    // The task's title or the board's name in it, renamed where it is said; a board's menu.
    let title = cx.new(|cx| crate::crumb_title::CrumbTitle::new(workspace.clone(), cx));
    let board_menu = cx.new(|_| crate::board_menu::BoardMenu::new(workspace.clone(), title.clone()));
    cx.subscribe(&title, {
        // Weak: the menu holds the title, which holds this; a strong hold would keep the vault's
        // workspace, and the programs in its spaces, alive past its removal.
        let board_menu = board_menu.downgrade();
        move |_, _, asked: &crate::crumb_title::BoardMenuAsked, cx| {
            let _ = board_menu.update(cx, |menu, cx| menu.open(asked.0.clone(), asked.1, cx));
        }
    })
    .detach();
    let sidebar: Slot = {
        let (model, workspace, board_menu) = (model.clone(), workspace.clone(), board_menu.clone());
        Box::new(move |_, cx| {
            let shown = workspace.read(cx).board().read(cx).board().map(String::from);
            let names: Vec<String> = model.read(cx).vault().boards().map(|b| b.name().to_string()).collect();
            // Every board's agents, in one pass.
            let model = model.read(cx);
            let vault = model.vault();
            let dots = model.agents().read(cx).agents().dots_by(|task| vault.board_of(task).map(String::from));
            let entries = names.into_iter().map(|name| {
                let selected = shown.as_deref() == Some(name.as_str());
                let (workspace, open, selector) = (workspace.clone(), name.clone(), format!("sidebar-{name}"));
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    // Its ring, below, taken from its padding: rows as tall as drawn.
                    .py(px(layout::SIDEBAR_ITEM_PAD.0 - layout::HAIRLINE))
                    .px(px(layout::SIDEBAR_ITEM_PAD.1 - layout::HAIRLINE))
                    .rounded(px(layout::RADIUS))
                    .cursor_pointer()
                    .text_color(if selected { colour::TEXT } else { colour::TEXT_SECONDARY })
                    .when(selected, |entry| entry.bg(colour::SELECTED))
                    // A task dragged from the board shown lands on another: ringed in blue while it
                    // is over it (`oyez-move-to-board`). Its own board is no place to go.
                    .border(px(layout::HAIRLINE))
                    .border_color(gpui::transparent_black())
                    .when(!selected, |entry| {
                        let (workspace, board) = (workspace.clone(), name.clone());
                        entry.drag_over::<DraggedTask>(|style, _, _, _| style.border_color(colour::YOU)).on_drop(
                            move |dragged: &DraggedTask, _, cx| {
                                workspace.update(cx, |w, cx| w.move_to_board(&dragged.id, &board, cx))
                            },
                        )
                    })
                    .on_click(move |_, window, cx| workspace.update(cx, |w, cx| w.open_board(&open, window, cx)))
                    .on_mouse_down(gpui::MouseButton::Right, {
                        let (board_menu, board) = (board_menu.clone(), name.clone());
                        move |event: &gpui::MouseDownEvent, _, cx| {
                            board_menu.update(cx, |menu, cx| menu.open(board.clone(), event.position, cx));
                            cx.stop_propagation();
                        }
                    })
                    .flex()
                    .items_center()
                    .gap(px(layout::SIDEBAR_ITEM_GAP))
                    .child(SharedString::from(name.clone()))
                    .child(div().ml_auto().child(board_dots(
                        &name,
                        dots.get(&name).map(Vec::as_slice).unwrap_or_default(),
                        cx,
                    )))
            });
            let boards = div().mt(px(layout::SWITCHER_BELOW)).flex().flex_col().children(entries);
            div()
                .flex()
                .flex_col()
                .text_size(px(text::BODY))
                .child(switcher.clone())
                .child(boards)
                .child(board_menu.clone())
                .into_any_element()
        })
    };
    let breadcrumb: Slot = {
        let workspace = workspace.clone();
        Box::new(move |_, cx| breadcrumb(&workspace, &title, cx))
    };
    let actions: Slot = {
        let workspace = workspace.clone();
        Box::new(move |_, cx| {
            let Location::Space(task) = workspace.read(cx).current().clone() else { return div().into_any_element() };
            let Some(space) = workspace.read(cx).space(&task).cloned() else { return div().into_any_element() };
            let open = space.read(cx).task_file().is_some();
            let toggle = crate::chrome::toggle_button("toggle-task-file", "icons/file.svg", open);
            crate::hints::hinted(toggle, "toggle-task-file", crate::keymap::Command::ShowTaskFile)
                .on_click(move |_, window, cx| space.update(cx, |space, cx| space.toggle_task_file(window, cx)))
                .into_any_element()
        })
    };
    let status: Slot = Box::new(move |_, cx| {
        let space = match workspace.read(cx).current() {
            Location::Space(task) => workspace.read(cx).space(task).cloned(),
            Location::Board(_) | Location::BoardFile(_) | Location::Done(_) | Location::ReposFile(_) => None,
        };
        let vault = model.read(cx);
        let here = workspace.read(cx).current().task().cloned();
        let folder = here.and_then(|task| workspace.read(cx).folder(&task).cloned().map(|folder| (task, folder)));
        let folder_errors: Vec<SharedString> =
            folder.iter().flat_map(|(_, folder)| folder.errors.iter().cloned().map(SharedString::from)).collect();
        let said = [
            vault.trouble(),
            vault.problems(),
            workspace.read(cx).trouble(),
            committer.read(cx).trouble(),
            code.read(cx).trouble(),
            crate::vaults::trouble(cx),
        ]
        .into_iter()
        .chain([space.and_then(|space| space.read(cx).trouble(cx))])
        .flatten()
        .chain(folder_errors);
        let repos = folder.map(|(task, folder)| repo_lines(&workspace, &task, &folder)).unwrap_or_default();
        // Not a failure: quiet, beside what was just done.
        let unassigned = vault.unassigned().map(|why| div().text_color(colour::TEXT_SECONDARY).child(why));
        let noted = workspace.read(cx).note().cloned().map(|note| note_element(note, &workspace));
        let synced = committer.read(cx).said().map(|said| sync_element(said, &workspace));
        // In a space: its worktrees' branches, and how they stand (`task/x · 2 ahead · 1 behind main`).
        let here = workspace.read(cx).current().task().cloned();
        let code_lines = here
            .as_ref()
            .map(|task| code_state::status_words(code.read(cx).of(task)))
            .unwrap_or_default()
            .into_iter()
            .map(|words| div().debug_selector(|| "code-state".into()).text_color(colour::TEXT_SECONDARY).child(words));
        // In a space whose move a hook stopped: what happened, at the left, and what to do about
        // it, at the right (`oyez-check-failed`); what was noted of it, not said twice.
        let in_space = matches!(workspace.read(cx).current(), Location::Space(_));
        let stopped = here.clone().filter(|_| in_space).and_then(|task| stopped_elements(&workspace, &task, cx));
        let noted = noted.filter(|_| stopped.is_none());
        let (stopped_said, stopped_actions) = stopped.unzip();
        div()
            .flex_1()
            .flex()
            .flex_wrap()
            .gap(px(layout::STATUS_BAR_GAP))
            .children(stopped_said.is_none().then(|| agents_line(&workspace, cx)).flatten())
            .children(stopped_said)
            .children(repos)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(layout::STATUS_BAR_GAP))
                    .text_color(colour::FAILED)
                    .children(said)
                    .children(notes.clone())
                    .children(stopped_elsewhere_elements(cx))
                    .children(crash_notice(cx)),
            )
            // At its right, together: the space's code, the sync, what was just done.
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(layout::STATUS_BAR_GAP))
                    .children(code_lines)
                    .children(synced)
                    .children(unassigned)
                    .children(noted)
                    .children(stopped_actions),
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

/// A window at the first run (no vault yet), offering `suggested` as where the vault goes. Once a
/// vault is made or cloned, this Mac remembers it in `settings` and the window becomes its board
/// window.
pub fn first_run_window(
    suggested: PathBuf,
    settings: Option<PathBuf>,
    home: Option<PathBuf>,
    note: Option<String>,
    window: &mut Window,
    cx: &mut Context<Chrome>,
) -> Chrome {
    let first_run = cx.new(|cx| FirstRun::new(&suggested, settings, home, window, cx));
    window.focus(&first_run.focus_handle(cx), cx);
    cx.subscribe_in(&first_run, window, move |_, _, ready: &VaultReady, window, cx| {
        let (root, note) = (ready.root.clone(), [note.clone(), ready.note.clone()]);
        // After this event is handled: the first run's own window is replaced under it.
        window.defer(cx, move |window, cx| {
            let note = note.into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
            let note = (!note.is_empty()).then_some(note);
            window.replace_root(cx, |window, cx| board_window(&root, note, window, cx));
        });
    })
    .detach();
    let main: Slot = Box::new(move |_, _| first_run.clone().into_any_element());
    Chrome { main: Some(main), padded: false, bare: true, ..Chrome::default() }
}

/// A hook that failed after a move, as the status bar says it: at its left, `● Not moved to done:
/// cargo test failed  back in review · nothing else ran`; at its right, `retry ⌘↵` and, for a task
/// it took back, `move anyway`.
fn stopped_elements(
    workspace: &Entity<Workspace>,
    task: &oyez_core::task::TaskId,
    cx: &App,
) -> Option<(gpui::AnyElement, gpui::AnyElement)> {
    let stopped = workspace.read(cx).stopped(task)?;
    let (heading, failed, left) = (stopped.heading(), stopped.failed(), stopped.left());
    let said = div()
        .debug_selector(|| "move-stopped".into())
        .flex()
        .items_center()
        .gap(px(layout::STATUS_DOT_GAP))
        .child(dot(DotState::Failed, "status-dot-stopped", true))
        .child(heading)
        .child(div().text_color(colour::FAILED).child(failed))
        .child(div().pl(px(layout::STATUS_NOTE_GAP)).text_color(colour::TEXT_SECONDARY).child(left))
        .into_any_element();
    let (retry, to_retry) = (task.clone(), workspace.clone());
    let (anyway, to_move) = (task.clone(), workspace.clone());
    let actions = div()
        .flex()
        .items_center()
        .gap(px(layout::STATUS_BAR_GAP))
        .child(
            div()
                .id("move-retry")
                .debug_selector(|| "move-retry".into())
                .flex()
                .items_center()
                .gap(px(layout::STATUS_NOTE_GAP))
                .cursor_pointer()
                .text_color(colour::YOU)
                .hover(|link| link.text_color(colour::YOU_HOVER))
                .on_click(move |_, window, cx| to_retry.update(cx, |w, cx| w.retry_move(&retry, window, cx)))
                .child("retry")
                .child(crate::chrome::key_hint(crate::keymap::shown(crate::keymap::Command::RetryMove))),
        )
        .children(stopped.back.is_some().then(|| {
            div()
                .id("move-anyway")
                .debug_selector(|| "move-anyway".into())
                .cursor_pointer()
                .text_color(colour::TEXT_SECONDARY)
                .hover(|link| link.text_color(colour::TEXT))
                .on_click(move |_, window, cx| to_move.update(cx, |w, cx| w.move_anyway(&anyway, window, cx)))
                .child("move anyway")
        }))
        .into_any_element();
    Some((said, actions))
}

/// What the last delete came to, at the status bar's right (`oyez-task-delete-failed`): done, in
/// grey; failed, after a coral dot, its reason in coral, with retry.
fn note_element(note: Note, workspace: &Entity<Workspace>) -> gpui::AnyElement {
    let right = div().ml_auto().flex().items_center().gap(px(layout::STATUS_NOTE_GAP));
    match note {
        Note::Done { said, failed } => right
            .debug_selector(|| "delete-done".into())
            .text_color(colour::TEXT_SECONDARY)
            .child(said)
            .children(failed.map(|failed| div().text_color(colour::FAILED).child(failed)))
            .into_any_element(),
        Note::DeleteFailed { file, why, .. } => {
            let workspace = workspace.clone();
            right
                .debug_selector(|| "delete-failed".into())
                .child(div().flex_none().size(px(layout::DOT)).rounded_full().bg(colour::FAILED))
                .child(
                    div()
                        .child(format!("couldn\u{2019}t move {file} to the Trash \u{b7} "))
                        .child(div().text_color(colour::FAILED).child(why))
                        .flex(),
                )
                .child(
                    div()
                        .id("delete-retry")
                        .debug_selector(|| "delete-retry".into())
                        .cursor_pointer()
                        .text_color(colour::YOU)
                        .on_click(move |_, window, cx| workspace.update(cx, |w, cx| w.retry_delete(window, cx)))
                        .child("retry"),
                )
                .into_any_element()
        }
    }
}

/// What the status bar says of the vault's sync, at its right (`oyez-sync-states`): in grey, a
/// conflict in blue (your move), a failure in coral; the tasks a pull assigned to you, a link to
/// the first.
fn sync_element(said: Said, workspace: &Entity<Workspace>) -> gpui::AnyElement {
    let tone = match &said {
        Said::Conflict { .. } => colour::YOU,
        Said::Failed { .. } => colour::FAILED,
        Said::Syncing(_) | Said::Offline { .. } | Said::Pulled { .. } | Said::Clashed(_) => colour::TEXT_SECONDARY,
    };
    let right = div()
        .debug_selector(|| "sync-said".into())
        .ml_auto()
        .flex()
        .items_center()
        .gap(px(layout::STATUS_BAR_GAP))
        .child(div().text_color(tone).child(said.words()));
    let Said::Pulled { assigned, .. } = said else { return right.into_any_element() };
    let Some(first) = assigned.first().and_then(|id| TaskId::parse(id).ok()) else {
        return right.into_any_element();
    };
    let workspace = workspace.clone();
    right
        .child(div().text_color(colour::QUIET).child("\u{b7}"))
        .child(
            div()
                .id("sync-assigned")
                .debug_selector(|| "sync-assigned".into())
                .cursor_pointer()
                .text_color(colour::YOU)
                .hover(|link| link.text_color(colour::YOU_HOVER))
                .on_click(move |_, window, cx| workspace.update(cx, |w, cx| w.open_task(&first, window, cx)))
                .child(sync::assigned_words(assigned.len())),
        )
        .into_any_element()
}

/// A board's agents in the sidebar: a dot each, working ones first (decisions.md §7).
fn board_dots(board: &str, lit: &[Lit], cx: &App) -> gpui::AnyElement {
    crate::dot::agent_dots(&format!("sidebar-dot-{board}"), lit, cx.reduce_motion())
}

/// What the status bar says of a vault's agents: how many work, how many wait on you; nothing of
/// what is none.
pub fn agents_said(agents: &Entity<AgentsModel>, cx: &App) -> (Option<String>, Option<String>) {
    let (working, waiting) = agents.read(cx).agents().counts();
    let working = match working {
        0 => None,
        1 => Some("1 agent working".to_string()),
        n => Some(format!("{n} agents working")),
    };
    (working, (waiting > 0).then(|| format!("{waiting} waiting on you")))
}

/// `oyez hit a bug last time · show report`, in coral, once after a panic (`crate::crashes`).
fn crash_notice(cx: &App) -> Option<gpui::AnyElement> {
    crate::crashes::notice(cx)?;
    let notice = div()
        .id("crash-notice")
        .debug_selector(|| "crash-notice".into())
        .flex()
        .gap(px(layout::STATUS_DOT_GAP))
        .cursor_pointer()
        .on_click(|_, _, cx| crate::crashes::dismiss(cx))
        .child("oyez hit a bug last time")
        .child(div().text_color(colour::YOU).child("show report"));
    Some(notice.into_any_element())
}

/// Moves a hook stopped in the vaults not shown: each vault's name, the task, and what failed.
#[cfg(test)]
pub fn stopped_elsewhere_words(cx: &App) -> Vec<(String, oyez_core::task::TaskId, String)> {
    stopped_elsewhere(cx).into_iter().map(|(name, _, task, failed)| (name, task, failed)).collect()
}

/// As `stopped_elsewhere_words`, with each vault's folder, to go there.
fn stopped_elsewhere(cx: &App) -> Vec<(String, std::path::PathBuf, oyez_core::task::TaskId, String)> {
    let Some(vaults) = cx.try_global::<crate::vaults::Vaults>() else { return Vec::new() };
    let shown = vaults.shown().map(|open| open.root.clone());
    let mut said = Vec::new();
    for open in vaults.all().iter().filter(|open| Some(&open.root) != shown.as_ref()) {
        let Some((_, workspace)) = &open.workspace else { continue };
        let name = crate::vaults::display_name(&open.root, cx);
        for (task, stopped) in workspace.read(cx).all_stopped() {
            said.push((name.clone(), open.root.clone(), task.clone(), stopped.failed()));
        }
    }
    said.sort_by(|a, b| (&a.0, &a.2).cmp(&(&b.0, &b.2)));
    said
}

/// In the vault shown, in coral, each move a hook stopped in another vault: its vault and task,
/// what failed; a click goes there (no failure is said only where you are not looking).
fn stopped_elsewhere_elements(cx: &App) -> Vec<gpui::AnyElement> {
    stopped_elsewhere(cx)
        .into_iter()
        .map(|(name, root, task, failed)| {
            let selector = format!("stopped-elsewhere-{task}");
            let words = format!("{name} \u{b7} {task}: {failed}");
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    crate::vaults::switch(&root, window, cx);
                    let open = cx.try_global::<crate::vaults::Vaults>().and_then(|vaults| {
                        let at = vaults.find(&root)?;
                        vaults.get(at)?.workspace.clone()
                    });
                    if let Some((_, workspace)) = open {
                        workspace.update(cx, |workspace, cx| workspace.open_task(&task, window, cx));
                    }
                })
                .child(words)
                .into_any_element()
        })
        .collect()
}

/// The status bar's line: "● 3 agents working · ● 1 waiting on you", the blue part the way to what
/// waits (as ⇧⌘U).
fn agents_line(workspace: &Entity<Workspace>, cx: &App) -> Option<gpui::AnyElement> {
    let agents = workspace.read(cx).model().read(cx).agents().clone();
    let (working, waiting) = agents_said(&agents, cx);
    if working.is_none() && waiting.is_none() {
        // No agent connected, and none heard from: said, with the way to connect one.
        let heard = agents.read(cx).agents().each().next().is_some();
        return (crate::settings_view::connected(cx) == Some(false) && !heard).then(no_agents);
    }
    let reduce_motion = cx.reduce_motion();
    let part = |text: String, state: DotState, id: &'static str| {
        div().flex().items_center().gap(px(layout::STATUS_DOT_GAP)).child(dot(state, id, reduce_motion)).child(text)
    };
    let mut parts: Vec<gpui::AnyElement> = Vec::new();
    parts.extend(working.map(|text| {
        part(text, DotState::Thinking, "status-dot-working")
            .debug_selector(|| "agents-working".into())
            .into_any_element()
    }));
    parts.extend(waiting.map(|text| {
        part(text, DotState::Waiting, "status-dot-waiting")
            .id("agents-waiting")
            .debug_selector(|| "agents-waiting".into())
            .text_color(colour::YOU)
            .cursor_pointer()
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::workspace::NextWaiting), cx))
            .into_any_element()
    }));
    let mut line = div().flex().items_center().gap(px(layout::STATUS_BAR_GAP));
    for (at, part) in parts.into_iter().enumerate() {
        if at > 0 {
            line = line.child(div().text_color(colour::QUIET).child("\u{b7}"));
        }
        line = line.child(part);
    }
    Some(line.into_any_element())
}

/// `no agents connected · connect` (`oyez-empty-first-run`): connect opens Settings, on Agents.
fn no_agents() -> gpui::AnyElement {
    let connect = div()
        .id("agents-connect")
        .debug_selector(|| "agents-connect".into())
        .cursor_pointer()
        .text_color(colour::YOU)
        .hover(|style| style.text_color(colour::YOU_HOVER))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::settings_view::OpenSettings), cx))
        .child("connect");
    div()
        .debug_selector(|| "agents-none".into())
        .flex()
        .items_center()
        .gap(px(layout::STATUS_BAR_GAP))
        .text_color(colour::TEXT_SECONDARY)
        .child("no agents connected")
        .child(div().text_color(colour::QUIET).child("\u{b7}"))
        .child(connect)
        .into_any_element()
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

/// Where you are: on a board, its name and how many tasks; in a space, `board / task title` (the
/// title renamed with a click), and on its file `board / board.yml`, the board a way back to it.
fn breadcrumb(
    workspace: &Entity<Workspace>,
    title: &Entity<crate::crumb_title::CrumbTitle>,
    cx: &mut gpui::App,
) -> gpui::AnyElement {
    let here = workspace.read(cx).current().clone();
    let board_view = workspace.read(cx).board().read(cx);
    let Some(board) = board_view.board().map(String::from) else { return div().into_any_element() };
    match here {
        Location::Board(_) => {
            let count = board_view.task_count();
            let tasks = oyez_core::words::count(count, "task");
            let count_selector = format!("crumb-count-{count}");
            // Its name, renamed where it is said, as a task's title is.
            div()
                .flex()
                .gap(px(layout::BREADCRUMB_GAP))
                .child(title.clone())
                .child(
                    div()
                        .debug_selector(move || count_selector)
                        .text_color(colour::TEXT_SECONDARY)
                        .child(SharedString::from(tasks)),
                )
                .into_any_element()
        }
        Location::Done(_) => timeline_crumb(workspace, &board, cx),
        // The vault's, not the board's: its name alone.
        Location::ReposFile(_) => {
            div().debug_selector(|| "crumb-repos-file".into()).child(oyez_core::repos_file::FILE).into_any_element()
        }
        Location::Space(_) | Location::BoardFile(_) => {
            // A task's title, or the board's file.
            let title = match here.task() {
                Some(_) => title.clone().into_any_element(),
                None => div().debug_selector(|| "crumb-board-file".into()).child("board.yml").into_any_element(),
            };
            let board_selector = format!("crumb-{board}");
            let (workspace, open) = (workspace.clone(), board.clone());
            div()
                .flex_1()
                .min_w_0()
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
                .child(title)
                .into_any_element()
        }
    }
}

/// The done timeline's breadcrumb (`oyez-done-timeline`): its board (back to it), its last
/// column, the range (a click opens its menu, `oyez-done-range`), how many tasks.
fn timeline_crumb(workspace: &Entity<Workspace>, board: &str, cx: &mut gpui::App) -> gpui::AnyElement {
    let Some(timeline) = workspace.read(cx).timeline().cloned() else { return div().into_any_element() };
    let (column, range, count) = {
        let view = timeline.read(cx);
        (view.column(cx), view.range().label(), view.count())
    };
    let menu = timeline.update(cx, |view, cx| view.menu_element(cx));
    let button = timeline.read(cx).button.clone();
    let (going, open) = (workspace.clone(), board.to_string());
    let toggling = timeline.clone();
    let slash = || div().text_color(colour::QUIET).child("/");
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(layout::BREADCRUMB_GAP))
        .child(
            div()
                .id("crumb-board")
                .debug_selector({
                    let selector = format!("crumb-{board}");
                    move || selector
                })
                .cursor_pointer()
                .text_color(colour::TEXT_SECONDARY)
                .on_click(move |_, window, cx| going.update(cx, |w, cx| w.open_board(&open, window, cx)))
                .child(SharedString::from(board.to_string())),
        )
        .child(slash())
        .child(SharedString::from(column))
        .child(slash())
        .child(
            div()
                .relative()
                .child(
                    div()
                        .id("range-button")
                        .debug_selector(|| "range-button".into())
                        .cursor_pointer()
                        // In the title bar, which drags the window: a press here is the button's.
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .flex()
                        .gap(px(layout::STATUS_DOT_GAP))
                        .on_click(move |_, window, cx| toggling.update(cx, |view, cx| view.toggle_menu(window, cx)))
                        .child(SharedString::from(range))
                        .child(div().text_color(colour::TEXT_SECONDARY).child("\u{25be}"))
                        // Where it is, for the menu's press elsewhere.
                        .child(
                            gpui::canvas(move |bounds, _, _| button.set(Some(bounds)), |_, _, _, _| {})
                                .absolute()
                                .size_full(),
                        ),
                )
                .children(menu.map(|menu| {
                    gpui::deferred(
                        div().absolute().top(px(layout::TIMELINE_MENU_BELOW + text::BODY)).left(px(-10.0)).child(menu),
                    )
                    .with_priority(2)
                })),
        )
        .child(
            div()
                .debug_selector(|| "timeline-count".into())
                .text_color(colour::TEXT_SECONDARY)
                .child(SharedString::from(oyez_core::words::count(count, "task"))),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Run, TempDir};
    use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};
    use oyez_core::windows::{self, Location};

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

    /// The spike of docs/plans/offscreen-shots.md: a whole window, on a board as `oyez-board`
    /// draws it, drawn by Metal offscreen (no window shown, nothing on the screen) to a PNG in
    /// `target/app-shots/`, to set beside the mockup's. Ignored: it needs a Metal device, which a
    /// CI machine may lack; run by name with `-- --ignored`.
    #[test]
    #[ignore]
    fn a_window_draws_offscreen_to_a_png() {
        let text_system = std::sync::Arc::new(gpui_apple::AppleTextSystem::new());
        let mut cx = gpui::HeadlessAppContext::with_platform(
            text_system,
            std::sync::Arc::new(crate::assets::Assets),
            gpui_platform::current_headless_renderer,
        );
        cx.allow_parking();
        cx.update(|cx| {
            gpui_base::init(cx);
            cx.text_system().add_fonts(crate::assets::FONTS.map(std::borrow::Cow::Borrowed).to_vec()).unwrap();
        });
        let vault = TempDir::vault(&[
            ("boards/monom-core/shortcuts.md", "---\nstatus: todo\n---\n# Keyboard shortcuts for moving tasks\n"),
            ("boards/monom-core/empty-board.md", "---\nstatus: todo\n---\n# Empty state for a new board\n"),
            ("boards/monom-core/drag-cards.md", "---\nstatus: ongoing\n---\n# Drag tasks between columns\n"),
            ("boards/monom-core/pane-layout.md", "---\nstatus: review\n---\n# Persist pane layout per task\n"),
            ("boards/monom-core/pty-resize.md", "---\nstatus: done\n---\n# Resize the PTY on pane split\n"),
            ("boards/website/hero.md", "---\nstatus: todo\n---\n# Hero\n"),
        ]);
        // A vault is a git repository: without one, the status bar says so.
        let init = std::process::Command::new("git").arg("-C").arg(&vault.0).args(["init", "-q"]).run();
        assert!(init.status.success());
        let root = vault.0.clone();
        let (width, height) = crate::theme::layout::WINDOW_SIZE;
        let window = cx
            .open_window(gpui::size(gpui::px(width), gpui::px(height)), move |window, cx| {
                cx.new(|cx| board_window(&root, None, window, cx))
            })
            .unwrap();
        cx.run_until_parked();
        let image = cx.capture_screenshot(window.into()).unwrap();
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/app-shots");
        std::fs::create_dir_all(&out).unwrap();
        image.save(out.join("board.png")).unwrap();
        assert_eq!((image.width(), image.height()), ((width * 2.) as u32, (height * 2.) as u32), "at 2x");
    }

    fn redraw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Option<Bounds<Pixels>> {
        cx.debug_bounds(selector)
    }

    /// The agents of the vault the window opened.
    fn vault_agents(cx: &mut VisualTestContext) -> Entity<crate::agents_model::AgentsModel> {
        cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[0].model.read(cx).agents().clone())
    }

    fn report(
        agents: &Entity<crate::agents_model::AgentsModel>,
        cx: &mut VisualTestContext,
        task: &str,
        pane: u64,
        report: oyez_core::agents::Report,
    ) {
        let task = TaskId::parse(task).unwrap();
        let pane = oyez_core::space::PaneId(pane);
        agents.update(cx, |agents, cx| {
            agents.opened(&task, pane);
            agents.report(&task, pane, report, std::time::SystemTime::now(), cx).unwrap();
        });
        redraw(cx);
    }

    #[gpui::test]
    fn command_delete_on_the_selected_task_sends_it_to_the_trash_and_a_refusal_offers_retry(cx: &mut TestAppContext) {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        let vault = TempDir::vault(FILES);
        let trash = vault.0.join("../trash-of-the-test");
        std::fs::create_dir_all(&trash).unwrap();
        let (refuse, sent) = (Arc::new(AtomicBool::new(true)), Arc::new(Mutex::new(Vec::new())));
        let (refusing, record) = (refuse.clone(), sent.clone());
        let call: crate::trash::Call = Arc::new(move |path: &std::path::Path| {
            if refusing.load(Ordering::SeqCst) {
                return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
            }
            std::fs::rename(path, trash.join(path.file_name().unwrap()))?;
            record.lock().unwrap().push(path.to_path_buf());
            Ok(())
        });
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
            cx.set_global(crate::trash::Trash(call));
        });
        let cx = open(cx, &vault);
        cx.simulate_keystrokes("down cmd-backspace");
        let failed = crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "delete-retry").is_some()
        });
        assert!(failed, "a refusal is said, with retry");
        assert!(bounds(cx, "delete-failed").is_some() && bounds(cx, "row-one").is_some(), "the row stays");
        refuse.store(false, Ordering::SeqCst);
        let retry = bounds(cx, "delete-retry").unwrap().center();
        cx.simulate_click(retry, gpui::Modifiers::default());
        let done = crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "delete-done").is_some()
        });
        assert!(done, "said in grey once done");
        assert!(bounds(cx, "row-one").is_none(), "its row gone");
        assert_eq!(*sent.lock().unwrap(), [vault.0.join("boards/alpha/one.md")]);
    }

    fn git(dir: &std::path::Path, args: &[&str]) {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).run();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// The vault in a repository with a remote, and a teammate's clone of it.
    fn shared(vault: &TempDir) -> (TempDir, TempDir) {
        let (remote, sam) = (TempDir::new(), TempDir::new());
        git(&remote.0, &["init", "-q", "--bare"]);
        for dir in [vault, &sam] {
            if dir.0 == vault.0 {
                git(&dir.0, &["init", "-q"]);
            } else {
                git(&dir.0, &["clone", "-q", remote.0.to_str().unwrap(), "."]);
            }
            let name = if dir.0 == vault.0 { "David" } else { "Sam" };
            for (key, value) in [("user.name", name), ("user.email", "x@example.com"), ("commit.gpgsign", "false")] {
                git(&dir.0, &["config", key, value]);
            }
            if dir.0 == vault.0 {
                git(&dir.0, &["add", "boards"]);
                git(&dir.0, &["commit", "-q", "-m", "first"]);
                git(&dir.0, &["remote", "add", "origin", remote.0.to_str().unwrap()]);
                git(&dir.0, &["push", "-q", "-u", "origin", "HEAD"]);
            }
        }
        git(&sam.0, &["pull", "-q"]);
        (remote, sam)
    }

    #[gpui::test]
    fn sync_now_runs_from_the_commands(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (_remote, sam) = shared(&vault);
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let cx = open(cx, &vault);
        // Its launch sync done, before the teammate pushes.
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            redraw(cx);
        }
        std::fs::write(sam.0.join("boards/alpha/new.md"), "---\nstatus: todo\n---\n# New\n").unwrap();
        git(&sam.0, &["add", "."]);
        git(&sam.0, &["commit", "-q", "-m", "new"]);
        git(&sam.0, &["push", "-q"]);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("sync now");
        cx.simulate_keystrokes("enter");
        let pulled = crate::test_support::until(|| {
            redraw(cx);
            vault.0.join("boards/alpha/new.md").exists()
        });
        assert!(pulled, "synced at once");
    }

    #[gpui::test]
    fn a_task_a_pull_assigned_to_you_is_said_and_its_link_opens_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let (_remote, sam) = shared(&vault);
        std::fs::write(sam.0.join("boards/alpha/one.md"), "---\nstatus: todo\nassignee: david\n---\n# One\n").unwrap();
        git(&sam.0, &["commit", "-q", "-am", "for david"]);
        git(&sam.0, &["push", "-q"]);
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let cx = open(cx, &vault);
        let said = crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "sync-assigned").is_some()
        });
        assert!(said, "pulled at launch, the task assigned to you said");
        assert!(bounds(cx, "sync-said").is_some());
        let link = bounds(cx, "sync-assigned").unwrap().center();
        cx.simulate_click(link, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "crumb-title-one").is_some(), "its space open");
    }

    #[gpui::test]
    fn a_space_s_footer_offers_no_move_to_the_next_column(cx: &mut TestAppContext) {
        // David, 6 December 2026: the agent sets the status; a drag or the file, when you want to.
        let vault = TempDir::vault(&[("boards/alpha/old.md", "---\nstatus: review\n---\n# Old\n")]);
        let cx = open(cx, &vault);
        let workspace = shown_workspace(cx);
        let task = TaskId::parse("old").unwrap();
        workspace.update_in(cx, |w, window, cx| w.open_task(&task, window, cx));
        redraw(cx);
        assert!(bounds(cx, "move-on").is_none(), "no move to done");
    }

    #[gpui::test]
    fn a_hook_that_failed_after_a_move_is_said_with_retry_and_move_anyway(cx: &mut TestAppContext) {
        let config = "columns: [doing, done]\nhooks:\n  on_status:\n    done: [\"exit 3\"]\n";
        let vault = TempDir::vault(&[
            ("boards/alpha/board.yml", config),
            ("boards/alpha/old.md", "---\nstatus: doing\n---\n# Old\n"),
        ]);
        let trusted =
            oyez_core::hook_trust::Trusted { board: "alpha".into(), column: "done".into(), cmd: "exit 3".into() };
        oyez_core::hook_trust::trust(&vault.0, &trusted).unwrap();
        let cx = open(cx, &vault);
        let workspace = shown_workspace(cx);
        let task = TaskId::parse("old").unwrap();
        workspace.update_in(cx, |w, window, cx| w.open_task(&task, window, cx));
        redraw(cx);
        let model = workspace.read_with(cx, |w, _| w.model().clone());
        model.update(cx, |model, cx| model.move_task(&task, "done", cx));
        let stopped = crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "move-stopped").is_some()
        });
        assert!(stopped, "not moved to done: exit 3 failed");
        let said = cx.update(|_, cx| {
            let stopped = workspace.read(cx).stopped(&task).unwrap();
            (stopped.heading(), stopped.left())
        });
        assert_eq!(said, ("Not moved to done:".to_string(), "back in doing \u{b7} nothing else ran".to_string()));
        assert!(bounds(cx, "move-retry").is_some() && bounds(cx, "move-anyway").is_some(), "retry, move anyway");
    }

    #[gpui::test]
    fn tasks_in_review_add_nothing_to_the_status_bar(cx: &mut TestAppContext) {
        // David, 5 December 2026: the status bar says agents, not columns.
        let vault = TempDir::vault(&[("boards/alpha/old.md", "---\nstatus: review\n---\n# Old\n")]);
        let cx = open(cx, &vault);
        assert!(bounds(cx, "to-review").is_none());
    }

    #[gpui::test]
    fn agents_light_the_sidebar_and_the_status_bar_says_them(cx: &mut TestAppContext) {
        use oyez_core::agents::Report;
        let vault = TempDir::vault(FILES);
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let cx = open(cx, &vault);
        let agents = vault_agents(cx);
        assert!(
            bounds(cx, "agents-working").is_none() && bounds(cx, "agents-waiting").is_none(),
            "none yet: nothing said"
        );
        report(&agents, cx, "two", 0, Report::Working);
        report(&agents, cx, "three", 0, Report::NeedsYou);
        assert!(bounds(cx, "sidebar-dot-beta-0").is_some() && bounds(cx, "sidebar-dot-beta-1").is_some());
        assert!(bounds(cx, "sidebar-dot-alpha-0").is_none(), "alpha has no agent");
        let said = cx.update(|_, cx| crate::window::agents_said(&agents, cx));
        assert_eq!(said, (Some("1 agent working".into()), Some("1 waiting on you".into())));
        let waiting = bounds(cx, "agents-waiting").expect("the blue half");
        cx.simulate_click(waiting.center(), Modifiers::default());
        assert!(wait_for(cx, "task-file"), "it opens the task waiting on you, the only one");
    }

    /// The milestone's own test: an agent reports as `oyez status` does, over the real socket, and
    /// one frame later every surface says so.
    #[gpui::test]
    fn a_fake_agent_s_report_flips_every_surface_within_one_frame(cx: &mut TestAppContext) {
        use oyez_core::agents::Report;
        use oyez_core::protocol::{Reply, Request};
        let vault = TempDir::vault(FILES);
        windows::save(&vault.0, &[Location::Board("beta".into())]).unwrap();
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let dir = crate::test_support::SocketDir::new();
        let socket = crate::socket_server::AppSocket::start(&dir.socket()).unwrap();
        cx.update(|cx| crate::agents_model::serve(&socket, cx));
        let cx = open(cx, &vault);
        let agents = vault_agents(cx);
        let row = bounds(cx, "row-two").expect("a task");
        cx.simulate_click(row.center(), Modifiers::default());
        assert!(wait_for(cx, "task-file"), "its space");
        assert!(bounds(cx, "pane-agent").is_none() && bounds(cx, "agents-working").is_none());

        // The agent's hook, in pane 0 of `two`.
        let path = dir.socket();
        let hook = std::thread::spawn(move || {
            let request = Request::Status {
                task: TaskId::parse("two").unwrap(),
                pane: oyez_core::space::PaneId(0),
                report: Report::Working,
                detail: Default::default(),
            };
            oyez_core::socket::call(&path, &request.into(), crate::test_support::HANG)
        });
        while !hook.is_finished() {
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(hook.join().unwrap().unwrap(), Ok(Reply::Noted));
        // One frame.
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(bounds(cx, "pane-agent").is_some(), "the pane's header");
        assert!(bounds(cx, "sidebar-dot-beta-0").is_some(), "the sidebar");
        assert_eq!(cx.update(|_, cx| agents_said(&agents, cx)).0.as_deref(), Some("1 agent working"), "the status bar");
        assert!(bounds(cx, "agents-working").is_some());
        // The task's row, back on the board.
        cx.simulate_keystrokes("cmd-[");
        redraw(cx);
        assert!(bounds(cx, "row-dot-two-working").is_some(), "the task's row");
    }

    /// Opens Add vault from the switcher's menu: its sheet.
    fn add_vault_sheet(cx: &mut VisualTestContext) -> Entity<crate::add_vault::AddVaultSheet> {
        let switcher = bounds(cx, "vault-switcher").expect("the switcher").center();
        cx.simulate_click(switcher, Modifiers::default());
        redraw(cx);
        let add = bounds(cx, "vault-clone").expect("Clone a vault in its menu").center();
        cx.simulate_click(add, Modifiers::default());
        redraw(cx);
        let workspace =
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().shown().unwrap().workspace.clone().unwrap().1);
        workspace.read_with(cx, |w, _| w.add_vault_sheet().cloned()).expect("its sheet")
    }

    #[gpui::test]
    fn a_folder_opened_is_a_vault_an_empty_one_made_one_named_after_it(cx: &mut TestAppContext) {
        use oyez_core::settings::KnownVault;
        let personal = TempDir::vault(FILES);
        let (elsewhere, settings) = (TempDir::new(), TempDir::new().0.join("settings.json"));
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
            let known = vec![KnownVault { name: "personal".into(), path: personal.0.clone() }];
            crate::vaults::know(known, Some(settings.clone()), cx);
        });
        let cx = open(cx, &personal);
        // A folder with other files is not made a vault: said, nothing added.
        let busy = elsewhere.0.join("code");
        std::fs::create_dir_all(&busy).unwrap();
        std::fs::write(busy.join("main.rs"), "fn main() {}\n").unwrap();
        cx.update(|window, cx| crate::vaults::open_folder(busy.clone(), window, cx));
        let said = crate::test_support::until(|| {
            redraw(cx);
            cx.update(|_, cx| crate::vaults::trouble(cx)).is_some_and(|said| said.contains("not empty"))
        });
        assert!(said, "why it is not one");
        assert!(!busy.join("boards").exists());
        // The panel's New Folder: empty, made a vault.
        let folder = elsewhere.0.join("open-source");
        std::fs::create_dir_all(&folder).unwrap();
        cx.update(|window, cx| crate::vaults::open_folder(folder.clone(), window, cx));
        let switched = crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, &*Box::leak(format!("crumb-{}", crate::first_run::FIRST_BOARD).into_boxed_str())).is_some()
        });
        assert!(switched, "made, and shown");
        assert!(oyez_core::vault::is_vault(&folder));
        let remembered = oyez_core::settings::load(&settings).unwrap();
        let last = remembered.vaults.last().map(|v| (v.name.as_str(), v.path.clone()));
        assert_eq!(last, Some(("open-source", folder.clone())), "named after its folder: renamed in its row");
        assert_eq!(remembered.current(), Some(folder.as_path()), "and current");
        assert_eq!(cx.update(|_, cx| crate::vaults::known(cx).len()), 2, "in the switcher");
    }

    /// Two vaults this Mac knows, `personal` shown and `work` open behind, and where they are
    /// remembered.
    /// The window's workspace, of the vault it shows.
    fn shown_workspace(cx: &mut VisualTestContext) -> Entity<crate::workspace::Workspace> {
        cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().shown().unwrap().workspace.clone().unwrap().1)
    }

    /// An agent says it waits on you, in its own words.
    fn waits(agents: &Entity<crate::agents_model::AgentsModel>, cx: &mut VisualTestContext, task: &str, said: &str) {
        let task = TaskId::parse(task).unwrap();
        let pane = oyez_core::space::PaneId(1);
        let detail = oyez_core::agents::Detail {
            harness: Some("claude".into()),
            message: Some(said.into()),
            ..Default::default()
        };
        agents.update(cx, |agents, cx| {
            agents.opened(&task, pane);
            let waiting = oyez_core::agents::Report::NeedsYou;
            agents.report_with(&task, pane, waiting, detail, std::time::SystemTime::now(), cx).unwrap();
        });
        redraw(cx);
    }

    #[gpui::test]
    fn an_agent_waiting_on_you_is_a_banner_and_the_badge_and_its_click_opens_where_it_waits(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_app_identity("local.oyez.dev", "oyez"));
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        cx.update(|window, _| window.activate_window());
        redraw(cx);
        let agents = vault_agents(cx);
        waits(&agents, cx, "one", "Claude needs your permission to use Bash");
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert_eq!((shown[0].tag.as_ref(), shown[0].title.as_ref()), ("one", "Claude Code needs permission"));
        assert_eq!(shown[0].body.as_ref(), "alpha \u{b7} one\nClaude needs your permission to use Bash");
        assert_eq!(shown[0].actions.iter().map(|action| action.label.as_ref()).collect::<Vec<_>>(), ["Open task"]);
        assert_eq!(cx.update(|_, cx| crate::notifications::badge(cx)), 1, "the status bar's blue count");
        cx.simulate_system_notification_response(gpui::SystemNotificationResponse {
            tag: "one".into(),
            action_id: Some("open-task".into()),
        });
        redraw(cx);
        let here = shown_workspace(cx).read_with(cx, |w, _| w.current().clone());
        assert_eq!(here, oyez_core::windows::Location::Space(TaskId::parse("one").unwrap()), "where it waits");
        assert!(
            crate::test_support::until(|| {
                redraw(cx);
                cx.dismissed_system_notifications().iter().any(|tag| tag == "one")
            }),
            "looked at: taken down"
        );
        assert_eq!(cx.shown_system_notifications().len(), 1, "and not told again");
    }

    #[gpui::test]
    fn a_banner_s_changes_within_ten_seconds_post_once_the_latest_words(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_app_identity("local.oyez.dev", "oyez"));
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        let agents = vault_agents(cx);
        waits(&agents, cx, "one", "Which one?");
        cx.executor().advance_clock(std::time::Duration::from_secs(3));
        waits(&agents, cx, "one", "Which one, the red or the blue?");
        let bodies = |cx: &mut VisualTestContext| {
            cx.shown_system_notifications().iter().map(|shown| shown.body.to_string()).collect::<Vec<_>>()
        };
        assert_eq!(bodies(cx).len(), 1, "held: {:?}", bodies(cx));
        cx.executor().advance_clock(std::time::Duration::from_secs(7));
        redraw(cx);
        assert_eq!(bodies(cx).last().map(String::as_str), Some("alpha \u{b7} one\nWhich one, the red or the blue?"));
        assert_eq!(bodies(cx).len(), 2, "once, 10 s after the first");
    }

    #[gpui::test]
    fn a_board_s_file_says_where_it_is_in_the_breadcrumb(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        let workspace = shown_workspace(cx);
        let board = workspace.read_with(cx, |w, _| w.board().clone());
        board.update(cx, |_, cx| cx.emit(crate::board::EditBoardFile("alpha".into())));
        let shown = crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "crumb-board-file").is_some()
        });
        assert!(shown, "alpha / board.yml");
        assert!(bounds(cx, "crumb-alpha").is_some(), "its board, a way back");
    }

    #[gpui::test]
    fn the_vault_s_repos_yml_says_its_name_alone_in_the_breadcrumb(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        cx.dispatch_action(crate::workspace::EditReposFile);
        let shown = crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "crumb-repos-file").is_some()
        });
        assert!(shown, "repos.yml");
        assert!(bounds(cx, "crumb-alpha").is_none(), "the vault's, not the board's");
    }

    #[gpui::test]
    fn a_task_s_title_is_renamed_where_the_title_bar_says_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        cx.update(gpui_base::init);
        let cx = open(cx, &vault);
        let workspace = shown_workspace(cx);
        let one = TaskId::parse("one").unwrap();
        workspace.update_in(cx, |w, window, cx| w.open_task(&one, window, cx));
        redraw(cx);
        let click_title = |cx: &mut VisualTestContext| {
            let title = bounds(cx, "crumb-title-one").expect("the task's title");
            cx.simulate_click(title.center(), Modifiers::default());
            redraw(cx);
        };
        let file = vault.0.join("boards/alpha/one.md");
        let on_disk = || std::fs::read_to_string(&file).unwrap();

        let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
        let pane = focused(cx);
        assert!(pane.is_some(), "its pane has the keyboard");
        click_title(cx);
        assert!(bounds(cx, "crumb-title-field").is_some(), "a click: its title a field, in place");
        assert_ne!(focused(cx), pane, "the field has the keyboard");
        cx.simulate_input("Two");
        cx.simulate_keystrokes("escape");
        redraw(cx);
        assert!(bounds(cx, "crumb-title-field").is_none(), "escape leaves it");
        assert_eq!(on_disk(), FILES[0].1);
        assert_eq!(focused(cx), pane, "the keyboard back in its pane");

        click_title(cx);
        cx.simulate_input("One, renamed");
        cx.simulate_keystrokes("enter");
        redraw(cx);
        assert!(bounds(cx, "crumb-title-field").is_none());
        assert_eq!(focused(cx), pane);
        let shown = |cx: &mut VisualTestContext| {
            let vault = workspace.read_with(cx, |w, cx| w.model().read(cx).vault().clone());
            vault.find(&one).ok().and_then(|(_, task)| task.title.clone())
        };
        assert_eq!(shown(cx).as_deref(), Some("One, renamed"), "said at once");
        let written = crate::test_support::until(|| {
            redraw(cx);
            on_disk() == "---\nstatus: todo\n---\n# One, renamed\n"
        });
        assert!(written, "{}", on_disk());
    }

    #[gpui::test]
    fn a_board_is_renamed_where_the_title_bar_says_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        cx.update(gpui_base::init);
        let cx = open(cx, &vault);
        let workspace = shown_workspace(cx);
        workspace.update_in(cx, |w, window, cx| w.open_board("alpha", window, cx));
        redraw(cx);
        let click_name = |cx: &mut VisualTestContext| {
            let name = bounds(cx, "crumb-alpha").expect("the board's name");
            cx.simulate_click(name.center(), Modifiers::default());
            redraw(cx);
        };
        click_name(cx);
        assert!(bounds(cx, "crumb-title-field").is_some(), "a click: its name a field, in place");
        cx.simulate_input("nope");
        cx.simulate_keystrokes("escape");
        redraw(cx);
        assert!(bounds(cx, "crumb-title-field").is_none() && vault.0.join("boards/alpha").is_dir(), "escape leaves it");
        click_name(cx);
        cx.simulate_input("Engine Room");
        cx.simulate_keystrokes("enter");
        let renamed = crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "crumb-engine-room").is_some()
        });
        assert!(renamed, "read kindly as a name: engine-room");
        assert!(vault.0.join("boards/engine-room").is_dir() && !vault.0.join("boards/alpha").exists());
    }

    #[gpui::test]
    fn a_board_s_menu_opens_on_a_right_click_and_renames_where_the_title_bar_says_it(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        cx.update(gpui_base::init);
        let cx = open(cx, &vault);
        let workspace = shown_workspace(cx);
        let one = TaskId::parse("one").unwrap();
        workspace.update_in(cx, |w, window, cx| w.open_task(&one, window, cx));
        redraw(cx);
        let row = bounds(cx, "sidebar-alpha").expect("its row");
        cx.simulate_mouse_down(row.center(), gpui::MouseButton::Right, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "board-menu").is_some(), "its menu, at the pointer");
        for item in ["board-rename", "board-show", "board-delete"] {
            assert!(bounds(cx, item).is_some(), "{item}");
        }
        let rename = bounds(cx, "board-rename").unwrap();
        cx.simulate_click(rename.center(), Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "board-menu").is_none(), "chosen: closed");
        let here = workspace.read_with(cx, |w, _| w.current().clone());
        assert_eq!(here, Location::Board("alpha".into()), "on its board");
        assert!(bounds(cx, "crumb-title-field").is_some(), "its name a field, in the title bar");
        cx.simulate_keystrokes("escape");
        redraw(cx);
        // Its name in the title bar, right-clicked: the same menu.
        let name = bounds(cx, "crumb-alpha").expect("its name");
        cx.simulate_mouse_down(name.center(), gpui::MouseButton::Right, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "board-menu").is_some());
    }

    #[gpui::test]
    fn the_banners_refused_while_macos_asked_are_posted_again_once_allowed(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_app_identity("local.oyez.dev", "oyez"));
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        let agents = vault_agents(cx);
        waits(&agents, cx, "one", "Which one?");
        assert_eq!(cx.shown_system_notifications().len(), 1);
        cx.update(|_, cx| crate::notifications::allowed(cx));
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.iter().map(|shown| shown.tag.as_ref()).collect::<Vec<_>>(), ["one", "one"], "posted again");
    }

    #[gpui::test]
    fn a_vault_not_shown_posts_nothing(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_app_identity("local.oyez.dev", "oyez"));
        let (_personal, _work, _settings, cx) = two_vaults(cx);
        let work = cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[1].model.read(cx).agents().clone());
        waits(&work, cx, "x", "Which one?");
        assert!(cx.shown_system_notifications().is_empty(), "banners come from the vault shown only");
        cx.simulate_keystrokes("ctrl-cmd-2");
        redraw(cx);
        let shown = cx.shown_system_notifications();
        assert_eq!(
            shown.iter().map(|shown| shown.title.as_ref()).collect::<Vec<_>>(),
            ["Claude Code has a question"],
            "shown: it tells"
        );
    }

    fn two_vaults(cx: &mut TestAppContext) -> (TempDir, TempDir, PathBuf, &mut VisualTestContext) {
        use oyez_core::settings::KnownVault;
        let personal = TempDir::vault(FILES);
        let work = TempDir::vault(&[("boards/team/x.md", "---\nstatus: todo\n---\n# X\n")]);
        let settings = TempDir::new().0.join("settings.json");
        for vault in [&personal, &work] {
            oyez_core::settings::remember(&settings, &vault.0, None).unwrap();
        }
        oyez_core::settings::remember(&settings, &personal.0, None).unwrap();
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
            let known = [("personal", &personal), ("work", &work)]
                .map(|(name, vault)| KnownVault { name: name.into(), path: vault.0.clone() });
            crate::vaults::know(known.to_vec(), Some(settings.clone()), cx);
        });
        let cx = open(cx, &personal);
        cx.update(|_, cx| crate::vaults::open_others(cx));
        assert!(crate::test_support::until(|| {
            redraw(cx);
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all().len()) == 2
        }));
        (personal, work, settings, cx)
    }

    #[gpui::test]
    fn go_to_lists_the_other_vaults_and_switches_to_one(cx: &mut TestAppContext) {
        let (_personal, _work, _settings, cx) = two_vaults(cx);
        cx.simulate_keystrokes("cmd-p");
        redraw(cx);
        cx.simulate_input("work");
        redraw(cx);
        cx.simulate_keystrokes("enter");
        let switched = crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "crumb-team").is_some()
        });
        assert!(switched, "the other vault, chosen in Go to, shown");
    }

    /// Right-clicks a vault's row in the switcher's menu: its own menu.
    fn vault_menu(cx: &mut VisualTestContext, row: usize) {
        if bounds(cx, "vault-menu").is_none() {
            let switcher = bounds(cx, "vault-switcher").unwrap().center();
            cx.simulate_click(switcher, Modifiers::default());
            redraw(cx);
        }
        let selector: &'static str = Box::leak(format!("vault-row-{row}").into_boxed_str());
        let at = bounds(cx, selector).expect("its row").center();
        cx.simulate_mouse_down(at, gpui::MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, gpui::MouseButton::Right, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "vault-row-menu").is_some(), "its own menu");
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = bounds(cx, selector).unwrap_or_else(|| panic!("{selector} is not drawn")).center();
        cx.simulate_click(at, Modifiers::default());
        redraw(cx);
    }

    #[gpui::test]
    fn removing_a_vault_forgets_it_and_leaves_its_folder(cx: &mut TestAppContext) {
        let (_personal, work, settings, cx) = two_vaults(cx);
        vault_menu(cx, 1);
        click(cx, "vault-remove");
        assert!(bounds(cx, "remove-vault").is_some(), "it asks first");
        assert!(bounds(cx, "remove-vault-unpushed").is_none(), "no remote: nothing said of pushing");
        cx.simulate_keystrokes("cmd-backspace");
        redraw(cx);
        assert!(bounds(cx, "remove-vault").is_none());
        assert_eq!(cx.update(|_, cx| crate::vaults::known(cx).len()), 1, "forgotten here");
        assert_eq!(cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all().len()), 1, "and let go");
        assert!(oyez_core::vault::is_vault(&work.0), "its folder stays");
        assert!(
            crate::test_support::until(|| {
                redraw(cx);
                oyez_core::settings::load(&settings).unwrap().vaults.len() == 1
            }),
            "and on this Mac"
        );
        vault_menu(cx, 0);
        click(cx, "vault-remove");
        assert!(bounds(cx, "remove-vault").is_none(), "the last vault stays");
        // Its own menu, out past the switcher's now that it has one row, still takes clicks.
        click(cx, "vault-rename");
        assert!(bounds(cx, "vault-rename-field").is_some(), "its items work wherever the menu falls");
    }

    /// Opens the switcher's menu, presses on vault row `from` and drags it into the top quarter of
    /// row `to`; lets go there, unless `escape` first.
    fn drag_vault(cx: &mut VisualTestContext, from: usize, to: usize, escape: bool) {
        use gpui::MouseButton;
        if bounds(cx, "vault-menu").is_none() {
            click(cx, "vault-switcher");
        }
        let row = |cx: &mut VisualTestContext, at: usize| {
            let selector: &'static str = Box::leak(format!("vault-row-{at}").into_boxed_str());
            bounds(cx, selector).expect("its row")
        };
        let start = row(cx, from).center();
        let over = row(cx, to);
        let end = gpui::point(over.center().x, over.top() + over.size.height / 4.0);
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        for step in 1..=4 {
            cx.simulate_mouse_move(
                start + (end - start) * (step as f32 / 4.0),
                MouseButton::Left,
                Modifiers::default(),
            );
            redraw(cx);
        }
        assert!(cx.update(|_, cx| cx.has_active_drag()), "dragging");
        assert!(bounds(cx, "vault-veil").is_some(), "its row veiled where it was");
        assert!(bounds(cx, "vault-landing").is_some(), "the blue hairline where it lands");
        if escape {
            cx.simulate_keystrokes("escape");
            redraw(cx);
            assert!(!cx.update(|_, cx| cx.has_active_drag()), "Escape let go of it");
        }
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        redraw(cx);
    }

    fn vault_names(cx: &mut VisualTestContext) -> Vec<String> {
        cx.update(|_, cx| crate::vaults::known(cx).iter().map(|vault| vault.name.clone()).collect())
    }

    #[gpui::test]
    fn a_vault_dragged_above_another_takes_its_place_and_its_key(cx: &mut TestAppContext) {
        let (_personal, work, settings, cx) = two_vaults(cx);
        drag_vault(cx, 1, 0, false);
        assert_eq!(vault_names(cx), ["work", "personal"]);
        assert!(bounds(cx, "vault-menu").is_some(), "the menu stays open");
        assert!(bounds(cx, "vault-veil").is_none() && bounds(cx, "vault-landing").is_none(), "the drag is over");
        // `personal` is shown: its check moves down with it, `work` is ⌃⌘1 now.
        assert!(bounds(cx, "vault-key-0").is_some() && bounds(cx, "vault-check-1").is_some());
        let written = crate::test_support::until(|| {
            redraw(cx);
            oyez_core::settings::load(&settings).unwrap().vaults.first().map(|v| v.path.clone()) == Some(work.0.clone())
        });
        assert!(written, "this Mac's order");
        cx.simulate_keystrokes("escape");
        cx.simulate_keystrokes("ctrl-cmd-1");
        redraw(cx);
        assert!(bounds(cx, "crumb-team").is_some(), "⌃⌘1 switches to it");
    }

    #[gpui::test]
    fn the_vault_menu_closed_gives_the_keyboard_back(cx: &mut TestAppContext) {
        // Escape, or a click away from it: the window's keys work at once, no other click needed.
        let (_personal, _work, _settings, cx) = two_vaults(cx);
        click(cx, "vault-switcher");
        cx.simulate_keystrokes("escape");
        redraw(cx);
        cx.simulate_keystrokes("ctrl-cmd-2");
        redraw(cx);
        assert!(bounds(cx, "crumb-team").is_some(), "after Escape");
        click(cx, "vault-switcher");
        let away = bounds(cx, "vault-switcher").unwrap().center() + gpui::point(px(0.), px(600.));
        cx.simulate_click(away, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "vault-menu").is_none());
        cx.simulate_keystrokes("ctrl-cmd-1");
        redraw(cx);
        assert!(bounds(cx, "crumb-alpha").is_some(), "after a click away");
    }

    #[gpui::test]
    fn a_vault_switched_to_from_the_menu_comes_back_with_its_keys(cx: &mut TestAppContext) {
        // Switched away by a click in the menu, then back with the keys: the keys still work.
        let (_personal, _work, _settings, cx) = two_vaults(cx);
        click(cx, "vault-switcher");
        click(cx, "vault-row-1");
        assert!(bounds(cx, "crumb-team").is_some(), "switched by the menu");
        cx.simulate_keystrokes("ctrl-cmd-1");
        redraw(cx);
        assert!(bounds(cx, "crumb-alpha").is_some(), "back with the keys");
        cx.simulate_keystrokes("ctrl-cmd-2");
        redraw(cx);
        assert!(bounds(cx, "crumb-team").is_some(), "and the keys work there");
    }

    #[gpui::test]
    fn a_vault_renamed_gives_the_keyboard_back_to_its_menu(cx: &mut TestAppContext) {
        // Return keeps the name, Escape leaves it; either way the menu has the keys again, so
        // Escape closes it and the window's keys work.
        let (_personal, _work, _settings, cx) = two_vaults(cx);
        for (key, name) in [("enter", "personalhome"), ("escape", "personalhome")] {
            vault_menu(cx, 0);
            click(cx, "vault-rename");
            cx.simulate_input("home");
            cx.simulate_keystrokes(key);
            redraw(cx);
            assert_eq!(vault_names(cx)[0], name, "{key}");
            assert!(bounds(cx, "vault-menu").is_some(), "{key}: the menu stays");
            cx.simulate_keystrokes("escape");
            redraw(cx);
            assert!(bounds(cx, "vault-menu").is_none(), "{key}: then Escape closes it");
        }
        cx.simulate_keystrokes("ctrl-cmd-2");
        redraw(cx);
        assert!(bounds(cx, "crumb-team").is_some(), "the window's keys work");
    }

    #[gpui::test]
    fn a_vault_let_go_with_escape_stays_where_it_was(cx: &mut TestAppContext) {
        let (_personal, _work, settings, cx) = two_vaults(cx);
        let before = std::fs::read_to_string(&settings).unwrap();
        drag_vault(cx, 1, 0, true);
        assert_eq!(vault_names(cx), ["personal", "work"], "Escape: where it started");
        assert!(bounds(cx, "vault-veil").is_none(), "no longer veiled");
        assert!(bounds(cx, "vault-menu").is_some(), "Escape let go of the drag, not the menu");
        cx.run_until_parked();
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), before, "nothing written");
    }

    #[gpui::test]
    fn an_order_that_cannot_be_written_goes_back_and_says_why(cx: &mut TestAppContext) {
        let (_personal, _work, settings, cx) = two_vaults(cx);
        std::fs::write(&settings, "not json").unwrap();
        drag_vault(cx, 1, 0, false);
        let back = crate::test_support::until(|| {
            redraw(cx);
            vault_names(cx) == ["personal", "work"]
        });
        assert!(back, "put back");
        let said = cx.update(|_, cx| crate::vaults::trouble(cx)).unwrap_or_default();
        assert!(said.contains("could not keep the vaults' order"), "{said}");
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), "not json", "left as it was");
    }

    #[gpui::test]
    fn removing_a_vault_ends_the_programs_in_its_spaces(cx: &mut TestAppContext) {
        let (_personal, _work, _settings, cx) = two_vaults(cx);
        // A space of the other vault, its shell running, then that vault left behind.
        cx.simulate_keystrokes("ctrl-cmd-2");
        redraw(cx);
        let workspace =
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().shown().unwrap().workspace.clone().unwrap().1);
        let x = TaskId::parse("x").unwrap();
        workspace.update_in(cx, |w, window, cx| w.open_task(&x, window, cx));
        let started = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| w.space(&x)?.read(cx).focused_terminal()?.read(cx).pid())
        };
        let mut pid = None;
        crate::test_support::until(|| {
            redraw(cx);
            pid = started(cx);
            pid.is_some()
        });
        let pid = pid.expect("its shell runs");
        cx.simulate_keystrokes("ctrl-cmd-1");
        redraw(cx);
        drop(workspace);
        vault_menu(cx, 1);
        click(cx, "vault-remove");
        cx.simulate_keystrokes("cmd-backspace");
        // Still there: a process that has ended but is not reaped yet (a zombie) counts as gone.
        let alive = |pid: u32| {
            let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).run();
            let stat = String::from_utf8_lossy(&out.stdout);
            !stat.trim().is_empty() && !stat.trim().starts_with('Z')
        };
        let ended = crate::test_support::until(|| {
            redraw(cx);
            !alive(pid)
        });
        assert!(ended, "its shell ended with the vault");
    }

    #[gpui::test]
    fn removing_a_vault_saves_what_its_task_files_have_not_yet(cx: &mut TestAppContext) {
        let (_personal, work, _settings, cx) = two_vaults(cx);
        cx.simulate_keystrokes("ctrl-cmd-2");
        redraw(cx);
        let workspace =
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().shown().unwrap().workspace.clone().unwrap().1);
        let x = TaskId::parse("x").unwrap();
        workspace.update_in(cx, |w, window, cx| w.open_task(&x, window, cx));
        let mut view = None;
        crate::test_support::until(|| {
            redraw(cx);
            view = workspace.read_with(cx, |w, cx| w.space(&x).and_then(|space| space.read(cx).task_file().cloned()));
            view.is_some()
        });
        let view = view.expect("its task file open");
        // Typed, and the vault removed before the text has held still long enough to save itself.
        let editor = view.read_with(cx, |view, _| view.editor().clone());
        editor.update_in(cx, |editor, window, cx| {
            let typed = format!("{}\nwritten just before\n", editor.value());
            editor.set_value(typed, window, cx);
        });
        cx.simulate_keystrokes("ctrl-cmd-1");
        redraw(cx);
        drop((view, editor, workspace));
        vault_menu(cx, 1);
        click(cx, "vault-remove");
        cx.simulate_keystrokes("cmd-backspace");
        let saved = crate::test_support::until(|| {
            redraw(cx);
            std::fs::read_to_string(work.0.join("boards/team/x.md"))
                .is_ok_and(|text| text.contains("written just before"))
        });
        assert!(saved, "kept, as closing its tab keeps it");
    }

    #[gpui::test]
    fn removing_the_vault_shown_switches_to_the_next_first(cx: &mut TestAppContext) {
        let (personal, _work, _settings, cx) = two_vaults(cx);
        vault_menu(cx, 0);
        click(cx, "vault-remove");
        cx.simulate_keystrokes("cmd-backspace");
        redraw(cx);
        assert!(bounds(cx, "crumb-team").is_some(), "the next vault shown");
        assert!(oyez_core::vault::is_vault(&personal.0));
    }

    #[gpui::test]
    fn a_vault_is_renamed_in_its_row(cx: &mut TestAppContext) {
        let (_personal, _work, settings, cx) = two_vaults(cx);
        vault_menu(cx, 1);
        click(cx, "vault-rename");
        assert!(bounds(cx, "vault-rename-field").is_some(), "its name, a field in its row");
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("team");
        cx.simulate_keystrokes("enter");
        redraw(cx);
        assert_eq!(cx.update(|_, cx| crate::vaults::known(cx)[1].name.clone()), "team");
        assert!(
            crate::test_support::until(|| {
                redraw(cx);
                oyez_core::settings::load(&settings).unwrap().vaults[1].name == "team"
            }),
            "kept on this Mac"
        );
    }

    #[gpui::test]
    fn push_first_pushes_and_the_line_goes(cx: &mut TestAppContext) {
        let (_personal, work, _settings, cx) = two_vaults(cx);
        let remote = TempDir::new();
        git(&remote.0, &["init", "-q", "--bare"]);
        for args in [
            &["init", "-q"][..],
            &["-c", "user.name=W", "-c", "user.email=w@x", "-c", "commit.gpgsign=false", "add", "boards"],
            &["-c", "user.name=W", "-c", "user.email=w@x", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "first"],
            &["remote", "add", "origin", remote.0.to_str().unwrap()],
        ] {
            git(&work.0, args);
        }
        vault_menu(cx, 1);
        click(cx, "vault-remove");
        assert!(
            crate::test_support::until(|| {
                redraw(cx);
                bounds(cx, "remove-vault-unpushed").is_some()
            }),
            "its commit, not pushed"
        );
        click(cx, "remove-vault-push");
        assert!(
            crate::test_support::until(|| {
                redraw(cx);
                let mut said = |selector| bounds(cx, selector).is_some();
                !said("remove-vault-unpushed") && !said("remove-vault-pushing") && said("remove-vault")
            }),
            "pushed, counted again: nothing left to say"
        );
    }

    #[gpui::test]
    fn add_vault_says_what_is_missing(cx: &mut TestAppContext) {
        let personal = TempDir::vault(FILES);
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let cx = open(cx, &personal);
        add_vault_sheet(cx);
        cx.simulate_keystrokes("cmd-enter");
        redraw(cx);
        assert!(bounds(cx, "add-vault-error").is_some(), "a clone wants its remote");
        cx.simulate_keystrokes("escape");
        redraw(cx);
        assert!(bounds(cx, "add-vault").is_none(), "escape closes it");
        add_vault_sheet(cx);
        let cross = bounds(cx, "add-vault-close").expect("the header's cross").center();
        cx.simulate_click(cross, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "add-vault").is_none(), "so does its cross");
    }

    #[gpui::test]
    fn the_switcher_says_where_to_switch_and_its_menu_switches(cx: &mut TestAppContext) {
        use oyez_core::agents::Report;
        use oyez_core::settings::KnownVault;
        use oyez_core::space::PaneId;
        let personal = TempDir::vault(FILES);
        let work = TempDir::vault(&[("boards/team/x.md", "---\nstatus: todo\n---\n# X\n")]);
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
            let known = [("personal", &personal), ("work", &work)]
                .map(|(name, vault)| KnownVault { name: name.into(), path: vault.0.clone() });
            crate::vaults::know(known.to_vec(), None, cx);
        });
        let cx = open(cx, &personal);
        cx.update(|_, cx| crate::vaults::open_others(cx));
        assert!(crate::test_support::until(|| {
            redraw(cx);
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all().len()) == 2
        }));
        assert!(bounds(cx, "vault-switcher").is_some(), "at the top of the sidebar");
        assert!(bounds(cx, "vault-switcher-dot").is_none(), "nothing waits elsewhere");
        let agents = cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[1].model.read(cx).agents().clone());
        let x = TaskId::parse("x").unwrap();
        agents.update(cx, |agents, cx| {
            agents.opened(&x, PaneId(0));
            agents.report(&x, PaneId(0), Report::NeedsYou, std::time::SystemTime::now(), cx).unwrap();
        });
        redraw(cx);
        assert!(bounds(cx, "vault-switcher-dot").is_some(), "another vault waits on you: its dot");
        // As `oyez-board` draws it: 12 px under the sidebar's top, 30 px tall, the boards 8 px
        // below it.
        let (button, first_board) = (bounds(cx, "vault-switcher").unwrap(), bounds(cx, "sidebar-alpha").unwrap());
        assert_eq!(button.size.height, px(30.0));
        assert_eq!(first_board.origin.y - (button.origin.y + button.size.height), px(8.0));
        let sidebar_top = button.origin.y - px(12.0);
        assert_eq!(sidebar_top, px(crate::theme::layout::TITLE_BAR_HEIGHT), "under the title bar");
        let switcher = button.center();
        cx.simulate_click(switcher, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "vault-menu").is_some(), "its menu");
        // `oyez-vault-menu`: a name, a dot an agent, its key; the current one checked.
        assert!(bounds(cx, "vault-dot-1-0").is_some() && bounds(cx, "vault-dot-0-0").is_none(), "each vault's agents");
        assert!(bounds(cx, "vault-key-1").is_some() && bounds(cx, "vault-key-0").is_none());
        assert!(bounds(cx, "vault-check-0").is_some() && bounds(cx, "vault-check-1").is_none());
        for item in ["vault-open-folder", "vault-clone", "vault-show-in-finder"] {
            assert!(bounds(cx, item).is_some(), "{item}");
        }
        cx.simulate_keystrokes("escape");
        redraw(cx);
        assert!(bounds(cx, "vault-menu").is_none(), "escape closes it");
        cx.simulate_click(switcher, Modifiers::default());
        redraw(cx);
        let other = bounds(cx, "vault-row-1").expect("the other vault's row").center();
        cx.simulate_click(other, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "crumb-team").is_some(), "switched to it");
        assert!(bounds(cx, "vault-menu").is_none());
    }

    #[gpui::test]
    fn the_vaults_not_shown_open_behind_their_files_read_off_the_ui_thread(cx: &mut TestAppContext) {
        use oyez_core::settings::KnownVault;
        let (personal, work) = (TempDir::vault(FILES), TempDir::vault(FILES));
        let gone = personal.0.join("not-a-vault");
        cx.update(|cx| {
            let known = [personal.0.clone(), work.0.clone(), gone].map(|path| KnownVault { name: "v".into(), path });
            crate::vaults::know(known.to_vec(), None, cx);
        });
        let cx = open(cx, &personal);
        cx.update(|_, cx| crate::vaults::open_others(cx));
        let opened = crate::test_support::until(|| {
            redraw(cx);
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all().len()) == 2
        });
        assert!(opened, "the other vault open; a folder that is not a vault is not");
        let boards =
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[1].model.read(cx).vault().boards().count());
        assert_eq!(boards, 2, "its files read");
    }

    #[gpui::test]
    fn a_task_file_s_preview_is_selected_and_copied_with_command_c(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton, point, px};
        let vault = TempDir::vault(&[("boards/alpha/one.md", "---\nstatus: todo\n---\n# One\n\nCopy this line.\n")]);
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let cx = open(cx, &vault);
        let workspace = cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[0].workspace.clone().unwrap().1);
        let one = TaskId::parse("one").unwrap();
        workspace.update_in(cx, |w, window, cx| w.open_task(&one, window, cx));
        let mut space = None;
        crate::test_support::until(|| {
            redraw(cx);
            space = workspace.read_with(cx, |w, _| w.space(&one).cloned());
            space.is_some()
        });
        let space = space.expect("its space");
        let view = match space.read_with(cx, |space, _| space.task_file().cloned()) {
            Some(view) => view,
            None => {
                cx.simulate_keystrokes("cmd-shift-e");
                redraw(cx);
                space.read_with(cx, |space, _| space.task_file().cloned()).expect("the task file")
            }
        };
        view.update_in(cx, |view, window, cx| window.focus(&view.focus_handle(cx), cx));
        if !view.read_with(cx, |view, _| view.previewing()) {
            cx.simulate_keystrokes("cmd-e");
        }
        redraw(cx);
        let preview = bounds(cx, "task-preview").expect("its preview");
        let first = bounds(cx, "preview-block-0").expect("its first block");
        let from = point(first.left() + px(1.), first.center().y);
        let to = point(preview.right() - px(1.), preview.bottom() - px(1.));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        redraw(cx);
        let selected = cx.update(gpui_base::TextSelection::selected_text);
        assert!(selected.contains("Copy this line."), "the drag selects: {selected:?}");
        cx.simulate_keystrokes("cmd-c");
        let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        assert!(copied.contains("Copy this line."), "{copied:?}");
        // Its text again: ⌘C is the editor's own.
        cx.simulate_keystrokes("cmd-e");
        redraw(cx);
        cx.simulate_keystrokes("cmd-a cmd-c");
        let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        assert!(copied.contains("status: todo"), "the file's text, as written: {copied:?}");
    }

    #[gpui::test]
    fn ctrl_cmd_digits_switch_vaults_and_a_vault_comes_back_as_it_was(cx: &mut TestAppContext) {
        use oyez_core::agents::Report;
        use oyez_core::settings::KnownVault;
        use oyez_core::space::PaneId;
        let personal = TempDir::vault(FILES);
        let work = TempDir::vault(&[("boards/team/x.md", "---\nstatus: todo\n---\n# X\n")]);
        let settings = personal.0.join("settings-of-this-mac.json");
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
            let known = [&personal, &work].map(|vault| KnownVault { name: "v".into(), path: vault.0.clone() });
            crate::vaults::know(known.to_vec(), Some(settings.clone()), cx);
        });
        let cx = open(cx, &personal);
        assert!(bounds(cx, "crumb-alpha").is_some(), "the first vault's board");
        let first = cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[0].workspace.clone().unwrap().1);
        // You look at a task's space in the first vault, the window in front.
        cx.update(|window, _| window.activate_window());
        let one = TaskId::parse("one").unwrap();
        first.update_in(cx, |w, window, cx| w.open_task(&one, window, cx));
        let started = crate::test_support::until(|| {
            redraw(cx);
            first.read_with(cx, |w, _| w.space(&one).is_some())
        });
        assert!(started);
        let typing_in = cx.update(|window, cx| window.focused(cx));
        assert!(typing_in.is_some());
        cx.simulate_keystrokes("ctrl-cmd-2");
        redraw(cx);
        assert!(bounds(cx, "crumb-team").is_some(), "the second vault's board");
        assert_eq!(
            oyez_core::settings::load(&settings).ok().and_then(|s| s.current().map(PathBuf::from)),
            Some(work.0.clone()),
            "remembered for the next launch"
        );
        // An agent of the vault switched away from finishes a turn: not seen, it waits on you; and
        // again once the window has been behind another app and back.
        let agents = first.read_with(cx, |w, cx| w.model().read(cx).agents().clone());
        let turn = |cx: &mut VisualTestContext| {
            agents.update(cx, |agents, cx| {
                for report in [Report::Working, Report::Done] {
                    agents.report(&one, PaneId(0), report, std::time::SystemTime::now(), cx).unwrap();
                }
            });
            redraw(cx);
            agents.read_with(cx, |a, _| a.agents().counts().1)
        };
        assert_eq!(turn(cx), 1, "just switched away: not seen");
        cx.deactivate_window();
        cx.update(|window, _| window.activate_window());
        redraw(cx);
        assert_eq!(turn(cx), 1, "a vault not shown sees nothing");
        cx.simulate_keystrokes("ctrl-cmd-1");
        redraw(cx);
        assert!(bounds(cx, "crumb-alpha").is_some(), "back");
        let again = cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[0].workspace.clone().unwrap().1);
        assert_eq!(again.entity_id(), first.entity_id(), "the same workspace: nothing reloaded");
        assert_eq!(cx.update(|window, cx| window.focused(cx)), typing_in, "the keyboard where it was");
        cx.simulate_keystrokes("ctrl-cmd-9");
        redraw(cx);
        assert!(bounds(cx, "crumb-alpha").is_some(), "no ninth vault: nothing moves");
        // And the keys keep switching, every time (David, 7 December 2026: only once).
        for (keys, board) in [("ctrl-cmd-2", "crumb-team"), ("ctrl-cmd-1", "crumb-alpha"), ("ctrl-cmd-2", "crumb-team")]
        {
            cx.simulate_keystrokes(keys);
            redraw(cx);
            assert!(bounds(cx, board).is_some(), "{keys}: {board}");
        }
        // Left with the keyboard on nothing, it comes back on the workspace, its keys working.
        first.update(cx, |workspace, cx| workspace.hidden(None, cx));
        for (keys, board) in [("ctrl-cmd-1", "crumb-alpha"), ("ctrl-cmd-2", "crumb-team")] {
            cx.simulate_keystrokes(keys);
            redraw(cx);
            assert!(bounds(cx, board).is_some(), "{keys}: {board}, from nothing focused");
        }
        // Left on a pane an agent closes meanwhile (its spaces run behind), the same.
        cx.simulate_keystrokes("ctrl-cmd-1");
        redraw(cx);
        first.update_in(cx, |w, window, cx| w.open_task(&one, window, cx));
        redraw(cx);
        cx.simulate_keystrokes("cmd-d");
        redraw(cx);
        let panes = first.read_with(cx, |w, cx| w.space(&one).unwrap().read(cx).shown_panes().len());
        assert_eq!(panes, 2, "split in the space shown again");
        cx.simulate_keystrokes("ctrl-cmd-2");
        redraw(cx);
        let space = first.read_with(cx, |w, _| w.space(&one).cloned()).unwrap();
        let closed = space.update_in(cx, |space, window, cx| space.close_pane_for(None, PaneId(1), window, cx));
        assert!(closed.is_ok(), "{closed:?}");
        redraw(cx);
        for (keys, board) in [("ctrl-cmd-1", "crumb-alpha"), ("ctrl-cmd-2", "crumb-team")] {
            cx.simulate_keystrokes(keys);
            redraw(cx);
            assert!(bounds(cx, board).is_some(), "{keys}: {board}, from a pane gone");
        }
    }

    #[gpui::test]
    fn a_vault_not_shown_runs_its_hooks_and_asks_only_once_shown(cx: &mut TestAppContext) {
        use oyez_core::settings::KnownVault;
        use oyez_core::windows::Location;
        let personal = TempDir::vault(FILES);
        let work = TempDir::vault(&[
            (
                "boards/team/board.yml",
                "columns: [todo, review, done]\nhooks:\n  on_status:\n    review: [\"touch $OYEZ_VAULT/ran-review\"]\n    done: [\"touch $OYEZ_VAULT/ran-done\"]\n",
            ),
            ("boards/team/x.md", "---\nstatus: todo\n---\n# X\n"),
        ]);
        let x = TaskId::parse("x").unwrap();
        let trusted = oyez_core::hook_trust::Trusted {
            board: "team".into(),
            column: "done".into(),
            cmd: "touch $OYEZ_VAULT/ran-done".into(),
        };
        oyez_core::hook_trust::trust(&work.0, &trusted).unwrap();
        oyez_core::windows::save(&work.0, &[Location::Space(x.clone())]).unwrap();
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
            let known = [&personal, &work].map(|vault| KnownVault { name: "v".into(), path: vault.0.clone() });
            crate::vaults::know(known.to_vec(), None, cx);
        });
        let cx = open(cx, &personal);
        cx.update(|_, cx| crate::vaults::open_others(cx));
        let until = |cx: &mut VisualTestContext, done: &dyn Fn(&mut VisualTestContext) -> bool| {
            crate::test_support::until(|| {
                redraw(cx);
                done(cx)
            })
        };
        assert!(until(cx, &|cx| cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all().len()) == 2));
        // An agent moves the task in the vault not shown: the trusted hook runs there.
        crate::test_support::write(work.0.join("boards/team/x.md"), "---\nstatus: done\n---\n# X\n");
        assert!(until(cx, &|_| work.0.join("ran-done").exists()), "its hook ran, the vault not shown");
        // One not trusted waits to be asked: never over the vault you are looking at.
        crate::test_support::write(work.0.join("boards/team/x.md"), "---\nstatus: review\n---\n# X\n");
        let shown = cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[0].workspace.clone().unwrap().1);
        let behind = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[1].workspace.clone().map(|(_, w)| w))
        };
        assert!(until(cx, &|cx| behind(cx).is_some_and(|w| w.read_with(cx, |w, _| w.is_moving(&x)))));
        for _ in 0..20 {
            redraw(cx);
        }
        assert!(shown.read_with(cx, |w, _| w.confirming().is_none()), "not over the vault shown");
        assert!(behind(cx).unwrap().read_with(cx, |w, _| w.confirming().is_none()), "nor taking its keys");
        assert!(!work.0.join("ran-review").exists());
        // Shown: where it last was, and asked.
        cx.simulate_keystrokes("ctrl-cmd-2");
        assert!(until(cx, &|cx| behind(cx).unwrap().read_with(cx, |w, _| w.confirming().is_some())), "asked");
        assert_eq!(behind(cx).unwrap().read_with(cx, |w, _| w.current().clone()), Location::Space(x));
    }

    #[gpui::test]
    fn a_hook_failing_in_a_vault_not_shown_is_said_in_the_one_shown_and_leads_there(cx: &mut TestAppContext) {
        use oyez_core::settings::KnownVault;
        use oyez_core::windows::Location;
        let personal = TempDir::vault(FILES);
        let work = TempDir::vault(&[
            (
                "boards/team/board.yml",
                "columns: [todo, done]\nhooks:\n  on_status:\n    done:\n      - name: tests\n        cmd: exit 3\n",
            ),
            ("boards/team/x.md", "---\nstatus: todo\n---\n# X\n"),
        ]);
        let x = TaskId::parse("x").unwrap();
        let trusted =
            oyez_core::hook_trust::Trusted { board: "team".into(), column: "done".into(), cmd: "exit 3".into() };
        oyez_core::hook_trust::trust(&work.0, &trusted).unwrap();
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
            let known = [("personal", &personal), ("work", &work)]
                .map(|(name, vault)| KnownVault { name: name.into(), path: vault.0.clone() });
            crate::vaults::know(known.to_vec(), None, cx);
        });
        let cx = open(cx, &personal);
        cx.update(|_, cx| crate::vaults::open_others(cx));
        let until = |cx: &mut VisualTestContext, done: &dyn Fn(&mut VisualTestContext) -> bool| {
            crate::test_support::until(|| {
                redraw(cx);
                done(cx)
            })
        };
        assert!(until(cx, &|cx| cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all().len()) == 2));
        assert!(bounds(cx, "stopped-elsewhere-x").is_none());
        // An agent moves the task in the vault not shown: its trusted hook fails there.
        crate::test_support::write(work.0.join("boards/team/x.md"), "---\nstatus: done\n---\n# X\n");
        assert!(until(cx, &|cx| bounds(cx, "stopped-elsewhere-x").is_some()), "said in the vault shown");
        let said = cx.update(|_, cx| crate::window::stopped_elsewhere_words(cx));
        assert_eq!(said, [("work".to_string(), x.clone(), "tests failed".to_string())]);
        let at = bounds(cx, "stopped-elsewhere-x").unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        let behind = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[1].workspace.clone().map(|(_, w)| w))
        };
        assert!(
            until(cx, &|cx| behind(cx)
                .is_some_and(|w| w.read_with(cx, |w, _| w.current() == &Location::Space(x.clone())))),
            "there: its vault, its task"
        );
        assert!(bounds(cx, "stopped-elsewhere-x").is_none(), "said there as any stopped move is");
    }

    #[gpui::test]
    fn a_panic_last_time_is_said_once_with_its_report(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let crashes = TempDir::new();
        let report = oyez_core::crashes::keep(&crashes.0, "oyez panicked", std::time::SystemTime::now()).unwrap();
        let cx = open(cx, &vault);
        cx.update(|_, cx| crate::crashes::look(&crashes.0, cx));
        let until = |cx: &mut VisualTestContext, done: &dyn Fn(&mut VisualTestContext) -> bool| {
            crate::test_support::until(|| {
                redraw(cx);
                done(cx)
            })
        };
        assert!(until(cx, &|cx| bounds(cx, "crash-notice").is_some()), "said in the status bar");
        let at = bounds(cx, "crash-notice").unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "crash-notice").is_none(), "said once");
        assert_eq!(oyez_core::crashes::unseen(&crashes.0), None, "not said at the next launch");
        assert!(report.exists(), "kept, to read");
    }

    #[gpui::test]
    fn the_done_timeline_s_range_menu_widens_and_narrows_what_it_shows(cx: &mut TestAppContext) {
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, done]\n"),
            ("boards/b/recent.md", "---\nstatus: done\n---\n# Recent\n"),
            ("boards/b/old.md", "---\nstatus: done\n---\n# Old\n"),
        ]);
        let days_ago = |days: u64| std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
        for (file, at) in [("recent", days_ago(1)), ("old", days_ago(40))] {
            let path = vault.0.join(format!("boards/b/{file}.md"));
            std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
        }
        oyez_core::windows::save(&vault.0, &[Location::Done("b".into())]).unwrap();
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let cx = open(cx, &vault);
        let workspace = shown_workspace(cx);
        let shown = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, cx| {
                w.timeline().map(|t| t.read(cx).rows_shown().into_iter().map(|(task, _)| task).collect::<Vec<_>>())
            })
        };
        assert!(
            crate::test_support::until(|| {
                redraw(cx);
                shown(cx) == Some(vec![TaskId::parse("recent").unwrap()])
            }),
            "the last 28 days: {:?}",
            shown(cx)
        );
        let click = |cx: &mut VisualTestContext, selector: &'static str| {
            let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector}")).center();
            cx.simulate_click(at, gpui::Modifiers::default());
            redraw(cx);
        };
        click(cx, "range-button");
        assert!(cx.debug_bounds("range-menu").is_some());
        click(cx, "range-4");
        assert_eq!(shown(cx), Some(vec![TaskId::parse("recent").unwrap(), TaskId::parse("old").unwrap()]), "all time");
        assert!(cx.debug_bounds("range-menu").is_none(), "chosen: closed");
        // Opened by a click, the keyboard still on the timeline: Escape closes it, as a click
        // elsewhere does.
        click(cx, "range-button");
        click(cx, "range-button");
        assert!(cx.debug_bounds("range-menu").is_none(), "its button again: closed, not opened again");
        click(cx, "range-button");
        cx.simulate_keystrokes("escape");
        redraw(cx);
        assert!(cx.debug_bounds("range-menu").is_none(), "Escape closes it");
        click(cx, "range-button");
        // Below the rows, at the far right: clear of the menu, and of a row a click would open.
        let (row, all) = (cx.debug_bounds("timeline-row-old").expect("a row"), cx.debug_bounds("timeline").unwrap());
        let elsewhere = gpui::point(row.right() - gpui::px(4.), all.bottom() - gpui::px(8.));
        cx.simulate_mouse_down(elsewhere, gpui::MouseButton::Left, gpui::Modifiers::default());
        redraw(cx);
        assert!(cx.debug_bounds("range-menu").is_none(), "a click elsewhere closes it");
        cx.simulate_mouse_up(elsewhere, gpui::MouseButton::Left, gpui::Modifiers::default());
        redraw(cx);
        // A custom range: typed, ↵.
        click(cx, "range-button");
        let field = workspace.read_with(cx, |w, _| w.timeline().cloned()).unwrap();
        let to = (crate::timeline::tests_support::date_days_ago(30), crate::timeline::tests_support::date_days_ago(50));
        field.update_in(cx, |view, window, cx| view.type_custom(&to.1, &to.0, window, cx));
        cx.simulate_keystrokes("enter");
        redraw(cx);
        assert_eq!(shown(cx), Some(vec![TaskId::parse("old").unwrap()]), "from 50 days ago to 30");
        click(cx, "range-button");
        field.update_in(cx, |view, window, cx| view.type_custom("31 feb 2026", "1 mar 2026", window, cx));
        cx.simulate_keystrokes("enter");
        redraw(cx);
        assert!(cx.debug_bounds("range-refused").is_some(), "a day that is not, said");
    }

    #[gpui::test]
    fn a_control_s_shortcut_is_hinted_after_a_rest_and_the_next_at_once(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        let hint = |cx: &mut VisualTestContext| cx.update(|_, cx| crate::hints::showing_words(cx));
        let sidebar = bounds(cx, "toggle-sidebar").unwrap();
        cx.simulate_mouse_move(sidebar.center(), None, Modifiers::default());
        cx.executor().advance_clock(crate::hints::DELAY - std::time::Duration::from_millis(100));
        redraw(cx);
        assert_eq!(hint(cx), None, "a pass shows nothing");
        cx.executor().advance_clock(std::time::Duration::from_millis(100));
        redraw(cx);
        assert_eq!(hint(cx).as_deref(), Some("Toggle sidebar \u{2318}B"), "the name and keys Settings has");
        let tip = bounds(cx, "shortcut-hint").expect("drawn");
        assert_eq!(tip.left(), sidebar.left(), "its left edge on the control's");
        assert!(tip.top() > sidebar.bottom(), "below it");
        cx.simulate_keystrokes("shift");
        redraw(cx);
        assert_eq!(hint(cx), None, "a key hides it");
        // A key hid it: no hint until the pointer is on a control again, and the next control has
        // its own rest. The settings gear, at the bottom: above it.
        cx.executor().advance_clock(crate::hints::DELAY);
        let settings = bounds(cx, "settings").unwrap();
        cx.simulate_mouse_move(sidebar.center() + gpui::point(gpui::px(1.), gpui::px(0.)), None, Modifiers::default());
        cx.executor().advance_clock(crate::hints::DELAY);
        redraw(cx);
        assert!(hint(cx).is_none(), "hidden by the key, until the pointer comes onto a control again");
        cx.simulate_mouse_move(settings.center(), None, Modifiers::default());
        redraw(cx);
        cx.executor().advance_clock(crate::hints::DELAY);
        redraw(cx);
        assert_eq!(hint(cx).as_deref(), Some("Settings \u{2318},"));
        let tip = bounds(cx, "shortcut-hint").expect("drawn");
        assert!(tip.bottom() < settings.top(), "no room below: above it");
        // At the window's right edge, in a space: its right edge on the control's.
        let one = TaskId::parse("one").unwrap();
        let workspace = shown_workspace(cx);
        workspace.update_in(cx, |w, window, cx| w.open_task(&one, window, cx));
        redraw(cx);
        let file = bounds(cx, "toggle-task-file").expect("the task file's toggle");
        cx.simulate_mouse_move(file.center(), None, Modifiers::default());
        cx.executor().advance_clock(crate::hints::DELAY);
        redraw(cx);
        let tip = bounds(cx, "shortcut-hint").expect("drawn");
        let window = cx.update(|window, _| window.viewport_size());
        assert_eq!(tip.right(), file.right(), "its right edge on the control's");
        assert!(tip.right() <= window.width, "inside the window");
    }

    #[gpui::test]
    fn an_agent_is_its_vault_s_even_when_another_vault_has_the_same_task(cx: &mut TestAppContext) {
        use oyez_core::agents::Report;
        use oyez_core::protocol::{Reply, Request, Sent};
        use oyez_core::space::PaneId;
        let (shown, other) = (TempDir::vault(FILES), TempDir::vault(FILES));
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let dir = crate::test_support::SocketDir::new();
        let socket = crate::socket_server::AppSocket::start(&dir.socket()).unwrap();
        cx.update(|cx| crate::agents_model::serve(&socket, cx));
        let cx = open(cx, &shown);
        let index = cx.update(|_, cx| crate::vaults::open(&other.0, cx));
        let agents_of = |index: usize, cx: &mut VisualTestContext| {
            cx.update(|_, cx| cx.global::<crate::vaults::Vaults>().all()[index].model.read(cx).agents().clone())
        };
        let (here, there) = (agents_of(0, cx), agents_of(index, cx));
        // Its opening (git, code) done first: a test runs that work on this thread, and the
        // socket would wait on it past `UI_WAIT` under a full suite's load. Routing is what's asked.
        cx.run_until_parked();
        let two = TaskId::parse("two").unwrap();
        there.update(cx, |agents, _| agents.opened(&two, PaneId(0)));
        let status =
            Request::Status { task: two.clone(), pane: PaneId(0), report: Report::Working, detail: Default::default() };
        let sent = Sent { vault: Some(other.0.clone()), request: status };
        let path = dir.socket();
        let call = std::thread::spawn(move || oyez_core::socket::call(&path, &sent, crate::test_support::HANG));
        while !call.is_finished() {
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(call.join().unwrap().unwrap(), Ok(Reply::Noted));
        let counts = |agents: &Entity<crate::agents_model::AgentsModel>, cx: &mut VisualTestContext| {
            agents.read_with(cx, |agents, _| agents.agents().counts())
        };
        assert_eq!(counts(&there, cx), (1, 0), "lit in its vault");
        assert_eq!(counts(&here, cx), (0, 0), "not in the vault shown, its task of the same name");
        let said = cx.update(|_, cx| agents_said(&here, cx));
        assert_eq!(said, (None, None), "the status bar counts the vault shown");
    }

    #[gpui::test]
    fn an_agent_runs_a_command_over_the_socket_and_waits_a_bounded_time(cx: &mut TestAppContext) {
        use oyez_core::protocol::{Reply, Request, Response};
        use oyez_core::space::PaneId;
        let vault = TempDir::vault(FILES);
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let dir = crate::test_support::SocketDir::new();
        let socket = crate::socket_server::AppSocket::start(&dir.socket()).unwrap();
        cx.update(|cx| crate::agents_model::serve(&socket, cx));
        let cx = open(cx, &vault);
        let path = dir.socket();
        // Each request on a thread, as `oyez mcp` makes it, the app's clock moving meanwhile.
        let ask = |request: Request| -> Response {
            let path = path.clone();
            let call = std::thread::spawn(move || {
                oyez_core::socket::call(&path, &request.into(), std::time::Duration::from_secs(70)).unwrap()
            });
            while !call.is_finished() {
                cx.executor().advance_clock(std::time::Duration::from_millis(100));
                cx.run_until_parked();
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            call.join().unwrap()
        };
        let two = || TaskId::parse("two").unwrap();
        let opened = ask(Request::OpenSpace { task: two() });
        assert!(matches!(&opened, Ok(Reply::Said { text }) if text.contains("pane 0")), "{opened:?}");
        let ran = ask(Request::Run {
            task: two(),
            caller: Some(PaneId(0)),
            pane: None,
            command: "sleep 30".into(),
            name: None,
            now: false,
        });
        let Ok(Reply::Pane { pane }) = ran else { panic!("{ran:?}") };
        // Waited a second, and answered by the app at its deadline: the agent's turn comes back.
        let waited = ask(Request::WaitForExit { task: two(), pane, seconds: 1 });
        assert!(matches!(&waited, Ok(Reply::Said { text }) if text.starts_with("still running")), "{waited:?}");
    }

    #[gpui::test]
    fn no_agent_connected_is_said_with_the_way_to_connect_until_one_is(cx: &mut TestAppContext) {
        use std::sync::atomic::{AtomicBool, Ordering};
        let vault = TempDir::vault(FILES);
        let opened = std::sync::Arc::new(AtomicBool::new(false));
        let heard = opened.clone();
        cx.update(|cx| {
            cx.on_action(move |_: &crate::settings_view::OpenSettings, _| heard.store(true, Ordering::SeqCst));
        });
        let cx = open(cx, &vault);
        assert!(bounds(cx, "agents-none").is_none(), "not known yet: nothing said");
        cx.update(|_, cx| crate::settings_view::know_connected(false, cx));
        redraw(cx);
        assert!(bounds(cx, "agents-none").is_some(), "none connected: said");
        let connect = bounds(cx, "agents-connect").expect("connect").center();
        cx.simulate_click(connect, Modifiers::default());
        redraw(cx);
        assert!(opened.load(Ordering::SeqCst), "connect: Settings");
        // An agent reporting is one connected: its counts instead.
        let agents = vault_agents(cx);
        report(&agents, cx, "one", 0, oyez_core::agents::Report::Working);
        assert!(bounds(cx, "agents-none").is_none() && bounds(cx, "agents-working").is_some());
        cx.update(|_, cx| crate::settings_view::know_connected(true, cx));
        redraw(cx);
        assert!(bounds(cx, "agents-none").is_none());
    }

    #[gpui::test]
    fn the_plus_opens_its_menu_under_the_pointer_and_a_click_on_it_is_a_new_task(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let cx = open(cx, &vault);
        let away = gpui::point(gpui::px(700.0), gpui::px(500.0));
        let plus = bounds(cx, "new-task").expect("the title bar's +").center();
        cx.simulate_mouse_move(plus, None, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "new-menu").is_some(), "under the pointer, its menu");
        // Crossing to it keeps it, however long it takes there.
        let board = bounds(cx, "new-menu-board").expect("Board").center();
        cx.simulate_mouse_move(board, None, Modifiers::default());
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        redraw(cx);
        assert!(bounds(cx, "new-menu").is_some(), "kept while the pointer is on it");
        // Off both a moment, back within the grace: kept.
        cx.simulate_mouse_move(away, None, Modifiers::default());
        cx.executor().advance_clock(crate::theme::motion::NEW_MENU_GRACE / 2);
        cx.simulate_mouse_move(board, None, Modifiers::default());
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        redraw(cx);
        assert!(bounds(cx, "new-menu").is_some(), "back in time: kept");
        cx.simulate_click(board, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "new-board").is_some(), "Board: its sheet");
        assert!(bounds(cx, "new-menu").is_none(), "a choice closes it");
        cx.simulate_keystrokes("escape");
        redraw(cx);
        // Left, it closes a moment later.
        cx.simulate_mouse_move(plus, None, Modifiers::default());
        redraw(cx);
        cx.simulate_mouse_move(away, None, Modifiers::default());
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        redraw(cx);
        assert!(bounds(cx, "new-menu").is_none(), "gone once the pointer left");
        // A click on the + itself: a new task, as before.
        cx.simulate_click(plus, Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "new-task-sheet").is_some(), "its sheet");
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

    /// A window at its first run, offering `vault`; it remembers what it makes in `settings`.
    fn first_run(cx: &mut TestAppContext, vault: PathBuf, settings: PathBuf) -> &mut VisualTestContext {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let (_, cx) =
            cx.add_window_view(move |window, cx| first_run_window(vault, Some(settings), None, None, window, cx));
        redraw(cx);
        cx
    }

    /// Redraws until `selector` is on screen (`test_support::until`).
    fn wait_for(cx: &mut VisualTestContext, selector: &'static str) -> bool {
        crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, selector).is_some()
        })
    }

    #[gpui::test]
    fn the_first_run_creates_a_vault_and_the_window_becomes_its_board(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let (vault, settings) = (dir.0.join("oyez"), dir.0.join("support/settings.json"));
        let cx = first_run(cx, vault.clone(), settings.clone());
        assert!(bounds(cx, "first-run").is_some() && bounds(cx, "sidebar").is_none());
        cx.simulate_keystrokes("cmd-enter");
        assert!(wait_for(cx, "crumb-tasks"), "{:?}", bounds(cx, "first-run-error"));
        assert!(oyez_core::vault::is_vault(&vault));
        let remembered = oyez_core::settings::load(&settings).unwrap();
        assert_eq!(remembered.current(), Some(vault.as_path()), "this Mac remembers it");
    }

    #[gpui::test]
    fn the_first_run_lays_out_at_the_mockup_s_measures(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let cx = first_run(cx, dir.0.join("oyez"), dir.0.join("settings.json"));
        let title = bounds(cx, "first-run-title").unwrap();
        let (top, side, _) = layout::FIRST_RUN_PAD;
        assert_eq!(title.origin, gpui::point(gpui::px(side), gpui::px(layout::TITLE_BAR_HEIGHT + top)));
        let field = bounds(cx, "vault-field").unwrap();
        assert_eq!((field.origin.x, field.size.width), (gpui::px(96.0), gpui::px(760.0 - 2.0 * 96.0)));
        assert_eq!(field.size.height, gpui::px(layout::FIELD_HEIGHT));
    }

    #[gpui::test]
    fn a_folder_already_in_use_is_refused_and_said(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        dir.write("code/Cargo.toml", "");
        let cx = first_run(cx, dir.0.join("code"), dir.0.join("settings.json"));
        let create = bounds(cx, "create-vault").expect("Create");
        cx.simulate_click(create.center(), Modifiers::default());
        assert!(wait_for(cx, "first-run-error"));
        assert!(!dir.0.join("code/boards").exists() && !dir.0.join("settings.json").exists());
        assert!(bounds(cx, "first-run").is_some(), "still asking");
    }

    #[gpui::test]
    fn command_enter_in_the_remote_s_field_clones_rather_than_creates(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let cx = first_run(cx, dir.0.join("oyez"), dir.0.join("settings.json"));
        let remote = bounds(cx, "remote-field").expect("the remote's field");
        cx.simulate_click(remote.center(), Modifiers::default());
        cx.simulate_keystrokes("cmd-enter");
        assert!(wait_for(cx, "first-run-error"), "no remote to clone");
        assert!(!dir.0.join("oyez").exists(), "no vault made");
    }

    #[gpui::test]
    fn joining_a_team_clones_its_vault_where_the_vault_field_says(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let team = dir.0.join("team");
        oyez_core::ops::create_vault(&team, "core").unwrap();
        for args in [&["add", "."][..], &["commit", "-q", "-m", "first"]] {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&team)
                .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
                .args(args)
                .run();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
        let mine = dir.0.join("mine");
        let cx = first_run(cx, mine.clone(), dir.0.join("settings.json"));
        let remote = bounds(cx, "remote-field").expect("the remote's field");
        cx.simulate_click(remote.center(), Modifiers::default());
        cx.simulate_input(&team.to_string_lossy());
        let clone = bounds(cx, "clone-vault").expect("Clone");
        cx.simulate_click(clone.center(), Modifiers::default());
        assert!(wait_for(cx, "crumb-core"), "{:?}", bounds(cx, "first-run-error"));
        assert!(oyez_core::vault::is_vault(&mine));
    }

    #[gpui::test]
    fn choose_asks_where_and_fills_the_field(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let cx = first_run(cx, dir.0.join("oyez"), dir.0.join("settings.json"));
        let choose = bounds(cx, "choose-vault").expect("choose…");
        cx.simulate_click(choose.center(), Modifiers::default());
        redraw(cx);
        assert!(cx.did_prompt_for_new_path());
        let chosen = dir.0.join("elsewhere/Vault");
        cx.simulate_new_path_selection(|_| Some(chosen.clone()));
        redraw(cx);
        cx.simulate_keystrokes("cmd-enter");
        assert!(wait_for(cx, "crumb-tasks"));
        assert!(oyez_core::vault::is_vault(&chosen));
    }

    #[gpui::test]
    fn the_title_bar_s_plus_opens_the_sheet_over_the_whole_window(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let cx = open(cx, &vault);
        let row = bounds(cx, "row-one").expect("a task");
        let plus = bounds(cx, "new-task").expect("the title bar's +");
        cx.simulate_click(plus.center(), Modifiers::default());
        redraw(cx);
        let sheet = bounds(cx, "new-task-sheet").expect("the sheet");
        let backdrop = bounds(cx, "new-task-backdrop").unwrap();
        let viewport = cx.update(|window, _| window.viewport_size());
        assert_eq!(
            (backdrop.origin, backdrop.size),
            (gpui::point(gpui::px(0.0), gpui::px(0.0)), viewport),
            "all of it"
        );
        assert_eq!(sheet.top(), gpui::px(layout::SHEET_TOP));
        assert_eq!(sheet.size.width, gpui::px(layout::SHEET_WIDTH));
        assert_eq!(sheet.center().x, viewport.width / 2.0, "centred");
        cx.simulate_click(row.center(), Modifiers::default());
        redraw(cx);
        assert!(bounds(cx, "task-file").is_none(), "nothing under the sheet reacts");
        cx.simulate_keystrokes("escape");
        redraw(cx);
        assert!(bounds(cx, "new-task-sheet").is_none());
    }

    #[gpui::test]
    fn a_mouse_s_back_and_forward_buttons_go_back_and_forward_anywhere_in_the_window(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        let row = bounds(cx, "row-one").expect("a task");
        cx.simulate_click(row.center(), Modifiers::default());
        assert!(wait_for(cx, "task-file"), "in its space");
        let sidebar = bounds(cx, "sidebar").unwrap().center();
        let press = |cx: &mut VisualTestContext, direction| {
            cx.simulate_mouse_down(sidebar, gpui::MouseButton::Navigate(direction), Modifiers::default());
            cx.simulate_mouse_up(sidebar, gpui::MouseButton::Navigate(direction), Modifiers::default());
            redraw(cx);
        };
        press(cx, gpui::NavigationDirection::Back);
        assert!(bounds(cx, "task-file").is_none() && bounds(cx, "row-one").is_some(), "back on the board");
        press(cx, gpui::NavigationDirection::Forward);
        assert!(bounds(cx, "task-file").is_some(), "forward in the space");
    }

    #[gpui::test]
    fn in_a_space_the_title_bar_toggles_its_task_file(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        assert!(bounds(cx, "toggle-task-file").is_none(), "on a board: no task file to toggle");
        let row = bounds(cx, "row-one").expect("a task");
        cx.simulate_click(row.center(), Modifiers::default());
        crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "task-file").is_some()
        });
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
        crate::test_support::until(|| {
            redraw(cx);
            bounds(cx, "missing-github.com/org/nowhere-at-all").is_some()
        });
        let status = bounds(cx, "status-bar").unwrap();
        let missing = bounds(cx, "missing-github.com/org/nowhere-at-all").expect("said in the status bar");
        assert!(status.contains(&missing.origin));
        assert!(bounds(cx, "link-github.com/org/nowhere-at-all").is_some(), "link a folder");
        assert!(bounds(cx, "clone-github.com/org/nowhere-at-all").is_some(), "clone");
    }

    /// Presses on `row`, drags it onto `onto`, and lets go there.
    fn drag(cx: &mut VisualTestContext, row: &'static str, onto: &'static str) {
        let (from, to) = (bounds(cx, row).unwrap().center(), bounds(cx, onto).unwrap().center());
        cx.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::default());
        for step in 1..=4 {
            let at = from + (to - from) * (step as f32 / 4.);
            cx.simulate_mouse_move(at, gpui::MouseButton::Left, Modifiers::default());
            redraw(cx);
        }
        cx.simulate_mouse_up(to, gpui::MouseButton::Left, Modifiers::default());
        redraw(cx);
    }

    #[gpui::test]
    fn a_task_dropped_on_a_board_in_the_sidebar_goes_there(cx: &mut TestAppContext) {
        let vault = TempDir::vault(FILES);
        let cx = open(cx, &vault);
        // On its own board: nowhere to go.
        drag(cx, "row-one", "sidebar-alpha");
        assert!(vault.0.join("boards/alpha/one.md").is_file());
        drag(cx, "row-one", "sidebar-beta");
        let moved = crate::test_support::until(|| {
            redraw(cx);
            vault.0.join("boards/beta/one.md").is_file()
        });
        assert!(moved && !vault.0.join("boards/alpha/one.md").exists());
        assert!(bounds(cx, "crumb-alpha").is_some(), "you stay where you were");
        assert!(bounds(cx, "row-one").is_none(), "gone from it");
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
