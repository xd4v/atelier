//! ⌘-click in a file's text and in a markdown preview, as in a terminal (David, 9 December 2026):
//! the URL, path or task under the pointer, found as a terminal finds it
//! (`atelier_terminal::links`, the disk asked off the UI thread), opened as a terminal opens it: a
//! URL in the browser, a folder in Finder, a file in a tab beside (the space opens it, `OpenFile`),
//! a task's space in the window (`OpenTask`).

use std::ops::Range;
use std::path::{Path, PathBuf};

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use atelier_core::task::TaskId;
use atelier_core::task_names::TaskNames;
use atelier_terminal::links::{self, Opens};
use gpui::{App, Context, Entity, EventEmitter, Task, WeakEntity, Window};
use gpui_base::input::{DefinitionProvider, EditorState, Rope, RopeExt};

use crate::board::OpenTask;
use crate::terminal_view::OpenFile;
use crate::vault_model::VaultModel;

/// What opens what a link names: a space (a file beside, a task's space in the window).
pub trait Opener: EventEmitter<OpenFile> + EventEmitter<OpenTask> {}

impl<V: EventEmitter<OpenFile> + EventEmitter<OpenTask>> Opener for V {}

/// Opens what a link names: a folder in Finder, a URL in the browser, a file beside (the space), a
/// task's space in the window (as Go to does).
pub fn open<V: Opener>(opens: &Opens, cx: &mut Context<V>) {
    match opens {
        Opens::Folder(path) => cx.open_with_system(path),
        Opens::Url(url) => cx.open_url(url),
        Opens::File { path, line, column } => cx.emit(OpenFile { path: path.clone(), line: *line, column: *column }),
        Opens::Task(id) => {
            if let Ok(id) = TaskId::parse(id) {
                cx.emit(OpenTask(id));
            }
        }
    }
}

/// The tasks a name in text may be (decisions.md §6, ⌘-click a task's id): the vault's names as
/// last taken, and the board a bare id on several boards is read from. Read off the UI thread.
#[derive(Clone, Debug, Default)]
pub struct Tasks {
    names: Arc<TaskNames>,
    board: Option<String>,
}

impl Tasks {
    /// The task `written` names, by its id.
    pub fn find(&self, written: &str) -> Option<String> {
        self.names.find(written, self.board.as_deref()).map(|id| id.to_string())
    }
}

/// The same names taken, read from the same board: they find the same tasks.
impl PartialEq for Tasks {
    fn eq(&self, other: &Tasks) -> bool {
        Arc::ptr_eq(&self.names, &other.names) && self.board == other.board
    }
}

/// Where a view's text finds its tasks: the vault shown, and the task the view is part of (in a
/// space, its task's), whose board a bare id is read from.
#[derive(Clone)]
pub struct TaskScope {
    pub model: Entity<VaultModel>,
    pub task: Option<TaskId>,
}

impl TaskScope {
    /// Its tasks as they are now: an `Arc` taken, the names walked only after the vault changed.
    pub fn tasks(&self, cx: &App) -> Tasks {
        let model = self.model.read(cx);
        let board = self.task.as_ref().and_then(|task| model.vault().board_of(task)).map(String::from);
        Tasks { names: model.task_names(), board }
    }
}

/// Where a path a file names is looked for: its own folder, then (the task file's) each of the
/// task's copies of its repos, the folders of its task folder (David, 9 December 2026: the task
/// file names the repo's paths); and the tasks a name may be.
#[derive(Clone, Debug, Default)]
pub struct Folders {
    pub file: Option<PathBuf>,
    pub copies: Option<PathBuf>,
    pub tasks: Option<Tasks>,
}

impl Folders {
    /// A file's: its own folder.
    pub fn of(path: &Path) -> Folders {
        Folders { file: path.parent().map(Path::to_path_buf), copies: None, tasks: None }
    }

    /// The task `written` names, if any is known.
    fn task(&self, written: &str) -> Option<String> {
        self.tasks.as_ref()?.find(written)
    }

    /// Each, in order: the disk read, so off the UI thread.
    fn each(&self) -> Vec<PathBuf> {
        let mut each: Vec<PathBuf> = self.file.iter().cloned().collect();
        if let Some(copies) = &self.copies {
            let mut found: Vec<PathBuf> = std::fs::read_dir(copies)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect();
            found.sort();
            each.push(copies.clone());
            each.extend(found);
        }
        each
    }
}

