//! The command log (decisions.md §8, `docs/plans/command-log.md`): every command run in a task's
//! panes, one JSON line each in `.atelier/log/<task>.jsonl`, on this Mac only. Its command is
//! redacted before it is written, and never its output. Appending is one write, whatever the log's
//! size; reading takes the last lines from the end.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::json::Json;
use crate::space::PaneId;
use crate::task::TaskId;

/// The most of a command line kept: a longer one is cut there.
pub const MAX_COMMAND: usize = 4 * 1024;

/// Who ran a command: you at a prompt, or an agent (its own shell tool, or MCP `run`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Shell,
    Agent,
}

/// One command, as the log keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// When it ended.
    pub at: SystemTime,
    pub pane: PaneId,
    pub source: Source,
    pub command: String,
    pub cwd: Option<PathBuf>,
    /// `None`: nobody said (Codex, a prompt back without an end mark).
    pub exit: Option<i32>,
    pub duration: Duration,
    pub sha_before: Option<String>,
    pub sha_after: Option<String>,
    /// What its tool said of a test run (`41 passed`): only the counts, never its output.
    pub result: Option<String>,
}

/// Where a task's log is, in its vault.
pub fn path(vault: &Path, task: &TaskId) -> PathBuf {
    vault.join(crate::state::STATE_DIR).join(relative(task))
}

/// Where a task's log is in the vault's `.atelier/`.
fn relative(task: &TaskId) -> PathBuf {
    Path::new("log").join(format!("{task}.jsonl"))
}

/// The most of a log read from its end to find the lines asked for.
const MAX_READ: u64 = 16 * 1024 * 1024;

/// The first block read from a log's end; each next one is twice as long.
const FIRST_READ: u64 = 64 * 1024;

impl Entry {
    /// The entry as a line of the log, its newline included: its command redacted, and cut to
    /// `MAX_COMMAND`.
    pub fn to_line(&self) -> String {
        let mut command = crate::redact::redact(&self.command);
        if command.len() > MAX_COMMAND {
            let cut = (0..=MAX_COMMAND).rev().find(|at| command.is_char_boundary(*at)).unwrap_or(0);
            command.truncate(cut);
        }
        let text = |text: Option<&str>| text.map_or(Json::Null, Json::str);
        let json = Json::object([
            ("ts", Json::str(crate::date::timestamp(self.at))),
            ("pane", Json::Int(i64::try_from(self.pane.0).unwrap_or(i64::MAX))),
            ("source", Json::str(self.source.as_str())),
            ("cmd", Json::str(command)),
            ("cwd", text(self.cwd.as_deref().map(|cwd| cwd.to_string_lossy()).as_deref())),
            ("exit", self.exit.map_or(Json::Null, |exit| Json::Int(i64::from(exit)))),
            ("duration_ms", Json::Int(i64::try_from(self.duration.as_millis()).unwrap_or(i64::MAX))),
            ("git_sha_before", text(self.sha_before.as_deref())),
            ("git_sha_after", text(self.sha_after.as_deref())),
            // Counts only (`41 passed`), and through redaction like the command.
            ("result", text(self.result.as_deref().map(crate::redact::redact).as_deref())),
        ]);
        format!("{json}\n")
    }

    /// An entry as read from a line; `None` if it is not one.
    pub fn from_line(line: &str) -> Option<Entry> {
        let json = Json::parse(line.trim_end()).ok()?;
        let text = |key: &str| json.get(key).and_then(Json::as_str).map(String::from);
        let number = |key: &str| json.get(key).and_then(Json::as_i64);
        Some(Entry {
            at: crate::date::parse_timestamp(&text("ts")?)?,
            pane: PaneId(u64::try_from(number("pane")?).ok()?),
            source: Source::parse(&text("source")?)?,
            command: text("cmd")?,
            cwd: text("cwd").map(PathBuf::from),
            exit: number("exit").and_then(|exit| i32::try_from(exit).ok()),
            duration: Duration::from_millis(u64::try_from(number("duration_ms")?).ok()?),
            sha_before: text("git_sha_before"),
            sha_after: text("git_sha_after"),
            result: text("result"),
        })
    }
}

impl Source {
    fn as_str(self) -> &'static str {
        match self {
            Source::Shell => "shell",
            Source::Agent => "agent",
        }
    }

    fn parse(text: &str) -> Option<Source> {
        [Source::Shell, Source::Agent].into_iter().find(|source| source.as_str() == text)
    }
}

