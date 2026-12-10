//! The open files a check's tests need: the app's tests open many at once, in parallel, and a
//! shell started by Atelier (a pane, a column's hook) inherits launchd's 256, which fails them by
//! the hundred (`Too many open files`). The check raises its own limit, which `cargo test`
//! inherits, so it runs alike wherever it is run.

/// What the tests need: macOS's `OPEN_MAX`, the most a process may ask for.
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

/// Elsewhere, left as it is.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn raise_open_files() -> Result<Option<(u64, u64)>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_files_limit_is_raised_to_what_the_tests_need_within_the_hard_limit() {
        assert_eq!(raised(256, u64::MAX), WANTED, "launchd's, with no hard limit");
        assert_eq!(raised(256, 4096), 4096, "never past the hard limit");
        assert_eq!(raised(1_048_575, u64::MAX), 1_048_575, "never lowered");
    }
}
