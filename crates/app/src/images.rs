//! Images as the app draws them: in a terminal pane (`docs/plans/terminal-images.md`), where each
//! placement on screen starts, read from its placeholder cells, and the decoded images, kept within
//! a bound; in the file reader, an image file at its size on this screen, shrunk to fit. Both
//! decode the same way, off the UI thread.

use std::collections::HashMap;
use std::sync::Arc;

use atelier_terminal::graphics::PNG_SIGNATURE;
use gpui::{ImageFormat, RenderImage, SvgRenderer};

use atelier_terminal::screen::Tile;

/// The most decoded pixels a pane keeps, in bytes (4 a pixel); past it, the image drawn least
/// lately goes, never one on screen.
pub const MAX_DECODED: usize = 64 * 1024 * 1024;

/// Where a placement on screen has its top-left cell: its line may be above the screen (an image
/// scrolled half out of view).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub placement: u32,
    pub line: i32,
    pub column: usize,
}

/// Each placement on screen once, where it starts: from the first of its cells seen, less the
/// row of the image it starts.
pub fn anchors<'a>(rows: impl IntoIterator<Item = (usize, &'a [Tile])>) -> Vec<Anchor> {
    let mut seen = std::collections::HashSet::new();
    let mut found = Vec::new();
    for (line, tiles) in rows {
        for tile in tiles.iter().filter(|tile| seen.insert(tile.placement)) {
            let line = i64::try_from(line).unwrap_or(i64::MAX) - i64::from(tile.row);
            let line = i32::try_from(line).unwrap_or(i32::MIN);
            found.push(Anchor { placement: tile.placement, line, column: tile.column });
        }
    }
    found
}

/// The image format `bytes` are, from their first bytes: those GPUI decodes that a file reader
/// meets (PNG, JPEG, GIF, WebP); `None` for anything else.
pub fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
    match bytes {
        _ if bytes.starts_with(PNG_SIGNATURE) => Some(ImageFormat::Png),
        [0xff, 0xd8, 0xff, ..] => Some(ImageFormat::Jpeg),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(ImageFormat::Gif),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(ImageFormat::Webp),
        _ => None,
    }
}

/// The size an image of `pixels` is drawn at in `room`, both in points: its own size on a screen
/// of `scale` pixels a point, shrunk to fit and never enlarged, its shape kept.
pub fn fit(pixels: (u32, u32), scale: f32, room: (f32, f32)) -> (f32, f32) {
    let (width, height) =
        (pixels.0.max(1) as f32 / scale.max(f32::EPSILON), pixels.1.max(1) as f32 / scale.max(f32::EPSILON));
    let shrink = (room.0 / width).min(room.1 / height).clamp(0.0, 1.0);
    (width * shrink, height * shrink)
}

/// Whether an image of `pixels` decodes within `MAX_DECODED`: a pane never decodes one past it (a
/// small file can say it is 30,000 pixels wide).
pub fn decodes_within_bound((width, height): (u32, u32)) -> bool {
    let bytes = u64::from(width).checked_mul(u64::from(height)).and_then(|pixels| pixels.checked_mul(4));
    bytes.is_some_and(|bytes| bytes <= MAX_DECODED as u64)
}

/// Decodes an image: its pixels, and how many bytes they take. Slow for a large one: call it off
/// the UI thread.
pub fn decode(bytes: &[u8], format: ImageFormat, renderer: SvgRenderer) -> Option<(Arc<RenderImage>, usize)> {
    let data = gpui::Image::from_bytes(format, bytes.to_vec()).to_image_data(renderer).ok()?;
    let size = data.size(0);
    let bytes = usize::try_from(size.width.0).unwrap_or(0) * usize::try_from(size.height.0).unwrap_or(0) * 4;
    Some((data, bytes))
}

/// An image being decoded, decoded, or that could not be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decoded<T> {
    Decoding,
    Ready(T),
    Failed,
}

/// A pane's decoded images by key, bounded by `MAX_DECODED`.
pub struct Cache<T> {
    entries: HashMap<u64, (Decoded<T>, usize, u64)>,
    clock: u64,
    bytes: usize,
}

impl<T> Default for Cache<T> {
    fn default() -> Cache<T> {
        Cache { entries: HashMap::new(), clock: 0, bytes: 0 }
    }
}

impl<T: Clone> Cache<T> {
    /// What is known of an image, which counts as drawing it.
    pub fn get(&mut self, key: u64) -> Option<Decoded<T>> {
        self.clock += 1;
        let (decoded, _, used) = self.entries.get_mut(&key)?;
        *used = self.clock;
        Some(decoded.clone())
    }

    /// Whether `key` is to be decoded now: not when it is decoding or done already.
    pub fn start(&mut self, key: u64) -> bool {
        if self.entries.contains_key(&key) {
            return false;
        }
        self.clock += 1;
        self.entries.insert(key, (Decoded::Decoding, 0, self.clock));
        true
    }

