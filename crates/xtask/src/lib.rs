//! oyez's own build tasks, run as `cargo xtask <task>`. Nothing from outside: what they do is
//! small, and ours (`oyez-core` is ours too, and itself takes nothing).

pub mod bundle;
pub mod check;
// The app's own rule, built here as a file of this crate: no dependency for one function.
#[path = "../../core/src/limits.rs"]
pub mod limits;
pub mod mockups;
pub mod shot;