/// What character `index` of `text` opens, looked for in `folders` in turn: `address` if a link
/// holds it, else a markdown link written there, else the URL or path there. Reads the disk.
pub fn opens(text: &str, index: usize, address: Option<&str>, folders: &Folders) -> Option<Opens> {
    let home = std::env::home_dir();
    let home = home.as_deref();
    let each = folders.each();
    let tried = tried(&each);
    match address {
        Some(address) => {
            tried.iter().find_map(|folder| links::opens_address(address, *folder, home, links::kind_on_disk))
        }
        None => found_in(text, index, &tried, home, folders).map(|(_, opens)| opens),
    }
}

/// What character `index` of `text` opens, and where it is in characters: a markdown link written
/// there, else the URL or path there, looked for in `folders` in turn. Reads the disk.
pub fn found(text: &str, index: usize, folders: &Folders) -> Option<(Range<usize>, Opens)> {
    let home = std::env::home_dir();
    let each = folders.each();
    found_in(text, index, &tried(&each), home.as_deref(), folders)
}

/// The URLs and paths written plain in `text` that are there, for a document read whole: where
/// each is (bytes) and what it opens. Reads the disk.
pub fn written(text: &str, folders: &Folders) -> Vec<(Range<usize>, Opens)> {
    let home = std::env::home_dir();
    let each = folders.each();
    let task = |written: &str| folders.task(written);
    links::all_in_text(text, &tried(&each), home.as_deref(), links::kind_on_disk, task)
        .into_iter()
        .map(|link| (bytes(text, link.chars), link.opens))
        .collect()
}

/// Where characters `chars` of `text` are, in bytes.
pub fn bytes(text: &str, chars: Range<usize>) -> Range<usize> {
    let at = |char: usize| text.char_indices().nth(char).map_or(text.len(), |(at, _)| at);
    at(chars.start)..at(chars.end)
}

/// The folders a path is looked for in, in turn; none known, a path read alone (`~/`, absolute).
fn tried(each: &[PathBuf]) -> Vec<Option<&Path>> {
    match each.is_empty() {
        true => vec![None],
        false => each.iter().map(|folder| Some(folder.as_path())).collect(),
    }
}

fn found_in(
    text: &str,
    index: usize,
    tried: &[Option<&Path>],
    home: Option<&Path>,
    folders: &Folders,
) -> Option<(Range<usize>, Opens)> {
    match markdown_link_at(text, index) {
        Some((chars, address)) => tried
            .iter()
            .find_map(|folder| links::opens_address(address, *folder, home, links::kind_on_disk))
            .map(|opens| (chars, opens)),
        // A path in any folder ahead of a task: a task is what no folder has.
        None => tried
            .iter()
            .find_map(|folder| links::find_in_text(text, index, *folder, home, links::kind_on_disk, |_| None))
            .or_else(|| links::find_in_text(text, index, None, home, |_| None, |written| folders.task(written)))
            .map(|link| (link.chars, link.opens)),
    }
}

/// The line of `text` holding byte `offset`, and the character of it there.
fn line_at(text: &str, offset: usize) -> (&str, usize) {
    let offset = offset.min(text.len());
    let start = text[..offset].rfind('\n').map_or(0, |at| at + 1);
    let end = text[offset..].find('\n').map_or(text.len(), |at| offset + at);
    (&text[start..end], text[start..offset].chars().count())
}

/// A click let go of in a file's text: with ⌘ held, and not a drag that selected text, the link
/// where it put the cursor opened (`open_at_cursor`).
/// The markdown link (`[text](address)`) holding character `index` of `line`, its text or its
/// address: where it is, in characters, and its address.
fn markdown_link_at(line: &str, index: usize) -> Option<(Range<usize>, &str)> {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut at = 0;
    while at < chars.len() {
        if chars[at].1 != '[' {
            at += 1;
            continue;
        }
        // `[text](address)`: the text's own `]` right before `(`, then the `)` that closes it.
        let close = (at + 1..chars.len()).find(|&i| chars[i].1 == ']')?;
        let opens = chars.get(close + 1).is_some_and(|(_, c)| *c == '(');
        let end = (close + 2..chars.len()).find(|&i| chars[i].1 == ')').filter(|_| opens);
        let Some(end) = end else {
            at = close + 1;
            continue;
        };
        if (at..=end).contains(&index) {
            let address = line[chars[close + 1].0 + 1..chars[end].0].trim();
            return (!address.is_empty()).then_some((at..end + 1, address));
        }
        at = end + 1;
    }
    None
}

