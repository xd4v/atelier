//! Images in a pane (`docs/plans/terminal-images.md`): the Kitty graphics protocol, the part pi
//! sends, taken out of a pane's output before the emulator sees it. This file reads the stream;
//! what an image becomes in the grid, and where it is kept, follow.

/// The most PNG one upload may carry; a bigger one is read to its end and dropped.
pub const MAX_UPLOAD: usize = 16 * 1024 * 1024;

/// What holds an image's place in the grid: one cell of it at the start of each of the image's
/// rows, from Unicode's private use (never drawn, never read as text). The cell's foreground says
/// which placement it is, its underline colour which row (`marker`, `read_marker`).
pub const PLACEHOLDER: char = '\u{10FFFD}';

/// A command's controls are a few short `key=value` pairs; past this, the rest is not read.
const MAX_CONTROLS: usize = 256;

/// A CSI is looked at for the two we answer or follow; past this, it is passed by unread.
const MAX_CSI: usize = 32;

const ESC: u8 = 0x1b;
/// CAN and SUB cancel an escape sequence.
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// A graphics command (`ESC _ G <controls> ; <payload> ESC \`), its chunks joined, its payload
/// decoded. A control not given keeps the protocol's default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// `a`: `t` transmit, `T` transmit and place, `p` place, `d` delete, `q` query.
    pub action: u8,
    /// `f`: 100 is PNG; 24 and 32 raw pixels, which are not taken.
    pub format: u32,
    /// `t`: `d` the payload itself; a file or shared memory are not taken.
    pub medium: u8,
    /// `o=z`: compressed, which is not taken.
    pub compressed: bool,
    /// `i`: the program's number for the image; 0 for none.
    pub id: u32,
    /// `c` and `r`: the cells it covers; 0 when not given.
    pub columns: u32,
    pub rows: u32,
    /// `C=1`: the cursor stays where it was.
    pub stay: bool,
    /// `q`: 1 keeps quiet on success, 2 on failure too.
    pub quiet: u8,
    /// `d`: what a delete deletes.
    pub delete: u8,
    /// The payload, decoded; empty when there is none, it is not base64, or it was too big.
    pub payload: Vec<u8>,
    /// Its payload passed `MAX_UPLOAD` and was dropped.
    pub too_big: bool,
}

impl Default for Command {
    fn default() -> Command {
        Command {
            action: b't',
            format: 32,
            medium: b'd',
            compressed: false,
            id: 0,
            columns: 0,
            rows: 0,
            stay: false,
            quiet: 0,
            delete: b'a',
            payload: Vec::new(),
            too_big: false,
        }
    }
}

/// What the filter saw, in the order it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    /// A whole graphics command; it is not passed on.
    Graphics(Command),
    /// `CSI 16 t`: the program asks a cell's size in pixels. Passed on.
    CellSizeAsked,
    /// Autowrap set (`CSI ? 7 h`, or a reset) or unset (`CSI ? 7 l`). Passed on.
    Autowrap(bool),
}

/// Standard base64, padded or not; `None` when it is not base64.
pub fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let text = text.strip_suffix(b"==").or_else(|| text.strip_suffix(b"=")).unwrap_or(text);
    if text.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
    let (mut bits, mut held) = (0u32, 0u32);
    for &byte in text {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
            bits &= (1 << held) - 1;
        }
    }
    Some(out)
}

/// The colours a placeholder cell carries: its placement (24 bits) as its foreground, its row as
/// its underline colour.
pub fn marker(placement: u32, row: u32) -> ([u8; 3], [u8; 3]) {
    let bytes = |n: u32| [(n >> 16) as u8, (n >> 8) as u8, n as u8];
    (bytes(placement), bytes(row))
}

/// A placeholder cell's placement and row, from its two colours.
pub fn read_marker(foreground: [u8; 3], underline: [u8; 3]) -> (u32, u32) {
    let number = |[a, b, c]: [u8; 3]| u32::from(a) << 16 | u32::from(b) << 8 | u32::from(c);
    (number(foreground), number(underline))
}

