//! Everything in Atelier that is not UI: boards, tasks, frontmatter, git, logs and the socket
//! protocol. `cli`, `mcp` and `app` are thin layers over this crate.

pub mod actions;
pub mod agents;
pub mod autocommit;
pub mod avatars;
pub mod board;
pub mod board_view;
pub mod burst;
pub mod changes;
pub mod checks;
pub mod code_state;
pub mod connect;
pub mod crashes;
pub mod date;
pub mod delete;
pub mod diff;
pub mod drafts;
pub mod fs;
pub mod fuzzy;
pub mod git;
pub mod goto;
pub mod histories;
pub mod history;
pub mod hook_trust;
pub mod hooks;
pub mod ink;
pub mod json;
pub mod looked;
pub mod machine;
pub mod markdown;
pub mod merge;
pub mod moving;
pub mod notify;
pub mod ops;
pub mod output;
pub mod pasted;
pub mod paths;
pub mod process;
pub mod protocol;
pub mod quote;
pub mod repos_file;
pub mod results;
pub mod review;
pub mod runs;
pub mod search;
pub mod selection;
pub mod settings;
pub mod setup;
pub mod socket;
pub mod space;
pub mod space_file;
pub mod state;
pub mod sync;
pub mod task;
pub mod task_folder;
pub mod template;
pub mod timeline;
pub mod vault;
#[cfg(feature = "watch")]
pub mod watch;
pub mod windows;
pub mod words;

mod text;
mod yaml;

pub use yaml::ParseError;
