//! The characters a pane draws itself rather than from a font (`docs/plans/cell-glyphs.md`): those
//! made to fill their cell, whose glyph would stop short of a row taller than the text. Each is
//! shapes the cell's size, in pixels from its top left.

/// A cell to draw in: its size, the screen's scale (device pixels a pixel), and how thick a light
/// line is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub line: f32,
}

/// One shape of a drawn character, in the character's colour.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    /// Filled, its corners in order.
    Polygon(Vec<(f32, f32)>),
    /// A line through `points`, `width` thick.
    Line {
        points: Vec<(f32, f32)>,
        width: f32,
    },
}

/// Whether `c` is drawn as shapes rather than from a font.
pub fn is_drawn(c: char) -> bool {
    matches!(c, '\u{e0b0}'..='\u{e0bf}')
}

/// The shapes that draw `c` in `cell`; none for a character a font draws.
pub fn shapes(c: char, cell: Cell) -> Vec<Shape> {
    match c {
        '\u{e0b0}'..='\u{e0bf}' => powerline(c, cell),
        _ => Vec::new(),
    }
}

/// A run's text starting at `column`, its drawn characters taken out: the text with a space in
/// each one's place, so every other glyph keeps its column, and the drawn ones with theirs. A run
/// of `wide` characters takes two columns a character.
pub fn take_out(text: &str, column: usize, wide: bool) -> (String, Vec<(usize, char)>) {
    // Most runs hold none: their text as it is, no rebuilding.
    if !text.chars().any(is_drawn) {
        return (text.to_string(), Vec::new());
    }
    let step = if wide { 2 } else { 1 };
    let mut drawn = Vec::new();
    let kept = text
        .chars()
        .enumerate()
        .map(|(i, c)| match is_drawn(c) {
            true => {
                drawn.push((column + i * step, c));
                ' '
            }
            false => c,
        })
        .collect();
    (kept, drawn)
}

/// How many straight pieces a round end is drawn in: round at any size a pane takes.
const ROUND_PIECES: usize = 16;

