//! The characters a pane draws itself rather than from a font (`docs/plans/cell-glyphs.md`): those
//! made to fill their cell, whose glyph would stop short of a row taller than the text. Each is
//! shapes the cell's size, in pixels from its top left.

/// A cell to draw in: where it is in the window (a column's edge is rarely on a whole pixel), its
/// size, the screen's scale (device pixels a pixel), and how thick a light line is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub origin: (f32, f32),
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
    /// The whole cell, the colour at this strength (a shade, `░`).
    Shade(f32),
}

/// The most shapes a `Cache` keeps before it starts again: a screen uses a few dozen characters at
/// a few places within a device pixel.
pub const MAX_CACHED: usize = 1024;

/// Shapes worked out once and drawn every frame: by character, the cell's size, scale and line,
/// and where in a device pixel the cell starts (all a character's shapes depend on). Bounded.
#[derive(Default)]
pub struct Cache {
    shapes: std::collections::HashMap<(char, [u32; 5]), std::rc::Rc<[Shape]>>,
}

impl Cache {
    /// `shapes(c, cell)`, worked out the first time.
    pub fn get(&mut self, c: char, cell: Cell) -> std::rc::Rc<[Shape]> {
        // Where in a device pixel the cell starts, to a 64th: cells a whole number of pixels apart
        // snap alike, so draw alike.
        let within = |v: f32| ((v * cell.scale).rem_euclid(1.0) * 64.0).round() as u32 % 64;
        let place = within(cell.origin.0) | within(cell.origin.1) << 8;
        let key = (c, [cell.width.to_bits(), cell.height.to_bits(), cell.scale.to_bits(), cell.line.to_bits(), place]);
        if let Some(kept) = self.shapes.get(&key) {
            return kept.clone();
        }
        if self.shapes.len() >= MAX_CACHED {
            self.shapes.clear();
        }
        let worked_out: std::rc::Rc<[Shape]> = overlapped(shapes(c, cell), cell).into();
        self.shapes.insert(key, worked_out.clone());
        worked_out
    }

    /// How many are kept.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.shapes.len()
    }
}

/// `shapes` as they are drawn: each filled one that reaches a side of its cell goes one device
/// pixel past it. A column's edge is rarely on a whole pixel, and two shapes meeting there each
/// cover the pixel in part, so the ground showed between them, a dark hairline; overlapping their
/// neighbour, the same colour, nothing shows. Lines and shades are left as they are (a shade
/// overlapped would be darker there).
pub fn overlapped(shapes: Vec<Shape>, cell: Cell) -> Vec<Shape> {
    let (w, past) = (cell.width, 1.0 / cell.scale);
    // A side within a hundredth of a pixel is that side.
    let out = |x: f32| match x {
        x if x <= 0.01 => x - past,
        x if x >= w - 0.01 => x + past,
        x => x,
    };
    shapes
        .into_iter()
        .map(|shape| match shape {
            Shape::Rect { x, y, width, height } => {
                let (left, right) = (out(x), out(x + width));
                Shape::Rect { x: left, y, width: right - left, height }
            }
            Shape::Polygon(corners) => Shape::Polygon(corners.into_iter().map(|(x, y)| (out(x), y)).collect()),
            shape => shape,
        })
        .collect()
}

/// A background's span from `start` to `end` across the window, its sides on whole device pixels:
/// two runs side by side then meet on a pixel's edge, each covering it whole, so no ground shows
/// between them where a column's edge falls inside a pixel.
pub fn pixel_span(start: f32, end: f32, scale: f32) -> (f32, f32) {
    let snap = |x: f32| (x * scale).round() / scale;
    (snap(start), snap(end))
}

/// Whether `c` is drawn as shapes rather than from a font.
pub fn is_drawn(c: char) -> bool {
    matches!(c, '\u{e0b0}'..='\u{e0bf}' | '\u{2500}'..='\u{259f}')
}

