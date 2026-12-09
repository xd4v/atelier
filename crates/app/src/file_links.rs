//! ⌘-click in a file's text and in a markdown preview, as in a terminal (David, 9 December 2026):
//! the URL or path under the pointer, found as a terminal finds it (`atelier_terminal::links`, the
//! disk asked off the UI thread), opened as a terminal opens it: a URL in the browser, a folder in
//! Finder, a file in a tab beside (the space opens it, `OpenFile`).

use std::path::{Path, PathBuf};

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
/// Where a path a file names is looked for: its own folder, then (the task file's) each of the
/// task's copies of its repos, the folders of its task folder (David, 9 December 2026: the task
/// file names the repo's paths).
#[derive(Clone, Debug, Default)]
pub struct Folders {
    pub file: Option<PathBuf>,
    pub copies: Option<PathBuf>,
}

impl Folders {
    /// A file's: its own folder.
    pub fn of(path: &Path) -> Folders {
        Folders { file: path.parent().map(Path::to_path_buf), copies: None }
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
    let mut tried: Vec<Option<&Path>> = each.iter().map(|folder| Some(folder.as_path())).collect();
    if tried.is_empty() {
        tried.push(None);
    }
    match address.or_else(|| markdown_link_at(text, index)) {
        Some(address) => {
            tried.iter().find_map(|folder| links::opens_address(address, *folder, home, links::kind_on_disk))
        }
        None => tried
            .iter()
            .find_map(|folder| links::find_in_text(text, index, *folder, home, links::kind_on_disk))
            .map(|link| link.opens),
    }
}

fn line_at(text: &str, offset: usize) -> (&str, usize) {
    let offset = offset.min(text.len());
    let start = text[..offset].rfind('\n').map_or(0, |at| at + 1);
    let end = text[offset..].find('\n').map_or(text.len(), |at| offset + at);
    (&text[start..end], text[start..offset].chars().count())
}

/// A click let go of in a file's text: with ⌘ held, and not a drag that selected text, the link
/// where it put the cursor opened (`open_at_cursor`).
/// The address of the markdown link (`[text](address)`) holding character `index` of `line`,
/// its text or its address.
fn markdown_link_at(line: &str, index: usize) -> Option<&str> {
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
            return Some(line[chars[close + 1].0 + 1..chars[end].0].trim()).filter(|address| !address.is_empty());
        }
        at = end + 1;
    }
    None
}

pub fn command_released<V: EventEmitter<OpenFile>>(
    event: &gpui::MouseUpEvent,
    editor: &Entity<EditorState>,
    folders: Folders,
    cx: &mut Context<V>,
) {
    if event.modifiers.platform && editor.read(cx).selected_range().is_empty() {
        open_at_cursor(editor, folders, cx);
    }
}

/// ⌘-click in a file's text: the link where the click put its cursor, found off the UI thread
/// (paths under `folder`, the file's), opened; nothing there, nothing.
pub fn open_at_cursor<V: EventEmitter<OpenFile>>(editor: &Entity<EditorState>, folders: Folders, cx: &mut Context<V>) {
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
        assert_eq!(markdown_link_at(line, 6), Some("docs/plan.md"), "on its text");
        assert_eq!(markdown_link_at(line, 18), Some("docs/plan.md"), "on its address");
        assert_eq!(markdown_link_at(line, 33), Some("https://a.b/c"));
        assert_eq!(markdown_link_at(line, 1), None, "outside any");
        assert_eq!(markdown_link_at(line, 29), None, "between two");
        assert_eq!(markdown_link_at("a [b] c (d)", 3), None, "a bracket not followed by its address");
        assert_eq!(markdown_link_at("é [plan](p.md)", 4), Some("p.md"), "characters, not bytes");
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
