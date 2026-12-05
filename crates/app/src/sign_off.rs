//! Sign-off (decisions.md §9, `atelier-sign-off`, `atelier-sign-off-failed`,
//! `docs/plans/sign-off.md`): what a task in review did, and signing it. Its hooks run first, in
//! order, on a thread of their own, the task still in review; all passing, `## Commands` and the
//! status are written in one edit of the file. A hook that fails writes nothing and says why.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use atelier_core::changes::{self, Changes};
use atelier_core::distil::{self, Line};
use atelier_core::hooks::{self, Outcome, Ran, Runner, Step};
use atelier_core::signoff::{self, HookState};
use atelier_core::task::Task;
use atelier_terminal::wakeup::Wakeup;
use gpui::{
    AnyElement, App, Context, Div, EventEmitter, FocusHandle, Focusable, HighlightStyle, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, StyledText, Task as Job,
    Window, actions, div, prelude::FluentBuilder, px, relative,
};

use crate::dot::{DotState, dot};
use crate::form;
use crate::keymap::{self, Command};
use crate::theme::{colour, layout, motion, text};

actions!(sign_off, [SignOffMain, SendBack]);

/// What signing off needs, read off the UI thread when the screen opens.
#[derive(Clone, Debug, Default)]
pub struct Loaded {
    pub summary: Option<String>,
    pub decisions: Vec<String>,
    pub commands: Vec<Line>,
    /// `48 commands · 2 agents · 1h 12m`.
    pub counts: String,
    /// Each repo's changes, by its name when the task has several.
    pub changes: Vec<(Option<String>, Result<Changes, String>)>,
    /// The last column's hooks, planned where the task works, and how they run.
    pub steps: Vec<Step>,
    pub runner: Option<Runner>,
    /// Where they come from, for their section's label: `board.yml`, or your defaults.
    pub hooks_from: &'static str,
    /// Why the hooks could not be read, if they could not: said, and nothing runs.
    pub trouble: Option<String>,
}

/// What the screen is doing.
#[derive(Clone, Debug, PartialEq)]
enum Phase {
    Ready,
    /// A hook runs: which, since when.
    Running(usize, Instant),
    /// A hook stopped the sign-off: which, and when.
    Stopped(usize, SystemTime),
    Writing,
}

/// What was chosen: signed (the file written), or sent back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignOffEvent {
    Signed,
    SendBack,
    /// Its changes asked for: one file (by the path the changes view shows it by), or all.
    Changes(Option<String>),
}

impl EventEmitter<SignOffEvent> for SignOffView {}

pub struct SignOffView {
    /// The task's file, written once signed; its name for the screen.
    file: PathBuf,
    /// The board's last column, where signing moves it.
    done: String,
    /// The agent that finished it (by its harness), and when.
    finished: Option<(Option<String>, SystemTime)>,
    loaded: Option<Loaded>,
    hooks: Vec<HookState>,
    /// The output's tail of the hook that stopped it.
    tail: Option<String>,
    phase: Phase,
    trouble: Option<String>,
    /// The changed file ↵ opens the diff of, counted across repos.
    selected_file: usize,
    focus: FocusHandle,
    _load: Option<Job<()>>,
    _run: Option<Job<()>>,
    _tick: Option<Job<()>>,
}

impl SignOffView {
    /// The screen of the task whose file is `file`, to be moved to `done` when signed; `load`
    /// reads the rest off the UI thread.
    pub fn new(
        file: PathBuf,
        done: String,
        finished: Option<(Option<String>, SystemTime)>,
        load: impl FnOnce() -> Loaded + Send + 'static,
        cx: &mut Context<Self>,
    ) -> SignOffView {
        let loading = cx.background_executor().spawn(async move { load() });
        let job = cx.spawn(async move |this, cx| {
            let loaded = loading.await;
            let _ = this.update(cx, |view, cx| view.show(loaded, cx));
        });
        SignOffView {
            file,
            done,
            finished,
            loaded: None,
            hooks: Vec::new(),
            tail: None,
            phase: Phase::Ready,
            selected_file: 0,
            trouble: None,
            focus: cx.focus_handle(),
            _load: Some(job),
            _run: None,
            _tick: None,
        }
    }

    fn show(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        self.hooks = vec![HookState::Planned; loaded.steps.len()];
        self.loaded = Some(loaded);
        cx.notify();
    }

    /// Whether what it needs is read.
    #[cfg(test)]
    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    /// Each hook's row, as it says itself: its label, and what it says at its right.
    #[cfg(test)]
    pub fn hook_rows(&self) -> Vec<(String, String)> {
        let Some(loaded) = &self.loaded else { return Vec::new() };
        let several = several_repos(&loaded.steps);
        loaded
            .steps
            .iter()
            .zip(&self.hooks)
            .enumerate()
            .map(|(at, (step, state))| {
                let words = match state {
                    HookState::Planned => (at + 1).to_string(),
                    state => signoff::hook_words(state),
                };
                (signoff::hook_label(step, several), words)
            })
            .collect()
    }