/// The shapes that draw `c` in `cell`; none for a character a font draws.
pub fn shapes(c: char, cell: Cell) -> Vec<Shape> {
    match c {
        '\u{e0b0}'..='\u{e0bf}' => powerline(c, cell),
        '\u{2500}'..='\u{257f}' => box_drawing(c, cell),
        '\u{2580}'..='\u{259f}' => block(c, cell),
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

/// Each box drawing character's arms, from `U+2500`: up, right, down, left, each 0 (none), 1
/// (light), 2 (heavy) or 3 (double). Made from the characters' Unicode names; the dashes, arcs and
/// diagonals, all zeros here, are drawn apart.
#[rustfmt::skip]
const ARMS: [[u8; 4]; 128] = [
    [0, 1, 0, 1], // 2500 light horizontal
    [0, 2, 0, 2], // 2501 heavy horizontal
    [1, 0, 1, 0], // 2502 light vertical
    [2, 0, 2, 0], // 2503 heavy vertical
    [0, 0, 0, 0], // 2504 light triple dash horizontal
    [0, 0, 0, 0], // 2505 heavy triple dash horizontal
    [0, 0, 0, 0], // 2506 light triple dash vertical
    [0, 0, 0, 0], // 2507 heavy triple dash vertical
    [0, 0, 0, 0], // 2508 light quadruple dash horizontal
    [0, 0, 0, 0], // 2509 heavy quadruple dash horizontal
    [0, 0, 0, 0], // 250A light quadruple dash vertical
    [0, 0, 0, 0], // 250B heavy quadruple dash vertical
    [0, 1, 1, 0], // 250C light down and right
    [0, 2, 1, 0], // 250D down light and right heavy
    [0, 1, 2, 0], // 250E down heavy and right light
    [0, 2, 2, 0], // 250F heavy down and right
    [0, 0, 1, 1], // 2510 light down and left
    [0, 0, 1, 2], // 2511 down light and left heavy
    [0, 0, 2, 1], // 2512 down heavy and left light
    [0, 0, 2, 2], // 2513 heavy down and left
    [1, 1, 0, 0], // 2514 light up and right
    [1, 2, 0, 0], // 2515 up light and right heavy
    [2, 1, 0, 0], // 2516 up heavy and right light
    [2, 2, 0, 0], // 2517 heavy up and right
    [1, 0, 0, 1], // 2518 light up and left
    [1, 0, 0, 2], // 2519 up light and left heavy
    [2, 0, 0, 1], // 251A up heavy and left light
    [2, 0, 0, 2], // 251B heavy up and left
    [1, 1, 1, 0], // 251C light vertical and right
    [1, 2, 1, 0], // 251D vertical light and right heavy
    [2, 1, 1, 0], // 251E up heavy and right down light
    [1, 1, 2, 0], // 251F down heavy and right up light
    [2, 1, 2, 0], // 2520 vertical heavy and right light
    [2, 2, 1, 0], // 2521 down light and right up heavy
    [1, 2, 2, 0], // 2522 up light and right down heavy
    [2, 2, 2, 0], // 2523 heavy vertical and right
    [1, 0, 1, 1], // 2524 light vertical and left
    [1, 0, 1, 2], // 2525 vertical light and left heavy
    [2, 0, 1, 1], // 2526 up heavy and left down light
    [1, 0, 2, 1], // 2527 down heavy and left up light
    [2, 0, 2, 1], // 2528 vertical heavy and left light
    [2, 0, 1, 2], // 2529 down light and left up heavy
    [1, 0, 2, 2], // 252A up light and left down heavy
    [2, 0, 2, 2], // 252B heavy vertical and left
    [0, 1, 1, 1], // 252C light down and horizontal
    [0, 1, 1, 2], // 252D left heavy and right down light
    [0, 2, 1, 1], // 252E right heavy and left down light
    [0, 2, 1, 2], // 252F down light and horizontal heavy
    [0, 1, 2, 1], // 2530 down heavy and horizontal light
    [0, 1, 2, 2], // 2531 right light and left down heavy
    [0, 2, 2, 1], // 2532 left light and right down heavy
    [0, 2, 2, 2], // 2533 heavy down and horizontal
    [1, 1, 0, 1], // 2534 light up and horizontal
    [1, 1, 0, 2], // 2535 left heavy and right up light
    [1, 2, 0, 1], // 2536 right heavy and left up light
    [1, 2, 0, 2], // 2537 up light and horizontal heavy
    [2, 1, 0, 1], // 2538 up heavy and horizontal light
    [2, 1, 0, 2], // 2539 right light and left up heavy
    [2, 2, 0, 1], // 253A left light and right up heavy
    [2, 2, 0, 2], // 253B heavy up and horizontal
    [1, 1, 1, 1], // 253C light vertical and horizontal
    [1, 1, 1, 2], // 253D left heavy and right vertical light
    [1, 2, 1, 1], // 253E right heavy and left vertical light
    [1, 2, 1, 2], // 253F vertical light and horizontal heavy
    [2, 1, 1, 1], // 2540 up heavy and down horizontal light
    [1, 1, 2, 1], // 2541 down heavy and up horizontal light
    [2, 1, 2, 1], // 2542 vertical heavy and horizontal light
    [2, 1, 1, 2], // 2543 left up heavy and right down light
    [2, 2, 1, 1], // 2544 right up heavy and left down light
    [1, 1, 2, 2], // 2545 left down heavy and right up light
    [1, 2, 2, 1], // 2546 right down heavy and left up light
    [2, 2, 1, 2], // 2547 down light and up horizontal heavy
    [1, 2, 2, 2], // 2548 up light and down horizontal heavy
    [2, 1, 2, 2], // 2549 right light and left vertical heavy
    [2, 2, 2, 1], // 254A left light and right vertical heavy
    [2, 2, 2, 2], // 254B heavy vertical and horizontal
    [0, 0, 0, 0], // 254C light double dash horizontal
    [0, 0, 0, 0], // 254D heavy double dash horizontal
    [0, 0, 0, 0], // 254E light double dash vertical
    [0, 0, 0, 0], // 254F heavy double dash vertical
    [0, 3, 0, 3], // 2550 double horizontal
    [3, 0, 3, 0], // 2551 double vertical
    [0, 3, 1, 0], // 2552 down single and right double
    [0, 1, 3, 0], // 2553 down double and right single
    [0, 3, 3, 0], // 2554 double down and right
    [0, 0, 1, 3], // 2555 down single and left double
    [0, 0, 3, 1], // 2556 down double and left single
    [0, 0, 3, 3], // 2557 double down and left
    [1, 3, 0, 0], // 2558 up single and right double
    [3, 1, 0, 0], // 2559 up double and right single
    [3, 3, 0, 0], // 255A double up and right
    [1, 0, 0, 3], // 255B up single and left double
    [3, 0, 0, 1], // 255C up double and left single
    [3, 0, 0, 3], // 255D double up and left
    [1, 3, 1, 0], // 255E vertical single and right double
    [3, 1, 3, 0], // 255F vertical double and right single
    [3, 3, 3, 0], // 2560 double vertical and right
    [1, 0, 1, 3], // 2561 vertical single and left double
    [3, 0, 3, 1], // 2562 vertical double and left single
    [3, 0, 3, 3], // 2563 double vertical and left
    [0, 3, 1, 3], // 2564 down single and horizontal double
    [0, 1, 3, 1], // 2565 down double and horizontal single
    [0, 3, 3, 3], // 2566 double down and horizontal
    [1, 3, 0, 3], // 2567 up single and horizontal double
    [3, 1, 0, 1], // 2568 up double and horizontal single
    [3, 3, 0, 3], // 2569 double up and horizontal
    [1, 3, 1, 3], // 256A vertical single and horizontal double
    [3, 1, 3, 1], // 256B vertical double and horizontal single
    [3, 3, 3, 3], // 256C double vertical and horizontal
    [0, 0, 0, 0], // 256D light arc down and right
    [0, 0, 0, 0], // 256E light arc down and left
    [0, 0, 0, 0], // 256F light arc up and left
    [0, 0, 0, 0], // 2570 light arc up and right
    [0, 0, 0, 0], // 2571 light diagonal upper right to lower left
    [0, 0, 0, 0], // 2572 light diagonal upper left to lower right
    [0, 0, 0, 0], // 2573 light diagonal cross
    [0, 0, 0, 1], // 2574 light left
    [1, 0, 0, 0], // 2575 light up
    [0, 1, 0, 0], // 2576 light right
    [0, 0, 1, 0], // 2577 light down
    [0, 0, 0, 2], // 2578 heavy left
    [2, 0, 0, 0], // 2579 heavy up
    [0, 2, 0, 0], // 257A heavy right
    [0, 0, 2, 0], // 257B heavy down
    [0, 2, 0, 1], // 257C light left and heavy right
    [1, 0, 2, 0], // 257D light up and heavy down
    [0, 1, 0, 2], // 257E heavy left and light right
    [2, 0, 1, 0], // 257F heavy up and light down
];

/// Box drawing (`U+2500` to `U+257F`), the borders TUIs draw: lines from the cell's middle to its
/// edges, so they meet the next cell's, each on whole device pixels across, so they stay crisp.
fn box_drawing(c: char, cell: Cell) -> Vec<Shape> {
    let (w, h, scale) = (cell.width, cell.height, cell.scale);
    // On whole device pixels where the window has them: a cell's own edges are rarely.
    let snap_x = |x: f32| ((cell.origin.0 + x) * scale).round() / scale - cell.origin.0;
    let snap_y = |y: f32| ((cell.origin.1 + y) * scale).round() / scale - cell.origin.1;
    let light = ((cell.line * scale).round() / scale).max(1.0 / scale);
    let heavy = ((cell.line * 2.0 * scale).round() / scale).max(light);
    let thick = |weight: u8| if weight == 2 { heavy } else { light };
    // The left edge of a vertical line `t` thick in the middle, the top edge of a horizontal one.
    let mid_x = |t: f32| snap_x((w - t) / 2.0);
    let mid_y = |t: f32| snap_y((h - t) / 2.0);
    let (centre_x, centre_y) = (snap_x(w / 2.0), snap_y(h / 2.0));
    let rect = |x: f32, y: f32, width: f32, height: f32| Shape::Rect { x, y, width, height };
    let code = c as u32;

    // Dashed lines: 3, 4 or 2 dashes, light or heavy, across or down.
    if let Some(base) = [0x2504, 0x2508, 0x254c].into_iter().find(|base| (*base..base + 4).contains(&code)) {
        let count = match base {
            0x2504 => 3,
            0x2508 => 4,
            _ => 2,
        };
        let t = if (code - base) % 2 == 1 { heavy } else { light };
        let down = (code - base) / 2 == 1;
        let length = if down { h } else { w };
        let piece = length / count as f32;
        return (0..count)
            .map(|i| {
                let (from, to) = (i as f32 * piece + piece / 4.0, (i + 1) as f32 * piece - piece / 4.0);
                match down {
                    true => rect(mid_x(t), snap_y(from), t, snap_y(to) - snap_y(from)),
                    false => rect(snap_x(from), mid_y(t), snap_x(to) - snap_x(from), t),
                }
            })
            .collect();
    }
    // Round corners: down or up from the edge, a quarter circle, out to the side.
    if (0x256d..=0x2570).contains(&code) {
        let (down, right) = match code {
            0x256d => (true, true),
            0x256e => (true, false),
            0x256f => (false, false),
            _ => (false, true),
        };
        let (cx, cy) = (mid_x(light) + light / 2.0, mid_y(light) + light / 2.0);
        let radius = cx.min(w - cx).min(cy).min(h - cy);
        let (v, s) = (if down { 1.0 } else { -1.0 }, if right { 1.0 } else { -1.0 });
        let mut points = vec![(cx, if down { h } else { 0.0 })];
        points.extend((0..=ROUND_PIECES / 2).map(|i| {
            let angle = std::f32::consts::FRAC_PI_2 * i as f32 / (ROUND_PIECES / 2) as f32;
            (cx + s * radius * (1.0 - angle.cos()), cy + v * radius * (1.0 - angle.sin()))
        }));
        points.push((if right { w } else { 0.0 }, cy));
        return vec![Shape::Line { points, width: light }];
    }
    // Diagonals, corner to corner.
    let rising = Shape::Line { points: vec![(w, 0.0), (0.0, h)], width: light };
    let falling = Shape::Line { points: vec![(0.0, 0.0), (w, h)], width: light };
    match code {
        0x2571 => return vec![rising],
        0x2572 => return vec![falling],
        0x2573 => return vec![rising, falling],
        _ => {}
    }

    let [up, right, down, left] = ARMS[(code - 0x2500) as usize];
    let (vertical_double, horizontal_double) = (up == 3 || down == 3, left == 3 || right == 3);
    // What the arms across span, top to bottom, and the arms up and down, left to right: an arm
    // reaches past them, so a corner has no notch.
    let across = match (horizontal_double, left.max(right)) {
        (true, _) => (mid_y(light) - light, mid_y(light) + 2.0 * light),
        (false, 0) => (centre_y, centre_y),
        (false, weight) => (mid_y(thick(weight)), mid_y(thick(weight)) + thick(weight)),
    };
    let upright = match (vertical_double, up.max(down)) {
        (true, _) => (mid_x(light) - light, mid_x(light) + 2.0 * light),
        (false, 0) => (centre_x, centre_x),
        (false, weight) => (mid_x(thick(weight)), mid_x(thick(weight)) + thick(weight)),
    };
    let mut shapes = Vec::new();
    // Up and down. A single line meeting a double one stops at its near line; one crossing to a
    // line of its own kind on the far side runs through the middle.
    let through = matches!((up, down), (1 | 2, 1 | 2));
    for (weight, is_up) in [(up, true), (down, false)] {
        match weight {
            0 => {}
            3 => {
                for (x, side, other) in [(mid_x(light) - light, left, right), (mid_x(light) + light, right, left)] {
                    // Its own side doubled: the inner corner; the other: the outer; a single across: through it.
                    let (stop, start) = match (side, other) {
                        (3, _) => (mid_y(light), mid_y(light) + light),
                        (_, 3) => (mid_y(light) + 2.0 * light, mid_y(light) - light),
                        (1 | 2, _) | (_, 1 | 2) => (across.1, across.0),
                        _ => (centre_y, centre_y),
                    };
                    shapes.push(match is_up {
                        true => rect(x, 0.0, light, stop),
                        false => rect(x, start, light, h - start),
                    });
                }
            }
            weight => {
                let t = thick(weight);
                let (mut stop, mut start) =
                    if horizontal_double { (mid_y(light), mid_y(light) + light) } else { (across.1, across.0) };
                if through {
                    (stop, start) = (stop.max(centre_y), start.min(centre_y));
                }
                shapes.push(match is_up {
                    true => rect(mid_x(t), 0.0, t, stop),
                    false => rect(mid_x(t), start, t, h - start),
                });
            }
        }
    }
    // Left and right, the same across.
    let through = matches!((left, right), (1 | 2, 1 | 2));
    for (weight, is_left) in [(left, true), (right, false)] {
        match weight {
            0 => {}
            3 => {
                for (y, side, other) in [(mid_y(light) - light, up, down), (mid_y(light) + light, down, up)] {
                    let (stop, start) = match (side, other) {
                        (3, _) => (mid_x(light), mid_x(light) + light),
                        (_, 3) => (mid_x(light) + 2.0 * light, mid_x(light) - light),
                        (1 | 2, _) | (_, 1 | 2) => (upright.1, upright.0),
                        _ => (centre_x, centre_x),
                    };
                    shapes.push(match is_left {
                        true => rect(0.0, y, stop, light),
                        false => rect(start, y, w - start, light),
                    });
                }
            }
            weight => {
                let t = thick(weight);
                let (mut stop, mut start) =
                    if vertical_double { (mid_x(light), mid_x(light) + light) } else { (upright.1, upright.0) };
                if through {
                    (stop, start) = (stop.max(centre_x), start.min(centre_x));
                }
                shapes.push(match is_left {
                    true => rect(0.0, mid_y(t), stop, t),
                    false => rect(start, mid_y(t), w - start, t),
                });
            }
        }
    }
    merged(shapes)
}

/// Block elements (`U+2580` to `U+259F`): halves, eighths, quarters and shades of the cell, out to
/// its own edges so blocks join, their inner edges on whole device pixels.
fn block(c: char, cell: Cell) -> Vec<Shape> {
    let (w, h, scale) = (cell.width, cell.height, cell.scale);
    let snap_x = |x: f32| ((cell.origin.0 + x) * scale).round() / scale - cell.origin.0;
    let snap_y = |y: f32| ((cell.origin.1 + y) * scale).round() / scale - cell.origin.1;
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Shape::Rect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
    let (mid_x, mid_y) = (snap_x(w / 2.0), snap_y(h / 2.0));
    let code = c as u32;
    let eighths = |n: u32| n as f32 / 8.0;
    match code {
        0x2580 => vec![rect(0.0, 0.0, w, mid_y)],
        // Lower one eighth to the whole block.
        0x2581..=0x2588 => vec![rect(0.0, snap_y(h * eighths(0x2588 - code)), w, h)],
        // Left seven eighths to one.
        0x2589..=0x258f => vec![rect(0.0, 0.0, snap_x(w * eighths(0x2590 - code)), h)],
        0x2590 => vec![rect(mid_x, 0.0, w, h)],
        0x2591..=0x2593 => vec![Shape::Shade((code - 0x2590) as f32 / 4.0)],
        0x2594 => vec![rect(0.0, 0.0, w, snap_y(h * eighths(1)))],
        0x2595 => vec![rect(snap_x(w * eighths(7)), 0.0, w, h)],
        _ => {
            // Quarters: upper left, upper right, lower left, lower right.
            let [ul, ur, ll, lr] = match code {
                0x2596 => [false, false, true, false],
                0x2597 => [false, false, false, true],
                0x2598 => [true, false, false, false],
                0x2599 => [true, false, true, true],
                0x259a => [true, false, false, true],
                0x259b => [true, true, true, false],
                0x259c => [true, true, false, true],
                0x259d => [false, true, false, false],
                0x259e => [false, true, true, false],
                _ => [false, true, true, true],
            };
            let quarters = [
                (ul, rect(0.0, 0.0, mid_x, mid_y)),
                (ur, rect(mid_x, 0.0, w, mid_y)),
                (ll, rect(0.0, mid_y, mid_x, h)),
                (lr, rect(mid_x, mid_y, w, h)),
            ];
            quarters.into_iter().filter(|(on, _)| *on).map(|(_, quarter)| quarter).collect()
        }
    }
}

/// Rectangles that are one line in two pieces (the same row or column, touching), as one.
fn merged(shapes: Vec<Shape>) -> Vec<Shape> {
    let mut out: Vec<Shape> = Vec::new();
    for shape in shapes {
        let Shape::Rect { x, y, width, height } = shape else {
            out.push(shape);
            continue;
        };
        let joins = out.iter_mut().find_map(|kept| match kept {
            Shape::Rect { x: kx, y: ky, width: kw, height: kh } => {
                let along_x = *ky == y && *kh == height && x <= *kx + *kw && *kx <= x + width;
                let along_y = *kx == x && *kw == width && y <= *ky + *kh && *ky <= y + height;
                (along_x || along_y).then_some((kx, ky, kw, kh))
            }
            _ => None,
        });
        match joins {
            Some((kx, ky, kw, kh)) => {
                let (right, foot) = ((*kx + *kw).max(x + width), (*ky + *kh).max(y + height));
                (*kx, *ky) = (kx.min(x), ky.min(y));
                (*kw, *kh) = (right - *kx, foot - *ky);
            }
            None => out.push(Shape::Rect { x, y, width, height }),
        }
    }
    out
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
    const CELL: Cell = Cell { origin: (0.0, 0.0), width: 8.4, height: 20.0, scale: 2.0, line: 1.0 };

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

    /// The rectangles a character is drawn with, as (x, y, width, height).
    fn rects(c: char) -> Vec<(f32, f32, f32, f32)> {
        shapes(c, CELL)
            .into_iter()
            .map(|shape| match shape {
                Shape::Rect { x, y, width, height } => (x, y, width, height),
                other => panic!("{c:?}: {other:?}"),
            })
            .collect()
    }

    /// On whole device pixels, so a line is crisp and meets the next cell's.
    fn on_pixels(v: f32) -> bool {
        (v * CELL.scale - (v * CELL.scale).round()).abs() < 1e-3
    }

    #[test]
    fn a_box_s_lines_reach_the_cell_s_edges_on_whole_pixels() {
        let (w, h) = (CELL.width, CELL.height);
        let [(x, y, width, height)] = rects('\u{2500}')[..] else { panic!("one line") };
        assert_eq!((x, x + width, height), (0.0, w, 1.0), "─ end to end, a light line thick");
        assert!(on_pixels(y) && (y - (h / 2.0 - 0.5)).abs() <= 0.5, "centred: {y}");
        // │ runs from the top to the foot: it meets the rows above and below.
        let vertical = rects('\u{2502}');
        let top = vertical.iter().map(|r| r.1).fold(f32::MAX, f32::min);
        let foot = vertical.iter().map(|r| r.1 + r.3).fold(0.0, f32::max);
        assert_eq!((top, foot), (0.0, h));
        assert!(vertical.iter().all(|r| r.0 == vertical[0].0 && on_pixels(r.0) && r.2 == 1.0));
        // Its thickness, and where it sits across, on whole pixels; along, it reaches the cell's edges.
        let crisp = |(x, y, width, height): (f32, f32, f32, f32), origin: (f32, f32)| match width > height {
            true => on_pixels(origin.1 + y) && on_pixels(height),
            false => on_pixels(origin.0 + x) && on_pixels(width),
        };
        for origin in [(0.0, 0.0), (16.8, 40.0), (25.2, 60.0)] {
            for c in '\u{2500}'..='\u{2503}' {
                let shapes = shapes(c, Cell { origin, ..CELL });
                for shape in shapes {
                    let Shape::Rect { x, y, width, height } = shape else { panic!() };
                    assert!(crisp((x, y, width, height), origin), "{c:?} at {origin:?}: {x} {y} {width} {height}");
                }
            }
        }
        assert!(rects('\u{2503}').iter().all(|r| r.2 == 2.0), "┃ heavy: twice as thick");
    }

    #[test]
    fn a_corner_s_arms_meet_without_a_notch() {
        // ┌: down and right, each reaching past the other's line.
        let corner = rects('\u{250c}');
        let down = corner.iter().find(|r| r.3 > r.2).unwrap();
        let right = corner.iter().find(|r| r.2 > r.3).unwrap();
        assert!(down.1 <= right.1 && right.0 <= down.0, "{corner:?}");
        assert_eq!((down.1 + down.3, right.0 + right.2), (CELL.height, CELL.width));
        // ┼ covers the cell's full width and height.
        let cross = rects('\u{253c}');
        assert!(cross.iter().any(|r| r.1 == 0.0) && cross.iter().any(|r| r.1 + r.3 == CELL.height));
        assert!(cross.iter().any(|r| r.0 == 0.0) && cross.iter().any(|r| r.0 + r.2 == CELL.width));
    }

    #[test]
    fn a_double_line_is_two_light_ones_a_light_one_apart() {
        let mut double = rects('\u{2550}');
        double.sort_by(|a, b| a.1.total_cmp(&b.1));
        let [upper, lower] = double[..] else { panic!("{double:?}") };
        assert_eq!((upper.3, lower.3, lower.1 - (upper.1 + upper.3)), (1.0, 1.0, 1.0));
        assert!(upper.0 == 0.0 && upper.0 + upper.2 == CELL.width);
        // ╔: the outer lines meet at the outer corner, the inner ones at the inner corner.
        let corner = rects('\u{2554}');
        let verticals: Vec<_> = corner.iter().filter(|r| r.3 > r.2).collect();
        let horizontals: Vec<_> = corner.iter().filter(|r| r.2 > r.3).collect();
        let (outer_v, inner_v) = (
            verticals.iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap(),
            verticals.iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap(),
        );
        let (outer_h, inner_h) = (
            horizontals.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap(),
            horizontals.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap(),
        );
        assert_eq!((outer_v.1, outer_h.0), (outer_h.1, outer_v.0), "outer corner: {corner:?}");
        assert_eq!((inner_v.1, inner_h.0), (inner_h.1, inner_v.0), "inner corner: {corner:?}");
        // ╟: a single line joins a double one at its near line, never across its gap.
        let joined = rects('\u{255f}');
        let right_arm = joined.iter().find(|r| r.2 > r.3).unwrap();
        let near = joined.iter().filter(|r| r.3 > r.2).map(|r| r.0).fold(0.0, f32::max);
        assert_eq!(right_arm.0, near, "{joined:?}");
    }

    #[test]
    fn round_corners_dashes_and_diagonals() {
        let (w, h) = (CELL.width, CELL.height);
        let [Shape::Line { points, width }] = &shapes('\u{256d}', CELL)[..] else { panic!() };
        let (first, last) = (points[0], *points.last().unwrap());
        assert_eq!((first.1, last.0, *width), (h, w, CELL.line), "╭ from the foot round to the right edge");
        assert!((first.0 - w / 2.0).abs() <= 0.5 && (last.1 - h / 2.0).abs() <= 0.5);
        let dashes = rects('\u{2504}');
        assert_eq!(dashes.len(), 3, "┄ three dashes");
        assert!(dashes.windows(2).all(|pair| pair[0].0 + pair[0].2 < pair[1].0), "with gaps: {dashes:?}");
        assert_eq!(rects('\u{250a}').len(), 4, "┊ four");
        assert_eq!(shapes('\u{2571}', CELL), [Shape::Line { points: vec![(w, 0.0), (0.0, h)], width: CELL.line }]);
        assert_eq!(shapes('\u{2573}', CELL).len(), 2, "╳ both");
        assert!(('\u{2500}'..='\u{257f}').all(|c| !shapes(c, CELL).is_empty()), "every box character draws");
    }

    #[test]
    fn blocks_fill_their_part_of_the_cell_to_its_edges() {
        let (w, h) = (CELL.width, CELL.height);
        assert_eq!(rects('\u{2588}'), [(0.0, 0.0, w, h)], "█ the whole cell");
        assert_eq!(rects('\u{2580}'), [(0.0, 0.0, w, 10.0)], "▀ the upper half");
        assert_eq!(rects('\u{2584}'), [(0.0, 10.0, w, 10.0)], "▄ the lower");
        assert_eq!(rects('\u{2581}'), [(0.0, 17.5, w, 2.5)], "▁ the lowest eighth");
        assert_eq!(rects('\u{258f}'), [(0.0, 0.0, 1.0, h)], "▏ the leftmost eighth, on whole pixels");
        assert_eq!(rects('\u{2590}'), [(4.0, 0.0, w - 4.0, h)], "▐ the right half");
        assert_eq!(rects('\u{2595}'), [(7.5, 0.0, w - 7.5, h)], "▕ the rightmost eighth");
        assert_eq!(rects('\u{2594}'), [(0.0, 0.0, w, 2.5)], "▔ the top eighth");
        assert_eq!(rects('\u{2596}'), [(0.0, 10.0, 4.0, 10.0)], "▖ the lower left quarter");
        let mut checker = rects('\u{259a}');
        checker.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert_eq!(checker, [(0.0, 0.0, 4.0, 10.0), (4.0, 10.0, w - 4.0, 10.0)], "▚ upper left and lower right");
        assert_eq!(rects('\u{259f}').len(), 3, "▟ three quarters");
        assert_eq!(shapes('\u{2591}', CELL), [Shape::Shade(0.25)]);
        assert_eq!(shapes('\u{2592}', CELL), [Shape::Shade(0.5)]);
        assert_eq!(shapes('\u{2593}', CELL), [Shape::Shade(0.75)]);
        assert!(('\u{2580}'..='\u{259f}').all(|c| is_drawn(c) && !shapes(c, CELL).is_empty()));
    }

    #[test]
    fn shapes_are_worked_out_once_a_place_and_kept_bounded() {
        let mut cache = Cache::default();
        let at = |x: f32, y: f32| Cell { origin: (x, y), ..CELL };
        // Columns 0 to 9 and rows 0 to 4: 8.4 wide on a 2x screen, five places within a pixel.
        for (column, line) in (0..10).flat_map(|column| (0..5).map(move |line| (column, line))) {
            let cell = at(column as f32 * 8.4, line as f32 * 20.0);
            for c in ['\u{2502}', '\u{2500}', '\u{e0b0}'] {
                // The same, to a thousandth of a pixel (float rounding differs from cell to cell).
                let numbers = |shapes: &[Shape]| -> Vec<f32> {
                    shapes
                        .iter()
                        .flat_map(|shape| match shape {
                            Shape::Rect { x, y, width, height } => vec![*x, *y, *width, *height],
                            Shape::Polygon(points) | Shape::Line { points, .. } => {
                                points.iter().flat_map(|(x, y)| [*x, *y]).collect()
                            }
                            Shape::Shade(strength) => vec![*strength],
                        })
                        .collect()
                };
                let (kept, direct) = (numbers(&cache.get(c, cell)), numbers(&overlapped(shapes(c, cell), cell)));
                assert_eq!(kept.len(), direct.len());
                assert!(kept.iter().zip(&direct).all(|(a, b)| (a - b).abs() < 1e-3), "{c:?} at {column}, {line}");
            }
        }
        // 8.4 px is 16.8 device pixels: a column starts at one of five places within one.
        assert_eq!(cache.len(), 3 * 5, "once a place");
        for i in 0..(MAX_CACHED as u32 + 10) {
            cache.get(char::from_u32(0x2500 + i % 0x80).unwrap(), at(i as f32 * 0.37, 0.0));
        }
        assert!(cache.len() <= MAX_CACHED);
    }

    #[test]
    fn a_filled_shape_at_its_cell_s_side_reaches_a_device_pixel_past_it() {
        let (w, h, past) = (CELL.width, CELL.height, 1.0 / CELL.scale);
        let arrow = overlapped(shapes('\u{e0b0}', CELL), CELL);
        assert_eq!(
            arrow,
            [Shape::Polygon(vec![(-past, 0.0), (w + past, h / 2.0), (-past, h)])],
            "into the segment it ends"
        );
        let left = overlapped(shapes('\u{e0b2}', CELL), CELL);
        assert_eq!(left, [Shape::Polygon(vec![(w + past, 0.0), (-past, h / 2.0), (w + past, h)])]);
        let [Shape::Rect { x, width, .. }] = overlapped(shapes('\u{2500}', CELL), CELL)[..] else { panic!() };
        assert_eq!((x, x + width), (-past, w + past), "─ into both neighbours");
        let [Shape::Rect { x, width, .. }] = overlapped(shapes('\u{2502}', CELL), CELL)[..].to_vec()[..1] else {
            panic!()
        };
        assert!(x > 0.0 && x + width < w, "│ is inside its cell: as it was");
        let half = overlapped(shapes('\u{2590}', CELL), CELL);
        assert_eq!(
            half,
            [Shape::Rect { x: 4.0, y: 0.0, width: w + past - 4.0, height: h }],
            "▐ past its right side only"
        );
        assert_eq!(overlapped(shapes('\u{2591}', CELL), CELL), [Shape::Shade(0.25)], "a shade as it is");
        assert_eq!(overlapped(shapes('\u{e0b1}', CELL), CELL), shapes('\u{e0b1}', CELL), "a line as it is");
    }

    #[test]
    fn backgrounds_side_by_side_meet_on_a_pixel_s_edge() {
        // Columns 2 to 3 and 3 to 5, 8.4 wide on a 2x screen: their shared side lands inside a pixel.
        let (a, b) = (pixel_span(16.8, 25.2, 2.0), pixel_span(25.2, 42.0, 2.0));
        assert_eq!(a.1, b.0, "the same side");
        assert_eq!((a.0 * 2.0).fract(), 0.0);
        assert_eq!((a.1 * 2.0).fract(), 0.0);
        assert_eq!(a, (17.0, 25.0));
    }

    #[test]
    fn only_characters_made_to_fill_their_cell_are_drawn() {
        assert!(is_drawn('\u{e0b0}') && is_drawn('\u{e0bf}'));
        assert!(!is_drawn('a') && !is_drawn('\u{e0af}') && !is_drawn('\u{e0c0}') && !is_drawn('\u{2713}'));
        assert!(shapes('a', CELL).is_empty());
    }
}
