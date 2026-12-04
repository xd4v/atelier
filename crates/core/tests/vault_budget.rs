//! The vault load budget (docs/plans/execution-plan.md): 10,000 tasks load in under 200 ms with a
//! warm file cache. Run in an optimized build, where the number means something:
//!
//! `cargo test --release -p atelier-core --test vault_budget -- --ignored --nocapture`
//!
//! CI runners are slower and noisier than a developer's Mac, so CI sets `ATELIER_BUDGET_FACTOR=2`:
//! it still catches a real regression without failing on noise.

mod common;

use std::time::{Duration, Instant};

use atelier_core::vault::Vault;
use common::TempDir;

const BOARDS: usize = 20;
const TASKS_PER_BOARD: usize = 500;
const BUDGET: Duration = Duration::from_millis(200);

/// A task file of a realistic size and shape: about 1 KB.
fn task(n: usize) -> String {
    format!(
        "---\nstatus: {status}          # columns are per board\ntags: [backend, ui, n{n}]\nassignee: david\nrepos: [github.com/org/api, github.com/org/web]\nbranch: task/t{n}\ncreated: 2026-12-01\n---\n\n# Task number {n}: make the thing work\n\n## Spec\nRequirements and acceptance criteria for task {n}. The board shows it, the agent works it,\nand the human signs off. Some longer prose so the file has a realistic body to scan.\n\n```rust\n## not a heading\nfn main() {{}}\n```\n\n## Work log\nSummary written by an agent at sign-off.\n\n## Decisions\n- 2026-12-01: chose X over Y because it is simpler\n- 2026-12-02: kept Z\n\n## Commands\n- `cargo test` · ok · 41 passed\n- `cargo clippy` · ok\n",
        status = ["todo", "in-progress", "review", "done"][n % 4],
    )
}

#[test]
#[ignore = "a benchmark: run with --release, see the module docs"]
fn ten_thousand_tasks_load_within_budget() {
    let dir = TempDir::new();
    for board in 0..BOARDS {
        dir.file(&format!("boards/board-{board}/board.yml"), "columns: [todo, in-progress, review, done]\n");
        for t in 0..TASKS_PER_BOARD {
            let n = board * TASKS_PER_BOARD + t;
            dir.file(&format!("boards/board-{board}/task-{n}.md"), &task(n));
        }
    }

    let vault = Vault::load(&dir.0).unwrap(); // warms the file cache
    assert_eq!(vault.boards().map(|b| b.tasks().count()).sum::<usize>(), BOARDS * TASKS_PER_BOARD);
    assert!(vault.problems().is_empty(), "{:?}", vault.problems().first());

    let mut runs: Vec<Duration> = (0..5)
        .map(|_| {
            let start = Instant::now();
            let vault = Vault::load(&dir.0).unwrap();
            let elapsed = start.elapsed();
            assert_eq!(vault.boards().count(), BOARDS);
            elapsed
        })
        .collect();
    runs.sort();
    let median = runs[runs.len() / 2];
    println!("10,000 tasks: median {median:?} over {} warm loads (budget {BUDGET:?})", runs.len());
    if cfg!(debug_assertions) {
        println!("debug build: not checking the budget, run with --release");
    } else {
        let factor: f64 = std::env::var("ATELIER_BUDGET_FACTOR").ok().and_then(|f| f.parse().ok()).unwrap_or(1.0);
        let limit = BUDGET.mul_f64(factor);
        assert!(median < limit, "median {median:?} is over {limit:?} ({factor}x the {BUDGET:?} budget)");
    }
}

/// Search (⇧⌘F) over the same vault: reading every task as the panel opens, then each keystroke.
/// Both run off the UI thread; a keystroke's search is what you wait on as you type.
#[test]
#[ignore = "a benchmark: run with --release, see the module docs"]
fn ten_thousand_tasks_search_within_budget() {
    use atelier_core::search::{cards, read, search};
    const READ_BUDGET: Duration = Duration::from_millis(200);
    const SEARCH_BUDGET: Duration = Duration::from_millis(30);
    const CARDS_BUDGET: Duration = Duration::from_millis(4);
    let dir = TempDir::new();
    for board in 0..BOARDS {
        dir.file(&format!("boards/board-{board}/board.yml"), "columns: [todo, in-progress, review, done]\n");
        for t in 0..TASKS_PER_BOARD {
            let n = board * TASKS_PER_BOARD + t;
            dir.file(&format!("boards/board-{board}/task-{n}.md"), &task(n));
        }
    }
    let vault = Vault::load(&dir.0).unwrap();
    let cards = cards(&vault);
    let docs = read(&dir.0, &cards); // warms the file cache
    let median = |mut runs: Vec<Duration>| {
        runs.sort();
        runs[runs.len() / 2]
    };
    let reading = median(
        (0..5)
            .map(|_| {
                let start = Instant::now();
                assert_eq!(read(&dir.0, &cards).len(), BOARDS * TASKS_PER_BOARD);
                start.elapsed()
            })
            .collect(),
    );
    // A letter matching every task, a word in each, one task's own words, and nothing.
    let mut slowest = Duration::ZERO;
    for query in ["e", "simpler", "task number 9999:", "zzzz"] {
        let took = median(
            (0..5)
                .map(|_| {
                    let start = Instant::now();
                    std::hint::black_box(search(&docs, query));
                    start.elapsed()
                })
                .collect(),
        );
        println!("search {query:?}: median {took:?}");
        slowest = slowest.max(took);
    }
    // Taken on the UI thread as the panel opens: under a frame.
    let carding = median(
        (0..5)
            .map(|_| {
                let start = Instant::now();
                std::hint::black_box(atelier_core::search::cards(&vault));
                start.elapsed()
            })
            .collect(),
    );
    println!("10,000 tasks' cards: median {carding:?}");
    println!("10,000 tasks read for search: median {reading:?} (budget {READ_BUDGET:?})");
    if !cfg!(debug_assertions) {
        let factor: f64 = std::env::var("ATELIER_BUDGET_FACTOR").ok().and_then(|f| f.parse().ok()).unwrap_or(1.0);
        assert!(reading < READ_BUDGET.mul_f64(factor), "reading {reading:?}");
        assert!(slowest < SEARCH_BUDGET.mul_f64(factor), "a search {slowest:?}");
        assert!(carding < CARDS_BUDGET.mul_f64(factor), "the cards, on the UI thread: {carding:?}");
    }
}
