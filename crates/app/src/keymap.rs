//! The one keymap (decisions.md §6 Shortcuts): every key Atelier binds, with the scope it works in.
//! GPUI's bindings are made from this table, and a pure resolver answers what a key does where the
//! focus is, with GPUI's precedence: the innermost scope wins. Later milestones add their keys
//! here; Settings › Shortcuts (M5.5) rebinds by editing this table.

use std::rc::Rc;

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke};

/// What a key can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    Quit,
    FullScreen,
    ToggleSidebar,
    GoBack,
    GoUp,
    /// In text you type in, its top: ⌘↑ as every Mac text view has it, not up to the board.
    TextTop,
    GoForward,
    MoveTaskLeft,
    MoveTaskRight,
    SelectUp,
    SelectDown,
    SelectLeft,
    SelectRight,
    SelectTop,
    SelectBottom,
    SelectFirstColumn,
    SelectLastColumn,
    OpenSelected,
    DeleteSelected,
    Deselect,
    /// The board above or below the one shown, in the sidebar's order.
    PreviousBoard,
    NextBoard,
    Board1,
    Board2,
    Board3,
    Board4,
    Board5,
    Board6,
    Board7,
    Board8,
    Board9,
    SplitRight,
    SplitDown,
    CloseTab,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    ResizeLeft,
    ResizeDown,
    ResizeUp,
    ResizeRight,
    EvenOut,
    RenameTab,
    NewTab,
    OpenFile,
    ReopenTab,
    NextTab,
    PreviousTab,
    Tab1,
    Tab2,
    Tab3,
    Tab4,
    Tab5,
    Tab6,
    Tab7,
    Tab8,
    Tab9,
    MoveTabLeft,
    MoveTabRight,
    MoveTabToLeft,
    MoveTabToRight,
    MoveTabToUp,
    MoveTabToDown,
    Save,
    TextBigger,
    TextSmaller,
    TextReset,
    Copy,
    Paste,
    ClearPane,
    ClearScreen,
    /// Find in a pane (`atelier-find`): opens its bar; then the next and the previous found.
    Find,
    FindNext,
    FindPrevious,
    NewTask,
    NewBoard,
    /// Settings › Agents looks for agents again.
    LookAgain,
    NextWaiting,
    Settings,
    Confirm,
    Cancel,
    NextField,
    PreviousField,
    ConfirmDelete,
    ShowDiff,
    SendSelection,
    SendOutput,
    RetryMove,
    GoTo,
    ShowCommands,
    SearchVault,
    Vault1,
    Vault2,
    Vault3,
    Vault4,
    Vault5,
    Vault6,
    Vault7,
    Vault8,
    Vault9,
    SyncNow,
    /// The board's done timeline (`atelier-done-timeline`), from the command palette.
    DoneTimeline,
    EditReposFile,
    EditBoardFile,
    ShowTaskFile,
    TogglePreview,
    PaletteUp,
    PaletteDown,
    PaletteRun,
    PaletteClose,
}

/// Where a key works, from the outside in: a terminal sits in a space, in the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    App,
    /// A board, where a task is moved.
    Board,
    Space,
    Terminal,
    /// A form: the new task sheet, the first run.
    Form,
    /// A dialog that asks before something is done (deleting a task with live agents): inside a
    /// form, its Escape cancelling.
    Dialog,
    /// Go to, commands and search (⌘P, ⇧⌘P, ⇧⌘F): its keys work while its field has the keyboard.
    Palette,
    /// The diff pane, where lines are selected and sent.
    Diff,
    /// A hook's output, sent to the agent.
    Check,
    /// A markdown file's pane, the task file's or another's: editing or previewing it.
    Markdown,
    /// The Settings window.
    Settings,
    /// Text you type in, anywhere: a file's, a field's (gpui-base's own keys work there).
    Text,
}

impl Scope {
    pub const ALL: [Scope; 12] = [
        Scope::App,
        Scope::Board,
        Scope::Space,
        Scope::Terminal,
        Scope::Form,
        Scope::Dialog,
        Scope::Palette,
        Scope::Diff,
        Scope::Check,
        Scope::Markdown,
        Scope::Settings,
        Scope::Text,
    ];

    /// The GPUI key context of a scope; the app scope works everywhere.
    pub fn context(self) -> Option<&'static str> {
        match self {
            Scope::App => None,
            Scope::Board => Some("Board"),
            Scope::Space => Some("Space"),
            Scope::Terminal => Some("Terminal"),
            Scope::Form => Some("Form"),
            Scope::Dialog => Some("Dialog"),
            Scope::Palette => Some("Palette"),
            Scope::Diff => Some("Diff"),
            Scope::Check => Some("Check"),
            Scope::Markdown => Some("Markdown"),
            Scope::Settings => Some("Settings"),
            Scope::Text => Some("Input"),
        }
    }
}

pub struct Binding {
    pub command: Command,
    /// In GPUI's notation: `cmd-shift-d`.
    pub keys: &'static str,
    pub scope: Scope,
}

const fn bind(command: Command, keys: &'static str, scope: Scope) -> Binding {
    Binding { command, keys, scope }
}