/// A file's links in its editor, as a terminal's (David, 9 December 2026): ⌘ held over one, the
/// editor underlines it with a pointing hand (its go-to-definition, the link the definition
/// found), and a ⌘-press opens it.
pub struct EditorLinks {
    /// Where its paths are looked for, the file's own folder following the file shown.
    folders: Rc<RefCell<Folders>>,
    /// Where its tasks are, once its space says.
    tasks: Rc<RefCell<Option<TaskScope>>>,
    /// A ⌘-press opened the link: its release does not open it again.
    opened: Rc<Cell<bool>>,
    /// What the link under the pointer opens, once found: for tests.
    #[cfg(test)]
    found: Rc<RefCell<Option<Opens>>>,
}

impl EditorLinks {
    /// `editor`'s links, looked for in `folders`, opened for `owner` (`open`).
    pub fn attach<V: Opener>(
        editor: &Entity<EditorState>,
        folders: Folders,
        owner: WeakEntity<V>,
        cx: &mut App,
    ) -> EditorLinks {
        let (found, opened) = (Rc::new(RefCell::new(None)), Rc::new(Cell::new(false)));
        let (folders, tasks) = (Rc::new(RefCell::new(folders)), Rc::new(RefCell::new(None)));
        let provider = Linked { folders: folders.clone(), tasks: tasks.clone(), found: found.clone() };
        let (said, kept) = (opened.clone(), found.clone());
        editor.update(cx, |editor, _| {
            let lsp = editor.lsp_mut();
            lsp.definition_provider = Some(Rc::new(provider));
            lsp.show_document = Some(Rc::new(move |_, _, cx| {
                if let Some(opens) = kept.borrow().clone() {
                    let _ = owner.update(cx, |_, cx| open(&opens, cx));
                    said.set(true);
                }
                true
            }));
        });
        EditorLinks {
            folders,
            tasks,
            opened,
            #[cfg(test)]
            found,
        }
    }

    /// What the link under the pointer opens, if one was found there.
    #[cfg(test)]
    pub fn pointed(&self) -> Option<Opens> {
        self.found.borrow().clone()
    }

    /// Where its paths are looked for, and its tasks as they are now.
    pub fn folders(&self, cx: &App) -> Folders {
        with_tasks(&self.folders.borrow(), self.tasks.borrow().as_ref(), cx)
    }

    /// Another file shown: its paths looked for from there.
    pub fn set_folders(&self, folders: Folders) {
        self.folders.replace(folders);
    }

    /// Its tasks are `scope`'s.
    pub fn set_tasks(&self, scope: Option<TaskScope>) {
        self.tasks.replace(scope);
    }

    /// Where its tasks are, if its space said.
    #[cfg(test)]
    pub fn tasks(&self) -> Option<TaskScope> {
        self.tasks.borrow().clone()
    }

    /// The editor let go of with ⌘ held and nothing selected: what the cursor is on opens, unless
    /// its press opened it (a click quicker than the pointer's link was found).
    pub fn released<V: Opener>(&self, event: &gpui::MouseUpEvent, editor: &Entity<EditorState>, cx: &mut Context<V>) {
        if self.opened.replace(false) {
            return;
        }
        if event.modifiers.platform && editor.read(cx).selected_range().is_empty() {
            open_at_cursor(editor, self.folders(cx), cx);
        }
    }
}

/// ⌘ pressed or let go with the pointer still: the editor looks again at what is under it, as it
/// does when the pointer moves (its go-to-definition asks only then).
pub fn command_changed(event: &gpui::ModifiersChangedEvent, window: &mut Window, cx: &mut App) {
    let moved =
        gpui::MouseMoveEvent { position: window.mouse_position(), pressed_button: None, modifiers: event.modifiers };
    // After this event, not inside its dispatch.
    window.defer(cx, move |window, cx| {
        window.dispatch_event(gpui::PlatformInput::MouseMove(moved), cx);
    });
}

