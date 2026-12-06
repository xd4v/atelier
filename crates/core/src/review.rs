//! What the diff pane does for review (`mockups/atelier-review.html`, revamp item 5): the files
//! it folds (tests, lockfiles, generated files), and what a note sent from it says first. Pure.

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
/// `generated` says git marks it so (`linguist-generated` in `.gitattributes`). Settings › Boards
/// says which of the two fold (`settings::Boards::folds`).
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

/// What a note sent from the diff says first: the file and the lines selected, as their numbers
/// read (`src/space/layout.rs:44–45`, one line `:44`).
pub fn reference(path: &str, numbers: &[u32]) -> String {
    match (numbers.iter().min(), numbers.iter().max()) {
        (Some(first), Some(last)) if first == last => format!("{path}:{first}"),
        (Some(first), Some(last)) => format!("{path}:{first}\u{2013}{last}"),
        _ => path.to_string(),
    }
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
    fn a_note_names_the_file_and_the_lines_selected() {
        assert_eq!(reference("src/space/layout.rs", &[44, 45]), "src/space/layout.rs:44\u{2013}45");
        assert_eq!(reference("src/space/layout.rs", &[45, 44, 44]), "src/space/layout.rs:44\u{2013}45", "as numbered");
        assert_eq!(reference("a.rs", &[7, 7]), "a.rs:7", "a removed line beside its replacement");
        assert_eq!(reference("a.rs", &[]), "a.rs");
    }

    #[test]
    fn git_says_which_files_are_generated() {
        let said = "src/schema.rs: linguist-generated: true\nsrc/a.rs: linguist-generated: unspecified\nsrc/b.rs: linguist-generated: set\nsrc/c.rs: linguist-generated: false\n";
        assert_eq!(generated_paths(said), ["src/schema.rs", "src/b.rs"]);
    }
}