/// The defaults, from §6.
pub const DEFAULTS: &[Binding] = &[
    // window
    bind(Command::Quit, "cmd-q", Scope::App),
    bind(Command::FullScreen, "ctrl-cmd-f", Scope::App),
    // boards
    bind(Command::ToggleSidebar, "cmd-b", Scope::App),
    bind(Command::GoBack, "cmd-[", Scope::App),
    bind(Command::GoForward, "cmd-]", Scope::App),
    // Up a level, as Finder's enclosing folder: from a task, or a board's file, its board. On a
    // board (and its done timeline), ⌘↑ is the column's top (its scope's, nearer).
    bind(Command::GoUp, "cmd-up", Scope::App),
    // In text, the text's top. GPUI ranks the app's keys (no context) with the innermost, the
    // later bound winning: so after `GoUp`. ⇧⌘↑, ⌘↓ and ⇧⌘↓ are gpui-base's, the app's none.
    bind(Command::TextTop, "cmd-up", Scope::Text),
    // On a board only: in a terminal ⌥← and ⌥→ move by word.
    bind(Command::MoveTaskLeft, "alt-left", Scope::Board),
    bind(Command::MoveTaskRight, "alt-right", Scope::Board),
    // The selected task: what ↵ opens and ⌘⌫ deletes.
    bind(Command::SelectUp, "up", Scope::Board),
    bind(Command::SelectDown, "down", Scope::Board),
    bind(Command::SelectLeft, "left", Scope::Board),
    bind(Command::SelectRight, "right", Scope::Board),
    // All the way: the top or bottom of the column, the first or last column with tasks.
    bind(Command::SelectTop, "cmd-up", Scope::Board),
    bind(Command::SelectBottom, "cmd-down", Scope::Board),
    bind(Command::PreviousBoard, "alt-cmd-up", Scope::Board),
    bind(Command::NextBoard, "alt-cmd-down", Scope::Board),
    bind(Command::SelectFirstColumn, "cmd-left", Scope::Board),
    bind(Command::SelectLastColumn, "cmd-right", Scope::Board),
    bind(Command::OpenSelected, "enter", Scope::Board),
    bind(Command::DeleteSelected, "cmd-backspace", Scope::Board),
    bind(Command::Deselect, "escape", Scope::Board),
    bind(Command::Board1, "cmd-1", Scope::App),
    bind(Command::Board2, "cmd-2", Scope::App),
    bind(Command::Board3, "cmd-3", Scope::App),
    bind(Command::Board4, "cmd-4", Scope::App),
    bind(Command::Board5, "cmd-5", Scope::App),
    bind(Command::Board6, "cmd-6", Scope::App),
    bind(Command::Board7, "cmd-7", Scope::App),
    bind(Command::Board8, "cmd-8", Scope::App),
    bind(Command::Board9, "cmd-9", Scope::App),
    // panes
    bind(Command::SplitRight, "cmd-d", Scope::Space),
    bind(Command::SplitDown, "cmd-shift-d", Scope::Space),
    bind(Command::CloseTab, "cmd-w", Scope::Space),
    bind(Command::FocusLeft, "alt-cmd-left", Scope::Space),
    bind(Command::FocusRight, "alt-cmd-right", Scope::Space),
    bind(Command::FocusUp, "alt-cmd-up", Scope::Space),
    bind(Command::FocusDown, "alt-cmd-down", Scope::Space),
    bind(Command::ResizeLeft, "ctrl-shift-h", Scope::Space),
    bind(Command::ResizeDown, "ctrl-shift-j", Scope::Space),
    bind(Command::ResizeUp, "ctrl-shift-k", Scope::Space),
    bind(Command::ResizeRight, "ctrl-shift-l", Scope::Space),
    bind(Command::EvenOut, "ctrl-shift-cmd-=", Scope::Space),
    bind(Command::RenameTab, "cmd-r", Scope::Space),
    // tabs: ⇧⌘] and ⌥⇧⌘] reach GPUI as `cmd-}` and `alt-cmd-}`, the character Shift makes
    bind(Command::NewTab, "cmd-t", Scope::Space),
    bind(Command::OpenFile, "cmd-o", Scope::Space),
    bind(Command::ReopenTab, "cmd-shift-t", Scope::Space),
    bind(Command::NextTab, "ctrl-tab", Scope::Space),
    bind(Command::PreviousTab, "ctrl-shift-tab", Scope::Space),
    bind(Command::NextTab, "cmd-}", Scope::Space),
    bind(Command::PreviousTab, "cmd-{", Scope::Space),
    bind(Command::Tab1, "ctrl-1", Scope::Space),
    bind(Command::Tab2, "ctrl-2", Scope::Space),
    bind(Command::Tab3, "ctrl-3", Scope::Space),
    bind(Command::Tab4, "ctrl-4", Scope::Space),
    bind(Command::Tab5, "ctrl-5", Scope::Space),
    bind(Command::Tab6, "ctrl-6", Scope::Space),
    bind(Command::Tab7, "ctrl-7", Scope::Space),
    bind(Command::Tab8, "ctrl-8", Scope::Space),
    bind(Command::Tab9, "ctrl-9", Scope::Space),
    bind(Command::MoveTabLeft, "alt-cmd-{", Scope::Space),
    bind(Command::MoveTabRight, "alt-cmd-}", Scope::Space),
    bind(Command::MoveTabToLeft, "alt-shift-cmd-left", Scope::Space),
    bind(Command::MoveTabToRight, "alt-shift-cmd-right", Scope::Space),
    bind(Command::MoveTabToUp, "alt-shift-cmd-up", Scope::Space),
    bind(Command::MoveTabToDown, "alt-shift-cmd-down", Scope::Space),
    bind(Command::Save, "cmd-s", Scope::Space),
    // The terminal text size is the window's: every pane of the space follows it.
    bind(Command::TextBigger, "ctrl-cmd-=", Scope::Space),
    bind(Command::TextSmaller, "ctrl-cmd--", Scope::Space),
    bind(Command::TextReset, "ctrl-cmd-0", Scope::Space),
    // terminal
    bind(Command::Copy, "cmd-c", Scope::Terminal),
    // A preview's selected text (in its text, the editor's own ⌘C).
    bind(Command::Copy, "cmd-c", Scope::Markdown),
    bind(Command::Paste, "cmd-v", Scope::Terminal),
    bind(Command::ClearPane, "cmd-k", Scope::Terminal),
    bind(Command::Find, "cmd-f", Scope::Terminal),
    bind(Command::FindNext, "cmd-g", Scope::Terminal),
    bind(Command::FindPrevious, "alt-cmd-g", Scope::Terminal),
    // In a file's text or its preview, as in a terminal.
    bind(Command::Find, "cmd-f", Scope::Markdown),
    bind(Command::FindNext, "cmd-g", Scope::Markdown),
    bind(Command::FindPrevious, "alt-cmd-g", Scope::Markdown),
    bind(Command::ClearScreen, "cmd-shift-k", Scope::Terminal),
    // tasks
    bind(Command::NewTask, "cmd-n", Scope::App),
    // ⇧⌘N waits for New window (several windows, §6).
    bind(Command::NewBoard, "cmd-shift-b", Scope::App),
    bind(Command::LookAgain, "cmd-r", Scope::Settings),
    bind(Command::NextWaiting, "cmd-shift-u", Scope::App),
    // window
    bind(Command::Settings, "cmd-,", Scope::App),
    // a form's own keys (the new task sheet, the first run), written on its face
    bind(Command::Confirm, "cmd-enter", Scope::Form),
    bind(Command::Cancel, "escape", Scope::Form),
    bind(Command::NextField, "tab", Scope::Form),
    bind(Command::PreviousField, "shift-tab", Scope::Form),
    bind(Command::ConfirmDelete, "cmd-backspace", Scope::Dialog),
    bind(Command::ShowDiff, "cmd-shift-g", Scope::Space),
    bind(Command::ShowTaskFile, "cmd-shift-e", Scope::Space),
    bind(Command::TogglePreview, "cmd-e", Scope::Markdown),
    bind(Command::RetryMove, "cmd-enter", Scope::Space),
    bind(Command::SendSelection, "cmd-l", Scope::Diff),
    bind(Command::SendOutput, "cmd-l", Scope::Check),
    // Go to and commands, and their keys while open.
    bind(Command::GoTo, "cmd-p", Scope::App),
    // Several vaults (§4): the switcher's order. ⌃1 to ⌃9 are tabs', ⇧⌘3 and ⇧⌘4 macOS's.
    bind(Command::Vault1, "ctrl-cmd-1", Scope::App),
    bind(Command::Vault2, "ctrl-cmd-2", Scope::App),
    bind(Command::Vault3, "ctrl-cmd-3", Scope::App),
    bind(Command::Vault4, "ctrl-cmd-4", Scope::App),
    bind(Command::Vault5, "ctrl-cmd-5", Scope::App),
    bind(Command::Vault6, "ctrl-cmd-6", Scope::App),
    bind(Command::Vault7, "ctrl-cmd-7", Scope::App),
    bind(Command::Vault8, "ctrl-cmd-8", Scope::App),
    bind(Command::Vault9, "ctrl-cmd-9", Scope::App),
    bind(Command::ShowCommands, "cmd-shift-p", Scope::App),
    bind(Command::SearchVault, "cmd-shift-f", Scope::App),
    bind(Command::PaletteUp, "up", Scope::Palette),
    bind(Command::PaletteDown, "down", Scope::Palette),
    bind(Command::PaletteRun, "enter", Scope::Palette),
    bind(Command::PaletteClose, "escape", Scope::Palette),
];

