//! A bundle made on a real disk, signed by the real `codesign`, read by the real `plutil`.

use std::path::{Path, PathBuf};
use std::process::Command;

use xtask::bundle::{self, EXECUTABLE};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("oyez-xtask-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A program to stand for a binary: a copy of `true`, named as the bundle wants.
fn binary(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::copy("/usr/bin/true", &path).unwrap();
    path
}

fn ok(program: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(program).args(args).output().map_err(|e| e.to_string())?;
    match out.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&out.stderr).into_owned()),
    }
}

#[test]
fn its_info_plist_is_one_macos_reads() {
    let dir = TempDir::new("plist");
    let plist = dir.0.join("Info.plist");
    std::fs::write(&plist, bundle::info_plist("0.1.0")).unwrap();
    ok("plutil", &["-lint", plist.to_str().unwrap()]).unwrap();
    let read = |key: &str| {
        let out = Command::new("plutil").args(["-extract", key, "raw", plist.to_str().unwrap()]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    assert_eq!(read("CFBundleIdentifier"), "local.oyez.dev");
    assert_eq!(read("CFBundleExecutable"), EXECUTABLE);
    assert_eq!(EXECUTABLE, "oyez-app", "the app is not the command beside it");
    assert_eq!(read("CFBundleName"), "oyez");
    assert_eq!(read("CFBundleIconFile"), "AppIcon");
    assert_eq!(read("CFBundleShortVersionString"), "0.1.0");
    assert_eq!(read("CFBundlePackageType"), "APPL");
    assert_eq!(read("LSMinimumSystemVersion"), "10.15.7");
    assert_eq!(read("NSHighResolutionCapable"), "true");
}

#[test]
fn a_bundle_is_assembled_signed_and_swapped_in_whole() {
    let dir = TempDir::new("make");
    let (app_bin, oyez) = (binary(&dir.0, "oyez-app"), binary(&dir.0, "oyez"));
    let icon = dir.0.join("AppIcon.icns");
    std::fs::write(&icon, b"icns").unwrap();
    let app = dir.0.join("oyez.app");
    bundle::make(&app, &[&app_bin, &oyez], &icon, &bundle::info_plist("0.1.0")).unwrap();
    for part in
        ["Contents/MacOS/oyez-app", "Contents/MacOS/oyez", "Contents/Resources/AppIcon.icns", "Contents/Info.plist"]
    {
        assert!(app.join(part).is_file(), "{part}");
    }
    let app_path = app.to_str().unwrap();
    ok("codesign", &["--verify", "--strict", app_path]).unwrap();
    ok("codesign", &["--verify", "--strict", app.join("Contents/MacOS/oyez").to_str().unwrap()]).unwrap();
    // Made again over it: replaced, still whole.
    bundle::make(&app, &[&app_bin, &oyez], &icon, &bundle::info_plist("0.2.0")).unwrap();
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
    assert!(plist.contains("0.2.0"));
    ok("codesign", &["--verify", "--strict", app_path]).unwrap();
    // A build that fails leaves the bundle there as it was.
    let missing = dir.0.join("gone");
    assert!(bundle::make(&app, &[&app_bin, &missing], &icon, &bundle::info_plist("0.3.0")).is_err());
    assert!(std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap().contains("0.2.0"));
    assert!(!dir.0.join("oyez.app.part").exists(), "nothing half made left behind");
}

#[test]
fn install_copies_the_bundle_over_the_one_there_its_signature_kept() {
    let dir = TempDir::new("install");
    let built = dir.0.join("target");
    std::fs::create_dir_all(&built).unwrap();
    let app = built.join("oyez.app");
    let (main, oyez) = (binary(&built, EXECUTABLE), binary(&built, "oyez"));
    let icon = dir.0.join("AppIcon.icns");
    std::fs::write(&icon, b"icns").unwrap();
    bundle::make(&app, &[&main, &oyez], &icon, &bundle::info_plist("1.0.0")).unwrap();
    let applications = dir.0.join("Applications");
    std::fs::create_dir_all(applications.join("oyez.app/Contents")).unwrap();
    std::fs::write(applications.join("oyez.app/Contents/old"), b"an older build").unwrap();
    let installed = bundle::install(&app, &applications).unwrap();
    assert_eq!(installed, applications.join("oyez.app"));
    assert!(installed.join("Contents/MacOS/oyez").is_file(), "oyez inside, beside the app");
    assert!(!installed.join("Contents/old").exists(), "the older build replaced, not merged");
    assert!(!applications.join("oyez.app.part").exists(), "nothing left beside it");
    ok("codesign", &["--verify", "--strict", installed.to_str().unwrap()]).expect("still signed");
}
