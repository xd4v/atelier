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
