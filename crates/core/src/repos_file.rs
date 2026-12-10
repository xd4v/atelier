//! The vault's `repos.yml`: how each repo's copy is set up for a task (`docs/plans/repo-setup.md`).
//!
//! ```yaml
//! github.com/me/b:
//!   setup:
//!     - ln -sf "$MAIN_CHECKOUT/.env" .env
//!     - npm install
//! ```

use crate::board::{Hook, hooks_of};
use crate::task::EditError;
use crate::task::frontmatter::{self, Value, scalar_text};
use crate::text::{line_ending, lines_from, splice};
use crate::yaml::{self, Entry, Layout, Node, ParseError, error};

/// Where it is in a vault: at its root, beside `boards/`.
pub const FILE: &str = "repos.yml";

/// `repos.yml` as read: each repo it names (normalized, as a task's `repos:` is), in order, with
/// its setup commands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Repos {
    pub repos: Vec<(String, Vec<Hook>)>,
    /// What is left out, each with its line and why (a key that names no repo, a hook with no
    /// `cmd`): said, the rest kept.
    pub bad: Vec<(usize, String)>,
}

impl Repos {
    pub fn from_raw(raw: &str) -> Result<Repos, ParseError> {
        let lines: Vec<_> = lines_from(raw, 0).enumerate().map(|(i, line)| (i + 1, line)).collect();
        let mut repos = Repos::default();
        for entry in yaml::parse_config(&lines)? {
            let Some(repo) = crate::task_folder::normalize(&entry.key) else {
                repos.bad.push((entry.line, format!("`{}` is not a repo, like github.com/org/name", entry.key)));
                continue;
            };
            let setup = match entry.value {
                Node::Map(keys) => match keys.into_iter().find(|key| key.key == "setup") {
                    Some(setup) => hooks_of(setup.value, &mut repos.bad)
                        .ok_or_else(|| error(setup.line, "a repo's setup is a list of commands"))?,
                    None => Vec::new(),
                },
                Node::Text(text) if text.is_empty() => Vec::new(),
                _ => {
                    let why = format!("`{}`: its commands go under `setup:`, one per line", entry.key);
                    repos.bad.push((entry.line, why));
                    Vec::new()
                }
            };
            repos.repos.push((repo, setup));
        }
        Ok(repos)
    }

    /// `repo`'s setup commands, in order; none for a repo not in the file.
    pub fn setup_of(&self, repo: &str) -> &[Hook] {
        let Some(repo) = crate::task_folder::normalize(repo) else { return &[] };
        self.repos.iter().find(|(named, _)| *named == repo).map_or(&[], |(_, setup)| setup)
    }
}

/// The vault at `root`'s `repos.yml` as read; none there reads as empty. Disk: off the UI thread.
pub fn load(root: &std::path::Path) -> Result<Repos, String> {
    Repos::from_raw(&raw_at(root)?).map_err(|e| format!("{FILE} cannot be read: {e}"))
}

/// Lists `repo` in the vault at `root`'s `repos.yml` (`with_repo`), made when it is not there.
/// Written only when it changes. Disk: off the UI thread.
pub fn add_repo(root: &std::path::Path, repo: &str) -> Result<(), String> {
    rewrite(root, |raw| with_repo(raw, repo))
}

/// Adds `cmd` to `repo`'s setup in the vault at `root`'s `repos.yml` (`with_setup`), made when it
/// is not there. Written only when it changes. Disk.
pub fn add_setup(root: &std::path::Path, repo: &str, cmd: &str) -> Result<(), String> {
    rewrite(root, |raw| with_setup(raw, repo, cmd))
}

/// The file at `root` as `edit` makes it, written only when that changes it.
fn rewrite(root: &std::path::Path, edit: impl FnOnce(&str) -> Result<String, EditError>) -> Result<(), String> {
    let raw = raw_at(root)?;
    let edited = edit(&raw).map_err(|e| e.to_string())?;
    if edited == raw {
        return Ok(());
    }
    crate::fs::write_atomic(&root.join(FILE), edited.as_bytes()).map_err(|e| format!("cannot write {FILE}: {e}"))
}

