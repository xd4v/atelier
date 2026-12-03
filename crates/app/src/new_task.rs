//! The new task sheet (decisions.md §6 New task, `mockups/atelier-new-task.html`): over the board,
//! "new task in <board>": its title, column, repo, branch and spec. The branch is `task/<id>` (§3):
//! it follows the title until you edit it, and editing it sets the id. Create, or Create and open
//! (⌘↵) into its space. Start an agent comes with agents (M3.3): no control before what it does.

use std::collections::{BTreeSet, HashMap};

use atelier_core::date;
use atelier_core::ops::{self, NewTask};
use atelier_core::task::TaskId;
use atelier_core::task_folder;
use atelier_core::vault::{TaskSummary, Vault, task_path};
use gpui::{
    App, AppContext, BoxShadow, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div,
    point, prelude::FluentBuilder, px, relative,
};
use gpui_base::input::{Input, InputEvent, InputState, Textarea, TextareaState};

use crate::form::{self, Cancel, Confirm, NextField, PreviousField, Select};
use crate::keymap::{self, Command};
use crate::theme::{colour, layout, space, text};
use crate::vault_model::VaultModel;

/// The repo choice that adds none.
const NO_REPO: &str = "no repo";

/// What the sheet asks of the workspace.
pub enum SheetEvent {
    Close,
    /// The task was made: its space opens if `open`.
    Created {
        task: TaskId,
        open: bool,
    },
}

