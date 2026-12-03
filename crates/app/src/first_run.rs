//! The first run (decisions.md §6 First run, `mockups/atelier-first-run.html`): no vault yet.
//! Start fresh, where you choose (Create, ⌘↵), or join a team by cloning its vault (into the same
//! folder). Then the window becomes the vault's, and this Mac remembers where it is.

use std::path::{Path, PathBuf};

use atelier_core::{ops, settings};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use gpui_base::input::{Input, InputState};

use crate::form::{self, Confirm, NextField, PreviousField};
use crate::theme::{colour, layout, text};

/// The board a fresh vault starts with, so the window has one to show (a New board screen is
/// still to be designed, decisions.md §18).
pub const FIRST_BOARD: &str = "tasks";

/// The vault is there: the window becomes its own. `note` is what went wrong remembering it.
pub struct VaultReady {
    pub root: PathBuf,
    pub note: Option<String>,
}

/// What is under way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Creating,
    Cloning,
}

pub struct FirstRun {
    vault: Entity<InputState>,
    remote: Entity<InputState>,
    home: Option<PathBuf>,
    /// Where this Mac remembers the vault; nowhere without a home folder.
    settings: Option<PathBuf>,
    busy: Option<Busy>,
    /// What went wrong, and under which section: start fresh (`false`) or join a team.
    error: Option<(SharedString, bool)>,
    focus: FocusHandle,
}

impl EventEmitter<VaultReady> for FirstRun {}

impl FirstRun {
    pub fn new(
        suggested: &Path,
        settings: Option<PathBuf>,
        home: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FirstRun {
        let shown = shown(suggested, home.as_deref());
        let vault = cx.new(|cx| {
            let mut input = form::input(InputState::new(window, cx));
            input.set_value(shown, window, cx);
            input
        });
        let remote =
            cx.new(|cx| form::input(InputState::new(window, cx).placeholder("git@github.com:team/atelier.git")));
        FirstRun { vault, remote, home, settings, busy: None, error: None, focus: cx.focus_handle() }
    }

    /// Start fresh: makes the vault where the field says (off the UI thread: git).
    pub fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.target(false, cx) else { return };
        self.run(Busy::Creating, window, cx, move || ops::create_vault(&root, FIRST_BOARD).map(|()| root));
    }

