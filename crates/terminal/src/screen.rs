//! What the view draws, read from the emulator: each changed row as runs of text sharing a style,
//! with every colour resolved through the app's palette, and the cursor.

use std::ops::Range;

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionRange, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, TermDamage, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape as VteCursorShape, CursorStyle, NamedColor, Rgb};

use crate::graphics::{self, PLACEHOLDER};
use crate::keys::{Modes, MouseMode};

/// The colours a terminal draws with, as `0xRRGGBB`. The app fills it from its theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// The 16 colours programs name: black, red, green, yellow, blue, magenta, cyan, white, then
    /// their bright variants.
    pub ansi: [u32; 16],
    pub foreground: u32,
    pub background: u32,
    /// Text drawn dim (SGR 2) in the default colour.
    pub dim_foreground: u32,
}

/// A stretch of one row drawn in one style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The first column it covers.
    pub column: usize,
    /// How many columns it covers: wide characters take two.
    pub columns: usize,
    pub text: String,
    pub foreground: u32,
    /// `None` is the terminal's own background: nothing to paint.
    pub background: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    /// Every character in it is two columns wide; otherwise every one is one column.
    pub wide: bool,
}

/// Where the cursor is drawn, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    pub column: usize,
    pub shape: CursorShape,
    /// It blinks, unless the program asked for a steady cursor.
    pub blinking: bool,
}

/// A cell on screen, and which half of it: a selection that starts on a cell's right half starts
/// after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPoint {
    pub line: usize,
    pub column: usize,
    pub right_half: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionKind {
    /// Character by character: a drag.
    Simple,
    /// Whole words: a double click.
    Word,
    /// Whole lines: a triple click.
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
    HollowBlock,
}

/// A placeholder cell of an image (`graphics::PLACEHOLDER`): where it is on its line, which
/// placement it holds the place of, and which of the image's rows it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub column: usize,
    pub placement: u32,
    pub row: u32,
}

/// A phrase found in a pane: its first and last cell in the grid, `(line, column)`, lines below 0
/// in the history above the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub start: (i32, usize),
    pub end: (i32, usize),
}

/// The most places a find keeps: past it, `1000+`.
pub const MAX_FOUND: usize = 1000;

/// What changed on screen since the last frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub columns: usize,
    pub lines: usize,
    /// Every row changed (a resize, a clear, the first frame): drop anything kept from before.
    pub full: bool,
    /// The rows that changed, by viewport line, each as its runs.
    pub rows: Vec<(usize, Vec<Run>)>,
    /// The image cells on each of those rows, line for line with `rows`.
    pub tiles: Vec<(usize, Vec<Tile>)>,
    /// `None` when the program hid it, or it is scrolled out of view.
    pub cursor: Option<Cursor>,
    pub modes: Modes,
    /// The selected columns of each line on screen that has some, in order.
    pub selection: Vec<(usize, Range<usize>)>,
    /// How many lines of history are scrolled into view: 0 is the live screen.
    pub scrolled: usize,
}

/// An emulator of `columns` x `lines` keeping `scrollback` lines of history. Its cursor blinks
/// unless a program asks for a steady one (§16 Terminal).
pub fn new_term<L: EventListener>(columns: usize, lines: usize, scrollback: usize, listener: L) -> Term<L> {
    let config = Config {
        scrolling_history: scrollback,
        default_cursor_style: CursorStyle { shape: VteCursorShape::Block, blinking: true },
        // A program may ask for it (`CSI > 1 u`), and be told it has it (`CSI ? u`).
        kitty_keyboard: true,
        ..Config::default()
    };
    Term::new(config, &TermSize::new(columns, lines), listener)
}

/// The grid point under a cell on screen, given how far history is scrolled.
fn grid_point<L: EventListener>(term: &Term<L>, at: CellPoint) -> (Point, Side) {
    let line = Line(at.line as i32 - term.grid().display_offset() as i32);
    let column = Column(at.column.min(term.columns().saturating_sub(1)));
    (Point::new(line, column), if at.right_half { Side::Right } else { Side::Left })
}

/// Starts a selection at a cell on screen (scrolled history included).
pub fn select<L: EventListener>(term: &mut Term<L>, at: CellPoint, kind: SelectionKind) {
    let (point, side) = grid_point(term, at);
    let kind = match kind {
        SelectionKind::Simple => SelectionType::Simple,
        SelectionKind::Word => SelectionType::Semantic,
        SelectionKind::Line => SelectionType::Lines,
    };
    term.selection = Some(Selection::new(kind, point, side));
}

/// Moves the selection's far end to a cell on screen.
pub fn extend_selection<L: EventListener>(term: &mut Term<L>, to: CellPoint) {
    let (point, side) = grid_point(term, to);
    if let Some(selection) = &mut term.selection {
        selection.update(point, side);
    }
}

pub fn clear_selection<L: EventListener>(term: &mut Term<L>) {
    term.selection = None;
}

/// The selected text, lines joined by newlines, as a copy should take it: without a final newline,
/// so pasting a copied line into a shell places it at the prompt rather than running it.
pub fn selected_text<L: EventListener>(term: &Term<L>) -> Option<String> {
    let text = term.selection_to_string()?;
    let text = text.strip_suffix('\n').unwrap_or(&text);
    (!text.is_empty()).then(|| text.replace(PLACEHOLDER, " "))
}

/// A cell's character as text reads it: an image's placeholder is a blank.
fn as_text(c: char) -> char {
    if c == PLACEHOLDER { ' ' } else { c }
}

/// Scrolls through history: positive is up, into older lines; never past either end.
pub fn scroll<L: EventListener>(term: &mut Term<L>, lines: i32) {
    term.scroll_display(Scroll::Delta(lines));
}

/// Clears the screen and keeps the scrollback (⇧⌘K): every line above the cursor's goes into
/// history, so the line being typed moves to the top with nothing lost. A full-screen program
/// (`vim`) has no history; its screen is left alone. Returns whether anything moved: the next frame
/// must then carry every row.
pub fn clear_keep_scrollback<L: EventListener>(term: &mut Term<L>) -> bool {
    let above = term.grid().cursor.point.line.0;
    if term.mode().contains(TermMode::ALT_SCREEN) || above <= 0 {
        return false;
    }
    scroll_to_bottom(term);
    let lines = term.screen_lines() as i32;
    let grid = term.grid_mut();
    grid.scroll_up(&(Line(0)..Line(lines)), above as usize);
    grid.cursor.point.line = Line(0);
    true
}

/// Clears the screen and the scrollback but for the cursor's line, which moves to the top (⌘K
/// when the shell is not at a prompt). A full-screen program's screen is left alone. Returns
/// whether anything changed.
pub fn clear_all_but_cursor_line<L: EventListener>(term: &mut Term<L>) -> bool {
    if term.mode().contains(TermMode::ALT_SCREEN) {
        return false;
    }
    let moved = clear_keep_scrollback(term);
    clear_history(term) || moved
}

/// Clears the scrollback (⌘K at a prompt: the shell then clears its screen and redraws its prompt
/// whole). A full-screen program's screen is left alone. Returns whether anything changed.
pub fn clear_history<L: EventListener>(term: &mut Term<L>) -> bool {
    if term.mode().contains(TermMode::ALT_SCREEN) || term.grid().history_size() == 0 {
        return false;
    }
    scroll_to_bottom(term);
    term.grid_mut().clear_history();
    true
}

/// Back to the live screen.
pub fn scroll_to_bottom<L: EventListener>(term: &mut Term<L>) {
    term.scroll_display(Scroll::Bottom);
}

