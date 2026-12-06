//! What a task's shell panes showed, kept on this Mac when Atelier quits so they come back with it
//! (decisions.md §6 Space). Never in the vault, so never in git: a terminal shows secrets. Under
//! Atelier's folder, readable only by you, a folder per task keyed by its vault's path.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::task::TaskId;

/// The most read back of one pane: its history's bound, with room.
pub const MAX_BYTES: u64 = 17 * 1024 * 1024;

/// Where a task's panes' histories are kept: `<support>/histories/<vault key>/<task>/`.
pub fn dir(support: &Path, vault: &Path, task: &TaskId) -> PathBuf {
    // FNV-1a over the vault's path: a short name the same each launch, the path never spelt out.
    let key =
        vault.as_os_str().as_encoded_bytes().iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    support.join("histories").join(format!("{key:016x}")).join(task.to_string())
}

/// Keeps `panes` (their numbers and histories) as the task's, and only them: a pane closed since,
/// or that kept nothing, leaves no file. Each written aside then moved into place.
pub fn keep(dir: &Path, panes: &[(u64, Vec<u8>)]) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    let kept: Vec<&(u64, Vec<u8>)> = panes.iter().filter(|(_, history)| !history.is_empty()).collect();
    if kept.is_empty() {
        return forget(dir);
    }
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    for (pane, history) in &kept {
        let (path, aside) = (dir.join(pane.to_string()), dir.join(format!("{pane}.part")));
        let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&aside)?;
        io::Write::write_all(&mut file, history)?;
        std::fs::rename(&aside, &path)?;
    }
    let names: Vec<String> = kept.iter().map(|(pane, _)| pane.to_string()).collect();
    for entry in std::fs::read_dir(dir)?.flatten() {
        if !names.iter().any(|name| entry.file_name() == name.as_str()) {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// The task's kept histories by pane, with when each was kept; none when nothing is kept.
pub fn load(dir: &Path) -> HashMap<u64, (Vec<u8>, SystemTime)> {
    load_where(dir, |_| true)
}

/// Each pane's kept history, unread: its pane, size and when it was kept.
pub fn listed(dir: &Path) -> Vec<(u64, u64, SystemTime)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Some(pane) = entry.file_name().to_str().and_then(|name| name.parse::<u64>().ok()) else { continue };
        if let Ok(metadata) = entry.metadata()
            && let Ok(kept) = metadata.modified()
        {
            found.push((pane, metadata.len(), kept));
        }
    }
    found
}

/// As `load`, only the panes `wanted` says.
pub fn load_where(dir: &Path, wanted: impl Fn(u64) -> bool) -> HashMap<u64, (Vec<u8>, SystemTime)> {
    let mut found = HashMap::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Some(pane) = entry.file_name().to_str().and_then(|name| name.parse::<u64>().ok()) else { continue };
        if !wanted(pane) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else { continue };
        if metadata.len() > MAX_BYTES {
            continue;
        }
        if let (Ok(history), Ok(kept)) = (std::fs::read(entry.path()), metadata.modified()) {
            found.insert(pane, (history, kept));
        }
    }
    found
}

/// A kept history as lines of text, its colours and styles taken out: what search reads of a pane
/// whose space is closed.
pub fn text(history: &[u8]) -> Vec<String> {
    if history.is_empty() {
        return Vec::new();
    }
    let mut plain = Vec::with_capacity(history.len());
    let mut at = 0;
    while at < history.len() {
        match history[at] {
            // `ESC [ … m` and any other CSI: its parameters, then its final byte.
            0x1b if history.get(at + 1) == Some(&b'[') => {
                at += 2;
                while at < history.len() && !(0x40..=0x7e).contains(&history[at]) {
                    at += 1;
                }
                at += 1;
            }
            0x1b => at += 2,
            byte => {
                plain.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&plain).split("\r\n").map(String::from).collect()
}

/// Forgets the task's histories: the task is gone.
pub fn forget(dir: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// What a pane starts with: its history, then a quiet line saying it was restored and when, the
/// program's first prompt below it.
pub fn restored(history: &[u8], age: Duration) -> Vec<u8> {
    if history.is_empty() {
        return Vec::new();
    }
    let mut bytes = history.to_vec();
    bytes.extend_from_slice(format!("\r\n\x1b[0;2mrestored \u{b7} {}\x1b[0m\r\n", crate::date::ago(age)).as_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("atelier-histories-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_task_s_histories_are_under_atelier_s_folder_one_folder_per_vault_and_task() {
        let task = TaskId::parse("drag-cards").unwrap();
        let one = dir(Path::new("/s"), Path::new("/Users/me/vault"), &task);
        let other = dir(Path::new("/s"), Path::new("/Users/me/work-vault"), &task);
        assert!(one.starts_with("/s/histories") && one.ends_with("drag-cards"), "{one:?}");
        assert_ne!(one, other, "two vaults' tasks of the same name kept apart");
        assert_eq!(one, dir(Path::new("/s"), Path::new("/Users/me/vault"), &task), "the same each launch");
    }

    #[test]
    fn kept_histories_come_back_only_the_panes_kept_last_and_only_for_you() {
        let root = temp("keep");
        let task_dir = root.join("histories/v/t");
        keep(&task_dir, &[(0, b"zero".to_vec()), (3, b"three".to_vec())]).unwrap();
        let back = load(&task_dir);
        assert_eq!(back.len(), 2);
        assert_eq!(back[&3].0, b"three");
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&task_dir.join("3")), 0o600, "a file only you read");
        assert_eq!(mode(&task_dir), 0o700);
        keep(&task_dir, &[(3, b"three again".to_vec())]).unwrap();
        let back = load(&task_dir);
        assert_eq!(back.keys().collect::<Vec<_>>(), [&3], "pane 0 closed since: gone");
        assert_eq!(back[&3].0, b"three again");
        keep(&task_dir, &[]).unwrap();
        assert!(load(&task_dir).is_empty());
        keep(&task_dir, &[(1, b"one".to_vec())]).unwrap();
        forget(&task_dir).unwrap();
        assert!(!task_dir.exists(), "the task gone: its histories too");
        assert!(load(&root.join("never")).is_empty(), "nothing kept: nothing");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_kept_history_reads_as_its_lines_without_their_colours() {
        let history =
            "\x1b[0;1;31mred\x1b[0m line\r\n\r\n\x1b[0;38;2;1;2;3mrgb\x1b[0m \u{e9}t\u{e9}\r\nlast".as_bytes();
        assert_eq!(text(history), ["red line", "", "rgb \u{e9}t\u{e9}", "last"]);
        assert!(text(b"").is_empty());
    }

    #[test]
    fn a_restored_pane_says_so_under_what_it_showed() {
        let bytes = restored(b"old output", Duration::from_secs(3 * 3600));
        assert_eq!(String::from_utf8(bytes).unwrap(), "old output\r\n\x1b[0;2mrestored \u{b7} 3h ago\x1b[0m\r\n");
        assert!(restored(b"", Duration::ZERO).is_empty(), "nothing kept: nothing said");
    }
}
