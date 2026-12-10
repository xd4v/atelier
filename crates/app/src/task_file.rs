//! The task's markdown in a pane (decisions.md §6 Space, `mockups/atelier-space.html`):
//! gpui-base's editor with our tones, saved on its own, and an agent's edits to the same file
//! merged in as you type; a clash on the same lines is yours to settle, and the side not kept is
//! saved, never lost (`docs/plans/opening-a-task.md`).

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use atelier_core::markdown::{self, Block};
use atelier_core::merge::{Edit, merge_edits};
use atelier_core::state;
use atelier_core::task::TaskId;
use atelier_core::vault::task_path;
use gpui::{
    App, AppContext, Context, Edges, Entity, FocusHandle, Focusable, HighlightStyle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, px,
};
use gpui_base::input::{
    Editor, EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputEvent, InputHighlighter,
    InputHighlighterFactory, Rope,
};

use crate::keymap::Scope;
use crate::theme::{colour, layout, motion, space, terminal, text};
use crate::vault_model::{VaultChanged, VaultModel};
use crate::{pane, preview};

use crate::preview::{Previewed, TogglePreview};

impl gpui::EventEmitter<Previewed> for TaskFileView {}
/// ⌘-click on a file's path in it: the space opens it beside, as a terminal's.
impl gpui::EventEmitter<crate::terminal_view::OpenFile> for TaskFileView {}

impl gpui::EventEmitter<crate::board::OpenTask> for TaskFileView {}

/// How a stretch of the file is drawn: like any text, or quieter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Primary,
    Secondary,
}

/// The file's tones, line by line, as byte ranges covering all of it: the frontmatter and a line
/// that is a comment alone (a template's hint to the agent) are
/// quiet, headings and body are text, as `atelier-space` draws them.
pub fn tones(text: &str) -> Vec<(Range<usize>, Tone)> {
    let mut tones: Vec<(Range<usize>, Tone)> = Vec::new();
    let (mut at, mut frontmatter) = (0, false);
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let bare = line.trim_end();
        let tone = if index == 0 && bare == "---" {
            frontmatter = true;
            Tone::Secondary
        } else if frontmatter {
            frontmatter = bare != "---";
            Tone::Secondary
        } else if atelier_core::task::lone_comment(bare) {
            Tone::Secondary
        } else {
            Tone::Primary
        };
        let range = at..at + line.len();
        at = range.end;
        match tones.last_mut() {
            Some((last, last_tone)) if *last_tone == tone => last.end = range.end,
            _ => tones.push((range, tone)),
        }
    }
    tones
}

/// Where the file stands against the disk: `base` is the file as last loaded or saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sync {
    pub base: String,
    /// Theirs, when it clashed with an edit of yours: saving waits until you choose.
    pub clash: Option<String>,
}

/// What to do when the file on disk changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnDisk {
    /// It is as we left it (our own write coming back): nothing.
    Nothing,
    /// Change the open text by these edits (theirs, merged into yours).
    Apply(Vec<Edit>),
    /// Both changed the same lines.
    Clash,
}

impl Sync {
    pub fn new(base: String) -> Sync {
        Sync { base, clash: None }
    }

    /// The file on disk is now `disk`, and the open text is `ours`.
    pub fn on_disk(&mut self, disk: &str, ours: &str) -> OnDisk {
        if disk == self.base {
            return OnDisk::Nothing;
        }
        match merge_edits(&self.base, ours, disk) {
            Some(edits) => {
                // Theirs is in the text now; what is left to save is yours.
                self.base = disk.to_string();
                self.clash = None;
                OnDisk::Apply(edits)
            }
            None => {
                self.clash = Some(disk.to_string());
                OnDisk::Clash
            }
        }
    }

    /// What a save writes now, if anything: `ours` once it differs from the file, and not while a
    /// clash waits.
    pub fn to_save(&self, ours: &str) -> Option<String> {
        (self.clash.is_none() && ours != self.base).then(|| ours.to_string())
    }

    /// `text` was written.
    pub fn saved(&mut self, text: String) {
        self.base = text;
    }
}

/// What saving found.
enum Saved {
    Written,
    /// The file changed since it was last read: the watcher brings it, merged, then saved.
    Changed,
}

/// Writes `text` over the file if it is still `base`, under the lock Atelier's writers share, so
/// an agent's edit made since is never written over. Disk work, off the UI thread.
fn save_file(path: &Path, base: &str, text: &str) -> std::io::Result<Saved> {
    let _lock = atelier_core::fs::lock(path)?;
    let disk = std::fs::read_to_string(path)?;
    if disk != base {
        return Ok(Saved::Changed);
    }
    atelier_core::fs::write_atomic(path, text.as_bytes())?;
    Ok(Saved::Written)
}

/// Saves `text` under `.atelier/drafts/<task>-<seconds>.md`. Disk work, off the UI thread.
fn write_draft(root: &Path, task: &TaskId, text: &str) -> std::io::Result<()> {
    let seconds = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let draft = PathBuf::from("drafts").join(format!("{task}-{seconds}.md"));
    atelier_core::fs::write_atomic(&state::prepare(root, &draft)?, text.as_bytes())
}

/// Where a task's copies of its repos are on this Mac: its paths are theirs.
fn copies_of(root: &Path, board: &str, task: &TaskId) -> PathBuf {
    atelier_core::task_folder::dir(&atelier_core::machine::Machine::here(root).work, board, task)
}

