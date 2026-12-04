//! Paths as Atelier shows them.

use std::path::Path;

/// A path for reading: under the home folder, with `~`.
pub fn tilde(path: &Path, home: Option<&Path>) -> String {
    // `strip_prefix` compares whole components: `/Users/meg` is not under `/Users/me`.
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_is_said_with_a_tilde() {
        let home = Some(Path::new("/Users/me"));
        assert_eq!(tilde(Path::new("/Users/me/Atelier"), home), "~/Atelier");
        assert_eq!(tilde(Path::new("/Users/me"), home), "~");
        assert_eq!(tilde(Path::new("/Users/meg/Atelier"), home), "/Users/meg/Atelier", "not a prefix of a name");
        assert_eq!(tilde(Path::new("/Volumes/x"), None), "/Volumes/x");
    }
}
