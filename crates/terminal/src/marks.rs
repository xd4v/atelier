//! Shell integration marks, picked out of a pane's output as it streams by (decisions.md §8): OSC
//! 133 (`A` prompt, `B` end of prompt, `C` a command runs, `D` it is done) and OSC 7 (the folder).
//! The scanner only watches: every byte still goes to the emulator unchanged.

use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The longest mark kept, in bytes: a longer command line is cut there and flagged.
pub const MAX_MARK: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A prompt starts; `ours` when Atelier's own integration drew it, so the shell answers
    /// `CLEAR_KEY`.
    PromptStart {
        ours: bool,
    },
    PromptEnd,
    /// A command starts, with the line as typed when the shell says it.
    CommandStart {
        line: Option<String>,
        truncated: bool,
    },
    CommandEnd {
        exit: Option<i32>,
    },
    Cwd(PathBuf),
}

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// CAN and SUB cancel an escape sequence.
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    /// After ESC.
    Escape,
    /// Inside an OSC, after `ESC ]`.
    Osc,
    /// After ESC inside an OSC: `\` ends it, anything else starts a new sequence.
    OscEscape,
}

/// Finds marks in output that arrives in pieces, a mark split across them included. Other OSCs
/// (a title, a clipboard copy of megabytes) are passed by without being kept.
#[derive(Default)]
pub struct Scanner {
    state: State,
    /// The OSC so far, while it may still be one of ours; at most `MAX_MARK` bytes.
    held: Vec<u8>,
    /// The OSC is not ours: skipped to its end.
    skipping: bool,
    /// The OSC is longer than `MAX_MARK`.
    overflow: bool,
}

impl Scanner {
    pub fn scan(&mut self, bytes: &[u8], found: &mut impl FnMut(Mark)) {
        let mut at = 0;
        while at < bytes.len() {
            match self.state {
                State::Ground => match bytes[at..].iter().position(|b| *b == ESC) {
                    Some(offset) => {
                        at += offset + 1;
                        self.state = State::Escape;
                    }
                    None => return,
                },
                State::Escape => {
                    let byte = bytes[at];
                    at += 1;
                    self.state = match byte {
                        b']' => {
                            self.held.clear();
                            self.skipping = false;
                            self.overflow = false;
                            State::Osc
                        }
                        ESC => State::Escape,
                        _ => State::Ground,
                    };
                }
                State::Osc => {
                    let rest = &bytes[at..];
                    let end = rest.iter().position(|b| matches!(*b, BEL | ESC | CAN | SUB)).unwrap_or(rest.len());
                    if !self.skipping {
                        self.hold(&rest[..end]);
                    }
                    at += end;
                    let Some(&byte) = bytes.get(at) else { return };
                    at += 1;
                    self.state = match byte {
                        BEL => {
                            self.finish(found);
                            State::Ground
                        }
                        ESC => State::OscEscape,
                        _ => State::Ground,
                    };
                }
                State::OscEscape => {
                    if bytes[at] == b'\\' {
                        at += 1;
                        self.finish(found);
                        self.state = State::Ground;
                    } else {
                        // The OSC was cut off by a new sequence: this byte belongs to that one.
                        self.state = State::Escape;
                    }
                }
            }
        }
    }

    fn hold(&mut self, bytes: &[u8]) {
        // The first bytes say whether it can be ours (`133;`, `7;`): nothing more is kept before.
        let deciding = bytes.len().min(4usize.saturating_sub(self.held.len()));
        self.held.extend_from_slice(&bytes[..deciding]);
        let could_be = |kind: &[u8]| kind.starts_with(&self.held) || self.held.starts_with(kind);
        if !could_be(b"133;") && !could_be(b"7;") {
            self.skipping = true;
            self.held.clear();
            return;
        }
        let rest = &bytes[deciding..];
        let room = MAX_MARK - self.held.len();
        if rest.len() > room {
            self.overflow = true;
        }
        self.held.extend_from_slice(&rest[..rest.len().min(room)]);
    }

    fn finish(&mut self, found: &mut impl FnMut(Mark)) {
        if !self.skipping
            && let Some(mark) = parse(&self.held, self.overflow)
        {
            found(mark);
        }
        self.held.clear();
    }
}

