//! `cargo xtask check`: before a commit, formatting, clippy over the workspace (so the commit
//! builds) and the tests of what changed; `--all`, before a push, every test and a build. Which
//! tests a change asks for is decided here, from the paths alone.

use std::collections::{BTreeMap, BTreeSet};

/// A crate of the workspace: its folder under `crates/`, its package, and whether it has a library
/// (its unit tests run with `--lib`) or only binaries (`--bins`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub dir: String,
    pub name: String,
    pub lib: bool,
}

/// One `cargo test` to run: its arguments after `cargo test`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub args: Vec<String>,
}

/// What a crate's changes ask of its tests.
#[derive(Default)]
struct Wants {
    /// Its unit tests, filtered by these module paths (`task::frontmatter::`).
    modules: BTreeSet<String>,
    /// These integration test files (`ops`), or all of them.
    files: BTreeSet<String>,
    all_files: bool,
    /// Every test of the crate: a change any of them may see.
    whole: bool,
}

/// The workspace's own files: a change to one may change any crate's build.
const WORKSPACE: [&str; 3] = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"];

/// The tests the files `changed` (paths from the workspace's root) ask for: a module's own, a
/// test file itself, a crate's root or manifest the whole crate, the workspace's files every
/// test; docs and mockups none.
pub fn plan(changed: &[&str], packages: &[Package]) -> Vec<Run> {
    let words = |words: &[&str]| Run { args: words.iter().map(|word| word.to_string()).collect() };
    if changed.iter().any(|path| WORKSPACE.contains(path) || path.starts_with(".cargo/")) {
        return vec![words(&["--workspace"])];
    }
    let mut wants: BTreeMap<&str, Wants> = BTreeMap::new();
    for path in changed {
        let Some((dir, inside)) = path.strip_prefix("crates/").and_then(|rest| rest.split_once('/')) else { continue };
        let Some(package) = packages.iter().find(|package| package.dir == dir) else { continue };
        let want = wants.entry(&package.name).or_default();
        let (top, rest) = inside.split_once('/').unwrap_or((inside, ""));
        match (top, rest.strip_suffix(".rs")) {
            ("src", Some("lib" | "main")) => want.whole = true,
            ("src", Some(module)) => {
                let module = module.strip_suffix("/mod").unwrap_or(module);
                want.modules.insert(format!("{}::", module.replace('/', "::")));
            }
            ("tests", Some(file)) if !file.contains('/') => {
                want.files.insert(file.to_string());
            }
            ("tests", _) => want.all_files = true,
            // Its manifest, a build script, what it compiles in (assets, an icon).
            _ => want.whole = true,
        }
    }
    let mut runs = Vec::new();
    // Every feature on, as the app builds them (`watch`): a test file that needs one runs, and a
    // crate is built once as the app has it, not again without.
    let words = |args: &[&str]| {
        let mut run = words(&args[..2]);
        run.args.push("--all-features".to_string());
        run.args.extend(args[2..].iter().map(|arg| arg.to_string()));
        run
    };
    for (name, want) in wants {
        let lib = packages.iter().any(|package| package.name == name && package.lib);
        if want.whole {
            runs.push(words(&["-p", name]));
            continue;
        }
        if !want.modules.is_empty() {
            let mut run = words(&["-p", name, if lib { "--lib" } else { "--bins" }, "--"]);
            run.args.extend(want.modules);
            runs.push(run);
        }
        if want.all_files {
            runs.push(words(&["-p", name, "--tests"]));
        } else if !want.files.is_empty() {
            let mut run = words(&["-p", name]);
            run.args.extend(want.files.into_iter().flat_map(|file| ["--test".to_string(), file]));
            runs.push(run);
        }
    }
    runs
}

/// The paths `git status --porcelain -z --untracked-files=all` says changed: staged, not, or new;
/// a renamed file by its new path.
pub fn changed(status: &str) -> Vec<String> {
    let mut entries = status.split('\0').filter(|entry| entry.len() > 3);
    let mut paths = Vec::new();
    while let Some(entry) = entries.next() {
        let (state, path) = entry.split_at(3);
        paths.push(path.to_string());
        // A rename or a copy: the path it came from follows, its own entry.
        if state.starts_with(['R', 'C']) {
            entries.next();
        }
    }
    paths
}