    /// An image decoded (`bytes` of pixels), or not; what goes to keep within the bound, never
    /// one of `on_screen`, is given back to be freed.
    pub fn finish(&mut self, key: u64, decoded: Option<(T, usize)>, on_screen: &[u64]) -> Vec<T> {
        self.clock += 1;
        let entry = match decoded {
            Some((image, bytes)) => {
                self.bytes += bytes;
                (Decoded::Ready(image), bytes, self.clock)
            }
            None => (Decoded::Failed, 0, self.clock),
        };
        if let Some((_, bytes, _)) = self.entries.insert(key, entry) {
            self.bytes -= bytes;
        }
        let mut freed = Vec::new();
        while self.bytes > MAX_DECODED {
            let oldest = self
                .entries
                .iter()
                .filter(|(key, (decoded, _, _))| matches!(decoded, Decoded::Ready(_)) && !on_screen.contains(key))
                .min_by_key(|(_, (_, _, used))| *used)
                .map(|(key, _)| *key);
            // What is left is all on screen: over the bound only while it is.
            let Some(oldest) = oldest else { break };
            if let Some((Decoded::Ready(image), bytes, _)) = self.entries.remove(&oldest) {
                self.bytes -= bytes;
                freed.push(image);
            }
        }
        freed
    }

    /// Every decoded image, to be freed: the pane is gone.
    pub fn drain(&mut self) -> Vec<T> {
        self.bytes = 0;
        self.entries
            .drain()
            .filter_map(|(_, (decoded, _, _))| match decoded {
                Decoded::Ready(image) => Some(image),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(column: usize, placement: u32, row: u32) -> Tile {
        Tile { column, placement, row }
    }

    #[test]
    fn an_image_file_is_known_by_its_first_bytes() {
        assert_eq!(format_of(b"\x89PNG\r\n\x1a\n...."), Some(ImageFormat::Png));
        assert_eq!(format_of(b"\xff\xd8\xff\xe0..JFIF"), Some(ImageFormat::Jpeg));
        assert_eq!(format_of(b"GIF89a...."), Some(ImageFormat::Gif));
        assert_eq!(format_of(b"GIF87a...."), Some(ImageFormat::Gif));
        assert_eq!(format_of(b"RIFF\x10\0\0\0WEBPVP8 "), Some(ImageFormat::Webp));
        assert_eq!(format_of(b"RIFF\x10\0\0\0WAVEfmt "), None, "a sound");
        assert_eq!(format_of(b"\x89PN"), None, "cut short");
        assert_eq!(format_of(b"# a heading"), None);
    }

    #[test]
    fn a_pane_decodes_no_image_past_its_bound() {
        assert!(decodes_within_bound((4096, 4096)), "64 MB exactly");
        assert!(!decodes_within_bound((4097, 4096)));
        assert!(!decodes_within_bound((u32::MAX, u32::MAX)), "no overflow");
    }

    #[test]
    fn an_image_shows_at_its_size_on_this_screen_shrunk_to_fit_never_enlarged() {
        assert_eq!(fit((1440, 900), 2.0, (1000.0, 1000.0)), (720.0, 450.0), "a 2x screenshot, at half its pixels");
        assert_eq!(fit((1440, 900), 1.0, (720.0, 1000.0)), (720.0, 450.0), "too wide: shrunk, its shape kept");
        assert_eq!(fit((1000, 2000), 1.0, (800.0, 500.0)), (250.0, 500.0), "too tall");
        assert_eq!(fit((10, 10), 2.0, (800.0, 500.0)), (5.0, 5.0), "small stays small");
        assert_eq!(fit((10, 10), 1.0, (0.0, 500.0)), (0.0, 0.0), "no room");
    }

    #[test]
    fn each_placement_on_screen_starts_where_its_first_cell_seen_says() {
        let rows: Vec<(usize, Vec<Tile>)> = vec![
            (0, vec![]),
            (1, vec![tile(4, 7, 2), tile(30, 8, 0)]),
            (2, vec![tile(4, 7, 3), tile(30, 8, 1)]),
            (5, vec![tile(0, 9, 0)]),
        ];
        let found = anchors(rows.iter().map(|(line, tiles)| (*line, tiles.as_slice())));
        assert_eq!(
            found,
            [
                Anchor { placement: 7, line: -1, column: 4 },
                Anchor { placement: 8, line: 1, column: 30 },
                Anchor { placement: 9, line: 5, column: 0 },
            ],
            "7 scrolled two rows up out of view; each once"
        );
    }

    #[test]
    fn an_image_is_decoded_once_and_known_failed_when_it_cannot_be() {
        let mut cache = Cache::<&str>::default();
        assert!(cache.start(1));
        assert!(!cache.start(1), "decoding already");
        assert_eq!(cache.get(1), Some(Decoded::Decoding));
        assert!(cache.finish(1, Some(("one", 10)), &[]).is_empty());
        assert_eq!(cache.get(1), Some(Decoded::Ready("one")));
        assert!(!cache.start(1), "done already");
        assert!(cache.start(2));
        cache.finish(2, None, &[]);
        assert_eq!(cache.get(2), Some(Decoded::Failed));
        assert!(!cache.start(2), "not tried again and again");
    }

    #[test]
    fn past_its_bound_the_image_drawn_least_lately_goes_but_never_one_on_screen() {
        let mut cache = Cache::<&str>::default();
        let third = MAX_DECODED / 3 + 1;
        for (key, name) in [(1, "one"), (2, "two")] {
            cache.start(key);
            cache.finish(key, Some((name, third)), &[]);
        }
        cache.get(1);
        cache.start(3);
        assert_eq!(cache.finish(3, Some(("three", third)), &[2, 3]), ["one"], "two is on screen");
        assert_eq!(cache.get(1), None, "gone: decoded again when it comes back");
        assert_eq!(cache.get(2), Some(Decoded::Ready("two")));
        let mut freed = cache.drain();
        freed.sort();
        assert_eq!(freed, ["three", "two"]);
        assert_eq!(cache.get(3), None);
    }
}