/// What an image placed at the cursor becomes, for the emulator to read: room below it (the
/// screen scrolling, as kitty scrolls for an image), then a placeholder at the start of each of
/// its rows on screen (`lines` at most), the program's cursor and style saved around them and
/// autowrap off while they are written, so a wide image is cut, not wrapped. Then the cursor
/// where kitty leaves it: on the image's last row past its last column, or where it was (`stay`).
pub fn placement_bytes(placement: u32, columns: u32, rows: u32, lines: u32, stay: bool, autowrap: bool) -> Vec<u8> {
    use std::io::Write;
    let written = rows.clamp(1, lines.max(1));
    let mut bytes = Vec::with_capacity(64 * written as usize);
    let (foreground, _) = marker(placement, 0);
    let mut write = |args: std::fmt::Arguments| bytes.write_fmt(args).expect("writing to a Vec cannot fail");
    if written > 1 {
        write(format_args!("{}\x1b[{}A", "\n".repeat(written as usize - 1), written - 1));
    }
    write(format_args!("\x1b7\x1b[?7l"));
    let [r, g, b] = foreground;
    for row in 0..written {
        let (_, [ur, ug, ub]) = marker(placement, row);
        write(format_args!("\x1b8"));
        if row > 0 {
            write(format_args!("\x1b[{row}B"));
        }
        write(format_args!("\x1b[0;38;2;{r};{g};{b};58;2;{ur};{ug};{ub}m{PLACEHOLDER}"));
    }
    if autowrap {
        write(format_args!("\x1b[?7h"));
    }
    write(format_args!("\x1b8"));
    if !stay {
        if rows > 1 {
            write(format_args!("\x1b[{}B", rows - 1));
        }
        write(format_args!("\x1b[{columns}C"));
    }
    bytes
}

/// The most base64 an upload is kept to: `MAX_UPLOAD` decoded.
const MAX_BASE64: usize = MAX_UPLOAD.div_ceil(3) * 4;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    /// After ESC, held until the next byte says what it starts.
    Escape,
    /// After `ESC _`: a graphics command if `G` follows.
    ApcStart,
    /// Inside a CSI, passed on as it goes.
    Csi,
    /// Inside a graphics command.
    Graphics,
    /// After ESC inside one: `\` ends it, anything else cuts it off.
    GraphicsEscape,
}

/// The pane's output with graphics commands taken out, the rest passed on byte for byte. Reads
/// output that arrives in pieces, a command split across them included.
#[derive(Default)]
pub struct Filter {
    state: State,
    /// The CSI so far, while short enough to be one we look at.
    csi: Vec<u8>,
    csi_long: bool,
    /// This chunk's controls, then whether its payload has started.
    controls: Vec<u8>,
    in_payload: bool,
    /// The base64 of the upload so far, its chunks joined; and whether it passed `MAX_BASE64`.
    upload: Vec<u8>,
    too_big: bool,
    /// A command whose chunks are still coming (`m=1`).
    pending: Option<Command>,
}

