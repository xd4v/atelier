//! Clone a vault… (decisions.md §4 Several vaults, `mockups/atelier-vault-add.html`): a team's
//! vault from git, named, with its folder beside the name. Then this Mac knows it, and the window
//! switches to it. A folder already on this Mac is opened from the menu (`vaults::open_folder`).

use std::path::{Path, PathBuf};

use atelier_core::ops;
use gpui::prelude::*;
use gpui::{App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window, div, px};
use gpui_base::input::{Input, InputEvent, InputState};

use crate::form::{self, Cancel, Confirm, NextField, PreviousField};
use crate::keymap::{self, Command, Scope};
use crate::theme::{colour, layout, text};

/// What to do, once checked: the folder, the name, and the remote to clone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adding {
    pub folder: PathBuf,
    pub name: String,
    pub remote: String,
}

/// Where a vault cloned goes unless you choose: beside the vault shown, after its name
/// (`~/whimsical-vault`).
pub fn folder_for(name: &str, beside: &Path) -> PathBuf {
    let words: Vec<String> =
        name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect();
    let folder = if words.is_empty() { "vault".to_string() } else { format!("{}-vault", words.join("-")) };
    beside.join(folder)
}

/// A cloned vault's name until you change it: its repo's (`atelier-vault`).
pub fn name_from(remote: &str) -> String {
    let last = remote.trim().trim_end_matches('/').rsplit(['/', ':']).next().unwrap_or_default();
    last.strip_suffix(".git").unwrap_or(last).to_string()
}

/// What the sheet asks for, checked: what to do, or what is missing, in words for its footer.
/// `known` are the folders this Mac knows already (their real paths).
pub fn check(remote: &str, name: &str, folder: Option<&Path>, known: &[PathBuf]) -> Result<Adding, String> {
    let (remote, name) = (remote.trim(), name.trim());
    if remote.is_empty() {
        return Err("paste the team vault's git remote".into());
    }
    if name.is_empty() {
        return Err("name the vault: its name in the switcher".into());
    }
    let Some(folder) = folder else {
        return Err("choose the vault's folder".into());
    };
    if known.iter().any(|known| known == folder) {
        return Err(format!("{} is already in Atelier", folder.display()));
    }
    Ok(Adding { folder: folder.to_path_buf(), name: name.to_string(), remote: remote.to_string() })
}

/// The sheet's outcome: a vault added (its folder, its name), or closed.
pub enum AddVaultEvent {
    Added { root: PathBuf, name: String },
    Close,
}

impl EventEmitter<AddVaultEvent> for AddVaultSheet {}

pub struct AddVaultSheet {
    remote: Entity<InputState>,
    name: Entity<InputState>,
    /// The folder you chose; none, the clone goes beside the vault shown.
    chosen: Option<PathBuf>,
    beside: PathBuf,
    home: Option<PathBuf>,
    /// This Mac's vaults, their real paths: one is not added twice.
    known: Vec<PathBuf>,
    /// Where this Mac remembers its vaults.
    settings: Option<PathBuf>,
    /// The name follows the remote's until you write your own.
    name_follows: bool,
    busy: bool,
    error: Option<SharedString>,
    focus: FocusHandle,
    _typing: Vec<Subscription>,
}