/// Every row, whatever changed: after an edit alacritty's damage does not know about.
pub fn frame_all<L: EventListener>(term: &mut Term<L>, palette: &Palette) -> Frame {
    take_frame(term, palette, true)
}

/// The rows that changed since the last call, then marks everything drawn.
pub fn frame<L: EventListener>(term: &mut Term<L>, palette: &Palette) -> Frame {
    take_frame(term, palette, false)
}

fn take_frame<L: EventListener>(term: &mut Term<L>, palette: &Palette, all: bool) -> Frame {
    let (columns, lines) = (term.columns(), term.screen_lines());
    let (full, mut damaged): (bool, Vec<usize>) = match term.damage() {
        TermDamage::Partial(damage) if !all => (false, damage.map(|bounds| bounds.line).collect()),
        _ => (true, (0..lines).collect()),
    };
    term.reset_damage();
    damaged.sort_unstable();
    damaged.dedup();
    let (rows, tiles) = damaged
        .into_iter()
        .filter(|line| *line < lines)
        .map(|line| {
            let (runs, tiles) = row_parts(term, line, palette);
            ((line, runs), (line, tiles))
        })
        .unzip();

    let blinking = term.cursor_style().blinking;
    let content = term.renderable_content();
    let line = content.cursor.point.line.0 + content.display_offset as i32;
    let shape = match content.cursor.shape {
        VteCursorShape::Block => Some(CursorShape::Block),
        VteCursorShape::Underline => Some(CursorShape::Underline),
        VteCursorShape::Beam => Some(CursorShape::Beam),
        VteCursorShape::HollowBlock => Some(CursorShape::HollowBlock),
        VteCursorShape::Hidden => None,
    };
    let cursor = shape
        .filter(|_| content.mode.contains(TermMode::SHOW_CURSOR) && (0..lines as i32).contains(&line))
        .map(|shape| Cursor { line: line as usize, column: content.cursor.point.column.0, shape, blinking });
    let modes = modes(content.mode);
    let selection = content
        .selection
        .map_or_else(Vec::new, |range| selected_columns(range, content.display_offset, columns, lines));
    Frame { columns, lines, full, rows, tiles, cursor, modes, selection, scrolled: content.display_offset }
}

/// Every place `phrase` is in the screen and its history, letters in any case, a line wrapped onto
/// the next read as one, oldest first: at most `MAX_FOUND`. Nothing for an empty phrase.
pub fn find<L: EventListener>(term: &Term<L>, phrase: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let mut from = term.grid().topmost_line();
    while let Some(next) = find_from(term, phrase, from, usize::MAX, &mut found) {
        from = next;
    }
    found
}

/// The most rows a find reads with the terminal held: a slice, so its reader and the frame get in
/// between (a full pane is a frame's worth to read; David's bar is no dropped frame).
pub const FIND_SLICE: usize = 512;

/// Finds `phrase` from line `from`, reading about `rows` rows (a wrapped line is never cut), into
/// `found`: the line to go on from, none when it is done (or `found` is full). `find` in slices.
pub fn find_from<L: EventListener>(
    term: &Term<L>,
    phrase: &str,
    from: Line,
    rows: usize,
    found: &mut Vec<Found>,
) -> Option<Line> {
    let needle: Vec<char> = phrase.chars().map(fold).collect();
    let grid = term.grid();
    let (bottom, last) = (grid.bottommost_line(), Column(grid.columns() - 1));
    if needle.is_empty() || found.len() >= MAX_FOUND || from > bottom {
        return None;
    }
    // Lines that scrolled away meanwhile: from the top of what is there.
    let mut line = from.max(grid.topmost_line());
    let (mut text, mut cells, mut read) = (Vec::new(), Vec::new(), 0);
    while line <= bottom && read < rows && found.len() < MAX_FOUND {
        // A line, and the rows it wraps into: what reads as one.
        text.clear();
        cells.clear();
        loop {
            let row = &grid[line];
            for column in 0..grid.columns() {
                let cell = &row[Column(column)];
                if !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    text.push(fold(as_text(cell.c)));
                    cells.push((line.0, column));
                }
            }
            read += 1;
            let wraps = row[last].flags.contains(Flags::WRAPLINE);
            line = Line(line.0 + 1);
            if !wraps || line > bottom {
                break;
            }
        }
        let mut at = 0;
        while at + needle.len() <= text.len() && found.len() < MAX_FOUND {
            if text[at..at + needle.len()] == needle[..] {
                found.push(Found { start: cells[at], end: cells[at + needle.len() - 1] });
                at += needle.len();
            } else {
                at += 1;
            }
        }
    }
    (line <= bottom && found.len() < MAX_FOUND).then_some(line)
}

/// Selects a place found, so a copy takes it, and brings it into view a third of the way down when
/// it is off screen; on screen, the view stays.
pub fn show_found<L: EventListener>(term: &mut Term<L>, found: &Found) {
    let point = |(line, column): (i32, usize)| Point::new(Line(line), Column(column));
    let mut selection = Selection::new(SelectionType::Simple, point(found.start), Side::Left);
    selection.update(point(found.end), Side::Right);
    term.selection = Some(selection);
    let (lines, offset) = (term.screen_lines() as i32, term.grid().display_offset() as i32);
    let on_screen = found.start.0 + offset;
    if !(0..lines).contains(&on_screen) || found.end.0 + offset >= lines {
        // Its line a third of the way down; alacritty keeps the offset within the history.
        let wanted = lines / 3 - found.start.0;
        term.scroll_display(Scroll::Delta(wanted - offset));
    }
}

/// A character as find compares it: in lower case, one for one.
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The cells of `found` on screen, scrolled `scrolled` lines into history: which place, its line,
/// its columns.
pub fn found_on_screen(
    found: &[Found],
    scrolled: usize,
    lines: usize,
    columns: usize,
) -> Vec<(usize, usize, Range<usize>)> {
    let mut spans = Vec::new();
    for (at, place) in found.iter().enumerate() {
        for grid_line in place.start.0..=place.end.0 {
            let on_screen = usize::try_from(i64::from(grid_line) + scrolled as i64).ok().filter(|line| *line < lines);
            let Some(line) = on_screen else { continue };
            let from = if grid_line == place.start.0 { place.start.1 } else { 0 };
            let to = if grid_line == place.end.0 { place.end.1 } else { columns.saturating_sub(1) };
            spans.push((at, line, from..to + 1));
        }
    }
    spans
}

/// The input modes a program has set.
pub fn modes(mode: TermMode) -> Modes {
    Modes {
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        mouse: if mode.contains(TermMode::MOUSE_MOTION) {
            MouseMode::Motion
        } else if mode.contains(TermMode::MOUSE_DRAG) {
            MouseMode::Drag
        } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
            MouseMode::Click
        } else {
            MouseMode::Off
        },
        sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
        utf8_mouse: mode.contains(TermMode::UTF8_MOUSE),
        alt_screen: mode.contains(TermMode::ALT_SCREEN),
        alternate_scroll: mode.contains(TermMode::ALTERNATE_SCROLL),
        disambiguate: mode.contains(TermMode::DISAMBIGUATE_ESC_CODES),
    }
}

/// The selected columns of each line on screen, from a selection in grid lines.
fn selected_columns(range: SelectionRange, offset: usize, columns: usize, lines: usize) -> Vec<(usize, Range<usize>)> {
    let (start, end) = (range.start, range.end);
    (start.line.0..=end.line.0)
        .filter_map(|grid_line| {
            let line = usize::try_from(grid_line + offset as i32).ok().filter(|line| *line < lines)?;
            let (from, to) = if range.is_block {
                (start.column.0, end.column.0)
            } else {
                let from = if grid_line == start.line.0 { start.column.0 } else { 0 };
                let to = if grid_line == end.line.0 { end.column.0 } else { columns - 1 };
                (from, to)
            };
            Some((line, from..to + 1))
        })
        .collect()
}