/// A key a command has as the keymap stands: in GPUI's notation, and where it works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub command: Command,
    pub keys: String,
    pub scope: Scope,
}

/// The keymap as it stands: the defaults, a command you chose keys for having those in place of
/// its own, in each scope it works in.
pub fn effective(defaults: &[Binding], chosen: &[(Command, String)]) -> Vec<Key> {
    let mut table: Vec<Key> = Vec::with_capacity(defaults.len());
    for binding in defaults {
        let mine = chosen.iter().find(|(command, _)| *command == binding.command).map(|(_, keys)| keys);
        let keys = mine.map_or(binding.keys, String::as_str);
        // A command with several defaults in a scope (⌃⇥ and ⇧⌘]) has the one you chose, once.
        let had = |key: &Key| key.command == binding.command && key.scope == binding.scope;
        if mine.is_none() || !table.iter().any(had) {
            table.push(Key { command: binding.command, keys: keys.to_string(), scope: binding.scope });
        }
    }
    table
}

/// A group of Settings › Shortcuts, as §6 groups them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Navigate,
    Tasks,
    Panes,
    Window,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Navigate, Group::Tasks, Group::Panes, Group::Window];

    pub fn title(self) -> &'static str {
        match self {
            Group::Navigate => "navigate",
            Group::Tasks => "tasks",
            Group::Panes => "panes",
            Group::Window => "window",
        }
    }
}

/// A row of Settings › Shortcuts: one command, its keys changed by a click; or a numbered family
/// (boards, tabs, vaults 1 to 9), whose keys stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub group: Group,
    pub label: &'static str,
    pub commands: &'static [Command],
}

impl Row {
    /// The one command a click rebinds; a family has none.
    pub fn command(&self) -> Option<Command> {
        match self.commands {
            [command] => Some(*command),
            _ => None,
        }
    }
}

const fn row(group: Group, label: &'static str, commands: &'static [Command]) -> Row {
    Row { group, label, commands }
}

/// Settings › Shortcuts, in §6's order: every command run by name, and what opens the palettes.
pub const ROWS: &[Row] = {
    use Command::*;
    use Group::*;
    &[
        row(Navigate, "Go to task or board", &[GoTo]),
        row(Navigate, "Commands", &[ShowCommands]),
        row(Navigate, "Search the vault", &[SearchVault]),
        row(Navigate, "Back", &[GoBack]),
        row(Navigate, "Up to the board", &[GoUp]),
        row(Navigate, "Forward", &[GoForward]),
        row(Navigate, "Next task waiting on you", &[NextWaiting]),
        row(Navigate, "Board above", &[PreviousBoard]),
        row(Navigate, "Board below", &[NextBoard]),
        row(Navigate, "Board 1 to 9", &[Board1, Board2, Board3, Board4, Board5, Board6, Board7, Board8, Board9]),
        row(Navigate, "Switch vault", &[Vault1, Vault2, Vault3, Vault4, Vault5, Vault6, Vault7, Vault8, Vault9]),
        row(Navigate, "Toggle sidebar", &[ToggleSidebar]),
        row(Tasks, "New task", &[NewTask]),
        row(Tasks, "New board", &[NewBoard]),
        row(Tasks, "Move task left", &[MoveTaskLeft]),
        row(Tasks, "Move task right", &[MoveTaskRight]),
        row(Tasks, "Retry a move a hook stopped", &[RetryMove]),
        row(Tasks, "Diff", &[ShowDiff]),
        row(Tasks, "Send selection to agent", &[SendSelection]),
        row(Tasks, "Send a hook\u{2019}s output to agent", &[SendOutput]),
        row(Panes, "New terminal", &[NewTab]),
        row(Panes, "Open a file", &[OpenFile]),
        row(Panes, "Split right", &[SplitRight]),
        row(Panes, "Split down", &[SplitDown]),
        row(Panes, "Close tab", &[CloseTab]),
        row(Panes, "Reopen closed tab", &[ReopenTab]),
        row(Panes, "Next tab", &[NextTab]),
        row(Panes, "Previous tab", &[PreviousTab]),
        row(Panes, "Tab 1 to 9", &[Tab1, Tab2, Tab3, Tab4, Tab5, Tab6, Tab7, Tab8, Tab9]),
        row(Panes, "Move tab left", &[MoveTabLeft]),
        row(Panes, "Move tab right", &[MoveTabRight]),
        row(Panes, "Move tab to the pane left", &[MoveTabToLeft]),
        row(Panes, "Move tab to the pane right", &[MoveTabToRight]),
        row(Panes, "Move tab to the pane above", &[MoveTabToUp]),
        row(Panes, "Move tab to the pane below", &[MoveTabToDown]),
        row(Panes, "Focus left", &[FocusLeft]),
        row(Panes, "Focus right", &[FocusRight]),
        row(Panes, "Focus up", &[FocusUp]),
        row(Panes, "Focus down", &[FocusDown]),
        row(Panes, "Resize pane left", &[ResizeLeft]),
        row(Panes, "Resize pane down", &[ResizeDown]),
        row(Panes, "Resize pane up", &[ResizeUp]),
        row(Panes, "Resize pane right", &[ResizeRight]),
        row(Panes, "Even out splits", &[EvenOut]),
        row(Panes, "Rename tab", &[RenameTab]),
        row(Panes, "Show or hide the task file", &[ShowTaskFile]),
        row(Panes, "Edit or preview a markdown file", &[TogglePreview]),
        row(Panes, "Save file", &[Save]),
        row(Panes, "Clear the pane", &[ClearPane]),
        row(Panes, "Find in the pane", &[Find]),
        row(Panes, "Find next", &[FindNext]),
        row(Panes, "Find previous", &[FindPrevious]),
        row(Panes, "Clear screen", &[ClearScreen]),
        row(Panes, "Terminal text bigger", &[TextBigger]),
        row(Panes, "Terminal text smaller", &[TextSmaller]),
        row(Panes, "Terminal text size reset", &[TextReset]),
        row(Window, "Settings", &[Settings]),
        row(Window, "Full screen", &[FullScreen]),
        row(Window, "Quit", &[Quit]),
    ]
};