    /// Join a team: clones its vault where the vault field says (off the UI thread: the network).
    pub fn clone_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let remote = self.remote.read(cx).value().trim().to_string();
        if remote.is_empty() {
            self.error = Some(("paste the git remote of your team's vault".into(), true));
            window.focus(&self.remote.read(cx).focus_handle(cx), cx);
            cx.notify();
            return;
        }
        let Some(root) = self.target(true, cx) else { return };
        self.run(Busy::Cloning, window, cx, move || ops::clone_vault(&remote, &root).map(|()| root));
    }

    /// The folder the vault field names, or why not (said under the section that asked).
    fn target(&mut self, team: bool, cx: &mut Context<Self>) -> Option<PathBuf> {
        if self.busy.is_some() {
            return None;
        }
        match vault_path(&self.vault.read(cx).value(), self.home.as_deref()) {
            Ok(root) => Some(root),
            Err(why) => {
                self.error = Some((why.into(), team));
                cx.notify();
                None
            }
        }
    }

    fn run(
        &mut self,
        busy: Busy,
        window: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> Result<PathBuf, ops::OpError> + Send + 'static,
    ) {
        self.busy = Some(busy);
        self.error = None;
        cx.notify();
        let settings_path = self.settings.clone();
        let work = cx.background_executor().spawn(async move {
            let root = job().map_err(|e| e.to_string())?;
            // This Mac remembers it; if it cannot, the vault still opens and the window says so.
            let note = match settings_path {
                Some(path) => settings::save(&path, &settings::Settings { vault: Some(root.clone()) })
                    .err()
                    .map(|e| format!("this Mac could not remember the vault ({e}): set ATELIER_VAULT")),
                None => Some("no home folder: this Mac cannot remember the vault, set ATELIER_VAULT".into()),
            };
            Ok::<_, String>(VaultReady { root, note })
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |first_run, cx| {
                first_run.busy = None;
                match done {
                    Ok(ready) => cx.emit(ready),
                    Err(why) => first_run.error = Some((why.into(), busy == Busy::Cloning)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// choose…: the system's save panel, at the folder the field names.
    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = vault_path(&self.vault.read(cx).value(), self.home.as_deref()).ok();
        let parent = current.as_deref().and_then(Path::parent).map(Path::to_path_buf);
        let directory = parent.or_else(|| self.home.clone()).unwrap_or_else(|| PathBuf::from("/"));
        let name = current.as_deref().and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned());
        let chosen = cx.prompt_for_new_path(&directory, Some(name.as_deref().unwrap_or("Atelier")));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else { return };
            let _ = this.update_in(cx, |first_run, window, cx| {
                let shown = shown(&path, first_run.home.as_deref());
                first_run.vault.update(cx, |input, cx| input.set_value(shown, window, cx));
            });
        })
        .detach();
    }

    /// ⌘↵: Clone from the remote's field, Create anywhere else.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.remote.read(cx).focus_handle(cx).is_focused(window) {
            self.clone_vault(window, cx);
        } else {
            self.create(window, cx);
        }
    }

    /// The note beside a section's button: what is under way, or what went wrong.
    fn note(&self, team: bool) -> Option<gpui::AnyElement> {
        let busy = match (self.busy, team) {
            (Some(Busy::Creating), false) => Some("making the vault\u{2026}"),
            (Some(Busy::Cloning), true) => Some("cloning\u{2026}"),
            _ => None,
        };
        if let Some(busy) = busy {
            return Some(
                div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child(busy).into_any_element(),
            );
        }
        let (why, said_for_team) = self.error.clone()?;
        (said_for_team == team).then(|| {
            div()
                .debug_selector(|| "first-run-error".into())
                .min_w_0()
                .text_size(px(text::META))
                .text_color(colour::FAILED)
                .child(why)
                .into_any_element()
        })
    }
}