/// The file's text; empty when it is not there.
fn raw_at(root: &std::path::Path) -> Result<String, String> {
    match std::fs::read_to_string(root.join(FILE)) {
        Ok(raw) => Ok(raw),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("cannot read {FILE}: {e}")),
    }
}

/// The vault at `root`'s `repos.yml`, to be edited by hand: made when it is not there, saying how
/// a repo's setup is written, so the file opened never leaves you guessing. Disk: off the UI thread.
pub fn file_to_edit(root: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let path = root.join(FILE);
    match crate::fs::write_new(&path, HOW.as_bytes()) {
        // There already, or written meanwhile: that one is edited.
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(format!("cannot make {FILE}: {e}")),
        _ => Ok(path),
    }
}

/// What a new `repos.yml` says: how a repo's setup is written.
const HOW: &str = "# How each repo's copy is set up when a task makes one: its commands run in the copy, in order,
# before your eyes. $MAIN_CHECKOUT is your own checkout of the repo on this Mac.
#
# github.com/org/api:
#   setup:
#     - ln -sf \"$MAIN_CHECKOUT/.env\" .env
#     - npm install
";

/// `raw` listing `repo`: a bare entry (`github.com/me/b:`) appended when the file does not name
/// it yet, however it is written there; unchanged otherwise. What the ⌘N sheet writes for the repo
/// you pick, so the file fills itself.
pub fn with_repo(raw: &str, repo: &str) -> Result<String, EditError> {
    let (repos, repo) = (read(raw)?, named(repo)?);
    if repos.repos.iter().any(|(named, _)| *named == repo) {
        return Ok(raw.to_string());
    }
    let eol = line_ending(raw);
    let mut expected = repos.repos;
    expected.push((repo.clone(), Vec::new()));
    verified(format!("{}{repo}:{eol}", ended(raw)), &expected)
}

/// `raw` with `cmd` last in `repo`'s setup, the rest of the file as it was: under its `setup:`,
/// as its items are written; a `setup:` made under a repo without one; the repo appended when the
/// file does not name it. Unchanged when the setup has it already ("Link it" twice).
pub fn with_setup(raw: &str, repo: &str, cmd: &str) -> Result<String, EditError> {
    let (repos, repo) = (read(raw)?, named(repo)?);
    let setup = repos.repos.iter().find(|(named, _)| *named == repo).map(|(_, setup)| setup.clone());
    if setup.as_ref().is_some_and(|setup| setup.iter().any(|hook| hook.cmd == cmd)) {
        return Ok(raw.to_string());
    }
    let mut expected = repos.repos.clone();
    let hook = Hook { name: None, cmd: cmd.to_string() };
    match expected.iter_mut().find(|(named, _)| *named == repo) {
        Some((_, setup)) => setup.push(hook),
        None => expected.push((repo.clone(), vec![hook])),
    }
    let eol = line_ending(raw);
    let item = scalar_text(cmd, false);
    let top = yaml::parse_config(&numbered(raw)).map_err(|e| invalid(&e))?;
    let Some(entry) = top.iter().find(|entry| crate::task_folder::normalize(&entry.key).as_ref() == Some(&repo)) else {
        // Not named: appended, with its setup.
        return verified(format!("{}{repo}:{eol}  setup:{eol}    - {item}{eol}", ended(raw)), &expected);
    };
    let children = match &entry.value {
        Node::Map(children) => children.as_slice(),
        _ => &[],
    };
    let text = match children.iter().find(|child| child.key == "setup") {
        // Its items as they are written: one more, at their indent.
        Some(setup) if matches!(setup.layout, Layout::Block { .. }) => {
            let Layout::Block { indent } = &setup.layout else { unreachable!() };
            insert_lines(raw, setup.span.end, &format!("{indent}- {item}{eol}"))
        }
        // On one line: the list there, one longer.
        Some(setup) => {
            let mut cmds: Vec<String> = setup_cmds(setup);
            cmds.push(cmd.to_string());
            frontmatter::replace(raw, "setup", &setup.span, &setup.layout, &Value::List(cmds))
        }
        // None: one, under its keys at theirs, or two spaces in.
        None => {
            let indent = children.first().map_or("  ".to_string(), |child| indent_of(raw, &child.span));
            insert_lines(raw, entry.span.end, &format!("{indent}setup:{eol}{indent}  - {item}{eol}"))
        }
    };
    verified(text, &expected)
}

