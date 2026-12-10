//! How many files a process may hold open (decisions.md §13). An app started from the Dock gets
//! launchd's 256, meant for old tools, not for a terminal: every pane holds its terminal open, so
//! a few dozen panes and the git reads beside them run out (`Too many open files`, a board read
//! as empty). The app raises its own limit first thing, as terminals do, and what it starts (a
//! pane's shell, a hook, `cargo test`) inherits it. `cargo xtask check` raises its own too, for
//! the tests, wherever it is run: it builds this file as its own (`#[path]`), with no dependency.

/// What Atelier asks for: macOS's `OPEN_MAX`, the most a process may ask for.
pub const WANTED: u64 = 10_240;

/// The open files limit to set, from the current one and the hard one: `WANTED` within the hard
/// limit, never lower than it is.
pub fn raised(current: u64, hard: u64) -> u64 {
    current.max(WANTED.min(hard))
}

/// Raises this process's open files limit (`raised`), for what it runs to inherit: from what to
/// what when it changed, or why not.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn raise_open_files() -> Result<Option<(u64, u64)>, String> {
    #[cfg(target_os = "macos")]
    const RLIMIT_NOFILE: i32 = 8;
    #[cfg(target_os = "linux")]
    const RLIMIT_NOFILE: i32 = 7;
    #[repr(C)]
    struct Rlimit {
        current: u64,
        hard: u64,
    }
    unsafe extern "C" {
        fn getrlimit(resource: i32, limit: *mut Rlimit) -> i32;
        fn setrlimit(resource: i32, limit: *const Rlimit) -> i32;
    }
    let mut limit = Rlimit { current: 0, hard: 0 };
    // SAFETY: `limit` is a valid `struct rlimit` (two `rlim_t`, 64-bit on both systems) to fill.
    if unsafe { getrlimit(RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(format!("cannot read the open files limit: {}", std::io::Error::last_os_error()));
    }
    let wanted = raised(limit.current, limit.hard);
    if wanted == limit.current {
        return Ok(None);
    }
    let set = Rlimit { current: wanted, hard: limit.hard };
    // SAFETY: `set` is a valid `struct rlimit`, read and not kept.
    if unsafe { setrlimit(RLIMIT_NOFILE, &set) } != 0 {
        return Err(format!("cannot raise the open files limit: {}", std::io::Error::last_os_error()));
    }
    Ok(Some((limit.current, wanted)))
}

/// What the status bar says of `raise_open_files`: nothing once raised, why not otherwise.
pub fn note(raised: &Result<Option<(u64, u64)>, String>) -> Option<String> {
    raised.as_ref().err().map(|why| format!("{why}; many open panes may run out"))
}

/// Elsewhere, left as it is.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn raise_open_files() -> Result<Option<(u64, u64)>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_raised_is_said_and_what_was_raised_is_not() {
        assert_eq!(note(&Ok(Some((256, WANTED)))), None);
        assert_eq!(note(&Ok(None)), None);
        assert_eq!(
            note(&Err("cannot raise the open files limit: Operation not permitted".into())).as_deref(),
            Some("cannot raise the open files limit: Operation not permitted; many open panes may run out")
        );
    }

    #[test]
    fn the_open_files_limit_is_raised_to_what_the_tests_need_within_the_hard_limit() {
        assert_eq!(raised(256, u64::MAX), WANTED, "launchd's, with no hard limit");
        assert_eq!(raised(256, 4096), 4096, "never past the hard limit");
        assert_eq!(raised(1_048_575, u64::MAX), 1_048_575, "never lowered");
    }
}