    /// The tail of the hook that stopped it.
    #[cfg(test)]
    pub fn tail(&self) -> Option<&str> {
        self.tail.as_deref()
    }

    /// ⌘↵: signs off, or, once a hook stopped it, sends back.
    fn main_action(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Ready => self.run_hooks(0, cx),
            Phase::Stopped(..) => cx.emit(SignOffEvent::SendBack),
            Phase::Running(..) | Phase::Writing => {}
        }
    }

    /// Runs the hooks from `from` on, in order, on a thread of their own, each row following as
    /// it goes; all passing, the task is signed.
    fn run_hooks(&mut self, from: usize, cx: &mut Context<Self>) {
        let Some(loaded) = &self.loaded else { return };
        if loaded.trouble.is_some() {
            return;
        }
        let steps: Vec<Step> = loaded.steps[from..].to_vec();
        let Some(runner) = loaded.runner.clone().filter(|_| !steps.is_empty()) else {
            return self.sign(cx);
        };
        for state in &mut self.hooks[from..] {
            *state = HookState::Planned;
        }
        (self.tail, self.trouble) = (None, None);
        self.phase = Phase::Running(from, Instant::now());
        let (told, wakeup) = (Arc::new(Mutex::new(Vec::<Ran>::new())), Wakeup::new());
        let running = crate::own_thread::spawn("atelier-sign-off", {
            let (told, wakeup) = (told.clone(), wakeup.clone());
            move || {
                let ran = hooks::run_all(steps, &runner, |ran| {
                    told.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(ran.clone());
                    wakeup.signal();
                });
                wakeup.close();
                ran
            }
        });
        self._run = Some(cx.spawn(async move |this, cx| {
            // Each hook's end as it comes, then how they all went.
            while wakeup.wait().await {
                let ended: Vec<Ran> =
                    std::mem::take(&mut *told.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
                let _ = this.update(cx, |view, cx| view.ended(ended, cx));
            }
            let ran = running.await;
            let _ = this.update(cx, |view, cx| view.ran(from, ran, cx));
        }));
        self.tick(cx);
        cx.notify();
    }

    /// Hooks that ended: their rows say how, and the next one runs from now.
    fn ended(&mut self, ended: Vec<Ran>, cx: &mut Context<Self>) {
        let Phase::Running(at, _) = self.phase else { return };
        let mut next = at;
        for ran in ended {
            if let Some(state) = self.hooks.get_mut(next) {
                *state = HookState::Ran(ran.outcome.clone(), ran.duration);
            }
            if !matches!(ran.outcome, Outcome::Ok | Outcome::NotRun) {
                self.tail = Some(ran.tail.clone());
            }
            next += 1;
        }
        self.phase = Phase::Running(next, Instant::now());
        cx.notify();
    }

    /// All hooks ran (or one stopped them): signed, or stopped where it failed.
    fn ran(&mut self, from: usize, ran: Option<Vec<Ran>>, cx: &mut Context<Self>) {
        self._tick = None;
        let Some(ran) = ran else {
            self.phase = Phase::Ready;
            self.trouble = Some("the hooks stopped short: Atelier has a bug".into());
            return cx.notify();
        };
        for (at, ran) in ran.iter().enumerate() {
            if let Some(state) = self.hooks.get_mut(from + at) {
                *state = HookState::Ran(ran.outcome.clone(), ran.duration);
            }
        }
        match signoff::stopped_at(&self.hooks) {
            Some(at) => {
                self.tail = ran.get(at - from).map(|ran| ran.tail.clone()).or(self.tail.take());
                self.phase = Phase::Stopped(at, SystemTime::now());
                cx.notify();
                // Said away from the window, if you went elsewhere while its hooks ran.
                crate::notifications::soon(cx);
            }
            None => self.sign(cx),
        }
    }

    /// While a hook runs, its row's time is drawn again each second.
    fn tick(&mut self, cx: &mut Context<Self>) {
        self._tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(motion::RUN_TICK).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        }));
    }

    /// Writes `## Commands` and the status in one edit of the file, off the UI thread.
    fn sign(&mut self, cx: &mut Context<Self>) {
        let Some(loaded) = &self.loaded else { return };
        let section = distil::section(&loaded.commands);
        let (file, done) = (self.file.clone(), self.done.clone());
        self.phase = Phase::Writing;
        let writing = cx
            .background_executor()
            .spawn(async move { Task::edit_file(&file, |task| signoff::sign(task, &section, &done)).map(|_| ()) });
        self._run = Some(cx.spawn(async move |this, cx| {
            let written = writing.await;
            let _ = this.update(cx, |view, cx| match written {
                Ok(()) => cx.emit(SignOffEvent::Signed),
                Err(e) => {
                    view.phase = Phase::Ready;
                    view.trouble = Some(format!("not signed: {} could not be written: {e}", view.file_name()));
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// The hook that stopped the sign-off, as its row names it, and how it went.
    fn stop(&self, loaded: &Loaded, at: usize) -> (String, Outcome) {
        let label = signoff::hook_label(&loaded.steps[at], several_repos(&loaded.steps));
        let outcome = match &self.hooks[at] {
            HookState::Ran(outcome, _) => outcome.clone(),
            _ => Outcome::Failed(None),
        };
        (label, outcome)
    }

    /// Whether a hook stopped the sign-off: what stopped it (`cargo test failed`), and when. Said
    /// away from the window (§7).
    pub fn stopped(&self) -> Option<(String, SystemTime)> {
        let (Phase::Stopped(at, since), Some(loaded)) = (&self.phase, &self.loaded) else { return None };
        let (label, outcome) = self.stop(loaded, *at);
        Some((signoff::stopped_words(&label, &outcome), *since))
    }

    /// What the task changed, for the commands on its sign-off: its counts in all, and each file
    /// as the changes view shows it, by name, with its counts. Nothing until read, or with none.
    pub fn task_changes(&self) -> Option<crate::palette::TaskChanges> {
        let loaded = self.loaded.as_ref()?;
        let (mut added, mut removed, mut files) = (0, 0, Vec::new());
        for (repo, changes) in &loaded.changes {
            let Ok(changes) = changes else { continue };
            let (a, r) = changes.totals();
            (added, removed) = (added + a, removed + r);
            for file in &changes.files {
                let (_, name) = signoff::file_parts(&file.path);
                files.push((shown_path(repo.as_deref(), &file.path), name.to_string(), signoff::file_words(file)));
            }
        }
        (!files.is_empty())
            .then(|| crate::palette::TaskChanges { counts: changes::counts_words(Some(added), Some(removed)), files })
    }

    /// ↑ / ↓ select a changed file, ↵ opens its diff.
    fn key_down(&mut self, event: &gpui::KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.number_of_modifiers() > 0 {
            return;
        }
        let paths = self.loaded.as_ref().map(changed_paths).unwrap_or_default();
        match event.keystroke.key.as_str() {
            "up" => self.selected_file = self.selected_file.saturating_sub(1),
            "down" => self.selected_file = (self.selected_file + 1).min(paths.len().saturating_sub(1)),
            "enter" => match paths.get(self.selected_file) {
                Some(path) => cx.emit(SignOffEvent::Changes(Some(path.clone()))),
                None => return,
            },
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn file_name(&self) -> String {
        self.file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn header(&self, cx: &App) -> Div {
        let row = div().flex().items_center().gap(px(layout::SIGN_OFF_HEADER_GAP));
        let quiet = |words: String| div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child(words);
        match (&self.phase, &self.loaded) {
            (Phase::Stopped(at, _), Some(loaded)) => {
                let (label, outcome) = self.stop(loaded, *at);
                // `Sign-off stopped: cargo test failed`, how it failed in coral.
                let said = format!("Sign-off stopped: {}", signoff::stopped_words(&label, &outcome));
                let how = "Sign-off stopped: ".len() + label.len()..said.len();
                row.debug_selector(|| "sign-off-stopped".into())
                    .child(div().flex_none().size(px(layout::DOT)).rounded_full().bg(colour::FAILED))
                    .child(StyledText::new(said).with_highlights([(how, coral())]))
                    .child(quiet("still in review \u{b7} nothing was pushed".into()))
            }
            _ => {
                let finished = self.finished.as_ref().map(|(harness, at)| {
                    (harness.as_deref(), SystemTime::now().duration_since(*at).unwrap_or_default())
                });
                let words =
                    signoff::ready_words(finished.and_then(|(harness, _)| harness), finished.map(|(_, ago)| ago));
                row.debug_selector(|| "sign-off-ready".into())
                    .child(dot(DotState::Waiting, "sign-off-dot", cx.reduce_motion()))
                    .child("Ready to sign off")
                    .child(quiet(words))
            }
        }
    }

    fn left(&self, loaded: &Loaded) -> Div {
        let summary = match &loaded.summary {
            Some(summary) => div().max_w(px(layout::SIGN_OFF_SUMMARY_WIDTH)).child(summary.clone()),
            None => div().text_color(colour::TEXT_SECONDARY).child("no summary: it came to review without one"),
        };
        let decisions = (!loaded.decisions.is_empty()).then(|| {
            section("decisions").child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(layout::ROW_GAP))
                    .children(loaded.decisions.iter().map(|decision| div().child(decision.clone()))),
            )
        });
        let commands = loaded.commands.iter().map(|line| {
            let failed = line.exit.is_some_and(|exit| exit != 0);
            let says = if failed { colour::FAILED } else { colour::TEXT_SECONDARY };
            kv_said(line.command.clone(), distil::outcome(line), says)
        });
        column()
            .debug_selector(|| "sign-off-left".into())
            .child(section("summary").child(summary))
            .children(decisions)
            .child(section("checks").children(commands).child(kv_quiet(loaded.counts.clone(), String::new())))
    }

    fn right(&self, loaded: &Loaded, cx: &mut Context<Self>) -> Div {
        let mut counted = 0;
        let changes = loaded.changes.iter().map(|(repo, changes)| {
            let named = repo.as_ref().map(|repo| format!(" \u{b7} {repo}")).unwrap_or_default();
            match changes {
                Ok(changes) => {
                    let commits = atelier_core::words::count(changes.commits, "commit");
                    let label = format!("changes{named} \u{b7} {} \u{b7} {commits}", changes.branch);
                    // Its folder quiet, its name plain (`atelier-sign-off`); a click, or ↵ on the
                    // selected one, opens its diff.
                    let first = counted;
                    counted += changes.files.len();
                    let files = changes.files.iter().enumerate().map(|(at, file)| {
                        let at = first + at;
                        let (folder, name) = signoff::file_parts(&file.path);
                        let selector = format!("sign-off-file-{at}");
                        let shown = shown_path(repo.as_deref(), &file.path);
                        let selected = at == self.selected_file;
                        div()
                            .id(SharedString::from(selector.clone()))
                            .debug_selector(move || selector)
                            .cursor_pointer()
                            .px(px(layout::MENU_ITEM_PAD.1))
                            .mx(px(-layout::MENU_ITEM_PAD.1))
                            .rounded(px(layout::RADIUS))
                            .when(selected, |row| row.bg(colour::SELECTED))
                            .hover(|row| row.bg(colour::SELECTED))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.selected_file = at;
                                cx.emit(SignOffEvent::Changes(Some(shown.clone())));
                            }))
                            .flex()
                            .gap(px(layout::SIGN_OFF_KV_GAP))
                            .py(px(layout::SIGN_OFF_KV_PAD))
                            .text_size(px(text::META))
                            .child(
                                div().min_w_0().truncate().child(
                                    div()
                                        .flex()
                                        .child(
                                            div()
                                                .text_color(colour::TEXT_SECONDARY)
                                                .child(SharedString::from(folder.to_string())),
                                        )
                                        .child(SharedString::from(name.to_string())),
                                ),
                            )
                            .child(
                                div()
                                    .ml_auto()
                                    .flex_none()
                                    .text_color(colour::TEXT_SECONDARY)
                                    .child(signoff::file_words(file)),
                            )
                            .when(selected, |row| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .text_color(colour::YOU)
                                        .child(keymap::shown(Command::OpenSelected)),
                                )
                            })
                    });
                    let (added, removed) = changes.totals();
                    let count = if changes.files.len() == 1 {
                        "1 file".into()
                    } else {
                        format!("{} files", changes.files.len())
                    };
                    section(label)
                        .children(files)
                        .children(
                            changes.uncommitted.then(|| kv_quiet("uncommitted".into(), "not committed yet".into())),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(layout::SIGN_OFF_KV_GAP))
                                .py(px(layout::SIGN_OFF_KV_PAD))
                                .text_size(px(text::META))
                                .text_color(colour::TEXT_SECONDARY)
                                .child(count)
                                .child(
                                    div()
                                        .ml_auto()
                                        .child(format!("{} \u{b7}", changes::counts_words(Some(added), Some(removed)))),
                                )
                                .child(
                                    div()
                                        .id("sign-off-all-files")
                                        .debug_selector(|| "sign-off-all-files".into())
                                        .text_color(colour::YOU)
                                        .cursor_pointer()
                                        .hover(|link| link.text_color(colour::YOU_HOVER))
                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SignOffEvent::Changes(None))))
                                        .child("all files"),
                                ),
                        )
                }
                Err(why) => {
                    section(format!("changes{named}")).child(kv(why.clone(), String::new()).text_color(colour::FAILED))
                }
            }
        });
        let several = several_repos(&loaded.steps);
        let stopped = match self.phase {
            Phase::Stopped(at, _) => Some(at),
            _ => None,
        };
        let running = match self.phase {
            Phase::Running(at, since) => Some((at, since)),
            _ => None,
        };
        let hooks = loaded.steps.iter().zip(&self.hooks).enumerate().map(|(at, (step, state))| {
            let state = match running {
                Some((now, since)) if now == at => HookState::Running(since.elapsed()),
                _ => state.clone(),
            };
            // Planned, its number is in its title; run, how it went.
            let words = match &state {
                HookState::Planned => String::new(),
                state => signoff::hook_words(state),
            };
            // The one that failed says so in coral; those it stopped are quiet.
            let says = if stopped == Some(at) { colour::FAILED } else { colour::TEXT_SECONDARY };
            let after = stopped.is_some_and(|stopped| at > stopped);
            let (selector, command) = (format!("sign-off-hook-{at}"), format!("sign-off-hook-cmd-{at}"));
            // A named hook (`name` and `cmd` in board.yml) says its command under its name.
            let under = step.name.as_ref().map(|_| {
                div()
                    .debug_selector(move || command)
                    .min_w_0()
                    .truncate()
                    .text_size(px(text::META))
                    .text_color(colour::TEXT_SECONDARY)
                    .child(step.command.clone())
            });
            div()
                .flex()
                .flex_col()
                .child(
                    kv_said(signoff::hook_title(step, at + 1, several), words, says)
                        .debug_selector(move || selector)
                        .when(after, |row| row.text_color(colour::TEXT_SECONDARY)),
                )
                .children(under)
        });
        let none = (loaded.steps.is_empty() && loaded.trouble.is_none())
            .then(|| kv_quiet("no hooks: signing off moves it to done".into(), String::new()));
        let trouble = loaded.trouble.clone().map(|why| kv(why, String::new()).text_color(colour::FAILED));
        let tail = self.tail.as_ref().filter(|_| stopped.is_some()).map(|tail| tail_box(tail));
        column().debug_selector(|| "sign-off-right".into()).children(changes).child(
            section(format!("on sign off \u{b7} from {}", loaded.hooks_from))
                .children(hooks)
                .children(none)
                .children(trouble)
                .children(tail),
        )
    }

    fn actions(&self, cx: &mut Context<Self>) -> Div {
        let row = div().flex().flex_wrap().items_center().gap(px(layout::SIGN_OFF_ACTIONS_GAP));
        let quiet = |words: String| div().text_size(px(text::META)).text_color(colour::TEXT_SECONDARY).child(words);
        let main = keymap::shown(Command::SignOffMain);
        match self.phase {
            Phase::Ready => row
                .child(
                    form::solid_button("sign-off", "Sign off", Some(main))
                        .on_click(cx.listener(|view, _, _, cx| view.main_action(cx))),
                )
                .child(
                    form::text_button("send-back", "Send back")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SignOffEvent::SendBack))),
                )
                // Hooks it could not read (said in their section): it can still be signed, knowingly.
                .when(self.loaded.as_ref().is_some_and(|loaded| loaded.trouble.is_some()), |row| {
                    row.child(
                        form::text_button("sign-off-without-hooks", "Sign off without hooks")
                            .text_color(colour::TEXT_SECONDARY)
                            .on_click(cx.listener(|view, _, _, cx| view.sign(cx))),
                    )
                }),
            Phase::Stopped(at, _) => row
                .child(
                    form::solid_button("send-back", "Send back", Some(main))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SignOffEvent::SendBack))),
                )
                .child(
                    form::text_button("retry-hooks", "Retry hooks")
                        .on_click(cx.listener(move |view, _, _, cx| view.run_hooks(at, cx))),
                )
                .child(
                    form::text_button("sign-off-without-hooks", "Sign off without hooks")
                        .text_color(colour::TEXT_SECONDARY)
                        .on_click(cx.listener(|view, _, _, cx| view.sign(cx))),
                ),
            Phase::Running(..) => row.child(quiet("running the hooks in order".into())),
            Phase::Writing => row.child(quiet(format!("writing {}", self.file_name()))),
        }
    }
}

