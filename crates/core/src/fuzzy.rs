//! Matching what you type against names (⌘P, ⇧⌘P; `docs/plans/go-to-and-commands.md`): the letters
//! in order, any case; consecutive letters, letters starting a word and a prefix score higher, so
//! `dtbc` finds "Drag tasks between columns" and `spr` ranks "Split pane right" first.

/// How well `query` matches `text`, higher better; `None` when its letters are not all in `text`,
/// in order. Nothing typed matches everything equally.
pub fn score(query: &str, text: &str) -> Option<i32> {
    Query::new(query).score(text)
}

/// What you typed, made ready once to score many names (a keystroke over every task).
pub struct Query {
    letters: Vec<char>,
    /// Room the scoring reuses from one name to the next, not allocated for each.
    scratch: std::cell::RefCell<Scratch>,
}

#[derive(Default)]
struct Scratch {
    text: Vec<char>,
    lowered: Vec<char>,
    /// What a letter matched there is worth, run or not: its word start and prefix, once a name.
    worth: Vec<i32>,
    best: Vec<Option<i32>>,
    next: Vec<Option<i32>>,
}

impl Query {
    pub fn new(typed: &str) -> Query {
        Query { letters: typed.chars().map(lower).collect(), scratch: Default::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.letters.is_empty()
    }

    /// How well it matches `text` (see `score`). A name its letters are not in, in order, is turned
    /// down in one pass with nothing allocated: most names, for most of what is typed.
    pub fn score(&self, text: &str) -> Option<i32> {
        let query = &self.letters;
        if query.is_empty() {
            return Some(0);
        }
        let mut wanted = query.iter().peekable();
        for c in text.chars().map(lower) {
            if wanted.peek() == Some(&&c) {
                wanted.next();
            }
        }
        if wanted.peek().is_some() {
            return None;
        }
        let mut scratch = self.scratch.borrow_mut();
        let Scratch { text: chars, lowered, worth: worths, best, next } = &mut *scratch;
        chars.clear();
        chars.extend(text.chars());
        lowered.clear();
        lowered.extend(chars.iter().copied().map(lower));
        let text = &*chars;
        worths.clear();
        worths.extend((0..text.len()).map(|at| {
            let starts_word = at == 0
                || matches!(text[at - 1], ' ' | '-' | '_' | '.' | '/' | ':')
                || (text[at - 1].is_lowercase() && text[at].is_uppercase());
            1 + if starts_word { WORD } else { 0 } + if at == 0 { PREFIX } else { 0 }
        }));
        // What a letter matched at `at` is worth, `run` when the previous one matched just before.
        let worth = |at: usize, run: bool| worths[at] + if run { RUN } else { 0 };
        // `best[at]`: the best score with the letters so far, the last one matched at `at`. Each
        // letter looks back at the best before (any earlier match) and just before (a run): linear
        // in the text for each letter typed, two rows kept and swapped.
        best.clear();
        best.extend(lowered.iter().enumerate().map(|(at, c)| (*c == query[0]).then(|| worth(at, false))));
        next.clear();
        next.resize(lowered.len(), None);
        for letter in &query[1..] {
            next.fill(None);
            let mut before: Option<i32> = None;
            // Nothing can match before the previous letter first did.
            let first = best.iter().position(Option::is_some)?;
            for at in first + 1..lowered.len() {
                // The best match of the previous letter at least two places back.
                if at >= 2 {
                    before = before.max(best[at - 2]);
                }
                if lowered[at] != *letter {
                    continue;
                }
                let gap = before.map(|score| score + worth(at, false));
                let run = best[at - 1].map(|score| score + worth(at, true));
                next[at] = gap.max(run);
            }
            std::mem::swap(best, next);
        }
        best.iter().copied().flatten().max()
    }
}

/// A letter as matched: its lower case (its first, for the few that lower to several).
fn lower(c: char) -> char {
    // Most names are ASCII: lowered without Unicode's tables.
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

/// A letter starting a word (after a space, `-`, `_`, `.`, `/`, `:`, or a capital in camelCase).
const WORD: i32 = 8;
/// The first letter of the text.
const PREFIX: i32 = 4;
/// A letter just after the one before it.
const RUN: i32 = 5;

/// `items` that match `query`, best first; equal scores keep their order.
pub fn rank<'a, T>(query: &str, items: impl IntoIterator<Item = &'a T>, text: impl Fn(&T) -> &str) -> Vec<&'a T>
where
    T: 'a,
{
    let query = Query::new(query);
    let mut scored: Vec<(i32, usize, &T)> = items
        .into_iter()
        .enumerate()
        .filter_map(|(at, item)| query.score(text(item)).map(|score| (score, at, item)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_letters_in_order_any_case_match() {
        assert_eq!(score("", "anything"), Some(0), "nothing typed: everything");
        assert!(score("drag", "Drag tasks between columns").is_some());
        assert!(score("DRAG", "drag tasks").is_some(), "any case");
        assert!(score("dtbc", "Drag tasks between columns").is_some());
        assert_eq!(score("gard", "Drag tasks"), None, "out of order");
        assert_eq!(score("dragz", "Drag tasks"), None, "a letter missing");
        assert!(score("é", "Café").is_some(), "past ASCII");
    }

    #[test]
    fn a_prefix_a_word_start_and_a_run_score_higher() {
        let better = |query: &str, a: &str, b: &str| score(query, a).unwrap() > score(query, b).unwrap();
        assert!(better("pane", "pane-layout", "Split pane right"), "a prefix over a later word");
        assert!(better("pane", "Split pane right", "spanner"), "a word's start over its middle");
        assert!(better("spl", "Split pane", "sap pole"), "a run over scattered letters");
        assert!(better("spr", "Split pane right", "Sync pressure"), "word starts over a run inside words");
        assert!(better("dtbc", "Drag tasks between columns", "odd tab club"), "every letter a word's start");
    }

    #[test]
    fn ranking_keeps_the_best_first_and_drops_what_does_not_match() {
        let names = ["Split pane down", "Close tab", "Split pane right", "Sync now"];
        let ranked = rank("spr", &names, |name| name);
        assert_eq!(ranked, [&"Split pane right"]);
        let all = rank("", &names, |name| name);
        assert_eq!(all, names.iter().collect::<Vec<_>>(), "nothing typed: as given");
    }
}
