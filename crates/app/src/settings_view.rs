//! Settings (decisions.md §6 Settings, `mockups/atelier-settings-agents.html`,
//! `atelier-settings-boards`), with the tabs that work: Agents and Boards. Each agent's profile
//! connects with a click: its hooks merged into its own config, backed up first, taken out exactly
//! on disconnect (`docs/plans/connecting-agents.md`). Boards' switches apply at once (`prefs`).

use std::path::PathBuf;
use std::sync::Arc;

use atelier_core::connect::{self, Found, Harness, Hooked, Profile};
use atelier_core::settings::Boards;
use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, Div, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, point, prelude::FluentBuilder, px, size,
};

use crate::chrome::Chrome;
use crate::theme::{colour, layout, space, text};
use atelier_core::paths::tilde;

gpui::actions!(settings, [OpenSettings]);

/// The Settings window, while it is open: ⌘, brings it forward rather than opening another.
struct Open(gpui::WindowHandle<Chrome>);

impl gpui::Global for Open {}

/// Opens Settings (⌘,), or brings it forward. Connecting writes hooks that run the `atl` beside
/// this app.
pub fn open(cx: &mut App) {
    if let Some(handle) = cx.try_global::<Open>().map(|open| open.0)
        && handle.update(cx, |_, window, _| window.activate_window()).is_ok()
    {
        return;
    }
    let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
    let shell = std::env::var_os("SHELL").map_or_else(|| PathBuf::from("/bin/zsh"), PathBuf::from);
    let here = std::env::current_exe().ok().and_then(|app| app.parent().map(std::path::Path::to_path_buf));
    let setup = Setup {
        atl: here.unwrap_or_default().join("atl"),
        backups: atelier_core::settings::support_dir(&home).join("backups"),
        find: Arc::new(move || connect::find_agents(&shell)),
        home,
    };
    let (width, height) = layout::SETTINGS_SIZE;
    let (light_x, light_y) = crate::chrome::traffic_light_position();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(width), px(height)), cx))),
        titlebar: Some(TitlebarOptions {
            title: Some("Settings".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(light_x), px(light_y))),
        }),
        ..Default::default()
    };
    let opened = cx.open_window(options, |_, cx| {
        let view = cx.new(|cx| SettingsView::new(setup, cx));
        cx.new(|_| Chrome {
            main: Some(Box::new(move |_, _| view.clone().into_any_element())),
            bare: true,
            title: Some("Settings".into()),
            padded: false,
            ..Chrome::default()
        })
    });
    if let Ok(handle) = opened {
        cx.set_global(Open(handle));
    }
}

/// Where connecting reads and writes: your home folder (its agents' config folders), Atelier's
/// `atl` (what the hooks run), and where backups are kept.
#[derive(Clone)]
pub struct Setup {
    pub home: PathBuf,
    pub atl: PathBuf,
    pub backups: PathBuf,
    /// Finds the agents on this Mac (`connect::find_agents` with your shell); off the UI thread.
    pub find: Arc<dyn Fn() -> Vec<Found> + Send + Sync>,
}

/// One profile's row: how it stands, and whether a connect or disconnect is under way.
#[derive(Clone, Debug)]
pub struct Row {
    pub profile: Profile,
    pub state: Result<Hooked, String>,
    /// What went wrong the last time it was connected or disconnected, until it is tried again.
    pub error: Option<String>,
    pub busy: bool,
    /// What connecting added, listed on asking ("show details").
    pub hooks_shown: bool,
}

pub struct SettingsView {
    setup: Setup,
    /// The agents found, once looked for.
    found: Option<Vec<Found>>,
    rows: Vec<Row>,
    /// Whether Atelier's `atl` is there: hooks that would run nothing are never written.
    atl_found: bool,
    _loading: Option<Task<()>>,
    page: Page,
    _prefs: gpui::Subscription,
}

/// A tab of Settings, of those that work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Agents,
    Boards,
}

impl Page {
    const ALL: [Page; 2] = [Page::Agents, Page::Boards];

    fn title(self) -> &'static str {
        match self {
            Page::Agents => "Agents",
            Page::Boards => "Boards",
        }
    }
}