/// A colour as the palette draws it, honouring any change a program made with OSC 4, 10 or 11.
pub fn resolve(color: Color, colors: &Colors, palette: &Palette) -> u32 {
    match color {
        Color::Spec(rgb) => packed(rgb),
        Color::Indexed(index) => colors[usize::from(index)].map_or_else(|| indexed(index, palette), packed),
        Color::Named(name) => {
            if let Some(rgb) = colors[name as usize] {
                return packed(rgb);
            }
            let index = name as usize;
            match name {
                _ if index < 16 => palette.ansi[index],
                NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => palette.foreground,
                NamedColor::Background => palette.background,
                NamedColor::DimForeground => palette.dim_foreground,
                // DimBlack to DimWhite follow Foreground, Background and Cursor (256 to 258).
                _ => dim(palette.ansi[(index - NamedColor::DimBlack as usize) % 8], palette.background),
            }
        }
    }
}

fn packed(rgb: Rgb) -> u32 {
    u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b)
}

/// The 256-colour table: the 16 named colours, a 6 x 6 x 6 cube, then 24 greys.
fn indexed(index: u8, palette: &Palette) -> u32 {
    const LEVELS: [u32; 6] = [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
    match index {
        0..=15 => palette.ansi[usize::from(index)],
        16..=231 => {
            let i = u32::from(index - 16);
            LEVELS[(i / 36) as usize] << 16 | LEVELS[(i / 6 % 6) as usize] << 8 | LEVELS[(i % 6) as usize]
        }
        _ => {
            let grey = 8 + 10 * u32::from(index - 232);
            grey << 16 | grey << 8 | grey
        }
    }
}

/// A colour drawn dim: a third of the way toward the background.
fn dim(colour: u32, background: u32) -> u32 {
    let channel = |shift: u32| {
        let (c, b) = ((colour >> shift) & 0xff, (background >> shift) & 0xff);
        (c * 2 + b) / 3
    };
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

/// The runs of one row of the viewport (0 is the top). Blank cells at the end with the default
/// background are left out: nothing to draw there.
pub fn row<L: EventListener>(term: &Term<L>, line: usize, palette: &Palette) -> Vec<Run> {
    row_parts(term, line, palette).0
}

/// A row's runs, and the image placeholders on it.
pub fn row_parts<L: EventListener>(term: &Term<L>, line: usize, palette: &Palette) -> (Vec<Run>, Vec<Tile>) {
    let grid = term.grid();
    let cells = &grid[Line(line as i32 - grid.display_offset() as i32)];
    let mut runs: Vec<Run> = Vec::new();
    let mut tiles = Vec::new();
    for column in 0..grid.columns() {
        let cell = &cells[Column(column)];
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        if cell.c == PLACEHOLDER {
            // An image's place: drawn as a blank, the image painted over it.
            tiles.extend(tile(cell, column));
            runs.push(Style::of(&Cell::default(), term.colors(), palette).run(column));
            let run = runs.last_mut().expect("just pushed");
            (run.text, run.columns) = (" ".into(), 1);
            continue;
        }
        let columns = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        let style = Style::of(cell, term.colors(), palette);
        let run = match runs.last_mut() {
            Some(run) if Style::from(&*run) == style && run.column + run.columns == column => run,
            _ => {
                runs.push(style.run(column));
                runs.last_mut().expect("just pushed")
            }
        };
        let c = if cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) { ' ' } else { cell.c };
        run.text.push(c);
        run.text.extend(cell.zerowidth().into_iter().flatten());
        run.columns += columns;
    }
    trim_trailing_blanks(&mut runs);
    (runs, tiles)
}

/// The image a placeholder cell holds the place of, read from its colours.
fn tile(cell: &Cell, column: usize) -> Option<Tile> {
    let (Color::Spec(foreground), Some(Color::Spec(underline))) = (cell.fg, cell.underline_color()) else {
        return None;
    };
    let (placement, row) =
        graphics::read_marker([foreground.r, foreground.g, foreground.b], [underline.r, underline.g, underline.b]);
    Some(Tile { column, placement, row })
}

/// The stretches of screen a run of text covers, one per line: `(screen line, columns)`.
pub type Spans = Vec<(i32, Range<usize>)>;

/// Lines a wrapped line joins at most, so a runaway line costs a bounded read.
pub const MAX_WRAPPED_LINES: usize = 32;

/// A line as text, the lines it wraps into joined: what ⌘-click reads (`links::candidates`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextLine {
    pub text: String,
    /// Where each character of `text` is drawn, in order.
    pub cells: Vec<TextCell>,
    /// The OSC 8 links its cells carry, as `TextCell::link` counts them.
    pub links: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextCell {
    /// The screen line: negative above the view, past its bottom below it.
    pub line: i32,
    pub column: usize,
    /// Columns it covers: 2 for a wide character, 0 for one that combines with the one before.
    pub width: usize,
    pub link: Option<usize>,
}

impl TextLine {
    /// The character drawn at a cell (either half of a wide one), by its index in `text`.
    pub fn index_at(&self, line: i32, column: usize) -> Option<usize> {
        self.cells
            .iter()
            .position(|cell| cell.line == line && (cell.column..cell.column + cell.width).contains(&column))
    }

    /// The stretches of screen a run of characters covers, one per line: what to underline.
    pub fn spans(&self, chars: Range<usize>) -> Spans {
        let mut spans = Spans::new();
        for cell in self.cells.get(chars).unwrap_or_default() {
            let end = cell.column + cell.width;
            match spans.last_mut() {
                Some((line, range)) if *line == cell.line => range.end = range.end.max(end),
                _ => spans.push((cell.line, cell.column..end)),
            }
        }
        spans
    }

    /// The OSC 8 link at a character, and the characters it covers around it.
    pub fn link_at(&self, index: usize) -> Option<(&str, Range<usize>)> {
        let link = self.cells.get(index)?.link?;
        let same = |i: &usize| self.cells[*i].link == Some(link);
        let start = (0..index).rev().take_while(same).last().unwrap_or(index);
        let end = (index..self.cells.len()).take_while(same).last().map_or(index, |i| i + 1);
        Some((self.links[link].as_str(), start..end))
    }
}

/// The most bytes a pane's history is kept as: far past 10,000 lines of colourful output.
pub const MAX_HISTORY: usize = 16 * 1024 * 1024;

/// What a pane shows and its history, as bytes an emulator reads back: its text, colours and
/// styles, a line wrapped onto the next written as one so it wraps again at any width, blank rows
/// at the end left out. Nothing from a full-screen program (its own screen is no history), nor
/// past `MAX_HISTORY`. An image's place is a blank. What a shell pane comes back with.
pub fn history<L: EventListener>(term: &Term<L>) -> Vec<u8> {
    let mut out = Vec::new();
    if term.mode().contains(TermMode::ALT_SCREEN) {
        return out;
    }
    let grid = term.grid();
    let last = Column(grid.columns() - 1);
    let blank = |cell: &Cell| cell.c == ' ' && cell.bg == Color::Named(NamedColor::Background);
    let empty = |line: Line| grid[line][..].iter().all(|cell| blank(cell) && !cell.flags.contains(Flags::WRAPLINE));
    let mut bottom = grid.bottommost_line();
    while bottom > grid.topmost_line() && empty(bottom) {
        bottom = Line(bottom.0 - 1);
    }
    let mut line = grid.topmost_line();
    while line <= bottom {
        let row = &grid[line];
        let wraps = row[last].flags.contains(Flags::WRAPLINE);
        // A wrapped row keeps its blanks, which are its line's; another ends at its last text.
        let end =
            if wraps { grid.columns() } else { row[..].iter().rposition(|cell| !blank(cell)).map_or(0, |at| at + 1) };
        // Each row starts in the default style, so the bytes can be cut between any two rows.
        let mut style = Pen::plain();
        for cell in &row[..Column(end)] {
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let (c, wanted) = match cell.c {
                PLACEHOLDER => (' ', Pen::plain()),
                c => (c, Pen::from_cell(cell)),
            };
            if wanted != style {
                wanted.write_sgr(&mut out);
                style = wanted;
            }
            let mut utf8 = [0; 4];
            out.extend_from_slice(c.encode_utf8(&mut utf8).as_bytes());
            for c in cell.zerowidth().into_iter().flatten() {
                out.extend_from_slice(c.encode_utf8(&mut utf8).as_bytes());
            }
        }
        if style != Pen::plain() {
            out.extend_from_slice(b"\x1b[0m");
        }
        if !wraps && line < bottom {
            out.extend_from_slice(b"\r\n");
        }
        line = Line(line.0 + 1);
    }
    // Past its bound, the oldest lines go, at a line's end.
    if out.len() > MAX_HISTORY {
        let from = out.len() - MAX_HISTORY;
        let cut = out[from..].windows(2).position(|pair| pair == b"\r\n").map_or(out.len(), |at| from + at + 2);
        out.drain(..cut);
    }
    out
}

/// A cell's look as SGR sets it: colours and the styles a line of history keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Pen {
    fg: Color,
    bg: Color,
    flags: Flags,
}