/// The commands of a `setup:` written on its line (`[a, b]`, or one).
fn setup_cmds(setup: &Entry) -> Vec<String> {
    match &setup.value {
        Node::List(cmds) => cmds.clone(),
        Node::Text(cmd) if !cmd.is_empty() => vec![cmd.clone()],
        _ => Vec::new(),
    }
}

/// `raw` with `lines` at `at`, the end of an entry: on a line of their own, the file's last line
/// ended first when it is not.
fn insert_lines(raw: &str, at: usize, lines: &str) -> String {
    let joined = if at == 0 || raw[..at].ends_with('\n') { "" } else { line_ending(raw) };
    splice(raw, at..at, &format!("{joined}{lines}"))
}

/// The spaces a line starts with, the line holding `span`'s start.
fn indent_of(raw: &str, span: &std::ops::Range<usize>) -> String {
    let start = raw[..span.start].rfind('\n').map_or(0, |at| at + 1);
    raw[start..].chars().take_while(|c| *c == ' ').collect()
}

/// `raw`, its last line ended, to append to.
fn ended(raw: &str) -> String {
    let joined = if raw.is_empty() || raw.ends_with('\n') { "" } else { line_ending(raw) };
    format!("{raw}{joined}")
}

fn numbered(text: &str) -> Vec<(usize, crate::text::Line<'_>)> {
    lines_from(text, 0).enumerate().map(|(i, line)| (i + 1, line)).collect()
}

fn read(raw: &str) -> Result<Repos, EditError> {
    Repos::from_raw(raw).map_err(|e| invalid(&e))
}

fn invalid(e: &ParseError) -> EditError {
    EditError::Invalid(format!("{FILE} cannot be read: {e}"))
}

fn named(repo: &str) -> Result<String, EditError> {
    crate::task_folder::normalize(repo).ok_or_else(|| EditError::Invalid(format!("`{repo}` is not a repo")))
}

