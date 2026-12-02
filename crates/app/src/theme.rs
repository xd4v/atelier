//! The one theme module (decisions.md §16, `mockups/atelier-type-and-colour.html`). Every colour,
//! size, spacing and duration a view uses comes from here; views never hardcode a value.

/// The window ground.
pub const GROUND: u32 = 0x0E0F13;

/// The default window size in points, the frame every mockup is drawn in.
pub const WINDOW_SIZE: (f32, f32) = (1440.0, 900.0);

#[cfg(test)]
mod tests {
    use super::*;

    /// Golden values: a change here is a change to the visual system, so it changes §16 first.
    #[test]
    fn colours_match_the_spec() {
        assert_eq!(GROUND, 0x0E0F13);
    }

    #[test]
    fn window_matches_the_mockup_frame() {
        assert_eq!(WINDOW_SIZE, (1440.0, 900.0));
    }
}