impl Pen {
    const FLAGS: [(Flags, &'static str); 7] = [
        (Flags::BOLD, "1"),
        (Flags::DIM, "2"),
        (Flags::ITALIC, "3"),
        (Flags::ALL_UNDERLINES, "4"),
        (Flags::INVERSE, "7"),
        (Flags::HIDDEN, "8"),
        (Flags::STRIKEOUT, "9"),
    ];

    fn plain() -> Pen {
        Pen {
            fg: Color::Named(NamedColor::Foreground),
            bg: Color::Named(NamedColor::Background),
            flags: Flags::empty(),
        }
    }

    fn from_cell(cell: &Cell) -> Pen {
        let kept = Pen::FLAGS.iter().fold(Flags::empty(), |kept, (flag, _)| kept | (cell.flags & *flag));
        Pen { fg: cell.fg, bg: cell.bg, flags: kept }
    }

    /// `ESC [ 0 ; … m`: from the default, to this.
    fn write_sgr(self, out: &mut Vec<u8>) {
        let mut sgr = String::from("\x1b[0");
        for (flag, code) in Pen::FLAGS {
            if self.flags.intersects(flag) {
                sgr.push(';');
                sgr.push_str(code);
            }
        }
        for (colour, base) in [(self.fg, 30), (self.bg, 40)] {
            match colour {
                Color::Named(name) if (name as usize) < 8 => sgr.push_str(&format!(";{}", base + name as usize)),
                Color::Named(name) if (name as usize) < 16 => {
                    sgr.push_str(&format!(";{}", base + 60 + name as usize - 8))
                }
                // The default, and the colours only the emulator names (dim, cursor).
                Color::Named(_) => {}
                Color::Indexed(index) => sgr.push_str(&format!(";{};5;{index}", base + 8)),
                Color::Spec(Rgb { r, g, b }) => sgr.push_str(&format!(";{};2;{r};{g};{b}", base + 8)),
            }
        }
        sgr.push('m');
        out.extend_from_slice(sgr.as_bytes());
    }
}

/// The last `lines` lines of what a pane printed, scrollback included, as text: a line wrapped
/// onto the next is one line, and blank lines at the end are not counted (what `read_pane` reads).
pub fn tail_text<L: EventListener>(term: &Term<L>, lines: usize) -> String {
    let grid = term.grid();
    let (top, last) = (grid.topmost_line(), Column(grid.columns() - 1));
    let wraps = |line: Line| grid[line][last].flags.contains(Flags::WRAPLINE);
    let row_text = |line: Line| -> String {
        let cells = &grid[line];
        (0..grid.columns())
            .map(|column| &cells[Column(column)])
            .filter(|cell| !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER))
            .flat_map(|cell| std::iter::once(as_text(cell.c)).chain(cell.zerowidth().into_iter().flatten().copied()))
            .collect()
    };
    // From the bottom up, only as far as the lines asked for: a read never walks the whole
    // scrollback. A row the one above wraps into is the end of that row's line.
    let mut found: Vec<String> = Vec::new();
    let mut parts: Vec<String> = Vec::new();
    let mut line = grid.bottommost_line();
    while line >= top && found.len() < lines {
        parts.push(row_text(line));
        if line == top || !wraps(Line(line.0 - 1)) {
            let text: String = parts.drain(..).rev().collect();
            let text = text.trim_end().to_string();
            // Blank lines at the end are not counted.
            if !(found.is_empty() && text.is_empty()) {
                found.push(text);
            }
        }
        line = Line(line.0 - 1);
    }
    found.reverse();
    found.join("\n")
}

/// The screen line `line` as text, with the lines it wraps from and into (bounded).
pub fn text_line<L: EventListener>(term: &Term<L>, line: usize) -> TextLine {
    let grid = term.grid();
    let offset = grid.display_offset() as i32;
    let (top, bottom, last) = (grid.topmost_line(), grid.bottommost_line(), Column(grid.columns() - 1));
    let wraps = |line: Line| grid[line][last].flags.contains(Flags::WRAPLINE);
    let here = Line(line as i32 - offset);
    if here < top || here > bottom {
        return TextLine::default();
    }
    let (mut first, mut end) = (here, here);
    while (end.0 - first.0) as usize + 1 < MAX_WRAPPED_LINES && first > top && wraps(Line(first.0 - 1)) {
        first = Line(first.0 - 1);
    }
    while (end.0 - first.0) as usize + 1 < MAX_WRAPPED_LINES && end < bottom && wraps(end) {
        end = Line(end.0 + 1);
    }
    let mut text = TextLine::default();
    let mut links: Vec<alacritty_terminal::term::cell::Hyperlink> = Vec::new();
    for grid_line in first.0..=end.0 {
        let cells = &grid[Line(grid_line)];
        for column in 0..grid.columns() {
            let cell = &cells[Column(column)];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let link = cell.hyperlink().map(|link| match links.iter().position(|known| *known == link) {
                Some(index) => index,
                None => {
                    links.push(link);
                    links.len() - 1
                }
            });
            let at = |width| TextCell { line: grid_line + offset, column, width, link };
            text.text.push(as_text(cell.c));
            text.cells.push(at(if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 }));
            for c in cell.zerowidth().into_iter().flatten() {
                text.text.push(*c);
                text.cells.push(at(0));
            }
        }
    }
    // The blank end of the last line is not text.
    while text.text.ends_with(' ') && text.cells.last().is_some_and(|cell| cell.link.is_none()) {
        text.text.pop();
        text.cells.pop();
    }
    text.links = links.iter().map(|link| link.uri().to_string()).collect();
    text
}

