//! A command an agent runs in a pane you can see (decisions.md §6 Space, §10; `docs/plans/live-tools.md`):
//! when its pane shows, how it ended, what its header and the agent are told, and whether it folds
//! away at the end of the agent's turn.

use std::time::{Duration, Instant};

use crate::date;
use crate::space::PaneId;

/// A run is kept out of view this long: a quick command never flashes a pane.
pub const SHOW_AFTER: Duration = Duration::from_secs(10);

/// The most runs a space keeps at once, going or ended: each is a shell. Ended ones out of view go
/// first to make room; past it, a new run is refused, in words.
pub const MAX_RUNS: usize = 16;

/// The most lines `read_pane` reads at once.
pub const MAX_READ_LINES: u64 = 1000;

/// The longest `wait_for_exit` holds an agent's turn: past it, the agent hears the run goes on.
pub const MAX_WAIT: Duration = Duration::from_secs(60);

/// Whether `command` can be typed at a prompt as one command: one line, with no control
/// characters (a newline would make it several, the run ending at the first; a Ctrl-D could end the
/// shell). Why not, in words, if not.
pub fn check_command(command: &str) -> Result<(), String> {
    if command.trim().is_empty() {
        return Err("the command is empty".into());
    }
    if command.contains(['\n', '\r']) {
        return Err("a run is one line: join commands with && or ;".into());
    }
    match command.chars().find(|c| c.is_control() && *c != '\t') {
        Some(c) => Err(format!("a run is typed as is: no control characters (U+{:04X})", c as u32)),
        None => Ok(()),
    }
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Its exit code, as the shell said.
    Exit(i32),
    /// The prompt came back without the shell saying how.
    Unknown,
    /// You stopped it: Ctrl-C in its pane, or closing it.
    Stopped,
}

/// How a header says something: in the pane's text, quieter, or in coral for what failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Quiet,
    Failed,
}

/// One command an agent ran with `run`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub command: String,
    /// The agent's pane, which it shows beside.
    pub caller: Option<PaneId>,
    pub started: Instant,
    /// In the layout, beside its caller.
    pub shown: bool,
    /// You typed Ctrl-C in its pane while it ran.
    pub interrupted: bool,
    /// How it ended, and after how long.
    pub ended: Option<(Ended, Duration)>,
}

impl Run {
    pub fn new(command: impl Into<String>, caller: Option<PaneId>, started: Instant) -> Run {
        Run { command: command.into(), caller, started, shown: false, interrupted: false, ended: None }
    }

    /// Whether it is time to show it: still running, out of view, and on long enough.
    pub fn due(&self, now: Instant) -> bool {
        !self.shown && self.ended.is_none() && now.saturating_duration_since(self.started) >= SHOW_AFTER
    }

    /// The shell said it ended (OSC 133), with its exit code if it said one.
    pub fn end(&mut self, exit: Option<i32>, at: Instant) {
        let ended = match exit {
            _ if self.interrupted => Ended::Stopped,
            Some(code) => Ended::Exit(code),
            None => Ended::Unknown,
        };
        self.finish(ended, at);
    }

    fn finish(&mut self, ended: Ended, at: Instant) {
        if self.ended.is_none() {
            self.ended = Some((ended, at.saturating_duration_since(self.started)));
        }
    }

    /// Its pane closed while it ran: you stopped it.
    pub fn closed(&mut self, at: Instant) {
        self.finish(Ended::Stopped, at);
    }

    /// What its header says at the right, and how: `2m 14s`, `quiet 1m`, `ok · 2m 10s`,
    /// `failed · exit 101`, `stopped by you · 2m 14s`.
    pub fn header(&self, now: Instant, quiet_since: Option<Instant>) -> (String, Tone) {
        let Some((ended, took)) = self.ended else {
            return match quiet_since {
                Some(quiet) => (format!("quiet {}", date::short(now.saturating_duration_since(quiet))), Tone::Quiet),
                None => (ticking(now.saturating_duration_since(self.started)), Tone::Quiet),
            };
        };
        let took = date::clock(took);
        match ended {
            Ended::Exit(0) => (format!("ok \u{b7} {took}"), Tone::Plain),
            Ended::Exit(code) => (format!("failed \u{b7} exit {code}"), Tone::Failed),
            Ended::Unknown => (format!("ended \u{b7} {took}"), Tone::Quiet),
            Ended::Stopped => (format!("stopped by you \u{b7} {took}"), Tone::Quiet),
        }
    }

    /// What `wait_for_exit` tells the agent: how it ended, or that it goes on, with its last line.
    pub fn answer(&self, now: Instant, last_line: Option<&str>) -> String {
        let Some((ended, took)) = self.ended else {
            let going = format!("still running \u{b7} {}", date::clock(now.saturating_duration_since(self.started)));
            return match last_line.map(str::trim).filter(|line| !line.is_empty()) {
                Some(line) => format!("{going}\nlast line: {line}"),
                None => going,
            };
        };
        let took = date::clock(took);
        match ended {
            Ended::Exit(0) => format!("ok \u{b7} exit 0 \u{b7} {took}"),
            Ended::Exit(code) => format!("failed \u{b7} exit {code} \u{b7} {took}"),
            Ended::Unknown => format!("ended, the shell did not say how \u{b7} {took}"),
            Ended::Stopped => format!("stopped by the user after {took}"),
        }
    }

