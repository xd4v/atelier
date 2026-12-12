//! `cargo xtask bundle [--release]`: builds the app and `oyez`, then makes
//! `target/<profile>/oyez.app` (`docs/plans/dev-bundle.md`).
//! `cargo xtask install`: the release bundle, copied into /Applications.
//! `cargo xtask check [--all | --since <ref>]`: before a commit, formatting, clippy and the tests
//! of what changed; `--since <ref>`, what a branch changed since it left `<ref>` too (a task signed
//! off, all committed); `--all`, before a push, every test and a build (`xtask::check`).
//! `cargo xtask mockups`: the mockups served on this Mac with the comment tool (`xtask::mockups`).
//! `cargo xtask shot <mockup>`: a mockup drawn to a PNG in `target/mockups/` (`xtask::shot`).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use std::time::Instant;

use xtask::{bundle, check, mockups, shot};

const USAGE: &str = "usage: cargo xtask bundle [--release] | cargo xtask install | cargo xtask check [--all | --since <ref>] | cargo xtask mockups | cargo xtask shot <mockup>";

/// The ports the mockups are served on, the first free one taken: one per checkout running it.
const MOCKUP_PORTS: std::ops::Range<u16> = 4300..4320;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let release = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["bundle"] => false,
        ["bundle", "--release"] => true,
        ["check"] => return said(run_check(false, None)),
        ["check", "--all"] => return said(run_check(true, None)),
        ["check", "--since", base] => return said(run_check(false, Some(base))),
        ["install"] => return said(install()),
        ["mockups"] => return said(serve_mockups()),
        ["shot", name] => return said(make_shot(name)),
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
    build.current_dir(&root).args(["build", "--locked", "-p", "oyez-app", "-p", "oyez-cli"]);
    if release {
        build.arg("--release");
    }
    let built = build.status().map_err(|e| format!("cargo build: {e}"))?;
    if !built.success() {
        return Err("cargo build failed".into());
    }
    let out = target(&root).join(if release { "release" } else { "debug" });
    let (app, oyez) = (out.join(bundle::EXECUTABLE), out.join("oyez"));
    let icon = root.join("crates/app/icon/AppIcon.icns");
    let bundled = out.join(format!("{}.app", bundle::NAME));
    bundle::make(&bundled, &[&app, &oyez], &icon, &bundle::info_plist(env!("CARGO_PKG_VERSION")))?;
    Ok(bundled)
}

/// `cargo xtask install`: the release bundle, made and copied into /Applications, where macOS
/// keeps apps; then what to do once.
fn install() -> Result<(), String> {
    let app = make(true)?;
    let installed = bundle::install(&app, Path::new("/Applications"))?;
    println!("installed {}", installed.display());
    println!("quit oyez if it runs, then open it from /Applications");
    println!("once: Settings › Agents, reconnect, so agents call the oyez inside it");
    Ok(())
}

/// Serves the mockups until stopped (⌃C).
fn serve_mockups() -> Result<(), String> {
    let root = root()?;
    let listener = MOCKUP_PORTS
        .clone()
        .find_map(|port| std::net::TcpListener::bind(("127.0.0.1", port)).ok())
        .ok_or_else(|| format!("no free port in {}..{}", MOCKUP_PORTS.start, MOCKUP_PORTS.end))?;
    let server = mockups::serve::start(&root, listener).map_err(|e| format!("mockups: {e}"))?;
    println!("mockups: http://{}/", server.addr);
    println!("notes: mockups/{}; press C on a page to leave one, ⌃C here to stop", mockups::NOTES);
    loop {
        std::thread::park();
    }
}

/// Draws the mockup `name` to `target/mockups/<name>.png` with headless Chrome, its whole height.
fn make_shot(name: &str) -> Result<(), String> {
    let root = root()?;
    let file = shot::mockup_file(name);
    let mockups = root.join("mockups");
    let page = std::fs::read_to_string(mockups.join(&file)).map_err(|e| format!("mockups/{file}: {e}"))?;
    let chrome = shot::chrome(Path::exists).ok_or_else(|| {
        format!("headless Chrome is needed and was not found; looked for:\n  {}", shot::CHROMES.join("\n  "))
    })?;
    let out = target(&root).join("mockups");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let stem = file.trim_end_matches(".html");
    let copy = out.join(format!("{stem}.measure.html"));
    std::fs::write(&copy, shot::measuring(&page, &mockups)).map_err(|e| format!("{}: {e}", copy.display()))?;
    let url = format!("file://{}", copy.display());
    let run = |args: &[String]| -> Result<String, String> {
        let ran = Command::new(&chrome)
            .args([
                "--headless",
                "--disable-gpu",
                "--hide-scrollbars",
                "--allow-file-access-from-files",
                "--force-prefers-reduced-motion",
            ])
            .arg("--virtual-time-budget=3000")
            .args(args)
            .arg(&url)
            .output()
            .map_err(|e| format!("{}: {e}", chrome.display()))?;
        if !ran.status.success() {
            return Err(format!("Chrome failed: {}", String::from_utf8_lossy(&ran.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&ran.stdout).into_owned())
    };
    let (width, least) = shot::WINDOW;
    let png = out.join(format!("{stem}.png"));
    let drawn = run(&[format!("--window-size={width},{least}"), "--dump-dom".into()]).and_then(|measured| {
        let height = shot::height_of(&measured);
        if height.is_none() {
            println!("shot: the page did not say its height in time; drawn {least} px tall, the least");
        }
        let height = height.unwrap_or(least).max(least);
        let args = [
            format!("--window-size={width},{height}"),
            "--force-device-scale-factor=2".into(),
            format!("--screenshot={}", png.display()),
        ];
        run(&args).map(|_| height)
    });
    // The copy goes whatever happened; one left behind is only a file in `target/`.
    let _ = std::fs::remove_file(&copy);
    let height = drawn?;
    println!("{} ({width}×{height}, at 2x)", png.display());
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

/// Where cargo builds: `CARGO_TARGET_DIR`, else the workspace's `target/`.
fn target(root: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from)
}

fn root() -> Result<PathBuf, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))
}

/// Formatting and clippy, then the tests of what changed (and, `since` a ref, what the branch
/// changed since it left it), or (`all`) every test and a build; each step said with its time, the
/// first to fail ending it.
fn run_check(all: bool, since: Option<&str>) -> Result<(), String> {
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
    // Its tests inherit it: never a check failed by where it ran. Not raised is said, not fatal.
    match xtask::limits::raise_open_files() {
        Ok(Some((from, to))) => println!("check: open files limit raised from {from} to {to} for the tests"),
        Ok(None) => {}
        Err(why) => println!("check: {why}; the tests may fail with `Too many open files`"),
    }
    step("fmt", &["fmt", "--check"])?;
    step("clippy", &["clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings"])?;
    if all {
        step("every test", &["test", "--workspace", "--locked"])?;
        return step("build", &["build", "--workspace", "--locked"]);
    }
    let status = git(&root, &["status", "--porcelain", "-z", "--untracked-files=all"])?;
    let changed = match since {
        Some(base) => {
            check::changed_since(&git(&root, &["diff", "--name-only", "-z", &format!("{base}...HEAD")])?, &status)
        }
        None => check::changed(&status),
    };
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

/// What `git <args>` says in `root`. Never a failed one read as nothing changed: that would pass
/// untested.
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").current_dir(root).args(args).output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {} failed: {}", args[0], String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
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
