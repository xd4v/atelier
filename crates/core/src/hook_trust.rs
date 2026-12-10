//! The hooks you said to stop asking about (revamp item 6, David, 5 December 2026): each hook,
//! where it runs (its board, its column) and its command exactly. A hook whose command changes is
//! asked about again, so is one a pull brings that you never saw. Kept in the vault's own state
//! (`.atelier/hooks-trusted.json`): this Mac's, never synced.

use std::path::{Path, PathBuf};

use crate::json::Json;
use crate::state::{self, STATE_DIR, StateFileError};

/// The version this Atelier writes, and the newest it reads.
pub const SCHEMA: i64 = 1;

/// A hook you trust: its board, its column, its command as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trusted {
    pub board: String,
    pub column: String,
    pub cmd: String,
}

impl Trusted {
    /// A setup command you trust (`docs/plans/repo-setup.md`): where it comes from, `repos.yml`,
    /// in place of a board, and its repo in place of a column; one file of trust for both.
    pub fn setup(repo: &str, cmd: &str) -> Trusted {
        Trusted { board: crate::repos_file::FILE.into(), column: repo.into(), cmd: cmd.into() }
    }
}

/// Every hook trusted in a vault.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trust(Vec<Trusted>);

impl Trust {
    /// Whether the hook running `cmd` when a task lands in `column` of `board` is trusted.
    pub fn trusts(&self, board: &str, column: &str, cmd: &str) -> bool {
        self.0.iter().any(|hook| hook.board == board && hook.column == column && hook.cmd == cmd)
    }

    /// Whether a move asks about the hook running `cmd` in `column` of `board` before it runs: not
    /// trusted, while `confirm` (Settings › Boards) is on. The app's moves and their answers to an
    /// agent both ask this, so what an agent is told is what the app does.
    pub fn asks(&self, confirm: bool, board: &str, column: &str, cmd: &str) -> bool {
        confirm && !self.trusts(board, column, cmd)
    }

    /// Whether `repo`'s setup command `cmd` is trusted.
    pub fn trusts_setup(&self, repo: &str, cmd: &str) -> bool {
        self.trusts(crate::repos_file::FILE, repo, cmd)
    }

    /// Trusts it, once.
    /// Board `board` deleted: the hooks trusted on it go with it, so a new board of its name is
    /// asked about them again.
    pub fn forget_board(&mut self, board: &str) {
        self.0.retain(|hook| hook.board != board);
    }

    /// Board `from` renamed `to`: the hooks trusted on it are trusted on it still.
    pub fn rename_board(&mut self, from: &str, to: &str) {
        for hook in self.0.iter_mut().filter(|hook| hook.board == from) {
            hook.board = to.to_string();
        }
    }

    pub fn add(&mut self, board: &str, column: &str, cmd: &str) {
        if !self.trusts(board, column, cmd) {
            self.0.push(Trusted { board: board.into(), column: column.into(), cmd: cmd.into() });
        }
    }

    pub fn to_json(&self) -> Json {
        let hooks = self.0.iter().map(|hook| {
            Json::object([
                ("board", Json::str(&hook.board)),
                ("column", Json::str(&hook.column)),
                ("cmd", Json::str(&hook.cmd)),
            ])
        });
        Json::object([("schema", Json::Int(SCHEMA)), ("trusted", Json::Array(hooks.collect()))])
    }

    /// Read back; an entry this version cannot read is skipped.
    pub fn from_json(json: &Json) -> Result<Trust, StateFileError> {
        let schema = json
            .get("schema")
            .and_then(Json::as_i64)
            .ok_or_else(|| StateFileError::Invalid("not the hooks trusted: no schema version".into()))?;
        if schema > SCHEMA {
            return Err(StateFileError::Newer(schema));
        }
        let text = |entry: &Json, key: &str| entry.get(key).and_then(Json::as_str).map(String::from);
        let hook = |entry: &Json| {
            Some(Trusted { board: text(entry, "board")?, column: text(entry, "column")?, cmd: text(entry, "cmd")? })
        };
        let hooks = json.get("trusted").and_then(Json::as_array).unwrap_or_default();
        Ok(Trust(hooks.iter().filter_map(hook).collect()))
    }
}

/// A vault's trust that cannot be read, said: a move then asks about every hook.
pub fn unread(why: &StateFileError) -> String {
    format!("the hooks you trusted are not read: {why}")
}

/// Where a vault's trust is kept.
pub fn path(vault: &Path) -> PathBuf {
    vault.join(STATE_DIR).join(FILE)
}

const FILE: &str = "hooks-trusted.json";

/// A vault's trust; none yet when nothing was trusted.
pub fn load(vault: &Path) -> Result<Trust, StateFileError> {
    match std::fs::read_to_string(path(vault)) {
        Ok(text) => Trust::from_json(&Json::parse(&text).map_err(StateFileError::Json)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Trust::default()),
        Err(e) => Err(StateFileError::Io(e)),
    }
}

/// Trusts one more hook, kept at once: read, added, written (disk, off the UI thread).
pub fn trust(vault: &Path, hook: &Trusted) -> Result<(), StateFileError> {
    let mut trust = load(vault)?;
    trust.add(&hook.board, &hook.column, &hook.cmd);
    let path = state::prepare(vault, Path::new(FILE)).map_err(StateFileError::Io)?;
    crate::fs::write_atomic(&path, format!("{}\n", trust.to_json()).as_bytes()).map_err(StateFileError::Io)
}