/// Appends `entry` to `task`'s log in `vault`, made if it is not there: only you can read it, and
/// git never sees it (`.atelier/` ignores itself).
pub fn append(vault: &Path, task: &TaskId, entry: &Entry) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let path = crate::state::prepare(vault, &relative(task))?;
    if let Some(folder) = path.parent() {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut log = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(&path)?;
    // One write of one line: appended whole, whatever the log's size.
    log.write_all(entry.to_line().as_bytes())
}

/// The last `count` entries of the log at `path`, oldest first, read from its end: never the
/// whole file. A missing log has none.
pub fn read_last(path: &Path, count: usize) -> io::Result<Vec<Entry>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut log = match std::fs::File::open(path) {
        Ok(log) => log,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let size = log.metadata()?.len();
    let mut window = FIRST_READ;
    loop {
        let start = size.saturating_sub(window);
        let mut bytes = Vec::new();
        log.seek(SeekFrom::Start(start))?;
        log.by_ref().take(size - start).read_to_end(&mut bytes)?;
        let text = String::from_utf8_lossy(&bytes);
        // The first line may be cut by where the window starts, and the last by a write cut short
        // (no newline yet): neither is read.
        let mut lines: Vec<&str> = text.split_inclusive('\n').filter(|line| line.ends_with('\n')).collect();
        if start > 0 && !lines.is_empty() {
            lines.remove(0);
        }
        let entries: Vec<Entry> = lines.iter().filter_map(|line| Entry::from_line(line)).collect();
        let whole = start == 0 || window >= MAX_READ;
        if entries.len() >= count || whole {
            let skip = entries.len().saturating_sub(count);
            return Ok(entries.into_iter().skip(skip).collect());
        }
        window = (window * 2).min(MAX_READ);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn entry(command: &str) -> Entry {
        Entry {
            at: SystemTime::UNIX_EPOCH + Duration::from_millis(1_796_371_923_512),
            pane: PaneId(3),
            source: Source::Agent,
            command: command.to_string(),
            cwd: Some(PathBuf::from("/work/b/fix-auth")),
            exit: Some(0),
            duration: Duration::from_millis(72_514),
            sha_before: Some("4f1c".repeat(10)),
            sha_after: None,
            result: Some("41 passed".into()),
        }
    }

    #[test]
    fn an_entry_is_a_line_of_json_its_command_redacted() {
        let line = entry("export GITHUB_TOKEN=abc && cargo test").to_line();
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1, "{line:?}");
        let json = Json::parse(line.trim_end()).unwrap();
        let text = |key: &str| json.get(key).and_then(Json::as_str).map(String::from);
        assert_eq!(text("ts").as_deref(), Some("2026-12-04T08:12:03.512Z"));
        assert_eq!(json.get("pane"), Some(&Json::Int(3)));
        assert_eq!(text("source").as_deref(), Some("agent"));
        assert_eq!(text("cmd").as_deref(), Some("export GITHUB_TOKEN=*** && cargo test"), "never the secret");
        assert_eq!(text("cwd").as_deref(), Some("/work/b/fix-auth"));
        assert_eq!((json.get("exit"), json.get("duration_ms")), (Some(&Json::Int(0)), Some(&Json::Int(72_514))));
        assert_eq!(json.get("git_sha_after"), Some(&Json::Null), "unknown is null");
        let keys: Vec<&str> = match &json {
            Json::Object(fields) => fields.iter().map(|(key, _)| key.as_str()).collect(),
            _ => unreachable!(),
        };
        assert_eq!(
            keys,
            ["ts", "pane", "source", "cmd", "cwd", "exit", "duration_ms", "git_sha_before", "git_sha_after", "result"]
        );
        assert_eq!(text("result").as_deref(), Some("41 passed"));
        let read = Entry::from_line(&line).unwrap();
        assert_eq!(read.command, "export GITHUB_TOKEN=*** && cargo test");
        assert_eq!(read, Entry { command: read.command.clone(), ..entry("") });
        assert_eq!(Entry::from_line("not json"), None);
        // A line from before results: none said.
        let before = line.replace(r#","result":"41 passed""#, "");
        assert_eq!(Entry::from_line(&before).map(|entry| entry.result), Some(None));
    }

    #[test]
    fn a_long_command_is_kept_to_its_first_four_kib() {
        let long = format!("echo {}", "\\u{e9}".repeat(MAX_COMMAND));
        let read = Entry::from_line(&entry(&long).to_line()).unwrap();
        assert!(read.command.len() <= MAX_COMMAND && read.command.starts_with("echo \\u{e9}"));
    }

    #[test]
    fn a_task_s_log_is_in_the_vault_s_own_folder() {
        let task = TaskId::parse("fix-auth").unwrap();
        assert_eq!(path(Path::new("/v"), &task), Path::new("/v/.atelier/log/fix-auth.jsonl"));
    }
}