/// Drops the blank end of a row: spaces on the default background, with no line through them.
fn trim_trailing_blanks(runs: &mut Vec<Run>) {
    while let Some(last) = runs.last_mut() {
        if last.background.is_some() || last.underline || last.strikeout {
            return;
        }
        let kept = last.text.trim_end_matches(' ').len();
        last.columns -= last.text.len() - kept;
        last.text.truncate(kept);
        if !last.text.is_empty() {
            return;
        }
        runs.pop();
    }
}

/// Everything about how a cell is drawn except its character.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Style {
    foreground: u32,
    background: Option<u32>,
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
    wide: bool,
}

impl Style {
    fn of(cell: &Cell, colors: &Colors, palette: &Palette) -> Style {
        let flags = cell.flags;
        let mut foreground = resolve(cell.fg, colors, palette);
        let mut background = match cell.bg {
            Color::Named(NamedColor::Background) if colors[NamedColor::Background as usize].is_none() => None,
            colour => Some(resolve(colour, colors, palette)),
        };
        if flags.contains(Flags::DIM) {
            foreground = match cell.fg {
                Color::Named(NamedColor::Foreground) => palette.dim_foreground,
                _ => dim(foreground, palette.background),
            };
        }
        if flags.contains(Flags::INVERSE) {
            let behind = background.unwrap_or(palette.background);
            background = Some(foreground);
            foreground = behind;
        }
        if flags.contains(Flags::HIDDEN) {
            foreground = background.unwrap_or(palette.background);
        }
        Style {
            foreground,
            background,
            bold: flags.contains(Flags::BOLD),
            italic: flags.contains(Flags::ITALIC),
            underline: flags.intersects(Flags::ALL_UNDERLINES),
            strikeout: flags.contains(Flags::STRIKEOUT),
            wide: flags.contains(Flags::WIDE_CHAR),
        }
    }

    fn run(self, column: usize) -> Run {
        Run {
            column,
            columns: 0,
            text: String::new(),
            foreground: self.foreground,
            background: self.background,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strikeout: self.strikeout,
            wide: self.wide,
        }
    }
}

impl From<&Run> for Style {
    fn from(run: &Run) -> Style {
        Style {
            foreground: run.foreground,
            background: run.background,
            bold: run.bold,
            italic: run.italic,
            underline: run.underline,
            strikeout: run.strikeout,
            wide: run.wide,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::vte::ansi::{NamedColor, Processor, Rgb};

    pub const PALETTE: Palette = Palette {
        ansi: [
            0x000000, 0xaa0000, 0x00aa00, 0xaaaa00, 0x0000aa, 0xaa00aa, 0x00aaaa, 0xaaaaaa, 0x555555, 0xff5555,
            0x55ff55, 0xffff55, 0x5555ff, 0xff55ff, 0x55ffff, 0xffffff,
        ],
        foreground: 0xe6e6ea,
        background: 0x0e0f13,
        dim_foreground: 0x8b8d98,
    };

    /// The image placeholders on screen, by line.
    fn tiles_of(term: &Term<VoidListener>) -> Vec<(usize, Tile)> {
        (0..term.screen_lines())
            .flat_map(|line| row_parts(term, line, &PALETTE).1.into_iter().map(move |tile| (line, tile)))
            .collect()
    }

    /// An image placed as the filter places it, as text a test emulator reads.
    fn image(placement: u32, columns: u32, rows: u32, stay: bool, autowrap: bool) -> String {
        String::from_utf8(crate::graphics::placement_bytes(placement, columns, rows, 4, stay, autowrap)).unwrap()
    }

    fn cursor_of(term: &Term<VoidListener>) -> (i32, usize) {
        let point = term.grid().cursor.point;
        (point.line.0, point.column.0)
    }

    #[test]
    fn an_image_is_held_by_a_cell_on_each_of_its_rows_and_the_cursor_left_as_kitty_leaves_it() {
        let stayed = term(&format!("ab{}", image(7, 3, 2, true, true)));
        let tile = |row| Tile { column: 2, placement: 7, row };
        assert_eq!(tiles_of(&stayed), [(0, tile(0)), (1, tile(1))]);
        assert_eq!(cursor_of(&stayed), (0, 2), "C=1: where it was");
        let moved = term(&format!("ab{}", image(7, 3, 2, false, true)));
        assert_eq!(tiles_of(&moved), [(0, tile(0)), (1, tile(1))]);
        assert_eq!(cursor_of(&moved), (1, 5), "on its last row, past its last column");
    }

    #[test]
    fn the_program_s_style_and_autowrap_come_back_after_an_image() {
        let red = term(&format!("\x1b[31m{}x", image(1, 2, 1, false, true)));
        let x = &red.grid()[Line(0)][Column(2)];
        assert_eq!((x.c, x.fg), ('x', Color::Named(NamedColor::Red)), "its style");
        assert!(x.underline_color().is_none(), "none of the image's");
        let wraps = term(&format!("{}{}", image(1, 2, 1, true, true), "y".repeat(25)));
        assert_eq!(wraps.grid()[Line(1)][Column(0)].c, 'y', "autowrap on, as it was");
        let cut = term(&format!("\x1b[?7l{}{}", image(1, 2, 1, true, false), "y".repeat(25)));
        assert_eq!(cut.grid()[Line(1)][Column(0)].c, ' ', "autowrap off, as it was");
    }

    #[test]
    fn an_image_at_the_bottom_makes_room_as_kitty_scrolls_for_it() {
        let bottom = term(&format!("1\r\n2\r\n3\r\n4{}", image(5, 2, 3, true, true)));
        let tile = |row| Tile { column: 1, placement: 5, row };
        assert_eq!(tiles_of(&bottom), [(1, tile(0)), (2, tile(1)), (3, tile(2))]);
        assert_eq!(bottom.grid()[Line(1)][Column(0)].c, '4', "its line scrolled up with it");
        assert_eq!(cursor_of(&bottom), (1, 1));
    }

    #[test]
    fn an_image_taller_than_the_screen_is_held_from_its_top_on_the_screen() {
        let tall = term(&format!("1\r\n2{}", image(5, 2, 10, true, true)));
        let tile = |row| Tile { column: 1, placement: 5, row };
        assert_eq!(tiles_of(&tall), [(0, tile(0)), (1, tile(1)), (2, tile(2)), (3, tile(3))]);
        assert_eq!(tall.grid()[Line(0)][Column(0)].c, '2');
    }

    #[test]
    fn a_frame_carries_each_changed_row_s_image_cells_beside_its_runs() {
        let mut placed = term(&format!("ab{}", image(3, 2, 2, true, true)));
        let first = frame(&mut placed, &PALETTE);
        let lines = |frame: &Frame| frame.rows.iter().map(|(line, _)| *line).collect::<Vec<_>>();
        assert_eq!(first.tiles.iter().map(|(line, _)| *line).collect::<Vec<_>>(), lines(&first), "a row's each");
        let shown: Vec<(usize, Vec<Tile>)> = first.tiles.into_iter().filter(|(_, tiles)| !tiles.is_empty()).collect();
        let tile = |row| Tile { column: 2, placement: 3, row };
        assert_eq!(shown, [(0, vec![tile(0)]), (1, vec![tile(1)])]);
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut placed, b"\x1b[2;1H\x1b[2K");
        let cleared = frame(&mut placed, &PALETTE);
        assert!(cleared.tiles.contains(&(1, vec![])), "its second row cleared: none left there");
        assert!(cleared.tiles.iter().all(|(line, tiles)| *line == 0 || tiles.is_empty()), "{:?}", cleared.tiles);
    }

    #[test]
    fn a_find_in_slices_finds_what_one_find_does_a_wrapped_line_never_cut() {
        // 10 columns: the phrase's line wraps over three rows, and rows slices of 2 cut through it.
        let mut term = new_term(10, 3, 100, VoidListener);
        let mut text = String::new();
        for n in 0..30 {
            text.push_str(&format!("{n} needle\r\n"));
            if n % 7 == 0 {
                text.push_str("xxxxxxxx needle yyyyy needle\r\n");
            }
        }
        feed(&mut term, &text);
        let whole = find(&term, "needle");
        assert!(whole.len() > 30, "{}", whole.len());
        for rows in [1, 2, 3, 5] {
            let (mut found, mut from) = (Vec::new(), term.grid().topmost_line());
            while let Some(next) = find_from(&term, "needle", from, rows, &mut found) {
                from = next;
            }
            assert_eq!(found, whole, "{rows} rows at a time");
        }
    }

    #[test]
    fn find_reads_the_screen_and_its_history_in_any_case_a_wrapped_line_as_one() {
        // 20 x 4, so the first lines go into history; the last line wraps.
        let found = term("Alpha one\r\nbeta\r\nalpha two ALPHA\r\nx\r\ny\r\n1234567890123456alpha");
        let at = |start, end| Found { start, end };
        assert_eq!(
            find(&found, "alpha"),
            [at((-3, 0), (-3, 4)), at((-1, 0), (-1, 4)), at((-1, 10), (-1, 14)), at((2, 16), (3, 0))],
            "history first, then the screen; across the wrap"
        );
        assert!(find(&found, "").is_empty());
        assert!(find(&found, "gamma").is_empty());
        let many = term(&"aa".repeat(40));
        assert_eq!(find(&many, "a").len(), 80);
        let flood = term(&"a".repeat(MAX_FOUND * 2));
        assert_eq!(find(&flood, "a").len(), MAX_FOUND, "bounded");
    }

    #[test]
    fn a_place_found_is_selected_and_brought_into_view_only_when_out_of_it() {
        let mut far = term("Needle\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6");
        let needle = find(&far, "needle")[0];
        assert_eq!(needle.start, (-3, 0), "in history");
        show_found(&mut far, &needle);
        assert_eq!(selected_text(&far).as_deref(), Some("Needle"), "a copy takes it");
        let on_screen = needle.start.0 + far.grid().display_offset() as i32;
        assert!((0..4).contains(&on_screen), "brought into view: line {on_screen}");
        let mut near = term("a\r\nNeedle");
        let needle = find(&near, "needle")[0];
        show_found(&mut near, &needle);
        assert_eq!((near.grid().display_offset(), selected_text(&near).as_deref()), (0, Some("Needle")));
    }

    #[test]
    fn what_is_found_shows_where_it_is_on_screen_scrolled_or_not() {
        let found = [
            Found { start: (-2, 0), end: (-2, 4) },
            Found { start: (1, 16), end: (2, 1) },
            Found { start: (3, 3), end: (3, 5) },
        ];
        assert_eq!(
            found_on_screen(&found, 0, 4, 20),
            [(1, 1, 16..20), (1, 2, 0..2), (2, 3, 3..6)],
            "the live screen: which place, its line, its columns"
        );
        assert_eq!(found_on_screen(&found, 2, 4, 20), [(0, 0, 0..5), (1, 3, 16..20)], "two lines into history");
    }

    /// An emulator `columns` wide that has read `bytes`.
    fn read_back(bytes: &[u8], columns: usize) -> Term<VoidListener> {
        let mut term = new_term(columns, 4, 100, VoidListener);
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut term, bytes);
        term
    }

