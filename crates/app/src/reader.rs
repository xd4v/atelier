//! The file reader (decisions.md §6 Space, §18 item 12, `mockups/atelier-file-reader.html`): a file
//! ⌘-clicked in a terminal, in a tab beside it, at the line asked for, following the file live as
//! an agent changes it. Since tabs (`atelier-tabs`) it is editable: `*` until ⌘S saves it, and
//! never written over an agent's change unless you say so.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use atelier_core::drafts;
use atelier_core::watch::Watcher;
use atelier_terminal::wakeup::Wakeup;
use gpui::Subscription;
use gpui::{
    App, AppContext, Bounds, Context, Edges, Entity, FocusHandle, Focusable, ImageFormat, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, RenderImage, ShapedLine, SharedString, StatefulInteractiveElement,
    Styled, Task, TextRun, TextStyle, Window, div, point, px, size,
};
use gpui_base::input::{Editor, EditorLineNumberRenderer, EditorState, InputEditorStyle, InputEvent};

use crate::keymap::{Command, shown};

use crate::images::{self, Decoded};
use crate::pane;
use crate::preview::{self, Previewed, TogglePreview};
use crate::theme::{colour, layout, space, terminal, text};

/// The largest file the reader loads: past it, it says how large and offers Finder. Reading and
/// laying out a huge log would stall opening, which must feel instant.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// What the reader can show of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// An image file (`images::format_of`): shown at its size on this screen, shrunk to fit.
    Image(Arc<[u8]>, ImageFormat),
    /// Bytes that are neither text nor an image (a binary).
    NotText,
    TooLarge(u64),
    Gone,
    Unreadable(String),
}

/// Whether bytes are text to show: UTF-8, with no NUL (which no text file holds).
pub fn classify(bytes: Vec<u8>) -> Content {
    if let Some(format) = images::format_of(&bytes) {
        return Content::Image(bytes.into(), format);
    }
    if bytes.contains(&0) {
        return Content::NotText;
    }
    String::from_utf8(bytes).map_or(Content::NotText, Content::Text)
}

/// Reads a file for the reader: bounded, then classified. Disk work: off the UI thread.
pub fn read(path: &Path) -> Content {
    let unreadable = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => Content::Gone,
        _ => Content::Unreadable(e.to_string()),
    };
    match std::fs::metadata(path) {
        Err(e) => return unreadable(e),
        Ok(metadata) if metadata.is_dir() => return Content::Unreadable("it is a folder".into()),
        Ok(metadata) if metadata.len() > MAX_BYTES => return Content::TooLarge(metadata.len()),
        Ok(_) => {}
    }
    std::fs::read(path).map_or_else(unreadable, classify)
}

/// The 0-based place a `line:column` (1-based, as compilers write them) opens at.
pub fn place(line: Option<u32>, column: Option<u32>) -> (u32, u32) {
    let zero_based = |n: Option<u32>| n.unwrap_or(1).saturating_sub(1);
    (zero_based(line), zero_based(column))
}

/// Reads of a file that changes often (an agent writing a log): one in flight at a time, and at
/// most one more after it, however many changes came meanwhile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reads {
    in_flight: bool,
    again: bool,
}

impl Reads {
    /// A read is wanted: whether to start one now.
    pub fn ask(&mut self) -> bool {
        if self.in_flight {
            self.again = true;
            return false;
        }
        self.in_flight = true;
        true
    }

    /// The read in flight is done: whether to start another now.
    pub fn done(&mut self) -> bool {
        self.in_flight = std::mem::take(&mut self.again);
        self.in_flight
    }
}

/// The byte offset of a 0-based `line:column` (a column counts characters) in `text`, clamped
/// to the line's end and the text's end.
pub fn offset_of(text: &str, line: u32, column: u32) -> usize {
    let mut start = 0;
    for (index, row) in text.split_inclusive('\n').enumerate() {
        if index == line as usize {
            let row = row.strip_suffix('\n').unwrap_or(row);
            let within = row.char_indices().nth(column as usize).map_or(row.len(), |(at, _)| at);
            return start + within;
        }
        start += row.len();
    }
    text.len()
}

/// How far down the reader scrolls to show `line` (0-based), with `context` lines above it: the
/// lines do not wrap, so a line is a row.
pub fn scroll_for(line: u32, context: u32, row_height: f32) -> f32 {
    line.saturating_sub(context) as f32 * row_height
}

/// How the header names a file: relative to the folder it was opened from when under it, else
/// with `~` for the home folder.
pub fn title(path: &Path, folder: Option<&Path>, home: Option<&Path>) -> String {
    match folder.and_then(|folder| path.strip_prefix(folder).ok()) {
        Some(inside) if !inside.as_os_str().is_empty() => inside.display().to_string(),
        _ => atelier_core::paths::tilde(path, home),
    }
}

/// Where this Mac keeps the drafts of edits not saved when Atelier quit (`core::drafts`): set at
/// launch; none (tests, unless they set it), none kept.
pub struct DraftsDir(pub PathBuf);

impl gpui::Global for DraftsDir {}

/// A file in a pane, read-only.
pub struct ReaderView {
    path: PathBuf,
    /// Its text's links: ⌘ held over one underlines it, a ⌘-click opens it.
    links: crate::file_links::EditorLinks,
    /// The preview's link under the pointer, drawn without its underline.
    link_hovered: crate::preview::Hovered,
    /// The URLs and paths written plain in its preview, found off the UI thread.
    written: crate::preview::WrittenLinks,
    title: SharedString,
    editor: Entity<EditorState>,
    /// What the last read found; `None` until the first answers.
    content: Option<Content>,
    /// Where to put the cursor once the text is in: the place asked for.
    place: Option<(u32, u32)>,
    reads: Reads,
    /// Why the file is not followed live, if it is not: said in the header.
    not_following: Option<String>,
    /// One of two or more tabs in its pane: the strip is its header.
    in_strip: bool,
    /// Your edits, counted, and the count the disk last matched: unsaved while they differ.
    version: u64,
    saved: u64,
    saving: bool,
    /// The file changed on disk under your edit: ⌘S writes over it.
    clash: Option<String>,
    /// ⌘W was pressed on unsaved changes: the next closes without them.
    closing: bool,
    /// Whether this file's draft (an edit not saved when Atelier last quit) has been looked for.
    drafted: bool,
    /// Why the last ⌘S did not save.
    trouble: Option<String>,
    /// Its image's pixels, decoded off the UI thread, once per read; and which read that was, so a
    /// decode that finishes after a newer read is dropped.
    picture: Option<Decoded<Arc<RenderImage>>>,
    picture_read: u64,
    /// Where its image was last drawn.
    drawn: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// A markdown file showing its preview (⌘E), not its text; the preview's blocks, read again only
    /// once the text changed. Its focus while its editor is not drawn: its preview, an image, or
    /// what it says of a file it cannot show.
    preview: bool,
    blocks: Option<Rc<Vec<atelier_core::markdown::Block>>>,
    focus: FocusHandle,
    /// Its preview's selection copied: said for a moment.
    copied: crate::pane::Copied,
    /// Find's field, while its bar is open (⌘F).
    find: Option<crate::find_bar::Finder>,
    /// Its preview's scroll, so find brings the place it shows into view.
    preview_scroll: gpui::ScrollHandle,
    _edits: Subscription,
    _quit: Subscription,
    _release: Subscription,
    _watcher: Option<Watcher>,
    _follow: Option<Task<()>>,
}