    /// Whether it closes when its agent's turn ends: it ended ok.
    pub fn folds(&self) -> bool {
        matches!(self.ended, Some((Ended::Exit(0), _)))
    }
}

/// A running time as a header ticking once a second says it: whole seconds, then `date::clock`.
fn ticking(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        seconds @ 0..10 => format!("{seconds}s"),
        _ => date::clock(elapsed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(seconds: f64) -> Duration {
        Duration::from_secs_f64(seconds)
    }

    #[test]
    fn a_run_shows_after_ten_seconds_unless_it_ended_first() {
        let start = Instant::now();
        let mut run = Run::new("cargo test", Some(PaneId(0)), start);
        assert!(!run.due(start + secs(9.9)));
        assert!(run.due(start + secs(10.0)));
        run.shown = true;
        assert!(!run.due(start + secs(11.0)), "once");
        let mut quick = Run::new("ls", None, start);
        quick.end(Some(0), start + secs(0.2));
        assert!(!quick.due(start + secs(30.0)), "a quick command never flashes a pane");
    }

    #[test]
    fn its_header_says_how_it_goes_and_how_it_ended() {
        let start = Instant::now();
        let mut run = Run::new("cargo test", None, start);
        assert_eq!(run.header(start + secs(134.0), None), ("2m 14s".into(), Tone::Quiet));
        // Running, it ticks once a second: whole seconds, never tenths that would stand still.
        assert_eq!(run.header(start + secs(6.5), None), ("6s".into(), Tone::Quiet));
        assert_eq!(run.header(start + secs(200.0), Some(start + secs(120.0))), ("quiet 1m".into(), Tone::Quiet));
        run.end(Some(0), start + secs(130.0));
        assert_eq!(
            run.header(start + secs(500.0), None),
            ("ok \u{b7} 2m 10s".into(), Tone::Plain),
            "frozen at its end"
        );
        let mut failed = Run::new("cargo clippy", None, start);
        failed.end(Some(101), start + secs(6.2));
        assert_eq!(failed.header(start + secs(9.0), None), ("failed \u{b7} exit 101".into(), Tone::Failed));
        let mut unsaid = Run::new("make", None, start);
        unsaid.end(None, start + secs(3.0));
        assert_eq!(unsaid.header(start + secs(9.0), None), ("ended \u{b7} 3.0s".into(), Tone::Quiet));
    }

    #[test]
    fn stopped_by_you_is_said_as_yours_not_a_failure() {
        let start = Instant::now();
        let mut interrupted = Run::new("cargo test", None, start);
        interrupted.interrupted = true;
        interrupted.end(Some(130), start + secs(134.0));
        assert_eq!(interrupted.ended, Some((Ended::Stopped, secs(134.0))));
        assert_eq!(interrupted.header(start + secs(140.0), None), ("stopped by you \u{b7} 2m 14s".into(), Tone::Quiet));
        assert_eq!(interrupted.answer(start + secs(140.0), None), "stopped by the user after 2m 14s");
        let mut closed = Run::new("cargo test", None, start);
        closed.closed(start + secs(5.0));
        assert_eq!(closed.ended, Some((Ended::Stopped, secs(5.0))));
        closed.end(Some(0), start + secs(6.0));
        assert_eq!(closed.ended, Some((Ended::Stopped, secs(5.0))), "ended once");
    }

    #[test]
    fn the_agent_is_told_how_it_ended_or_that_it_goes_on() {
        let start = Instant::now();
        let mut run = Run::new("cargo test", None, start);
        let going = run.answer(start + secs(134.0), Some("test drag::drops ... ok"));
        assert_eq!(going, "still running \u{b7} 2m 14s\nlast line: test drag::drops ... ok");
        assert_eq!(run.answer(start + secs(1.0), None), "still running \u{b7} 1.0s");
        run.end(Some(0), start + secs(130.0));
        assert_eq!(run.answer(start + secs(200.0), None), "ok \u{b7} exit 0 \u{b7} 2m 10s");
        let mut failed = Run::new("cargo clippy", None, start);
        failed.end(Some(101), start + secs(6.2));
        assert_eq!(failed.answer(start + secs(9.0), None), "failed \u{b7} exit 101 \u{b7} 6.2s");
    }

    #[test]
    fn a_run_is_one_line_typed_as_is() {
        assert_eq!(check_command("cargo test --workspace 2>&1 | tail -5"), Ok(()));
        assert_eq!(check_command("echo 'caf\u{e9}'\t# a tab is typed"), Ok(()));
        assert!(check_command("cargo build\ncargo test").is_err_and(|why| why.contains("one line")));
        assert!(check_command("ls\r").is_err());
        assert!(check_command("cat\u{4}").is_err_and(|why| why.contains("control")));
        assert!(check_command("   ").is_err_and(|why| why.contains("empty")));
    }

    #[test]
    fn only_an_ok_run_folds_away() {
        let start = Instant::now();
        let ended = |exit, interrupted| {
            let mut run = Run::new("x", None, start);
            run.interrupted = interrupted;
            run.end(exit, start + secs(1.0));
            run.folds()
        };
        assert!(ended(Some(0), false));
        assert!(!ended(Some(1), false), "a failed one stays until you close it");
        assert!(!ended(Some(0), true), "nor one you stopped");
        assert!(!ended(None, false));
        assert!(!Run::new("x", None, start).folds(), "nor one still running");
    }
}