/// `text`, once its repos read back as `expected`: an edit never changes more than it says.
fn verified(text: String, expected: &[(String, Vec<Hook>)]) -> Result<String, EditError> {
    match Repos::from_raw(&text) {
        Ok(repos) if repos.repos == expected => Ok(text),
        Ok(_) => Err(EditError::Unverified(format!("{FILE} would not read back as the edit says"))),
        Err(e) => Err(EditError::Unverified(format!("{FILE} would not read back: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmds(hooks: &[Hook]) -> Vec<&str> {
        hooks.iter().map(|hook| hook.cmd.as_str()).collect()
    }

    #[test]
    fn reads_each_repo_s_setup_in_order() {
        let raw = "# how a task's copy is set up\ngithub.com/me/a:\n  setup:\n    - ln -sf \"$MAIN_CHECKOUT/secrets.yml\" secrets.yml\ngithub.com/me/b:\n  setup:\n    - name: link the env\n      cmd: ln -sf \"$MAIN_CHECKOUT/.env\" .env\n    - npm install\n";
        let repos = Repos::from_raw(raw).unwrap();
        assert_eq!(cmds(repos.setup_of("github.com/me/a")), ["ln -sf \"$MAIN_CHECKOUT/secrets.yml\" secrets.yml"]);
        assert_eq!(cmds(repos.setup_of("github.com/me/b")), ["ln -sf \"$MAIN_CHECKOUT/.env\" .env", "npm install"]);
        assert_eq!(repos.setup_of("github.com/me/b")[0].title(), "link the env");
        let named: Vec<_> = repos.repos.iter().map(|(repo, _)| repo.as_str()).collect();
        assert_eq!(named, ["github.com/me/a", "github.com/me/b"], "in the file's order");
    }

    #[test]
    fn a_setup_command_may_be_several_lines() {
        let raw = "github.com/me/b:\n  setup:\n    - |\n      test -f .env ||\n        ln -sf \"$MAIN_CHECKOUT/.env\" .env\n    - npm install\n";
        let repos = Repos::from_raw(raw).unwrap();
        let link = "test -f .env ||\n  ln -sf \"$MAIN_CHECKOUT/.env\" .env\n";
        assert_eq!(cmds(repos.setup_of("github.com/me/b")), [link, "npm install"]);
        let added = with_setup(raw, "github.com/me/b", "make").unwrap();
        assert_eq!(added, format!("{raw}    - make\n"), "the block as it was");
    }

    #[test]
    fn a_repo_is_found_however_it_is_written() {
        let repos = Repos::from_raw("https://github.com/me/b.git:\n  setup: [npm install]\n").unwrap();
        assert_eq!(cmds(repos.setup_of("github.com/me/b")), ["npm install"]);
        assert_eq!(cmds(repos.setup_of("git@github.com:me/b.git")), ["npm install"]);
    }

    #[test]
    fn a_bare_repo_or_one_missing_has_no_setup() {
        let repos = Repos::from_raw("github.com/me/b:\n").unwrap();
        assert_eq!(repos.repos, [("github.com/me/b".to_string(), vec![])], "listed, nothing to run");
        assert!(repos.setup_of("github.com/me/other").is_empty());
        assert_eq!(Repos::from_raw("").unwrap(), Repos::default(), "an empty file");
    }

    #[test]
    fn a_repo_picked_is_listed_once_at_the_end() {
        assert_eq!(with_repo("", "github.com/me/b").unwrap(), "github.com/me/b:\n");
        let raw = "# ours\ngithub.com/me/a:\n  setup: [x]";
        assert_eq!(with_repo(raw, "github.com/me/b").unwrap(), format!("{raw}\ngithub.com/me/b:\n"));
        let crlf = "github.com/me/a:\r\n";
        assert_eq!(with_repo(crlf, "github.com/me/b").unwrap(), "github.com/me/a:\r\ngithub.com/me/b:\r\n");
        let spelled = "https://github.com/me/b.git:\n  setup: [x]\n";
        assert_eq!(with_repo(spelled, "github.com/me/b").unwrap(), spelled, "named already, another way");
        assert!(with_repo("github.com/me/a: [\n", "github.com/me/b").is_err(), "a file that does not read");
    }

    #[test]
    fn a_setup_line_goes_last_in_its_repo_s_setup_the_rest_untouched() {
        let link = "ln -sf \"$MAIN_CHECKOUT/.env\" .env";
        // A bare repo, between two others.
        let raw = "github.com/me/a:\n  setup: [x]\ngithub.com/me/b:\ngithub.com/me/c:\n";
        let want =
            format!("github.com/me/a:\n  setup: [x]\ngithub.com/me/b:\n  setup:\n    - {link}\ngithub.com/me/c:\n");
        assert_eq!(with_setup(raw, "github.com/me/b", link).unwrap(), want);
        // Its items, as they are written: a named hook kept, the comment kept.
        let raw = "github.com/me/b:   # the api\n   setup:\n   - name: deps\n     cmd: npm install\n";
        let want = format!("{raw}   - {link}\n");
        assert_eq!(with_setup(raw, "github.com/me/b", link).unwrap(), want);
        // A list on one line stays on one line.
        let raw = "github.com/me/b:\n  setup: [npm install]\n";
        let want = format!("github.com/me/b:\n  setup: [npm install, {link}]\n");
        assert_eq!(with_setup(raw, "github.com/me/b", link).unwrap(), want);
        // Keys but no setup: one, under them, at their indent.
        let raw = "github.com/me/b:\n    later: yes\n";
        let want = format!("github.com/me/b:\n    later: yes\n    setup:\n      - {link}\n");
        assert_eq!(with_setup(raw, "github.com/me/b", link).unwrap(), want);
        // The file's last line not ended: ended first.
        let want = format!("github.com/me/b:\n  setup:\n    - {link}\n");
        assert_eq!(with_setup("github.com/me/b:", "github.com/me/b", link).unwrap(), want);
        // Not named: appended.
        let want = format!("github.com/me/a:\ngithub.com/me/b:\n  setup:\n    - {link}\n");
        assert_eq!(with_setup("github.com/me/a:\n", "github.com/me/b", link).unwrap(), want);
    }

    #[test]
    fn a_setup_line_it_has_already_changes_nothing() {
        let raw = "github.com/me/b:\n  setup:\n    - npm install\n";
        assert_eq!(with_setup(raw, "github.com/me/b", "npm install").unwrap(), raw);
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("atelier-repos-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_repo_added_on_disk_makes_the_file_and_lists_it_once() {
        let root = temp("add");
        assert_eq!(load(&root).unwrap(), Repos::default(), "no file yet");
        add_repo(&root, "git@github.com:me/b.git").unwrap();
        add_repo(&root, "github.com/me/b").unwrap();
        assert_eq!(std::fs::read_to_string(root.join(FILE)).unwrap(), "github.com/me/b:\n", "once, normalized");
        assert_eq!(load(&root).unwrap().repos, [("github.com/me/b".to_string(), vec![])]);
        // Listed already: nothing written (a folder that cannot be written to is no trouble).
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
        let again = add_repo(&root, "github.com/me/b");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(again, Ok(()));
        std::fs::write(root.join(FILE), "github.com/me/b: [\n").unwrap();
        assert!(add_repo(&root, "github.com/me/c").is_err(), "a file that does not read is left alone, said");
        assert!(load(&root).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_setup_line_added_on_disk_makes_the_file_and_is_written_once() {
        let root = temp("setup");
        add_setup(&root, "github.com/me/b", "npm install").unwrap();
        add_setup(&root, "github.com/me/b", "npm install").unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join(FILE)).unwrap(),
            "github.com/me/b:\n  setup:\n    - npm install\n"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_file_to_edit_is_made_saying_how_a_setup_is_written_and_kept_once_there() {
        let root = temp("edit");
        let path = file_to_edit(&root).unwrap();
        assert_eq!(path, root.join(FILE));
        let made = std::fs::read_to_string(&path).unwrap();
        assert!(made.lines().all(|line| line.starts_with('#')), "only words: no repo, nothing to run\n{made}");
        assert!(made.contains("$MAIN_CHECKOUT"), "how a file is linked\n{made}");
        assert_eq!(Repos::from_raw(&made).unwrap(), Repos::default(), "it reads");
        std::fs::write(&path, "github.com/me/b:\n").unwrap();
        file_to_edit(&root).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "github.com/me/b:\n", "yours, untouched");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_cannot_be_used_is_said_and_the_rest_kept() {
        let raw = "notes:\n  setup: [x]\ngithub.com/me/b:\n  later: yes\n  setup:\n    - name: no command\n    - npm install\n";
        let repos = Repos::from_raw(raw).unwrap();
        assert_eq!(cmds(repos.setup_of("github.com/me/b")), ["npm install"], "an unknown key ignored");
        let lines: Vec<_> = repos.bad.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [1, 6], "{:?}", repos.bad);
        assert!(Repos::from_raw("github.com/me/b:\n  setup:\n    deep: x\n").is_err(), "setup is a list");
        // A command beside the repo, not under `setup:`: said, never run as a setup.
        let beside = Repos::from_raw("github.com/me/b: npm install\n").unwrap();
        assert_eq!(beside.repos, [("github.com/me/b".to_string(), vec![])]);
        assert_eq!(beside.bad.len(), 1, "{:?}", beside.bad);
        assert!(beside.bad[0].1.contains("setup:"), "{:?}", beside.bad);
    }
}
