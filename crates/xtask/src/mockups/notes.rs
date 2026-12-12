//! The notes left on the mockups' elements, kept in `mockups/.comments.json` (git ignores it):
//! each with its mockup, a CSS path to the element, the element's words, the comment, when, and
//! its thread. The agent answers on a note, David answers back, and only David resolves one, from
//! the page. Read and changed here from text alone; `serve` reads and writes the file.

use oyez_core::json::Json;

/// Who said a reply: the agent, or you (David, from the page).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Agent,
    You,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub by: By,
    pub at: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: String,
    /// When it was left (`2026-12-12T09:30:00Z`).
    pub at: String,
    /// Its mockup's path under `mockups/`.
    pub mockup: String,
    /// A CSS path that finds the element again.
    pub selector: String,
    /// The element's words, [`WORDS`] characters at most.
    pub text: String,
    pub comment: String,
    pub replies: Vec<Reply>,
}

/// How many of an element's characters a note keeps.
pub const WORDS: usize = 140;

/// Why a change was refused: what it names is not there (404), or it asks wrongly (400).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    NotFound(String),
    Bad(String),
}

/// The notes not resolved yet, in the order they were left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    pub notes: Vec<Note>,
}

impl Notes {
    /// The notes in the file's `text`, nothing written yet being none. What a note lacks is read
    /// empty; a file that is not a list of notes is an error, so nothing is written over it.
    pub fn read(text: &str) -> Result<Notes, String> {
        if text.trim().is_empty() {
            return Ok(Notes::default());
        }
        let json = Json::parse(text).map_err(|e| e.to_string())?;
        let items = json.as_array().ok_or("not a list of notes")?;
        let notes = items.iter().filter(|item| matches!(item, Json::Object(_))).map(Note::from_json).collect();
        Ok(Notes { notes })
    }

    /// The file's text: indented, for the agent to read.
    pub fn write(&self) -> String {
        format!("{}\n", Json::Array(self.notes.iter().map(Note::json).collect()).pretty())
    }

    /// Adds the note `body` asks for (`{mockup, selector, text, comment}`), left `at`, as `id`.
    pub fn add(&mut self, body: &str, at: &str, id: String) -> Result<&Note, Refused> {
        let body = parse(body)?;
        let field = |key: &str| body.get(key).and_then(Json::as_str).unwrap_or_default().trim().to_string();
        let (mockup, comment) = (field("mockup"), field("comment"));
        if mockup.is_empty() || comment.is_empty() {
            return Err(Refused::Bad("a note needs its mockup and a comment".into()));
        }
        self.notes.push(Note {
            id,
            at: at.into(),
            mockup,
            selector: field("selector"),
            text: field("text").chars().take(WORDS).collect(),
            comment,
            replies: Vec::new(),
        });
        Ok(self.notes.last().expect("just added"))
    }

    /// Adds the reply `body` asks for (`{id, by: "agent" | "you", text}`), said `at`, to its
    /// note's thread.
    pub fn reply(&mut self, body: &str, at: &str) -> Result<&Note, Refused> {
        let body = parse(body)?;
        let field = |key: &str| body.get(key).and_then(Json::as_str).unwrap_or_default();
        let by = match field("by") {
            "agent" => By::Agent,
            "you" => By::You,
            other => return Err(Refused::Bad(format!("a reply is by \"agent\" or \"you\", not {other:?}"))),
        };
        let text = field("text").trim();
        if text.is_empty() {
            return Err(Refused::Bad("a reply needs its text".into()));
        }
        let id = field("id");
        let note = self.notes.iter_mut().find(|note| note.id == id).ok_or_else(|| missing(id))?;
        note.replies.push(Reply { by, at: at.into(), text: text.into() });
        Ok(note)
    }

    /// Takes the note `id` away: resolved.
    pub fn resolve(&mut self, id: &str) -> Result<(), Refused> {
        let at = self.notes.iter().position(|note| note.id == id).ok_or_else(|| missing(id))?;
        self.notes.remove(at);
        Ok(())
    }

    /// How many notes are open on `mockup`.
    pub fn on(&self, mockup: &str) -> usize {
        self.notes.iter().filter(|note| note.mockup == mockup).count()
    }

