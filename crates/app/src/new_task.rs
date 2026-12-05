//! The new task sheet (decisions.md §6 New task, `mockups/atelier-new-task.html`): over the board,
//! "new task in <board>": its title, column, repo, branch, the agent to start and the spec. The
//! branch is `task/<id>` (§3): it follows the title until you edit it, and editing it sets the id.
//! Create, or Create and open (⌘↵) into its space, the agent chosen started there on the file.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use atelier_core::agents::Harness;
use atelier_core::date;
use atelier_core::ops::{self, NewTask};
use atelier_core::task::TaskId;
use atelier_core::task_folder;
use atelier_core::vault::{TaskSummary, Vault, task_path};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_base::input::{Input, InputEvent, InputState, Textarea, TextareaState};

use crate::form::{self, Cancel, Confirm, NextField, PreviousField, Select, SelectAction};
use crate::keymap::{self, Command};
use crate::theme::{colour, layout, space, text};
use crate::vault_model::VaultModel;

/// The repo choice that adds none.
const NO_REPO: &str = "no repo";
/// The agent choice that starts none.
const NO_AGENT: &str = "no agent";
/// What the repo picker offers below its repos: one on this Mac, or one named by its address.
const A_FOLDER: &str = "A folder on this Mac\u{2026}";
const BY_ADDRESS: &str = "By its address\u{2026}";

/// What the sheet asks of the workspace.
pub enum SheetEvent {
    Close,
    /// The task was made: its space opens if `open`, `agent` started in it.
    Created {
        task: TaskId,
        open: bool,
        agent: Option<Harness>,
    },
}

