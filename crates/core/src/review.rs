//! What the diff pane does for review (`mockups/atelier-review.html`, revamp item 5): the files
//! it folds (tests, lockfiles, generated files) and the order it shows them in, the agent's
//! "Read in this order" list from `## Implementation`. Pure.

/// Lockfiles: written by tools, folded as generated.
const LOCKFILES: [&str; 8] = [
    "Cargo.lock",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "go.sum",
    "Gemfile.lock",
    "poetry.lock",
    "flake.lock",
];

/// Why a file is folded at first: `tests`, or `generated` (lockfiles too); `None` for the rest.
/// `generated` says git marks it so (`linguist-generated` in `.gitattributes`). Until Settings ›
/// Boards can say otherwise (revamp item 12), these are the rules.
pub fn fold_reason(path: &str, generated: bool) -> Option<&'static str> {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    let in_folder = |wanted: &[&str]| folders.split('/').any(|folder| wanted.contains(&folder));
    let a_test = in_folder(&["tests", "__tests__"])
        || ["_test.", ".test.", "_spec."].iter().any(|mark| name.contains(mark))
        || (name.starts_with("test_") && name.ends_with(".py"));
    if a_test {
        return Some("tests");
    }
    let made = generated || LOCKFILES.contains(&name) || name.ends_with(".min.js") || in_folder(&["dist"]);
    made.then_some("generated")
}

/// Whether `line` heads the reading list (`Read in this order:`, as a line or a heading).
pub fn heads_reading_list(line: &str) -> bool {
    line.to_lowercase().contains("read in this order")
}

/// The files `## Implementation`'s "Read in this order" list names, in its order: each item's
/// path, in backticks or its first word.
pub fn reading_order(implementation: &str) -> Vec<String> {
    let mut lines = implementation.lines();
    if !lines.any(heads_reading_list) {
        return Vec::new();
    }
    let mut listed = Vec::new();
    for line in lines {
        let line = line.trim();
        match list_item(line) {
            Some(item) => listed.extend(path_of(item)),
            None if line.is_empty() && listed.is_empty() => continue,
            None => break,
        }
    }
    listed
}

/// A list item's text, its marker (`-`, `*`, `+`, `1.`, `1)`) dropped.
fn list_item(line: &str) -> Option<&str> {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|marker| line.strip_prefix(marker)) {
        return Some(rest);
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = line[digits..].strip_prefix(". ").or_else(|| line[digits..].strip_prefix(") "));
    rest.filter(|_| digits > 0)
}

/// The path an item names: the first thing in backticks, else its first word.
fn path_of(item: &str) -> Option<String> {
    let item = item.trim_start();
    let path = match item.strip_prefix('`') {
        Some(rest) => rest.split('`').next()?,
        None => item.split_whitespace().next()?.trim_end_matches([',', ';', ':', '.']),
    };
    (!path.is_empty()).then(|| path.to_string())
}

/// `shown` (the paths files are shown by) put in the order `listed` names them, those it does not
/// name after, as they were: each file's index in `shown`, and its place in the list. A file named
/// without its repo's name in front still matches.
pub fn order(shown: &[&str], listed: &[String]) -> Vec<(usize, Option<usize>)> {
    let names = |shown: &str, listed: &str| shown == listed || shown.ends_with(&format!("/{listed}"));
    let mut ordered: Vec<(usize, Option<usize>)> = Vec::new();
    for listed in listed {
        let found = (0..shown.len()).find(|&at| names(shown[at], listed) && !ordered.iter().any(|(had, _)| *had == at));
        if let Some(at) = found {
            ordered.push((at, Some(ordered.len())));
        }
    }
    let rest: Vec<usize> = (0..shown.len()).filter(|at| !ordered.iter().any(|(had, _)| had == at)).collect();
    ordered.extend(rest.into_iter().map(|at| (at, None)));
    ordered
}

/// What a note sent from the diff says first: the file and the lines selected, as their numbers
/// read (`src/space/layout.rs:44–45`, one line `:44`).
pub fn reference(path: &str, numbers: &[u32]) -> String {
    match (numbers.iter().min(), numbers.iter().max()) {
        (Some(first), Some(last)) if first == last => format!("{path}:{first}"),
        (Some(first), Some(last)) => format!("{path}:{first}\u{2013}{last}"),
        _ => path.to_string(),
    }
}

/// What a card in review says the agent did: the first sentence of `## Implementation`'s first
/// paragraph (its lines joined), never the template's hint nor the reading list.
pub fn first_sentence(implementation: &str) -> Option<String> {
    let mut lines =
        implementation.lines().map(str::trim).skip_while(|line| line.is_empty() || crate::task::lone_comment(line));
    let first = lines.next()?;
    let opens_a_list = list_item(first).is_some() || first.starts_with('#');
    if opens_a_list || heads_reading_list(first) {
        return None;
    }
    let paragraph: Vec<&str> =
        std::iter::once(first).chain(lines.take_while(|line| !line.is_empty() && list_item(line).is_none())).collect();
    let paragraph = paragraph.join(" ");
    let end = paragraph
        .match_indices(['.', '!', '?'])
        .map(|(at, _)| at + 1)
        .find(|&end| paragraph[end..].starts_with(' ') || end == paragraph.len());
    Some(end.map_or(paragraph.clone(), |end| paragraph[..end].to_string()))
}

