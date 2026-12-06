//! The terminal's budgets (docs/plans/execution-plan.md), measured through a real PTY. Run in an
//! optimized build:
//!
//! `cargo test --release -p atelier-terminal --test budget -- --ignored --nocapture --test-threads 1`
//!
//! These measure the session (PTY, parsing, frames). Drawing comes on top of the keystroke number;
//! `ATELIER_FRAME_LOG=1` in the app prints what each frame costs. CI's runners are noisier than a
//! developer's Mac, so CI sets `ATELIER_BUDGET_FACTOR=2` for the keystroke budget; throughput is
//! measured against the same machine's own PTY ceiling and needs no allowance.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{Thread, sleep};
use std::time::{Duration, Instant};

use atelier_terminal::screen::Palette;
use atelier_terminal::session::{Options, Session};
use atelier_terminal::size::GridSize;
use atelier_terminal::wakeup::Wakeup;

const PALETTE: Palette = Palette { ansi: [0; 16], foreground: 0xffffff, background: 0, dim_foreground: 0x888888 };

fn session(program: &str, args: &[&str]) -> Session {
    Session::spawn(Options {
        program: Some((program.into(), args.iter().map(|a| a.to_string()).collect())),
        working_directory: None,
        env: HashMap::new(),
        size: GridSize { columns: 120, lines: 40 },
        cell_width: 7,
        cell_height: 20,
        scrollback: 10_000,
        restore: Vec::new(),
        palette: PALETTE,
    })
    .unwrap()
}

/// Whether any row in this frame shows `needle`.
fn frame_shows(session: &Session, needle: &str) -> bool {
    session.frame().rows.iter().any(|(_, runs)| runs.iter().any(|run| run.text.contains(needle)))
}

/// Waits for the session's wake-up on this thread, as the app's task waits for it.
fn wait(wakeup: &Wakeup) -> bool {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut wait = std::pin::pin!(wakeup.wait());
    if let Poll::Ready(open) = wait.as_mut().poll(&mut Context::from_waker(&waker)) {
        return open;
    }
    // Returns either way, so the caller's deadline is always checked.
    std::thread::park_timeout(Duration::from_millis(100));
    true
}

/// Writes a key, then, the way the app does, waits for each wake-up and takes one frame, until the
/// key is on screen: the time a keystroke takes to reach the grid.
fn echo_time(session: &Session, key: &str) -> Duration {
    let wakeup = session.wakeup();
    let start = Instant::now();
    session.write(key.as_bytes().to_vec());
    while !frame_shows(session, key) {
        assert!(start.elapsed() < Duration::from_secs(5), "`{key}` never came back");
        wait(&wakeup);
    }
    start.elapsed()
}

fn percentile(samples: &mut [Duration], p: f64) -> Duration {
    samples.sort();
    samples[((samples.len() - 1) as f64 * p).round() as usize]
}

#[test]
#[ignore = "a benchmark: run with --release, see the module docs"]
fn a_keystroke_reaches_the_grid_within_a_frame() {
    let session = session("/bin/cat", &[]);
    sleep(Duration::from_millis(100));
    let keys: Vec<String> = (0..200).map(|i| format!("k{i:03}")).collect();
    let mut samples: Vec<Duration> = keys
        .iter()
        .map(|key| {
            let t = echo_time(&session, key);
            session.write(b"\r".to_vec());
            sleep(Duration::from_millis(2));
            let _ = session.frame();
            t
        })
        .collect();
    let (median, p99) = (percentile(&mut samples, 0.5), percentile(&mut samples, 0.99));
    println!("keystroke to grid: median {median:?}, p99 {p99:?} (budget 8 ms with drawing)");
    let factor: f64 = std::env::var("ATELIER_BUDGET_FACTOR").ok().and_then(|f| f.parse().ok()).unwrap_or(1.0);
    let limit = Duration::from_millis(8).mul_f64(factor);
    assert!(p99 < limit, "p99 {p99:?} is over {limit:?}");
}

/// 50 MB of 80-column lines, the shape of a big build's output. (`yes`, with a newline every two
/// bytes, mostly measures how slowly macOS's PTY handles newlines: 2 MB/s even for `script`.)
fn build_output_command(bytes: usize) -> String {
    format!("yes {} | head -c {bytes}", "x".repeat(79))
}

#[test]
#[ignore = "a benchmark: run with --release, see the module docs"]
fn output_streams_at_the_speed_of_the_pty() {
    const BYTES: usize = 50_000_000;
    let command = build_output_command(BYTES);

    let session = session("/bin/sh", &["-c", &command]);
    let start = Instant::now();
    while session.exit_code().is_none() {
        // A renderer's pace: a frame every 8 ms.
        sleep(Duration::from_millis(8));
        let _ = session.frame();
        assert!(start.elapsed() < Duration::from_secs(60), "the output never finished");
    }
    let ours = BYTES as f64 / 1e6 / start.elapsed().as_secs_f64();

    // The ceiling: `script` reads the same stream from a PTY and does nothing else with it.
    let start = Instant::now();
    let status = std::process::Command::new("script")
        .args(["-q", "/dev/null", "/bin/sh", "-c", &command])
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let ceiling = BYTES as f64 / 1e6 / start.elapsed().as_secs_f64();

    println!("output: {ours:.0} MB/s, macOS PTY ceiling {ceiling:.0} MB/s ({:.0}%)", ours / ceiling * 100.0);
    assert!(ours >= ceiling * 0.8, "{ours:.0} MB/s is under 80% of the {ceiling:.0} MB/s ceiling");
}

#[test]
#[ignore = "a benchmark: run with --release, see the module docs"]
fn typing_gets_through_a_flood_of_output() {
    // Output floods the screen in the background while `cat` writes every line it receives to a
    // file. A typed key scrolls off screen in microseconds under a flood, so delivery is checked
    // where it lands: every key, in order, and how long each took.
    let received = std::env::temp_dir().join(format!("atelier-budget-keys-{}", std::process::id()));
    let program = format!("stty -echo; {} & exec cat > '{}'", build_output_command(200_000_000), received.display());
    let session = session("/bin/sh", &["-c", &program]);
    sleep(Duration::from_millis(300));

    let keys: Vec<String> = (0..50).map(|i| format!("key{i:02}")).collect();
    let mut samples: Vec<Duration> = keys
        .iter()
        .map(|key| {
            let start = Instant::now();
            assert!(session.write(format!("{key}\n").into_bytes()));
            loop {
                let text = std::fs::read_to_string(&received).unwrap_or_default();
                if text.lines().any(|line| line == key) {
                    break start.elapsed();
                }
                assert!(start.elapsed() < Duration::from_secs(5), "`{key}` was never received");
                sleep(Duration::from_micros(200));
            }
        })
        .collect();
    let text = std::fs::read_to_string(&received).unwrap();
    let _ = std::fs::remove_file(&received);
    assert_eq!(text.lines().collect::<Vec<_>>(), keys, "every key, once, in order");
    let (median, p99) = (percentile(&mut samples, 0.5), percentile(&mut samples, 0.99));
    println!("a typed line reaches the program during a flood: median {median:?}, p99 {p99:?}; none dropped");
}