/// The keys you chose, from their names in the settings file: a command not on the page, or keys
/// that do not parse, left out.
pub fn by_name(kept: &[(String, String)]) -> Vec<(Command, String)> {
    let rebindable = || ROWS.iter().filter_map(Row::command);
    kept.iter()
        .filter_map(|(name, keys)| {
            let command = rebindable().find(|command| format!("{command:?}") == *name)?;
            let parsed = Keystroke::parse_with_os(keys, gpui::OperatingSystem::Mac).ok()?;
            held_down(&parsed).then(|| (command, keys.clone()))
        })
        .collect()
}

/// Whether keys hold ⌘, ⌃ or ⌥: a shortcut, never a key typed.
fn held_down(keystroke: &Keystroke) -> bool {
    let modifiers = &keystroke.modifiers;
    modifiers.platform || modifiers.control || modifiers.alt
}

/// The keys you chose, named for the settings file.
pub fn names(chosen: &[(Command, String)]) -> Vec<(String, String)> {
    chosen.iter().map(|(command, keys)| (format!("{command:?}"), keys.clone())).collect()
}

/// Makes `chosen` the keys you chose: from now, what every screen says and what resolves.
pub fn choose(chosen: Vec<(Command, String)>) {
    let table = Rc::new(effective(DEFAULTS, &chosen));
    TABLE.with(|held| *held.borrow_mut() = (chosen, table));
}

/// The keys you chose, as they stand.
pub fn chosen() -> Vec<(Command, String)> {
    TABLE.with(|held| held.borrow().0.clone())
}

/// The keys you chose, each command once.
type Chosen = Vec<(Command, String)>;

/// The keymap as it stands.
pub fn table() -> Rc<Vec<Key>> {
    TABLE.with(|held| held.borrow().1.clone())
}

thread_local! {
    /// The keys you chose, and the keymap they make, on the app's thread: made once a change, read
    /// by every screen that says a key.
    static TABLE: std::cell::RefCell<(Chosen, Rc<Vec<Key>>)> =
        std::cell::RefCell::new((Vec::new(), Rc::new(effective(DEFAULTS, &[]))));
}

/// Why keys are not taken for a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Neither ⌘, ⌃ nor ⌥: it would be typed.
    Bare,
    /// Another command's, where both work.
    Taken(Command),
}

/// Whether two scopes can both be where the keyboard is: the app's and text's are everywhere, and a
/// space holds its terminals, its diff, a hook's output and the task file.
fn overlap(a: Scope, b: Scope) -> bool {
    let in_space =
        |scope| matches!(scope, Scope::Space | Scope::Terminal | Scope::Diff | Scope::Check | Scope::Markdown);
    let everywhere = |scope| matches!(scope, Scope::App | Scope::Text);
    a == b || everywhere(a) || everywhere(b) || (in_space(a) && in_space(b))
}

/// The keys `keystroke` gives `command` in `table`, in GPUI's notation; or why not.
pub fn take(table: &[Key], command: Command, keystroke: &Keystroke) -> Result<String, Refused> {
    if !held_down(keystroke) {
        return Err(Refused::Bare);
    }
    let pressed = keystroke.unparse(gpui::OperatingSystem::Mac);
    let same = |keys: &str| same_keys(keys, &pressed);
    // Its own default shares keys only where the nearer scope wins by design (⌘↑ in text).
    if DEFAULTS.iter().any(|binding| binding.command == command && same(binding.keys)) {
        return Ok(pressed);
    }
    let scopes: Vec<Scope> = table.iter().filter(|key| key.command == command).map(|key| key.scope).collect();
    let other = table
        .iter()
        .find(|key| key.command != command && same(&key.keys) && scopes.iter().any(|scope| overlap(*scope, key.scope)));
    match other {
        Some(other) => Err(Refused::Taken(other.command)),
        None => Ok(pressed),
    }
}

/// The keys you chose once `command` takes `keys`: its default dropped from the list, any other
/// kept once.
pub fn chose(chosen: &[(Command, String)], command: Command, keys: &str) -> Vec<(Command, String)> {
    let mut chosen: Vec<(Command, String)> = chosen.iter().filter(|(had, _)| *had != command).cloned().collect();
    let default = DEFAULTS.iter().find(|binding| binding.command == command).map(|binding| binding.keys);
    if !default.is_some_and(|default| same_keys(default, keys)) {
        chosen.push((command, keys.to_string()));
    }
    chosen
}

/// Whether two notations are the same keys, whatever order they write the modifiers in.
fn same_keys(a: &str, b: &str) -> bool {
    let parse = |keys| Keystroke::parse_with_os(keys, gpui::OperatingSystem::Mac).ok();
    match (parse(a), parse(b)) {
        (Some(a), Some(b)) => a.modifiers == b.modifiers && a.key == b.key,
        _ => a == b,
    }
}

/// The scopes whose commands work where the keyboard is, innermost first, from the key contexts on
/// the way to it (outermost first, as GPUI gives them); the app's last, always.
pub fn scopes_where(contexts: &[gpui::KeyContext]) -> Vec<Scope> {
    let named = |context: &gpui::KeyContext| {
        Scope::ALL
            .into_iter()
            .filter(|scope| scope.context().is_some_and(|name| context.contains(name)))
            .collect::<Vec<_>>()
    };
    let mut scopes: Vec<Scope> = contexts.iter().rev().flat_map(named).collect();
    scopes.dedup();
    scopes.push(Scope::App);
    scopes
}

/// Commands with no key yet, run by name (⇧⌘P), and where they are offered.
pub const KEYLESS: &[(Command, Scope)] = &[
    (Command::SyncNow, Scope::App),
    (Command::DoneTimeline, Scope::App),
    (Command::EditReposFile, Scope::App),
    (Command::EditBoardFile, Scope::App),
];

