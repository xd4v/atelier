//! What a file you were editing held when Atelier quit (decisions.md §6 Space, the file reader):
//! your text and what the file held under it, kept per Mac so quitting never loses an edit you
//! had not saved. The next time the file opens, it comes back unsaved; a file changed meanwhile is
//! said, as an agent's write under your edit is.

use std::io;
use std::path::{Path, PathBuf};

use crate::json::Json;

/// An edit not saved: the file, what it held when you started, and your text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub file: PathBuf,
    pub base: String,
    pub text: String,
}

/// Where the draft of `file` is kept in `dir`: one per file, named by its path.
pub fn path(dir: &Path, file: &Path) -> PathBuf {
    // FNV-1a over the path's bytes: stable across runs, and short.
    use std::os::unix::ffi::OsStrExt;
    let hash = file
        .as_os_str()
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));
    let name = file.file_name().map_or_else(|| "file".into(), |name| name.to_string_lossy());
    dir.join(format!("{name}-{hash:016x}.json"))
}

/// The draft as its file holds it.
pub fn to_text(draft: &Draft) -> String {
    let file = draft.file.to_string_lossy();
    Json::object([("file", Json::str(file)), ("base", Json::str(&draft.base)), ("text", Json::str(&draft.text))])
        .to_string()
}

/// A draft from its file's text; `None` for what is not one.
pub fn from_text(text: &str) -> Option<Draft> {
    let json = Json::parse(text).ok()?;
    let said = |key: &str| json.get(key).and_then(Json::as_str).map(String::from);
    Some(Draft { file: said("file")?.into(), base: said("base")?, text: said("text")? })
}

/// Keeps `draft` in `dir`, whole or not at all.
pub fn keep(dir: &Path, draft: &Draft) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::fs::write_atomic(&path(dir, &draft.file), to_text(draft).as_bytes())
}

/// The draft kept of `file`, taken: it is in the editor again, and kept again if still unsaved at
/// the next quit. `None` when there is none (or what is there is not a draft of it).
pub fn take(dir: &Path, file: &Path) -> Option<Draft> {
    let at = path(dir, file);
    let draft = from_text(&std::fs::read_to_string(&at).ok()?).filter(|draft| draft.file == file)?;
    // Taken once it is read: kept again at the next quit if still not saved.
    std::fs::remove_file(&at).ok()?;
    Some(draft)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(file: &str) -> Draft {
        Draft { file: file.into(), base: "columns: [a]\n".into(), text: "# mine \"quoted\"\ncolumns: [a]\n".into() }
    }

    #[test]
    fn a_draft_reads_back_as_written() {
        let kept = draft("/v/boards/b/board.yml");
        assert_eq!(from_text(&to_text(&kept)), Some(kept));
        assert_eq!(from_text("not json"), None);
        assert_eq!(from_text("{\"file\":\"/x\"}"), None, "a part missing");
    }

    #[test]
    fn each_file_has_its_own_draft_named_by_its_path() {
        let dir = Path::new("/drafts");
        let (a, b) = (path(dir, Path::new("/v/a/board.yml")), path(dir, Path::new("/v/b/board.yml")));
        assert_ne!(a, b, "same name, other folder");
        assert_eq!(a, path(dir, Path::new("/v/a/board.yml")), "the same every time");
        assert_eq!(a.parent(), Some(dir));
        assert!(
            a.file_name().unwrap().to_string_lossy().starts_with("board.yml-"),
            "{a:?}: its name, then what tells it apart"
        );
    }

    #[test]
    fn a_draft_kept_is_taken_back_once() {
        let dir = std::env::temp_dir().join(format!("atelier-drafts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let kept = draft("/v/boards/b/board.yml");
        keep(&dir, &kept).unwrap();
        assert_eq!(take(&dir, &kept.file), Some(kept.clone()));
        assert_eq!(take(&dir, &kept.file), None, "once");
        assert_eq!(take(&dir, Path::new("/elsewhere")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
