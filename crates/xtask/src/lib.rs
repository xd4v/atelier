//! Atelier's own build tasks, run as `cargo xtask <task>`. No dependencies: what they do is
//! small, and ours.

pub mod bundle;
pub mod check;
// The app's own rule, built here as a file of this crate: no dependency for one function.
#[path = "../../core/src/limits.rs"]
pub mod limits;