impl Focusable for FirstRun {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A section's heading: quiet, over a hairline.
fn heading(label: &'static str) -> impl IntoElement {
    div()
        .pb(px(layout::FIELD_LABEL_GAP))
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .text_size(px(text::META))
        .text_color(colour::TEXT_SECONDARY)
        .child(label)
}

impl Render for FirstRun {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vault_focused = self.vault.read(cx).focus_handle(cx).is_focused(window);
        let remote_focused = self.remote.read(cx).focus_handle(cx).is_focused(window);
        let (top, sides, bottom) = layout::FIRST_RUN_PAD;
        let intro = div()
            .flex()
            .flex_col()
            .gap(px(layout::FIELD_LABEL_GAP))
            .child(div().debug_selector(|| "first-run-title".into()).child("Your atelier"))
            .child(
                div()
                    .max_w(px(layout::FIRST_RUN_INTRO_WIDTH))
                    .text_size(px(text::META))
                    .text_color(colour::TEXT_SECONDARY)
                    .child(
                        "Boards are folders of markdown files, versioned with git. Choose where they live. \
                         You can move the vault later.",
                    ),
            );
        let fresh = div()
            .flex()
            .flex_col()
            .gap(px(layout::SECTION_GAP))
            .child(heading("start fresh"))
            .child(form::field(
                "vault",
                form::field_box(vault_focused)
                    .debug_selector(|| "vault-field".into())
                    .child(div().flex_1().min_w_0().child(Input::new(&self.vault)))
                    .child(
                        div()
                            .id("choose-vault")
                            .debug_selector(|| "choose-vault".into())
                            .cursor_pointer()
                            .text_size(px(text::META))
                            .text_color(colour::YOU)
                            .child("choose\u{2026}")
                            .on_click(cx.listener(|first_run, _, window, cx| first_run.choose(window, cx))),
                    ),
            ))
            .child(
                div()
                    .pt(px(layout::SECTION_BUTTON_TOP))
                    .flex()
                    .items_center()
                    .gap(px(layout::FIRST_RUN_BUTTON_GAP))
                    .child(
                        form::solid_button(
                            "create-vault",
                            "Create",
                            Some(crate::keymap::shown(crate::keymap::Command::Confirm)),
                        )
                        .on_click(cx.listener(|first_run, _, window, cx| first_run.create(window, cx))),
                    )
                    .children(self.note(false)),
            );
        let team = div()
            .flex()
            .flex_col()
            .gap(px(layout::SECTION_GAP))
            .child(heading("or join a team"))
            .child(form::field(
                "git remote of an existing vault",
                form::field_box(remote_focused)
                    .debug_selector(|| "remote-field".into())
                    .child(div().flex_1().min_w_0().child(Input::new(&self.remote))),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(layout::FIRST_RUN_BUTTON_GAP))
                    .child(
                        form::text_button("clone-vault", "Clone")
                            .on_click(cx.listener(|first_run, _, window, cx| first_run.clone_vault(window, cx))),
                    )
                    .children(self.note(true)),
            );
        div()
            .id("first-run")
            .debug_selector(|| "first-run".into())
            .key_context(crate::keymap::Scope::Form.context().unwrap_or_default())
            .track_focus(&self.focus)
            .on_action(cx.listener(|first_run, _: &Confirm, window, cx| first_run.confirm(window, cx)))
            .on_action(cx.listener(|_, _: &NextField, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PreviousField, window, cx| window.focus_prev(cx)))
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .max_w(px(layout::FIRST_RUN_MAX_WIDTH))
                    .pt(px(top))
                    .px(px(sides))
                    .pb(px(bottom))
                    .flex()
                    .flex_col()
                    .gap(px(layout::FIRST_RUN_GAP))
                    .text_size(px(text::BODY))
                    .child(intro)
                    .child(fresh)
                    .child(team),
            )
    }
}

/// A path as the vault field shows it: under the home folder, with `~`.
pub fn shown(path: &Path, home: Option<&Path>) -> String {
    // `strip_prefix` compares whole components: `/Users/meg` is not under `/Users/me`.
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The folder the vault field names: `~` is the home folder; anything else must be a full path.
pub fn vault_path(text: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    let text = text.trim();
    let path = match text {
        "" => return Err("say where the vault goes, like ~/Atelier".into()),
        "~" => home.map(Path::to_path_buf),
        _ => match text.strip_prefix("~/") {
            Some(rest) => home.map(|home| home.join(rest)),
            None => Some(PathBuf::from(text)),
        },
    };
    match path {
        None => Err("there is no home folder for ~: write the full path".into()),
        Some(path) if path.is_absolute() => Ok(path),
        Some(_) => Err(format!("{text} is not a full path: write it like ~/Atelier")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_is_said_with_a_tilde() {
        let home = Some(Path::new("/Users/me"));
        assert_eq!(shown(Path::new("/Users/me/Atelier"), home), "~/Atelier");
        assert_eq!(shown(Path::new("/Users/me"), home), "~");
        assert_eq!(shown(Path::new("/Users/meg/Atelier"), home), "/Users/meg/Atelier", "not a prefix of a name");
        assert_eq!(shown(Path::new("/Volumes/x"), None), "/Volumes/x");
    }

    #[test]
    fn the_vault_field_reads_a_tilde_and_wants_a_full_path() {
        let home = Some(Path::new("/Users/me"));
        assert_eq!(vault_path(" ~/Atelier ", home), Ok(PathBuf::from("/Users/me/Atelier")));
        assert_eq!(vault_path("/Volumes/team", home), Ok(PathBuf::from("/Volumes/team")));
        assert!(vault_path("Atelier", home).unwrap_err().contains("full path"));
        assert!(vault_path("", home).unwrap_err().contains("where"));
        assert!(vault_path("~/Atelier", None).unwrap_err().contains("home"));
    }
}
