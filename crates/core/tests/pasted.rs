//! A pasted image, saved to a real folder: once per image, in a format agents read.

mod common;

use std::fs;

use atelier_core::pasted::save;
use common::TempDir;

/// A two-by-two PNG.
const PNG: [u8; 74] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0xfd, 0xd4, 0x9a, 0x73, 0x00, 0x00, 0x00, 0x11, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x44, 0x0c, 0x60, 0xf2, 0x3f, 0x00, 0x1b, 0xf2, 0x03,
    0xfd, 0xf3, 0xe7, 0x4b, 0xb1, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[test]
fn an_image_is_saved_once_named_by_its_content() {
    let dir = TempDir::new();
    let folder = dir.0.join("pasted");
    let path = save(&PNG, "png", 0xabc, &folder).unwrap();
    assert_eq!(path, folder.join("pasted-0000000000000abc.png"));
    assert_eq!(fs::read(&path).unwrap(), PNG);
    // Pasted again: the same file, not written again.
    fs::write(&path, b"kept").unwrap();
    assert_eq!(save(&PNG, "png", 0xabc, &folder).unwrap(), path);
    assert_eq!(fs::read(&path).unwrap(), b"kept");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "nothing left beside it");
}

#[test]
fn a_format_agents_do_not_read_becomes_a_png() {
    let dir = TempDir::new();
    let png = dir.0.join("in.png");
    fs::write(&png, PNG).unwrap();
    let tiff = dir.0.join("in.tiff");
    let mut made = std::process::Command::new("sips");
    made.args(["-s", "format", "tiff"]).arg(&png).arg("--out").arg(&tiff);
    assert!(made.output().unwrap().status.success());
    let folder = dir.0.join("pasted");
    let path = save(&fs::read(&tiff).unwrap(), "tiff", 7, &folder).unwrap();
    assert_eq!(path, folder.join("pasted-0000000000000007.png"));
    assert!(fs::read(&path).unwrap().starts_with(b"\x89PNG"), "a PNG");
    let names: Vec<_> = fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(names, ["pasted-0000000000000007.png"], "only the PNG stays");
    // Pasted again: the PNG made the first time, not converted again.
    fs::write(&path, b"kept").unwrap();
    assert_eq!(save(&fs::read(&tiff).unwrap(), "tiff", 7, &folder).unwrap(), path);
    assert_eq!(fs::read(&path).unwrap(), b"kept");
}

#[test]
fn what_cannot_be_converted_is_kept_as_it_is() {
    let dir = TempDir::new();
    let path = save(b"not an image", "bmp", 8, &dir.0).unwrap();
    assert_eq!(path, dir.0.join("pasted-0000000000000008.bmp"));
    assert_eq!(fs::read(&path).unwrap(), b"not an image");
}

#[test]
fn a_folder_that_cannot_be_made_is_an_error() {
    let dir = TempDir::new();
    let file = dir.file("taken", "a file");
    assert!(save(&PNG, "png", 1, &file.join("pasted")).is_err());
}