impl ReaderView {
    /// A reader showing `path` at `line:column`, named `title` in its header.
    pub fn new(
        path: PathBuf,
        title: String,
        line: Option<u32>,
        column: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ReaderView {
        let editor = cx.new(|cx| {
            // ⌘F is Atelier's find bar, not the editor's own panel.
            let mut editor = EditorState::new(window, cx).line_number(true).soft_wrap(false).searchable(false);
            editor.set_readonly(true, cx);
            // YAML and markdown in colour, by the name of the file shown (`show`).
            editor.set_highlighter_factory(crate::syntax::factory(), cx);
            // The line you are on, on the selected grey: the one you were sent to, at first.
            let style = InputEditorStyle { editor_active_line: Some(colour::SELECTED.into()), ..pane::editor_style() };
            editor.set_editor_style(style);
            let (y, x) = layout::READER_PAD;
            editor.set_editor_paddings(Edges { top: px(y), bottom: px(y), left: px(x), right: px(x) });
            editor
        });
        // Only your typing says so: the editor is quiet when a read sets its text.
        let edits = cx.subscribe(&editor, |reader, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                reader.version += 1;
                reader.blocks = None;
                cx.notify();
            }
        });
        let links = crate::file_links::EditorLinks::attach(&editor, Default::default(), cx.entity().downgrade(), cx);
        let mut reader = ReaderView {
            links,
            link_hovered: None,
            written: Default::default(),
            path: PathBuf::new(),
            title: SharedString::default(),
            editor,
            content: None,
            place: None,
            reads: Reads::default(),
            not_following: None,
            in_strip: false,
            version: 0,
            saved: 0,
            saving: false,
            clash: None,
            closing: false,
            drafted: false,
            trouble: None,
            picture: None,
            picture_read: 0,
            drawn: Rc::default(),
            preview: false,
            blocks: None,
            focus: cx.focus_handle(),
            copied: crate::pane::Copied::default(),
            find: None,
            preview_scroll: gpui::ScrollHandle::new(),
            _edits: edits,
            _quit: cx.on_app_quit(|reader, cx| reader.keep_at_quit(cx)),
            // A reader gone frees its image from every window's atlas.
            _release: cx.on_release(|reader: &mut ReaderView, cx| reader.set_picture(None, cx)),
            _watcher: None,
            _follow: None,
        };
        reader.show(path, title, line, column, window, cx);
        reader
    }

    /// The file shown.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// One of two or more tabs in its pane (`true`), or alone in it, drawing its header.
    pub fn set_in_strip(&mut self, in_strip: bool, cx: &mut Context<Self>) {
        if in_strip != self.in_strip {
            self.in_strip = in_strip;
            cx.notify();
        }
    }

    /// What its tab shows: the file's name (its header, where there is room, says its path).
    pub fn face(&self) -> pane::Face {
        let name =
            self.path.file_name().map_or_else(|| self.title.clone(), |name| name.to_string_lossy().into_owned().into());
        pane::Face { label: name, dot: None, unsaved: self.unsaved() }
    }

    /// Quitting: an edit not saved is kept as a draft, off the UI thread (quitting waits for it).
    pub fn keep_at_quit(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let (Some(Content::Text(base)), true) = (&self.content, self.unsaved()) else { return Task::ready(()) };
        let Some(dir) = cx.try_global::<DraftsDir>().map(|dir| dir.0.clone()) else { return Task::ready(()) };
        let draft = drafts::Draft {
            file: self.path.clone(),
            base: base.clone(),
            text: self.editor.read(cx).value().to_string(),
        };
        // Quitting, nowhere is left to say a failure.
        cx.background_executor().spawn(async move {
            let _ = drafts::keep(&dir, &draft);
        })
    }

    /// Whether you changed it since it was read or saved.
    pub fn unsaved(&self) -> bool {
        self.version != self.saved
    }

    /// What its header says at the right, in coral, the most pressing first: a save that failed,
    /// unsaved changes ⌘W would lose, an agent's change under yours, changes it cannot follow.
    /// Nothing when all is well.
    pub fn header_right_element(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let said = |selector: &'static str, words: String| {
            div().debug_selector(move || selector.into()).ml_auto().text_color(colour::FAILED).child(words)
        };
        let (save, close) = (shown(Command::Save), shown(Command::CloseTab));
        let said = if let Some(why) = &self.trouble {
            Some(said("file-trouble", why.clone()))
        } else if self.closing && self.unsaved() {
            Some(said("unsaved-warning", format!("unsaved: {save} saves, {close} again closes without")))
        } else if let Some(clash) = &self.clash {
            Some(said("file-clash", format!("{clash}: {save} writes over it")))
        } else {
            self.not_following.as_ref().map(|why| said("not-following", format!("not following changes: {why}")))
        };
        // A markdown file: the icon to its preview, or back to its text, as the task file's.
        let switch = self.previews().then(|| {
            preview::switch(self.preview, ("file-preview", "file-edit"))
                .on_click(cx.listener(|reader, _, window, cx| reader.set_preview(!reader.preview, window, cx)))
        });
        // Its preview's selection copied, quiet, while nothing is wrong.
        let copied = said.is_none().then(|| self.copied.element()).flatten();
        if switch.is_none() && said.is_none() && copied.is_none() {
            return None;
        }
        let right = div()
            .ml_auto()
            .flex()
            .items_center()
            .gap(px(layout::PANE_ICON_GAP))
            .children(said)
            .children(copied)
            .children(switch);
        Some(right.into_any_element())
    }

    /// Whether it shows its preview, not the editor.
    pub fn previewing(&self) -> bool {
        self.preview
    }

    /// Whether it draws its editor: its text (or nothing yet), not its preview, an image, or what
    /// it says of a file it cannot show.
    fn shows_editor(&self) -> bool {
        matches!(self.content, None | Some(Content::Text(_))) && !(self.preview && self.previews())
    }

    /// Whether it can show a preview: a markdown file, read as text.
    fn previews(&self) -> bool {
        preview::is_markdown(&self.path) && matches!(self.content, Some(Content::Text(_)))
    }

    /// Shows its preview (`true`) or its text, as the task file does; a file that is not markdown
    /// stays its text. Focused before, it keeps the focus.
    pub fn set_preview(&mut self, preview: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Asked before its text is read (a tab coming back): its name says whether it will.
        if preview == self.preview || (preview && !preview::is_markdown(&self.path)) {
            return;
        }
        let focused = self.focus_handle(cx).contains_focused(window, cx);
        self.preview = preview;
        if focused {
            window.focus(&self.focus_handle(cx), cx);
        }
        // Find open: found again in what it shows now.
        self.find_changed(cx);
        cx.emit(Previewed);
        cx.notify();
    }

    /// The blocks its preview draws: read from its text, again only once it changed.
    fn preview_blocks_now(&mut self, cx: &App) -> Rc<Vec<atelier_core::markdown::Block>> {
        // Its title kept: only the task file's is in the breadcrumb.
        let text = || atelier_core::markdown::preview_file(&self.editor.read(cx).value());
        self.blocks.get_or_insert_with(|| Rc::new(text())).clone()
    }

    /// The blocks its preview draws, for tests.
    #[cfg(test)]
    pub fn preview_blocks(&self) -> Vec<atelier_core::markdown::Block> {
        self.blocks.as_deref().cloned().unwrap_or_default()
    }

    /// Where its image was last drawn, once decoded.
    #[cfg(test)]
    pub fn image_drawn(&self) -> Option<Bounds<Pixels>> {
        self.drawn.get().filter(|_| matches!(self.picture, Some(Decoded::Ready(_))))
    }

    /// Decodes an image read off the UI thread; the one shown stays until the new one is ready.
    fn decode_picture(&mut self, bytes: Arc<[u8]>, format: ImageFormat, cx: &mut Context<Self>) {
        self.picture_read += 1;
        let (read, renderer) = (self.picture_read, cx.svg_renderer());
        let decoding = cx.background_executor().spawn(async move { images::decode(&bytes, format, renderer) });
        cx.spawn(async move |reader, cx| {
            let decoded = decoding.await;
            let _ = reader.update(cx, |reader, cx| {
                if reader.picture_read == read {
                    let picture = decoded.map_or(Decoded::Failed, |(image, _)| Decoded::Ready(image));
                    reader.set_picture(Some(picture), cx);
                }
            });
        })
        .detach();
    }

    /// Shows `picture` in place of the one before, freeing that one from the atlas.
    fn set_picture(&mut self, picture: Option<Decoded<Arc<RenderImage>>>, cx: &mut App) {
        if let Some(Decoded::Ready(before)) = std::mem::replace(&mut self.picture, picture) {
            cx.drop_image(before, None);
        }
        self.drawn.set(None);
    }

    /// What changed on disk under your edit, if anything did: said in coral.
    #[cfg(test)]
    pub fn clash(&self) -> Option<&str> {
        self.clash.as_deref()
    }

    /// Stops following the file, as if its changes went unseen: for tests.
    #[cfg(test)]
    pub fn stop_following(&mut self) {
        self._follow = None;
        self._watcher = None;
    }

    /// ⌘W: whether it may close now. With unsaved changes, the first says so and the second closes
    /// without them.
    pub fn ask_to_close(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.unsaved() || self.closing {
            return true;
        }
        self.closing = true;
        cx.notify();
        false
    }

    /// ⌘S: writes your text over the file, atomically, off the UI thread; only over what was
    /// read, unless an agent's change under yours was said, when it writes over that.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(Content::Text(read)) = self.content.clone() else { return };
        if self.saving || !self.unsaved() {
            return;
        }
        let text = self.editor.read(cx).value().to_string();
        let (path, version, over) = (self.path.clone(), self.version, self.clash.is_some());
        self.saving = true;
        let writing = cx.background_executor().spawn({
            let path = path.clone();
            async move {
                let wrote = match over {
                    true => atelier_core::fs::write_atomic(&path, text.as_bytes()).map(|()| true),
                    false => atelier_core::fs::write_if_unchanged(&path, Some(&read), text.as_bytes()),
                };
                (wrote, text)
            }
        });
        cx.spawn(async move |this, cx| {
            let (wrote, text) = writing.await;
            let _ = this.update(cx, |reader, cx| reader.written(&path, wrote, text, version, cx));
        })
        .detach();
    }

    /// What a save of `version` came to: saved, refused (the file changed: said), or failed (said).
    fn written(
        &mut self,
        path: &Path,
        wrote: std::io::Result<bool>,
        text: String,
        version: u64,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        if path != self.path {
            return;
        }
        match wrote {
            Ok(true) => {
                self.content = Some(Content::Text(text));
                self.saved = version;
                (self.clash, self.trouble, self.closing) = (None, None, false);
            }
            Ok(false) => self.clash = Some("changed on disk".into()),
            Err(e) => self.trouble = Some(format!("not saved: {e}")),
        }
        cx.notify();
    }

    /// What the reader shows, for tests.
    #[cfg(test)]
    pub fn content(&self) -> Option<&Content> {
        self.content.as_ref()
    }

    /// The editor, for tests.
    #[cfg(test)]
    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// Its tasks are `scope`'s: a task its text names opens on a ⌘-click.
    pub fn set_tasks(&mut self, scope: crate::file_links::TaskScope) {
        self.links.set_tasks(Some(scope));
    }

    /// Shows another file (another ⌘-click), at its place, and follows it instead.
    pub fn show(
        &mut self,
        path: PathBuf,
        title: String,
        line: Option<u32>,
        column: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if path != self.path {
            self.links.set_folders(crate::file_links::Folders::of(&path));
            let language = crate::syntax::language_name(&path);
            self.editor.update(cx, |editor, cx| editor.set_highlighter(language, cx));
            self.path = path;
            self.title = title.into();
            self.content = None;
            self.drafted = false;
            self.follow(window, cx);
        }
        self.place = Some(place(line, column));
        self.read(window, cx);
    }

    /// What its find bar says, while it is open.
    #[cfg(test)]
    pub fn find_said(&mut self, cx: &App) -> Option<String> {
        let shown = self.shown_blocks(cx);
        let finder = self.find.as_ref()?;
        Some(finder.said(&self.editor, shown.as_deref().map(Vec::as_slice), cx))
    }

    /// The blocks its preview draws, while it shows them; `None` while its text is shown.
    fn shown_blocks(&mut self, cx: &App) -> Option<Rc<Vec<atelier_core::markdown::Block>>> {
        (self.preview && self.previews()).then(|| self.preview_blocks_now(cx))
    }

    /// ⌘F: find's bar over what it shows, its text or its preview, its field taking the keyboard.
    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            self.find = Some(crate::find_bar::Finder::new(Self::find_changed, Self::find_step, window, cx));
        }
        if let Some(finder) = &self.find {
            finder.field.focus(window, cx);
        }
        cx.notify();
    }

    /// The phrase typed, or what it shows switched: found there.
    fn find_changed(&mut self, cx: &mut Context<Self>) {
        let shown = self.shown_blocks(cx);
        let Some(finder) = &mut self.find else { return };
        finder.changed(&self.editor, shown.as_deref().map(Vec::as_slice), cx);
        cx.notify();
    }

    /// ⌘G, ⌥⌘G, Return: the next place found, or the one before.
    fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let shown = self.shown_blocks(cx);
        let Some(finder) = &mut self.find else { return };
        finder.step(forward, &self.editor, shown.as_deref().map(Vec::as_slice), cx);
        cx.notify();
    }

    /// Escape or its ×: find closes, the keyboard back where it reads or types.
    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        crate::find_bar::close_in_editor(&self.editor, cx);
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }

    /// Watches the file's folder, and reads the file again when it changes (an agent's edit).
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wakeup = Wakeup::new();
        let folder = self.path.parent().map(Path::to_path_buf);
        // Events name real paths: compared against the file's real one.
        let real = folder.as_deref().and_then(|folder| Some(folder.canonicalize().ok()?.join(self.path.file_name()?)));
        let watching = match folder.zip(real) {
            Some((folder, real)) => {
                let wakeup = wakeup.clone();
                Watcher::new(&folder, move |events| {
                    if events.iter().any(|event| event.rescan || event.path == real) {
                        wakeup.signal();
                    }
                })
                .map_err(|e| e.to_string())
            }
            None => Err("its folder is not there".into()),
        };
        let (watcher, not_following) = match watching {
            Ok(watcher) => (Some(watcher), None),
            Err(why) => (None, Some(why)),
        };
        self.not_following = not_following;
        self._follow = watcher.is_some().then(|| {
            cx.spawn_in(window, async move |this, cx| {
                while wakeup.wait().await {
                    let again = this.update_in(cx, |reader, window, cx| reader.read(window, cx));
                    if again.is_err() {
                        return;
                    }
                }
            })
        });
        self._watcher = watcher;
    }

    /// Reads the file off the UI thread; the answer is shown, at its place if one is waiting, else
    /// where you were in it.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reads.ask() {
            self.start_read(window, cx);
        }
    }

    fn start_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        // The first read takes back the file's draft, if Atelier quit on an edit of it.
        let drafts = (!std::mem::replace(&mut self.drafted, true))
            .then(|| cx.try_global::<DraftsDir>().map(|dir| dir.0.clone()))
            .flatten();
        let read = cx.background_executor().spawn({
            let path = path.clone();
            async move { (read(&path), drafts.and_then(|dir| drafts::take(&dir, &path))) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let (content, draft) = read.await;
            let _ = this.update_in(cx, |reader, window, cx| {
                reader.apply(&path, content, window, cx);
                if let Some(draft) = draft {
                    reader.restore(draft, window, cx);
                }
                // Changes came while it read: once more, for all of them.
                if reader.reads.done() {
                    reader.start_read(window, cx);
                }
            });
        })
        .detach();
    }

    /// Shows what a read of `path` found, unless the reader moved on to another file meanwhile.
    fn apply(&mut self, path: &Path, content: Content, window: &mut Window, cx: &mut Context<Self>) {
        if path != self.path {
            return;
        }
        // The keyboard in its text, which this content will not draw (the file gone, an image): on
        // what is drawn instead, or its keys, ⌘W included, reach nothing.
        let typing = self.editor.read(cx).focus_handle(cx).is_focused(window);
        let drawn_as_text = matches!(content, Content::Text(_));
        if typing && !drawn_as_text {
            window.focus(&self.focus, cx);
        }
        // Under your edit, the text stays yours: a change that is not yours is said, one that is
        // (your own save, read back) makes it saved.
        if let (Content::Text(text), true) = (&content, self.unsaved()) {
            let yours = self.editor.read(cx).value() == text.as_str();
            if yours {
                self.saved = self.version;
                self.content = Some(content);
            } else if self.content.as_ref() != Some(&content) {
                self.clash = Some("changed on disk".into());
            }
            self.go_to_place(cx);
            cx.notify();
            return;
        }
        if let Content::Text(text) = &content
            && self.content.as_ref() != Some(&content)
        {
            self.blocks = None;
            let text = text.clone();
            self.editor.update(cx, |editor, cx| {
                // An agent's edit: the text changes under you, and you stay where you were.
                let (scroll, selected) = (editor.scroll_offset(), editor.selected_range());
                editor.set_value(text.clone(), window, cx);
                let selected = within(&text, selected.start)..within(&text, selected.end);
                editor.set_selected_range(selected, cx);
                editor.set_scroll_offset(scroll, cx);
            });
        }
        match &content {
            Content::Image(bytes, format) => self.decode_picture(bytes.clone(), *format, cx),
            _ => {
                // Any decode still running is for a read before this one.
                self.picture_read += 1;
                self.set_picture(None, cx);
            }
        }
        // Text is yours to edit; what is not text is only said.
        let editable = matches!(content, Content::Text(_));
        self.editor.update(cx, |editor, cx| editor.set_readonly(!editable, cx));
        self.content = Some(content);
        self.go_to_place(cx);
        cx.notify();
    }

    /// An edit not saved when Atelier quit, back as it was: unsaved, over what the file held then;
    /// a file changed since is said, as a change under your edit is.
    fn restore(&mut self, draft: drafts::Draft, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Content::Text(now)) = &self.content else { return };
        // Saved since, as it was (in another editor): nothing is left to bring back.
        if *now == draft.text {
            return;
        }
        if *now != draft.base {
            self.clash = Some("changed on disk".into());
        }
        self.content = Some(Content::Text(draft.base));
        self.editor.update(cx, |editor, cx| editor.set_value(draft.text, window, cx));
        self.blocks = None;
        self.version = self.saved + 1;
        cx.notify();
    }

    /// The place asked for, scrolled to with a few lines above it, before the first frame: the
    /// editor's own scrolling needs a layout of the new text, a frame late.
    fn go_to_place(&mut self, cx: &mut Context<Self>) {
        if let (Some((line, column)), Some(Content::Text(read))) = (self.place, &self.content) {
            self.place = None;
            // What is shown: what was read, unless you changed it (a copy, then only).
            let at = match self.unsaved() {
                true => offset_of(&self.editor.read(cx).value(), line, column),
                false => offset_of(read, line, column),
            };
            let top = scroll_for(line, layout::READER_CONTEXT_LINES, terminal::ROW_HEIGHT);
            self.editor.update(cx, |editor, cx| {
                editor.set_selected_range(at..at, cx);
                editor.set_scroll_offset(gpui::point(px(0.), px(-top)), cx);
            });
        }
    }
}