    #[test]
    fn a_pane_s_history_reads_back_the_same_its_styles_kept() {
        let shown = term(concat!(
            "plain\r\n",
            "\x1b[1;31mbold red\x1b[0m \x1b[3;4mit-under\x1b[0m \x1b[2mdim\x1b[0m\r\n",
            "\x1b[38;5;208mi208\x1b[0m \x1b[38;2;1;2;3mrgb\x1b[0m \x1b[44;97mon blue\x1b[0m\r\n",
            "\r\n",
            "\x1b[7minv\x1b[0m \x1b[9mstruck\x1b[0m e\u{301}t\u{e9} \u{6f22}\r\n",
            "last",
        ));
        let back = read_back(&history(&shown), 20);
        assert_eq!(tail_text(&back, 100), tail_text(&shown, 100), "the same text, history included");
        let cell = |term: &Term<VoidListener>, text: &str| {
            let at = find(term, text)[0].start;
            let cell = &term.grid()[Line(at.0)][Column(at.1)];
            (cell.fg, cell.bg, cell.flags - Flags::WRAPLINE)
        };
        for text in ["bold red", "it-under", "dim", "i208", "rgb", "on blue", "inv", "struck"] {
            assert_eq!(cell(&back, text), cell(&shown, text), "{text}");
        }
        assert_eq!(cursor_of(&back).0 - back.grid().display_offset() as i32, cursor_of(&shown).0, "on the last line");
    }

    #[test]
    fn a_wrapped_line_comes_back_one_line_at_any_width_and_blank_rows_at_the_end_do_not() {
        let shown = term(&format!("{}\r\nend", "w".repeat(30)));
        let bytes = history(&shown);
        assert_eq!(
            String::from_utf8_lossy(&bytes),
            format!("{}\r\nend", "w".repeat(30)),
            "one line, not cut at the wrap"
        );
        let narrow = read_back(&bytes, 12);
        assert_eq!(tail_text(&narrow, 10), format!("{}\nend", "w".repeat(30)), "wrapped again, at 12");
        assert!(!String::from_utf8_lossy(&bytes).ends_with("\r\n"), "the empty rows below left out");
    }

    #[test]
    fn a_full_screen_program_and_an_image_leave_no_history() {
        assert!(history(&term("before\x1b[?1049hfull screen")).is_empty(), "its screen is not history");
        let placed = term(&format!("ab{}cd", image(9, 2, 1, false, true)));
        assert_eq!(tail_text(&read_back(&history(&placed), 20), 4), "ab  cd", "an image's place, blank");
    }

    #[test]
    fn a_placeholder_is_drawn_as_nothing_and_read_as_nothing() {
        let mut placed = term(&format!("ab{}cd", image(9, 2, 1, false, true)));
        let drawn: String = row(&placed, 0, &PALETTE).iter().map(|run| run.text.as_str()).collect();
        assert_eq!(drawn, "ab  cd");
        assert_eq!(tail_text(&placed, 1), "ab  cd", "what an agent reads");
        assert_eq!(text_line(&placed, 0).text.trim_end(), "ab  cd", "what ⌘-click reads");
        select(&mut placed, CellPoint { line: 0, column: 0, right_half: false }, SelectionKind::Line);
        assert_eq!(selected_text(&placed).as_deref(), Some("ab  cd"), "what a copy takes");
    }

