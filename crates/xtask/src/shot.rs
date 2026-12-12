//! `cargo xtask shot <mockup>`: a mockup drawn to a PNG by headless Chrome, in `target/mockups/`
//! (never committed), so an agent can see a design it builds against. Its whole height: Chrome is
//! asked once how tall the page is, then draws it at the window's width.

use std::path::{Path, PathBuf};

/// Where Chrome may be, the first found used.
pub const CHROMES: [&str; 3] = [
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
];

/// The width every mockup is drawn at (the app's default window, `theme::layout::WINDOW_SIZE`),
/// and the least height.
pub const WINDOW: (u32, u32) = (1440, 900);

/// A mockup's file under `mockups/`, named with or without its folder and its `.html`.
pub fn mockup_file(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
    let name = name.strip_suffix(".html").unwrap_or(name);
    format!("{name}.html")
}

/// What measures its own height once drawn, its fonts loaded.
const MEASURE: &str = r#"<script>addEventListener("load",()=>document.fonts.ready.then(()=>document.documentElement.setAttribute("data-shot-height",Math.ceil(document.documentElement.scrollHeight))))</script>"#;

/// The copy of `page` Chrome draws, kept outside `mockups/` so no page reloads for it: its files
/// found in `mockups` (its `<base>`), and its height said once drawn.
pub fn measuring(page: &str, mockups: &Path) -> String {
    let base = format!(r#"<base href="file://{}/">"#, crate::mockups::escape_path(&mockups.to_string_lossy()));
    let lower = page.to_ascii_lowercase();
    let head = lower.find("<head>").map_or(0, |at| at + "<head>".len());
    let body = lower.rfind("</body>").unwrap_or(page.len());
    format!("{}{base}{}{MEASURE}{}", &page[..head], &page[head..body], &page[body..])
}

/// The height the measured page said in the DOM Chrome wrote out, if it finished.
pub fn height_of(dom: &str) -> Option<u32> {
    let after = dom.split_once(r#"data-shot-height=""#)?.1;
    after[..after.find('"')?].parse().ok()
}

/// The first of [`CHROMES`] that `exists`.
pub fn chrome(exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    CHROMES.iter().map(PathBuf::from).find(|path| exists(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mockup_is_named_as_one_likes() {
        for name in ["oyez-board", "oyez-board.html", "mockups/oyez-board.html", "./mockups/oyez-board"] {
            assert_eq!(mockup_file(name), "oyez-board.html", "{name}");
        }
    }

    #[test]
    fn the_copy_measured_finds_its_files_and_says_its_height() {
        let page = measuring("<html><head><title>a</title></head><body>x</body></html>", Path::new("/a b/mockups"));
        assert!(page.starts_with(r#"<html><head><base href="file:///a%20b/mockups/">"#), "{page}");
        let script = page.find("<script>").expect("a script measures");
        assert!(script < page.find("</body>").unwrap());
        assert!(page.contains("data-shot-height"));
    }

    #[test]
    fn a_page_without_a_head_still_finds_its_files() {
        let page = measuring("<p>x</p>", Path::new("/m"));
        assert!(page.starts_with(r#"<base href="file:///m/">"#), "{page}");
    }

    #[test]
    fn the_height_is_read_from_the_page_chrome_wrote() {
        assert_eq!(height_of(r#"<html><body data-shot-height="1834">"#), Some(1834));
        assert_eq!(height_of("<html><body>"), None, "a page that did not finish");
    }

    #[test]
    fn chrome_is_the_first_one_there() {
        assert_eq!(chrome(|_| false), None);
        assert_eq!(chrome(|path| path.to_string_lossy().contains("Chromium")), Some(PathBuf::from(CHROMES[2])));
        assert_eq!(chrome(|_| true), Some(PathBuf::from(CHROMES[0])));
    }
}