impl SettingsView {
    pub fn new(setup: Setup, cx: &mut Context<Self>) -> SettingsView {
        let mut view = SettingsView {
            setup,
            found: None,
            rows: Vec::new(),
            atl_found: true,
            _loading: None,
            page: Page::Agents,
            _prefs: crate::prefs::observe(cx),
        };
        view.load(cx);
        view
    }

    /// The rows, for tests.
    #[cfg(test)]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Finds the agents and their profiles, and how each stands: your shell, the agents and their
    /// files, all off the UI thread.
    fn load(&mut self, cx: &mut Context<Self>) {
        let setup = self.setup.clone();
        let loading = cx.background_executor().spawn(async move {
            let found = (setup.find)();
            let mut profiles = connect::profiles(&setup.home);
            // An agent found with no config folder yet: its default, made on connect.
            for agent in found.iter().filter(|agent| agent.program.is_some()) {
                if !profiles.iter().any(|profile| profile.harness == agent.harness) {
                    profiles
                        .push(Profile { harness: agent.harness, folder: agent.harness.default_folder(&setup.home) });
                }
            }
            profiles.sort_by_key(|profile| Harness::ALL.iter().position(|harness| *harness == profile.harness));
            let rows = profiles
                .into_iter()
                .map(|profile| Row {
                    state: profile.linked(&setup.atl),
                    profile,
                    error: None,
                    busy: false,
                    hooks_shown: false,
                })
                .collect();
            (found, rows, setup.atl.is_file())
        });
        self._loading = Some(cx.spawn(async move |this, cx| {
            let (found, rows, atl_found) = loading.await;
            let _ = this.update(cx, |view, cx| {
                view.found = Some(found);
                view.rows = rows;
                view.atl_found = atl_found;
                cx.notify();
            });
        }));
    }

    /// Connects a row's profile, off the UI thread.
    pub fn connect(&mut self, index: usize, cx: &mut Context<Self>) {
        self.change(index, true, cx);
    }

    /// Disconnects a row's profile, off the UI thread.
    pub fn disconnect(&mut self, index: usize, cx: &mut Context<Self>) {
        self.change(index, false, cx);
    }