    /// A 20 x 4 emulator that has read `bytes`.
    pub fn term(bytes: &str) -> Term<VoidListener> {
        let mut term = new_term(20, 4, 100, VoidListener);
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut term, bytes.as_bytes());
        term
    }

    #[test]
    fn a_pane_s_last_lines_read_as_text_scrollback_included() {
        // 20 columns, 4 lines on screen: the first lines are in the scrollback by the end.
        let five = term("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n");
        assert_eq!(tail_text(&five, 3), "three\nfour\nfive");
        assert_eq!(tail_text(&five, 100), "one\ntwo\nthree\nfour\nfive", "the scrollback too");
        assert_eq!(tail_text(&five, 0), "");
        // A line longer than the pane is one line, as printed.
        let long = term("abcdefghijklmnopqrstuvwxyz\r\nend");
        assert_eq!(tail_text(&long, 2), "abcdefghijklmnopqrstuvwxyz\nend");
        assert_eq!(tail_text(&term(""), 5), "");
    }

    fn texts(runs: &[Run]) -> Vec<(usize, &str)> {
        runs.iter().map(|r| (r.column, r.text.as_str())).collect()
    }

    #[test]
    fn resolves_the_16_colours_the_cube_and_true_colour() {
        let colors = *term("").colors();
        let resolve = |c| resolve(c, &colors, &PALETTE);
        assert_eq!(resolve(Color::Named(NamedColor::Red)), 0xaa0000);
        assert_eq!(resolve(Color::Named(NamedColor::BrightWhite)), 0xffffff);
        assert_eq!(resolve(Color::Named(NamedColor::Foreground)), PALETTE.foreground);
        assert_eq!(resolve(Color::Named(NamedColor::Background)), PALETTE.background);
        assert_eq!(resolve(Color::Named(NamedColor::DimForeground)), PALETTE.dim_foreground);
        assert_eq!(resolve(Color::Indexed(2)), 0x00aa00);
        assert_eq!(resolve(Color::Indexed(16)), 0x000000);
        assert_eq!(resolve(Color::Indexed(196)), 0xff0000);
        assert_eq!(resolve(Color::Indexed(110)), 0x87afd7);
        assert_eq!(resolve(Color::Indexed(232)), 0x080808);
        assert_eq!(resolve(Color::Indexed(255)), 0xeeeeee);
        assert_eq!(resolve(Color::Spec(Rgb { r: 0x12, g: 0x34, b: 0x56 })), 0x123456);
    }

    #[test]
    fn a_program_can_change_the_palette() {
        let term = term("\x1b]4;1;rgb:12/34/56\x07");
        assert_eq!(resolve(Color::Named(NamedColor::Red), term.colors(), &PALETTE), 0x123456);
    }

    #[test]
    fn a_line_reads_as_text_with_its_cells() {
        let line = text_line(&term("see src/main.rs"), 0);
        assert_eq!(line.text, "see src/main.rs");
        assert_eq!(line.index_at(0, 4), Some(4));
        assert_eq!(line.index_at(0, 19), None, "past the text");
        assert_eq!(line.index_at(1, 0), None, "another line");
        assert_eq!(line.spans(4..15), [(0, 4..15)]);
    }

    #[test]
    fn a_wrapped_line_reads_whole_from_either_of_its_lines() {
        // 20 columns: the path wraps after `dddd/`.
        let bytes = "aaaa/bbbb/cccc/dddd/eeee.rs\r\nnext";
        let (top, bottom) = (text_line(&term(bytes), 0), text_line(&term(bytes), 1));
        assert_eq!(top.text, "aaaa/bbbb/cccc/dddd/eeee.rs");
        assert_eq!(bottom, top);
        assert_eq!(top.index_at(1, 2), Some(22));
        assert_eq!(top.spans(15..27), [(0, 15..20), (1, 0..7)], "underlined on both lines");
        assert_eq!(text_line(&term(bytes), 2).text, "next");
    }

    #[test]
    fn wide_characters_are_one_character_over_two_cells() {
        let line = text_line(&term("\u{8cc7}\u{6599}.txt"), 0);
        assert_eq!(line.text, "\u{8cc7}\u{6599}.txt");
        assert_eq!((line.index_at(0, 1), line.index_at(0, 2), line.index_at(0, 4)), (Some(0), Some(1), Some(2)));
        assert_eq!(line.spans(0..6), [(0, 0..8)]);
    }

    #[test]
    fn an_osc_8_link_is_read_with_the_text_it_covers() {
        let line = text_line(&term("\x1b]8;;https://e.com/a\x07link\x1b]8;;\x07 rest"), 0);
        assert_eq!(line.text, "link rest");
        assert_eq!(line.link_at(2), Some(("https://e.com/a", 0..4)));
        assert_eq!(line.link_at(6), None);
    }

    #[test]
    fn a_row_breaks_into_runs_where_the_style_changes() {
        let runs = row(&term("hi \x1b[1;31mred\x1b[0m x"), 0, &PALETTE);
        assert_eq!(texts(&runs), [(0, "hi "), (3, "red"), (6, " x")]);
        assert_eq!((runs[0].foreground, runs[0].background, runs[0].bold), (PALETTE.foreground, None, false));
        assert_eq!((runs[1].foreground, runs[1].bold), (0xaa0000, true));
        assert_eq!(runs[2].columns, 2);
        assert!(row(&term("hi"), 1, &PALETTE).is_empty());
    }

    #[test]
    fn styles_inverse_dim_hidden_and_backgrounds() {
        let runs = row(&term("\x1b[7mX\x1b[0m\x1b[2mY\x1b[0m\x1b[8mZ\x1b[0m\x1b[44m \x1b[0m\x1b[3;4;9mI"), 0, &PALETTE);
        assert_eq!((runs[0].foreground, runs[0].background), (PALETTE.background, Some(PALETTE.foreground)));
        assert_eq!(runs[1].foreground, PALETTE.dim_foreground);
        assert_eq!(runs[2].foreground, PALETTE.background); // hidden: drawn in the background colour
        assert_eq!((runs[3].text.as_str(), runs[3].background), (" ", Some(0x0000aa)));
        assert!(runs[4].italic && runs[4].underline && runs[4].strikeout);
    }

    #[test]
    fn wide_characters_take_two_columns_in_runs_of_their_own() {
        // A view pins every glyph of a run to one width: wide and narrow never share a run.
        let runs = row(&term("a漢字b"), 0, &PALETTE);
        assert_eq!(texts(&runs), [(0, "a"), (1, "漢字"), (5, "b")]);
        assert_eq!(runs.iter().map(|r| (r.columns, r.wide)).collect::<Vec<_>>(), [(1, false), (4, true), (1, false)]);
    }

    fn feed(term: &mut Term<VoidListener>, bytes: &str) {
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(term, bytes.as_bytes());
    }

    #[test]
    fn the_first_frame_is_full_and_later_ones_only_what_changed() {
        let mut term = term("top");
        let first = frame(&mut term, &PALETTE);
        assert!(first.full);
        assert_eq!((first.columns, first.lines), (20, 4));
        assert_eq!(first.rows.iter().map(|(line, _)| *line).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(first.rows[0].1[0].text, "top");

        feed(&mut term, "\x1b[3;1Hx");
        let next = frame(&mut term, &PALETTE);
        assert!(!next.full);
        let lines: Vec<usize> = next.rows.iter().map(|(line, _)| *line).collect();
        assert!(lines.contains(&2) && !lines.contains(&1) && !lines.contains(&3), "{lines:?}");
        // With nothing new, alacritty still reports the cursor's row (renderers redraw the cursor
        // cell): an idle frame costs at most that one row.
        let idle = frame(&mut term, &PALETTE);
        assert_eq!(idle.rows.iter().map(|(line, _)| *line).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn the_frame_carries_the_cursor_and_the_modes() {
        let mut term = term("ab\r\nc");
        let f = frame(&mut term, &PALETTE);
        assert_eq!(f.cursor, Some(Cursor { line: 1, column: 1, shape: CursorShape::Block, blinking: true }));
        assert!(!f.modes.app_cursor);

        feed(&mut term, "\x1b[?1h\x1b[6 q");
        let f = frame(&mut term, &PALETTE);
        assert!(f.modes.app_cursor);
        assert_eq!(f.cursor.map(|c| (c.shape, c.blinking)), Some((CursorShape::Beam, false)));
        feed(&mut term, "\x1b[5 q");
        assert_eq!(frame(&mut term, &PALETTE).cursor.map(|c| (c.shape, c.blinking)), Some((CursorShape::Beam, true)));

        feed(&mut term, "\x1b[?25l");
        assert_eq!(frame(&mut term, &PALETTE).cursor, None);
    }

    #[test]
    fn the_frame_carries_every_input_mode() {
        use crate::keys::MouseMode;
        let mut term = term("");
        // The wheel scrolls full-screen programs by default, as it does in other terminals.
        assert_eq!(frame(&mut term, &PALETTE).modes, Modes { alternate_scroll: true, ..Modes::default() });
        feed(&mut term, "\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?1049h\x1b[?1007h");
        let modes = frame(&mut term, &PALETTE).modes;
        assert!(modes.bracketed_paste && modes.sgr_mouse && modes.alt_screen && modes.alternate_scroll);
        assert_eq!(modes.mouse, MouseMode::Drag);
        feed(&mut term, "\x1b[?1003h");
        assert_eq!(frame(&mut term, &PALETTE).modes.mouse, MouseMode::Motion);
    }

    #[test]
    fn the_kitty_keyboard_protocol_is_on_while_a_program_pushes_it() {
        let mut term = term("");
        assert!(!frame(&mut term, &PALETTE).modes.disambiguate);
        // pi pushes Disambiguate, event types and alternate keys (7); popped when it ends.
        feed(&mut term, "\x1b[>7u");
        assert!(frame(&mut term, &PALETTE).modes.disambiguate);
        feed(&mut term, "\x1b[<u");
        assert!(!frame(&mut term, &PALETTE).modes.disambiguate);
    }

    fn at(line: usize, column: usize) -> CellPoint {
        CellPoint { line, column, right_half: false }
    }

    #[test]
    fn a_drag_selects_across_lines_and_copies_as_text() {
        let mut term = term("first line\r\nsecond line");
        select(&mut term, at(0, 6), SelectionKind::Simple);
        extend_selection(&mut term, CellPoint { line: 1, column: 5, right_half: true });
        assert_eq!(selected_text(&term).as_deref(), Some("line\nsecond"));
        let f = frame(&mut term, &PALETTE);
        assert_eq!(f.selection, [(0, 6..20), (1, 0..6)]);
        clear_selection(&mut term);
        assert_eq!(selected_text(&term), None);
        assert!(frame(&mut term, &PALETTE).selection.is_empty());
    }

    #[test]
    fn double_and_triple_clicks_select_words_and_lines() {
        let mut term = term("cargo test --release");
        select(&mut term, at(0, 8), SelectionKind::Word);
        assert_eq!(selected_text(&term).as_deref(), Some("test"));
        select(&mut term, at(0, 2), SelectionKind::Line);
        assert_eq!(selected_text(&term).as_deref(), Some("cargo test --release"));
    }

    #[test]
    fn scrolling_shows_history_and_never_goes_past_it() {
        let lines: String = (0..10).map(|i| format!("line {i}\r\n")).collect();
        let mut term = term(&lines); // 4 lines on screen: 7, 8, 9 and an empty one
        let _ = frame(&mut term, &PALETTE);
        scroll(&mut term, 2);
        let f = frame(&mut term, &PALETTE);
        assert_eq!((f.full, f.scrolled), (true, 2));
        assert_eq!(f.rows[0].1[0].text, "line 5");
        assert_eq!(f.cursor, None, "the cursor's line is out of view");

        scroll(&mut term, 100);
        assert_eq!(frame(&mut term, &PALETTE).scrolled, 7);
        scroll(&mut term, -1);
        assert_eq!(frame(&mut term, &PALETTE).scrolled, 6);
        scroll_to_bottom(&mut term);
        assert_eq!(frame(&mut term, &PALETTE).scrolled, 0);
    }

    #[test]
    fn a_selection_in_history_stays_with_its_text_when_scrolling() {
        let lines: String = (0..10).map(|i| format!("line {i}\r\n")).collect();
        let mut term = term(&lines);
        scroll(&mut term, 3);
        select(&mut term, at(0, 0), SelectionKind::Line);
        assert_eq!(selected_text(&term).as_deref(), Some("line 4"));
        // One line further into history: the selected line moves down a row with its text.
        scroll(&mut term, 1);
        assert_eq!(frame(&mut term, &PALETTE).selection, [(1, 0..20)]);
        // Back toward the live screen, it leaves the view; the selection stays, off screen.
        scroll(&mut term, -2);
        assert!(frame(&mut term, &PALETTE).selection.is_empty());
        assert_eq!(selected_text(&term).as_deref(), Some("line 4"));
    }

    #[test]
    fn emoji_take_two_columns() {
        // Escapes, not literal emoji: CLAUDE.md keeps emoji out of code.
        let runs = row(&term("a\u{1F44D}b"), 0, &PALETTE);
        assert_eq!(
            runs.iter().map(|r| (r.column, r.columns, r.wide)).collect::<Vec<_>>(),
            [(0, 1, false), (1, 2, true), (3, 1, false)]
        );
    }

    #[test]
    fn clearing_moves_the_screen_into_history_and_keeps_the_prompt() {
        let mut term = term("one\r\ntwo\r\n$ ls");
        let _ = frame(&mut term, &PALETTE);
        assert!(clear_keep_scrollback(&mut term));
        let f = frame_all(&mut term, &PALETTE);
        assert_eq!(f.rows[0].1[0].text, "$ ls");
        assert!(f.rows[1..].iter().all(|(_, runs)| runs.is_empty()));
        assert_eq!(f.cursor.map(|c| (c.line, c.column)), Some((0, 4)));
        scroll(&mut term, 2);
        let f = frame(&mut term, &PALETTE);
        assert_eq!((f.rows[0].1[0].text.as_str(), f.rows[1].1[0].text.as_str()), ("one", "two"));
    }

    #[test]
    fn clearing_leaves_a_full_screen_program_alone() {
        let mut term = term("\x1b[?1049hvim\r\nhere");
        assert!(!clear_keep_scrollback(&mut term));
        assert!(!clear_keep_scrollback(&mut super::tests::term("prompt at the top")), "nothing above the cursor");
    }

    #[test]
    fn clearing_all_keeps_only_the_cursor_s_line() {
        let mut term = term("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n$ ls");
        assert!(term.grid().history_size() > 0);
        assert!(clear_all_but_cursor_line(&mut term));
        assert_eq!(term.grid().history_size(), 0);
        let f = frame_all(&mut term, &PALETTE);
        assert_eq!(f.rows[0].1[0].text, "$ ls");
        assert!(f.rows[1..].iter().all(|(_, runs)| runs.is_empty()));
        assert_eq!(f.cursor.map(|c| (c.line, c.column)), Some((0, 4)));
    }

    #[test]
    fn clearing_the_history_keeps_the_screen() {
        let mut term = term("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n$ ls");
        assert!(clear_history(&mut term));
        assert_eq!(term.grid().history_size(), 0);
        assert_eq!(frame_all(&mut term, &PALETTE).rows[3].1[0].text, "$ ls");
        assert!(!clear_history(&mut term), "nothing left to clear");
    }

    #[test]
    fn clearing_all_leaves_a_full_screen_program_alone() {
        let mut term = term("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n\x1b[?1049hvim");
        assert!(!clear_all_but_cursor_line(&mut term));
        assert!(!clear_history(&mut term));
    }

    #[test]
    fn combining_marks_stay_with_their_character() {
        let runs = row(&term("e\u{301}x"), 0, &PALETTE);
        assert_eq!((runs[0].text.as_str(), runs[0].columns), ("e\u{301}x", 2));
    }
}