/// `offset` within `text`, at a character boundary.
fn within(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// The reader's line numbers: the quiet grey, the line you are on a step brighter.
struct Gutter;

impl EditorLineNumberRenderer for Gutter {
    fn measure_line_numbers(&self, digits: usize, body: &TextStyle, window: &Window) -> (Pixels, Pixels) {
        let (width, _) = ().measure_line_numbers(digits, body, window);
        (width, px(layout::READER_GUTTER_GAP))
    }

    fn shape_line_number(&self, number: usize, active: bool, body: &TextStyle, window: &Window, _: &App) -> ShapedLine {
        let label: SharedString = number.to_string().into();
        let colour = if active { colour::TEXT_SECONDARY } else { colour::QUIET };
        let run = TextRun {
            len: label.len(),
            font: body.font(),
            color: colour.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window.text_system().shape_line(label, body.font_size.to_pixels(window.rem_size()), &[run], None)
    }
}

impl gpui::EventEmitter<Previewed> for ReaderView {}
/// ⌘-click on a file's path in it: the space opens it beside, as a terminal's.
impl gpui::EventEmitter<crate::terminal_view::OpenFile> for ReaderView {}

impl gpui::EventEmitter<crate::board::OpenTask> for ReaderView {}

impl Focusable for ReaderView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        // Its editor's only while it draws it: the keyboard on what is not drawn reaches nothing,
        // ⌘W included (a file whose folder went).
        if self.shows_editor() { self.editor.read(cx).focus_handle(cx) } else { self.focus.clone() }
    }
}

