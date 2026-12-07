//! What ⌘V puts in a pane when the clipboard holds files or an image rather than text: their
//! paths, as a shell reads them back, so an agent (or a command) at the prompt can open them. An
//! image is saved to a file first.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use std::{fs, io};

use crate::process::output_within;
use crate::quote::shell_word;

/// The image formats every agent reads (an SVG as text): the rest are converted to PNG.
const READ_BY_AGENTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "svg"];

/// How long converting an image may take before it is kept as it is.
const CONVERTING: Duration = Duration::from_secs(10);

/// The folder pasted images are saved in: the system's temporary one, which macOS clears of what
/// has gone unread for three days.
pub fn folder() -> PathBuf {
    std::env::temp_dir().join("atelier-pasted")
}

/// `paths` as one line a shell reads back, each quoted if it must be, and a space after it to go
/// on typing.
pub fn line(paths: &[PathBuf]) -> String {
    paths.iter().map(|path| shell_word(&path.to_string_lossy()) + " ").collect()
}

/// Saves an image pasted as `bytes` of format `extension` in `dir`, named by `id`, its content's
/// hash: the same image pasted twice is one file. A format agents do not read (TIFF, BMP, the
/// formats many Mac apps copy) is converted to PNG with macOS's `sips`; kept as it is if it cannot
/// be. The path to paste.
pub fn save(bytes: &[u8], extension: &str, id: u64, dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let name = format!("pasted-{id:016x}");
    let read = READ_BY_AGENTS.contains(&extension);
    let png = dir.join(format!("{name}.png"));
    if !read && png.exists() {
        return Ok(png);
    }
    let path = dir.join(format!("{name}.{extension}"));
    match crate::fs::write_new(&path, bytes) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    if read {
        return Ok(path);
    }
    // Converted beside it, then put in place whole: a PNG there is always a full one.
    let part = dir.join(format!(".{name}.part.png"));
    let mut sips = Command::new("/usr/bin/sips");
    sips.args(["-s", "format", "png"]).arg(&path).arg("--out").arg(&part);
    let converted = output_within(sips, CONVERTING).ok().flatten().is_some_and(|out| out.status.success());
    if converted && fs::rename(&part, &png).is_ok() {
        // The original only took room: what stays of it, if removing fails, is never pasted.
        let _ = fs::remove_file(&path);
        return Ok(png);
    }
    let _ = fs::remove_file(&part);
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_one_line_quoted_as_a_shell_reads_them_with_a_space_to_type_on() {
        let paths = [PathBuf::from("/tmp/a.png"), PathBuf::from("/Users/me/Screen Shot 1.png")];
        assert_eq!(line(&paths), "/tmp/a.png '/Users/me/Screen Shot 1.png' ");
        assert_eq!(line(&[PathBuf::from("/Users/o'neil/x")]), "'/Users/o'\\''neil/x' ");
    }
}