pub struct NewTaskSheet {
    model: Entity<VaultModel>,
    board: String,
    columns: Vec<String>,
    /// The repos offered after "no repo", by name.
    repos: Vec<String>,
    /// This Mac's clones (`repos.json`): a folder chosen here is linked in it.
    clones_file: PathBuf,
    /// The repo's address being typed, in the picker's place.
    address: Option<(Entity<InputState>, Subscription)>,
    title: Entity<InputState>,
    column: Entity<Select>,
    repo: Entity<Select>,
    branch: Entity<InputState>,
    /// The agents offered after "no agent": those your terminal finds.
    agents: Vec<Harness>,
    agent: Entity<Select>,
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
        clones_file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NewTaskSheet {
        let vault = model.read(cx).vault();
        let columns = vault.board(&board).map(|board| board.config().columns.clone()).unwrap_or_default();
        let chosen = column.and_then(|column| columns.iter().position(|c| *c == column)).unwrap_or(0);
        let (repos, repo_chosen) = repo_choices(vault, &board, clones);
        let column = cx.new(|cx| Select::new("column", options(&columns), chosen, cx));
        let repo = cx.new(|cx| {
            Select::new("repo", repo_options(&repos), repo_chosen.map_or(0, |i| i + 1), cx)
                .with_actions(vec![A_FOLDER.into(), BY_ADDRESS.into()])
        });
        let title = cx.new(|cx| form::input(InputState::new(window, cx)));
        let branch = cx.new(|cx| form::input(InputState::new(window, cx)));
        // The first agent this Mac has, chosen; those it has once your terminal says.
        let agents = crate::installed::offered(installed(cx).as_deref());
        let agent = cx.new(|cx| Select::new("agent", agent_options(&agents), usize::from(!agents.is_empty()), cx));
        if let Some(asking) = crate::installed::ask_installed(cx) {
            cx.spawn(async move |this, cx| {
                asking.await;
                let _ = this.update(cx, |sheet, cx| sheet.offer_agents(cx));
            })
            .detach();
        }
        let spec = cx.new(|cx| {
            form::textarea(
                TextareaState::new(window, cx)
                    .rows(layout::TEXTAREA_ROWS)
                    .placeholder("What done looks like. Markdown."),
            )
        });
        let subscriptions = vec![
            cx.subscribe_in(&repo, window, |sheet, _, action: &SelectAction, window, cx| match action.0 {
                0 => sheet.choose_folder(window, cx),
                _ => sheet.type_address(window, cx),
            }),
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
            clones_file,
            address: None,
            title,
            column,
            repo,
            branch,
            agents,
            agent,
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
            "agent" => self.chosen_agent(cx).map_or(NO_AGENT, Harness::title).to_string(),
            "spec-where" => self.spec_where(cx),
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

    /// A folder on this Mac…: the folder chooser, then the repo its origin names, linked as this
    /// Mac's clone (git, off the UI thread) and chosen. One that is no repo is said.
    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
        let asked = cx.prompt_for_paths(options);
        let clones_file = self.clones_file.clone();
        cx.spawn_in(window, async move |this, cx| {
            // Cancelled: the choice stays as it was.
            let Ok(Ok(Some(paths))) = asked.await else { return };
            let Some(folder) = paths.into_iter().next() else { return };
            let linking = cx.background_spawn(async move { task_folder::link_folder(&clones_file, &folder) });
            let linked = linking.await;
            let _ = this.update(cx, |sheet, cx| match linked {
                Ok(repo) => sheet.offer(repo, cx),
                Err(why) => sheet.say(why, cx),
            });
        })
        .detach();
    }

    /// By its address…: the picker becomes a field to type it in. Return takes it, Escape goes back.
    fn type_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| form::input(InputState::new(window, cx).placeholder("github.com/org/repo")));
        let typed = cx.subscribe_in(&field, window, |sheet, field, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let typed = field.read(cx).value().trim().to_string();
                sheet.take_address(typed, window, cx);
            }
        });
        window.focus(&field.read(cx).focus_handle(cx), cx);
        self.address = Some((field, typed));
        cx.notify();
    }

    /// An address typed: the repo it names, chosen, the picker back; one that is no address, said.
    fn take_address(&mut self, typed: String, window: &mut Window, cx: &mut Context<Self>) {
        match task_folder::normalize(&typed) {
            Some(repo) => {
                self.leave_address(window, cx);
                self.offer(repo, cx);
            }
            None => self.say(format!("`{typed}` is not a repo's address, like github.com/org/repo"), cx),
        }
    }

    /// Back to the picker, its choice as it was.
    fn leave_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.address.take().is_some() {
            window.focus(&self.repo.focus_handle(cx), cx);
            cx.notify();
        }
    }

    /// `repo` offered, and chosen; what was said goes.
    fn offer(&mut self, repo: String, cx: &mut Context<Self>) {
        if !self.repos.contains(&repo) {
            self.repos.push(repo.clone());
            self.repos.sort();
        }
        let chosen = self.repos.iter().position(|known| *known == repo).map_or(0, |at| at + 1);
        self.repo.update(cx, |select, cx| select.set_options(repo_options(&self.repos), chosen, cx));
        self.error = None;
        cx.notify();
    }

    /// Says something in the sheet's footer, where what went wrong is said.
    pub fn say(&mut self, what: String, cx: &mut Context<Self>) {
        self.error = Some(what.into());
        cx.notify();
    }

    /// The agents your terminal finds, once it says: offered in their place, the one chosen kept
    /// if it is there, else the first.
    fn offer_agents(&mut self, cx: &mut Context<Self>) {
        let current = self.chosen_agent(cx);
        let agents = crate::installed::offered(installed(cx).as_deref());
        let chosen = agent_kept(&agents, current);
        self.agent.update(cx, |select, cx| select.set_options(agent_options(&agents), chosen, cx));
        self.agents = agents;
    }

    /// The agent chosen, if any.
    fn chosen_agent(&self, cx: &App) -> Option<Harness> {
        self.agent.read(cx).selected().checked_sub(1).and_then(|at| self.agents.get(at)).copied()
    }

    /// Where the spec goes, after its label: ` · goes under ## Spec in undo-moves.md`.
    fn spec_where(&self, cx: &App) -> String {
        let branch = self.branch.read(cx).value();
        match branch.trim().strip_prefix("task/").filter(|id| !id.is_empty()) {
            Some(id) => format!(" \u{b7} goes under ## Spec in {id}.md"),
            None => " \u{b7} goes under ## Spec".into(),
        }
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
                                let agent = sheet.chosen_agent(cx);
                                cx.emit(SheetEvent::Created { task: ready.id, open, agent });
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

/// The picker's choice once `agents` are offered in place of those before, `chosen` before
/// (`None`: no agent): kept if still offered, "no agent" kept, else the first agent.
fn agent_kept(agents: &[Harness], chosen: Option<Harness>) -> usize {
    match chosen {
        None => 0,
        Some(chosen) => match agents.iter().position(|agent| *agent == chosen) {
            Some(at) => at + 1,
            None => usize::from(!agents.is_empty()),
        },
    }
}

fn agent_options(agents: &[Harness]) -> Vec<SharedString> {
    let titles = agents.iter().map(|agent| SharedString::from(agent.title()));
    std::iter::once(SharedString::from(NO_AGENT)).chain(titles).collect()
}

/// The agents your terminal finds, once it has said.
fn installed(cx: &App) -> Option<Vec<(Harness, bool)>> {
    cx.try_global::<crate::installed::Installed>().and_then(|installed| installed.0.clone())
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
            // Escape closes it too.
            .child(
                crate::chrome::icon_button_sized(
                    "new-task-close".into(),
                    "new-task-close".into(),
                    "icons/close.svg",
                    layout::SHEET_CLOSE_ICON,
                )
                .ml_auto()
                .mr(px(layout::SHEET_CLOSE_MARGIN))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SheetEvent::Close))),
            );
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
                    .child(
                        half().child(match &self.address {
                            // Escape here leaves the address, not the sheet.
                            Some((field, _)) => form::field(
                                "repo",
                                div()
                                    .debug_selector(|| "repo-address".into())
                                    .on_action(
                                        cx.listener(|sheet, _: &Cancel, window, cx| sheet.leave_address(window, cx)),
                                    )
                                    .child(form::field_box(true).child(div().flex_1().child(Input::new(field)))),
                            ),
                            None => form::field("repo", self.repo.clone()),
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(layout::SHEET_GAP))
                    .child(half().child(form::field(
                        "branch",
                        form::field_box(branch_focused).child(div().flex_1().child(Input::new(&self.branch))),
                    )))
                    .child(half().child(form::field("start an agent", self.agent.clone()))),
            )
            .child(form::field_with_hint(
                "spec",
                self.spec_where(cx),
                "new-task-spec-where",
                form::textarea_box(spec_focused).child(Textarea::new(&self.spec)),
            ));
        // What the agent is told, while one is chosen and nothing went wrong.
        let agent_said = (self.error.is_none() && self.chosen_agent(cx).is_some()).then(|| {
            div()
                .debug_selector(|| "new-task-agent-said".into())
                .flex_1()
                .min_w_0()
                .text_size(px(text::META))
                .text_color(colour::TEXT_SECONDARY)
                .child("The agent gets the file path and writes ## Implementation when it\u{2019}s done.")
        });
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
            .children(agent_said)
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
        let sheet = form::sheet()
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
            .child(header)
            .child(body)
            .child(footer);
        form::backdrop("new-task-backdrop", viewport).child(sheet)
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
    fn the_agent_chosen_stays_chosen_when_this_mac_s_agents_are_known() {
        let (claude, pi, codex) = (Harness::Claude, Harness::Pi, Harness::Codex);
        assert_eq!(agent_kept(&[pi, codex], Some(codex)), 2, "still offered: kept");
        assert_eq!(agent_kept(&[pi, codex], Some(claude)), 1, "gone: the first agent");
        assert_eq!(agent_kept(&[pi, codex], None), 0, "no agent: kept");
        assert_eq!(agent_kept(&[], Some(claude)), 0, "none on this Mac: no agent");
    }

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