/// One whole OSC payload of ours; `cut` if it was longer than `MAX_MARK`.
fn parse(payload: &[u8], cut: bool) -> Option<Mark> {
    if let Some(url) = payload.strip_prefix(b"7;") {
        return file_url_path(url).filter(|_| !cut).map(Mark::Cwd);
    }
    let mut fields = payload.strip_prefix(b"133;")?.split(|b| *b == b';');
    let kind = fields.next()?;
    match kind {
        b"A" if !cut => Some(Mark::PromptStart { ours: fields.any(|field| field == b"atelier") }),
        b"B" if !cut => Some(Mark::PromptEnd),
        b"C" => {
            let line = fields
                .find_map(|field| field.strip_prefix(b"cmdline_url="))
                .map(|url| String::from_utf8_lossy(&percent_decode(url)).into_owned());
            Some(Mark::CommandStart { line, truncated: cut })
        }
        b"D" if !cut => {
            let exit = fields.next().and_then(|code| std::str::from_utf8(code).ok()?.parse().ok());
            Some(Mark::CommandEnd { exit })
        }
        _ => None,
    }
}

/// The path of a `file://host/path` URL: the host is this Mac's, and the path is what counts.
pub(crate) fn file_url_path(url: &[u8]) -> Option<PathBuf> {
    let rest = url.strip_prefix(b"file://")?;
    let path = &rest[rest.iter().position(|b| *b == b'/')?..];
    Some(PathBuf::from(std::ffi::OsString::from_vec(percent_decode(path))))
}

