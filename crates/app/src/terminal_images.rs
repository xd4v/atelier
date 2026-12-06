//! Images in a pane as its view draws them (`docs/plans/terminal-images.md`): where each placement
//! on screen starts, read from its placeholder cells, and the decoded images, kept within a bound.

use std::collections::HashMap;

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