impl Command {
    /// Its name in the command palette (⇧⌘P); `None` for what is not run by name: a form's or the
    /// palette's own keys, the board's arrows, a numbered board or tab, copy and paste, and deleting
    /// the selected task (destructive, a typo away in a fuzzy list: ⌘⌫ only).
    pub fn title(self) -> Option<&'static str> {
        use Command::*;
        Some(match self {
            Quit => "Quit Atelier",
            FullScreen => "Toggle full screen",
            ToggleSidebar => "Toggle sidebar",
            GoBack => "Go back",
            GoUp => "Up to the board",
            GoForward => "Go forward",
            MoveTaskLeft => "Move task left",
            MoveTaskRight => "Move task right",
            SplitRight => "Split pane right",
            SplitDown => "Split pane down",
            CloseTab => "Close tab",
            EvenOut => "Even out splits",
            RenameTab => "Rename tab",
            NewTab => "New tab",
            OpenFile => "Open file",
            ReopenTab => "Reopen closed tab",
            NextTab => "Next tab",
            PreviousTab => "Previous tab",
            MoveTabLeft => "Move tab left",
            MoveTabRight => "Move tab right",
            MoveTabToLeft => "Move tab to the pane on the left",
            MoveTabToRight => "Move tab to the pane on the right",
            MoveTabToUp => "Move tab to the pane above",
            MoveTabToDown => "Move tab to the pane below",
            Save => "Save file",
            TextBigger => "Bigger text",
            TextSmaller => "Smaller text",
            TextReset => "Reset text size",
            ClearPane => "Clear pane",
            Find => "Find in pane",
            FindNext => "Find next",
            FindPrevious => "Find previous",
            ClearScreen => "Clear screen",
            NewTask => "New task",
            NewBoard => "New board",
            NextWaiting => "Go to what waits on you",
            Settings => "Settings",
            SyncNow => "Sync now",
            DoneTimeline => "Done timeline",
            EditReposFile => "Edit repos.yml",
            EditBoardFile => "Edit board.yml",
            ShowTaskFile => "Show task file",
            ShowDiff => "Diff",
            TogglePreview => "Edit or preview",
            SendSelection => "Send selection to agent",
            SendOutput => "Send output to agent",
            RetryMove => "Retry a move a hook stopped",
            _ => return None,
        })
    }
}

