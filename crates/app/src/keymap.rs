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
    NewAgentTab,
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
    NewTask,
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
    MoveOn,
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
    /// The task file's pane, editing or previewing it.
    TaskFile,
}

impl Scope {
    pub const ALL: [Scope; 10] = [
        Scope::App,
        Scope::Board,
        Scope::Space,
        Scope::Terminal,
        Scope::Form,
        Scope::Dialog,
        Scope::Palette,
        Scope::Diff,
        Scope::Check,
        Scope::TaskFile,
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
            Scope::TaskFile => Some("TaskFile"),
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
    bind(Command::NewAgentTab, "alt-cmd-t", Scope::Space),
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
    bind(Command::Paste, "cmd-v", Scope::Terminal),
    bind(Command::ClearPane, "cmd-k", Scope::Terminal),
    bind(Command::ClearScreen, "cmd-shift-k", Scope::Terminal),
    // tasks
    bind(Command::NewTask, "cmd-n", Scope::App),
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
    bind(Command::TogglePreview, "cmd-e", Scope::TaskFile),
    bind(Command::MoveOn, "cmd-enter", Scope::Space),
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
pub const KEYLESS: &[(Command, Scope)] = &[(Command::SyncNow, Scope::App)];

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
            GoForward => "Go forward",
            MoveTaskLeft => "Move task left",
            MoveTaskRight => "Move task right",
            SplitRight => "Split pane right",
            SplitDown => "Split pane down",
            CloseTab => "Close tab",
            EvenOut => "Even out splits",
            RenameTab => "Rename tab",
            NewTab => "New tab",
            NewAgentTab => "New agent tab",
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
            ClearScreen => "Clear screen",
            NewTask => "New task",
            NextWaiting => "Go to what waits on you",
            Settings => "Settings",
            SyncNow => "Sync now",
            ShowTaskFile => "Show task file",
            ShowDiff => "Diff",
            TogglePreview => "Edit or preview",
            SendSelection => "Send selection to agent",
            SendOutput => "Send output to agent",
            MoveOn => "Move to next status",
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
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Settings › Shortcuts (M5.5) asks what a key does; until then, the tests")
)]
pub fn resolve(keystroke: &Keystroke, scopes: &[Scope]) -> Option<Command> {
    resolve_in(DEFAULTS, keystroke, scopes)
}

#[cfg_attr(not(test), expect(dead_code, reason = "see `resolve`"))]
fn resolve_in(bindings: &[Binding], keystroke: &Keystroke, scopes: &[Scope]) -> Option<Command> {
    // A pressed key also carries the character it types; a binding is its modifiers and key.
    let matches = |binding: &Binding| {
        Keystroke::parse(binding.keys)
            .is_ok_and(|keys| keys.modifiers == keystroke.modifiers && keys.key == keystroke.key)
    };
    scopes.iter().find_map(|scope| bindings.iter().find(|b| b.scope == *scope && matches(b)).map(|b| b.command))
}

/// The keys of `command`, as a screen writes them (`⌘↵`, `esc`), from the table: a rebound key
/// relabels every place that says it.
pub fn shown(command: Command) -> String {
    let Some(keys) = DEFAULTS.iter().find(|binding| binding.command == command).map(|binding| binding.keys) else {
        return String::new();
    };
    let Ok(keystroke) = Keystroke::parse(keys) else { return keys.to_string() };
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

/// GPUI's bindings for the table, each command turned into its action.
pub fn key_bindings(action: impl Fn(Command) -> Box<dyn Action>, cx: &App) -> Vec<KeyBinding> {
    DEFAULTS
        .iter()
        .map(|binding| {
            let context = binding
                .scope
                .context()
                .map(|context| Rc::new(KeyBindingContextPredicate::parse(context).expect("a scope's context parses")));
            KeyBinding::load(binding.keys, action(binding.command), context, false, None, cx)
                .expect("every default parses")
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
            (NewAgentTab, "alt-cmd-t", Scope::Space),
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
            (ClearScreen, "cmd-shift-k", Scope::Terminal),
            (NewTask, "cmd-n", Scope::App),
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
            (TogglePreview, "cmd-e", Scope::TaskFile),
            (SendSelection, "cmd-l", Scope::Diff),
            (SendOutput, "cmd-l", Scope::Check),
            (MoveOn, "cmd-enter", Scope::Space),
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
        // ⇧⌘] and ⇧⌘[ step through tabs too: a second key for the same command.
        let also = [(NextTab, "cmd-}"), (PreviousTab, "cmd-{")];
        for (command, keys_) in also {
            assert!(DEFAULTS.iter().any(|b| b.command == command && b.keys == keys_), "{command:?}");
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
        assert_eq!(shown(NewAgentTab), "\u{2325}\u{2318}T");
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
            scopes_where(&contexts(&["Workspace", "Space", "TaskFile"])),
            [Scope::TaskFile, Scope::Space, Scope::App],
            "the task file's own, not the diff's"
        );
        assert_eq!(scopes_where(&contexts(&["Space", "Terminal"])), [Scope::Terminal, Scope::Space, Scope::App]);
        assert_eq!(scopes_where(&contexts(&["Board"])), [Scope::Board, Scope::App]);
        assert_eq!(scopes_where(&[]), [Scope::App], "the app's, wherever");
    }

    #[test]
    fn the_innermost_scope_wins() {
        // Not in the defaults, but the rule every later key relies on.
        let inner = [bind(Copy, "cmd-k", Scope::Terminal), bind(Quit, "cmd-k", Scope::App)];
        assert_eq!(resolve_in(&inner, &key("cmd-k"), IN_TERMINAL), Some(Copy));
        assert_eq!(resolve_in(&inner, &key("cmd-k"), &[Scope::App]), Some(Quit));
    }
}
