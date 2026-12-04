//! `cargo xtask bundle [--release]`: builds the app and `atl`, then makes
//! `target/<profile>/Atelier.app` (`docs/plans/dev-bundle.md`).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use xtask::bundle;

const USAGE: &str = "usage: cargo xtask bundle [--release]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let release = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["bundle"] => false,
        ["bundle", "--release"] => true,
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match make(release) {
        Ok(app) => {
            println!("made {}\nopen it with: open {}", app.display(), app.display());
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("xtask: {why}");
            ExitCode::FAILURE
        }
    }
}

fn make(release: bool) -> Result<PathBuf, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut build = Command::new(cargo);
    build.current_dir(&root).args(["build", "--locked", "-p", "atelier-app", "-p", "atelier-cli"]);
    if release {
        build.arg("--release");
    }
    let built = build.status().map_err(|e| format!("cargo build: {e}"))?;
    if !built.success() {
        return Err("cargo build failed".into());
    }
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let out = target.join(if release { "release" } else { "debug" });
    let (app, atl) = (out.join(bundle::EXECUTABLE), out.join("atl"));
    let icon = root.join("crates/app/icon/AppIcon.icns");
    let bundled = out.join(format!("{}.app", bundle::NAME));
    bundle::make(&bundled, &[&app, &atl], &icon, &bundle::info_plist(env!("CARGO_PKG_VERSION")))?;
    Ok(bundled)
}
