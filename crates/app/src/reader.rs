//! The file reader (decisions.md §6 Space, §18 item 12, `mockups/atelier-file-reader.html`): a file
//! ⌘-clicked in a terminal, read-only beside it, at the line asked for, following the file live as
//! an agent changes it. Agents edit; you read.

use std::path::{Path, PathBuf};

use atelier_core::watch::Watcher;
use atelier_terminal::wakeup::Wakeup;
use gpui::{
    App, AppContext, Context, Edges, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement,
    Pixels, Render, ShapedLine, SharedString, StatefulInteractiveElement, Styled, Task, TextRun, TextStyle, Window,
    div, px,
};
use gpui_base::input::{Editor, EditorLineNumberRenderer, EditorState, InputEditorStyle, Position};

use crate::pane;
use crate::theme::{colour, layout, space, terminal, text};

/// The largest file the reader loads: past it, it says how large and offers Finder. Reading and
/// laying out a huge log would stall opening, which must feel instant.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// What the reader can show of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// Bytes that are not UTF-8 text (an image, a binary).
    NotText,
    TooLarge(u64),
    Gone,
    Unreadable(String),
}

/// Whether bytes are text to show: UTF-8, with no NUL (which no text file holds).
pub fn classify(bytes: Vec<u8>) -> Content {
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

/// How the header names a file: relative to the folder it was opened from when under it, else
/// with `~` for the home folder.
pub fn title(path: &Path, folder: Option<&Path>, home: Option<&Path>) -> String {
    match folder.and_then(|folder| path.strip_prefix(folder).ok()) {
        Some(inside) if !inside.as_os_str().is_empty() => inside.display().to_string(),
        _ => crate::paths::tilde(path, home),
    }
}

/// A file in a pane, read-only.
pub struct ReaderView {
    path: PathBuf,
    title: SharedString,
    editor: Entity<EditorState>,
    /// What the last read found; `None` until the first answers.
    content: Option<Content>,
    /// Where to put the cursor once the text is in: the place asked for.
    place: Option<(u32, u32)>,
    /// Reads asked for, and the number of the last applied: an older one is dropped.
    reads: u64,
    applied: u64,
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
            let mut editor = EditorState::new(window, cx).line_number(true).soft_wrap(false);
            editor.set_readonly(true, cx);
            editor.set_editor_style(InputEditorStyle {
                foreground: colour::TEXT.into(),
                muted_foreground: colour::TEXT_SECONDARY.into(),
                background: colour::GROUND.into(),
                border: colour::HAIRLINE.into(),
                selection: terminal::SELECTION.into(),
                caret: colour::YOU.into(),
                editor_active_line: Some(colour::SELECTED.into()),
                ..InputEditorStyle::default()
            });
            let (y, x) = layout::READER_PAD;
            editor.set_editor_paddings(Edges { top: px(y), bottom: px(y), left: px(x), right: px(x) });
            editor
        });
        let mut reader = ReaderView {
            path: PathBuf::new(),
            title: SharedString::default(),
            editor,
            content: None,
            place: None,
            reads: 0,
            applied: 0,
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
            self.path = path;
            self.title = title.into();
            self.content = None;
            self.follow(window, cx);
        }
        self.place = Some(place(line, column));
        self.read(window, cx);
    }

    /// Watches the file's folder, and reads the file again when it changes (an agent's edit).
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wakeup = Wakeup::new();
        let folder = self.path.parent().map(Path::to_path_buf);
        // Events name real paths: compared against the file's real one.
        let real = folder.as_deref().and_then(|folder| Some(folder.canonicalize().ok()?.join(self.path.file_name()?)));
        let watcher = folder.zip(real).and_then(|(folder, real)| {
            let wakeup = wakeup.clone();
            Watcher::new(&folder, move |events| {
                if events.iter().any(|event| event.rescan || event.path == real) {
                    wakeup.signal();
                }
            })
            .ok()
        });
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
        self.reads += 1;
        let (number, path) = (self.reads, self.path.clone());
        let read = cx.background_executor().spawn(async move { read(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let content = read.await;
            let _ = this.update_in(cx, |reader, window, cx| reader.apply(number, content, window, cx));
        })
        .detach();
    }

    fn apply(&mut self, number: u64, content: Content, window: &mut Window, cx: &mut Context<Self>) {
        if number < self.applied {
            return;
        }
        self.applied = number;
        if let Content::Text(text) = &content
            && self.content.as_ref() != Some(&content)
        {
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
        self.content = Some(content);
        if let (Some((line, column)), Some(Content::Text(_))) = (self.place.take(), &self.content) {
            self.editor.update(cx, |editor, cx| editor.set_cursor_position(Position::new(line, column), window, cx));
        }
        cx.notify();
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

impl Focusable for ReaderView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl Render for ReaderView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = pane::header().child(self.title.clone()).child(div().ml_auto().child("read-only"));
        let name = self.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        // What cannot be shown is said, with Finder to take it from there.
        let said = match &self.content {
            Some(Content::NotText) => Some((format!("{name} is not text"), false, true)),
            Some(Content::TooLarge(bytes)) => {
                Some((format!("{name} is too large to read here ({})", megabytes(*bytes)), false, true))
            }
            Some(Content::Gone) => Some((format!("{name} is not there any more"), false, false)),
            Some(Content::Unreadable(why)) => Some((format!("cannot read {name}: {why}"), true, true)),
            Some(Content::Text(_)) | None => None,
        };
        let body = match said {
            None => div()
                .flex_1()
                .min_h_0()
                .font_family(text::FAMILY)
                .text_size(px(terminal::TEXT_SIZE))
                .line_height(px(terminal::ROW_HEIGHT))
                .text_color(colour::TEXT)
                .child(Editor::new(&self.editor).with_line_number_renderer(Gutter))
                .into_any_element(),
            Some((said, failed, finder)) => {
                let path = self.path.clone();
                div()
                    .debug_selector(|| "reader-said".into())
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
        };
        div().size_full().flex().flex_col().bg(colour::GROUND).child(header).child(body)
    }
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
        use gpui::{TestAppContext, size};
        use std::time::Instant;
        let dir = TempDir::new();
        let line = "    let drag = DragState::start(task(), todo()); // a line of code, like most\n";
        let lines = (MAX_BYTES as usize / 2) / line.len();
        dir.write("big.rs", &line.repeat(lines));
        let path = dir.0.join("big.rs");

        let text_system = std::sync::Arc::new(gpui_apple::AppleTextSystem::new());
        let mut cx = TestAppContext::build_with_text_system(gpui::TestDispatcher::new(0), None, text_system);
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_base::init(cx);
            cx.text_system().add_fonts(crate::assets::FONTS.map(std::borrow::Cow::Borrowed).to_vec()).unwrap()
        });
        let (reader, cx) = cx.add_window_view(|window, cx| {
            ReaderView::new(path.clone(), "big.rs".into(), Some(lines as u32 / 2), None, window, cx)
        });
        cx.simulate_resize(size(px(1000.), px(800.)));
        let content = read(&path);
        let start = Instant::now();
        reader.update_in(cx, |reader, window, cx| {
            reader.reads += 1;
            let number = reader.reads;
            reader.place = Some(place(Some(lines as u32 / 2), None));
            reader.apply(number, content, window, cx)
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

    #[test]
    fn text_is_utf_8_without_nul() {
        assert_eq!(classify(b"fn main() {}\n".to_vec()), Content::Text("fn main() {}\n".into()));
        assert_eq!(classify("caf\u{e9}".as_bytes().to_vec()), Content::Text("caf\u{e9}".into()));
        assert_eq!(classify(b"\x89PNG\r\n\x1a\n\0\0".to_vec()), Content::NotText);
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
    fn the_title_is_where_you_opened_it_from() {
        let (folder, home) = (Some(Path::new("/Users/me/work/task")), Some(Path::new("/Users/me")));
        assert_eq!(title(Path::new("/Users/me/work/task/src/drag.rs"), folder, home), "src/drag.rs");
        assert_eq!(title(Path::new("/Users/me/notes/a.md"), folder, home), "~/notes/a.md");
        assert_eq!(title(Path::new("/etc/hosts"), folder, home), "/etc/hosts");
        assert_eq!(title(Path::new("/etc/hosts"), None, None), "/etc/hosts");
    }
}
