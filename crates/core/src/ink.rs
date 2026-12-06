//! The colours Atelier writes into a terminal itself (`atl setup`'s lines), as `0xRRGGBB`: kept
//! here so `atl` and the app's theme (decisions.md §16), which takes its tokens from them, never
//! drift apart.

/// Violet: what your files run for you (`repos.yml`'s setup, hooks): automations.
pub const AUTOMATION: u32 = 0xAE88BA;
/// Secondary text: what a line is about, before what matters in it.
pub const SECONDARY: u32 = 0x8B8D98;
/// Quiet: where a line comes from (`repos.yml`).
pub const QUIET: u32 = 0x4A4C55;
/// Coral: only for what failed.
pub const FAILED: u32 = 0xFF7A6B;

/// The escape that writes what follows in `rgb`, as a terminal reads 24-bit colour.
pub fn fg(rgb: u32) -> String {
    format!("\x1b[38;2;{};{};{}m", (rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff)
}

/// The escape that goes back to the terminal's own colour.
pub const RESET: &str = "\x1b[0m";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_written_as_24_bit() {
        assert_eq!(fg(AUTOMATION), "\x1b[38;2;174;136;186m");
    }
}