    fn change(&mut self, index: usize, connect: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get_mut(index).filter(|row| !row.busy) else { return };
        row.busy = true;
        cx.notify();
        let (profile, atl, backups) = (row.profile.clone(), self.setup.atl.clone(), self.setup.backups.clone());
        // The agent's own program, for what it adds itself (Claude Code's `claude mcp`).
        let program = self.found.iter().flatten().find(|agent| agent.harness == profile.harness);
        let program = program.and_then(|agent| agent.program.clone());
        let changing = cx.background_executor().spawn(async move {
            let done = match connect {
                true => profile.link(&atl, &backups, program.as_deref()),
                false => profile.unlink(&backups, program.as_deref()),
            };
            // How it stands now, read again: part of it may be done even when the rest failed.
            (profile.linked(&atl), done.err())
        });
        cx.spawn(async move |this, cx| {
            let (state, error) = changing.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(row) = view.rows.get_mut(index) {
                    (row.state, row.error, row.busy) = (state, error, false);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// How the version column says an agent: `claude · 2.1.335`, or not found, or not looked for yet.
    fn version(&self, harness: Harness) -> String {
        let Some(found) = &self.found else { return "looking\u{2026}".into() };
        match found.iter().find(|agent| agent.harness == harness) {
            Some(Found { version: Some(version), .. }) => format!("{} \u{b7} {version}", harness.name()),
            Some(Found { program: Some(_), .. }) => harness.name().to_string(),
            _ => "not found".into(),
        }
    }

    fn row(&self, index: usize, row: &Row, cx: &mut Context<Self>) -> Div {
        let harness = row.profile.harness;
        let (state, state_colour) = match (&row.state, row.busy) {
            (_, true) => ("\u{2026}", colour::TEXT_SECONDARY),
            (Ok(Hooked::Yes), _) => ("connected", colour::TEXT),
            (Ok(Hooked::No), _) => ("not connected", colour::TEXT_SECONDARY),
            (Ok(Hooked::Stale), _) => ("out of date", colour::TEXT_SECONDARY),
            (Err(_), _) => ("not connected", colour::FAILED),
        };
        let (action, action_colour, connect) = match &row.state {
            Ok(Hooked::Yes) => ("disconnect", colour::TEXT_SECONDARY, false),
            Ok(Hooked::Stale) => ("reconnect", colour::YOU, true),
            _ => ("connect", colour::YOU, true),
        };
        let button = div()
            .id(("agent-action", index))
            .debug_selector(move || format!("agent-action-{index}"))
            .cursor_pointer()
            .text_color(action_colour)
            .on_click(cx.listener(move |view, _, _, cx| match connect {
                true => view.connect(index, cx),
                false => view.disconnect(index, cx),
            }))
            .child(action);
        let name = div()
            .flex()
            .gap(px(space::S8))
            .child(harness.title())
            .children(row.profile.label().map(|label| div().text_color(colour::TEXT_SECONDARY).child(label)));
        let version = self.version(harness);
        let version_selector = format!("agent-version-{}-{index}", harness.name());
        // Connecting needs Atelier's `atl` for the hooks to run; disconnecting does not.
        let offered = !row.busy && (self.atl_found || !connect);
        let line = columns([
            name.into_any_element(),
            meta(version, colour::TEXT_SECONDARY).debug_selector(move || version_selector).into_any_element(),
            meta(state.to_string(), state_colour).into_any_element(),
            div().flex().justify_end().text_size(px(text::META)).children(offered.then_some(button)).into_any_element(),
        ]);
        let connected = matches!(row.state, Ok(Hooked::Yes) | Ok(Hooked::Stale));
        let home = Some(self.setup.home.as_path());
        let folder = tilde(&row.profile.folder, home);
        // Each file named from its profile's folder, else in full (Claude's `~/.claude.json`).
        let files: Vec<String> = row
            .profile
            .files()
            .iter()
            .map(|file| match file.strip_prefix(&row.profile.folder) {
                Ok(inside) => inside.display().to_string(),
                Err(_) => tilde(file, home),
            })
            .collect();
        // What connecting does, said plainly; the hooks themselves only on asking.
        let said = connected.then(|| {
            let toggle = div()
                .id(("agent-show-hooks", index))
                .debug_selector(move || format!("agent-show-hooks-{index}"))
                .cursor_pointer()
                .text_color(colour::YOU)
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(row) = view.rows.get_mut(index) {
                        row.hooks_shown = !row.hooks_shown;
                        cx.notify();
                    }
                }))
                .child(if row.hooks_shown { "hide details" } else { "show details" });
            let hooks = row.hooks_shown.then(|| {
                let written = meta(format!("writes {}", files.join(" and ")), colour::TEXT_SECONDARY);
                hook_lines(connect::described(harness))
                    .pt(px(layout::HOOKS_SHOWN_PAD))
                    .child(written.pt(px(space::S4)))
                    .debug_selector(move || format!("agent-hooks-{index}"))
            });
            let codex = (harness == Harness::Codex).then(|| {
                meta("Codex asks once to trust these hooks, the next time it starts.".into(), colour::TEXT_SECONDARY)
            });
            indented(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(layout::HOOK_LINE_GAP))
                    .text_size(px(text::META))
                    .child(
                        div()
                            .debug_selector(move || format!("agent-said-{index}"))
                            .child("its dot follows it everywhere, and it can manage its tasks"),
                    )
                    .child(
                        div()
                            .flex()
                            .text_color(colour::TEXT_SECONDARY)
                            .child(format!("in {folder} \u{b7}\u{a0}"))
                            .child(toggle),
                    )
                    .children(codex)
                    .children(hooks),
            )
        });
        let error = row.error.as_ref().or(row.state.as_ref().err()).map(|why| {
            indented(meta(why.clone(), colour::FAILED).debug_selector(move || format!("agent-error-{index}")))
        });
        agent_row().child(line).children(said).children(error)
    }

    /// The "Other" row: the three commands any agent's own hooks can call, to copy.
    fn other(&self, cx: &mut Context<Self>) -> Div {
        let atl = self.setup.atl.to_string_lossy().into_owned();
        let commands: Vec<(String, String)> = ["working", "waiting", "done"]
            .iter()
            .map(|word| (word.to_string(), format!("atl status {word}")))
            .collect();
        let copied = ["working", "waiting", "done"].map(|word| format!("{atl} status {word}")).join("\n");
        let copy = div()
            .id("agent-copy")
            .debug_selector(|| "agent-copy".into())
            .cursor_pointer()
            .text_color(colour::YOU)
            .on_click(cx.listener(move |_, _, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))))
            .child("copy");
        let line = columns([
            div().child("Other").into_any_element(),
            meta("any CLI agent".into(), colour::TEXT_SECONDARY).into_any_element(),
            meta("\u{b7}".into(), colour::TEXT_SECONDARY).into_any_element(),
            div().flex().justify_end().text_size(px(text::META)).child(copy).into_any_element(),
        ]);
        let note = "call these from the agent\u{2019}s own hooks. TASK_ID is already set in every pane.".to_string();
        agent_row().child(line).child(details(commands, vec![note]))
    }
}

