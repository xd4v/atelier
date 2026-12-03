//! How many columns and lines fit in a pane, from its size in pixels.

/// A grid size in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub columns: usize,
    pub lines: usize,
}

/// The smallest grid a terminal keeps: programs misbehave below it.
pub const MIN: GridSize = GridSize { columns: 2, lines: 1 };

/// The grid that fits `width` x `height` pixels with cells of `cell_width` x `cell_height`.
pub fn fit(width: f32, height: f32, cell_width: f32, cell_height: f32) -> GridSize {
    let cells = |length: f32, cell: f32, min: usize| {
        if cell > 0.0 && length.is_finite() && length > 0.0 { ((length / cell).floor() as usize).max(min) } else { min }
    };
    GridSize { columns: cells(width, cell_width, MIN.columns), lines: cells(height, cell_height, MIN.lines) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_cells_only() {
        assert_eq!(fit(800.0, 400.0, 7.2, 20.0), GridSize { columns: 111, lines: 20 });
        assert_eq!(fit(799.9, 419.9, 7.2, 20.0), GridSize { columns: 111, lines: 20 });
    }

    #[test]
    fn never_smaller_than_the_minimum() {
        assert_eq!(fit(0.0, 0.0, 7.2, 20.0), MIN);
        assert_eq!(fit(-5.0, 10.0, 7.2, 20.0), MIN);
        assert_eq!(fit(100.0, 100.0, 0.0, 0.0), MIN);
    }
}
