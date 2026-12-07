//! `cargo xtask bundle [--release]`: builds the app and `atl`, then makes
//! `target/<profile>/Atelier.app` (`docs/plans/dev-bundle.md`).
//! `cargo xtask install`: the release bundle, copied into /Applications.
//! `cargo xtask check [--all]`: before a commit, formatting, clippy and the tests of what changed;
//! `--all`, before a push, every test and a build (`xtask::check`).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use std::time::Instant;

use xtask::{bundle, check};

const USAGE: &str = "usage: cargo xtask bundle [--release] | cargo xtask install | cargo xtask check [--all]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let release = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["bundle"] => false,
        ["bundle", "--release"] => true,
        ["check"] => return said(run_check(false)),
        ["check", "--all"] => return said(run_check(true)),
        ["install"] => return said(install()),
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
    let root = root()?;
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

/// `cargo xtask install`: the release bundle, made and copied into /Applications, where macOS
/// keeps apps; then what to do once.
fn install() -> Result<(), String> {
    let app = make(true)?;
    let installed = bundle::install(&app, Path::new("/Applications"))?;
    println!("installed {}", installed.display());
    println!("quit Atelier if it runs, then open it from /Applications");
    println!("once: Settings › Agents, reconnect, so agents call the atl inside it");
    Ok(())
}

fn said(done: Result<(), String>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("xtask: {why}");
            ExitCode::FAILURE
        }
    }
}

fn root() -> Result<PathBuf, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))
}

/// Formatting and clippy, then the tests of what changed, or (`all`) every test and a build;
/// each step said with its time, the first to fail ending it.
fn run_check(all: bool) -> Result<(), String> {
    let root = root()?;
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let step = |label: &str, args: &[&str]| -> Result<(), String> {
        println!("check: {label}");
        let started = Instant::now();
        let ran = Command::new(&cargo).current_dir(&root).args(args).status().map_err(|e| format!("cargo: {e}"))?;
        let took = started.elapsed().as_secs_f32();
        if !ran.success() {
            return Err(format!("{label} failed, {took:.1}s"));
        }
        println!("check: {label}: ok, {took:.1}s");
        Ok(())
    };
    step("fmt", &["fmt", "--check"])?;
    step("clippy", &["clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings"])?;
    if all {
        step("every test", &["test", "--workspace", "--locked"])?;
        return step("build", &["build", "--workspace", "--locked"]);
    }
    let status = Command::new("git")
        .current_dir(&root)
        .args(["status", "--porcelain", "-z", "--untracked-files=all"])
        .output()
        .map_err(|e| format!("git status: {e}"))?;
    // Never read a failed status as nothing changed: that would pass untested.
    if !status.status.success() {
        return Err(format!("git status failed: {}", String::from_utf8_lossy(&status.stderr).trim()));
    }
    let changed = check::changed(&String::from_utf8_lossy(&status.stdout));
    let changed: Vec<&str> = changed.iter().map(String::as_str).collect();
    let runs = check::plan(&changed, &packages(&root));
    if runs.is_empty() {
        println!("check: no tests: nothing a test covers changed");
    }
    for run in runs {
        let mut args = vec!["test", "--locked"];
        args.extend(run.args.iter().map(String::as_str));
        step(&format!("test {}", run.args.join(" ")), &args)?;
    }
    Ok(())
}

/// The workspace's crates: each folder under `crates/`, its package's name, whether it has a
/// library.
fn packages(root: &Path) -> Vec<check::Package> {
    let Ok(dirs) = std::fs::read_dir(root.join("crates")) else { return Vec::new() };
    let mut packages: Vec<check::Package> = dirs
        .flatten()
        .filter_map(|dir| {
            let manifest = std::fs::read_to_string(dir.path().join("Cargo.toml")).ok()?;
            let name = manifest.lines().find_map(|line| line.trim().strip_prefix("name = "))?.trim_matches('"');
            Some(check::Package {
                dir: dir.file_name().to_string_lossy().into_owned(),
                name: name.to_string(),
                lib: dir.path().join("src/lib.rs").exists(),
            })
        })
        .collect();
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    packages
}