impl Filter {
    /// Passes `input` on to `out`, minus what it takes; each thing seen is given to `seen` at its
    /// place in the stream, with `out` to add bytes there.
    pub fn feed(&mut self, input: &[u8], out: &mut Vec<u8>, seen: &mut impl FnMut(Seen, &mut Vec<u8>)) {
        let mut at = 0;
        while at < input.len() {
            match self.state {
                State::Ground => match input[at..].iter().position(|byte| *byte == ESC) {
                    Some(offset) => {
                        out.extend_from_slice(&input[at..at + offset]);
                        at += offset + 1;
                        self.state = State::Escape;
                    }
                    None => {
                        out.extend_from_slice(&input[at..]);
                        return;
                    }
                },
                State::Escape => {
                    let byte = input[at];
                    at += 1;
                    match byte {
                        b'_' => self.state = State::ApcStart,
                        // The first ESC passes; the second is held in its turn.
                        ESC => out.push(ESC),
                        b'[' => {
                            out.extend_from_slice(&[ESC, b'[']);
                            (self.csi_long, self.state) = (false, State::Csi);
                            self.csi.clear();
                        }
                        b'c' => {
                            out.extend_from_slice(&[ESC, b'c']);
                            self.state = State::Ground;
                            seen(Seen::Autowrap(true), out);
                        }
                        _ => {
                            out.extend_from_slice(&[ESC, byte]);
                            self.state = State::Ground;
                        }
                    }
                }
                State::ApcStart => {
                    if input[at] == b'G' {
                        at += 1;
                        self.start_chunk();
                        self.state = State::Graphics;
                    } else {
                        // Not ours: passed on, its byte read again from the ground.
                        out.extend_from_slice(&[ESC, b'_']);
                        self.state = State::Ground;
                    }
                }
                State::Csi => {
                    let byte = input[at];
                    at += 1;
                    match byte {
                        0x40..=0x7e => {
                            out.push(byte);
                            self.state = State::Ground;
                            if let Some(thing) = self.csi_seen(byte) {
                                seen(thing, out);
                            }
                        }
                        // Cut off by a new sequence.
                        ESC => self.state = State::Escape,
                        CAN | SUB => {
                            out.push(byte);
                            self.state = State::Ground;
                        }
                        _ => {
                            out.push(byte);
                            match self.csi.len() < MAX_CSI {
                                true => self.csi.push(byte),
                                false => self.csi_long = true,
                            }
                        }
                    }
                }
                State::Graphics => {
                    let rest = &input[at..];
                    let end = rest.iter().position(|byte| matches!(*byte, ESC | CAN | SUB)).unwrap_or(rest.len());
                    self.hold(&rest[..end]);
                    at += end;
                    let Some(&byte) = input.get(at) else { return };
                    at += 1;
                    self.state = match byte {
                        ESC => State::GraphicsEscape,
                        _ => {
                            self.cancel();
                            State::Ground
                        }
                    };
                }
                State::GraphicsEscape => {
                    if input[at] == b'\\' {
                        at += 1;
                        self.state = State::Ground;
                        if let Some(command) = self.finish_chunk() {
                            seen(Seen::Graphics(command), out);
                        }
                    } else {
                        // Cut off by a new sequence: this byte belongs to it.
                        self.cancel();
                        self.state = State::Escape;
                    }
                }
            }
        }
    }

    fn start_chunk(&mut self) {
        self.controls.clear();
        self.in_payload = false;
        if self.pending.is_none() {
            self.upload.clear();
            self.too_big = false;
        }
    }

    /// A piece of a chunk: its controls up to `;`, then its base64.
    fn hold(&mut self, mut bytes: &[u8]) {
        if !self.in_payload {
            let end = bytes.iter().position(|byte| *byte == b';');
            let controls = &bytes[..end.unwrap_or(bytes.len())];
            let room = MAX_CONTROLS.saturating_sub(self.controls.len());
            self.controls.extend_from_slice(&controls[..controls.len().min(room)]);
            let Some(end) = end else { return };
            self.in_payload = true;
            bytes = &bytes[end + 1..];
        }
        if self.too_big || self.upload.len() + bytes.len() > MAX_BASE64 {
            self.too_big = true;
            self.upload = Vec::new();
            return;
        }
        self.upload.extend_from_slice(bytes);
    }

    /// A chunk ended: the command, when it was its last.
    fn finish_chunk(&mut self) -> Option<Command> {
        // A later chunk carries only `m` and `q`; the first, everything else.
        let first = self.pending.is_none();
        let mut command = self.pending.take().unwrap_or_default();
        let mut more = false;
        for (key, value) in controls(&self.controls) {
            match key {
                b'm' => more = value == b"1",
                b'q' => command.quiet = number(value) as u8,
                _ if first => apply(&mut command, key, value),
                _ => {}
            }
        }
        if more {
            self.pending = Some(command);
            return None;
        }
        command.too_big = self.too_big;
        command.payload = match self.too_big {
            true => Vec::new(),
            false => base64(&self.upload).unwrap_or_default(),
        };
        self.upload = Vec::new();
        Some(command)
    }

