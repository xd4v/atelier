//! A development `oyez.app` (`docs/plans/dev-bundle.md`): the app and `oyez` side by side, its
//! icon and `Info.plist`, signed ad hoc so macOS gives it what it gives an app (notifications).
//! Not for anyone else's Mac: that is M6.1's signing and notarization.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Its identifier: development only. The release's comes with the domain (M6.3), in M6.1.
pub const IDENTIFIER: &str = "local.oyez.dev";
pub const NAME: &str = "oyez";
/// The app's binary, which macOS launches; the command, `oyez`, sits beside it.
pub const EXECUTABLE: &str = "oyez-app";
/// GPUI's floor.
pub const MINIMUM_MACOS: &str = "10.15.7";

/// The bundle's `Info.plist`, for workspace version `version`.
pub fn info_plist(version: &str) -> String {
    let pairs = [
        ("CFBundleIdentifier", IDENTIFIER),
        ("CFBundleName", NAME),
        ("CFBundleDisplayName", NAME),
        ("CFBundleExecutable", EXECUTABLE),
        ("CFBundleIconFile", "AppIcon"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("LSMinimumSystemVersion", MINIMUM_MACOS),
        ("LSApplicationCategoryType", "public.app-category.developer-tools"),
        ("NSPrincipalClass", "NSApplication"),
    ];
    let mut plist = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
        "<plist version=\"1.0\">\n<dict>\n",
    ));
    for (key, value) in pairs {
        plist.push_str(&format!("\t<key>{key}</key>\n\t<string>{}</string>\n", escaped(value)));
    }
    plist.push_str("\t<key>NSHighResolutionCapable</key>\n\t<true/>\n</dict>\n</plist>\n");
    plist
}

/// Text as XML holds it.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Makes the bundle at `app` from `binaries` (the app's first), `icon` and `plist`: assembled
/// beside it, signed ad hoc and verified, then swapped in, so a failure leaves the old one whole.
pub fn make(app: &Path, binaries: &[&Path], icon: &Path, plist: &str) -> Result<(), String> {
    let part = app.with_extension("app.part");
    let _ = std::fs::remove_dir_all(&part);
    if let Err(why) = assemble(&part, binaries, icon, plist).and_then(|()| sign(&part, binaries)) {
        let _ = std::fs::remove_dir_all(&part);
        return Err(why);
    }
    // The old one goes only once the new one is whole and signed.
    if app.exists() {
        std::fs::remove_dir_all(app).map_err(|e| format!("{}: {e}", app.display()))?;
    }
    std::fs::rename(&part, app).map_err(|e| format!("{}: {e}", app.display()))
}

/// Copies the bundle `app` into `folder` (`/Applications`), keeping its signature (`ditto`): beside
/// the one there, then swapped in, so a failure leaves the old one whole. Where it went.
pub fn install(app: &Path, folder: &Path) -> Result<PathBuf, String> {
    let name = app.file_name().ok_or_else(|| format!("{} is no bundle", app.display()))?;
    let installed = folder.join(name);
    let part = installed.with_extension("app.part");
    let _ = std::fs::remove_dir_all(&part);
    let copied = Command::new("ditto").arg(app).arg(&part).output().map_err(|e| format!("ditto: {e}"))?;
    if !copied.status.success() {
        let _ = std::fs::remove_dir_all(&part);
        return Err(format!("ditto {}: {}", part.display(), String::from_utf8_lossy(&copied.stderr).trim()));
    }
    // The old one goes only once the new one is whole.
    if installed.exists() {
        std::fs::remove_dir_all(&installed).map_err(failed(&installed))?;
    }
    std::fs::rename(&part, &installed).map_err(failed(&installed))?;
    Ok(installed)
}

/// An IO error, said with the path it was about.
fn failed(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

fn assemble(part: &Path, binaries: &[&Path], icon: &Path, plist: &str) -> Result<(), String> {
    let contents = part.join("Contents");
    for folder in ["MacOS", "Resources"] {
        std::fs::create_dir_all(contents.join(folder)).map_err(failed(&contents))?;
    }
    for binary in binaries {
        let name = binary.file_name().ok_or_else(|| format!("{} is not a file", binary.display()))?;
        std::fs::copy(binary, contents.join("MacOS").join(name)).map_err(failed(binary))?;
    }
    std::fs::copy(icon, contents.join("Resources/AppIcon.icns")).map_err(failed(icon))?;
    std::fs::write(contents.join("Info.plist"), plist).map_err(failed(&contents))
}

/// Signs ad hoc: the helpers (`oyez`) first, then the app, which seals them; then verifies it.
fn sign(part: &Path, binaries: &[&Path]) -> Result<(), String> {
    let codesign = |args: &[&str], path: &Path| {
        let out = Command::new("codesign").args(args).arg(path).output().map_err(|e| format!("codesign: {e}"))?;
        match out.status.success() {
            true => Ok(()),
            false => Err(format!("codesign {}: {}", path.display(), String::from_utf8_lossy(&out.stderr).trim())),
        }
    };
    let ad_hoc = ["--force", "--sign", "-", "--timestamp=none"];
    for helper in binaries.iter().skip(1).filter_map(|binary| binary.file_name()) {
        codesign(&ad_hoc, &part.join("Contents/MacOS").join(helper))?;
    }
    codesign(&ad_hoc, part)?;
    codesign(&["--verify", "--strict"], part)
}
