//! Words the app and `oyez` say, made one way everywhere.

/// A count and its noun, the noun plural but for one: `1 task`, `3 tasks`, `0 changes`. Every
/// noun counted so far takes an `s`.
pub fn count<N: std::fmt::Display + PartialEq + From<u8>>(count: N, noun: &str) -> String {
    if count == N::from(1) { format!("1 {noun}") } else { format!("{count} {noun}s") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_says_its_noun_plural_but_for_one() {
        assert_eq!(count(1, "task"), "1 task");
        assert_eq!(count(3, "task"), "3 tasks");
        assert_eq!(count(0, "change"), "0 changes");
        assert_eq!(count(1_u64, "commit"), "1 commit", "whatever kind of number counts them");
    }
}