/// Whether the hooks run in more than one repo: each row then names its repo.
fn several_repos(steps: &[Step]) -> bool {
    let mut repos = steps.iter().filter_map(|step| step.place.repo.as_ref());
    repos.next().is_some_and(|first| repos.any(|repo| repo != first))
}

/// A column of sections.
fn column() -> Div {
    div()
        .flex_grow(1.)
        .flex_basis(px(layout::SIGN_OFF_COLUMN_MIN))
        .min_w(px(layout::SIGN_OFF_COLUMN_MIN))
        .flex()
        .flex_col()
        .gap(px(layout::SIGN_OFF_SECTION_GAP))
}

/// A section: its label over a hairline (the mockups' `.lab`), its rows to add.
/// A changed file's path as the changes view shows it: its repo's name in front among several.
pub fn shown_path(repo: Option<&str>, path: &str) -> String {
    match repo {
        Some(repo) => format!("{}/{path}", repo.rsplit('/').next().unwrap_or(repo)),
        None => path.to_string(),
    }
}

/// Every changed file's shown path, in the screen's order, across repos.
fn changed_paths(loaded: &Loaded) -> Vec<String> {
    let files = loaded.changes.iter().filter_map(|(repo, changes)| Some((repo, changes.as_ref().ok()?)));
    files
        .flat_map(|(repo, changes)| changes.files.iter().map(move |file| shown_path(repo.as_deref(), &file.path)))
        .collect()
}

