//! ⌘-click in a file's text and in a markdown preview, as in a terminal (David, 9 December 2026):
//! the URL or path under the pointer, found as a terminal finds it (`atelier_terminal::links`, the
//! disk asked off the UI thread), opened as a terminal opens it: a URL in the browser, a folder in
//! Finder, a file in a tab beside (the space opens it, `OpenFile`).

use std::path::PathBuf;

use atelier_terminal::links::{self, Opens};
use gpui::{Context, Entity, EventEmitter};
use gpui_base::input::EditorState;

use crate::terminal_view::OpenFile;

/// Opens what a link names: a folder in Finder, a URL in the browser, a file beside (the space).
pub fn open<V: EventEmitter<OpenFile>>(opens: &Opens, cx: &mut Context<V>) {
    match opens {
        Opens::Folder(path) => cx.open_with_system(path),
        Opens::Url(url) => cx.open_url(url),
        Opens::File { path, line, column } => cx.emit(OpenFile { path: path.clone(), line: *line, column: *column }),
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
pub fn command_released<V: EventEmitter<OpenFile>>(
    event: &gpui::MouseUpEvent,
    editor: &Entity<EditorState>,
    folder: Option<PathBuf>,
    cx: &mut Context<V>,
) {
    if event.modifiers.platform && editor.read(cx).selected_range().is_empty() {
        open_at_cursor(editor, folder, cx);
    }
}

/// ⌘-click in a file's text: the link where the click put its cursor, found off the UI thread
/// (paths under `folder`, the file's), opened; nothing there, nothing.
pub fn open_at_cursor<V: EventEmitter<OpenFile>>(
    editor: &Entity<EditorState>,
    folder: Option<PathBuf>,
    cx: &mut Context<V>,
) {
    let editor = editor.read(cx);
    let text = editor.value();
    let (line, index) = line_at(&text, editor.cursor());
    let line = line.to_string();
    let finding = cx.background_executor().spawn(async move {
        let home = std::env::home_dir();
        links::find_in_text(&line, index, folder.as_deref(), home.as_deref(), links::kind_on_disk)
    });
    cx.spawn(async move |this, cx| {
        if let Some(link) = finding.await {
            let _ = this.update(cx, |_, cx| open(&link.opens, cx));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_is_read_as_its_line_and_its_character_in_it() {
        let text = "first\nsee docs/plan.md\nlast";
        assert_eq!(line_at(text, 10), ("see docs/plan.md", 4), "on its second line, its fifth character");
        assert_eq!(line_at(text, 0), ("first", 0));
        assert_eq!(line_at(text, text.len()), ("last", 4), "at the very end");
        assert_eq!(line_at("café plan", 6), ("café plan", 5), "characters, not bytes");
    }
}