/// The task file in a pane.
pub struct TaskFileView {
    /// The preview's link under the pointer, drawn without its underline.
    link_hovered: crate::preview::Hovered,
    /// The URLs and paths written plain in its preview, found off the UI thread.
    written: crate::preview::WrittenLinks,
    /// Its text's links: ⌘ held over one underlines it, a ⌘-click opens it. A path it names is
    /// looked for beside it, then in the task's copies of its repos (`<work>/<board>/<task>/`,
    /// where this machine makes them).
    links: crate::file_links::EditorLinks,
    root: PathBuf,
    path: PathBuf,
    task: TaskId,
    model: Entity<VaultModel>,
    editor: Entity<EditorState>,
    /// `None` until the file is first read.
    sync: Option<Sync>,
    /// When the task's file last changed as the vault said, when it was last read.
    seen: Option<SystemTime>,
    /// When the text last changed, and whether a timer is armed to save it once it holds still.
    changed_at: Instant,
    armed: bool,
    saving: bool,
    trouble: Option<SharedString>,
    /// One of two or more tabs in its pane: the strip is its header.
    in_strip: bool,
    /// Showing its preview, not the editor; the preview's blocks, read again only once the text
    /// changed; its focus, while the editor is not drawn.
    preview: bool,
    blocks: Option<Rc<Vec<Block>>>,
    focus: FocusHandle,
    /// Its preview's selection copied: said for a moment.
    copied: crate::pane::Copied,
    /// Find's field, while its bar is open (⌘F).
    find: Option<crate::find_bar::Finder>,
    /// Its preview's scroll, so find brings the place it shows into view.
    preview_scroll: gpui::ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl TaskFileView {
    pub fn new(model: Entity<VaultModel>, task: TaskId, window: &mut Window, cx: &mut Context<Self>) -> TaskFileView {
        let root = model.read(cx).root().to_path_buf();
        let board = model.read(cx).vault().board_of(&task).map(String::from);
        let path = root.join(task_path(board.as_deref().unwrap_or_default(), &task));
        let editor = cx.new(|cx| {
            // ⌘F is Atelier's find bar, not the editor's own panel.
            let mut editor =
                EditorState::new(window, cx).line_number(false).soft_wrap(true).language("markdown").searchable(false);
            let factory: InputHighlighterFactory = Rc::new(|language: &str| {
                (language == "markdown").then(|| Box::new(Tones::default()) as Box<dyn InputHighlighter>)
            });
            editor.set_highlighter_factory(factory, cx);
            editor.set_editor_style(pane::editor_style());
            editor.set_editor_paddings(Edges::all(px(terminal::PADDING)));
            editor
        });
        let subscriptions = vec![
            cx.subscribe(&editor, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    view.blocks = None;
                    view.edited(cx);
                }
            }),
            cx.subscribe_in(&model, window, |view, model, _: &VaultChanged, window, cx| {
                view.follow_board(cx);
                // Read again only if this task's file changed, not for its neighbours.
                let modified = model.read(cx).vault().find(&view.task).ok().and_then(|(_, task)| task.modified);
                if modified != view.seen {
                    view.read_disk(window, cx);
                }
            }),
            cx.on_app_quit(|view, cx| view.save_in_background(cx)),
        ];
        let mut view = TaskFileView {
            link_hovered: None,
            written: Default::default(),
            links: crate::file_links::EditorLinks::attach(
                &editor,
                crate::file_links::Folders {
                    file: path.parent().map(Path::to_path_buf),
                    copies: board.as_deref().map(|board| copies_of(&root, board, &task)),
                    tasks: None,
                },
                cx.entity().downgrade(),
                cx,
            ),
            root,
            path,
            task: task.clone(),
            model: model.clone(),
            editor,
            sync: None,
            seen: None,
            changed_at: Instant::now(),
            armed: false,
            saving: false,
            trouble: board.is_none().then(|| "this task is gone".into()),
            in_strip: false,
            preview: false,
            blocks: None,
            focus: cx.focus_handle(),
            copied: crate::pane::Copied::default(),
            find: None,
            preview_scroll: gpui::ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        // A task its file names opens as from its space: a bare id read from its board.
        view.links.set_tasks(Some(crate::file_links::TaskScope { model, task: Some(task) }));
        view.read_disk(window, cx);
        view
    }

    /// The editor, for tests.
    #[cfg(test)]
    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// The file name, for the header.
    pub fn title(&self) -> SharedString {
        format!("{}.md", self.task.name()).into()
    }

    /// One of two or more tabs in its pane (`true`), or alone in it, drawing its header.
    pub fn set_in_strip(&mut self, in_strip: bool, cx: &mut Context<Self>) {
        if in_strip != self.in_strip {
            self.in_strip = in_strip;
            cx.notify();
        }
    }

    /// What its tab shows: the file's name. It saves itself, so it is never unsaved for long.
    pub fn face(&self) -> pane::Face {
        pane::Face { label: self.title(), dot: None, unsaved: false }
    }

    /// What its header says at the right: an agent's edit clashing with yours, and the choice;
    /// then one icon to the other mode (David, 5 December 2026): the eye while editing, the
    /// pencil while previewing.
    pub fn header_right_element(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let switch = preview::switch(self.preview, ("task-file-preview", "task-file-edit"))
            .on_click(cx.listener(|view, _, window, cx| view.set_preview(!view.preview, window, cx)));
        let clash = div()
            .flex()
            .gap(px(space::S16))
            .child(div().text_color(colour::FAILED).child("changed on disk"))
            .child(
                div()
                    .id("keep-mine")
                    .cursor_pointer()
                    .text_color(colour::YOU)
                    .on_click(cx.listener(|view, _, _, cx| view.keep_mine(cx)))
                    .child("keep mine"),
            )
            .child(
                div()
                    .id("take-theirs")
                    .cursor_pointer()
                    .text_color(colour::YOU)
                    .on_click(cx.listener(|view, _, window, cx| view.take_theirs(window, cx)))
                    .child("take theirs"),
            );
        let right = div()
            .ml_auto()
            .flex()
            .items_center()
            .gap(px(layout::PANE_ICON_GAP))
            .children(self.clashing().then_some(clash))
            .children(self.copied.element())
            .child(switch);
        Some(right.into_any_element())
    }

    /// Its task moved to another board: its file is there now, and so are its copies.
    fn follow_board(&mut self, cx: &mut Context<Self>) {
        let Some(board) = self.model.read(cx).vault().board_of(&self.task).map(String::from) else { return };
        let path = self.root.join(task_path(&board, &self.task));
        if path == self.path {
            return;
        }
        let file = path.parent().map(Path::to_path_buf);
        let copies = Some(copies_of(&self.root, &board, &self.task));
        self.links.set_folders(crate::file_links::Folders { file, copies, tasks: None });
        self.path = path;
        cx.notify();
    }

