//! Everything in Atelier that is not UI: boards, tasks, frontmatter, git, logs and the socket
//! protocol. `cli`, `mcp` and `app` are thin layers over this crate.

pub mod fs;
pub mod task;

mod text;