pub struct NewTaskSheet {
    model: Entity<VaultModel>,
    board: String,
    columns: Vec<String>,
    /// The repos offered after "no repo", by name.
    repos: Vec<String>,
    title: Entity<InputState>,
    column: Entity<Select>,
    repo: Entity<Select>,
    branch: Entity<InputState>,
    /// Whether you edited the branch: until then it follows the title.
    branch_edited: bool,
    /// The branch as the sheet last wrote it from the title: anything else is your edit.
    followed: String,
    spec: Entity<TextareaState>,
    /// Today, as the system's `date` says (asked off the UI thread when the sheet opens).
    today: Option<String>,
    error: Option<SharedString>,
    creating: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SheetEvent> for NewTaskSheet {}

impl NewTaskSheet {
    /// A sheet for a new task in `board`, in `column` (its first if `None`), offering the repos of
    /// the vault's tasks and `clones` (this machine's).
    pub fn new(
        model: Entity<VaultModel>,
        board: String,
        column: Option<String>,
        clones: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NewTaskSheet {
        let vault = model.read(cx).vault();
        let columns = vault.board(&board).map(|board| board.config().columns.clone()).unwrap_or_default();
        let chosen = column.and_then(|column| columns.iter().position(|c| *c == column)).unwrap_or(0);
        let (repos, repo_chosen) = repo_choices(vault, &board, clones);
        let column = cx.new(|cx| Select::new("column", options(&columns), chosen, cx));
        let repo = cx.new(|cx| Select::new("repo", repo_options(&repos), repo_chosen.map_or(0, |i| i + 1), cx));
        let title = cx.new(|cx| form::input(InputState::new(window, cx)));
        let branch = cx.new(|cx| form::input(InputState::new(window, cx)));
        let spec = cx.new(|cx| {
            form::textarea(
                TextareaState::new(window, cx)
                    .rows(layout::TEXTAREA_ROWS)
                    .placeholder("What done looks like. Markdown."),
            )
        });
        let subscriptions = vec![
            cx.subscribe_in(&title, window, |sheet, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    sheet.follow_title(window, cx);
                }
            }),
            cx.subscribe(&branch, |sheet, branch, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = branch.read(cx).value();
                    // Emptied, it follows the title again.
                    sheet.branch_edited = value != sheet.followed && !value.trim().is_empty();
                }
            }),
        ];
        let asking = cx.background_executor().spawn(async { date::today() });
        cx.spawn(async move |this, cx| {
            let today = asking.await;
            let _ = this.update(cx, |sheet, _| sheet.today = Some(today));
        })
        .detach();
        NewTaskSheet {
            model,
            board,
            columns,
            repos,
            title,
            column,
            repo,
            branch,
            branch_edited: false,
            followed: String::new(),
            spec,
            today: None,
            error: None,
            creating: false,
            _subscriptions: subscriptions,
        }
    }

    /// The board the task goes in.
    #[cfg(test)]
    pub fn board(&self) -> &str {
        &self.board
    }

    /// What went wrong making the task, said in the sheet.
    #[cfg(test)]
    pub fn error(&self) -> Option<SharedString> {
        self.error.clone()
    }

    /// A field's text, by name: `title`, `branch` or `spec`.
    #[cfg(test)]
    pub fn field_text(&self, field: &str, cx: &App) -> String {
        match field {
            "title" => self.title.read(cx).value().to_string(),
            "branch" => self.branch.read(cx).value().to_string(),
            "spec" => self.spec.read(cx).value().to_string(),
            "repo" => self.chosen_repo(cx).unwrap_or(NO_REPO).to_string(),
            "column" => self.columns.get(self.column.read(cx).selected()).cloned().unwrap_or_default(),
            _ => String::new(),
        }
    }

    #[cfg(test)]
    pub fn set_spec(&mut self, spec: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.spec.update(cx, |input, cx| input.set_value(spec.to_string(), window, cx));
    }

    #[cfg(test)]
    pub fn set_branch(&mut self, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.branch.update(cx, |input, cx| input.set_value(branch.to_string(), window, cx));
    }

    /// Adds the clones this machine knows to the repos offered, once they are read; the repo
    /// chosen stays chosen.
    pub fn add_clones(&mut self, clones: &[String], cx: &mut Context<Self>) {
        let current = self.chosen_repo(cx).map(String::from);
        let vault = self.model.read(cx).vault();
        let (repos, _) = repo_choices(vault, &self.board, clones);
        let chosen = current.and_then(|current| repos.iter().position(|r| *r == current)).map_or(0, |i| i + 1);
        self.repo.update(cx, |select, cx| select.set_options(repo_options(&repos), chosen, cx));
        self.repos = repos;
    }

    /// Says something in the sheet's footer, where what went wrong is said.
    pub fn say(&mut self, what: String, cx: &mut Context<Self>) {
        self.error = Some(what.into());
        cx.notify();
    }

    /// The repo chosen, if any.
    fn chosen_repo(&self, cx: &App) -> Option<&str> {
        let selected = self.repo.read(cx).selected();
        selected.checked_sub(1).and_then(|i| self.repos.get(i)).map(String::as_str)
    }

    /// The branch follows the title, `task/<the id it would get>`, until you edit it.
    fn follow_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.branch_edited {
            return;
        }
        let title = self.title.read(cx).value();
        let branch = match title.trim() {
            "" => String::new(),
            // The vault in memory, no disk: this runs per keystroke.
            title => format!("task/{}", TaskId::suggest(title, |id| self.model.read(cx).vault().is_taken(id))),
        };
        self.followed = branch.clone();
        self.branch.update(cx, |input, cx| input.set_value(branch, window, cx));
    }

    /// Makes the task: checked against the vault here, written off the UI thread, then on the
    /// board at once; its space opens if `open`. What cannot be made is said in the sheet.
    pub fn create(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.creating {
            return;
        }
        match self.check(cx) {
            Ok(ready) => {
                self.creating = true;
                self.error = None;
                let board = self.board.clone();
                let write = cx.background_executor().spawn({
                    let ready = ready.clone();
                    async move { ops::write_task(&ready) }
                });
                cx.spawn_in(window, async move |this, cx| {
                    let written = write.await;
                    let _ = this.update(cx, |sheet, cx| {
                        sheet.creating = false;
                        match written {
                            Ok(()) => {
                                let path = task_path(&board, &ready.id);
                                sheet.model.update(cx, |model, cx| model.created(path, ready.contents, cx));
                                cx.emit(SheetEvent::Created { task: ready.id, open });
                            }
                            Err(why) => sheet.error = Some(why.to_string().into()),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err((why, field)) => {
                self.error = Some(why.into());
                if let Some(field) = field {
                    window.focus(&field, cx);
                }
            }
        }
        cx.notify();
    }

    /// The task as the fields say, checked against the vault; or why not, and the field to fix.
    fn check(&self, cx: &App) -> Result<ops::Ready, (String, Option<FocusHandle>)> {
        let title = self.title.read(cx).value();
        let title = title.trim();
        if title.is_empty() {
            return Err(("a task needs a title".into(), Some(self.title.read(cx).focus_handle(cx))));
        }
        let branch = self.branch.read(cx).value();
        let Some(id) = branch.trim().strip_prefix("task/") else {
            let why = "the branch is task/<id>: the id names the task, its file and its folder";
            return Err((why.into(), Some(self.branch.read(cx).focus_handle(cx))));
        };
        let column = self.columns.get(self.column.read(cx).selected()).map(String::as_str);
        let repos: Vec<&str> = self.chosen_repo(cx).into_iter().collect();
        let spec = self.spec.read(cx).value();
        // Today as the system says; until it answers, the UTC date.
        let created = self.today.clone().unwrap_or_else(date::utc_today);
        let new = NewTask {
            board: &self.board,
            title,
            status: column,
            id: Some(id),
            spec: &spec,
            created: &created,
            repos: &repos,
        };
        let model = self.model.read(cx);
        ops::check_task(model.root(), model.vault(), &new)
            .map_err(|e| (e.to_string(), Some(self.branch.read(cx).focus_handle(cx))))
    }
}

fn options(names: &[String]) -> Vec<SharedString> {
    names.iter().map(|name| SharedString::from(name.clone())).collect()
}

fn repo_options(repos: &[String]) -> Vec<SharedString> {
    std::iter::once(SharedString::from(NO_REPO)).chain(options(repos)).collect()
}

impl Focusable for NewTaskSheet {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.title.read(cx).focus_handle(cx)
    }
}

impl Render for NewTaskSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = layout::SHEET_WIDTH.min(f32::from(viewport.width) - 2.0 * layout::SHEET_MARGIN).max(0.0);
        let focused = |handle: FocusHandle| handle.is_focused(window);
        let title_focused = focused(self.title.read(cx).focus_handle(cx));
        let branch_focused = focused(self.branch.read(cx).focus_handle(cx));
        let spec_focused = focused(self.spec.read(cx).focus_handle(cx));
        let half = || div().flex_1().min_w_0();
        let header = div()
            .h(px(layout::SHEET_HEADER_HEIGHT))
            .px(px(layout::SHEET_PAD))
            .flex()
            .items_center()
            .gap(px(layout::SHEET_HEADER_GAP))
            .border_b(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .child(format!("new task in {}", self.board))
            .child(div().ml_auto().child(keymap::shown(Command::Cancel)));
        let body = div()
            .p(px(layout::SHEET_PAD))
            .flex()
            .flex_col()
            .gap(px(layout::SHEET_GAP))
            .child(form::field(
                "title",
                form::field_box(title_focused).child(div().flex_1().child(Input::new(&self.title))),
            ))
            .child(
                div()
                    .flex()
                    .gap(px(layout::SHEET_GAP))
                    .child(half().child(form::field("column", self.column.clone())))
                    .child(half().child(form::field("repo", self.repo.clone()))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(layout::SHEET_GAP))
                    .child(half().child(form::field(
                        "branch",
                        form::field_box(branch_focused).child(div().flex_1().child(Input::new(&self.branch))),
                    )))
                    // Where "start an agent" goes, with agents (M3.3).
                    .child(half()),
            )
            .child(form::field("spec", form::textarea_box(spec_focused).child(Textarea::new(&self.spec))));
        let footer = div()
            .py(px(layout::SHEET_FOOTER_PAD.0))
            .px(px(layout::SHEET_FOOTER_PAD.1))
            .flex()
            .items_center()
            .gap(px(layout::SHEET_GAP))
            .border_t(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .when_some(self.error.clone(), |footer, error| {
                footer.child(
                    div()
                        .debug_selector(|| "new-task-error".into())
                        .flex_1()
                        .min_w_0()
                        .text_size(px(text::META))
                        .text_color(colour::FAILED)
                        .child(error),
                )
            })
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .gap(px(space::S8))
                    .child(
                        form::text_button("create", "Create")
                            .on_click(cx.listener(|sheet, _, window, cx| sheet.create(false, window, cx))),
                    )
                    .child(
                        form::solid_button("create-and-open", "Create and open", Some(keymap::shown(Command::Confirm)))
                            .on_click(cx.listener(|sheet, _, window, cx| sheet.create(true, window, cx))),
                    ),
            );
        let (shadow_y, shadow_blur, shadow_strength) = layout::SHEET_SHADOW;
        let sheet = div()
            .id("new-task-sheet")
            .debug_selector(|| "new-task-sheet".into())
            .key_context(crate::keymap::Scope::Form.context().unwrap_or_default())
            .on_action(cx.listener(|sheet, _: &Confirm, window, cx| sheet.create(true, window, cx)))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(SheetEvent::Close)))
            .on_action(cx.listener(|_, _: &NextField, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PreviousField, window, cx| window.focus_prev(cx)))
            .absolute()
            .top(px(layout::SHEET_TOP))
            .left(px(((f32::from(viewport.width) - width) / 2.0).max(0.0)))
            .w(px(width))
            .bg(colour::SHEET)
            .border(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .rounded(px(layout::SHEET_RADIUS))
            .shadow(vec![BoxShadow {
                color: Hsla::black().opacity(shadow_strength),
                offset: point(px(0.0), px(shadow_y)),
                blur_radius: px(shadow_blur),
                spread_radius: px(0.0),
                inset: false,
            }])
            .text_color(colour::TEXT)
            .text_size(px(text::BODY))
            .line_height(relative(text::LINE_HEIGHT))
            .child(header)
            .child(body)
            .child(footer);
        // The backdrop takes the pointer: nothing under the sheet reacts while it is open.
        div()
            .id("new-task-backdrop")
            .debug_selector(|| "new-task-backdrop".into())
            .w(viewport.width)
            .h(viewport.height)
            .bg(colour::BACKDROP)
            .occlude()
            .child(sheet)
    }
}

/// The repos the sheet offers, by name (`github.com/org/api`): those the vault's tasks work in and
/// the clones this machine knows, each once, in order. The one chosen at first is the repo of the
/// board's most recently changed task that names one: new work tends to follow the last.
pub fn repo_choices(vault: &Vault, board: &str, clones: &[String]) -> (Vec<String>, Option<usize>) {
    // A vault names a few repos many times over: each spelling is normalized once, so opening the
    // sheet on ten thousand tasks walks them without allocating per task.
    let mut names: HashMap<&str, Option<String>> = HashMap::new();
    for task in vault.boards().flat_map(|board| board.tasks()) {
        for raw in &task.repos {
            names.entry(raw.as_str()).or_insert_with(|| task_folder::normalize(raw));
        }
    }
    let first_named = |task: &TaskSummary| task.repos.iter().find_map(|raw| names.get(raw.as_str())?.as_deref());
    let last = vault
        .board(board)
        .and_then(|board| board.tasks().filter(|task| first_named(task).is_some()).max_by_key(|task| task.modified))
        .and_then(first_named)
        .map(String::from);
    let mut choices: BTreeSet<String> = clones.iter().cloned().collect();
    choices.extend(names.into_values().flatten());
    let choices: Vec<String> = choices.into_iter().collect();
    let chosen = last.and_then(|last| choices.iter().position(|choice| *choice == last));
    (choices, chosen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use atelier_core::vault::Change;
    use std::time::{Duration, SystemTime};

    #[test]
    fn the_repos_offered_are_the_vault_s_and_this_machine_s_and_the_last_used_is_chosen() {
        let mut vault = Vault::from_raw([
            ("boards/b/board.yml", "columns: [todo, done]\n"),
            ("boards/c/x.md", "---\nstatus: todo\nrepos: [github.com/org/zed]\n---\n# X\n"),
        ]);
        let mut write = |path: &str, contents: &str, secs| {
            let modified = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
            vault.apply(Change::Written { path: path.into(), contents: contents.into(), modified });
        };
        write("boards/b/old.md", "---\nstatus: todo\nrepos: [git@github.com:org/web.git]\n---\n# Old\n", 1);
        write("boards/b/new.md", "---\nstatus: todo\nrepos: [https://github.com/org/api]\n---\n# New\n", 2);
        write("boards/b/none.md", "---\nstatus: todo\n---\n# None\n", 3);
        let clones = ["github.com/org/api".to_string(), "github.com/me/notes".to_string()];
        let (choices, chosen) = repo_choices(&vault, "b", &clones);
        assert_eq!(choices, ["github.com/me/notes", "github.com/org/api", "github.com/org/web", "github.com/org/zed"]);
        assert_eq!(chosen, Some(1), "the newest task naming a repo");
        assert_eq!(repo_choices(&vault, "c", &[]).1, Some(2));
        assert_eq!(repo_choices(&Vault::default(), "b", &[]), (Vec::new(), None));
    }
}