/// Board `from` renamed `to` in the vault at `vault`: the hooks trusted on it, trusted on it still.
pub fn rename_board(vault: &Path, from: &str, to: &str) -> Result<(), StateFileError> {
    rewrite(vault, |trust| trust.rename_board(from, to))
}

/// Board `board` deleted in the vault at `vault`: the hooks trusted on it go with it.
pub fn forget_board(vault: &Path, board: &str) -> Result<(), StateFileError> {
    rewrite(vault, |trust| trust.forget_board(board))
}

/// The vault's trust as `edit` leaves it, written only if it changed.
fn rewrite(vault: &Path, edit: impl FnOnce(&mut Trust)) -> Result<(), StateFileError> {
    let mut trust = load(vault)?;
    let before = trust.clone();
    edit(&mut trust);
    if trust == before {
        return Ok(());
    }
    let path = state::prepare(vault, Path::new(FILE)).map_err(StateFileError::Io)?;
    crate::fs::write_atomic(&path, format!("{}\n", trust.to_json()).as_bytes()).map_err(StateFileError::Io)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_board_renamed_keeps_the_hooks_trusted_on_it() {
        let mut trust = Trust::default();
        trust.add("core", "done", "gh pr create");
        trust.add("web", "done", "npm test");
        trust.rename_board("core", "engine");
        assert!(trust.trusts("engine", "done", "gh pr create") && !trust.trusts("core", "done", "gh pr create"));
        assert!(trust.trusts("web", "done", "npm test"), "another board's, as it was");
        trust.forget_board("engine");
        assert!(!trust.trusts("engine", "done", "gh pr create"), "deleted: a new board of its name is asked again");
        assert!(trust.trusts("web", "done", "npm test"));
    }

    use super::*;

    #[test]
    fn a_hook_is_asked_about_until_trusted_and_never_with_asking_off() {
        let mut trust = Trust::default();
        trust.add("core", "done", "git push");
        assert!(!trust.asks(true, "core", "done", "git push"), "trusted");
        assert!(trust.asks(true, "core", "done", "cargo test"));
        assert!(trust.asks(true, "web", "done", "git push"), "another board's");
        assert!(!trust.asks(false, "core", "done", "cargo test"), "asking off (Settings › Boards)");
    }

    #[test]
    fn what_cannot_be_read_is_said_as_the_app_says_it() {
        let why = StateFileError::Newer(9);
        assert!(unread(&why).starts_with("the hooks you trusted are not read: "), "{}", unread(&why));
    }

    #[test]
    fn a_setup_command_is_trusted_for_its_repo_as_it_is_written() {
        let mut trust = Trust::default();
        let link = "ln -sf \"$MAIN_CHECKOUT/.env\" .env";
        let setup = Trusted::setup("github.com/me/b", link);
        trust.add(&setup.board, &setup.column, &setup.cmd);
        assert!(trust.trusts_setup("github.com/me/b", link));
        assert!(!trust.trusts_setup("github.com/me/a", link), "another repo");
        assert!(!trust.trusts_setup("github.com/me/b", "npm install"), "another command");
        assert!(!trust.trusts("b", "done", link), "not a board's hook");
        assert_eq!(Trust::from_json(&trust.to_json()).unwrap(), trust, "kept as hooks are");
    }

    #[test]
    fn a_hook_is_trusted_where_it_runs_as_it_is_written() {
        let mut trust = Trust::default();
        assert!(!trust.trusts("atelier", "done", "git push"));
        trust.add("atelier", "done", "git push");
        trust.add("atelier", "done", "git push");
        assert!(trust.trusts("atelier", "done", "git push"));
        assert!(!trust.trusts("atelier", "done", "git push --force"), "changed: asked again");
        assert!(!trust.trusts("atelier", "review", "git push"), "another column");
        assert!(!trust.trusts("web", "done", "git push"), "another board");
        let back = Trust::from_json(&Json::parse(&trust.to_json().to_string()).unwrap()).unwrap();
        assert_eq!(back, trust, "once, and read back");
        let newer = Json::parse(r#"{"schema":2,"trusted":[]}"#).unwrap();
        assert!(matches!(Trust::from_json(&newer), Err(StateFileError::Newer(2))));
    }

    #[test]
    fn a_command_of_several_lines_is_trusted_whole() {
        let script = "for i in 1 2 3; do\n  git merge --ff-only \"$TASK_BRANCH\" && exit 0\ndone\nexit 1\n";
        let mut trust = Trust::default();
        trust.add("atelier", "done", script);
        let back = Trust::from_json(&Json::parse(&trust.to_json().to_string()).unwrap()).unwrap();
        assert!(back.trusts("atelier", "done", script), "its line breaks kept");
        assert!(back.asks(true, "atelier", "done", &script.replace("1 2 3", "1 2 3 4")), "any line changed");
    }

    #[test]
    fn trust_is_kept_in_the_vault_s_own_state() {
        let dir = std::env::temp_dir().join(format!("atl-trust-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load(&dir).unwrap(), Trust::default(), "none yet");
        let hook = Trusted { board: "b".into(), column: "done".into(), cmd: "git push".into() };
        trust(&dir, &hook).unwrap();
        trust(&dir, &Trusted { cmd: "cargo test".into(), ..hook.clone() }).unwrap();
        let read = load(&dir).unwrap();
        assert!(read.trusts("b", "done", "git push") && read.trusts("b", "done", "cargo test"));
        assert!(path(&dir).is_file());
        assert_eq!(
            std::fs::read_to_string(dir.join(".atelier/.gitignore")).unwrap(),
            "*\n",
            "never in the vault's git"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