/// The paths `git check-attr linguist-generated -- …` says are generated.
pub fn generated_paths(check_attr: &str) -> Vec<String> {
    check_attr
        .lines()
        .filter_map(|line| line.rsplit_once(": linguist-generated: "))
        .filter(|(_, value)| matches!(value.trim(), "true" | "set"))
        .map(|(path, _)| path.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_lockfiles_and_generated_files_are_folded_saying_why() {
        for path in [
            "tests/space_layout.rs",
            "crates/app/tests/a.rs",
            "src/drag_test.go",
            "web/app.test.ts",
            "lib/x_spec.rb",
            "py/test_drag.py",
        ] {
            assert_eq!(fold_reason(path, false), Some("tests"), "{path}");
        }
        for path in [
            "Cargo.lock",
            "web/package-lock.json",
            "yarn.lock",
            "pnpm-lock.yaml",
            "go.sum",
            "Gemfile.lock",
            "poetry.lock",
            "flake.lock",
            "web/app.min.js",
            "dist/app.js",
        ] {
            assert_eq!(fold_reason(path, false), Some("generated"), "{path}");
        }
        assert_eq!(fold_reason("src/schema.rs", true), Some("generated"), "as git says");
        for path in ["src/space/layout.rs", "src/testing.rs", "contest/a.rs", "README.md", "latest.json"] {
            assert_eq!(fold_reason(path, false), None, "{path}");
        }
    }

    #[test]
    fn the_reading_order_is_the_list_after_read_in_this_order() {
        let implementation = "Pane layout saves on every change.\n\nRead in this order:\n1. `src/space/layout.rs`: the pane tree\n2. `src/space/serialize.rs` - json in and out\n3. src/app/window.rs, restore on open\n\nSome more.\n- `not/listed.rs`\n";
        assert_eq!(
            reading_order(implementation),
            ["src/space/layout.rs", "src/space/serialize.rs", "src/app/window.rs"]
        );
        let bulleted = "## read in this order\n- a.rs\n* b.rs\n";
        assert_eq!(reading_order(bulleted), ["a.rs", "b.rs"], "any case, any list");
        assert!(reading_order("No list here.\n- a.rs\n").is_empty());
    }

    #[test]
    fn files_the_list_names_come_first_in_its_order_the_rest_after() {
        let shown = ["Cargo.lock", "src/app/window.rs", "api/src/space/layout.rs", "tests/a.rs"];
        let listed = ["src/space/layout.rs".to_string(), "src/app/window.rs".to_string(), "gone.rs".to_string()];
        assert_eq!(
            order(&shown, &listed),
            [(2, Some(0)), (1, Some(1)), (0, None), (3, None)],
            "a repo's name in front still matches"
        );
        assert_eq!(order(&shown, &[]), [(0, None), (1, None), (2, None), (3, None)]);
    }

    #[test]
    fn a_note_names_the_file_and_the_lines_selected() {
        assert_eq!(reference("src/space/layout.rs", &[44, 45]), "src/space/layout.rs:44\u{2013}45");
        assert_eq!(reference("src/space/layout.rs", &[45, 44, 44]), "src/space/layout.rs:44\u{2013}45", "as numbered");
        assert_eq!(reference("a.rs", &[7, 7]), "a.rs:7", "a removed line beside its replacement");
        assert_eq!(reference("a.rs", &[]), "a.rs");
    }

    #[test]
    fn a_card_s_summary_is_the_first_sentence_of_what_the_agent_wrote() {
        let wrote = "Pane layout saves to .atelier/spaces on every change\nand comes back when the task reopens. Splits are kept.\n";
        assert_eq!(
            first_sentence(wrote).as_deref(),
            Some("Pane layout saves to .atelier/spaces on every change and comes back when the task reopens.")
        );
        assert_eq!(first_sentence("<!-- the agent rewrites this when it stops -->\n"), None, "the hint is not it");
        assert_eq!(
            first_sentence("\n<!-- note -->\nDone, without a stop\n\nNext.\n").as_deref(),
            Some("Done, without a stop")
        );
        assert_eq!(first_sentence("Read in this order:\n1. `a.rs`\n").as_deref(), None, "a list is not a summary");
        assert_eq!(first_sentence("").as_deref(), None);
    }

    #[test]
    fn git_says_which_files_are_generated() {
        let said = "src/schema.rs: linguist-generated: true\nsrc/a.rs: linguist-generated: unspecified\nsrc/b.rs: linguist-generated: set\nsrc/c.rs: linguist-generated: false\n";
        assert_eq!(generated_paths(said), ["src/schema.rs", "src/b.rs"]);
    }
}