    /// The task file shown.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What its find bar says, while it is open.
    #[cfg(test)]
    pub fn find_said(&mut self, cx: &App) -> Option<String> {
        let shown = self.shown_blocks(cx);
        let finder = self.find.as_ref()?;
        Some(finder.said(&self.editor, shown.as_deref().map(Vec::as_slice), cx))
    }

    /// The blocks its preview draws, while it shows them; `None` while its text is shown.
    fn shown_blocks(&mut self, cx: &App) -> Option<Rc<Vec<Block>>> {
        (self.preview).then(|| self.preview_blocks_now(cx))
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

    /// Whether it shows its preview, not the editor.
    pub fn previewing(&self) -> bool {
        self.preview
    }

    /// Shows its preview (`true`) or the editor; focused before, it keeps the focus.
    pub fn set_preview(&mut self, preview: bool, window: &mut Window, cx: &mut Context<Self>) {
        if preview == self.preview {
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

    /// The blocks its preview draws: read from the text it holds, again only once it changed.
    fn preview_blocks_now(&mut self, cx: &App) -> Rc<Vec<Block>> {
        let text = || markdown::preview(&self.editor.read(cx).value());
        self.blocks.get_or_insert_with(|| Rc::new(text())).clone()
    }

    /// The blocks its preview draws, for tests.
    #[cfg(test)]
    pub fn preview_blocks(&self) -> Vec<Block> {
        self.blocks.as_deref().cloned().unwrap_or_default()
    }

    /// What went wrong saving, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone()
    }

    /// Whether your edit and an agent's clash, waiting for you to choose.
    pub fn clashing(&self) -> bool {
        self.sync.as_ref().is_some_and(|sync| sync.clash.is_some())
    }

    /// Reads the file off the UI thread: the first time to show it, then to follow it.
    fn read_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let read = cx.background_executor().spawn(async move { std::fs::read_to_string(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let _ = this.update_in(cx, |view, window, cx| view.on_read(read, window, cx));
        })
        .detach();
    }

    fn on_read(&mut self, read: std::io::Result<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.seen = self.model.read(cx).vault().find(&self.task).ok().and_then(|(_, task)| task.modified);
        let disk = match read {
            Ok(disk) => disk,
            Err(e) => {
                self.trouble = Some(format!("cannot read {}: {e}", self.title()).into());
                cx.notify();
                return;
            }
        };
        let Some(sync) = &mut self.sync else {
            self.editor.update(cx, |editor, cx| editor.set_value(disk.clone(), window, cx));
            self.sync = Some(Sync::new(disk));
            cx.notify();
            return;
        };
        let ours = self.editor.read(cx).value().to_string();
        match sync.on_disk(&disk, &ours) {
            OnDisk::Nothing => {}
            OnDisk::Apply(edits) => self.editor.update(cx, |editor, cx| apply_to_editor(editor, &edits, window, cx)),
            OnDisk::Clash => {}
        }
        cx.notify();
    }

    /// The text changed: saved once it holds still for `SAVE_SETTLE`.
    fn edited(&mut self, cx: &mut Context<Self>) {
        self.changed_at = cx.background_executor().now();
        if !self.armed {
            self.armed = true;
            self.save_when_settled(motion::SAVE_SETTLE, cx);
        }
    }

    fn save_when_settled(&mut self, wait: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |view, cx| {
                let still = cx.background_executor().now().saturating_duration_since(view.changed_at);
                if still < motion::SAVE_SETTLE {
                    view.save_when_settled(motion::SAVE_SETTLE - still, cx);
                    return;
                }
                view.armed = false;
                view.save(cx);
            });
        })
        .detach();
    }

    /// Writes your text off the UI thread if there is anything to write; a file changed meanwhile
    /// is merged first.
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            // One write at a time: this one's text is saved by the next round.
            self.edited(cx);
            return;
        }
        let ours = self.editor.read(cx).value().to_string();
        let Some(sync) = &self.sync else { return };
        let Some(text) = sync.to_save(&ours) else { return };
        self.saving = true;
        let (path, base) = (self.path.clone(), sync.base.clone());
        let job = cx.background_executor().spawn({
            let text = text.clone();
            async move { save_file(&path, &base, &text) }
        });
        cx.spawn(async move |this, cx| {
            let saved = job.await;
            let _ = this.update(cx, |view, cx| {
                view.saving = false;
                match saved {
                    Ok(Saved::Written) => {
                        view.trouble = None;
                        if let Some(sync) = &mut view.sync {
                            sync.saved(text);
                        }
                    }
                    // Nothing written: the watcher reports the change, it is merged into the text,
                    // and that edit saves again. No retry here, so nothing spins.
                    Ok(Saved::Changed) => {}
                    Err(e) => view.trouble = Some(format!("could not save {}: {e}", view.title()).into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves now, on this thread: on quitting and closing, when there is no later.
    /// Saves what is unsaved off the UI thread (the file's lock may be held by an agent), for
    /// closing and quitting: the job owns what it needs, so it finishes after the pane is gone,
    /// and quitting waits for it. Text that cannot go over the file is kept as a draft.
    pub fn save_in_background(&mut self, cx: &mut App) -> Task<()> {
        let ours = self.editor.read(cx).value().to_string();
        let Some(text) = self.sync.as_ref().and_then(|sync| sync.to_save(&ours)) else { return Task::ready(()) };
        let base = self.sync.as_ref().map(|sync| sync.base.clone()).unwrap_or_default();
        let (path, root, task) = (self.path.clone(), self.root.clone(), self.task.clone());
        cx.background_executor().spawn(async move {
            if !matches!(save_file(&path, &base, &text), Ok(Saved::Written)) {
                // Not written over theirs, and not lost. Nowhere is left to say a failure now.
                let _ = write_draft(&root, &task, &text);
            }
        })
    }

    /// Keeps your text and writes it over theirs; theirs is kept as a draft.
    fn keep_mine(&mut self, cx: &mut Context<Self>) {
        let Some(sync) = &mut self.sync else { return };
        let Some(theirs) = sync.clash.take() else { return };
        sync.base = theirs.clone();
        self.keep_draft(theirs, cx);
        self.save(cx);
        cx.notify();
    }

    /// Takes theirs into the pane; yours is kept as a draft.
    fn take_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sync) = &mut self.sync else { return };
        let Some(theirs) = sync.clash.take() else { return };
        sync.base = theirs.clone();
        let ours = self.editor.read(cx).value().to_string();
        self.keep_draft(ours.clone(), cx);
        let edits = merge_edits(&ours, &ours, &theirs).unwrap_or_default();
        self.editor.update(cx, |editor, cx| apply_to_editor(editor, &edits, window, cx));
        cx.notify();
    }

    /// Saves `text` under `.atelier/drafts/`, so the side not kept is never lost.
    fn keep_draft(&mut self, text: String, cx: &mut Context<Self>) {
        let (root, task) = (self.root.clone(), self.task.clone());
        let written = cx.background_executor().spawn(async move { write_draft(&root, &task, &text) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = written.await {
                let _ = this.update(cx, |view, cx| {
                    view.trouble = Some(format!("could not keep a draft of {}: {e}", view.title()).into());
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

/// Applies `edits` (byte ranges of the text as it is, in order) to the editor, keeping its
/// selection where it was in the text around them.
fn apply_to_editor(editor: &mut EditorState, edits: &[Edit], window: &mut Window, cx: &mut Context<EditorState>) {
    if edits.is_empty() {
        return;
    }
    let (selection, reversed) = (editor.selected_range(), editor.is_selection_reversed());
    for edit in edits.iter().rev() {
        editor.set_selected_range(edit.range.clone(), cx);
        editor.replace(edit.text.clone(), window, cx);
    }
    editor.set_selected_range_with_direction(shift(selection, edits), reversed, cx);
}

/// Where a selection is after `edits` (in order, none inside it in a clean merge): moved by what
/// changed before it.
fn shift(selection: Range<usize>, edits: &[Edit]) -> Range<usize> {
    let mut delta: isize = 0;
    for edit in edits {
        if edit.range.end <= selection.start {
            delta += edit.text.len() as isize - edit.range.len() as isize;
        }
    }
    let move_by = |at: usize| (at as isize + delta).max(0) as usize;
    move_by(selection.start)..move_by(selection.end)
}

/// The highlighter: the editor asks it for styled runs; it answers from `tones`.
#[derive(Default)]
struct Tones {
    tones: Vec<(Range<usize>, Tone)>,
}

impl InputHighlighter for Tones {
    fn language(&self) -> SharedString {
        "markdown".into()
    }

    fn update(&mut self, _: Option<InputEdit>, text: &Rope, _: bool, _: &mut Window, _: &mut Context<EditorState>) {
        // The whole file again: a task file is short, and a line's tone depends on lines above.
        self.tones = tones(&text.to_string());
    }

    fn styles(&self, range: &Range<usize>, _: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut runs = Vec::new();
        let mut at = range.start;
        for (tone_range, tone) in &self.tones {
            let (start, end) = (tone_range.start.max(at), tone_range.end.min(range.end));
            if start >= end {
                continue;
            }
            let style = match tone {
                Tone::Primary => HighlightStyle::default(),
                Tone::Secondary => {
                    HighlightStyle { color: Some(colour::TEXT_SECONDARY.into()), ..HighlightStyle::default() }
                }
            };
            runs.push((start..end, style));
            at = end;
        }
        if at < range.end {
            runs.push((at..range.end, HighlightStyle::default()));
        }
        runs
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

impl Focusable for TaskFileView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.preview { self.focus.clone() } else { self.editor.read(cx).focus_handle(cx) }
    }
}

impl Render for TaskFileView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // In a strip of tabs, the strip says all this.
        let header = (!self.in_strip)
            .then(|| pane::header().child(pane::name(self.title())).children(self.header_right_element(cx)));
        let body = match self.preview {
            true => {
                let blocks = self.preview_blocks_now(cx);
                let written =
                    self.written.of(&blocks, self.links.folders(cx), |view: &mut TaskFileView| &mut view.written, cx);
                let (this, linked) = (cx.entity().downgrade(), cx.entity().downgrade());
                let hovering = cx.entity().downgrade();
                let owner = preview::Owner {
                    written,
                    folders: self.links.folders(cx),
                    hovered: self.link_hovered.clone(),
                    hover: Rc::new(move |now, cx| {
                        let _ = hovering.update(cx, |view, cx| {
                            if view.link_hovered != now {
                                view.link_hovered = now;
                                cx.notify();
                            }
                        });
                    }),
                    copied: Box::new(move |_, cx| {
                        let _ =
                            this.update(cx, |view, cx| view.copied.now(|view: &mut TaskFileView| &mut view.copied, cx));
                    }),
                    opened: Rc::new(move |opens, cx| {
                        let _ = linked.update(cx, |_, cx| crate::file_links::open(&opens, cx));
                    }),
                };
                preview::pane(
                    "task-preview",
                    &self.focus.clone(),
                    &blocks,
                    self.find.as_ref().map(|finder| finder.finding(cx)).as_ref(),
                    &self.preview_scroll,
                    owner,
                )
            }
            false => div()
                .debug_selector(|| "task-file-editor".into())
                // ⌘ held over a link underlines it, the pointer still or not.
                .on_modifiers_changed(crate::file_links::command_changed)
                // ⌘-click, as in a terminal: the link where the click put the cursor, unless its
                // press opened it; a relative path beside the file, then in the task's copies.
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|view, event: &gpui::MouseUpEvent, _, cx| {
                        view.links.released(event, &view.editor, cx);
                    }),
                )
                .flex_1()
                .min_h_0()
                .font_family(text::FAMILY)
                .text_size(px(terminal::TEXT_SIZE))
                .line_height(px(terminal::ROW_HEIGHT))
                .text_color(colour::TEXT)
                .child(Editor::new(&self.editor))
                .into_any_element(),
        };
        // Find's bar over its top right, while open (⌘F).
        let shown = self.shown_blocks(cx);
        let bar = self.find.as_ref().map(|finder| {
            let said = finder.said(&self.editor, shown.as_deref().map(Vec::as_slice), cx);
            crate::find_bar::bar(&finder.field, said, Self::find_step, Self::close_find, cx)
        });
        div()
            .key_context(Scope::Markdown.context().unwrap_or_default())
            // ⌘E: the editor or its preview, the other.
            .on_action(cx.listener(|view, _: &TogglePreview, window, cx| view.set_preview(!view.preview, window, cx)))
            // ⌘F, ⌘G, ⌥⌘G: find in its text, as in a terminal.
            .on_action(cx.listener(|view, _: &crate::terminal_view::Find, window, cx| view.open_find(window, cx)))
            .on_action(cx.listener(|view, _: &crate::terminal_view::FindNext, _, cx| view.find_step(true, cx)))
            .on_action(cx.listener(|view, _: &crate::terminal_view::FindPrevious, _, cx| view.find_step(false, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(colour::GROUND)
            .children(header)
            .child(div().relative().flex_1().min_h_0().flex().flex_col().child(body).children(bar))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atelier_core::merge::apply_edits;

    const FILE: &str = "---\nstatus: todo\n---\n\n# Fix auth\n\n## Spec\nRefresh tokens.\n\n## Implementation\n<!-- the agent rewrites this when it stops -->\nnot <!-- here -->\n\n## Decisions\n- 12-01: on drop\n";

    fn tone_of(text: &str, needle: &str) -> Tone {
        let at = text.find(needle).unwrap();
        tones(text).into_iter().find(|(range, _)| range.contains(&at)).unwrap().1
    }

    #[test]
    fn frontmatter_and_hints_are_quiet_and_the_rest_is_text() {
        assert_eq!(tone_of(FILE, "status: todo"), Tone::Secondary, "frontmatter");
        assert_eq!(tone_of(FILE, "---\n\n#"), Tone::Secondary, "its closing line");
        assert_eq!(tone_of(FILE, "# Fix auth"), Tone::Primary);
        assert_eq!(tone_of(FILE, "<!-- the agent"), Tone::Secondary, "a comment on a line of its own");
        assert_eq!(tone_of(FILE, "not <!--"), Tone::Primary, "a comment inside a line is the line's");
        assert_eq!(tone_of(FILE, "- 12-01"), Tone::Primary, "a section is text, Decisions too");
        let covered: usize = tones(FILE).iter().map(|(range, _)| range.len()).sum();
        assert_eq!(covered, FILE.len(), "every byte has a tone");
        assert_eq!(tones("no frontmatter\n---\n"), [(0..19, Tone::Primary)], "--- only opens frontmatter on line one");
    }

    mod in_a_window {
        use super::super::*;
        use crate::test_support::TempDir;
        use atelier_core::vault::Vault;
        use gpui::{TestAppContext, VisualTestContext};

        const TASK: &str = "---\nstatus: todo\n---\n\n# Fix auth\n\n## Spec\nRefresh tokens.\n";

        fn pane<'a>(cx: &'a mut TestAppContext, vault: &TempDir) -> (Entity<TaskFileView>, &'a mut VisualTestContext) {
            showing(cx, vault, TASK)
        }

        /// The pane of `fix-auth`, once it shows `file`.
        fn showing<'a>(
            cx: &'a mut TestAppContext,
            vault: &TempDir,
            file: &str,
        ) -> (Entity<TaskFileView>, &'a mut VisualTestContext) {
            cx.executor().allow_parking();
            cx.update(gpui_base::init);
            let root = vault.0.clone();
            let model = cx.new(|cx| VaultModel::new(root.clone(), Vault::load(&root).unwrap(), cx));
            let id = TaskId::parse("fix-auth").unwrap();
            let (view, cx) = cx.add_window_view(|window, cx| TaskFileView::new(model, id, window, cx));
            assert!(until(cx, |cx| text(&view, cx) == file), "the file is shown: {:?}", text(&view, cx));
            (view, cx)
        }

        #[gpui::test]
        fn the_task_file_s_preview_draws_its_headings_as_a_document_s(cx: &mut TestAppContext) {
            // David, 9 December 2026: not the mockup's quiet captions, headings.
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
            let (view, cx) = pane(cx, &vault);
            view.update_in(cx, |view, window, cx| view.set_preview(true, window, cx));
            redraw(cx);
            let block = |n: usize, cx: &mut VisualTestContext| {
                let selector: &'static str = Box::leak(format!("preview-block-{n}").into_boxed_str());
                cx.debug_bounds(selector).unwrap_or_else(|| panic!("block {n}"))
            };
            let (spec, paragraph) = (block(1, cx), block(2, cx));
            assert_eq!(spec.size.height, paragraph.size.height, "a line of its text, no caption over a hairline");
        }

        /// Who said a file was to open, and which.
        fn heard_open(
            view: &Entity<TaskFileView>,
            cx: &mut VisualTestContext,
        ) -> Rc<std::cell::RefCell<Option<PathBuf>>> {
            let heard = Rc::new(std::cell::RefCell::new(None));
            let told = heard.clone();
            cx.update(|_, cx| {
                cx.subscribe(view, move |_, open: &crate::terminal_view::OpenFile, _| {
                    *told.borrow_mut() = Some(open.path.clone())
                })
                .detach()
            });
            heard
        }

        fn until_heard(heard: &Rc<std::cell::RefCell<Option<PathBuf>>>, cx: &mut VisualTestContext) -> Option<PathBuf> {
            (0..300).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                cx.run_until_parked();
                heard.borrow().is_some()
            });
            heard.borrow().clone()
        }

        #[gpui::test]
        fn a_repo_s_path_in_the_task_file_opens_from_the_task_s_copy_of_it(cx: &mut TestAppContext) {
            // David, 9 December 2026: ⌘-click on the task file's text did not work; its paths are
            // the repo's, not the board folder's.
            use gpui::{Modifiers, MouseButton};
            let task = "---\nstatus: todo\n---\n\n# Fix auth\n\nSee src/lib.rs now.\n";
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", task), ("work/b/fix-auth/api/src/lib.rs", "//\n")]);
            let (view, cx) = showing(cx, &vault, task);
            let heard = heard_open(&view, cx);
            let at = task.find("src/lib.rs").unwrap() + 4;
            let editor = view.read_with(cx, |view, _| view.editor.clone());
            editor.update(cx, |editor, cx| editor.set_selected_range(at..at, cx));
            redraw(cx);
            let text = cx.debug_bounds("task-file-editor").expect("its text");
            cx.simulate_mouse_up(text.center(), MouseButton::Left, Modifiers::command());
            let opened = until_heard(&heard, cx).expect("asked for, beside");
            assert!(opened.ends_with("work/b/fix-auth/api/src/lib.rs"), "{opened:?}");
        }

        #[gpui::test]
        fn a_task_the_task_file_names_opens_its_space_a_bare_id_read_from_its_board(cx: &mut TestAppContext) {
            use gpui::{Modifiers, MouseButton};
            let task = "---\nstatus: todo\n---\n\n# Fix auth\n\nAfter README and other/README.\n";
            let files =
                [("boards/b/fix-auth.md", task), ("boards/b/README.md", "# B\n"), ("boards/other/README.md", "# O\n")];
            let vault = TempDir::vault(&files);
            let (view, cx) = showing(cx, &vault, task);
            let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
            let told = heard.clone();
            cx.update(|_, cx| {
                cx.subscribe(&view, move |_, open: &crate::board::OpenTask, _| {
                    told.borrow_mut().push(open.0.to_string())
                })
                .detach()
            });
            let editor = view.read_with(cx, |view, _| view.editor.clone());
            redraw(cx);
            let text = cx.debug_bounds("task-file-editor").expect("its text");
            for at in [task.find("README").unwrap() + 2, task.find("other/README").unwrap() + 2] {
                editor.update(cx, |editor, cx| editor.set_selected_range(at..at, cx));
                cx.simulate_mouse_up(text.center(), MouseButton::Left, Modifiers::command());
                let count = heard.borrow().len();
                (0..300).any(|_| {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    cx.run_until_parked();
                    heard.borrow().len() > count
                });
            }
            assert_eq!(*heard.borrow(), ["b/README", "other/README"], "its own board's, then the one named");
        }

        #[gpui::test]
        fn a_markdown_link_s_text_in_the_task_file_opens_its_address(cx: &mut TestAppContext) {
            use gpui::{Modifiers, MouseButton};
            let task = "---\nstatus: todo\n---\n\n# Fix auth\n\nSee [the plan](plan.md) now.\n";
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", task), ("boards/b/plan.md", "# Plan\n")]);
            let (view, cx) = showing(cx, &vault, task);
            let heard = heard_open(&view, cx);
            let at = task.find("the plan").unwrap() + 5;
            let editor = view.read_with(cx, |view, _| view.editor.clone());
            editor.update(cx, |editor, cx| editor.set_selected_range(at..at, cx));
            redraw(cx);
            let text = cx.debug_bounds("task-file-editor").expect("its text");
            cx.simulate_mouse_up(text.center(), MouseButton::Left, Modifiers::command());
            let opened = until_heard(&heard, cx).expect("asked for, beside");
            assert!(opened.ends_with("boards/b/plan.md"), "{opened:?}");
        }

        #[gpui::test]
        fn command_click_on_a_link_in_the_task_file_s_table_opens_it(cx: &mut TestAppContext) {
            // David, 9 December 2026: a table's links did not open in the task file's preview.
            use gpui::{Modifiers, MouseButton, point};
            let task = "---\nstatus: todo\n---\n\n# Fix auth\n\n| Page | Where |\n| --- | --- |\n| [the plan](plan.md) | end |\n";
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", task), ("boards/b/plan.md", "# Plan\n")]);
            let (view, cx) = showing(cx, &vault, task);
            let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
            let told = heard.clone();
            cx.update(|_, cx| {
                cx.subscribe(&view, move |_, open: &crate::terminal_view::OpenFile, _| {
                    *told.borrow_mut() = Some(open.path.clone())
                })
                .detach()
            });
            view.update_in(cx, |view, window, cx| view.set_preview(true, window, cx));
            redraw(cx);
            redraw(cx);
            // Its table is the block after the fields: the row under the header, on `plan`.
            let table = cx.debug_bounds("preview-block-1").expect("its table");
            let advance = crate::theme::text::ADVANCE * crate::theme::text::META;
            let on_plan = point(table.left() + gpui::px(advance * 5.5), table.top() + table.size.height * 0.75);
            cx.simulate_mouse_down(on_plan, MouseButton::Left, Modifiers::command());
            cx.simulate_mouse_up(on_plan, MouseButton::Left, Modifiers::command());
            let opened = (0..300).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                cx.run_until_parked();
                heard.borrow().is_some()
            });
            assert!(opened, "the file it points at, asked for beside");
        }

        #[gpui::test]
        fn command_f_finds_in_the_task_file_as_in_any_file(cx: &mut TestAppContext) {
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
            let (view, cx) = pane(cx, &vault);
            cx.update(|window, cx| {
                let bindings = crate::keymap::key_bindings(crate::command_action, cx);
                cx.bind_keys(bindings);
                window.focus(&view.read(cx).editor.read(cx).focus_handle(cx), cx);
            });
            cx.simulate_keystrokes("cmd-f");
            cx.simulate_input("TO");
            redraw(cx);
            assert!(cx.debug_bounds("find-bar").is_some());
            let said = |cx: &mut VisualTestContext| view.update(cx, |view, cx| view.find_said(cx));
            assert_eq!(said(cx).as_deref(), Some("1 of 2"), "todo and tokens: letters in any case");
            cx.simulate_keystrokes("cmd-g");
            assert_eq!(said(cx).as_deref(), Some("2 of 2"));
            cx.simulate_keystrokes("escape");
            redraw(cx);
            assert!(cx.debug_bounds("find-bar").is_none());
        }

        fn text(view: &Entity<TaskFileView>, cx: &mut VisualTestContext) -> String {
            view.read_with(cx, |view, cx| view.editor.read(cx).value().to_string())
        }

        /// Types `typed` at the end of the text.
        fn type_at_end(view: &Entity<TaskFileView>, cx: &mut VisualTestContext, typed: &str) {
            let editor = view.read_with(cx, |view, _| view.editor.clone());
            editor.update_in(cx, |editor, window, cx| {
                let end = editor.value().len();
                editor.set_selected_range(end..end, cx);
                editor.insert(typed.to_string(), window, cx);
            });
        }

        /// Lets saves fall due (their clock is the test's) and the watcher report (its clock is
        /// real), until `done` holds; five seconds at most.
        fn until(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) -> bool {
            for _ in 0..250 {
                cx.run_until_parked();
                cx.executor().advance_clock(motion::SAVE_SETTLE);
                cx.run_until_parked();
                if done(cx) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        }

        fn disk(vault: &TempDir) -> String {
            std::fs::read_to_string(vault.0.join("boards/b/fix-auth.md")).unwrap()
        }

        fn drafts(vault: &TempDir) -> Vec<String> {
            let dir = vault.0.join(".atelier/drafts");
            std::fs::read_dir(dir).map_or(Vec::new(), |entries| {
                entries.map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect()
            })
        }

        fn redraw(cx: &mut VisualTestContext) {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        #[gpui::test]
        fn the_preview_draws_the_file_follows_it_and_the_icons_switch_back(cx: &mut TestAppContext) {
            use atelier_core::markdown::Block;
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
            let (view, cx) = pane(cx, &vault);
            redraw(cx);
            assert!(cx.debug_bounds("task-file-editor").is_some() && cx.debug_bounds("task-preview").is_none());
            assert!(cx.debug_bounds("task-file-edit").is_none(), "one icon: editing, the eye alone");
            let preview = cx.debug_bounds("task-file-preview").expect("the preview icon").center();
            cx.simulate_click(preview, gpui::Modifiers::none());
            redraw(cx);
            assert!(view.read_with(cx, |view, _| view.previewing()), "previewing");
            assert!(cx.debug_bounds("task-preview").is_some() && cx.debug_bounds("task-file-editor").is_none());
            let headings = |cx: &mut VisualTestContext| {
                view.read_with(cx, |view, _| {
                    view.preview_blocks().iter().filter(|block| matches!(block, Block::Heading { .. })).count()
                })
            };
            assert_eq!(headings(cx), 1, "## Spec");
            std::thread::sleep(Duration::from_millis(200));
            vault.write("boards/b/fix-auth.md", &format!("{TASK}\n## Implementation\nDone.\n"));
            assert!(until(cx, |cx| headings(cx) == 2), "an agent's edit shows as it lands");
            redraw(cx);
            assert!(cx.debug_bounds("task-file-preview").is_none(), "previewing, the pencil alone");
            let edit = cx.debug_bounds("task-file-edit").expect("the edit icon").center();
            cx.simulate_click(edit, gpui::Modifiers::none());
            redraw(cx);
            assert!(!view.read_with(cx, |view, _| view.previewing()), "editing again");
            assert!(cx.debug_bounds("task-file-editor").is_some());
        }

        #[gpui::test]
        fn command_e_switches_edit_and_preview_and_the_pane_keeps_the_keyboard(cx: &mut TestAppContext) {
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
            let (view, cx) = pane(cx, &vault);
            cx.update(|_, cx| cx.bind_keys(crate::keymap::key_bindings(crate::command_action, cx)));
            view.update_in(cx, |view, window, cx| window.focus(&view.focus_handle(cx), cx));
            let state = |cx: &mut VisualTestContext| {
                view.update_in(cx, |view, window, cx| (view.previewing(), view.focus_handle(cx).is_focused(window)))
            };
            cx.simulate_keystrokes("cmd-e");
            redraw(cx);
            assert_eq!(state(cx), (true, true), "its preview, still with the keyboard");
            cx.simulate_keystrokes("cmd-e");
            redraw(cx);
            assert_eq!(state(cx), (false, true), "editing again, typing where it was");
        }

        #[gpui::test]
        fn a_task_moved_to_another_board_is_written_where_it_went(cx: &mut TestAppContext) {
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK), ("boards/c/board.yml", "")]);
            let (view, cx) = pane(cx, &vault);
            let model = view.read_with(cx, |view, _| view.model.clone());
            std::fs::rename(vault.0.join("boards/b/fix-auth.md"), vault.0.join("boards/c/fix-auth.md")).unwrap();
            let moved = vault.0.canonicalize().unwrap().join("boards/c/fix-auth.md");
            assert!(until(cx, |cx| view.read_with(cx, |view, _| view.path() == moved)), "it follows its file");
            let copies = view.read_with(cx, |view, cx| view.links.folders(cx).copies.unwrap());
            assert!(copies.ends_with("work/c/fix-auth"), "its paths are its copies' there: {copies:?}");
            type_at_end(&view, cx, "Log them.\n");
            let there = || std::fs::read_to_string(vault.0.join("boards/c/fix-auth.md")).unwrap();
            assert!(until(cx, |_| there().ends_with("Log them.\n")), "saved where it is");
            assert!(!vault.0.join("boards/b/fix-auth.md").exists(), "never made again where it was");
            drop(model);
        }

        #[gpui::test]
        fn what_you_type_is_saved_once_you_pause(cx: &mut TestAppContext) {
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
            let (view, cx) = pane(cx, &vault);
            type_at_end(&view, cx, "Log them.\n");
            assert!(until(cx, |_| disk(&vault).ends_with("Log them.\n")));
            // Our own write comes back through the watcher: the text is left as it is.
            std::thread::sleep(Duration::from_millis(200));
            until(cx, |_| true);
            assert_eq!(text(&view, cx), format!("{TASK}Log them.\n"));
        }

        #[gpui::test]
        fn an_agent_s_edit_is_followed_or_merged_with_yours(cx: &mut TestAppContext) {
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
            let (view, cx) = pane(cx, &vault);
            std::thread::sleep(Duration::from_millis(200));
            vault.write("boards/b/fix-auth.md", &TASK.replace("todo", "in-progress"));
            assert!(until(cx, |cx| text(&view, cx).contains("in-progress")), "followed while nothing is unsaved");

            type_at_end(&view, cx, "Mine.\n");
            vault.write("boards/b/fix-auth.md", &TASK.replace("todo", "review"));
            let both = |cx: &mut VisualTestContext| {
                let disk = disk(&vault);
                disk.contains("status: review") && disk.ends_with("Mine.\n") && text(&view, cx) == disk
            };
            assert!(until(cx, both), "merged and saved: {:?}", disk(&vault));
        }

        #[gpui::test]
        fn a_clash_keeps_mine_or_takes_theirs_and_never_loses_the_other(cx: &mut TestAppContext) {
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
            let (view, cx) = pane(cx, &vault);
            let editor = view.read_with(cx, |view, _| view.editor.clone());
            editor.update_in(cx, |editor, window, cx| editor.set_value(TASK.replace("Refresh", "Rotate"), window, cx));
            view.update(cx, |view, cx| view.edited(cx));
            vault.write("boards/b/fix-auth.md", &TASK.replace("Refresh", "Revoke"));
            assert!(until(cx, |cx| view.read_with(cx, |v, _| v.clashing())), "the clash is said");
            assert!(disk(&vault).contains("Revoke"), "theirs not written over");

            view.update(cx, |view, cx| view.keep_mine(cx));
            assert!(until(cx, |_| disk(&vault).contains("Rotate")), "mine written");
            assert!(drafts(&vault).iter().any(|draft| draft.contains("Revoke")), "theirs kept as a draft");

            vault.write("boards/b/fix-auth.md", &TASK.replace("Refresh", "Renew"));
            editor.update_in(cx, |editor, window, cx| editor.set_value(TASK.replace("Refresh", "Reuse"), window, cx));
            view.update(cx, |view, cx| view.edited(cx));
            assert!(until(cx, |cx| view.read_with(cx, |v, _| v.clashing())));
            view.update_in(cx, |view, window, cx| view.take_theirs(window, cx));
            assert!(until(cx, |cx| text(&view, cx).contains("Renew")));
            assert!(drafts(&vault).iter().any(|draft| draft.contains("Reuse")), "mine kept as a draft");
        }

        #[gpui::test]
        fn typing_while_an_agent_keeps_moving_the_task_loses_nothing(cx: &mut TestAppContext) {
            let vault = TempDir::vault(&[("boards/b/fix-auth.md", TASK)]);
            let (view, cx) = pane(cx, &vault);
            let path = vault.0.join("boards/b/fix-auth.md");
            let agent = std::thread::spawn(move || {
                for i in 0..20 {
                    let status = ["todo", "in-progress", "review"][i % 3];
                    atelier_core::task::Task::edit_file(&path, |task| task.set_status(status)).unwrap();
                    std::thread::sleep(Duration::from_millis(15));
                }
                atelier_core::task::Task::edit_file(&path, |task| task.set_status("done")).unwrap();
            });
            for line in 0..20 {
                type_at_end(&view, cx, &format!("line {line}\n"));
                cx.run_until_parked();
                cx.executor().advance_clock(motion::SAVE_SETTLE);
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(10));
            }
            agent.join().unwrap();
            let done = |cx: &mut VisualTestContext| {
                let disk = disk(&vault);
                disk.contains("status: done")
                    && (0..20).all(|l| disk.contains(&format!("line {l}\n")))
                    && text(&view, cx) == disk
            };
            assert!(until(cx, done), "{}", disk(&vault));
            assert!(!view.read_with(cx, |v, _| v.clashing()), "different lines: never a clash");
        }
    }

    #[test]
    fn our_own_write_coming_back_changes_nothing() {
        let mut sync = Sync::new(FILE.into());
        assert_eq!(sync.on_disk(FILE, FILE), OnDisk::Nothing);
    }

    #[test]
    fn with_nothing_unsaved_the_text_follows_the_file() {
        let mut sync = Sync::new(FILE.into());
        let theirs = FILE.replace("status: todo", "status: review");
        let OnDisk::Apply(edits) = sync.on_disk(&theirs, FILE) else { panic!("applied") };
        assert_eq!(apply_edits(FILE, &edits), theirs);
        assert_eq!(sync.base, theirs);
        assert_eq!(sync.to_save(&theirs), None, "nothing to save: it is the file");
    }

    #[test]
    fn an_agent_s_edit_merges_into_yours_and_both_are_saved() {
        let mut sync = Sync::new(FILE.into());
        let ours = FILE.replace("Refresh tokens.", "Refresh tokens.\nLog them.");
        let theirs = FILE.replace("status: todo", "status: review");
        let OnDisk::Apply(edits) = sync.on_disk(&theirs, &ours) else { panic!("merged") };
        let merged = apply_edits(&ours, &edits);
        assert!(merged.contains("status: review") && merged.contains("Log them."));
        assert_eq!(sync.to_save(&merged).as_deref(), Some(merged.as_str()), "yours still to write");
        sync.saved(merged.clone());
        assert_eq!(sync.on_disk(&merged, &merged), OnDisk::Nothing);
    }

    #[test]
    fn a_clash_waits_for_you_and_saving_waits_with_it() {
        let mut sync = Sync::new(FILE.into());
        let ours = FILE.replace("Refresh", "Rotate");
        let theirs = FILE.replace("Refresh", "Revoke");
        assert_eq!(sync.on_disk(&theirs, &ours), OnDisk::Clash);
        assert_eq!(sync.clash.as_deref(), Some(theirs.as_str()));
        assert_eq!(sync.to_save(&ours), None, "never over theirs without asking");
    }
}
