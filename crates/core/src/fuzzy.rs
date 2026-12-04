//! Matching what you type against names (⌘P, ⇧⌘P; `docs/plans/go-to-and-commands.md`): the letters
//! in order, any case; consecutive letters, letters starting a word and a prefix score higher, so
//! `dtbc` finds "Drag tasks between columns" and `spr` ranks "Split pane right" first.

/// How well `query` matches `text`, higher better; `None` when its letters are not all in `text`,
/// in order. Nothing typed matches everything equally.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let query: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let text: Vec<char> = text.chars().collect();
    let lower: Vec<char> = text.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    if query.is_empty() {
        return Some(0);
    }
    // What a letter matched at `at` is worth, `run` when the previous one matched just before it.
    let worth = |at: usize, run: bool| {
        let starts_word = at == 0
            || matches!(text[at - 1], ' ' | '-' | '_' | '.' | '/' | ':')
            || (text[at - 1].is_lowercase() && text[at].is_uppercase());
        1 + if starts_word { WORD } else { 0 } + if at == 0 { PREFIX } else { 0 } + if run { RUN } else { 0 }
    };
    // `best[at]`: the best score with the letters so far, the last one matched at `at`. Each
    // letter looks back at the best before (any earlier match) and just before (a run): linear
    // in the text for each letter typed.
    let mut best: Vec<Option<i32>> =
        lower.iter().enumerate().map(|(at, c)| (*c == query[0]).then(|| worth(at, false))).collect();
    for letter in &query[1..] {
        let mut next = vec![None; lower.len()];
        let mut before: Option<i32> = None;
        for at in 1..lower.len() {
            // The best match of the previous letter at least two places back.
            if at >= 2 {
                before = before.max(best[at - 2]);
            }
            if lower[at] != *letter {
                continue;
            }
            let gap = before.map(|score| score + worth(at, false));
            let run = best[at - 1].map(|score| score + worth(at, true));
            next[at] = gap.max(run);
        }
        best = next;
    }
    best.into_iter().flatten().max()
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
    let mut scored: Vec<(i32, usize, &T)> = items
        .into_iter()
        .enumerate()
        .filter_map(|(at, item)| score(query, text(item)).map(|score| (score, at, item)))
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