impl Render for ReaderView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // In a strip of tabs, the strip says all this.
        let header = (!self.in_strip)
            .then(|| pane::header().child(pane::name(self.title.clone())).children(self.header_right_element(cx)));
        let name = self.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        // What cannot be shown is said, with Finder to take it from there.
        let said = match &self.content {
            Some(Content::NotText) => Some((format!("{name} is not text"), false, true)),
            Some(Content::Image(..)) if matches!(self.picture, Some(Decoded::Failed)) => {
                Some((format!("{name} could not be shown"), false, true))
            }
            Some(Content::TooLarge(bytes)) => {
                Some((format!("{name} is too large to read here ({})", megabytes(*bytes)), false, true))
            }
            Some(Content::Gone) => Some((format!("{name} is not there any more"), false, false)),
            Some(Content::Unreadable(why)) => Some((format!("cannot read {name}: {why}"), true, true)),
            Some(Content::Text(_) | Content::Image(..)) | None => None,
        };
        let picture = match (&self.content, &self.picture) {
            (Some(Content::Image(..)), Some(Decoded::Ready(image))) => Some(Some(image.clone())),
            // Still decoding: nothing yet, rather than the editor.
            (Some(Content::Image(..)), _) => Some(None),
            _ => None,
        };
        let body = match (said, picture) {
            (Some((said, failed, finder)), _) => {
                let path = self.path.clone();
                div()
                    .id("reader-said")
                    .debug_selector(|| "reader-said".into())
                    .track_focus(&self.focus)
                    .size_full()
                    .p(px(space::S16))
                    .flex()
                    .gap(px(space::S16))
                    .text_size(px(text::META))
                    .text_color(if failed { colour::FAILED } else { colour::TEXT_SECONDARY })
                    .child(said)
                    .children(finder.then(|| {
                        div()
                            .id("show-in-finder")
                            .debug_selector(|| "show-in-finder".into())
                            .cursor_pointer()
                            .text_color(colour::YOU)
                            .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&path)))
                            .child("show in Finder")
                    }))
                    .into_any_element()
            }
            (None, Some(image)) => div()
                .debug_selector(|| "reader-image".into())
                .track_focus(&self.focus)
                .flex_1()
                .min_h_0()
                .children(image.map(|image| picture_canvas(image, self.drawn.clone())))
                .into_any_element(),
            (None, None) if self.preview && self.previews() => {
                let focus = self.focus.clone();
                let blocks = self.preview_blocks_now(cx);
                let written =
                    self.written.of(&blocks, self.links.folders(cx), |reader: &mut ReaderView| &mut reader.written, cx);
                let (this, linked) = (cx.entity().downgrade(), cx.entity().downgrade());
                let hovering = cx.entity().downgrade();
                let owner = preview::Owner {
                    written,
                    folders: self.links.folders(cx),
                    hovered: self.link_hovered.clone(),
                    hover: Rc::new(move |now, cx| {
                        let _ = hovering.update(cx, |reader, cx| {
                            if reader.link_hovered != now {
                                reader.link_hovered = now;
                                cx.notify();
                            }
                        });
                    }),
                    copied: Box::new(move |_, cx| {
                        let _ = this.update(cx, |reader, cx| {
                            reader.copied.now(|reader: &mut ReaderView| &mut reader.copied, cx)
                        });
                    }),
                    opened: Rc::new(move |opens, cx| {
                        let _ = linked.update(cx, |_, cx| crate::file_links::open(&opens, cx));
                    }),
                };
                let finding = self.find.as_ref().map(|finder| finder.finding(cx));
                let scroll = &self.preview_scroll;
                preview::pane("file-preview-body", &focus, &blocks, finding.as_ref(), scroll, owner)
            }
            (None, None) => div()
                .debug_selector(|| "file-reader-text".into())
                // ⌘ held over a link underlines it, the pointer still or not.
                .on_modifiers_changed(crate::file_links::command_changed)
                // ⌘-click, as in a terminal: the link where the click put the cursor (a click,
                // not a drag selecting text), unless its press opened it.
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|reader, event: &gpui::MouseUpEvent, _, cx| {
                        reader.links.released(event, &reader.editor, cx);
                    }),
                )
                .flex_1()
                .min_h_0()
                .font_family(text::FAMILY)
                .text_size(px(terminal::TEXT_SIZE))
                .line_height(px(terminal::ROW_HEIGHT))
                .text_color(colour::TEXT)
                .child(Editor::new(&self.editor).with_line_number_renderer(Gutter))
                .into_any_element(),
        };
        // Find's bar over its top right, while open (⌘F).
        let shown = self.shown_blocks(cx);
        let bar = self.find.as_ref().map(|finder| {
            let said = finder.said(&self.editor, shown.as_deref().map(Vec::as_slice), cx);
            crate::find_bar::bar(&finder.field, said, Self::find_step, Self::close_find, cx)
        });
        div()
            .key_context(crate::keymap::Scope::Markdown.context().unwrap_or_default())
            // ⌘E: a markdown file's text or its preview, the other.
            .on_action(
                cx.listener(|reader, _: &TogglePreview, window, cx| reader.set_preview(!reader.preview, window, cx)),
            )
            // ⌘F, ⌘G, ⌥⌘G: find in its text, as in a terminal.
            .on_action(cx.listener(|reader, _: &crate::terminal_view::Find, window, cx| reader.open_find(window, cx)))
            .on_action(cx.listener(|reader, _: &crate::terminal_view::FindNext, _, cx| reader.find_step(true, cx)))
            .on_action(cx.listener(|reader, _: &crate::terminal_view::FindPrevious, _, cx| reader.find_step(false, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(colour::GROUND)
            .children(header)
            .child(div().relative().flex_1().min_h_0().flex().flex_col().child(body).children(bar))
    }
}

/// An image at its size on this screen, shrunk to fit inside the reader's padding, at its top left;
/// where it lands is kept in `drawn`.
fn picture_canvas(image: Arc<RenderImage>, drawn: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let pad = space::S16;
            let room = (f32::from(bounds.size.width) - 2.0 * pad, f32::from(bounds.size.height) - 2.0 * pad);
            let pixels = image.size(0);
            let pixels = (u32::try_from(pixels.width.0).unwrap_or(0), u32::try_from(pixels.height.0).unwrap_or(0));
            let (width, height) = images::fit(pixels, window.scale_factor(), (room.0.max(0.0), room.1.max(0.0)));
            let at = Bounds::new(bounds.origin + point(px(pad), px(pad)), size(px(width), px(height)));
            drawn.set(Some(at));
            // Its drawing is the atlas's; one that fails leaves the tab blank this frame.
            let _ = window.paint_image(bounds, at, Default::default(), image, 0, false);
        },
    )
    .size_full()
}