/// `%XX` escapes decoded; one that is cut or not hex stays as written.
fn percent_decode(bytes: &[u8]) -> Vec<u8> {
    let hex = |b: u8| (b as char).to_digit(16);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped =
            (bytes[at] == b'%').then(|| Some(hex(*bytes.get(at + 1)?)? * 16 + hex(*bytes.get(at + 2)?)?)).flatten();
        match escaped {
            Some(byte) => {
                out.push(byte as u8);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    out
}

/// What Atelier sends a shell at one of its prompts to have it clear its screen and redraw the
/// prompt whole (⌘K): a key no keyboard sends, bound to clear-screen by the integration scripts in
/// every keymap, vi modes included (where Ctrl-L is not always bound).
pub const CLEAR_KEY: &[u8] = b"\x1b[9999~";

/// Watches output for a screen clear (`ESC [2J`), split across reads or not.
#[derive(Default)]
pub struct ClearWatch {
    /// The last bytes seen, at most three: a clear split across reads.
    tail: Vec<u8>,
}

impl ClearWatch {
    pub fn sees_clear(&mut self, bytes: &[u8]) -> bool {
        const CLEAR: &[u8] = b"\x1b[2J";
        let mut edge = std::mem::take(&mut self.tail);
        edge.extend_from_slice(&bytes[..bytes.len().min(CLEAR.len() - 1)]);
        let seen = edge.windows(CLEAR.len()).any(|w| w == CLEAR) || bytes.windows(CLEAR.len()).any(|w| w == CLEAR);
        edge.extend_from_slice(&bytes[bytes.len().min(CLEAR.len() - 1)..]);
        self.tail = edge.split_off(edge.len().saturating_sub(CLEAR.len() - 1));
        seen
    }
}

/// A command run at the prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub line: Option<String>,
    pub truncated: bool,
    /// Where it ran: the folder when it started.
    pub cwd: Option<PathBuf>,
    /// `None` when the shell did not say, or the prompt came back without an end mark.
    pub exit: Option<i32>,
    pub started: Instant,
    pub duration: Duration,
}

/// Folds marks, each with the time it arrived, into commands.
#[derive(Default)]
pub struct Tracker {
    cwd: Option<PathBuf>,
    running: Option<Command>,
    /// At a prompt, and whether it is ours.
    prompt: Option<bool>,
}

impl Tracker {
    /// A command when `mark` finishes one: its end, or the prompt coming back without one.
    pub fn mark(&mut self, mark: Mark, at: Instant) -> Option<Command> {
        let finish = |mut command: Command, exit| {
            command.exit = exit;
            command.duration = at.saturating_duration_since(command.started);
            command
        };
        match mark {
            Mark::PromptStart { ours } => self.prompt = Some(ours),
            Mark::CommandStart { .. } | Mark::CommandEnd { .. } => self.prompt = None,
            Mark::PromptEnd | Mark::Cwd(_) => {}
        }
        match mark {
            Mark::Cwd(path) => {
                self.cwd = Some(path);
                None
            }
            Mark::CommandStart { line, truncated } => {
                let cwd = self.cwd.clone();
                self.running =
                    Some(Command { line, truncated, cwd, exit: None, started: at, duration: Duration::ZERO });
                None
            }
            Mark::CommandEnd { exit } => self.running.take().map(|command| finish(command, exit)),
            Mark::PromptStart { .. } => self.running.take().map(|command| finish(command, None)),
            Mark::PromptEnd => None,
        }
    }

    /// Whether the shell is at a prompt Atelier's integration drew: one began, and no command
    /// since. Only there does the shell answer `CLEAR_KEY`.
    pub fn at_our_prompt(&self) -> bool {
        self.prompt == Some(true)
    }

    /// The command running now, if the shell said one started and it has not ended.
    pub fn running(&self) -> Option<&Command> {
        self.running.as_ref()
    }

    /// The folder the shell last reported.
    pub fn cwd(&self) -> Option<&std::path::Path> {
        self.cwd.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(chunks: &[&[u8]]) -> Vec<Mark> {
        let mut scanner = Scanner::default();
        let mut found = Vec::new();
        for chunk in chunks {
            scanner.scan(chunk, &mut |mark| found.push(mark));
        }
        found
    }

    const SESSION: &[u8] =
        b"\x1b]7;file://mac.local/Users/me/my%20dir\x07\x1b]133;A\x07\x1b[1m$\x1b[0m \x1b]133;B\x1b\\\
        ls\r\n\x1b]133;C;cmdline_url=ls%20-la%20%E2%9C%93\x07total 0\r\n\x1b]133;D;2\x07";

    fn session_marks() -> Vec<Mark> {
        vec![
            Mark::Cwd("/Users/me/my dir".into()),
            Mark::PromptStart { ours: false },
            Mark::PromptEnd,
            Mark::CommandStart { line: Some("ls -la \u{2713}".into()), truncated: false },
            Mark::CommandEnd { exit: Some(2) },
        ]
    }

    #[test]
    fn finds_every_mark_with_either_terminator() {
        assert_eq!(marks(&[SESSION]), session_marks());
    }

    #[test]
    fn a_mark_split_anywhere_is_still_found() {
        for cut in 0..=SESSION.len() {
            let (head, tail) = SESSION.split_at(cut);
            assert_eq!(marks(&[head, tail]), session_marks(), "cut at {cut}");
        }
        let bytes: Vec<&[u8]> = SESSION.chunks(1).collect();
        assert_eq!(marks(&bytes), session_marks(), "byte by byte");
    }

    #[test]
    fn what_the_shell_leaves_out_is_none() {
        assert_eq!(
            marks(&[b"\x1b]133;C\x07\x1b]133;D\x07\x1b]133;D;x\x07\x1b]133;A;aid=7\x07"]),
            [
                Mark::CommandStart { line: None, truncated: false },
                Mark::CommandEnd { exit: None },
                Mark::CommandEnd { exit: None },
                Mark::PromptStart { ours: false },
            ]
        );
    }

    #[test]
    fn other_escapes_are_passed_by_and_never_held() {
        let mut scanner = Scanner::default();
        let mut found = Vec::new();
        let clipboard = [b"\x1b]52;c;".as_slice(), &vec![b'A'; 1 << 20], b"\x07"].concat();
        for chunk in clipboard.chunks(4096) {
            scanner.scan(chunk, &mut |mark| found.push(mark));
        }
        scanner.scan(b"\x1b]0;title\x07\x1b]1337;x\x07\x1b]133;A\x07", &mut |mark| found.push(mark));
        assert_eq!(found, [Mark::PromptStart { ours: false }]);
        assert!(scanner.held.capacity() <= 64, "a clipboard OSC is not buffered: {}", scanner.held.capacity());
    }

    #[test]
    fn a_broken_escape_is_dropped_and_the_next_one_read() {
        let broken = b"\x1b]133;A\x1b[0m \x1b]133;D;1\x18 \x1b]7;http://x/y\x07\x1b]133;B\x07";
        assert_eq!(marks(&[broken]), [Mark::PromptEnd]);
    }

    #[test]
    fn a_long_command_line_is_cut_and_flagged() {
        let line = "x".repeat(MAX_MARK * 2);
        let bytes = format!("\x1b]133;C;cmdline_url={line}\x07\x1b]133;A\x07");
        let found = marks(&[bytes.as_bytes()]);
        let Mark::CommandStart { line: Some(kept), truncated: true } = &found[0] else { panic!("{found:?}") };
        assert!(kept.len() < MAX_MARK && kept.len() > MAX_MARK / 2);
        assert_eq!(found[1], Mark::PromptStart { ours: false });
    }

    #[test]
    fn a_cut_or_bad_percent_escape_stays_as_written() {
        let found = marks(&[b"\x1b]133;C;cmdline_url=100%25%zz%E2\x07"]);
        assert_eq!(found, [Mark::CommandStart { line: Some("100%%zz\u{FFFD}".into()), truncated: false }]);
    }

    #[test]
    fn our_prompt_says_it_is_ours() {
        assert_eq!(
            marks(&[b"\x1b]133;A;atelier\x07\x1b]133;A;aid=1\x07"]),
            [Mark::PromptStart { ours: true }, Mark::PromptStart { ours: false }]
        );
    }

    #[test]
    fn the_shell_is_at_our_prompt_from_our_prompt_mark_to_a_command() {
        let (mut tracker, now) = (Tracker::default(), Instant::now());
        assert!(!tracker.at_our_prompt(), "no shell said so");
        tracker.mark(Mark::PromptStart { ours: true }, now);
        assert!(tracker.at_our_prompt());
        tracker.mark(Mark::PromptEnd, now);
        assert!(tracker.at_our_prompt(), "the end of the prompt changes nothing");
        tracker.mark(Mark::CommandStart { line: None, truncated: false }, now);
        assert!(!tracker.at_our_prompt(), "a command runs");
        tracker.mark(Mark::CommandEnd { exit: Some(0) }, now);
        assert!(!tracker.at_our_prompt(), "done, the prompt not yet back");
        tracker.mark(Mark::PromptStart { ours: false }, now);
        assert!(!tracker.at_our_prompt(), "a prompt someone else drew, over ssh say");
    }

    #[test]
    fn a_command_runs_from_its_start_to_its_end_or_the_next_prompt() {
        let (mut tracker, now) = (Tracker::default(), Instant::now());
        assert!(tracker.running().is_none());
        tracker.mark(Mark::CommandStart { line: Some("cargo test".into()), truncated: false }, now);
        assert_eq!(tracker.running().and_then(|command| command.line.as_deref()), Some("cargo test"));
        tracker.mark(Mark::CommandEnd { exit: Some(0) }, now);
        assert!(tracker.running().is_none());
        tracker.mark(Mark::CommandStart { line: None, truncated: false }, now);
        assert!(tracker.running().is_some(), "running, its line unsaid");
        tracker.mark(Mark::PromptStart { ours: true }, now);
        assert!(tracker.running().is_none(), "the prompt back: over");
    }

    #[test]
    fn a_screen_clear_is_seen_however_it_is_split() {
        let output = b"old\x1b[H\x1b[2Jprompt";
        for cut in 0..=output.len() {
            let mut watch = ClearWatch::default();
            let (head, tail) = output.split_at(cut);
            let seen = [watch.sees_clear(head), watch.sees_clear(tail)];
            assert!(seen.contains(&true), "cut at {cut}");
        }
        let mut watch = ClearWatch::default();
        assert!(!watch.sees_clear(b"\x1b[2K\x1b[J text 2J"));
        assert!(!watch.sees_clear(b"\x1b[2"), "not yet");
    }

    #[test]
    fn a_command_is_its_start_and_end_in_the_folder_it_started_in() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut tracker = Tracker::default();
        let start = |line: &str| Mark::CommandStart { line: Some(line.into()), truncated: false };
        assert_eq!(tracker.mark(Mark::Cwd("/a".into()), at(0)), None);
        assert_eq!(tracker.mark(Mark::CommandEnd { exit: Some(0) }, at(1)), None, "no command ran");
        assert_eq!(tracker.mark(start("cd /b"), at(10)), None);
        let cd = tracker.mark(Mark::CommandEnd { exit: Some(0) }, at(12)).expect("done");
        assert_eq!(tracker.mark(Mark::Cwd("/b".into()), at(13)), None);
        assert_eq!(
            cd,
            Command {
                line: Some("cd /b".into()),
                truncated: false,
                cwd: Some("/a".into()),
                exit: Some(0),
                started: at(10),
                duration: Duration::from_millis(2),
            }
        );
        assert_eq!(tracker.cwd(), Some(std::path::Path::new("/b")));
        tracker.mark(start("sleep 9"), at(20));
        let cut_short = tracker.mark(Mark::PromptStart { ours: false }, at(25)).expect("the prompt is back");
        assert_eq!((cut_short.cwd, cut_short.exit), (Some("/b".into()), None));
        assert_eq!(tracker.mark(Mark::CommandEnd { exit: Some(1) }, at(26)), None, "already finished");
    }
}
