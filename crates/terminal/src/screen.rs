//! What the view draws, read from the emulator: each changed row as runs of text sharing a style,
//! with every colour resolved through the app's palette, and the cursor.

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{TermDamage, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape as VteCursorShape, NamedColor, Rgb};

use crate::keys::Modes;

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
    HollowBlock,
}

/// What changed on screen since the last frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub columns: usize,
    pub lines: usize,
    /// Every row changed (a resize, a clear, the first frame): drop anything kept from before.
    pub full: bool,
    /// The rows that changed, by viewport line, each as its runs.
    pub rows: Vec<(usize, Vec<Run>)>,
    /// `None` when the program hid it.
    pub cursor: Option<Cursor>,
    pub modes: Modes,
}

/// The rows that changed since the last call, then marks everything drawn.
pub fn frame<L: EventListener>(term: &mut Term<L>, palette: &Palette) -> Frame {
    let (columns, lines) = (term.columns(), term.screen_lines());
    let (full, mut damaged): (bool, Vec<usize>) = match term.damage() {
        TermDamage::Full => (true, (0..lines).collect()),
        TermDamage::Partial(damage) => (false, damage.map(|bounds| bounds.line).collect()),
    };
    term.reset_damage();
    damaged.sort_unstable();
    damaged.dedup();
    let rows = damaged.into_iter().filter(|line| *line < lines).map(|line| (line, row(term, line, palette))).collect();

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
        .map(|shape| Cursor { line: line as usize, column: content.cursor.point.column.0, shape });
    let modes = Modes { app_cursor: content.mode.contains(TermMode::APP_CURSOR) };
    Frame { columns, lines, full, rows, cursor, modes }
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
    let grid = term.grid();
    let cells = &grid[Line(line as i32 - grid.display_offset() as i32)];
    let mut runs: Vec<Run> = Vec::new();
    for column in 0..grid.columns() {
        let cell = &cells[Column(column)];
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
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
    runs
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
    use alacritty_terminal::term::{Config, test::TermSize};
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

    /// A 20 x 4 emulator that has read `bytes`.
    pub fn term(bytes: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &TermSize::new(20, 4), VoidListener);
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut term, bytes.as_bytes());
        term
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
        assert_eq!(f.cursor, Some(Cursor { line: 1, column: 1, shape: CursorShape::Block }));
        assert!(!f.modes.app_cursor);

        feed(&mut term, "\x1b[?1h\x1b[6 q");
        let f = frame(&mut term, &PALETTE);
        assert!(f.modes.app_cursor);
        assert_eq!(f.cursor.map(|c| c.shape), Some(CursorShape::Beam));

        feed(&mut term, "\x1b[?25l");
        assert_eq!(frame(&mut term, &PALETTE).cursor, None);
    }

    #[test]
    fn combining_marks_stay_with_their_character() {
        let runs = row(&term("e\u{301}x"), 0, &PALETTE);
        assert_eq!((runs[0].text.as_str(), runs[0].columns), ("e\u{301}x", 2));
    }
}