fn meta(words: String, colour: gpui::Rgba) -> Div {
    div().text_size(px(text::META)).text_color(colour).child(SharedString::from(words))
}

fn agent_row() -> Div {
    div()
        .py(px(layout::AGENT_ROW_PAD))
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .flex()
        .flex_col()
        .gap(px(layout::AGENT_ROW_GAP))
}

/// A row's four columns, shared as the mockup's twelve-column grid shares them.
fn columns(cells: [gpui::AnyElement; 4]) -> Div {
    let cells = cells
        .into_iter()
        .zip(layout::AGENT_COLUMNS)
        .map(|(cell, share)| div().flex_basis(px(0.)).flex_grow(share).min_w_0().child(cell));
    div().flex().items_baseline().gap(px(layout::AGENT_COLUMN_GAP)).children(cells)
}

/// What sits under a row's name column onwards: from the fourth of twelve columns.
fn indented(child: Div) -> Div {
    let [name, ..] = layout::AGENT_COLUMNS;
    let total: f32 = layout::AGENT_COLUMNS.iter().sum();
    div()
        .flex()
        .gap(px(layout::AGENT_COLUMN_GAP))
        .child(div().flex_basis(px(0.)).flex_grow(name))
        .child(div().flex_basis(px(0.)).flex_grow(total - name).min_w_0().child(child))
}

/// A row's details: each event and what it runs, then its notes.
fn details(lines: Vec<(String, String)>, notes: Vec<String>) -> Div {
    let notes = notes.into_iter().map(|note| div().pt(px(space::S4)).text_color(colour::TEXT_SECONDARY).child(note));
    indented(hook_lines(lines).children(notes))
}

/// Each event, and what it runs, a line each.
fn hook_lines(lines: Vec<(String, String)>) -> Div {
    let lines = lines.into_iter().map(|(event, command)| {
        div()
            .flex()
            .gap(px(space::S16))
            .child(
                div()
                    .flex_none()
                    .w(px(layout::HOOK_EVENT_WIDTH))
                    .whitespace_nowrap()
                    .text_color(colour::TEXT_SECONDARY)
                    .child(event),
            )
            .child(command)
    });
    div().flex().flex_col().gap(px(layout::HOOK_LINE_GAP)).text_size(px(text::META)).children(lines)
}

/// A switch of Settings › Boards: what it says, and the setting it shows and flips.
struct Switch {
    id: &'static str,
    title: &'static str,
    note: Option<&'static str>,
    on: fn(&Boards) -> bool,
    flip: fn(&mut Boards),
}

/// Settings › Boards, section by section (`atelier-settings-boards`).
const BOARDS: [(&str, &[Switch]); 3] = [
    (
        "status changes",
        &[
            Switch {
                id: "confirm-hooks",
                title: "Confirm before hooks run",
                note: Some(
                    "Lists the hooks a move will run and asks first. Off: they just run. A failing hook still stops \
                     the move.",
                ),
                on: |boards| boards.confirm_hooks,
                flip: |boards| boards.confirm_hooks = !boards.confirm_hooks,
            },
            Switch {
                id: "open-layout",
                title: "Open the column\u{2019}s layout when a task arrives",
                note: Some(
                    "Review opens the task file and the diff side by side. Set per column from its \u{b7}\u{b7}\u{b7} menu.",
                ),
                on: |boards| boards.open_layout,
                flip: |boards| boards.open_layout = !boards.open_layout,
            },
        ],
    ),
    (
        "task file",
        &[Switch {
            id: "ask-implementation",
            title: "Ask the agent to write ## Implementation",
            note: Some(
                "Atelier passes the task file\u{2019}s path when it starts an agent, with one line: rewrite ## \
                 Implementation when you stop.",
            ),
            on: |boards| boards.ask_implementation,
            flip: |boards| boards.ask_implementation = !boards.ask_implementation,
        }],
    ),
    (
        "diff",
        &[
            Switch {
                id: "since-you-looked",
                title: "Open on what changed since you looked",
                note: Some("Off: on the whole branch. The diff\u{2019}s header switches between them either way."),
                on: |boards| boards.since_you_looked,
                flip: |boards| boards.since_you_looked = !boards.since_you_looked,
            },
            Switch {
                id: "fold-tests",
                title: "Fold tests",
                note: None,
                on: |boards| boards.fold_tests,
                flip: |boards| boards.fold_tests = !boards.fold_tests,
            },
            Switch {
                id: "fold-generated",
                title: "Fold generated files and lockfiles",
                note: None,
                on: |boards| boards.fold_generated,
                flip: |boards| boards.fold_generated = !boards.fold_generated,
            },
        ],
    ),
];

