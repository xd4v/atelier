//! Words as a shell reads them back.

/// A word as a shell reads it back unchanged: as it is when it holds nothing a shell would act
/// on, else in single quotes.
pub fn shell_word(word: &str) -> String {
    let plain = !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@+=,%".contains(c));
    if plain { word.to_string() } else { format!("'{}'", word.replace('\'', "'\\''")) }
}

/// The first word of a shell command line, its quotes undone (only the quoting `shell_word`
/// writes: plain, or in single quotes), and the rest of the line after it.
pub fn first_word(line: &str) -> (String, &str) {
    let line = line.trim_start();
    if !line.starts_with('\'') {
        let end = line.find(' ').unwrap_or(line.len());
        return (line[..end].to_string(), line[end..].trim_start());
    }
    let mut word = String::new();
    let mut rest = &line[1..];
    loop {
        match rest.find('\'') {
            None => return (word + rest, ""),
            Some(at) => {
                word.push_str(&rest[..at]);
                rest = &rest[at + 1..];
                // `'\''`: a quote inside the word.
                match rest.strip_prefix("\\''") {
                    Some(after) => {
                        word.push('\'');
                        rest = after;
                    }
                    None => return (word, rest.trim_start()),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quoted_first_word_reads_back_as_written() {
        for word in ["/usr/bin/oyez", "/Users/me/my apps/oyez", "it's", "a'b'c"] {
            let line = format!("{} status working", shell_word(word));
            assert_eq!(first_word(&line), (word.to_string(), "status working"), "{line}");
        }
        assert_eq!(first_word("oyez"), ("oyez".to_string(), ""));
    }
}