/// The commands offered by name where the focus is (`scopes`, innermost first), each once, in the
/// table's order, with its name.
pub fn named(scopes: &[Scope]) -> Vec<(Command, &'static str)> {
    let bound = DEFAULTS.iter().map(|binding| (binding.command, binding.scope));
    let mut named: Vec<(Command, &'static str)> = Vec::new();
    for (command, scope) in bound.chain(KEYLESS.iter().copied()) {
        if let Some(title) = command.title()
            && scopes.contains(&scope)
            && !named.iter().any(|(seen, _)| *seen == command)
        {
            named.push((command, title));
        }
    }
    named
}

/// The command `keystroke` runs, given the scopes around the focus, innermost first.
#[cfg_attr(not(test), expect(dead_code, reason = "the tests ask what a key does where"))]
pub fn resolve(keystroke: &Keystroke, scopes: &[Scope]) -> Option<Command> {
    resolve_in(&table(), keystroke, scopes)
}

#[cfg_attr(not(test), expect(dead_code, reason = "see `resolve`"))]
fn resolve_in(bindings: &[Key], keystroke: &Keystroke, scopes: &[Scope]) -> Option<Command> {
    // A pressed key also carries the character it types; a binding is its modifiers and key.
    let matches = |binding: &Key| {
        Keystroke::parse_with_os(&binding.keys, gpui::OperatingSystem::Mac)
            .is_ok_and(|keys| keys.modifiers == keystroke.modifiers && keys.key == keystroke.key)
    };
    scopes.iter().find_map(|scope| bindings.iter().find(|b| b.scope == *scope && matches(b)).map(|b| b.command))
}

/// The keys of `command`, as a screen writes them (`⌘↵`, `esc`), from the table: a rebound key
/// relabels every place that says it.
pub fn shown(command: Command) -> String {
    let table = table();
    let Some(keys) = table.iter().find(|key| key.command == command).map(|key| key.keys.as_str()) else {
        return String::new();
    };
    shown_keys(keys)
}

/// Keys in GPUI's notation (`cmd-shift-d`) as a screen writes them (`⇧⌘D`).
pub fn shown_keys(keys: &str) -> String {
    let Ok(keystroke) = Keystroke::parse_with_os(keys, gpui::OperatingSystem::Mac) else { return keys.to_string() };
    let modifiers = &keystroke.modifiers;
    // The system's order: Control, Option, Shift, Command.
    let mut text: String = [
        (modifiers.control, '\u{2303}'),
        (modifiers.alt, '\u{2325}'),
        (modifiers.shift, '\u{21E7}'),
        (modifiers.platform, '\u{2318}'),
    ]
    .into_iter()
    .filter_map(|(held, glyph)| held.then_some(glyph))
    .collect();
    text.push_str(&match keystroke.key.as_str() {
        "enter" => "\u{21B5}".to_string(),
        "escape" => "esc".to_string(),
        "tab" => "\u{21E5}".to_string(),
        "backspace" => "\u{232B}".to_string(),
        "left" => "\u{2190}".to_string(),
        "right" => "\u{2192}".to_string(),
        "up" => "\u{2191}".to_string(),
        "down" => "\u{2193}".to_string(),
        key => key.to_uppercase(),
    });
    text
}

/// The bindings made before ours (gpui-base's text fields), kept to be bound again with ours.
struct Base(Vec<KeyBinding>);

impl gpui::Global for Base {}

/// Keeps the bindings made so far as the base ours go on top of: once, before ours are bound.
pub fn remember_base(cx: &mut App) {
    let base: Vec<KeyBinding> = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(Base(base));
}

/// Binds the table as it stands, on top of the base: what a rebinding does at once.
pub fn apply(action: impl Fn(Command) -> Box<dyn Action>, cx: &mut App) {
    let base = cx.try_global::<Base>().map(|base| base.0.clone()).unwrap_or_default();
    let ours = key_bindings(action, cx);
    cx.clear_key_bindings();
    cx.bind_keys(base);
    cx.bind_keys(ours);
}

/// GPUI's bindings for the table, each command turned into its action.
pub fn key_bindings(action: impl Fn(Command) -> Box<dyn Action>, cx: &App) -> Vec<KeyBinding> {
    table()
        .iter()
        .filter_map(|binding| {
            let context = binding
                .scope
                .context()
                .map(|context| Rc::new(KeyBindingContextPredicate::parse(context).expect("a scope's context parses")));
            // Every default parses; keys you chose were parsed when chosen.
            KeyBinding::load(&binding.keys, action(binding.command), context, false, None, cx).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::*;
    use gpui::KeyContext;

    fn key(text: &'static str) -> Keystroke {
        Keystroke::parse(text).unwrap()
    }

    const IN_TERMINAL: &[Scope] = &[Scope::Terminal, Scope::Space, Scope::App];

    fn mac(text: &str) -> Keystroke {
        Keystroke::parse_with_os(text, gpui::OperatingSystem::Mac).unwrap()
    }

    #[test]
    fn keys_you_chose_stand_in_for_a_command_s_own_wherever_it_works() {
        let table = effective(DEFAULTS, &[(NextTab, "alt-cmd-n".into()), (SplitRight, "cmd-shift-s".into())]);
        let keys = |command: Command| -> Vec<&str> {
            table.iter().filter(|key| key.command == command).map(|key| key.keys.as_str()).collect()
        };
        assert_eq!(keys(NextTab), ["alt-cmd-n"], "its two defaults, one key now");
        assert_eq!(keys(SplitRight), ["cmd-shift-s"]);
        assert_eq!(keys(SplitDown), ["cmd-shift-d"], "the others as they were");
        assert_eq!(table.iter().find(|key| key.command == NextTab).map(|key| key.scope), Some(Scope::Space));
        assert_eq!(effective(DEFAULTS, &[]).len(), DEFAULTS.len());
    }

    #[test]
    fn a_key_is_taken_only_with_a_modifier_and_where_nothing_else_has_it() {
        let table = effective(DEFAULTS, &[]);
        assert_eq!(take(&table, SplitRight, &mac("cmd-shift-s")), Ok("cmd-shift-s".to_string()));
        assert_eq!(take(&table, SplitRight, &mac("s")), Err(Refused::Bare), "it would be typed");
        assert_eq!(take(&table, SplitRight, &mac("shift-s")), Err(Refused::Bare));
        assert_eq!(take(&table, SplitRight, &mac("cmd-k")), Err(Refused::Taken(ClearPane)), "a terminal in a space");
        assert_eq!(take(&table, SplitRight, &mac("cmd-p")), Err(Refused::Taken(GoTo)), "the app's is everywhere");
        assert_eq!(take(&table, SplitRight, &mac("cmd-d")), Ok("cmd-d".to_string()), "its own");
        assert_eq!(
            take(&table, SplitRight, &mac("alt-left")),
            Ok("alt-left".to_string()),
            "a board's, never a space's"
        );
        assert_eq!(take(&table, GoTo, &mac("cmd-d")), Err(Refused::Taken(SplitRight)), "the app's reaches a space");
    }

    #[test]
    fn keys_chosen_are_what_every_screen_says_and_kept_by_name() {
        choose(vec![(SplitRight, "cmd-shift-s".into())]);
        assert_eq!(shown(SplitRight), "\u{21E7}\u{2318}S");
        assert_eq!(resolve(&key("cmd-shift-s"), IN_TERMINAL), Some(SplitRight));
        assert_eq!(resolve(&key("cmd-d"), IN_TERMINAL), None, "its old key free");
        let kept = names(&chosen());
        assert_eq!(kept, [("SplitRight".to_string(), "cmd-shift-s".to_string())]);
        let odd = [
            ("SplitRight".to_string(), "cmd-shift-s".to_string()),
            ("Gone".into(), "cmd-g".into()),
            ("Quit".into(), "x".into()),
            ("Copy".into(), "cmd-j".into()),
        ];
        assert_eq!(by_name(&odd), [(SplitRight, "cmd-shift-s".to_string())], "not on the page, or not keys: left");
        choose(Vec::new());
        assert_eq!(shown(SplitRight), "\u{2318}D");
    }

    #[test]
    fn a_command_s_own_default_is_never_taken_from_it() {
        // Its default shares keys only where the nearer scope is meant to win (⌘↑ in text, on a
        // board): pressed again after a rebinding, it is taken back, never named another's.
        let table = effective(DEFAULTS, &[(GoUp, "alt-cmd-u".into())]);
        assert_eq!(take(&table, GoUp, &mac("cmd-up")), Ok("cmd-up".to_string()));
        assert_eq!(take(&table, NewTask, &mac("cmd-up")), Err(Refused::Taken(TextTop)), "another's, still not");
    }

    #[test]
    fn choosing_a_command_s_default_again_forgets_the_choice() {
        let chosen = chose(&[], SplitRight, "cmd-shift-s");
        assert_eq!(chosen, [(SplitRight, "cmd-shift-s".to_string())]);
        let chosen = chose(&chosen, Quit, "ctrl-cmd-q");
        let chosen = chose(&chosen, SplitRight, "alt-cmd-s");
        assert_eq!(chosen, [(Quit, "ctrl-cmd-q".to_string()), (SplitRight, "alt-cmd-s".to_string())], "once each");
        assert_eq!(chose(&chosen, SplitRight, "cmd-d"), [(Quit, "ctrl-cmd-q".to_string())], "its default: forgotten");
        let even_out = mac("ctrl-shift-cmd-=").unparse(gpui::OperatingSystem::Mac);
        assert!(chose(&[], EvenOut, &even_out).is_empty(), "its default however GPUI writes it: {even_out}");
    }

    #[test]
    fn the_shortcuts_page_lists_every_command_run_by_name_once_each_with_a_key() {
        let listed: Vec<Command> = ROWS.iter().flat_map(|row| row.commands.iter().copied()).collect();
        for (command, scope) in DEFAULTS.iter().map(|binding| (binding.command, binding.scope)) {
            if command.title().is_some() {
                assert!(listed.contains(&command), "{command:?} is run by name: listed");
            }
            let _ = scope;
        }
        for command in [GoTo, ShowCommands, SearchVault, Board1, Tab9, Vault5] {
            assert!(listed.contains(&command), "{command:?}");
        }
        for (at, command) in listed.iter().enumerate() {
            assert!(!listed[at + 1..].contains(command), "{command:?} once");
            assert!(DEFAULTS.iter().any(|binding| binding.command == *command), "{command:?} has a key");
        }
        assert!(Group::ALL.iter().all(|group| ROWS.iter().any(|row| row.group == *group)), "every group has rows");
    }

    #[test]
    fn the_palette_offers_what_works_where_you_are_each_once_by_name() {
        let names = |scopes: &[Scope]| named(scopes).into_iter().map(|(_, name)| name).collect::<Vec<_>>();
        let in_space = names(IN_TERMINAL);
        for name in
            ["Split pane right", "Split pane down", "Close tab", "Rename tab", "Sync now", "Show task file", "New task"]
        {
            assert!(in_space.contains(&name), "{name} in a space");
        }
        assert_eq!(in_space.iter().filter(|name| **name == "Next tab").count(), 1, "bound twice, named once");
        let on_board = names(&[Scope::Board, Scope::App]);
        assert!(on_board.contains(&"Move task right") && on_board.contains(&"Sync now"));
        assert!(!on_board.contains(&"Split pane right"), "a space's command, not a board's");
        assert!(!in_space.contains(&"Move task right"));
        for unnamed in
            [SelectUp, Board1, Tab1, Copy, Confirm, PaletteRun, GoTo, ShowCommands, SearchVault, DeleteSelected]
        {
            assert_eq!(unnamed.title(), None, "{unnamed:?}");
        }
        assert_eq!(shown(SplitRight), "\u{2318}D");
        assert_eq!(shown(SyncNow), "", "no key: none shown");
    }

    #[test]
    fn every_default_parses() {
        assert!(!DEFAULTS.is_empty());
        for binding in DEFAULTS {
            assert!(Keystroke::parse(binding.keys).is_ok(), "{}", binding.keys);
        }
    }

    #[test]
    fn no_two_bindings_share_keys_in_a_scope() {
        for (i, a) in DEFAULTS.iter().enumerate() {
            for b in &DEFAULTS[i + 1..] {
                let same_keys = key(a.keys) == key(b.keys);
                assert!(!(same_keys && a.scope == b.scope), "{} bound twice in {:?}", a.keys, a.scope);
            }
        }
    }

    #[test]
    fn the_defaults_are_section_six_s() {
        let keys = |command| DEFAULTS.iter().find(|b| b.command == command).map(|b| (b.keys, b.scope));
        let expected = [
            (Quit, "cmd-q", Scope::App),
            (ToggleSidebar, "cmd-b", Scope::App),
            (GoBack, "cmd-[", Scope::App),
            (GoUp, "cmd-up", Scope::App),
            (TextTop, "cmd-up", Scope::Text),
            (GoForward, "cmd-]", Scope::App),
            (MoveTaskLeft, "alt-left", Scope::Board),
            (MoveTaskRight, "alt-right", Scope::Board),
            // The selected task (`docs/plans/task-menu.md`).
            (SelectUp, "up", Scope::Board),
            (SelectDown, "down", Scope::Board),
            (SelectLeft, "left", Scope::Board),
            (SelectRight, "right", Scope::Board),
            (SelectTop, "cmd-up", Scope::Board),
            (SelectBottom, "cmd-down", Scope::Board),
            (PreviousBoard, "alt-cmd-up", Scope::Board),
            (NextBoard, "alt-cmd-down", Scope::Board),
            (SelectFirstColumn, "cmd-left", Scope::Board),
            (SelectLastColumn, "cmd-right", Scope::Board),
            (OpenSelected, "enter", Scope::Board),
            (DeleteSelected, "cmd-backspace", Scope::Board),
            (Deselect, "escape", Scope::Board),
            (Board1, "cmd-1", Scope::App),
            (Board2, "cmd-2", Scope::App),
            (Board3, "cmd-3", Scope::App),
            (Board4, "cmd-4", Scope::App),
            (Board5, "cmd-5", Scope::App),
            (Board6, "cmd-6", Scope::App),
            (Board7, "cmd-7", Scope::App),
            (Board8, "cmd-8", Scope::App),
            (Board9, "cmd-9", Scope::App),
            (FullScreen, "ctrl-cmd-f", Scope::App),
            (SplitRight, "cmd-d", Scope::Space),
            (SplitDown, "cmd-shift-d", Scope::Space),
            (CloseTab, "cmd-w", Scope::Space),
            (FocusLeft, "alt-cmd-left", Scope::Space),
            (FocusRight, "alt-cmd-right", Scope::Space),
            (FocusUp, "alt-cmd-up", Scope::Space),
            (FocusDown, "alt-cmd-down", Scope::Space),
            (ResizeLeft, "ctrl-shift-h", Scope::Space),
            (ResizeDown, "ctrl-shift-j", Scope::Space),
            (ResizeUp, "ctrl-shift-k", Scope::Space),
            (ResizeRight, "ctrl-shift-l", Scope::Space),
            (EvenOut, "ctrl-shift-cmd-=", Scope::Space),
            (RenameTab, "cmd-r", Scope::Space),
            // tabs (`atelier-tabs`, §6): ⇧⌘] and ⌥⇧⌘] are `cmd-}` and `alt-cmd-}` as macOS reports them
            (NewTab, "cmd-t", Scope::Space),
            (OpenFile, "cmd-o", Scope::Space),
            (ReopenTab, "cmd-shift-t", Scope::Space),
            (NextTab, "ctrl-tab", Scope::Space),
            (PreviousTab, "ctrl-shift-tab", Scope::Space),
            (Tab1, "ctrl-1", Scope::Space),
            (Tab2, "ctrl-2", Scope::Space),
            (Tab3, "ctrl-3", Scope::Space),
            (Tab4, "ctrl-4", Scope::Space),
            (Tab5, "ctrl-5", Scope::Space),
            (Tab6, "ctrl-6", Scope::Space),
            (Tab7, "ctrl-7", Scope::Space),
            (Tab8, "ctrl-8", Scope::Space),
            (Tab9, "ctrl-9", Scope::Space),
            (MoveTabLeft, "alt-cmd-{", Scope::Space),
            (MoveTabRight, "alt-cmd-}", Scope::Space),
            (MoveTabToLeft, "alt-shift-cmd-left", Scope::Space),
            (MoveTabToRight, "alt-shift-cmd-right", Scope::Space),
            (MoveTabToUp, "alt-shift-cmd-up", Scope::Space),
            (MoveTabToDown, "alt-shift-cmd-down", Scope::Space),
            (Save, "cmd-s", Scope::Space),
            (TextBigger, "ctrl-cmd-=", Scope::Space),
            (TextSmaller, "ctrl-cmd--", Scope::Space),
            (TextReset, "ctrl-cmd-0", Scope::Space),
            (Copy, "cmd-c", Scope::Terminal),
            (Paste, "cmd-v", Scope::Terminal),
            (ClearPane, "cmd-k", Scope::Terminal),
            (Find, "cmd-f", Scope::Terminal),
            (FindNext, "cmd-g", Scope::Terminal),
            (FindPrevious, "alt-cmd-g", Scope::Terminal),
            (ClearScreen, "cmd-shift-k", Scope::Terminal),
            (NewTask, "cmd-n", Scope::App),
            (NewBoard, "cmd-shift-b", Scope::App),
            (LookAgain, "cmd-r", Scope::Settings),
            (Settings, "cmd-,", Scope::App),
            (NextWaiting, "cmd-shift-u", Scope::App),
            // A form's own keys, written on its face (`esc`, `⌘↵`), not in the Settings list.
            (Confirm, "cmd-enter", Scope::Form),
            (Cancel, "escape", Scope::Form),
            (NextField, "tab", Scope::Form),
            (PreviousField, "shift-tab", Scope::Form),
            // The delete dialog's own: in its scope only, never a text field's.
            (ConfirmDelete, "cmd-backspace", Scope::Dialog),
            (ShowDiff, "cmd-shift-g", Scope::Space),
            (ShowTaskFile, "cmd-shift-e", Scope::Space),
            (TogglePreview, "cmd-e", Scope::Markdown),
            (SendSelection, "cmd-l", Scope::Diff),
            (SendOutput, "cmd-l", Scope::Check),
            (RetryMove, "cmd-enter", Scope::Space),
            // Go to and commands (§6), and the palette's own keys.
            (GoTo, "cmd-p", Scope::App),
            (Vault1, "ctrl-cmd-1", Scope::App),
            (Vault2, "ctrl-cmd-2", Scope::App),
            (Vault3, "ctrl-cmd-3", Scope::App),
            (Vault4, "ctrl-cmd-4", Scope::App),
            (Vault5, "ctrl-cmd-5", Scope::App),
            (Vault6, "ctrl-cmd-6", Scope::App),
            (Vault7, "ctrl-cmd-7", Scope::App),
            (Vault8, "ctrl-cmd-8", Scope::App),
            (Vault9, "ctrl-cmd-9", Scope::App),
            (ShowCommands, "cmd-shift-p", Scope::App),
            (SearchVault, "cmd-shift-f", Scope::App),
            (PaletteUp, "up", Scope::Palette),
            (PaletteDown, "down", Scope::Palette),
            (PaletteRun, "enter", Scope::Palette),
            (PaletteClose, "escape", Scope::Palette),
        ];
        for (command, keys_, scope) in expected {
            assert_eq!(keys(command), Some((keys_, scope)), "{command:?}");
        }
        // ⇧⌘] and ⇧⌘[ step through tabs too: a second key for the same command; ⌘C copies a
        // preview's selection as a terminal's.
        let also = [
            (NextTab, "cmd-}", Scope::Space),
            (PreviousTab, "cmd-{", Scope::Space),
            (Copy, "cmd-c", Scope::Markdown),
            (Find, "cmd-f", Scope::Markdown),
            (FindNext, "cmd-g", Scope::Markdown),
            (FindPrevious, "alt-cmd-g", Scope::Markdown),
        ];
        for (command, keys_, scope) in also {
            let found = DEFAULTS.iter().any(|b| b.command == command && b.keys == keys_ && b.scope == scope);
            assert!(found, "{command:?}");
        }
        assert_eq!(DEFAULTS.len(), expected.len() + also.len(), "every binding is in §6");
    }

    #[test]
    fn a_key_runs_its_command_where_the_focus_is() {
        assert_eq!(resolve(&key("cmd-d"), IN_TERMINAL), Some(SplitRight));
        assert_eq!(resolve(&key("cmd-c"), IN_TERMINAL), Some(Copy));
        assert_eq!(resolve(&key("cmd-q"), IN_TERMINAL), Some(Quit));
        assert_eq!(resolve(&key("cmd-shift-d"), IN_TERMINAL), Some(SplitDown));
        // Resizing takes Control-Shift-H from the terminal: the space is the nearer binding.
        assert_eq!(resolve(&key("ctrl-shift-h"), IN_TERMINAL), Some(ResizeLeft));
        assert_eq!(resolve(&key("cmd-c"), &[Scope::Space, Scope::App]), None, "copy is a terminal's");
        assert_eq!(resolve(&key("cmd-x"), IN_TERMINAL), None);
        // ⇧⌘] is a tab's, ⌘] still goes forward.
        assert_eq!(resolve(&key("cmd-}"), IN_TERMINAL), Some(NextTab));
        assert_eq!(resolve(&key("cmd-]"), IN_TERMINAL), Some(GoForward));
        assert_eq!(resolve(&key("ctrl-tab"), IN_TERMINAL), Some(NextTab));
    }

    #[test]
    fn keys_are_written_the_way_macos_writes_them() {
        assert_eq!(shown(Confirm), "\u{2318}\u{21B5}");
        assert_eq!(shown(Cancel), "esc");
        assert_eq!(shown(SplitDown), "\u{21E7}\u{2318}D", "modifiers in the system's order");
        assert_eq!(shown(ResizeLeft), "\u{2303}\u{21E7}H");
        assert_eq!(shown(MoveTaskLeft), "\u{2325}\u{2190}");
        assert_eq!(shown(Board1), "\u{2318}1");
        assert_eq!(shown(EvenOut), "\u{2303}\u{21E7}\u{2318}=");
        assert_eq!(
            (shown(OpenSelected), shown(DeleteSelected)),
            ("\u{21B5}".into(), "\u{2318}\u{232B}".into()),
            "the task menu writes them"
        );
        assert_eq!(shown(NewTab), "\u{2318}T");
        assert_eq!(shown(OpenFile), "\u{2318}O");
        assert_eq!((shown(ShowTaskFile), shown(TogglePreview)), ("\u{21E7}\u{2318}E".into(), "\u{2318}E".into()));
    }

    #[test]
    fn the_scopes_offered_are_those_on_the_way_to_the_keyboard_innermost_first() {
        let contexts = |names: &[&str]| names.iter().map(|name| KeyContext::parse(name).unwrap()).collect::<Vec<_>>();
        assert_eq!(
            scopes_where(&contexts(&["Workspace", "Space", "Markdown"])),
            [Scope::Markdown, Scope::Space, Scope::App],
            "the task file's own, not the diff's"
        );
        assert_eq!(scopes_where(&contexts(&["Space", "Terminal"])), [Scope::Terminal, Scope::Space, Scope::App]);
        assert_eq!(scopes_where(&contexts(&["Board"])), [Scope::Board, Scope::App]);
        assert_eq!(scopes_where(&[]), [Scope::App], "the app's, wherever");
    }

    #[test]
    fn in_text_command_up_is_the_text_s_top_elsewhere_the_board() {
        let in_task_file = [Scope::Text, Scope::Markdown, Scope::Space, Scope::App];
        assert_eq!(resolve(&key("cmd-up"), &in_task_file), Some(TextTop));
        assert_eq!(resolve(&key("cmd-up"), &[Scope::Markdown, Scope::Space, Scope::App]), Some(GoUp), "a preview");
        assert_eq!(resolve(&key("cmd-up"), IN_TERMINAL), Some(GoUp));
        let contexts = [KeyContext::parse("Space").unwrap(), KeyContext::parse("Input mode=editor").unwrap()];
        assert_eq!(scopes_where(&contexts), [Scope::Text, Scope::Space, Scope::App], "gpui-base's text");
        // GPUI ranks a binding with no context (the app's) with the innermost: of two, the later
        // bound wins, so the text's comes after the app's.
        let at = |command| DEFAULTS.iter().position(|binding| binding.command == command);
        assert!(at(TextTop) > at(GoUp));
    }

    #[test]
    fn the_innermost_scope_wins() {
        // Not in the defaults, but the rule every later key relies on.
        let inner = effective(&[bind(Copy, "cmd-k", Scope::Terminal), bind(Quit, "cmd-k", Scope::App)], &[]);
        assert_eq!(resolve_in(&inner, &key("cmd-k"), IN_TERMINAL), Some(Copy));
        assert_eq!(resolve_in(&inner, &key("cmd-k"), &[Scope::App]), Some(Quit));
    }
}