/// What a branch changed since it left a ref (`git diff --name-only -z <ref>...HEAD`), then what
/// is not committed (`changed`), each path once: a branch signed off is all committed, so its
/// status alone says nothing changed.
pub fn changed_since(diff: &str, status: &str) -> Vec<String> {
    let mut paths: Vec<String> = diff.split('\0').filter(|path| !path.is_empty()).map(String::from).collect();
    for path in changed(status) {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packages() -> Vec<Package> {
        let package = |dir: &str, name: &str, lib: bool| Package { dir: dir.into(), name: name.into(), lib };
        vec![package("app", "atelier-app", false), package("core", "atelier-core", true)]
    }

    fn runs(changed: &[&str]) -> Vec<String> {
        plan(changed, &packages()).into_iter().map(|run| run.args.join(" ")).collect()
    }

    #[test]
    fn since_a_branch_left_main_what_it_changed_and_what_is_not_committed_each_once() {
        // `git diff --name-only -z main...HEAD`, then `git status --porcelain -z`.
        let diff = "crates/core/src/ops.rs\0decisions.md\0crates/app/src/window.rs\0";
        let status = " M crates/core/src/ops.rs\0?? crates/core/tests/new.rs\0";
        assert_eq!(
            changed_since(diff, status),
            ["crates/core/src/ops.rs", "decisions.md", "crates/app/src/window.rs", "crates/core/tests/new.rs"]
        );
        assert_eq!(changed_since("", ""), Vec::<String>::new(), "nothing since: nothing to test");
    }

    #[test]
    fn git_s_status_says_what_changed_a_rename_by_its_new_name() {
        let status = " M crates/app/src/board.rs\0M  decisions.md\0R  crates/app/src/installed.rs\0crates/app/src/tab_menu.rs\0?? docs/My notes.md\0 D crates/core/src/gone.rs\0";
        assert_eq!(
            changed(status),
            [
                "crates/app/src/board.rs",
                "decisions.md",
                "crates/app/src/installed.rs",
                "docs/My notes.md",
                "crates/core/src/gone.rs"
            ]
        );
        assert!(changed("").is_empty());
    }

    #[test]
    fn a_module_changed_runs_its_tests_and_a_crate_s_modules_run_together() {
        assert_eq!(runs(&["crates/app/src/space_view.rs"]), ["-p atelier-app --all-features --bins -- space_view::"]);
        assert_eq!(
            runs(&["crates/core/src/vault.rs", "crates/core/src/task/frontmatter.rs", "crates/core/src/task/mod.rs"]),
            ["-p atelier-core --all-features --lib -- task:: task::frontmatter:: vault::"],
            "one run a crate, its filters in order, once each"
        );
        assert_eq!(
            runs(&["crates/core/src/goto.rs", "crates/app/src/palette.rs"]),
            ["-p atelier-app --all-features --bins -- palette::", "-p atelier-core --all-features --lib -- goto::"]
        );
    }

    #[test]
    fn a_test_file_runs_itself_and_a_crate_s_root_runs_the_crate() {
        assert_eq!(runs(&["crates/core/tests/ops.rs"]), ["-p atelier-core --all-features --test ops"]);
        assert_eq!(
            runs(&["crates/core/tests/common/mod.rs"]),
            ["-p atelier-core --all-features --tests"],
            "shared by every test file"
        );
        assert_eq!(
            runs(&["crates/app/src/main.rs", "crates/app/src/board.rs"]),
            ["-p atelier-app --all-features"],
            "the whole crate"
        );
        assert_eq!(runs(&["crates/app/Cargo.toml"]), ["-p atelier-app --all-features"]);
        assert_eq!(
            runs(&["crates/app/assets/icons/edit.svg"]),
            ["-p atelier-app --all-features"],
            "what the crate compiles in"
        );
    }

    #[test]
    fn the_workspace_s_own_files_run_everything_and_docs_nothing() {
        for root in ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml"] {
            assert_eq!(runs(&[root]), ["--workspace"], "{root}");
        }
        assert!(
            runs(&["decisions.md", "mockups/atelier-board.html", "screenshots/x.png", "docs/plans/a.md"]).is_empty()
        );
        assert!(runs(&["crates/unknown/src/a.rs"]).is_empty(), "no such crate: nothing to test");
    }
}