/// Powerline's separators (`U+E0B0` to `U+E0BF`), as Powerlevel10k and its kind draw prompts with:
/// each the cell's full height, where a glyph would stop short of the segments it joins.
fn powerline(c: char, cell: Cell) -> Vec<Shape> {
    let (w, h) = (cell.width, cell.height);
    let fill = |corners: &[(f32, f32)]| vec![Shape::Polygon(corners.to_vec())];
    let line = |points: &[(f32, f32)]| vec![Shape::Line { points: points.to_vec(), width: cell.line }];
    // A half ellipse from the top left corner, round to the right edge, to the bottom left.
    let round = || -> Vec<(f32, f32)> {
        (0..=ROUND_PIECES)
            .map(|i| match i {
                0 => (0.0, 0.0),
                i if i == ROUND_PIECES => (0.0, h),
                i => {
                    let angle = std::f32::consts::PI * (i as f32 / ROUND_PIECES as f32 - 0.5);
                    (w * angle.cos(), h / 2.0 * (1.0 + angle.sin()))
                }
            })
            .collect()
    };
    let mirrored = |points: Vec<(f32, f32)>| points.into_iter().map(|(x, y)| (w - x, y)).collect::<Vec<_>>();
    match c {
        '\u{e0b0}' => fill(&[(0.0, 0.0), (w, h / 2.0), (0.0, h)]),
        '\u{e0b1}' => line(&[(0.0, 0.0), (w, h / 2.0), (0.0, h)]),
        '\u{e0b2}' => fill(&[(w, 0.0), (0.0, h / 2.0), (w, h)]),
        '\u{e0b3}' => line(&[(w, 0.0), (0.0, h / 2.0), (w, h)]),
        '\u{e0b4}' => vec![Shape::Polygon(round())],
        '\u{e0b5}' => vec![Shape::Line { points: round(), width: cell.line }],
        '\u{e0b6}' => vec![Shape::Polygon(mirrored(round()))],
        '\u{e0b7}' => vec![Shape::Line { points: mirrored(round()), width: cell.line }],
        '\u{e0b8}' => fill(&[(0.0, 0.0), (w, h), (0.0, h)]),
        '\u{e0b9}' | '\u{e0bf}' => line(&[(0.0, 0.0), (w, h)]),
        '\u{e0ba}' => fill(&[(w, 0.0), (w, h), (0.0, h)]),
        '\u{e0bb}' | '\u{e0bd}' => line(&[(w, 0.0), (0.0, h)]),
        '\u{e0bc}' => fill(&[(0.0, 0.0), (w, 0.0), (0.0, h)]),
        '\u{e0be}' => fill(&[(0.0, 0.0), (w, 0.0), (w, h)]),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cell as a 12 px pane draws one on a Retina screen.
    const CELL: Cell = Cell { width: 8.4, height: 20.0, scale: 2.0, line: 1.0 };

    fn polygon(c: char) -> Vec<(f32, f32)> {
        match &shapes(c, CELL)[..] {
            [Shape::Polygon(corners)] => corners.clone(),
            other => panic!("{c:?}: {other:?}"),
        }
    }

    #[test]
    fn powerline_arrows_fill_their_cell_top_to_bottom() {
        let (w, h) = (CELL.width, CELL.height);
        assert_eq!(polygon('\u{e0b0}'), [(0.0, 0.0), (w, h / 2.0), (0.0, h)], "the segment's end, its full height");
        assert_eq!(polygon('\u{e0b2}'), [(w, 0.0), (0.0, h / 2.0), (w, h)]);
        assert_eq!(
            shapes('\u{e0b1}', CELL),
            [Shape::Line { points: vec![(0.0, 0.0), (w, h / 2.0), (0.0, h)], width: CELL.line }],
            "the thin one between segments of a colour"
        );
        assert_eq!(
            shapes('\u{e0b3}', CELL),
            [Shape::Line { points: vec![(w, 0.0), (0.0, h / 2.0), (w, h)], width: 1.0 }]
        );
    }

    #[test]
    fn powerline_slants_are_the_cell_s_triangles_and_diagonals() {
        let (w, h) = (CELL.width, CELL.height);
        assert_eq!(polygon('\u{e0b8}'), [(0.0, 0.0), (w, h), (0.0, h)], "lower left");
        assert_eq!(polygon('\u{e0ba}'), [(w, 0.0), (w, h), (0.0, h)], "lower right");
        assert_eq!(polygon('\u{e0bc}'), [(0.0, 0.0), (w, 0.0), (0.0, h)], "upper left");
        assert_eq!(polygon('\u{e0be}'), [(0.0, 0.0), (w, 0.0), (w, h)], "upper right");
        let line = |a, b| vec![Shape::Line { points: vec![a, b], width: CELL.line }];
        assert_eq!(shapes('\u{e0b9}', CELL), line((0.0, 0.0), (w, h)));
        assert_eq!(shapes('\u{e0bb}', CELL), line((w, 0.0), (0.0, h)));
        assert_eq!(shapes('\u{e0bd}', CELL), line((w, 0.0), (0.0, h)));
        assert_eq!(shapes('\u{e0bf}', CELL), line((0.0, 0.0), (w, h)));
    }

    #[test]
    fn powerline_round_ends_are_half_ellipses_the_cell_s_height() {
        let (w, h) = (CELL.width, CELL.height);
        let right = polygon('\u{e0b4}');
        assert_eq!((right[0], *right.last().unwrap()), ((0.0, 0.0), (0.0, h)), "from the top to the foot, at the left");
        let widest = right.iter().map(|(x, _)| *x).fold(0.0, f32::max);
        assert!((widest - w).abs() < 0.01 && right.len() >= 9, "round, out to the right edge: {right:?}");
        assert!(right.iter().all(|(x, y)| (0.0..=w).contains(x) && (0.0..=h).contains(y)));
        let left = polygon('\u{e0b6}');
        assert!(left.iter().zip(&right).all(|(l, r)| (l.0 - (w - r.0)).abs() < 1e-4 && l.1 == r.1), "its mirror");
        let Shape::Line { points, width } = &shapes('\u{e0b5}', CELL)[0] else { panic!() };
        assert_eq!((points, *width), (&right, CELL.line), "the thin one is its outline");
    }

    #[test]
    fn a_run_keeps_its_text_and_columns_its_drawn_characters_taken_out() {
        let (text, drawn) = take_out("master \u{e0b0} x", 4, false);
        assert_eq!(text, "master   x", "a space in its place");
        assert_eq!(drawn, [(11, '\u{e0b0}')]);
        assert_eq!(take_out("plain", 0, false), ("plain".to_string(), Vec::new()));
        let (text, drawn) = take_out("\u{e0b2}\u{e0b0}", 2, true);
        assert_eq!((text.as_str(), drawn), ("  ", vec![(2, '\u{e0b2}'), (4, '\u{e0b0}')]), "two columns each");
    }

    #[test]
    fn only_characters_made_to_fill_their_cell_are_drawn() {
        assert!(is_drawn('\u{e0b0}') && is_drawn('\u{e0bf}'));
        assert!(!is_drawn('a') && !is_drawn('\u{e0af}') && !is_drawn('\u{e0c0}') && !is_drawn('\u{2713}'));
        assert!(shapes('a', CELL).is_empty());
    }
}