    /// A command cut off or cancelled: dropped, with any chunks before it.
    fn cancel(&mut self) {
        self.pending = None;
        self.upload = Vec::new();
        self.too_big = false;
    }

    fn csi_seen(&self, last: u8) -> Option<Seen> {
        if self.csi_long {
            return None;
        }
        match (last, self.csi.as_slice()) {
            (b't', b"16") => Some(Seen::CellSizeAsked),
            (b'h' | b'l', [b'?', params @ ..]) if params.split(|byte| *byte == b';').any(|param| param == b"7") => {
                Some(Seen::Autowrap(last == b'h'))
            }
            _ => None,
        }
    }
}

/// A command's `key=value` pairs.
fn controls(text: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    text.split(|byte| *byte == b',').filter_map(|pair| match pair {
        [key, b'=', value @ ..] => Some((*key, value)),
        _ => None,
    })
}

/// A control's number; 0 when it is not one.
fn number(value: &[u8]) -> u32 {
    std::str::from_utf8(value).ok().and_then(|text| text.parse().ok()).unwrap_or(0)
}

fn apply(command: &mut Command, key: u8, value: &[u8]) {
    let letter = value.first().copied().unwrap_or(0);
    match key {
        b'a' => command.action = letter,
        b'f' => command.format = number(value),
        b't' => command.medium = letter,
        b'o' => command.compressed = letter == b'z',
        b'i' => command.id = number(value),
        b'c' => command.columns = number(value),
        b'r' => command.rows = number(value),
        b'C' => command.stay = value == b"1",
        b'd' => command.delete = letter,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a whole input gives, fed in pieces split at `splits`.
    fn filtered(input: &[u8], splits: &[usize]) -> (Vec<u8>, Vec<(usize, Seen)>) {
        let mut filter = Filter::default();
        let (mut out, mut seen) = (Vec::new(), Vec::new());
        let mut from = 0;
        for at in splits.iter().copied().chain([input.len()]) {
            filter.feed(&input[from..at], &mut out, &mut |thing, out| seen.push((out.len(), thing)));
            from = at;
        }
        (out, seen)
    }

    fn whole(input: &[u8]) -> (Vec<u8>, Vec<(usize, Seen)>) {
        filtered(input, &[])
    }

    #[test]
    fn base64_reads_padded_and_unpadded_text_and_refuses_the_rest() {
        assert_eq!(base64(b"aGVsbG8="), Some(b"hello".to_vec()));
        assert_eq!(base64(b"aGVsbG8"), Some(b"hello".to_vec()));
        assert_eq!(base64(b"aGk="), Some(b"hi".to_vec()));
        assert_eq!(base64(b"+/+/"), Some(vec![0xfb, 0xff, 0xbf]));
        assert_eq!(base64(b""), Some(Vec::new()));
        assert_eq!(base64(b"aGk*"), None, "not base64");
        assert_eq!(base64(b"a"), None, "one character is no byte");
    }

    #[test]
    fn output_with_no_graphics_passes_byte_for_byte() {
        let input = b"plain \x1b[1;31mred\x1b[0m \x1b]0;title\x07 \x1b_Xnot ours\x1b\\ end\x1b";
        let (out, seen) = filtered(input, &[3, 9, 30]);
        assert_eq!(out, &input[..input.len() - 1], "all but the ESC at the end, held for what follows");
        assert!(seen.is_empty());
        let mut filter = Filter::default();
        let mut out = Vec::new();
        filter.feed(b"\x1b", &mut out, &mut |_, _| {});
        filter.feed(b"[0m", &mut out, &mut |_, _| {});
        assert_eq!(out, b"\x1b[0m", "then given with it");
    }

    #[test]
    fn a_graphics_command_is_taken_out_at_its_place_whole_however_it_is_split() {
        let input = b"before\x1b_Ga=T,f=100,q=2,c=10,r=5,i=7,C=1;aGVsbG8=\x1b\\after";
        let expected = Command {
            action: b'T',
            format: 100,
            id: 7,
            columns: 10,
            rows: 5,
            stay: true,
            quiet: 2,
            payload: b"hello".to_vec(),
            ..Command::default()
        };
        for split in 0..=input.len() {
            let (out, seen) = filtered(input, &[split]);
            assert_eq!(out, b"beforeafter", "split at {split}");
            assert_eq!(seen, [(6, Seen::Graphics(expected.clone()))], "split at {split}");
        }
    }

    #[test]
    fn chunks_join_into_one_command_its_controls_the_first_s() {
        let input = b"\x1b_Ga=T,f=100,i=3,m=1;aGVs\x1b\\\x1b_Gm=1;bG8g\x1b\\\x1b_Gm=0;d29ybGQ=\x1b\\!";
        let (out, seen) = whole(input);
        assert_eq!(out, b"!");
        let [(0, Seen::Graphics(command))] = &seen[..] else { panic!("{seen:?}") };
        assert_eq!((command.action, command.id, &command.payload[..]), (b'T', 3, &b"hello world"[..]));
    }

    #[test]
    fn the_other_commands_pi_sends_are_read() {
        let (_, seen) = whole(b"\x1b_Ga=p,q=2,i=4,c=8,r=2,C=1\x1b\\\x1b_Ga=d,d=I,i=4,q=2\x1b\\\x1b_Ga=d,d=A,q=2\x1b\\");
        let commands: Vec<(u8, u32, u32, u8)> = seen
            .into_iter()
            .map(|(_, thing)| match thing {
                Seen::Graphics(c) => (c.action, c.id, c.columns, c.delete),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(commands, [(b'p', 4, 8, b'a'), (b'd', 4, 0, b'I'), (b'd', 0, 0, b'A')]);
    }

    #[test]
    fn an_upload_past_its_bound_is_dropped_and_still_taken_out() {
        let chunk = vec![b'A'; 4096];
        let mut input = b"\x1b_Ga=T,f=100,m=1;".to_vec();
        for _ in 0..(MAX_UPLOAD / 3 * 4 / 4096 + 2) {
            input.extend_from_slice(&chunk);
            input.extend_from_slice(b"\x1b\\\x1b_Gm=1;");
        }
        input.extend_from_slice(b"AAAA\x1b\\\x1b_Gm=0;AAAA\x1b\\x");
        let (out, seen) = whole(&input);
        assert_eq!(out, b"x");
        let [(0, Seen::Graphics(command))] = &seen[..] else { panic!("one command") };
        assert!(command.too_big && command.payload.is_empty());
    }

    #[test]
    fn a_cell_size_question_and_autowrap_are_seen_and_passed_on() {
        let input = b"a\x1b[16tb\x1b[?7lc\x1b[?25;7hd\x1bce\x1b[16;1tf";
        let (out, seen) = filtered(input, &[2, 4, 13]);
        assert_eq!(out, input);
        assert_eq!(
            seen,
            [
                (6, Seen::CellSizeAsked),
                (12, Seen::Autowrap(false)),
                (21, Seen::Autowrap(true)),
                (24, Seen::Autowrap(true))
            ]
        );
    }

    #[test]
    fn a_cancelled_command_is_dropped_and_what_follows_read() {
        let (out, seen) = whole(b"\x1b_Ga=T;aGk=\x18after\x1b_Ga=q,i=1;\x1b\\");
        assert_eq!(out, b"after");
        assert_eq!(seen.len(), 1, "only the whole one");
    }
}
