//! What a test run's tool said of it, in a few words (`41 passed`, `40 passed, 1 failed`), read
//! from the end of its output as the run ends (decisions.md §8, as David agreed for sign-off,
//! `docs/plans/sign-off.md` question 1). Only the counts are kept: never the output itself.

/// The most of a run's output looked at: its end, where tools put their summary.
pub const MAX_LOOKED_AT: usize = 64 * 1024;

/// The most lines of a pane read for a run's counts as it ends.
pub const MAX_LINES_READ: usize = 2_000;

/// Whether a command may be a test run whose tool says its counts: its words name a test runner.
/// What is read for them (a pane's last lines) is only read for such a command.
pub fn might_say(command: &str) -> bool {
    const RUNNERS: [&str; 6] = ["test", "tests", "pytest", "jest", "vitest", "nextest"];
    command.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| RUNNERS.contains(&word))
}

/// The counts a known tool's summary gives in `output` (cargo test, cargo nextest, pytest, jest,
/// vitest), or `None` when no tool said.
pub fn summary(output: &str) -> Option<String> {
    let start = output.len().saturating_sub(MAX_LOOKED_AT);
    let start = (start..=output.len()).find(|at| output.is_char_boundary(*at)).unwrap_or(output.len());
    let end = &output[start..];
    // cargo test prints a line per test binary: they add up.
    let cargo: Vec<(u64, u64)> =
        end.lines().filter_map(|line| line.trim().strip_prefix("test result:")).filter_map(counts).collect();
    if !cargo.is_empty() {
        let (passed, failed) = cargo.iter().fold((0, 0), |(p, f), (passed, failed)| (p + passed, f + failed));
        return Some(said(passed, failed));
    }
    // The others print one, last: nextest's `41 tests run: ...`, pytest's `=== ... in 1.2s ===`,
    // jest's `Tests: ...`, vitest's `Tests  ... (41)`.
    end.lines().rev().find_map(|line| {
        let line = line.trim();
        let counted = if let Some((_, run)) = line.split_once("tests run:") {
            run
        } else if line.starts_with('=') && line.ends_with('=') {
            line.trim_matches(|c| c == '=' || c == ' ').rsplit_once(" in ")?.0
        } else if let Some(tests) = line.strip_prefix("Tests:") {
            tests
        } else {
            line.strip_prefix("Tests ")?
        };
        counts(counted).map(|(passed, failed)| said(passed, failed))
    })
}

/// The passed and failed counts in a tool's summary (`40 passed; 1 failed; 2 ignored`), if it has
/// any.
fn counts(text: &str) -> Option<(u64, u64)> {
    let (mut passed, mut failed, mut found) = (0, 0, false);
    for part in text.split([',', ';', '|', '(']) {
        // A part ends `<number> <word>` (cargo's first is `ok. 12 passed`).
        let mut words = part.split_whitespace().rev();
        let (Some(word), Some(number)) = (words.next(), words.next()) else { continue };
        let Ok(number) = number.parse::<u64>() else { continue };
        match word {
            "passed" => passed += number,
            "failed" => failed += number,
            _ => continue,
        }
        found = true;
    }
    found.then_some((passed, failed))
}

/// The counts as a line of `## Commands` says them: `41 passed`, `40 passed, 1 failed`.
fn said(passed: u64, failed: u64) -> String {
    match failed {
        0 => format!("{passed} passed"),
        _ => format!("{passed} passed, {failed} failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_test_s_binaries_are_added_up() {
        let output = "running 12 tests\n............\ntest result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.21s\n\n     Running tests/socket.rs\n\nrunning 29 tests\ntest result: ok. 29 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 1.02s\n";
        assert_eq!(summary(output).as_deref(), Some("41 passed"));
        let failed =
            "test result: FAILED. 40 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 6.2s\n";
        assert_eq!(summary(failed).as_deref(), Some("40 passed, 1 failed"));
    }

    #[test]
    fn nextest_pytest_jest_and_vitest_say_theirs() {
        let nextest = "────────────\n     Summary [   4.012s] 41 tests run: 40 passed, 1 failed, 0 skipped\n";
        assert_eq!(summary(nextest).as_deref(), Some("40 passed, 1 failed"));
        let pytest = "tests/test_a.py ....F\n========= 1 failed, 40 passed, 2 skipped in 1.23s =========\n";
        assert_eq!(summary(pytest).as_deref(), Some("40 passed, 1 failed"));
        assert_eq!(summary("============ 41 passed in 0.50s ============\n").as_deref(), Some("41 passed"));
        let jest = "Test Suites: 3 passed, 3 total\nTests:       1 failed, 40 passed, 41 total\nSnapshots:   0 total\n";
        assert_eq!(summary(jest).as_deref(), Some("40 passed, 1 failed"));
        let vitest = " Test Files  3 passed (3)\n      Tests  40 passed | 1 failed (41)\n   Start at  10:12:03\n";
        assert_eq!(summary(vitest).as_deref(), Some("40 passed, 1 failed"));
    }

    #[test]
    fn a_test_run_is_told_by_its_words() {
        for run in [
            "cargo test",
            "cargo nextest run",
            "pytest -x",
            "npx jest",
            "pnpm vitest run",
            "go test ./...",
            "npm run test:unit",
        ] {
            assert!(might_say(run), "{run}");
        }
        for not in ["ls", "cargo build", "git commit -m tested", "attest"] {
            assert!(!might_say(not), "{not}");
        }
    }

    #[test]
    fn output_with_no_summary_says_nothing() {
        assert_eq!(summary("Compiling atelier v0.1.0\n    Finished dev in 3.1s\n"), None);
        assert_eq!(summary(""), None);
        // A line that merely mentions passing is not a tool's summary.
        assert_eq!(summary("all 3 checks passed\n"), None);
    }

    #[test]
    fn only_the_end_is_looked_at() {
        let early = "test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n";
        let output = format!("{early}{}", "x".repeat(MAX_LOOKED_AT + 10));
        assert_eq!(summary(&output), None);
    }
}