/// A size as the reader says it: `24 MB`.
fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1024 * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    /// Opening a large file: what the UI thread spends from the text read to the first frame drawn,
    /// with the real text system. `cargo test -p atelier-app -- --ignored a_large_file`.
    #[test]
    #[ignore = "a benchmark: run with --ignored"]
    fn a_large_file_opens_within_a_frame_or_two() {
        use gpui::size;
        use std::time::Instant;
        let dir = TempDir::new();
        let line = "    let drag = DragState::start(task(), todo()); // a line of code, like most\n";
        let lines = (MAX_BYTES as usize / 2) / line.len();
        dir.write("big.rs", &line.repeat(lines));
        let path = dir.0.join("big.rs");

        let mut cx = crate::test_support::real_text();
        let (reader, cx) = cx.add_window_view(|window, cx| {
            ReaderView::new(path.clone(), "big.rs".into(), Some(lines as u32 / 2), None, window, cx)
        });
        cx.simulate_resize(size(px(1000.), px(800.)));
        let content = read(&path);
        let start = Instant::now();
        reader.update_in(cx, |reader, window, cx| {
            reader.place = Some(place(Some(lines as u32 / 2), None));
            let path = reader.path.clone();
            reader.apply(&path, content, window, cx)
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let opened = start.elapsed();
        eprintln!("{lines} lines ({} MB) opened at the middle in {opened:?}", MAX_BYTES / 2 / 1024 / 1024);
        let at = reader.read_with(cx, |reader, cx| reader.editor.read(cx).cursor_position().line);
        assert_eq!(at as usize, lines / 2 - 1, "at the line asked for");
        let shown = reader.read_with(cx, |reader, cx| reader.editor.read(cx).value().len());
        assert_eq!(shown, line.len() * lines, "the whole file");
        // Two frames at most; CI's noisier runners set `ATELIER_BUDGET_FACTOR`.
        let factor: f64 = std::env::var("ATELIER_BUDGET_FACTOR").ok().and_then(|f| f.parse().ok()).unwrap_or(1.0);
        let budget = std::time::Duration::from_millis(33).mul_f64(factor);
        assert!(opened < budget, "{opened:?}");
    }

    /// `name` in `dir`, open in a reader with the keyboard, its text in.
    fn opened<'a>(
        dir: &TempDir,
        name: &str,
        cx: &'a mut gpui::TestAppContext,
    ) -> (Entity<ReaderView>, &'a mut gpui::VisualTestContext) {
        let path = dir.0.join(name);
        let (reader, cx) =
            cx.add_window_view(|window, cx| ReaderView::new(path.clone(), name.into(), None, None, window, cx));
        reader.update_in(cx, |reader, window, cx| {
            reader.apply(&path, read(&path), window, cx);
            window.focus(&reader.focus_handle(cx), cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (reader, cx)
    }

    #[gpui::test]
    fn yaml_and_markdown_are_coloured_by_their_name(cx: &mut gpui::TestAppContext) {
        let dir = TempDir::new();
        dir.write("board.yml", "columns: [todo, done] # two\n");
        dir.write("drag.rs", "fn drag() {}\n");
        let (reader, cx) = opened(&dir, "board.yml", cx);
        let language = |reader: &Entity<ReaderView>, cx: &mut gpui::VisualTestContext| {
            reader.read_with(cx, |reader, cx| reader.editor.read(cx).language_name())
        };
        assert_eq!(language(&reader, cx), "yaml");
        // Another file shown in it: its own language, or none.
        reader.update_in(cx, |reader, window, cx| {
            reader.show(dir.0.join("drag.rs"), "drag.rs".into(), None, None, window, cx)
        });
        assert_eq!(language(&reader, cx), "text");
    }

    #[gpui::test]
    fn command_e_previews_a_markdown_file_as_it_does_the_task_file(cx: &mut gpui::TestAppContext) {
        use atelier_core::markdown::Block;
        let dir = TempDir::new();
        dir.write("notes.md", "# Notes\n\nSome **text**.\n");
        let (reader, cx) = opened(&dir, "notes.md", cx);
        cx.dispatch_action(crate::preview::TogglePreview);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(reader.read_with(cx, |reader, _| reader.previewing()));
        let headings = |reader: &Entity<ReaderView>, cx: &mut gpui::VisualTestContext| {
            let blocks = reader.read_with(cx, |reader, _| reader.preview_blocks());
            blocks.iter().filter(|block| matches!(block, Block::Heading { .. })).count()
        };
        assert_eq!(headings(&reader, cx), 1, "drawn as the task file's preview is");
        // An agent's change on disk: the preview follows it.
        let path = dir.0.join("notes.md");
        reader.update_in(cx, |reader, window, cx| {
            reader.apply(&path, Content::Text("# Notes\n\n## More\n".into()), window, cx)
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(headings(&reader, cx), 2);
        cx.dispatch_action(crate::preview::TogglePreview);
        assert!(!reader.read_with(cx, |reader, _| reader.previewing()), "and back to its text");
        // Your typing, previewed again.
        cx.simulate_input("## Typed\n");
        cx.dispatch_action(crate::preview::TogglePreview);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(headings(&reader, cx), 3, "{:?}", reader.read_with(cx, |reader, _| reader.preview_blocks()));
    }

    #[gpui::test]
    fn a_preview_s_title_is_larger_with_no_hairline_under_it(cx: &mut gpui::TestAppContext) {
        let dir = TempDir::new();
        dir.write("notes.md", "# Title\n\ntext\n");
        let (_reader, cx) = opened(&dir, "notes.md", cx);
        cx.dispatch_action(crate::preview::TogglePreview);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let title = cx.debug_bounds("preview-title").expect("its title");
        // One line of the title's size at its own line height, and nothing under it.
        let line = text::PREVIEW_TITLE * text::PREVIEW_TITLE_LINE_HEIGHT;
        assert_eq!(title.size.height, px(line), "{title:?}");
        assert!(title.size.width <= px(layout::PREVIEW_MEASURE.ceil()), "the preview's measure: {title:?}");
        let paragraph = cx.debug_bounds("preview-block-1").expect("its paragraph");
        assert_eq!(paragraph.top(), title.bottom() + px(layout::PREVIEW_H1_SPACE.1), "the space under it, no line");
    }

    /// A window as the app's: the selection layer first, then the reader.
    struct Windowed(Entity<ReaderView>);

    impl Render for Windowed {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(gpui_base::TextSelectionLayer).child(self.0.clone())
        }
    }

    #[gpui::test]
    fn a_preview_s_text_is_selected_with_the_mouse_and_copied(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, MouseButton, point};
        let dir = TempDir::new();
        dir.write("notes.md", "# Notes\n\nSome text to copy.\n\n- one item\n");
        let path = dir.0.join("notes.md");
        cx.update(gpui_base::init);
        let (windowed, cx) = cx.add_window_view(|window, cx| {
            let reader = cx.new(|cx| ReaderView::new(path.clone(), "notes.md".into(), None, None, window, cx));
            Windowed(reader)
        });
        let reader = windowed.read_with(cx, |windowed, _| windowed.0.clone());
        reader.update_in(cx, |reader, window, cx| {
            reader.apply(&path, read(&path), window, cx);
            reader.set_preview(true, window, cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let paragraph = cx.debug_bounds("preview-block-1").expect("the paragraph");
        let list = cx.debug_bounds("preview-block-2").expect("the list");
        // From the paragraph's start to past the item's text: across blocks, as one document.
        let from = point(paragraph.left() + px(1.), paragraph.center().y);
        let to = point(list.right() - px(1.), list.center().y);
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        // Let go of: copied, no ⌘C (David, 9 December 2026), and said in its header.
        let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        assert!(copied.starts_with("Some text to copy.") && copied.contains("one item"), "{copied:?}");
        assert!(!copied.contains("Notes"), "not the heading over where it began");
        assert!(cx.debug_bounds("pane-copied").is_some(), "said in its header");
        cx.executor().advance_clock(crate::theme::motion::COPIED_SAID * 2);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("pane-copied").is_none(), "for a moment");
        // A click, selecting nothing, leaves the clipboard as it was.
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("kept".into()));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(from, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("kept"));
        // ⌘C still copies what is selected.
        cx.dispatch_action(crate::terminal_view::Copy);
    }

    #[gpui::test]
    fn command_f_finds_in_a_file_s_text(cx: &mut gpui::TestAppContext) {
        let dir = TempDir::new();
        dir.write("drag.rs", "fn drag() {}\nfn drop() {}\n// drag again, drag\n");
        let (reader, cx) = opened(&dir, "drag.rs", cx);
        cx.update(|_, cx| {
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        cx.simulate_keystrokes("cmd-f");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("find-bar").is_some(), "its bar, as a terminal's");
        cx.simulate_input("drag");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let said = |cx: &mut gpui::VisualTestContext| reader.update(cx, |reader, cx| reader.find_said(cx));
        assert_eq!(said(cx).as_deref(), Some("1 of 3"));
        cx.simulate_keystrokes("cmd-g");
        assert_eq!(said(cx).as_deref(), Some("2 of 3"), "the next");
        cx.simulate_keystrokes("alt-cmd-g");
        assert_eq!(said(cx).as_deref(), Some("1 of 3"), "and back");
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("find-bar").is_none(), "closed");
        assert_eq!(said(cx), None);
        let typing = cx.update(|window, cx| reader.read(cx).editor().read(cx).focus_handle(cx).is_focused(window));
        assert!(typing, "the keyboard back in its text");
    }

    #[gpui::test]
    fn command_f_finds_in_a_preview_and_brings_the_place_into_view(cx: &mut gpui::TestAppContext) {
        let dir = TempDir::new();
        let filler: String = (0..80).map(|n| format!("Paragraph {n} says nothing much.\n\n")).collect();
        dir.write("notes.md", &format!("# Notes\n\n{filler}The Needle is here, a needle.\n"));
        let (reader, cx) = opened(&dir, "notes.md", cx);
        cx.update(|_, cx| {
            let bindings = crate::keymap::key_bindings(crate::command_action, cx);
            cx.bind_keys(bindings);
        });
        cx.simulate_resize(gpui::size(px(800.), px(500.)));
        cx.simulate_keystrokes("cmd-e");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("needle");
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        let said = |cx: &mut gpui::VisualTestContext| reader.update(cx, |reader, cx| reader.find_said(cx));
        assert_eq!(said(cx).as_deref(), Some("1 of 2"), "in any case");
        let pane = cx.debug_bounds("file-preview-body").expect("the preview");
        let last = cx.debug_bounds("preview-block-81").expect("the paragraph found in");
        assert!(last.top() >= pane.top() && last.bottom() <= pane.bottom(), "brought into view: {last:?} in {pane:?}");
        cx.simulate_keystrokes("cmd-g");
        assert_eq!(said(cx).as_deref(), Some("2 of 2"));
        cx.simulate_keystrokes("cmd-g");
        assert_eq!(said(cx).as_deref(), Some("1 of 2"), "round the end");
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("find-bar").is_none());
    }

    #[gpui::test]
    fn a_table_is_drawn_as_one_its_columns_lined_up(cx: &mut gpui::TestAppContext) {
        let dir = TempDir::new();
        let long = "/templates/org-chart-template (org chart: 15k impressions, position 14.6), and more pages";
        dir.write(
            "notes.md",
            &format!("| Skill | Pages |\n| --- | --- |\n| Org Chart | {long} |\n| Tech Tree | none |\n"),
        );
        let (_reader, cx) = opened(&dir, "notes.md", cx);
        cx.simulate_resize(gpui::size(px(600.), px(600.)));
        cx.dispatch_action(crate::preview::TogglePreview);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let cell = |row: usize, column: usize, cx: &mut gpui::VisualTestContext| {
            let selector: &'static str = Box::leak(format!("preview-cell-{row}-{column}").into_boxed_str());
            cx.debug_bounds(selector).unwrap_or_else(|| panic!("cell {row} {column}"))
        };
        let (header, first, second) = (cell(0, 1, cx), cell(1, 1, cx), cell(2, 1, cx));
        assert!(
            header.left() == first.left() && first.left() == second.left(),
            "a column lines up: {header:?} {first:?}"
        );
        assert!(cell(1, 0, cx).size.width < first.size.width, "the longer column the wider");
        assert!(first.size.height > cell(2, 1, cx).size.height, "a long cell wraps in its column");
    }

    #[gpui::test]
    fn command_click_in_a_file_s_text_opens_the_path_there(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, MouseButton};
        cx.executor().allow_parking();
        let dir = TempDir::new();
        dir.write("docs/plan.md", "# Plan\n");
        dir.write("notes.txt", "first\nsee docs/plan.md here\n");
        let (reader, cx) = opened(&dir, "notes.txt", cx);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
        let told = heard.clone();
        cx.update(|_, cx| {
            cx.subscribe(&reader, move |_, open: &crate::terminal_view::OpenFile, _| {
                *told.borrow_mut() = Some(open.path.clone())
            })
            .detach()
        });
        // Its press put the cursor on `plan`; ⌘ held as it is let go.
        let editor = reader.read_with(cx, |reader, _| reader.editor().clone());
        editor.update(cx, |editor, cx| editor.set_selected_range(15..15, cx));
        let text = cx.debug_bounds("file-reader-text").expect("its text");
        cx.simulate_mouse_up(text.center(), MouseButton::Left, Modifiers::command());
        let opened = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            cx.run_until_parked();
            heard.borrow().is_some()
        });
        assert!(opened, "the file asked for, beside");
        let path = heard.borrow().clone().unwrap();
        assert!(path.ends_with("docs/plan.md"), "{path:?}");
        // Without ⌘, a click is a click.
        *heard.borrow_mut() = None;
        cx.simulate_mouse_up(text.center(), MouseButton::Left, Modifiers::default());
        std::thread::sleep(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        assert!(heard.borrow().is_none());
    }

    #[test]
    fn a_real_command_click_on_a_path_in_a_file_s_text_opens_it() {
        // David, 9 December 2026: it did not work. A press and a release where the path is drawn,
        // on the real text system: the editor places its cursor itself.
        use gpui::{Modifiers, MouseButton, point};
        let mut cx = crate::test_support::real_text();
        let dir = TempDir::new();
        dir.write("docs/plan.md", "# Plan\n");
        dir.write("notes.txt", "see docs/plan.md here\n");
        let (reader, cx) = opened(&dir, "notes.txt", &mut cx);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
        let told = heard.clone();
        cx.update(|_, cx| {
            cx.subscribe(&reader, move |_, open: &crate::terminal_view::OpenFile, _| {
                *told.borrow_mut() = Some(open.path.clone())
            })
            .detach()
        });
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        // Where the editor draws `plan`: its first line, its ninth character.
        let editor = reader.read_with(cx, |reader, _| reader.editor().clone());
        let on_plan = editor
            .update(cx, |editor, _| editor.range_to_bounds(&(9..10)))
            .map(|bounds| bounds.center())
            .expect("the text is laid out");
        cx.simulate_mouse_down(on_plan, MouseButton::Left, Modifiers::command());
        cx.simulate_mouse_up(on_plan, MouseButton::Left, Modifiers::command());
        let opened = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            cx.run_until_parked();
            heard.borrow().is_some()
        });
        let cursor = editor.read_with(cx, |editor, _| editor.cursor());
        assert!(opened, "the file asked for, beside (the cursor at {cursor})");
        let _ = point(px(0.), px(0.));
    }

    #[gpui::test]
    fn command_click_on_a_link_in_a_preview_opens_where_it_points(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, MouseButton, point};
        cx.executor().allow_parking();
        let dir = TempDir::new();
        dir.write("docs/plan.md", "# Plan\n");
        dir.write("notes.md", "See [the plan](docs/plan.md) now.\n");
        let (reader, cx) = opened(&dir, "notes.md", cx);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
        let told = heard.clone();
        cx.update(|_, cx| {
            cx.subscribe(&reader, move |_, open: &crate::terminal_view::OpenFile, _| {
                *told.borrow_mut() = Some(open.path.clone())
            })
            .detach()
        });
        cx.dispatch_action(crate::preview::TogglePreview);
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        // `See the plan now.`: on the `p` of `plan`, its eighth character.
        let line = cx.debug_bounds("preview-block-0").expect("its paragraph");
        let advance = text::ADVANCE * text::BODY;
        let on_plan = point(line.left() + px(advance * 8.5), line.center().y);
        cx.simulate_mouse_down(on_plan, MouseButton::Left, Modifiers::command());
        cx.simulate_mouse_up(on_plan, MouseButton::Left, Modifiers::command());
        let opened = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            cx.run_until_parked();
            heard.borrow().is_some()
        });
        assert!(opened, "the file it points at, asked for beside");
        assert!(heard.borrow().clone().unwrap().ends_with("docs/plan.md"));
    }

    #[test]
    fn command_click_on_a_link_in_a_table_opens_where_it_points() {
        // David, 9 December 2026: a table's links did not open. The real text system: the test
        // platform's lays out no text, so where a click lands in a line goes untested on it.
        use gpui::{Modifiers, MouseButton, point};
        let mut cx = crate::test_support::real_text();
        let dir = TempDir::new();
        dir.write("docs/plan.md", "# Plan\n");
        // Far down a long file, as David's was: read once scrolled to.
        let above = "A paragraph above the table, long enough to take a line of its own.\n\n".repeat(80);
        let table = "| Page | Where |\n| --- | --- |\n| [the plan](docs/plan.md) | at the end |\n";
        dir.write("notes.md", &format!("{above}{table}"));
        let (reader, cx) = opened(&dir, "notes.md", &mut cx);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
        let told = heard.clone();
        cx.update(|_, cx| {
            cx.subscribe(&reader, move |_, open: &crate::terminal_view::OpenFile, _| {
                *told.borrow_mut() = Some(open.path.clone())
            })
            .detach()
        });
        cx.dispatch_action(crate::preview::TogglePreview);
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        let window = cx.update(|window, _| window.bounds());
        let middle = point(window.size.width / 2.0, window.size.height / 2.0);
        for _ in 0..200 {
            let cell = cx.debug_bounds("preview-cell-1-0").expect("its cell");
            if cell.bottom() < window.size.height - px(40.) {
                break;
            }
            cx.simulate_event(gpui::ScrollEvent {
                position: middle,
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-200.))),
                ..Default::default()
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        // The row under the header: on the `p` of `plan`, its fifth character, at the table's size,
        // halfway down its cell, where a person clicks.
        let cell = cx.debug_bounds("preview-cell-1-0").expect("its cell");
        assert!(cell.top() > px(0.) && cell.bottom() < window.size.height, "scrolled to: {cell:?}");
        let advance = text::ADVANCE * text::META;
        let on_plan = point(cell.left() + px(advance * 5.5), cell.center().y);
        cx.simulate_mouse_down(on_plan, MouseButton::Left, Modifiers::command());
        cx.simulate_mouse_up(on_plan, MouseButton::Left, Modifiers::command());
        let opened = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            cx.run_until_parked();
            heard.borrow().is_some()
        });
        assert!(opened, "the file it points at, asked for beside");
        assert!(heard.borrow().clone().unwrap().ends_with("docs/plan.md"));
    }

    #[test]
    fn command_click_on_a_title_s_second_line_opens_its_link() {
        // The title is laid out again at its own size and line height, not a paragraph's.
        use gpui::{Modifiers, MouseButton, point};
        let mut cx = crate::test_support::real_text();
        let dir = TempDir::new();
        dir.write("docs/plan.md", "# Plan\n");
        let title = "# A title that wraps [the plan for the documentation and its pages](docs/plan.md)";
        dir.write("notes.md", &format!("{title}\n\ntext\n"));
        let (reader, cx) = opened(&dir, "notes.md", &mut cx);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
        let told = heard.clone();
        cx.update(|_, cx| {
            cx.subscribe(&reader, move |_, open: &crate::terminal_view::OpenFile, _| {
                *told.borrow_mut() = Some(open.path.clone())
            })
            .detach()
        });
        cx.dispatch_action(crate::preview::TogglePreview);
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        // At the measure, the link goes on: its second line is the link's, from its start.
        let title = cx.debug_bounds("preview-title").expect("its title");
        let line = text::PREVIEW_TITLE * text::PREVIEW_TITLE_LINE_HEIGHT;
        assert_eq!(title.size.height, px(line * 2.0), "two lines: {title:?}");
        let advance = text::ADVANCE * text::PREVIEW_TITLE;
        let on_plan = point(title.left() + px(advance * 1.5), title.top() + px(line + 4.));
        cx.simulate_mouse_down(on_plan, MouseButton::Left, Modifiers::command());
        cx.simulate_mouse_up(on_plan, MouseButton::Left, Modifiers::command());
        let opened = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            cx.run_until_parked();
            heard.borrow().is_some()
        });
        assert!(opened, "the file it points at, asked for beside");
        assert!(heard.borrow().clone().unwrap().ends_with("docs/plan.md"));
    }

    #[test]
    fn command_pressed_with_the_pointer_still_over_a_path_finds_it() {
        // David, 9 December 2026: hovering, then pressing ⌘, underlines what a click opens; the
        // editor itself looks only as the pointer moves.
        use gpui::{Modifiers, point};
        let mut cx = crate::test_support::real_text();
        let dir = TempDir::new();
        dir.write("docs/plan.md", "# Plan\n");
        dir.write("notes.txt", "see docs/plan.md here\n");
        let (reader, cx) = opened(&dir, "notes.txt", &mut cx);
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        let editor = reader.read_with(cx, |reader, _| reader.editor().clone());
        let on_plan = editor.update(cx, |editor, _| editor.range_to_bounds(&(9..10))).map(|b| b.center()).unwrap();
        let pointed = |cx: &mut gpui::VisualTestContext| reader.read_with(cx, |reader, _| reader.links.pointed());
        cx.simulate_mouse_move(on_plan, None, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(pointed(cx), None, "no ⌘, nothing looked for");
        cx.simulate_modifiers_change(Modifiers::command());
        let found = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            cx.run_until_parked();
            pointed(cx).is_some()
        });
        assert!(found, "⌘ pressed, the pointer still: the path under it");
        let _ = point(px(0.), px(0.));
    }

    #[gpui::test]
    fn command_over_a_path_in_a_file_s_text_is_found_for_the_editor_to_underline(cx: &mut gpui::TestAppContext) {
        // David, 9 December 2026: ⌘ held over what a click opens underlines it, with a pointing
        // hand; the editor's own go-to-definition draws both, the link the definition it finds.
        cx.executor().allow_parking();
        let dir = TempDir::new();
        dir.write("docs/plan.md", "# Plan\n");
        dir.write("notes.txt", "see docs/plan.md here\n");
        let (reader, cx) = opened(&dir, "notes.txt", cx);
        let opened = std::rc::Rc::new(std::cell::Cell::new(0));
        let told = opened.clone();
        cx.update(|_, cx| {
            cx.subscribe(&reader, move |_, _: &crate::terminal_view::OpenFile, _| told.set(told.get() + 1)).detach()
        });
        let editor = reader.read_with(cx, |reader, _| reader.editor().clone());
        let asked = cx.update(|window, cx| {
            let editor = editor.read(cx);
            let links = editor.lsp().definition_provider.clone().expect("a file's links, for its editor");
            links.definitions(&editor.text().clone(), 6, window, cx)
        });
        let found = cx.foreground_executor().block_test(asked).expect("asked");
        let origin = found.first().and_then(|link| link.origin_selection_range).expect("the path under the pointer");
        assert_eq!((origin.start.line, origin.start.character, origin.end.character), (0, 4, 16), "`docs/plan.md`");
        // Its ⌘-click: the file asked for beside, once.
        let shown = cx.update(|window, cx| {
            let show = editor.read(cx).lsp().show_document.clone().expect("opened by Atelier");
            let params = lsp_types::ShowDocumentParams {
                uri: found[0].target_uri.clone(),
                external: Some(false),
                take_focus: Some(true),
                selection: Some(found[0].target_selection_range),
            };
            show(&params, window, cx)
        });
        cx.run_until_parked();
        assert!(shown, "nothing else done with it");
        assert_eq!(opened.get(), 1);
    }

    #[gpui::test]
    fn a_path_or_a_link_in_a_preview_opens_on_a_click(cx: &mut gpui::TestAppContext) {
        // David, 9 December 2026: in a preview, links and file paths are blue and underlined,
        // and a click opens them, as a document's links.
        use gpui::{Modifiers, MouseButton, point};
        cx.executor().allow_parking();
        let dir = TempDir::new();
        dir.write("docs/plan.md", "# Plan\n");
        dir.write("docs/notes.md", "# Notes\n");
        dir.write("notes.md", "See docs/plan.md now.\n\nSee [the notes](docs/notes.md) too.\n");
        let (reader, cx) = opened(&dir, "notes.md", cx);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let told = heard.clone();
        cx.update(|_, cx| {
            cx.subscribe(&reader, move |_, open: &crate::terminal_view::OpenFile, _| {
                told.borrow_mut().push(open.path.clone())
            })
            .detach()
        });
        cx.dispatch_action(crate::preview::TogglePreview);
        let draw = |cx: &mut gpui::VisualTestContext| cx.update(|window, cx| window.draw(cx).clear(cx));
        draw(cx);
        draw(cx);
        let advance = text::ADVANCE * text::BODY;
        let line = cx.debug_bounds("preview-block-0").expect("its first paragraph");
        let on_plan = point(line.left() + px(advance * 9.5), line.center().y);
        let hovered = |cx: &mut gpui::VisualTestContext| reader.read_with(cx, |reader, _| reader.link_hovered.clone());
        // The paths written plain are found off the UI thread: once found, under the pointer, a link.
        let found = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            cx.run_until_parked();
            draw(cx);
            cx.simulate_mouse_move(on_plan, None, Modifiers::default());
            hovered(cx).is_some()
        });
        assert!(found, "the path, a link without ⌘");
        assert_eq!(hovered(cx), Some(crate::preview::Pointed { run: 0, range: 4..16, command: false }));
        let click = |at, cx: &mut gpui::VisualTestContext| {
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
            (0..100).for_each(|_| {
                std::thread::sleep(std::time::Duration::from_millis(2));
                cx.run_until_parked();
            });
        };
        click(on_plan, cx);
        assert!(heard.borrow().last().is_some_and(|path| path.ends_with("docs/plan.md")), "{:?}", heard.borrow());
        let second = cx.debug_bounds("preview-block-1").expect("its second paragraph");
        click(point(second.left() + px(advance * 6.5), second.center().y), cx);
        assert!(heard.borrow().last().is_some_and(|path| path.ends_with("docs/notes.md")), "{:?}", heard.borrow());
        assert_eq!(heard.borrow().len(), 2, "each once");
    }

    /// `reader`'s tasks, those of the vault at `dir`, read from task `fix-auth`'s board; what it
    /// asks to open, heard.
    fn with_tasks(
        reader: &Entity<ReaderView>,
        dir: &TempDir,
        cx: &mut gpui::VisualTestContext,
    ) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
        let loaded = atelier_core::vault::Vault::load(&dir.0).unwrap();
        let root = dir.0.clone();
        let model = cx.update(|_, cx| cx.new(|cx| crate::vault_model::VaultModel::new(root, loaded, cx)));
        let task = Some(atelier_core::task::TaskId::parse("fix-auth").unwrap());
        reader.update(cx, |reader, _| reader.set_tasks(crate::file_links::TaskScope { model, task }));
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let told = heard.clone();
        cx.update(|_, cx| {
            cx.subscribe(reader, move |_, open: &crate::board::OpenTask, _| told.borrow_mut().push(open.0.to_string()))
                .detach()
        });
        heard
    }

    const TASKS: &[(&str, &str)] = &[("boards/b/fix-auth.md", "# Fix auth\n"), ("boards/b/export-md.md", "# Export\n")];

    #[gpui::test]
    fn command_click_on_a_task_s_id_in_a_file_s_text_opens_its_space(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, MouseButton};
        cx.executor().allow_parking();
        let dir = TempDir::vault(TASKS);
        dir.write("notes.txt", "next: export-md, then staff\n");
        let (reader, cx) = opened(&dir, "notes.txt", cx);
        let heard = with_tasks(&reader, &dir, cx);
        let editor = reader.read_with(cx, |reader, _| reader.editor().clone());
        let text = cx.debug_bounds("file-reader-text").expect("its text");
        let click_at = |at: usize, cx: &mut gpui::VisualTestContext| {
            editor.update(cx, |editor, cx| editor.set_selected_range(at..at, cx));
            cx.simulate_mouse_up(text.center(), MouseButton::Left, Modifiers::command());
            (0..100).for_each(|_| {
                std::thread::sleep(std::time::Duration::from_millis(2));
                cx.run_until_parked();
            });
        };
        click_at(9, cx);
        assert_eq!(*heard.borrow(), ["export-md"], "its space asked for");
        click_at(24, cx);
        assert_eq!(heard.borrow().len(), 1, "`staff` is no task");
    }

    #[gpui::test]
    fn a_task_s_id_in_a_preview_is_a_link_to_its_space(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, MouseButton, point};
        cx.executor().allow_parking();
        let dir = TempDir::vault(TASKS);
        dir.write("notes.md", "See export-md now.\n");
        let (reader, cx) = opened(&dir, "notes.md", cx);
        let heard = with_tasks(&reader, &dir, cx);
        cx.dispatch_action(crate::preview::TogglePreview);
        let draw = |cx: &mut gpui::VisualTestContext| cx.update(|window, cx| window.draw(cx).clear(cx));
        let line = cx.debug_bounds("preview-block-0").expect("its paragraph");
        let on_task = point(line.left() + px(text::ADVANCE * text::BODY * 6.5), line.center().y);
        let hovered = |cx: &mut gpui::VisualTestContext| reader.read_with(cx, |reader, _| reader.link_hovered.clone());
        // Found with the paths written plain, off the UI thread: a link without ⌘, as they are.
        let found = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            cx.run_until_parked();
            draw(cx);
            cx.simulate_mouse_move(on_task, None, Modifiers::default());
            hovered(cx).is_some()
        });
        assert!(found, "the task's id, a link");
        assert_eq!(hovered(cx), Some(crate::preview::Pointed { run: 0, range: 4..13, command: false }));
        cx.simulate_mouse_down(on_task, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(on_task, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(*heard.borrow(), ["export-md"]);
    }

    #[gpui::test]
    fn a_task_made_after_a_preview_was_read_becomes_a_link(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, point};
        cx.executor().allow_parking();
        let dir = TempDir::vault(TASKS);
        dir.write("notes.md", "See later-one now.\n");
        let (reader, cx) = opened(&dir, "notes.md", cx);
        with_tasks(&reader, &dir, cx);
        cx.dispatch_action(crate::preview::TogglePreview);
        let draw = |cx: &mut gpui::VisualTestContext| cx.update(|window, cx| window.draw(cx).clear(cx));
        let line = cx.debug_bounds("preview-block-0").expect("its paragraph");
        let on_task = point(line.left() + px(text::ADVANCE * text::BODY * 6.5), line.center().y);
        let hovered = |cx: &mut gpui::VisualTestContext| reader.read_with(cx, |reader, _| reader.link_hovered.clone());
        let found = |cx: &mut gpui::VisualTestContext| {
            (0..100).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                cx.run_until_parked();
                draw(cx);
                cx.simulate_mouse_move(on_task, None, Modifiers::default());
                hovered(cx).is_some()
            })
        };
        assert!(!found(cx), "no such task yet");
        let model = reader.read_with(cx, |reader, _| reader.links.tasks().expect("its scope").model);
        model.update(cx, |model, cx| model.created("boards/b/later-one.md".into(), "# Later\n".into(), cx));
        assert!(found(cx), "named once it is made");
    }

    #[gpui::test]
    fn command_over_a_path_in_a_preview_points_at_it(cx: &mut gpui::TestAppContext) {
        // David, 9 December 2026: ⌘ held over what a click opens underlines it, the pointer a
        // hand; a word naming a file there too (one with no `/` nor extension is no link without
        // ⌘), as in a terminal.
        use gpui::{Modifiers, point};
        cx.executor().allow_parking();
        let dir = TempDir::new();
        dir.write("Makefile", "all:\n");
        dir.write("notes.md", "See Makefile now.\n");
        let (reader, cx) = opened(&dir, "notes.md", cx);
        cx.dispatch_action(crate::preview::TogglePreview);
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        let line = cx.debug_bounds("preview-block-0").expect("its paragraph");
        let advance = text::ADVANCE * text::BODY;
        let on_plan = point(line.left() + px(advance * 6.5), line.center().y);
        let hovered = |cx: &mut gpui::VisualTestContext| reader.read_with(cx, |reader, _| reader.link_hovered.clone());
        let until_pointed = |cx: &mut gpui::VisualTestContext| {
            (0..300).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                cx.run_until_parked();
                hovered(cx).is_some()
            })
        };
        cx.simulate_mouse_move(on_plan, None, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(hovered(cx), None, "without ⌘, plain text");
        // ⌘ pressed, the pointer still.
        cx.simulate_modifiers_change(Modifiers::command());
        assert!(until_pointed(cx), "the path under it");
        assert_eq!(hovered(cx), Some(crate::preview::Pointed { run: 0, range: 4..12, command: true }));
        cx.simulate_modifiers_change(Modifiers::default());
        cx.run_until_parked();
        assert_eq!(hovered(cx), None, "⌘ let go");
    }

    #[gpui::test]
    fn a_link_in_a_preview_loses_its_underline_under_the_pointer(cx: &mut gpui::TestAppContext) {
        // David, 9 December 2026: underlined, as a hyperlink is, and not under the pointer.
        use gpui::{Modifiers, point};
        cx.executor().allow_parking();
        let dir = TempDir::new();
        dir.write("notes.md", "See [the plan](docs/plan.md) now.\n");
        let (reader, cx) = opened(&dir, "notes.md", cx);
        cx.dispatch_action(crate::preview::TogglePreview);
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        let line = cx.debug_bounds("preview-block-0").expect("its paragraph");
        let advance = text::ADVANCE * text::BODY;
        let at = |character: f32| point(line.left() + px(advance * character), line.center().y);
        let hovered = |cx: &mut gpui::VisualTestContext| reader.read_with(cx, |reader, _| reader.link_hovered.clone());
        cx.simulate_mouse_move(at(8.5), None, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let plan = |command| Some(crate::preview::Pointed { run: 0, range: 4..12, command });
        assert_eq!(hovered(cx), plan(false), "`the plan`, in its first run");
        cx.simulate_mouse_move(at(8.6), None, Modifiers::command());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(hovered(cx), plan(true), "⌘ held: a click opens it");
        cx.simulate_mouse_move(at(1.5), None, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(hovered(cx), None, "on `See`, no link");
        // Out of the preview from the link: no longer under the pointer.
        cx.simulate_mouse_move(at(8.5), None, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_move(point(px(-50.), px(-50.)), None, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(hovered(cx), None, "left from the link");
    }

    #[gpui::test]
    fn a_file_that_is_not_markdown_has_no_preview(cx: &mut gpui::TestAppContext) {
        let dir = TempDir::new();
        dir.write("main.rs", "# not a heading\n");
        let (reader, cx) = opened(&dir, "main.rs", cx);
        cx.dispatch_action(crate::preview::TogglePreview);
        assert!(!reader.read_with(cx, |reader, _| reader.previewing()));
    }

    #[test]
    fn text_is_utf_8_without_nul() {
        assert_eq!(classify(b"fn main() {}\n".to_vec()), Content::Text("fn main() {}\n".into()));
        assert_eq!(classify("caf\u{e9}".as_bytes().to_vec()), Content::Text("caf\u{e9}".into()));
        let png = b"\x89PNG\r\n\x1a\n\0\0".to_vec();
        assert_eq!(classify(png.clone()), Content::Image(png.into(), ImageFormat::Png), "an image, to be shown");
        assert_eq!(classify(b"text\0with a nul".to_vec()), Content::NotText);
        assert_eq!(classify(vec![0xff, 0xfe, b'a']), Content::NotText, "not UTF-8");
        assert_eq!(classify(Vec::new()), Content::Text(String::new()), "an empty file is text");
    }

    #[test]
    fn a_file_is_read_whole_unless_too_large_or_gone() {
        let dir = TempDir::new();
        dir.write("a.rs", "let x = 1;\n");
        assert_eq!(read(&dir.0.join("a.rs")), Content::Text("let x = 1;\n".into()));
        assert_eq!(read(&dir.0.join("nothing.rs")), Content::Gone);
        let large = dir.0.join("large.log");
        std::fs::File::create(&large).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert_eq!(read(&large), Content::TooLarge(MAX_BYTES + 1));
        assert!(matches!(read(&dir.0), Content::Unreadable(_)), "a folder is not read");
    }

    #[test]
    fn a_compiler_s_place_is_one_based() {
        assert_eq!(place(Some(42), Some(5)), (41, 4));
        assert_eq!(place(Some(42), None), (41, 0));
        assert_eq!(place(None, None), (0, 0));
        assert_eq!(place(Some(0), Some(0)), (0, 0), "a zero is the first");
    }

    #[test]
    fn changes_during_a_read_make_one_more_read() {
        let mut reads = Reads::default();
        assert!(reads.ask(), "the first starts");
        assert!(!reads.ask() && !reads.ask() && !reads.ask(), "three changes meanwhile wait");
        assert!(reads.done(), "then one more read, for all three");
        assert!(!reads.done(), "and nothing after it");
        assert!(reads.ask(), "a quiet file reads at once");
    }

    #[test]
    fn a_place_is_a_byte_offset_in_the_text() {
        let text = "ab\ncaf\u{e9} x\nlast";
        assert_eq!(offset_of(text, 0, 0), 0);
        assert_eq!(offset_of(text, 1, 0), 3);
        assert_eq!(offset_of(text, 1, 5), 9, "\u{e9} is two bytes");
        assert_eq!(offset_of(text, 1, 99), 10, "the line's end");
        assert_eq!(offset_of(text, 2, 2), 13);
        assert_eq!(offset_of(text, 9, 0), text.len(), "past the last line: the end");
    }

    #[test]
    fn a_line_is_shown_with_some_lines_above_it() {
        assert_eq!(scroll_for(119, 6, 20.0), 113.0 * 20.0);
        assert_eq!(scroll_for(3, 6, 20.0), 0.0, "near the top: the top");
    }

    #[test]
    fn the_title_is_where_you_opened_it_from() {
        let (folder, home) = (Some(Path::new("/Users/me/work/task")), Some(Path::new("/Users/me")));
        assert_eq!(title(Path::new("/Users/me/work/task/src/drag.rs"), folder, home), "src/drag.rs");
        assert_eq!(title(Path::new("/Users/me/notes/a.md"), folder, home), "~/notes/a.md");
        assert_eq!(title(Path::new("/etc/hosts"), folder, home), "/etc/hosts");
        assert_eq!(title(Path::new("/etc/hosts"), None, None), "/etc/hosts");
    }
}