impl AddVaultSheet {
    /// `beside`: where a vault cloned goes (beside the vault shown).
    pub fn new(
        beside: PathBuf,
        known: Vec<PathBuf>,
        settings: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AddVaultSheet {
        let remote = cx.new(|cx| form::input(InputState::new(window, cx).placeholder("git@github.com:team/vault.git")));
        let name = cx.new(|cx| form::input(InputState::new(window, cx)));
        let typing = vec![
            cx.subscribe_in(&remote, window, |sheet, remote, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) && sheet.name_follows {
                    let named = name_from(&remote.read(cx).value());
                    sheet.name.update(cx, |input, cx| input.set_value(named, window, cx));
                    sheet.name_follows = true;
                    cx.notify();
                }
            }),
            cx.subscribe(&name, |sheet, name, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let (written, following) = (name.read(cx).value(), name_from(&sheet.remote.read(cx).value()));
                    sheet.name_follows = written.is_empty() || written == following;
                    cx.notify();
                }
            }),
        ];
        let home = std::env::home_dir();
        AddVaultSheet {
            remote,
            name,
            chosen: None,
            beside,
            home,
            known,
            settings,
            name_follows: true,
            busy: false,
            error: None,
            focus: cx.focus_handle(),
            _typing: typing,
        }
    }

    /// Gives the keyboard to its first field.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.remote.read(cx).focus_handle(cx), cx);
    }

    /// The folder it will use: the one chosen, else beside the vault shown, after its name.
    fn folder(&self, cx: &App) -> PathBuf {
        self.chosen.clone().unwrap_or_else(|| folder_for(&self.name.read(cx).value(), &self.beside))
    }

    /// The system's panel: where the clone goes.
    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = folder_for(&self.name.read(cx).value(), &self.beside);
        let named = folder.file_name().map(|name| name.to_string_lossy().into_owned());
        let asked = cx.prompt_for_new_path(&self.beside, named.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            let Some(folder) = asked.await.ok().and_then(Result::ok).flatten() else { return };
            let _ = this.update(cx, |sheet, cx| {
                sheet.chosen = Some(folder);
                cx.notify();
            });
        })
        .detach();
    }

    /// ⌘↵: checked, then made off the UI thread (a clone takes as long as it takes), this Mac told.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let folder = self.folder(cx);
        let checked = check(&self.remote.read(cx).value(), &self.name.read(cx).value(), Some(&folder), &self.known);
        let adding = match checked {
            Ok(adding) => adding,
            Err(why) => {
                self.error = Some(why.into());
                cx.notify();
                return;
            }
        };
        (self.busy, self.error) = (true, None);
        cx.notify();
        let settings = self.settings.clone();
        let work = cx.background_executor().spawn(async move {
            let Adding { folder, name, remote } = adding;
            ops::clone_vault(&remote, &folder).map_err(|e| e.to_string())?;
            if let Some(settings) = settings {
                atelier_core::settings::remember(&settings, &folder, Some(&name))
                    .map_err(|e| format!("the vault is there, but this Mac could not remember it: {e}"))?;
            }
            Ok::<_, String>((folder, name))
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |sheet, cx| {
                sheet.busy = false;
                match done {
                    Ok((root, name)) => cx.emit(AddVaultEvent::Added { root, name }),
                    Err(why) => sheet.error = Some(why.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Focusable for AddVaultSheet {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AddVaultSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = layout::ADD_VAULT_WIDTH.min(f32::from(viewport.width) - 2.0 * layout::SHEET_MARGIN).max(0.0);
        let focused = |handle: FocusHandle| handle.is_focused(window);
        let header = div()
            .h(px(layout::SHEET_HEADER_HEIGHT))
            .px(px(layout::SHEET_PAD))
            .flex()
            .items_center()
            .border_b(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .child("clone a vault")
            // Escape closes it too, never printed (revamp item 12e).
            .child(
                crate::chrome::icon_button_sized(
                    "add-vault-close".into(),
                    "add-vault-close".into(),
                    "icons/close.svg",
                    layout::SHEET_CLOSE_ICON,
                )
                .ml_auto()
                .mr(px(layout::SHEET_CLOSE_MARGIN))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(AddVaultEvent::Close))),
            );
        let remote_focused = focused(self.remote.read(cx).focus_handle(cx));
        let remote = form::field(
            "git remote of a team\u{2019}s vault",
            form::field_box(remote_focused)
                .text_size(px(text::META))
                .child(div().text_color(colour::YOU).child("\u{203A}"))
                .child(div().flex_1().child(Input::new(&self.remote))),
        );
        let folder = atelier_core::paths::tilde(&self.folder(cx), self.home.as_deref());
        let name_focused = focused(self.name.read(cx).focus_handle(cx));
        let name = form::field(
            "name",
            form::field_box(name_focused).child(div().flex_1().child(Input::new(&self.name))).child(
                div()
                    .id("add-vault-folder")
                    .debug_selector(|| "add-vault-folder".into())
                    .cursor_pointer()
                    .text_size(px(text::META))
                    .text_color(colour::TEXT_SECONDARY)
                    .on_click(cx.listener(|sheet, _, window, cx| sheet.choose(window, cx)))
                    .child(folder),
            ),
        );
        let (pad_y, pad_x) = layout::ADD_VAULT_PAD;
        let body = div()
            .py(px(pad_y))
            .px(px(pad_x))
            .flex()
            .flex_col()
            .gap(px(layout::ADD_VAULT_GAP))
            .child(remote)
            .child(name);
        let footer = div()
            .py(px(layout::SHEET_FOOTER_PAD.0))
            .px(px(layout::SHEET_FOOTER_PAD.1))
            .flex()
            .items_center()
            .gap(px(layout::SHEET_GAP))
            .border_t(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .children(self.error.clone().map(|error| {
                div()
                    .debug_selector(|| "add-vault-error".into())
                    .flex_1()
                    .text_size(px(text::META))
                    .text_color(colour::FAILED)
                    .child(error)
            }))
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(layout::SHEET_GAP))
                    .child(
                        div()
                            .id("add-vault-cancel")
                            .cursor_pointer()
                            .text_color(colour::TEXT_SECONDARY)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(AddVaultEvent::Close)))
                            .child("Cancel"),
                    )
                    .child(
                        form::solid_button(
                            "add-vault-add",
                            if self.busy { "Cloning\u{2026}" } else { "Clone" },
                            Some(keymap::shown(Command::Confirm)),
                        )
                        .on_click(cx.listener(|sheet, _, window, cx| sheet.add(window, cx))),
                    ),
            );
        let sheet = form::sheet()
            .id("add-vault")
            .debug_selector(|| "add-vault".into())
            .track_focus(&self.focus)
            .key_context(Scope::Form.context().unwrap_or_default())
            .on_action(cx.listener(|sheet, _: &Confirm, window, cx| sheet.add(window, cx)))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(AddVaultEvent::Close)))
            .on_action(cx.listener(|_, _: &NextField, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PreviousField, window, cx| window.focus_prev(cx)))
            .absolute()
            .top(px(layout::ADD_VAULT_TOP))
            .left(px(((f32::from(viewport.width) - width) / 2.0).max(0.0)))
            .w(px(width))
            .child(header)
            .child(body)
            .child(footer);
        form::backdrop("add-vault-backdrop", viewport).child(sheet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_or_cloned_vault_goes_beside_the_one_shown_after_its_name() {
        assert_eq!(folder_for("whimsical", Path::new("/Users/me")), PathBuf::from("/Users/me/whimsical-vault"));
        assert_eq!(folder_for("Team Notes", Path::new("/Users/me")), PathBuf::from("/Users/me/team-notes-vault"));
        assert_eq!(folder_for("  ", Path::new("/Users/me")), PathBuf::from("/Users/me/vault"), "unnamed yet");
        assert_eq!(name_from("git@github.com:whimsical/atelier-vault.git"), "atelier-vault");
        assert_eq!(name_from("https://github.com/acme/team/"), "team");
        assert_eq!(name_from(""), "");
    }

    #[test]
    fn what_is_missing_is_said_and_a_vault_known_already_is_not_added_twice() {
        let folder = Path::new("/Users/me/whimsical-vault");
        let remote = "git@github.com:whimsical/atelier-vault.git";
        assert_eq!(
            check(remote, "whimsical", Some(folder), &[]),
            Ok(Adding { folder: folder.into(), name: "whimsical".into(), remote: remote.into() })
        );
        assert!(check(" ", "whimsical", Some(folder), &[]).unwrap_err().contains("remote"));
        assert!(check(remote, " ", Some(folder), &[]).unwrap_err().contains("name"));
        assert!(check(remote, "oss", None, &[]).unwrap_err().contains("folder"));
        let known = check(remote, "oss", Some(folder), &[folder.to_path_buf()]).unwrap_err();
        assert!(known.contains("already"), "{known}");
    }
}
