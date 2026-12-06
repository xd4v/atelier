//! A panic leaves a report (`core::crashes`) in Atelier's folder; the next launch says so in the
//! status bar, in coral, with the report to show in Finder.

use std::path::{Path, PathBuf};

use gpui::{App, Global};

/// The report not yet said, once looked for.
struct Notice(Option<PathBuf>);

impl Global for Notice {}

/// Writes a report of every panic to `dir`, before the panic goes on as it would have.
pub fn record_panics(dir: PathBuf) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|said| said.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "a panic with no message".into());
        let location = info.location().map(|at| format!("{}:{}:{}", at.file(), at.line(), at.column()));
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let report =
            atelier_core::crashes::report(&message, location.as_deref(), env!("CARGO_PKG_VERSION"), &backtrace);
        // Panicking already: a report that cannot be written leaves the panic as it was.
        let _ = atelier_core::crashes::keep(&dir, &report, std::time::SystemTime::now());
        before(info);
    }));
}

/// Looks for a report not yet said, off the UI thread.
pub fn look(dir: &Path, cx: &mut App) {
    let dir = dir.to_path_buf();
    let looking = cx.background_executor().spawn(async move { atelier_core::crashes::unseen(&dir) });
    cx.spawn(async move |cx| {
        let found = looking.await;
        cx.update(|cx| {
            cx.set_global(Notice(found));
            cx.refresh_windows();
        });
    })
    .detach();
}

/// The report the status bar says, while it does.
pub fn notice(cx: &App) -> Option<PathBuf> {
    cx.try_global::<Notice>().and_then(|notice| notice.0.clone())
}

/// Said: shown in Finder, and not said again.
pub fn dismiss(cx: &mut App) {
    let Some(report) = notice(cx) else { return };
    // A test's platform has no Finder.
    #[cfg(not(test))]
    cx.reveal_path(&report);
    cx.set_global(Notice(None));
    cx.refresh_windows();
    // Marked said off the UI thread; failing, it is said again next launch, which is the safe side.
    cx.background_executor()
        .spawn(async move {
            let _ = atelier_core::crashes::seen(&report);
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_leaves_a_report_saying_what_and_where() {
        let dir = crate::test_support::TempDir::new();
        let before = std::panic::take_hook();
        std::panic::set_hook(before);
        record_panics(dir.0.clone());
        let panicked = std::thread::spawn(|| panic!("the test's own panic")).join();
        // The test binary's other panics go back to printing only.
        let _ = std::panic::take_hook();
        assert!(panicked.is_err());
        // The hook is the whole test binary's while installed: another test's panic may be kept
        // beside this one's.
        let texts: Vec<String> = std::fs::read_dir(&dir.0)
            .unwrap()
            .flatten()
            .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
            .collect();
        let ours = texts.iter().find(|text| text.contains("the test's own panic")).expect("its report");
        assert!(ours.contains("panicked at crates/app/src/crashes.rs:"), "{ours}");
    }
}
