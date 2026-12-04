//! The app's icon in the Dock and in ⌘-Tab (decisions.md §2), set at launch so a development build,
//! a bare binary with no bundle, shows the Grille instead of macOS's generic `exec`. A bundled build
//! carries the same `AppIcon.icns` and shows it before launch too.

use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::NSData;

use crate::assets::APP_ICON;

/// Sets the app's icon from the one compiled in. Once, at launch, on the main thread.
pub fn set() {
    let Some(main_thread) = MainThreadMarker::new() else { return };
    let data = NSData::with_bytes(APP_ICON);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        // Compiled in and checked by a test: only a macOS that no longer reads icns gets here, and
        // then the Dock shows the generic icon, as before.
        eprintln!("atelier: macOS could not read the app icon");
        return;
    };
    // SAFETY: a valid image, set on the main thread as AppKit requires.
    unsafe { NSApplication::sharedApplication(main_thread).setApplicationIconImage(Some(&image)) };
}
