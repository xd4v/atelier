//! A terminal session, without UI: a shell on a PTY, emulated by `alacritty_terminal` on its own
//! reader thread, the bytes a keystroke sends, and the rows a view draws (decisions.md §13). The app
//! draws what this crate hands it; nothing here knows about GPUI.

pub mod drawn;
pub mod graphics;
pub mod integration;
pub mod keys;
pub mod links;
pub mod marks;
mod pty;
pub mod screen;
pub mod session;
pub mod size;
pub mod wakeup;