/// `folders`, with `scope`'s tasks as they are now.
fn with_tasks(folders: &Folders, scope: Option<&TaskScope>, cx: &App) -> Folders {
    Folders { tasks: scope.map(|scope| scope.tasks(cx)), ..folders.clone() }
}

/// The editor's definitions are the link under the pointer, what it opens kept for its ⌘-press.
struct Linked {
    folders: Rc<RefCell<Folders>>,
    tasks: Rc<RefCell<Option<TaskScope>>>,
    found: Rc<RefCell<Option<Opens>>>,
}

impl DefinitionProvider for Linked {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<gpui::Result<Vec<lsp_types::LocationLink>>> {
        let position = text.offset_to_position(offset);
        let line = text.slice_line(position.line as usize).to_string();
        let index = position.character as usize;
        let folders = with_tasks(&self.folders.borrow(), self.tasks.borrow().as_ref(), cx);
        // The disk, off the UI thread.
        let finding = cx.background_executor().spawn(async move { found(line.trim_end(), index, &folders) });
        let kept = self.found.clone();
        cx.spawn(async move |_| {
            let found = finding.await;
            let link = found.as_ref().map(|(chars, _)| location(position.line, chars));
            kept.replace(found.map(|(_, opens)| opens));
            Ok(link.into_iter().collect())
        })
    }
}

/// A link on `line` at `chars`, as the editor's definition: where it is is what it underlines;
/// where it goes is Atelier's to say, kept beside it.
fn location(line: u32, chars: &Range<usize>) -> lsp_types::LocationLink {
    let at = |character: usize| lsp_types::Position { line, character: character as u32 };
    let origin = lsp_types::Range { start: at(chars.start), end: at(chars.end) };
    lsp_types::LocationLink {
        origin_selection_range: Some(origin),
        target_uri: "atelier:link".parse().expect("a URI"),
        target_range: origin,
        target_selection_range: origin,
    }
}

/// ⌘-click in a file's text: the link where the click put its cursor, found off the UI thread
/// (paths under `folder`, the file's), opened; nothing there, nothing.
pub fn open_at_cursor<V: Opener>(editor: &Entity<EditorState>, folders: Folders, cx: &mut Context<V>) {
    let editor = editor.read(cx);
    let text = editor.value();
    let (line, index) = line_at(&text, editor.cursor());
    let line = line.to_string();
    let finding = cx.background_executor().spawn(async move { opens(&line, index, None, &folders) });
    cx.spawn(async move |this, cx| {
        if let Some(opens) = finding.await {
            let _ = this.update(cx, |_, cx| open(&opens, cx));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_markdown_link_is_read_where_its_text_or_its_address_is() {
        let line = "see [the plan](docs/plan.md) or [x](https://a.b/c)";
        assert_eq!(markdown_link_at(line, 6), Some((4..28, "docs/plan.md")), "on its text: the whole link");
        assert_eq!(markdown_link_at(line, 18), Some((4..28, "docs/plan.md")), "on its address");
        assert_eq!(markdown_link_at(line, 33), Some((32..50, "https://a.b/c")));
        assert_eq!(markdown_link_at(line, 1), None, "outside any");
        assert_eq!(markdown_link_at(line, 29), None, "between two");
        assert_eq!(markdown_link_at("a [b] c (d)", 3), None, "a bracket not followed by its address");
        assert_eq!(markdown_link_at("é [plan](p.md)", 4), Some((2..14, "p.md")), "characters, not bytes");
    }

    #[test]
    fn a_cursor_is_read_as_its_line_and_its_character_in_it() {
        let text = "first\nsee docs/plan.md\nlast";
        assert_eq!(line_at(text, 10), ("see docs/plan.md", 4), "on its second line, its fifth character");
        assert_eq!(line_at(text, 0), ("first", 0));
        assert_eq!(line_at(text, text.len()), ("last", 4), "at the very end");
        assert_eq!(line_at("café plan", 6), ("café plan", 5), "characters, not bytes");
    }
}
