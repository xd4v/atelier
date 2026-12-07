//! What ⌘V puts in a pane, from what the clipboard holds: copied files as their paths, text as it
//! is, an image as the path of a file holding it (`atelier_core::pasted`), so an agent at the
//! prompt can open it.

use gpui::{ClipboardEntry, ClipboardItem, Image};

/// What a paste types into a pane.
#[derive(Debug, PartialEq)]
pub enum Pasted {
    Text(String),
    /// Saved to a file first, off the UI thread; its path is typed.
    Image(Image),
}

/// What pasting `item` types. Files come first: Finder copies their names as text beside them.
/// Taken whole, so an image's bytes (megabytes for a TIFF) move rather than copy.
pub fn of(item: ClipboardItem) -> Option<Pasted> {
    let paths = item.entries.iter().find_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
        _ => None,
    });
    if let Some(paths) = paths {
        return Some(Pasted::Text(atelier_core::pasted::line(paths)));
    }
    if let Some(text) = item.text() {
        return Some(Pasted::Text(text));
    }
    item.entries.into_iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(Pasted::Image(image)),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gpui::{ClipboardString, ExternalPaths, ImageFormat};

    use super::*;

    fn image() -> Image {
        Image { format: ImageFormat::Png, bytes: vec![1, 2, 3], id: 7 }
    }

    #[test]
    fn copied_files_paste_as_their_paths_not_the_names_finder_gives_as_text() {
        let paths = ExternalPaths([PathBuf::from("/Users/me/Shot 1.png"), PathBuf::from("/tmp/b.txt")].into());
        let item = ClipboardItem {
            entries: vec![
                ClipboardEntry::ExternalPaths(paths),
                ClipboardEntry::String(ClipboardString::new("Shot 1.png\rb.txt".into())),
            ],
        };
        assert_eq!(of(item), Some(Pasted::Text("'/Users/me/Shot 1.png' /tmp/b.txt ".into())));
    }

    #[test]
    fn text_pastes_as_it_is_and_an_image_alone_as_an_image() {
        assert_eq!(of(ClipboardItem::new_string("ls\n".into())), Some(Pasted::Text("ls\n".into())));
        assert_eq!(of(ClipboardItem::new_image(&image())), Some(Pasted::Image(image())));
        assert_eq!(of(ClipboardItem { entries: Vec::new() }), None);
    }
}