    /// An id for a note left at `millis` (since 1970): the time in base 36, as the site's are,
    /// moved on past any taken.
    pub fn new_id(&self, millis: u64) -> String {
        (millis..).map(base36).find(|id| self.notes.iter().all(|note| note.id != *id)).expect("an id is free")
    }
}

impl Note {
    fn from_json(json: &Json) -> Note {
        let field = |key: &str| json.get(key).and_then(Json::as_str).unwrap_or_default().to_string();
        let replies = json.get("replies").and_then(Json::as_array).unwrap_or_default();
        Note {
            id: field("id"),
            at: field("at"),
            mockup: field("mockup"),
            selector: field("selector"),
            text: field("text"),
            comment: field("comment"),
            replies: replies
                .iter()
                .map(|reply| {
                    let field = |key: &str| reply.get(key).and_then(Json::as_str).unwrap_or_default().to_string();
                    let by = if field("by") == "agent" { By::Agent } else { By::You };
                    Reply { by, at: field("at"), text: field("text") }
                })
                .collect(),
        }
    }

    /// The note as the file and the page have it.
    pub fn json(&self) -> Json {
        let replies = self.replies.iter().map(|reply| {
            let by = match reply.by {
                By::Agent => "agent",
                By::You => "you",
            };
            Json::object([("by", Json::str(by)), ("at", Json::str(&reply.at)), ("text", Json::str(&reply.text))])
        });
        Json::object([
            ("id", Json::str(&self.id)),
            ("at", Json::str(&self.at)),
            ("mockup", Json::str(&self.mockup)),
            ("selector", Json::str(&self.selector)),
            ("text", Json::str(&self.text)),
            ("comment", Json::str(&self.comment)),
            ("replies", Json::Array(replies.collect())),
        ])
    }
}

fn parse(body: &str) -> Result<Json, Refused> {
    Json::parse(body).map_err(|e| Refused::Bad(e.to_string()))
}

fn missing(id: &str) -> Refused {
    Refused::NotFound(format!("no note {id}"))
}

