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

/// The most PNG a pane keeps, and the most placements: past either, the least recently placed
/// goes first, and its cells draw nothing.
pub const MAX_STORED: usize = 64 * 1024 * 1024;
pub const MAX_PLACEMENTS: usize = 4096;

/// The tallest or widest an image is placed, in cells: far past any screen.
const MAX_CELLS: u32 = 10_000;

/// An image a pane keeps: its PNG, its size in pixels, and a key no other image in the app has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub key: u64,
    pub png: std::sync::Arc<[u8]>,
    pub width: u32,
    pub height: u32,
}

/// A placement: its image, and the cells it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub image: Image,
    pub columns: u32,
    pub rows: u32,
}

/// What a pane knows that its images are drawn with: its screen and a cell's size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pane {
    pub lines: u32,
    pub cell_width: u32,
    pub cell_height: u32,
}

/// The bytes every PNG starts with.
pub const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// A PNG's size in pixels, from its header; `None` when it is not a PNG.
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || !png.starts_with(PNG_SIGNATURE) || &png[12..16] != b"IHDR" {
        return None;
    }
    let read = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    Some((read(16), read(20)))
}

/// The cells an image covers: as asked, the side not asked kept to its shape, or its own size in
/// cells when nothing is asked; at least one, at most `MAX_CELLS`.
pub fn cells(columns: u32, rows: u32, (width, height): (u32, u32), pane: Pane) -> (u32, u32) {
    let (cell_width, cell_height) = (f64::from(pane.cell_width.max(1)), f64::from(pane.cell_height.max(1)));
    let (width, height) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let (columns, rows) = match (f64::from(columns), f64::from(rows)) {
        (0.0, 0.0) => ((width / cell_width).ceil(), (height / cell_height).ceil()),
        (columns, 0.0) => (columns, (height * (columns * cell_width / width) / cell_height).ceil()),
        (0.0, rows) => ((width * (rows * cell_height / height) / cell_width).ceil(), rows),
        both => both,
    };
    // `as` saturates: a size past u32 is MAX_CELLS like any other.
    let fit = |cells: f64| (cells as u32).clamp(1, MAX_CELLS);
    (fit(columns), fit(rows))
}

/// Keys images get, unique in the app, so a view's cache never mistakes one pane's for another's.
static NEXT_KEY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A pane's images and their placements, bounded.
#[derive(Default)]
pub struct Store {
    /// Each image by its key, with when it was last sent or placed.
    images: std::collections::HashMap<u64, (Image, u64)>,
    /// The program's numbers for its images.
    by_id: std::collections::HashMap<u32, u64>,
    /// Each placement: its image, columns and rows; and their order, oldest first.
    placements: std::collections::HashMap<u32, (u64, u32, u32)>,
    order: std::collections::VecDeque<u32>,
    /// The last placement number given (1 to 2^24 - 1, then round again).
    last: u32,
    /// The image every refused one is placed as: no pixels, so its cells say it could not be shown.
    broken: Option<u64>,
    /// Counts sends and placements, to know which image was used least lately.
    clock: u64,
    bytes: usize,
}

impl Store {
    /// The placement a placeholder names, while it and its image are kept.
    pub fn placed(&self, placement: u32) -> Option<Placed> {
        let (key, columns, rows) = *self.placements.get(&placement)?;
        let (image, _) = self.images.get(&key)?;
        Some(Placed { image: image.clone(), columns, rows })
    }

    /// Keeps a PNG the program sent, under its number when it gave one (replacing the image it
    /// had), and says what it is kept as; `None` when it is not a PNG.
    fn transmit(&mut self, id: u32, png: Vec<u8>) -> Option<u64> {
        let (width, height) = png_size(&png)?;
        if let Some(old) = self.by_id.remove(&id).filter(|_| id != 0) {
            self.forget(old);
        }
        let key = NEXT_KEY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.bytes += png.len();
        self.clock += 1;
        self.images.insert(key, (Image { key, png: png.into(), width, height }, self.clock));
        if id != 0 {
            self.by_id.insert(id, key);
        }
        // Past its bound, the image used least lately goes; a few images, so a walk is cheap.
        while self.bytes > MAX_STORED {
            let Some((&oldest, _)) = self.images.iter().filter(|(k, _)| **k != key).min_by_key(|(_, (_, used))| used)
            else {
                break;
            };
            self.forget(oldest);
        }
        Some(key)
    }

    /// The image a refused one is placed as, made once: no pixels, never under a program's number.
    fn broken(&mut self) -> u64 {
        if let Some(key) = self.broken.filter(|key| self.images.contains_key(key)) {
            return key;
        }
        let key = NEXT_KEY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let image = Image { key, png: std::sync::Arc::from([]), width: 0, height: 0 };
        self.images.insert(key, (image, self.clock));
        self.broken = Some(key);
        key
    }