/// A section's heading, over a hairline.
fn heading(words: &'static str) -> Div {
    div()
        .pb(px(layout::FIELD_LABEL_GAP))
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .text_size(px(text::META))
        .text_color(colour::TEXT_SECONDARY)
        .child(words)
}

/// A switch, on or off (`atelier-settings-boards`).
fn switch(on: bool) -> Div {
    let (width, height) = layout::SWITCH;
    let knob = div()
        .absolute()
        .top(px(layout::SWITCH_INSET))
        .left(px(if on { width - layout::SWITCH_KNOB - layout::SWITCH_INSET } else { layout::SWITCH_INSET }))
        .size(px(layout::SWITCH_KNOB))
        .rounded_full()
        .bg(if on { colour::ON_YOU } else { colour::TEXT_SECONDARY });
    div()
        .flex_none()
        .relative()
        .w(px(width))
        .h(px(height))
        .rounded_full()
        .bg(if on { colour::YOU } else { colour::BORDER })
        .child(knob)
}

/// A setting: its title and its control on one line, what it does below in a quiet tone. A click
/// anywhere on the line works the control.
fn setting(id: &'static str, title: &'static str, note: Option<&'static str>, control: Div) -> Stateful<Div> {
    let line = div()
        .flex()
        .items_center()
        .gap(px(layout::SETTING_LINE_GAP))
        .min_h(px(layout::SETTING_LINE))
        .child(title)
        .child(div().ml_auto().child(control));
    let note = note.map(|note| {
        div()
            .max_w(px(layout::SETTING_NOTE_MEASURE))
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .child(note)
    });
    div()
        .id(id)
        .debug_selector(move || format!("setting-{id}"))
        .cursor_pointer()
        .py(px(layout::SETTING_PAD))
        .flex()
        .flex_col()
        .gap(px(layout::SETTING_NOTE_GAP))
        .child(line)
        .children(note)
}

impl SettingsView {
    /// Settings › Boards: each switch changes its setting at once, for the next move or agent.
    fn boards_page(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let boards = crate::prefs::boards(cx);
        let mut sections: Vec<Div> = BOARDS
            .iter()
            .map(|(name, switches)| {
                let switches = switches.iter().map(|switch_| {
                    let flip = switch_.flip;
                    setting(switch_.id, switch_.title, switch_.note, switch((switch_.on)(&boards))).on_click(
                        cx.listener(move |_, _, _, cx| {
                            let mut boards = crate::prefs::boards(cx);
                            flip(&mut boards);
                            crate::prefs::set_boards(boards, cx);
                        }),
                    )
                });
                div().flex().flex_col().child(heading(name)).children(switches)
            })
            .collect();
        if let Some(why) = crate::prefs::trouble(cx) {
            sections.push(meta(why, colour::FAILED));
        }
        sections
    }

