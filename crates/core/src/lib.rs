//! Everything in Atelier that is not UI: boards, tasks, frontmatter, git, logs and the socket
//! protocol. `cli`, `mcp` and `app` are thin layers over this crate.

pub mod board;
pub mod fs;
pub mod task;
pub mod vault;

mod text;
mod yaml;

pub use yaml::ParseError;