    /// Places a kept image: the placement's number.
    fn place(&mut self, key: u64, columns: u32, rows: u32) -> u32 {
        self.last = self.last % 0xff_ffff + 1;
        let placement = self.last;
        self.placements.insert(placement, (key, columns, rows));
        self.order.retain(|kept| *kept != placement);
        self.order.push_back(placement);
        while self.order.len() > MAX_PLACEMENTS {
            if let Some(oldest) = self.order.pop_front() {
                self.placements.remove(&oldest);
            }
        }
        self.clock += 1;
        if let Some((_, used)) = self.images.get_mut(&key) {
            *used = self.clock;
        }
        placement
    }

    /// `a=d`: `i`/`I` the placements of one image (`I` the image too), `a`/`A` every placement
    /// (`A` every image too). The other ways kitty deletes (by cell, by column) are not taken.
    fn delete(&mut self, what: u8, id: u32) {
        match what {
            b'i' | b'I' => {
                let Some(&key) = self.by_id.get(&id) else { return };
                self.placements.retain(|_, (image, _, _)| *image != key);
                let placements = &self.placements;
                self.order.retain(|placement| placements.contains_key(placement));
                if what == b'I' {
                    self.forget(key);
                }
            }
            b'a' | b'A' => {
                self.placements.clear();
                self.order.clear();
                if what == b'A' {
                    (self.images, self.by_id, self.bytes) = Default::default();
                }
            }
            _ => {}
        }
    }

    fn forget(&mut self, key: u64) {
        if let Some((image, _)) = self.images.remove(&key) {
            self.bytes -= image.png.len();
        }
        self.by_id.retain(|_, kept| *kept != key);
    }

    /// The PNG it keeps, in bytes.
    #[cfg(test)]
    fn bytes(&self) -> usize {
        self.bytes
    }
}

