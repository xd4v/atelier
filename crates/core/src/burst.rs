//! A burst of events acted on once: once it has held still, or once it has gone on too long (the
//! vault's auto-commit, a task's code read again).

use std::time::Duration;

/// How long until a burst is due: `settle` after its last event, and never later than `max` after
/// its first.
pub fn wait(settle: Duration, max: Duration, since_first: Duration, since_last: Duration) -> Duration {
    settle.saturating_sub(since_last).min(max.saturating_sub(since_first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_is_due_once_it_holds_still_or_has_gone_on_too_long() {
        let s = Duration::from_secs;
        let wait = |first, last| wait(s(5), s(60), s(first), s(last));
        assert_eq!(wait(0, 0), s(5), "just begun: the settle");
        assert_eq!(wait(10, 2), s(3), "the settle from its last event");
        assert_eq!(wait(58, 0), s(2), "the cap from its first");
        assert_eq!(wait(70, 0), s(0), "past the cap: now");
        assert_eq!(wait(9, 9), s(0), "held still: now");
    }
}