fn section(label: impl Into<SharedString>) -> Div {
    let label: SharedString = label.into();
    // Found in tests by its first words: `section-checks`, `section-changes`.
    let name = label.split(" \u{b7} ").next().unwrap_or_default().replace(' ', "-");
    div().debug_selector(move || format!("section-{name}")).flex().flex_col().child(
        div()
            .mb(px(layout::SIGN_OFF_LABEL_GAP))
            .pb(px(layout::COLUMN_HEADER_PAD_BOTTOM))
            .border_b(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .child(label),
    )
}

/// A row (the mockups' `.kv`): its name, and at the right what it says, in the quiet tone.
fn kv(name: String, says: String) -> Div {
    kv_said(name, says, colour::TEXT_SECONDARY)
}

/// A row whose right is said in `tone` (coral for what failed).
fn kv_said(name: String, says: String, tone: gpui::Rgba) -> Div {
    div()
        .flex()
        .gap(px(layout::SIGN_OFF_KV_GAP))
        .py(px(layout::SIGN_OFF_KV_PAD))
        .text_size(px(text::META))
        .child(div().min_w_0().child(name))
        .child(div().ml_auto().flex_none().text_color(tone).child(says))
}

/// A row all in the quiet tone (the counts under a list).
fn kv_quiet(name: String, says: String) -> Div {
    kv(name, says).text_color(colour::TEXT_SECONDARY)
}

fn coral() -> HighlightStyle {
    HighlightStyle { color: Some(colour::FAILED.into()), ..HighlightStyle::default() }
}

/// Where `FAILED` and `error` are in a line of a hook's output: said in coral.
pub fn failure_words(line: &str) -> Vec<std::ops::Range<usize>> {
    let mut found: Vec<std::ops::Range<usize>> = ["FAILED", "error"]
        .iter()
        .flat_map(|word| line.match_indices(word).map(|(at, word)| at..at + word.len()))
        .collect();
    found.sort_by_key(|range| range.start);
    found
}

/// The tail of a hook that failed, in a hairline box: its `----` lines quiet, `FAILED` and
/// `error` in coral.
fn tail_box(tail: &str) -> AnyElement {
    let lines = tail.lines().map(|line| {
        let line = if line.is_empty() { " ".to_string() } else { line.to_string() };
        if line.trim_start().starts_with("----") {
            return div().text_color(colour::TEXT_SECONDARY).child(line).into_any_element();
        }
        let highlights: Vec<_> = failure_words(&line).into_iter().map(|range| (range, coral())).collect();
        div().child(StyledText::new(line).with_highlights(highlights)).into_any_element()
    });
    div()
        .debug_selector(|| "sign-off-tail".into())
        .mt(px(layout::SIGN_OFF_TAIL_PAD))
        .p(px(layout::SIGN_OFF_TAIL_PAD))
        .border(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .rounded(px(layout::RADIUS))
        .text_size(px(text::META))
        .line_height(relative(layout::TEXTAREA_LINE_HEIGHT))
        .children(lines)
        .into_any_element()
}

impl Focusable for SignOffView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SignOffView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (top, sides, bottom) = layout::SIGN_OFF_PAD;
        // Drawn from what was loaded, borrowed: a running hook draws again each second.
        let body = self.loaded.as_ref().map(|loaded| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(layout::SIGN_OFF_COLUMN_GAP))
                .max_w(px(layout::SIGN_OFF_MAX_WIDTH))
                .child(self.left(loaded))
                .child(self.right(loaded, cx))
        });
        let actions = self.loaded.is_some().then(|| self.actions(cx));
        let trouble = self.trouble.clone().map(|why| {
            div()
                .debug_selector(|| "sign-off-trouble".into())
                .text_size(px(text::META))
                .text_color(colour::FAILED)
                .child(why)
        });
        div()
            .id("sign-off")
            .key_context(keymap::Scope::SignOff.context().unwrap_or_default())
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, _: &SignOffMain, _, cx| view.main_action(cx)))
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(|view, _: &SendBack, _, cx| {
                if !matches!(view.phase, Phase::Running(..) | Phase::Writing) {
                    cx.emit(SignOffEvent::SendBack);
                }
            }))
            .size_full()
            .overflow_y_scroll()
            .pt(px(top))
            .px(px(sides))
            .pb(px(bottom))
            .flex()
            .flex_col()
            .gap(px(layout::SIGN_OFF_GAP))
            .text_color(colour::TEXT)
            .text_size(px(text::BODY))
            .line_height(relative(text::LINE_HEIGHT))
            .child(self.header(cx))
            .children(body)
            .children(actions)
            .children(trouble)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use atelier_core::hooks::Place;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::time::Duration;

    const TASK: &str = "---\nstatus: review\n---\n\n# Persist pane layout\n\n## Work log\n- 2026-12-04: Pane layout now saves on every change.\n\n## Decisions\n- 2026-12-02: Save on every change\n";

    /// The screen of a task in `dir`, its hooks these shell commands, run in `dir`.
    fn screen<'a>(
        cx: &'a mut TestAppContext,
        dir: &TempDir,
        hooks: &[&str],
    ) -> (Entity<SignOffView>, &'a mut VisualTestContext) {
        let place = Place { dir: dir.0.clone(), repo: None };
        let steps =
            hooks.iter().map(|hook| Step { command: hook.to_string(), name: None, place: place.clone() }).collect();
        screen_with(cx, dir, steps, Vec::new())
    }

    fn screen_with<'a>(
        cx: &'a mut TestAppContext,
        dir: &TempDir,
        steps: Vec<Step>,
        changes: Vec<(Option<String>, Result<Changes, String>)>,
    ) -> (Entity<SignOffView>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_base::init(cx);
            let bindings = keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        let file = dir.0.join("pane-layout.md");
        std::fs::write(&file, TASK).unwrap();
        let runner =
            Runner { shell: "/bin/sh".into(), shell_args: vec!["-c".into()], env: Vec::new(), timeout: hooks::TIMEOUT };
        let commands = vec![Line {
            command: "cargo test".into(),
            exit: Some(0),
            result: Some("41 passed".into()),
            ended: SystemTime::UNIX_EPOCH,
        }];
        let loaded = Loaded {
            summary: Some("Pane layout now saves on every change.".into()),
            decisions: vec!["Save on every change".into()],
            commands,
            counts: "48 commands \u{b7} 2 agents \u{b7} 1h 12m".into(),
            changes,
            steps,
            runner: Some(runner),
            hooks_from: "board.yml",
            trouble: None,
        };
        let (view, cx) =
            cx.add_window_view(move |_, cx| SignOffView::new(file, "done".into(), None, move || loaded, cx));
        until(&view, cx, |view| view.is_loaded());
        cx.update(|window, cx| window.focus(&view.focus_handle(cx), cx));
        (view, cx)
    }

    #[gpui::test]
    fn the_screen_is_as_drawn_checks_its_files_and_its_named_hooks(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let place = Place { dir: dir.0.clone(), repo: None };
        let steps = vec![
            Step {
                command: "git merge --no-edit task/x".into(),
                name: Some("merge into main".into()),
                place: place.clone(),
            },
            Step { command: "git push".into(), name: None, place },
        ];
        let file = |path: &str, added, removed| atelier_core::changes::FileChange { path: path.into(), added, removed };
        let changes = Changes {
            branch: "task/x".into(),
            base: "main".into(),
            commits: 2,
            behind: 0,
            files: vec![file("crates/app/src/new_task.rs", Some(12), Some(1)), file("screenshots/a.png", None, None)],
            uncommitted: false,
        };
        let (view, cx) = screen_with(cx, &dir, steps, vec![(None, Ok(changes))]);
        let said = signed(cx, &view);
        assert!(cx.debug_bounds("section-checks").is_some(), "checks, not work log");
        // A file opens its diff: a click, or ↓ then ↵; `all files`, every file.
        let row = cx.debug_bounds("sign-off-file-1").unwrap().center();
        cx.simulate_click(row, gpui::Modifiers::default());
        cx.simulate_keystrokes("up enter");
        let all = cx.debug_bounds("sign-off-all-files").expect("all files").center();
        cx.simulate_click(all, gpui::Modifiers::default());
        assert_eq!(
            *said.borrow(),
            [
                SignOffEvent::Changes(Some("screenshots/a.png".into())),
                SignOffEvent::Changes(Some("crates/app/src/new_task.rs".into())),
                SignOffEvent::Changes(None),
            ]
        );
        assert!(cx.debug_bounds("sign-off-file-0").is_some() && cx.debug_bounds("sign-off-file-1").is_some());
        assert!(cx.debug_bounds("sign-off-hook-cmd-0").is_some(), "a named hook: its command under it");
        assert!(cx.debug_bounds("sign-off-hook-cmd-1").is_none(), "unnamed: its command is its title");
    }

    fn until(view: &Entity<SignOffView>, cx: &mut VisualTestContext, done: impl Fn(&SignOffView) -> bool) -> bool {
        for _ in 0..500 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if view.read_with(cx, |view, _| done(view)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn signed(
        cx: &mut VisualTestContext,
        view: &Entity<SignOffView>,
    ) -> std::rc::Rc<std::cell::RefCell<Vec<SignOffEvent>>> {
        let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = said.clone();
        cx.update(|_, cx| {
            cx.subscribe(view, move |_, event: &SignOffEvent, _| heard.borrow_mut().push(event.clone())).detach()
        });
        said
    }

    #[gpui::test]
    fn the_screen_lists_the_hooks_in_the_order_they_will_run(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let (view, cx) = screen(cx, &dir, &["cargo test", "gh pr create --fill", "git worktree remove"]);
        let rows = view.read_with(cx, |view, _| view.hook_rows());
        let expected = [("cargo test", "1"), ("gh pr create --fill", "2"), ("git worktree remove", "3")];
        assert_eq!(rows, expected.map(|(a, b)| (a.to_string(), b.to_string())));
        for selector in ["sign-off-ready", "sign-off-left", "sign-off-right", "sign-off"] {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
        let (left, right) = (cx.debug_bounds("sign-off-left").unwrap(), cx.debug_bounds("sign-off-right").unwrap());
        assert_eq!(right.left() - left.right(), px(layout::SIGN_OFF_COLUMN_GAP), "side by side, 48 apart");
    }

    #[gpui::test]
    fn signing_runs_the_hooks_then_writes_the_commands_and_the_status(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let (view, cx) = screen(cx, &dir, &["echo one >> ran", "echo two >> ran"]);
        let said = signed(cx, &view);
        cx.simulate_keystrokes("cmd-enter");
        assert!(until(&view, cx, |_| !said.borrow().is_empty()), "signed");
        assert_eq!(*said.borrow(), [SignOffEvent::Signed]);
        assert_eq!(std::fs::read_to_string(dir.0.join("ran")).unwrap(), "one\ntwo\n", "in order");
        let task = std::fs::read_to_string(dir.0.join("pane-layout.md")).unwrap();
        assert!(task.contains("status: done"), "{task}");
        assert!(task.contains("## Commands\n- `cargo test` \u{b7} ok \u{b7} 41 passed"), "{task}");
    }

    #[gpui::test]
    fn a_failing_hook_writes_nothing_says_why_and_flips_the_actions(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let (view, cx) = screen(
            cx,
            &dir,
            &["true", "echo 'test result: FAILED. 40 passed; 1 failed'; exit 101", "echo never > never"],
        );
        let said = signed(cx, &view);
        assert_eq!(view.read_with(cx, |view, _| view.stopped()), None, "ready: nothing to say away");
        cx.simulate_keystrokes("cmd-enter");
        assert!(until(&view, cx, |view| matches!(view.phase, Phase::Stopped(..))));
        // What the banner says away from the window (§7): what stopped it, as its header does.
        let stopped = view.read_with(cx, |view, _| view.stopped()).map(|(said, _)| said);
        assert!(stopped.as_deref().is_some_and(|said| said.ends_with("failed")), "{stopped:?}");
        let rows = view.read_with(cx, |view, _| view.hook_rows());
        assert!(rows[0].1.starts_with("ok \u{b7} "), "{rows:?}");
        assert!(rows[1].1.starts_with("failed \u{b7} exit 101 \u{b7} "), "{rows:?}");
        assert_eq!(rows[2].1, "not run");
        assert!(!dir.0.join("never").exists(), "nothing after it ran");
        assert_eq!(std::fs::read_to_string(dir.0.join("pane-layout.md")).unwrap(), TASK, "nothing written");
        assert!(view.read_with(cx, |view, _| view.tail().is_some_and(|tail| tail.contains("FAILED"))));
        assert!(cx.debug_bounds("sign-off-stopped").is_some() && cx.debug_bounds("sign-off-tail").is_some());
        assert!(cx.debug_bounds("retry-hooks").is_some() && cx.debug_bounds("sign-off-without-hooks").is_some());
        // ⌘↵ now sends it back.
        cx.simulate_keystrokes("cmd-enter");
        assert_eq!(*said.borrow(), [SignOffEvent::SendBack]);
    }

    #[gpui::test]
    fn retry_runs_from_the_hook_that_failed(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let (view, cx) = screen(cx, &dir, &["echo pushed >> ran", "test -f fixed || exit 3", "echo after >> ran"]);
        let said = signed(cx, &view);
        cx.simulate_keystrokes("cmd-enter");
        assert!(until(&view, cx, |view| matches!(view.phase, Phase::Stopped(1, _))));
        std::fs::write(dir.0.join("fixed"), "").unwrap();
        let retry = cx.debug_bounds("retry-hooks").unwrap().center();
        cx.simulate_click(retry, gpui::Modifiers::default());
        assert!(until(&view, cx, |_| !said.borrow().is_empty()));
        assert_eq!(*said.borrow(), [SignOffEvent::Signed]);
        assert_eq!(
            std::fs::read_to_string(dir.0.join("ran")).unwrap(),
            "pushed\nafter\n",
            "the first did not run again"
        );
    }

    #[gpui::test]
    fn hooks_that_cannot_be_read_are_said_and_it_can_be_signed_without_them(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let (view, cx) = screen(cx, &dir, &[]);
        view.update(cx, |view, cx| {
            if let Some(loaded) = view.loaded.as_mut() {
                loaded.trouble = Some("your default hooks are not read: line 2".into());
            }
            cx.notify();
        });
        until(&view, cx, |_| true);
        assert!(cx.debug_bounds("sign-off-without-hooks").is_some(), "offered at once");
        let said = signed(cx, &view);
        cx.simulate_keystrokes("cmd-enter");
        until(&view, cx, |_| true);
        assert!(said.borrow().is_empty(), "⌘↵ does not sign past hooks it could not read");
        let without = cx.debug_bounds("sign-off-without-hooks").unwrap().center();
        cx.simulate_click(without, gpui::Modifiers::default());
        assert!(until(&view, cx, |_| !said.borrow().is_empty()));
        assert_eq!(*said.borrow(), [SignOffEvent::Signed]);
    }

    #[gpui::test]
    fn signing_off_without_hooks_writes_and_moves_it(cx: &mut TestAppContext) {
        let dir = TempDir::new();
        let (view, cx) = screen(cx, &dir, &["exit 1", "echo never > never"]);
        let said = signed(cx, &view);
        cx.simulate_keystrokes("cmd-enter");
        assert!(until(&view, cx, |view| matches!(view.phase, Phase::Stopped(0, _))));
        let without = cx.debug_bounds("sign-off-without-hooks").unwrap().center();
        cx.simulate_click(without, gpui::Modifiers::default());
        assert!(until(&view, cx, |_| !said.borrow().is_empty()));
        assert_eq!(*said.borrow(), [SignOffEvent::Signed]);
        assert!(!dir.0.join("never").exists());
        assert!(std::fs::read_to_string(dir.0.join("pane-layout.md")).unwrap().contains("status: done"));
    }
}