fn base36(mut n: u64) -> String {
    let mut digits = Vec::new();
    loop {
        digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    digits.iter().rev().map(|&digit| digit as char).collect()
}

/// `seconds` since 1970 as a note's time: `2026-12-12T09:30:00Z`.
pub fn at(seconds: u64) -> String {
    let (year, month, day) = oyez_core::date::civil_from_days((seconds / 86_400) as i64);
    let second = seconds % 86_400;
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", second / 3600, second / 60 % 60, second % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "2026-12-12T09:30:00Z";

    fn added(notes: &mut Notes, id: &str, mockup: &str) -> Note {
        let body = format!(r#"{{"mockup":"{mockup}","selector":"main > h2","text":"todo 3","comment":"tighter"}}"#);
        notes.add(&body, AT, id.into()).unwrap().clone()
    }

    #[test]
    fn a_note_added_keeps_where_and_what() {
        let mut notes = Notes::default();
        let note = added(&mut notes, "a1", "oyez-board.html");
        assert_eq!(
            note,
            Note {
                id: "a1".into(),
                at: AT.into(),
                mockup: "oyez-board.html".into(),
                selector: "main > h2".into(),
                text: "todo 3".into(),
                comment: "tighter".into(),
                replies: Vec::new(),
            }
        );
        assert_eq!(notes.notes, vec![note]);
    }

    #[test]
    fn a_note_keeps_its_element_s_words_short() {
        let mut notes = Notes::default();
        let words = "é".repeat(WORDS + 10);
        let body = Json::object([
            ("mockup", Json::str("a.html")),
            ("selector", Json::str("p")),
            ("text", Json::str(&words)),
            ("comment", Json::str("x")),
        ]);
        let note = notes.add(&body.to_string(), AT, "a1".into()).unwrap();
        assert_eq!(note.text.chars().count(), WORDS);
    }

    #[test]
    fn a_note_without_a_comment_or_a_mockup_is_refused() {
        let mut notes = Notes::default();
        for body in [
            r#"{"mockup":"a.html","selector":"p","text":"","comment":"  "}"#,
            r#"{"selector":"p","text":"","comment":"x"}"#,
            r#"not json"#,
        ] {
            assert!(matches!(notes.add(body, AT, "a1".into()), Err(Refused::Bad(_))), "{body}");
        }
        assert!(notes.notes.is_empty());
    }

    #[test]
    fn a_reply_joins_its_note_s_thread_by_whoever_said_it() {
        let mut notes = Notes::default();
        added(&mut notes, "a1", "a.html");
        notes.reply(r#"{"id":"a1","by":"agent","text":"done"}"#, AT).unwrap();
        let note = notes.reply(r#"{"id":"a1","by":"you","text":"thanks"}"#, AT).unwrap();
        assert_eq!(
            note.replies,
            vec![
                Reply { by: By::Agent, at: AT.into(), text: "done".into() },
                Reply { by: By::You, at: AT.into(), text: "thanks".into() },
            ]
        );
    }

    #[test]
    fn a_reply_is_by_the_agent_or_you_only() {
        let mut notes = Notes::default();
        added(&mut notes, "a1", "a.html");
        for body in [
            r#"{"id":"a1","by":"david","text":"x"}"#,
            r#"{"id":"a1","text":"x"}"#,
            r#"{"id":"a1","by":"agent","text":" "}"#,
        ] {
            assert!(matches!(notes.reply(body, AT), Err(Refused::Bad(_))), "{body}");
        }
        assert!(notes.notes[0].replies.is_empty());
    }

    #[test]
    fn a_reply_to_a_note_not_there_is_not_found() {
        let mut notes = Notes::default();
        assert_eq!(
            notes.reply(r#"{"id":"gone","by":"agent","text":"x"}"#, AT),
            Err(Refused::NotFound("no note gone".into()))
        );
    }

    #[test]
    fn resolving_takes_the_note_away() {
        let mut notes = Notes::default();
        added(&mut notes, "a1", "a.html");
        added(&mut notes, "a2", "a.html");
        assert_eq!(notes.resolve("a1"), Ok(()));
        assert_eq!(notes.notes.iter().map(|note| note.id.as_str()).collect::<Vec<_>>(), ["a2"]);
        assert_eq!(notes.resolve("a1"), Err(Refused::NotFound("no note a1".into())));
    }

    #[test]
    fn notes_are_counted_by_mockup() {
        let mut notes = Notes::default();
        added(&mut notes, "a1", "a.html");
        added(&mut notes, "a2", "b.html");
        added(&mut notes, "a3", "a.html");
        assert_eq!((notes.on("a.html"), notes.on("b.html"), notes.on("c.html")), (2, 1, 0));
    }

    #[test]
    fn notes_written_read_back_the_same() {
        let mut notes = Notes::default();
        added(&mut notes, "a1", "a.html");
        added(&mut notes, "a2", "b.html");
        notes.reply(r#"{"id":"a2","by":"agent","text":"line\n\"two\""}"#, AT).unwrap();
        let written = notes.write();
        assert!(written.ends_with("]\n"), "a file ends its line: {written}");
        assert!(written.contains("\n  {\n    \"id\": \"a1\""), "indented, for the agent to read: {written}");
        assert_eq!(Notes::read(&written), Ok(notes));
    }

    #[test]
    fn no_file_yet_is_no_notes() {
        assert_eq!(Notes::read(""), Ok(Notes::default()));
        assert_eq!(Notes::read(" \n"), Ok(Notes::default()));
    }

    #[test]
    fn a_note_read_takes_what_it_can() {
        let notes = Notes::read(r#"[{"id":"a1","comment":"x","replies":[{"by":"who","text":"y"}],"extra":1}, 3]"#);
        let note = &notes.unwrap().notes[0];
        assert_eq!((note.id.as_str(), note.comment.as_str(), note.mockup.as_str()), ("a1", "x", ""));
        assert_eq!(note.replies[0].by, By::You, "anyone but the agent is you");
    }

    #[test]
    fn a_file_that_is_not_notes_is_said_so_never_read_as_none() {
        assert!(Notes::read("{").is_err());
        assert!(Notes::read(r#"{"id":"a1"}"#).is_err());
    }

    #[test]
    fn a_new_id_is_its_time_and_never_one_taken() {
        let mut notes = Notes::default();
        assert_eq!(notes.new_id(1_765_531_800_000), "mj2o1rk0");
        added(&mut notes, "mj2o1rk0", "a.html");
        assert_eq!(notes.new_id(1_765_531_800_000), "mj2o1rk1");
    }

    #[test]
    fn a_time_is_written_in_utc() {
        assert_eq!(at(1_765_531_800), "2025-12-12T09:30:00Z");
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
    }
}