    fn agents_page(&self, cx: &mut Context<Self>) -> Div {
        let rows: Vec<Div> = self.rows.iter().enumerate().map(|(index, row)| self.row(index, row, cx)).collect();
        // An agent not on this Mac, and no config of it either: said, with nothing to do.
        let missing: Vec<Div> = Harness::ALL
            .iter()
            .filter(|harness| self.found.is_some() && !self.rows.iter().any(|row| row.profile.harness == **harness))
            .map(|harness| {
                agent_row().child(columns([
                    div().child(harness.title()).into_any_element(),
                    meta(self.version(*harness), colour::TEXT_SECONDARY).into_any_element(),
                    meta("\u{b7}".into(), colour::TEXT_SECONDARY).into_any_element(),
                    div().into_any_element(),
                ]))
            })
            .collect();
        let looking =
            self.found.is_none().then(|| agent_row().child(meta("looking\u{2026}".into(), colour::TEXT_SECONDARY)));
        let atl = self.setup.atl.display();
        let missing_atl = (!self.atl_found).then(|| {
            let why = format!("atl is not beside Atelier ({atl}): hooks would run nothing. Build it, then connect.");
            agent_row().child(meta(why, colour::FAILED).debug_selector(|| "atl-missing".into()))
        });
        div()
            .flex()
            .flex_col()
            .child(heading("agents"))
            .children(looking)
            .children(missing_atl)
            .children(rows)
            .children(missing)
            .when(self.found.is_some(), |section| section.child(self.other(cx)))
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = Page::ALL.map(|page| {
            let selected = page == self.page;
            div()
                .id(page.title())
                .debug_selector(move || format!("settings-page-{}", page.title().to_lowercase()))
                .cursor_pointer()
                .py(px(layout::SIDEBAR_ITEM_PAD.0))
                .px(px(layout::SIDEBAR_ITEM_PAD.1))
                .rounded(px(layout::RADIUS))
                .when(selected, |tab| tab.bg(colour::SELECTED))
                .text_color(if selected { colour::TEXT } else { colour::TEXT_SECONDARY })
                .hover(|tab| tab.text_color(colour::TEXT))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.page = page;
                    cx.notify();
                }))
                .child(page.title())
        });
        let nav = div()
            .flex_none()
            .w(px(layout::SETTINGS_NAV_WIDTH))
            .p(px(space::S16))
            .border_r(px(layout::HAIRLINE))
            .border_color(colour::HAIRLINE)
            .flex()
            .flex_col()
            .children(tabs);
        let sections = match self.page {
            Page::Agents => vec![self.agents_page(cx)],
            Page::Boards => self.boards_page(cx),
        };
        let (pad_y, pad_x) = layout::SETTINGS_PAD;
        let main = div()
            .id("settings-main")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .py(px(pad_y))
            .px(px(pad_x))
            .flex()
            .flex_col()
            .gap(px(layout::SETTINGS_SECTION_GAP))
            .children(sections);
        div()
            .size_full()
            .flex()
            .bg(colour::GROUND)
            .text_color(colour::TEXT)
            .text_size(px(text::BODY))
            .child(nav)
            .child(main)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use gpui::{Entity, TestAppContext, VisualTestContext};

    const YOURS: &str = "{\n  \"model\": \"opus\"\n}\n";

    /// A stand-in for `claude` that keeps a profile's MCP servers in its `.claude.json` as
    /// `claude mcp` does; without `CLAUDE_CONFIG_DIR` it writes nothing, so never your own.
    fn fake_claude(home: &TempDir) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let program = home.0.join("bin/claude");
        home.write(
            "bin/claude",
            r#"#!/bin/sh
[ -n "$CLAUDE_CONFIG_DIR" ] || exit 0
case "$2" in
  add-json) printf '{"mcpServers": {"atelier": %s}}' "$6" > "$CLAUDE_CONFIG_DIR/.claude.json" ;;
  remove) printf '{"mcpServers": {}}' > "$CLAUDE_CONFIG_DIR/.claude.json" ;;
