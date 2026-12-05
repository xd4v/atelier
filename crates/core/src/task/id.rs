//! Task ids: the filename of a task, unique across the vault and fixed at creation (§3).

use std::fmt;

/// A task's id: its file's name without `.md`, whatever it is (David, 5 December 2026). The ids
/// Atelier makes are slugs (`TaskId::suggest`); where git needs one, `branch` cleans a name up.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskId(String);

/// Longest id accepted, in bytes.
pub const MAX_LEN: usize = 48;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidId(pub String);

impl fmt::Display for InvalidId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` is not a task's name: a file's name, without `/`, not starting with `.`", self.0)
    }
}

impl std::error::Error for InvalidId {}

/// Lowercase ASCII words joined by single hyphens, at most `MAX_LEN` bytes: the shape of a task id
/// and of a board name, so both work as folder names, branch parts and env values.
pub fn is_slug(text: &str) -> bool {
    text.len() <= MAX_LEN
        && !text.is_empty()
        && text
            .split('-')
            .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

impl TaskId {
    /// Its branch: `task/<id>`, its name cleaned up where git needs it (`My notes`:
    /// `task/my-notes`). An id Atelier made is a slug already, so its branch is as it always was.
    pub fn branch(&self) -> String {
        if is_slug(&self.0) {
            return format!("task/{}", self.0);
        }
        let mut slug = String::new();
        for word in slug_words(&self.0) {
            if slug.len() + word.len() + 1 > MAX_LEN {
                break;
            }
            if !slug.is_empty() {
                slug.push('-');
            }
            slug.push_str(&word);
        }
        format!("task/{}", if slug.is_empty() { "task" } else { &slug })
    }

    /// Any name a task's file can have (every markdown file in a board is a task): not empty, no
    /// `/`, no control character, not hidden (`.name`), at most 255 bytes, as a file name. A name
    /// on two boards is told apart by its board: `infra/README`.
    pub fn parse(raw: &str) -> Result<TaskId, InvalidId> {
        let file_name = |name: &str| {
            !name.is_empty()
                && name.len() <= 255
                && !name.starts_with('.')
                && !name.chars().any(|c| c == '/' || c.is_control())
        };
        let named = match raw.split_once('/') {
            Some((board, name)) => file_name(board) && file_name(name),
            None => file_name(raw),
        };
        if named { Ok(TaskId(raw.to_string())) } else { Err(InvalidId(raw.to_string())) }
    }

    /// Its file's name, without `.md`: the id, or the part after its board.
    pub fn name(&self) -> &str {
        self.0.split_once('/').map_or(&self.0, |(_, name)| name)
    }

    /// Suggests an id from a title, URL-slug style (§3): the first three words that are not
    /// filler; if taken, the title's next words one at a time; then `-2`, `-3`. `taken` says
    /// whether an id is already used anywhere in the vault.
    pub fn suggest(title: &str, taken: impl Fn(&str) -> bool) -> TaskId {
        let words = slug_words(title);
        let meaningful: Vec<&str> = words.iter().map(String::as_str).filter(|w| !FILLER.contains(w)).collect();
        let words: Vec<&str> = match (meaningful.is_empty(), words.is_empty()) {
            (false, _) => meaningful,
            (true, false) => words.iter().map(String::as_str).collect(),
            (true, true) => vec!["task"],
        };

        let mut base = String::new();
        for (i, word) in words.iter().enumerate() {
            let next = if base.is_empty() { word.to_string() } else { format!("{base}-{word}") };
            if next.len() > MAX_LEN {
                if base.is_empty() {
                    base = word[..MAX_LEN].to_string();
                }
                break;
            }
            base = next;
            if i + 1 >= 3 && !taken(&base) {
                return TaskId(base);
            }
        }
        if !taken(&base) {
            return TaskId(base);
        }
        (2..)
            .map(|n| {
                let suffix = format!("-{n}");
                let stem = base[..base.len().min(MAX_LEN - suffix.len())].trim_end_matches('-');
                format!("{stem}{suffix}")
            })
            .find(|candidate| !taken(candidate))
            .map(TaskId)
            .expect("an unbounded range always finds a free id")
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Words a slug drops: they make an id longer without making it more recognisable. `task` is not
/// here on purpose, it can be what a task is about.
const FILLER: &[&str] = &[
    "a", "an", "the", "for", "of", "to", "in", "on", "at", "by", "from", "into", "with", "and", "or", "is", "are",
    "be", "our", "my", "your", "its", "their", "this", "that",
];

/// Lowercase ASCII words of a title: accents transliterated, apostrophes joined (`don't` is
/// `dont`), everything else a separator.
fn slug_words(title: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c == '\'' || c == '\u{2019}' {
            continue;
        }
        match transliterate(c) {
            Some(ascii) => word.push_str(ascii),
            None if c.is_ascii_alphanumeric() => word.push(c),
            None if !word.is_empty() => words.push(std::mem::take(&mut word)),
            None => {}
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// ASCII for the accented lowercase Latin letters a title is likely to hold. Other scripts have
/// no good ASCII form here; they drop out, and the user adjusts the id before Create.
fn transliterate(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ğ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
        'ł' | 'ľ' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'œ' => "oe",
        'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ß' => "ss",
        'ť' | 'ţ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggest(title: &str) -> String {
        TaskId::suggest(title, |_| false).to_string()
    }

    #[test]
    fn is_slug_is_the_id_rule() {
        assert!(is_slug("monom-core") && is_slug("a1"));
        assert!(!is_slug("Monom") && !is_slug("a--b") && !is_slug("") && !is_slug("a b"));
    }

    #[test]
    fn accepts_slugs() {
        for ok in ["fix-auth", "a", "v2-api", "undo-task-moves", &"x".repeat(MAX_LEN)] {
            assert!(TaskId::parse(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn any_file_name_is_an_id() {
        for ok in [
            "README",
            "Fix",
            "fix--auth",
            "-fix",
            "fix_auth",
            "My notes",
            "café",
            "2026 plan (draft)",
            &"x".repeat(200),
        ] {
            assert_eq!(TaskId::parse(ok).map(|id| id.to_string()), Ok(ok.to_string()), "{ok}");
        }
        for bad in ["", ".hidden", "a/b/c", "a\nb", "a\0b", &"x".repeat(256)] {
            assert_eq!(TaskId::parse(bad), Err(InvalidId(bad.to_string())), "no file is named that: {bad:?}");
        }
    }

    #[test]
    fn its_branch_is_task_and_its_name_cleaned_up_for_git_where_it_must_be() {
        let branch = |id: &str| TaskId::parse(id).unwrap().branch();
        assert_eq!(branch("fix-auth"), "task/fix-auth", "a slug as it is: every branch made so far");
        assert_eq!(branch("My notes"), "task/my-notes");
        assert_eq!(branch("Café_plan v2"), "task/cafe-plan-v2");
        assert_eq!(branch("!!!"), "task/task", "no letters: still a branch");
    }

    #[test]
    fn suggests_the_first_three_words_without_filler() {
        assert_eq!(suggest("Undo for task moves"), "undo-task-moves");
        assert_eq!(suggest("Fix token refresh race"), "fix-token-refresh");
        assert_eq!(suggest("Fix our server in production"), "fix-server-production");
    }

    #[test]
    fn transliterates_accents_and_joins_apostrophes() {
        assert_eq!(suggest("Café crème brûlée"), "cafe-creme-brulee");
        assert_eq!(suggest("Don't crash on an empty vault"), "dont-crash-empty");
        assert_eq!(suggest("Œuvre à l\u{2019}atelier"), "oeuvre-latelier");
    }

    #[test]
    fn keeps_filler_when_nothing_else_is_left() {
        assert_eq!(suggest("The"), "the");
    }

    #[test]
    fn falls_back_to_task_for_a_title_with_no_letters() {
        assert_eq!(suggest(""), "task");
        assert_eq!(suggest("!!! ???"), "task");
    }

    #[test]
    fn extends_with_the_next_word_then_numbers_when_taken() {
        let taken = ["fix-token-refresh", "fix-token-refresh-race"];
        let id = TaskId::suggest("Fix token refresh race", |id| taken.contains(&id));
        assert_eq!(id.as_str(), "fix-token-refresh-race-2");

        let taken = ["fix-token-refresh"];
        let id = TaskId::suggest("Fix token refresh race", |id| taken.contains(&id));
        assert_eq!(id.as_str(), "fix-token-refresh-race");
    }

    #[test]
    fn suggestions_stay_within_the_length_limit() {
        let id = TaskId::suggest(&"internationalization ".repeat(5), |_| false);
        assert!(id.as_str().len() <= MAX_LEN, "{id}");
        assert!(TaskId::parse(id.as_str()).is_ok());
    }
}