/// What a command does: the bytes it leaves in the stream for the emulator (an image placed), and
/// what is answered to the program, if anything: only to a command with a number, `OK` unless
/// `q` is 1 or 2, a refusal unless it is 2.
pub fn respond(store: &mut Store, command: Command, pane: Pane, autowrap: bool) -> (Vec<u8>, Option<Vec<u8>>) {
    type Refusal = (&'static str, &'static str);
    let (id, quiet) = (command.id, command.quiet);
    let answer = |result: Result<(), Refusal>| match result {
        _ if id == 0 => None,
        Ok(()) if quiet == 0 => Some(format!("\x1b_Gi={id};OK\x1b\\").into_bytes()),
        Err((code, why)) if quiet < 2 => Some(format!("\x1b_Gi={id};{code}:{why}\x1b\\").into_bytes()),
        _ => None,
    };
    let taken = match command.format == 100 && command.medium == b'd' && !command.compressed {
        true => Ok(()),
        false => Err(("EINVAL", "only PNG sent in the command is taken")),
    };
    let place = |store: &mut Store, key: u64| {
        let Some((image, _)) = store.images.get(&key) else { return Vec::new() };
        let (columns, rows) = cells(command.columns, command.rows, (image.width, image.height), pane);
        let placement = store.place(key, columns, rows);
        placement_bytes(placement, columns, rows, pane.lines, command.stay, autowrap)
    };
    match command.action {
        b'q' => (Vec::new(), answer(taken)),
        b't' | b'T' => {
            let size = match command.too_big {
                true => Err(("EFBIG", "past the 16 MB an image may be")),
                false => Ok(()),
            };
            let kept =
                taken.and(size).and_then(|()| store.transmit(id, command.payload).ok_or(("EBADPNG", "not a PNG")));
            match kept {
                Ok(key) if command.action == b'T' => (place(store, key), answer(Ok(()))),
                Ok(_) => (Vec::new(), answer(Ok(()))),
                // Placed all the same, as the broken image: the pane says so where it would be,
                // even when the program asked to hear nothing.
                Err(refused) if command.action == b'T' => {
                    let key = store.broken();
                    (place(store, key), answer(Err(refused)))
                }
                Err(refused) => (Vec::new(), answer(Err(refused))),
            }
        }
        b'p' => match store.by_id.get(&id).copied() {
            Some(key) => (place(store, key), answer(Ok(()))),
            None => (Vec::new(), answer(Err(("ENOENT", "no image with that number")))),
        },
        b'd' => {
            store.delete(command.delete, id);
            (Vec::new(), None)
        }
        _ => (Vec::new(), None),
    }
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
                    // Its parameters and intermediates, as one slice: colourful output is mostly these.
                    let rest = &input[at..];
                    let end = rest.iter().position(|byte| !(0x20..=0x3f).contains(byte)).unwrap_or(rest.len());
                    out.extend_from_slice(&rest[..end]);
                    let room = MAX_CSI - self.csi.len();
                    self.csi_long |= end > room;
                    self.csi.extend_from_slice(&rest[..end.min(room)]);
                    at += end;
                    let Some(&byte) = input.get(at) else { return };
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
                        // A control inside a CSI is carried out, not one of its parameters.
                        _ => out.push(byte),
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

    /// A real PNG, `width` x `height`: its signature and header, enough for what is read here.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&width.to_be_bytes());
        png.extend_from_slice(&height.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        png
    }

    const PANE: Pane = Pane { lines: 24, cell_width: 10, cell_height: 20 };

    fn command(action: u8, id: u32, payload: Vec<u8>) -> Command {
        Command { action, format: 100, id, quiet: 0, payload, ..Command::default() }
    }

    #[test]
    fn a_png_s_size_is_read_from_its_header() {
        assert_eq!(png_size(&png(640, 480)), Some((640, 480)));
        assert_eq!(png_size(b"GIF89a not a png at all"), None);
        assert_eq!(png_size(&png(1, 1)[..20]), None, "cut short");
    }

    #[test]
    fn an_image_covers_the_cells_asked_its_shape_kept_on_a_side_not_asked() {
        assert_eq!(cells(8, 3, (640, 480), PANE), (8, 3), "as asked");
        assert_eq!(cells(32, 0, (640, 480), PANE), (32, 12), "320 px wide: 240 px tall, 12 rows");
        assert_eq!(cells(0, 12, (640, 480), PANE), (32, 12));
        assert_eq!(cells(0, 0, (95, 41), PANE), (10, 3), "its own size, rounded up");
        assert_eq!(cells(0, 0, (1, 1), PANE), (1, 1));
        assert_eq!(cells(0, 0, (1, 1_000_000), PANE).1, MAX_CELLS);
    }

    #[test]
    fn transmit_and_place_keeps_the_image_and_places_it_at_the_cursor() {
        let mut store = Store::default();
        let placing = Command { columns: 4, rows: 2, stay: true, ..command(b'T', 7, png(40, 40)) };
        let (bytes, reply) = respond(&mut store, placing, PANE, true);
        assert_eq!(bytes, placement_bytes(1, 4, 2, 24, true, true), "placement 1, as asked");
        assert_eq!(reply.as_deref(), Some(&b"\x1b_Gi=7;OK\x1b\\"[..]), "an id and no q: told OK");
        let placed = store.placed(1).expect("kept");
        assert_eq!(
            (placed.columns, placed.rows, placed.image.width, &placed.image.png[..]),
            (4, 2, 40, &png(40, 40)[..])
        );
        // Placed again by its number, with nothing sent again: a new placement of the same image.
        let again = Command { columns: 2, rows: 1, quiet: 2, ..command(b'p', 7, Vec::new()) };
        let (bytes, reply) = respond(&mut store, again, PANE, false);
        assert_eq!((bytes, reply), (placement_bytes(2, 2, 1, 24, false, false), None), "q=2: quiet");
        assert_eq!(store.placed(2).unwrap().image, placed.image);
    }

    #[test]
    fn what_cannot_be_drawn_is_refused_out_loud_unless_asked_to_be_quiet() {
        let mut store = Store::default();
        let refused = |store: &mut Store, command: Command| respond(store, command, PANE, true);
        let (_, reply) = refused(&mut store, command(b'T', 3, b"not a png".to_vec()));
        assert!(reply.unwrap().starts_with(b"\x1b_Gi=3;EBADPNG:"));
        let raw = Command { format: 32, ..command(b'T', 3, png(1, 1)) };
        assert!(refused(&mut store, raw).1.unwrap().starts_with(b"\x1b_Gi=3;EINVAL:"));
        let big = Command { too_big: true, ..command(b'T', 3, Vec::new()) };
        assert!(refused(&mut store, big).1.unwrap().starts_with(b"\x1b_Gi=3;EFBIG:"));
        assert!(refused(&mut store, command(b'p', 9, Vec::new())).1.unwrap().starts_with(b"\x1b_Gi=9;ENOENT:"));
        let quiet = Command { quiet: 2, ..command(b'p', 9, Vec::new()) };
        assert_eq!(refused(&mut store, quiet), (Vec::new(), None));
        assert_eq!(refused(&mut store, command(b'T', 0, b"x".to_vec())).1, None, "no id: no one to answer");
    }

    #[test]
    fn an_image_refused_still_takes_its_cells_so_the_pane_says_it_could_not_be_shown() {
        let mut store = Store::default();
        let broken = |id| Command { columns: 4, rows: 2, quiet: 2, ..command(b'T', id, b"not a png".to_vec()) };
        let (bytes, reply) = respond(&mut store, broken(3), PANE, true);
        assert_eq!((bytes, reply), (placement_bytes(1, 4, 2, 24, false, true), None), "pi asked for quiet");
        let placed = store.placed(1).expect("its cells held");
        assert!(placed.image.png.is_empty(), "nothing to draw: the view says it could not be shown");
        assert_eq!((placed.columns, placed.rows), (4, 2));
        respond(&mut store, broken(4), PANE, true);
        assert_eq!(store.placed(2).unwrap().image.key, placed.image.key, "one broken image for all");
        let again = Command { quiet: 2, ..command(b'p', 3, Vec::new()) };
        assert!(respond(&mut store, again, PANE, true).0.is_empty(), "nothing kept under its number");
        assert!(respond(&mut store, command(b't', 5, b"x".to_vec()), PANE, true).0.is_empty(), "sent, not placed");
    }

    #[test]
    fn a_query_is_answered_for_what_is_taken() {
        let mut store = Store::default();
        let (bytes, reply) = respond(&mut store, command(b'q', 31, png(1, 1)), PANE, true);
        assert!(bytes.is_empty() && store.placed(1).is_none(), "a question keeps nothing");
        assert_eq!(reply.as_deref(), Some(&b"\x1b_Gi=31;OK\x1b\\"[..]));
        let file = Command { medium: b'f', ..command(b'q', 31, Vec::new()) };
        assert!(respond(&mut store, file, PANE, true).1.unwrap().starts_with(b"\x1b_Gi=31;EINVAL:"));
    }

    #[test]
    fn deletes_drop_an_image_or_every_placement() {
        let mut store = Store::default();
        let quiet = |action, id, payload| Command { quiet: 2, columns: 1, rows: 1, ..command(action, id, payload) };
        respond(&mut store, quiet(b'T', 1, png(2, 2)), PANE, true);
        respond(&mut store, quiet(b'T', 2, png(2, 2)), PANE, true);
        respond(&mut store, Command { delete: b'I', ..quiet(b'd', 1, Vec::new()) }, PANE, true);
        assert!(store.placed(1).is_none() && store.placed(2).is_some(), "d=I: that image");
        assert!(respond(&mut store, Command { quiet: 0, ..quiet(b'p', 1, Vec::new()) }, PANE, true).1.is_some());
        respond(&mut store, Command { delete: b'a', ..quiet(b'd', 0, Vec::new()) }, PANE, true);
        assert!(store.placed(2).is_none(), "d=a: every placement");
        let (bytes, _) = respond(&mut store, quiet(b'p', 2, Vec::new()), PANE, true);
        assert!(!bytes.is_empty(), "its image kept, to be placed again");
        respond(&mut store, Command { delete: b'A', ..quiet(b'd', 0, Vec::new()) }, PANE, true);
        assert!(respond(&mut store, quiet(b'p', 2, Vec::new()), PANE, true).0.is_empty(), "d=A: images too");
    }

    #[test]
    fn a_pane_keeps_its_images_and_placements_bounded_the_oldest_going_first() {
        let mut store = Store::default();
        for id in 1..=MAX_PLACEMENTS as u32 + 1 {
            respond(&mut store, Command { quiet: 2, columns: 1, rows: 1, ..command(b'T', id, png(1, 1)) }, PANE, true);
        }
        assert!(store.placed(1).is_none(), "the oldest placement gone");
        assert!(store.placed(MAX_PLACEMENTS as u32 + 1).is_some());
        let mut store = Store::default();
        let big = |width| {
            let mut png = png(width, 1);
            png.resize(MAX_STORED / 3, 0);
            png
        };
        for id in 1..=4 {
            store.transmit(id, big(id));
        }
        assert!(store.bytes() <= MAX_STORED, "kept within its bound");
        let (bytes, _) = respond(&mut store, Command { quiet: 2, ..command(b'p', 1, Vec::new()) }, PANE, true);
        assert!(bytes.is_empty(), "the first sent, gone");
        assert!(!respond(&mut store, Command { quiet: 2, ..command(b'p', 4, Vec::new()) }, PANE, true).0.is_empty());
    }

    #[test]
    fn a_cancelled_command_is_dropped_and_what_follows_read() {
        let (out, seen) = whole(b"\x1b_Ga=T;aGk=\x18after\x1b_Ga=q,i=1;\x1b\\");
        assert_eq!(out, b"after");
        assert_eq!(seen.len(), 1, "only the whole one");
    }
}