esac
"#,
        );
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    fn setup(home: &TempDir) -> Setup {
        let atl = home.0.join("Atelier.app/Contents/MacOS/atl");
        std::fs::create_dir_all(atl.parent().unwrap()).unwrap();
        std::fs::write(&atl, "").unwrap();
        let claude = fake_claude(home);
        let found = |harness, version: Option<&str>| Found {
            harness,
            program: version.map(|_| claude.clone()),
            version: version.map(String::from),
        };
        let agents = vec![
            found(Harness::Claude, Some("2.1.335")),
            found(Harness::Pi, Some("1.7.0")),
            found(Harness::Codex, None),
        ];
        Setup {
            home: home.0.clone(),
            atl,
            backups: home.0.join("support/backups"),
            find: Arc::new(move || agents.clone()),
        }
    }

    fn settle(view: &Entity<SettingsView>, cx: &mut VisualTestContext, done: impl Fn(&SettingsView) -> bool) -> bool {
        for _ in 0..300 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if view.read_with(cx, |view, _| done(view)) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("no {selector}"));
        cx.simulate_click(bounds.center(), gpui::Modifiers::default());
        cx.run_until_parked();
    }

    /// Waits for the settings file to say `confirm_hooks`.
    fn kept(file: &std::path::Path, confirm_hooks: bool, cx: &mut VisualTestContext) -> bool {
        (0..300).any(|_| {
            cx.run_until_parked();
            let read = atelier_core::settings::load(file).map(|settings| settings.boards.confirm_hooks);
            read.is_ok_and(|read| read == confirm_hooks) || {
                std::thread::sleep(std::time::Duration::from_millis(5));
                false
            }
        })
    }

    #[gpui::test]
    fn a_switch_on_the_boards_page_changes_its_setting_at_once_and_keeps_it(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let home = TempDir::new();
        let file = home.0.join("support/settings.json");
        atelier_core::settings::remember(&file, std::path::Path::new("/a/vault"), None).unwrap();
        cx.update(|cx| crate::prefs::know(Default::default(), Some(file.clone()), cx));
        let setup = setup(&home);
        let (_view, cx) = cx.add_window_view(|_, cx| SettingsView::new(setup, cx));
        click(cx, "settings-page-boards");
        click(cx, "setting-confirm-hooks");
        assert!(!cx.update(|_, cx| crate::prefs::boards(cx).confirm_hooks), "at once");
        assert!(kept(&file, false, cx), "kept");
        click(cx, "setting-confirm-hooks");
        assert!(kept(&file, true, cx), "and back");
        assert_eq!(atelier_core::settings::load(&file).unwrap().vaults.len(), 1, "the vaults kept too");
    }

    #[gpui::test]
    fn each_switch_changes_its_own_setting_and_only_it(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let home = TempDir::new();
        cx.update(|cx| crate::prefs::know(Default::default(), None, cx));
        let setup = setup(&home);
        let (_view, cx) = cx.add_window_view(|_, cx| SettingsView::new(setup, cx));
        click(cx, "settings-page-boards");
        let off = |change: fn(&mut Boards)| {
            let mut boards = Boards::default();
            change(&mut boards);
            boards
        };
        for (selector, after) in [
            ("setting-confirm-hooks", off(|boards| boards.confirm_hooks = false)),
            ("setting-open-layout", off(|boards| boards.open_layout = false)),
            ("setting-ask-implementation", off(|boards| boards.ask_implementation = false)),
            ("setting-since-you-looked", off(|boards| boards.since_you_looked = false)),
            ("setting-fold-tests", off(|boards| boards.fold_tests = false)),
            ("setting-fold-generated", off(|boards| boards.fold_generated = false)),
        ] {
            cx.update(|_, cx| crate::prefs::know(Default::default(), None, cx));
            click(cx, selector);
            assert_eq!(cx.update(|_, cx| crate::prefs::boards(cx)), after, "{selector}");
        }
    }

    #[gpui::test]
    fn each_profile_is_a_row_that_connects_and_disconnects_exactly(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let home = TempDir::new();
        home.write(".claude/settings.json", YOURS);
        home.write(".claude-personal/settings.json", YOURS);
        std::fs::create_dir_all(home.0.join(".pi/agent")).unwrap();
        let setup = setup(&home);
        let (view, cx) = cx.add_window_view(|_, cx| SettingsView::new(setup, cx));
        assert!(settle(&view, cx, |view| view.rows().len() == 3), "work and personal Claude, pi");
        let rows: Vec<(Harness, String)> = view.read_with(cx, |view, _| {
            view.rows()
                .iter()
                .map(|row| {
                    (row.profile.harness, row.profile.folder.file_name().unwrap().to_string_lossy().into_owned())
                })
                .collect()
        });
        assert_eq!(
            rows,
            [
                (Harness::Claude, ".claude".into()),
                (Harness::Claude, ".claude-personal".into()),
                (Harness::Pi, "agent".into())
            ]
        );
        assert!(cx.debug_bounds("agent-version-claude-0").is_some());

        let connect = cx.debug_bounds("agent-action-1").expect("personal Claude's connect");
        cx.simulate_click(connect.center(), gpui::Modifiers::default());
        assert!(settle(&view, cx, |view| matches!(view.rows()[1].state, Ok(Hooked::Yes))));
        let written = std::fs::read_to_string(home.0.join(".claude-personal/settings.json")).unwrap();
        assert!(written.contains("status working --harness claude"), "{written}");
        assert_eq!(std::fs::read_to_string(home.0.join(".claude/settings.json")).unwrap(), YOURS, "only that one");
        // Said plainly; the hooks themselves only on asking.
        assert!(cx.debug_bounds("agent-said-1").is_some(), "a connected row says what it does");
        assert!(cx.debug_bounds("agent-hooks-1").is_none());
        let show = cx.debug_bounds("agent-show-hooks-1").expect("show hooks");
        cx.simulate_click(show.center(), gpui::Modifiers::default());
        assert!(cx.debug_bounds("agent-hooks-1").is_some(), "then it lists what it wrote");
        let hide = cx.debug_bounds("agent-show-hooks-1").expect("hide hooks");
        cx.simulate_click(hide.center(), gpui::Modifiers::default());
        assert!(cx.debug_bounds("agent-hooks-1").is_none());

        let disconnect = cx.debug_bounds("agent-action-1").expect("its disconnect");
        cx.simulate_click(disconnect.center(), gpui::Modifiers::default());
        assert!(settle(&view, cx, |view| matches!(view.rows()[1].state, Ok(Hooked::No))));
        assert_eq!(
            std::fs::read_to_string(home.0.join(".claude-personal/settings.json")).unwrap(),
            YOURS,
            "byte for byte"
        );
    }

    #[gpui::test]
    fn without_atl_beside_atelier_nothing_connects_and_it_says_why(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let home = TempDir::new();
        home.write(".claude/settings.json", YOURS);
        let mut setup = setup(&home);
        std::fs::remove_file(&setup.atl).unwrap();
        setup.atl = home.0.join("nowhere/atl");
        let (view, cx) = cx.add_window_view(|_, cx| SettingsView::new(setup, cx));
        assert!(settle(&view, cx, |view| !view.rows().is_empty()));
        assert!(cx.debug_bounds("agent-action-0").is_none(), "no connect to hooks that would run nothing");
        assert!(cx.debug_bounds("atl-missing").is_some());
    }

    #[gpui::test]
    fn hooks_in_but_tools_not_reads_out_of_date_and_says_why(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let home = TempDir::new();
        home.write(".claude-personal/settings.json", YOURS);
        let mut setup = setup(&home);
        // Claude Code not found where your shell looks: no `claude` to give it its tools.
        setup.find = Arc::new(|| vec![Found { harness: Harness::Claude, program: None, version: None }]);
        let (view, cx) = cx.add_window_view(|_, cx| SettingsView::new(setup, cx));
        assert!(settle(&view, cx, |view| !view.rows().is_empty()));
        let connect = cx.debug_bounds("agent-action-0").expect("connect");
        cx.simulate_click(connect.center(), gpui::Modifiers::default());
        assert!(settle(&view, cx, |view| !view.rows()[0].busy));
        let row = view.read_with(cx, |view, _| view.rows()[0].clone());
        assert_eq!(row.state, Ok(Hooked::Stale), "its hooks are in");
        assert!(row.error.as_deref().is_some_and(|why| why.contains("Claude Code was not found")), "{row:?}");
        assert!(cx.debug_bounds("agent-error-0").is_some(), "said on the row");
    }

    #[gpui::test]
    fn a_config_that_cannot_be_read_says_why_and_stays(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let home = TempDir::new();
        home.write(".claude/settings.json", "{ broken");
        let setup = setup(&home);
        let (view, cx) = cx.add_window_view(|_, cx| SettingsView::new(setup, cx));
        assert!(settle(&view, cx, |view| !view.rows().is_empty()));
        let connect = cx.debug_bounds("agent-action-0").expect("connect");
        cx.simulate_click(connect.center(), gpui::Modifiers::default());
        assert!(settle(&view, cx, |view| view.rows()[0].error.is_some()), "said");
        assert_eq!(std::fs::read_to_string(home.0.join(".claude/settings.json")).unwrap(), "{ broken");
        assert!(cx.debug_bounds("agent-error-0").is_some());
    }
}
