//! What the app bundles: its icons, and JetBrains Mono (§16, SIL Open Font License 1.1, see
//! `assets/fonts/OFL.txt`).

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

/// The two weights the type system uses: 400 and 600.
pub const FONTS: [&[u8]; 2] = [
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-SemiBold.ttf"),
];

const ICONS: [(&str, &[u8]); 6] = [
    ("icons/sidebar.svg", include_bytes!("../assets/icons/sidebar.svg")),
    ("icons/plus.svg", include_bytes!("../assets/icons/plus.svg")),
    ("icons/settings.svg", include_bytes!("../assets/icons/settings.svg")),
    ("icons/file.svg", include_bytes!("../assets/icons/file.svg")),
    // A tab's `+` and close (`atelier-tabs`), drawn heavier than the 1.2 px of the others.
    ("icons/tab-plus.svg", include_bytes!("../assets/icons/tab-plus.svg")),
    ("icons/close.svg", include_bytes!("../assets/icons/close.svg")),
];

/// Icons by path, compiled into the binary: nothing to find on disk at run time.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().filter(|(name, _)| name.starts_with(path)).map(|(name, _)| (*name).into()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_loads_and_nothing_else_does() {
        for (name, _) in ICONS {
            assert!(Assets.load(name).unwrap().is_some_and(|svg| svg.starts_with(b"<svg")), "{name}");
        }
        assert!(Assets.load("icons/missing.svg").unwrap().is_none());
        assert_eq!(Assets.list("icons/").unwrap().len(), ICONS.len());
    }

    #[test]
    fn the_fonts_are_truetype() {
        for font in FONTS {
            assert_eq!(&font[..4], &[0, 1, 0, 0]);
        }
    }
}
