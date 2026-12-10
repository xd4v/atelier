//! What the app bundles: its icons, and JetBrains Mono (§16, SIL Open Font License 1.1, see
//! `assets/fonts/OFL.txt`).

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

/// The two weights the type system uses, 400 and 600, each upright and italic: a terminal's
/// program asks for italic (pi's markdown, an editor's comments), and with no face for it, it is
/// drawn upright.
pub const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-SemiBold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-SemiBoldItalic.ttf"),
];

/// The app's icon, the Cell (decisions.md §2), as the bundle will carry it: every size, the
/// small ones hand-tuned, so macOS picks the right one wherever it draws it.
pub const APP_ICON: &[u8] = include_bytes!("../icon/AppIcon.icns");

const ICONS: [(&str, &[u8]); 10] = [
    ("icons/sidebar.svg", include_bytes!("../assets/icons/sidebar.svg")),
    ("icons/plus.svg", include_bytes!("../assets/icons/plus.svg")),
    ("icons/settings.svg", include_bytes!("../assets/icons/settings.svg")),
    ("icons/file.svg", include_bytes!("../assets/icons/file.svg")),
    // A tab's close (`atelier-tabs`), drawn heavier than the 1.2 px of the others.
    ("icons/close.svg", include_bytes!("../assets/icons/close.svg")),
    // The vault switcher's (`atelier-vault-menu`), and a column's `···` (`atelier-board-column-menu`).
    ("icons/chevron-down.svg", include_bytes!("../assets/icons/chevron-down.svg")),
    ("icons/chevron-up.svg", include_bytes!("../assets/icons/chevron-up.svg")),
    ("icons/more.svg", include_bytes!("../assets/icons/more.svg")),
    // The task file's edit and preview (`atelier-space`, `atelier-review`).
    ("icons/edit.svg", include_bytes!("../assets/icons/edit.svg")),
    ("icons/preview.svg", include_bytes!("../assets/icons/preview.svg")),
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
    fn italic_is_drawn_in_its_own_face_at_both_weights() {
        // David, 9 December 2026: pi's *italic* came out upright, no italic face to draw it in. The
        // real text system: the test platform's has one face for everything.
        use crate::theme::text;
        use gpui::FontStyle::{Italic, Normal};
        use gpui::PlatformTextSystem;
        let system = gpui_apple::AppleTextSystem::new();
        system.add_fonts(FONTS.map(Cow::Borrowed).to_vec()).unwrap();
        let face = |weight, style| system.font_id(&gpui::Font { weight, style, ..gpui::font(text::FAMILY) }).unwrap();
        for weight in [text::REGULAR, text::SEMIBOLD] {
            assert_ne!(face(weight, Italic), face(weight, Normal), "{weight:?}");
        }
        assert_ne!(face(text::REGULAR, Italic), face(text::SEMIBOLD, Italic));
    }

    #[test]
    fn the_fonts_are_truetype() {
        for font in FONTS {
            assert_eq!(&font[..4], &[0, 1, 0, 0]);
        }
    }

    #[test]
    fn the_app_icon_holds_every_size_from_16_to_1024() {
        let be = |bytes: &[u8]| u32::from_be_bytes(bytes.try_into().unwrap()) as usize;
        assert_eq!(&APP_ICON[..4], b"icns");
        assert_eq!(be(&APP_ICON[4..8]), APP_ICON.len(), "whole");
        let mut kinds = Vec::new();
        let mut at = 8;
        while at < APP_ICON.len() {
            kinds.push(std::str::from_utf8(&APP_ICON[at..at + 4]).unwrap());
            at += be(&APP_ICON[at + 4..at + 8]);
        }
        // 16 and 32 pt, each drawn on its own pixel grid (icon/README.md), through 512 pt at 2x.
        // `iconutil` stores 16 and 32 px as PNG (`icp4`, `icp5`) or as ARGB (`ic04`, `ic05`),
        // depending on the macOS that ran it.
        for kinds_of_a_size in [
            &["icp4", "ic04"][..],
            &["icp5", "ic05"],
            &["ic07"],
            &["ic08"],
            &["ic09"],
            &["ic10"],
            &["ic11"],
            &["ic12"],
            &["ic13"],
            &["ic14"],
        ] {
            assert!(kinds_of_a_size.iter().any(|kind| kinds.contains(kind)), "{kinds_of_a_size:?} in {kinds:?}");
        }
    }

    #[test]
    fn every_icon_drawn_is_in_the_binary() {
        // An icon not listed draws nothing, without a word: each file in the folder is listed.
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
        for file in std::fs::read_dir(folder).unwrap() {
            let name = format!("icons/{}", file.unwrap().file_name().to_string_lossy());
            assert!(Assets.load(&name).unwrap().is_some(), "{name} is not in ICONS");
        }
    }
}
