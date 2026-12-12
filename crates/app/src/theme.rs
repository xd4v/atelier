//! The one theme module (decisions.md §16, `mockups/oyez-type-and-colour.html`). Every colour,
//! size, spacing and duration a view uses comes from here; views never hardcode a value.
//!
//! Colours are typed `const`s, so a view cannot pass a stray hex. Measures the mockups use off the
//! 4 · 8 · 16 · 24 · 32 · 48 scale are kept faithful and named in `layout`.

use gpui::Rgba;

/// An opaque colour from its `0xRRGGBB` value.
pub const fn hex(rgb: u32) -> Rgba {
    Rgba { r: channel(rgb, 16), g: channel(rgb, 8), b: channel(rgb, 0), a: 1.0 }
}

/// A colour as `#RRGGBB`, the way §16 writes it.
pub fn hex_string(colour: Rgba) -> String {
    let byte = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", byte(colour.r), byte(colour.g), byte(colour.b))
}

const fn channel(rgb: u32, shift: u32) -> f32 {
    ((rgb >> shift) & 0xff) as f32 / 255.0
}

/// The whole palette is the spec (§16), golden-tested; screens adopt each colour as they land.
#[allow(dead_code)]
pub mod colour {
    use super::hex;
    use gpui::Rgba;

    pub const GROUND_HEX: u32 = 0x0E0F13;
    pub const TEXT_HEX: u32 = 0xE6E6EA;
    pub const TEXT_SECONDARY_HEX: u32 = oyez_core::ink::SECONDARY;

    pub const GROUND: Rgba = hex(GROUND_HEX);
    pub const HAIRLINE: Rgba = hex(0x1D1E24);
    pub const TEXT: Rgba = hex(TEXT_HEX);
    pub const TEXT_SECONDARY: Rgba = hex(TEXT_SECONDARY_HEX);
    /// Lime: only where an agent is working.
    pub const AGENT: Rgba = hex(0xC9FF3B);
    /// Blue: only where you can act.
    pub const YOU: Rgba = hex(0x7C9CFF);
    pub const YOU_HOVER: Rgba = hex(0xA3B8FF);
    /// Coral: only for what failed. Text and dots, never fills.
    pub const FAILED: Rgba = hex(oyez_core::ink::FAILED);
    /// Violet: only for what your files run for you (`repos.yml`'s setup, hooks): automations.
    pub const AUTOMATION: Rgba = hex(oyez_core::ink::AUTOMATION);
    /// The idle dot's ring.
    pub const IDLE_RING: Rgba = hex(0x5C5F6B);
    /// The done dot, and quiet separators (`/`, `·`).
    pub const QUIET: Rgba = hex(oyez_core::ink::QUIET);
    /// Input borders.
    pub const BORDER: Rgba = hex(0x2A2B32);
    /// A control under the pointer.
    pub const HOVER: Rgba = hex(0x1A1B21);
    /// Inline code's wash in a markdown preview: the text is one family, so code stands out by
    /// what is behind it (David, 9 December 2026), as calm as a hairline.
    pub const CODE: Rgba = HAIRLINE;
    /// Syntax colour in a file's text (`oyez-file-reader-syntax`, §16): tone does most of the
    /// work, and the two colours it adds are the terminal palette's own, clear of lime, blue,
    /// coral and violet. A YAML value written plain: the palette's white, a step under a key.
    pub const SYNTAX_VALUE: Rgba = hex(super::terminal::PALETTE.ansi[7]);
    /// Text taken literally (a quoted string, code): the palette's cyan.
    pub const SYNTAX_LITERAL: Rgba = hex(super::terminal::PALETTE.ansi[6]);
    /// The current row (the open board in the sidebar).
    pub const SELECTED: Rgba = hex(0x16171C);
    /// A sheet over the board (`oyez-new-task`): a step above the ground. In that mockup, not
    /// in §16's list of greys.
    pub const SHEET: Rgba = hex(0x121318);
    /// The diff pane (`oyez-review`, `oyez-type-and-colour`): an added line's ground and a
    /// removed line's, the only filled grounds (§16), a removed line's text, and a hunk's `@@`.
    pub const DIFF_ADDED: Rgba = hex(0x131C16);
    pub const DIFF_REMOVED: Rgba = hex(0x1E1517);
    pub const DIFF_REMOVED_TEXT: Rgba = hex(0xA9ABB4);
    pub const DIFF_HUNK: Rgba = hex(0x111217);
    /// A pane's tab strip (`oyez-tabs`): a step below the ground, so the active tab, on the
    /// ground, joins its pane.
    pub const STRIP: Rgba = hex(0x0B0C0F);
    /// A tab under the pointer, a step above the ground (the sheet's grey).
    pub const TAB_HOVER: Rgba = SHEET;
    /// What dims the window behind a sheet (`rgba(10, 11, 14, 0.62)` in the mockup).
    pub const BACKDROP: Rgba = Rgba { r: 10.0 / 255.0, g: 11.0 / 255.0, b: 14.0 / 255.0, a: 0.62 };
    /// Text on the blue of a solid button.
    pub const ON_YOU: Rgba = GROUND;
    /// How strongly panes other than the focused one are drawn, so you see where you are: a veil
    /// of the ground colour over the finished pane, so every pixel mixes toward the ground alike
    /// (per-element opacity let glyphs show through their backgrounds). A feel dial (not in a
    /// mockup).
    pub const UNFOCUSED_PANE_STRENGTH: f32 = 0.65;
    /// How strongly a row is drawn while it is being dragged, its copy under the pointer. A feel
    /// dial (not in a mockup).
    pub const DRAGGED_ROW_STRENGTH: f32 = 0.65;
    /// The same for a tab being dragged (`oyez-tabs` uses the board's drag language).
    pub const DRAGGED_TAB_STRENGTH: f32 = DRAGGED_ROW_STRENGTH;
    // Dimmed, still readable: a tweak outside this does not build.
    const _: () = assert!(UNFOCUSED_PANE_STRENGTH > 0.3 && UNFOCUSED_PANE_STRENGTH < 1.0);
}

pub mod text {
    use gpui::FontWeight;

    /// Bundled with the app (§16), never assumed installed.
    pub const FAMILY: &str = "JetBrains Mono";
    /// Task titles, boards, body.
    pub const BODY: f32 = 14.0;
    /// Meta, terminals, status bar, card titles.
    pub const META: f32 = 12.0;
    pub const REGULAR: FontWeight = FontWeight::NORMAL;
    pub const SEMIBOLD: FontWeight = FontWeight::SEMIBOLD;
    /// Line height as a multiple of the size.
    pub const LINE_HEIGHT: f32 = 1.5;
    /// The one exception to two sizes (David, 10 December 2026): a markdown preview's title (`#`),
    /// two steps of the 7:6 between them up from body text, on the 4 px grid. Tighter leading, as
    /// display type wants: a title that wraps stays one block.
    pub const PREVIEW_TITLE: f32 = 20.0;
    pub const PREVIEW_TITLE_LINE_HEIGHT: f32 = 1.3;
    /// A character's width as a multiple of the size: the family is monospaced, its advance 0.6
    /// em. What a measure in characters, or a text's width before it is laid out, is made of.
    pub const ADVANCE: f32 = 0.6;
}

/// The spacing scale: 4 · 8 · 16 · 24 · 32 · 48. The whole scale is the spec, used or not yet.
#[allow(dead_code)]
pub mod space {
    pub const S4: f32 = 4.0;
    pub const S8: f32 = 8.0;
    pub const S16: f32 = 16.0;
    pub const S24: f32 = 24.0;
    pub const S32: f32 = 32.0;
    pub const S48: f32 = 48.0;
}

/// Measures of the window chrome, from `mockups/oyez-board.html`. Values off the spacing scale
/// are the mockup's own, kept faithful.
pub mod layout {
    use super::space::*;

    /// The default window size: the frame every mockup is drawn in.
    pub const WINDOW_SIZE: (f32, f32) = (1440.0, 900.0);
    /// The smallest window: the sidebar, the main area's padding and one board column still fit.
    pub const WINDOW_MIN_SIZE: (f32, f32) = (640.0, 400.0);
    pub const TITLE_BAR_HEIGHT: f32 = 40.0;
    pub const TITLE_BAR_PAD_LEFT: f32 = 20.0;
    pub const TITLE_BAR_PAD_RIGHT: f32 = 12.0;
    pub const TITLE_BAR_GAP: f32 = S16;
    /// The native traffic lights: three 12 px buttons, 8 px apart.
    pub const TRAFFIC_LIGHT: f32 = 12.0;
    pub const TRAFFIC_LIGHTS_WIDTH: f32 = TRAFFIC_LIGHT * 3.0 + S8 * 2.0;
    /// The mockup's spacer between the traffic lights and the icons.
    pub const AFTER_TRAFFIC_LIGHTS: f32 = S4;
    pub const ICON_BUTTON: f32 = 28.0;
    /// Icons are 16 px, drawn with a 1.2 px stroke (in their SVG files).
    pub const ICON: f32 = S16;
    pub const ICON_GAP: f32 = S4;
    pub const BREADCRUMB_INSET: f32 = S4;
    pub const BREADCRUMB_GAP: f32 = 12.0;
    /// A press on a task's title that moves this far drags the window; less, and it is a click,
    /// which renames the task. A feel dial (not in a mockup).
    pub const TITLE_DRAG_SLOP: f32 = S4;
    pub const SIDEBAR_WIDTH: f32 = 200.0;
    /// Padding of the sidebar: top (above the vault switcher, `oyez-board`), sides, bottom.
    pub const SIDEBAR_PAD: (f32, f32, f32) = (12.0, S16, 20.0);
    /// Padding of the sidebar's bottom row: vertical, horizontal.
    pub const SIDEBAR_FOOTER_PAD: (f32, f32) = (3.0, S16);
    /// Padding of the main area: top, sides, bottom.
    pub const MAIN_PAD: (f32, f32, f32) = (S24, S48, S48);
    /// Padding of the status bar: vertical, horizontal.
    pub const STATUS_BAR_PAD: (f32, f32) = (S8, S48);
    pub const STATUS_BAR_GAP: f32 = S16;
    /// Between a dot and its words in the status bar (`gap: 8px`).
    pub const STATUS_DOT_GAP: f32 = S8;
    /// Between the parts of a note at the status bar's right (a failed delete: its dot, what
    /// happened, retry; `gap: 12px`).
    pub const STATUS_NOTE_GAP: f32 = 12.0;
    /// Between dots side by side (a board's agents in the sidebar, `gap: 4px`).
    pub const DOT_GAP: f32 = S4;
    /// Between a sidebar entry's name and its dots.
    pub const SIDEBAR_ITEM_GAP: f32 = S8;
    /// Dots a sidebar entry shows at most: a board with more agents is no less lit.
    pub const SIDEBAR_MAX_DOTS: usize = 8;
    pub const HAIRLINE: f32 = 1.0;
    /// A pane header: one line of meta text with its padding (vertical, horizontal), over a hairline.
    pub const PANE_HEADER_PAD: (f32, f32) = (S8, S16);
    /// The smallest pane a split or a divider leaves: about 20 columns and 2 rows with header and
    /// padding (not in a mockup).
    pub const PANE_MIN: (f32, f32) = (176.0, 120.0);
    /// A divider is drawn as a hairline but grabbed across this width (not in a mockup).
    pub const DIVIDER_GRAB: f32 = 7.0;
    pub const RADIUS: f32 = S4;
    pub const DOT: f32 = 6.0;

    // The board (`oyez-board`).
    /// A sidebar entry's padding: vertical, horizontal.
    pub const SIDEBAR_ITEM_PAD: (f32, f32) = (6.0, S8);
    /// Columns share the width, none narrower than this; past that the board scrolls sideways.
    pub const COLUMN_MIN_WIDTH: f32 = 220.0;
    pub const COLUMN_GAP: f32 = S32;
    /// A column header: one 18 px line of meta text, then this, then a hairline.
    pub const COLUMN_HEADER_PAD_BOTTOM: f32 = S8;
    pub const COLUMN_HEADER_GAP: f32 = S8;
    /// A column's `+`: its icon this size, its button pulled in this much (vertical, right) so the
    /// header stays a line of text tall.
    pub const COLUMN_ICON: f32 = 14.0;
    pub const COLUMN_PLUS_MARGIN: (f32, f32) = (-5.0, -6.0);
    /// A column's `···`: pulled in toward its `+` (vertical, right) as the mockup's margins do.
    pub const COLUMN_MORE_MARGIN: (f32, f32) = (-5.0, 0.0);
    /// A column's menu (`oyez-board-column-menu`): its width, and its top below the column's,
    /// its right edge on the column's.
    pub const COLUMN_MENU_WIDTH: f32 = 240.0;
    /// An empty board's words in its first column (`oyez-empty-board`): below the header, the
    /// space above and below its sentence, the sentence's measure (36 characters at 12 px), and
    /// the space between a link and its key.
    pub const EMPTY_PAD_TOP: f32 = S16;
    pub const EMPTY_TEXT_GAP: (f32, f32) = (6.0, S16);
    pub const EMPTY_MEASURE: f32 = 36.0 * super::text::ADVANCE * super::text::META;
    pub const EMPTY_KEY_GAP: f32 = 12.0;
    /// A vault with no board (`oyez-empty-vault`): from the top of the main area, the space
    /// below its sentence, and the sentence's measure.
    pub const VAULT_EMPTY_TOP: f32 = S16;
    pub const VAULT_EMPTY_BELOW: f32 = S24;
    pub const VAULT_EMPTY_MEASURE: f32 = 64.0 * super::text::ADVANCE * super::text::META;
    /// The title bar's `+` menu (`oyez-new-menu`): its width, the space down to it from the
    /// button, and how far left of the button it starts.
    pub const NEW_MENU_WIDTH: f32 = 200.0;
    pub const NEW_MENU_BELOW: f32 = 6.0;
    pub const NEW_MENU_LEFT: f32 = -S4;
    /// A shortcut hint (`oyez-tip-rules`'s `.tip`): its space from its control, height (its 18
    /// px line, padding and border), side padding, the gap between its name and keys, its shadow.
    pub const HINT_BELOW: f32 = 6.0;
    pub const HINT_HEIGHT: f32 = 28.0;
    pub const HINT_PAD: f32 = S8;
    pub const HINT_GAP: f32 = 12.0;
    pub const HINT_SHADOW: (f32, f32, f32) = (S8, S24, 0.4);
    /// An assignee's circle at a card's top right (`oyez-board-calm`).
    pub const AVATAR: f32 = 18.0;
    /// The done timeline (`oyez-done-timeline`): the main area's padding (top, sides) and
    /// measure; a day's heading's space above and below; a row's padding (top, sides) and the gap
    /// between its columns; the time's column (7 characters), the dot's, the id's and the code's
    /// (12 characters).
    pub const TIMELINE_PAD: (f32, f32) = (S8, S48);
    pub const TIMELINE_MAX_WIDTH: f32 = 1040.0;
    pub const TIMELINE_DAY_TOP: f32 = S24;
    pub const TIMELINE_DAY_BELOW: f32 = S8;
    pub const TIMELINE_ROW_PAD: (f32, f32) = (S8, 12.0);
    pub const TIMELINE_GAP: f32 = S16;
    pub const TIMELINE_TIME_COLUMN: f32 = 7.0 * super::text::ADVANCE * super::text::META;
    pub const TIMELINE_DOT_COLUMN: f32 = 14.0;
    pub const TIMELINE_ID_COLUMN: f32 = 12.0 * super::text::ADVANCE * super::text::META;
    /// Its range menu (`oyez-done-range`): its width, under the breadcrumb, its custom range's
    /// padding (top and bottom, sides) and gap, a field's height, padding, gap and label (4
    /// characters).
    pub const TIMELINE_MENU_WIDTH: f32 = 260.0;
    pub const TIMELINE_MENU_BELOW: f32 = 10.0;
    pub const TIMELINE_CUSTOM_PAD: (f32, f32) = (6.0, 10.0);
    pub const TIMELINE_CUSTOM_GAP: f32 = S8;
    pub const TIMELINE_FIELD_HEIGHT: f32 = S32;
    pub const TIMELINE_FIELD_PAD: f32 = 10.0;
    pub const TIMELINE_FIELD_GAP: f32 = 12.0;
    pub const TIMELINE_FIELD_LABEL: f32 = 4.0 * super::text::ADVANCE * super::text::META;
    /// Find's bar (`oyez-find`): from the pane body's top right, the gap between its parts,
    /// its padding (top and right, left), its corners, its field's width and its icons.
    pub const FIND_TOP: f32 = S8;
    pub const FIND_RIGHT: f32 = S16;
    pub const FIND_GAP: f32 = S8;
    pub const FIND_PAD: (f32, f32) = (S4, 10.0);
    pub const FIND_RADIUS: f32 = 6.0;
    pub const FIND_FIELD_WIDTH: f32 = 150.0;
    pub const FIND_ICON: f32 = 12.0;
    pub const COLUMN_MENU_TOP: f32 = 30.0;
    /// A task row: padding above and below, between its title and meta lines, and between the dot,
    /// the title and the avatar (10 px in the mockup, off the 4 · 8 scale, kept for the grid).
    pub const ROW_PAD: f32 = 12.0;
    pub const ROW_GAP: f32 = S4;
    pub const ROW_COLUMN_GAP: f32 = 10.0;
    /// Space above a column's first row, under its header's hairline, so a selected first row's
    /// ring does not sit on that hairline. A feel dial (the mockups have none).
    pub const COLUMN_LIST_PAD_TOP: f32 = S4;
    /// How far the selected row's grey reaches past its column on each side (`margin: 0 -8px`).
    pub const ROW_SELECTED_OUTSET: f32 = S8;
    // The diff pane (`oyez-review`, `oyez-review-comment`).
    /// A file's header: its padding (vertical, horizontal) and the gap between its parts.
    pub const DIFF_FILE_PAD: (f32, f32) = (10.0, S16);
    pub const DIFF_FILE_GAP: f32 = 12.0;
    /// A hunk's `@@` line, and the files' count at the end: their padding.
    pub const DIFF_HUNK_PAD: (f32, f32) = (6.0, S16);
    pub const DIFF_FOOTER_PAD: (f32, f32) = (12.0, S16);
    /// `since you looked | whole branch` (`.seg`): its inset, each choice's padding (vertical,
    /// horizontal) and corners.
    pub const SEGMENT_PAD: f32 = 2.0;
    pub const SEGMENT_ITEM_PAD: (f32, f32) = (1.0, S8);
    pub const SEGMENT_ITEM_RADIUS: f32 = 3.0;
    /// Its task's checks (`.checks`): their padding, and the gaps between them (vertical,
    /// horizontal).
    pub const DIFF_CHECKS_PAD: (f32, f32) = (10.0, S16);
    pub const DIFF_CHECKS_GAP: (f32, f32) = (S4, S24);
    /// A pane header's icon buttons (the task file's edit and preview): 24 px, a 14 px icon, 16 px
    /// apart (`oyez-review`'s `.ic` in `.r`).
    pub const PANE_ICON_BUTTON: f32 = 24.0;
    pub const PANE_ICON: f32 = 14.0;
    pub const PANE_ICON_GAP: f32 = S16;

    /// The task file's preview (`oyez-review`'s `.md`): its padding (vertical, horizontal), line
    /// height as a multiple of the size, and measure (62 characters of 14 px JetBrains Mono, whose
    /// advance is 0.6 em).
    pub const PREVIEW_PAD: (f32, f32) = (20.0, S24);
    pub const PREVIEW_LINE_HEIGHT: f32 = 1.6;
    pub const PREVIEW_MEASURE: f32 = 62.0 * super::text::ADVANCE * super::text::BODY;
    /// Under the fields' line, and between two fields.
    pub const PREVIEW_FIELDS_AFTER: f32 = S16;
    pub const PREVIEW_FIELDS_GAP: f32 = S16;
    /// A markdown file's headings, as a document's (David, 7 December 2026: the task file's quiet
    /// labels made a file's title look like a caption): the space over and under a title (`#`), a
    /// section (`##`) and what is deeper. More over than under, so each sits with what it heads.
    pub const PREVIEW_H1_SPACE: (f32, f32) = (S32, S16);
    pub const PREVIEW_H2_SPACE: (f32, f32) = (S24, S8);
    pub const PREVIEW_H3_SPACE: (f32, f32) = (S16, S4);
    /// Under a paragraph or a list; under the quiet line heading a reading list.
    pub const PREVIEW_BLOCK_AFTER: f32 = 10.0;
    pub const PREVIEW_LEAD_AFTER: f32 = S4;
    /// A list's indent (its marker sits in it, ending a gap before the text), between items.
    pub const PREVIEW_LIST_INDENT: f32 = 22.0;
    pub const PREVIEW_MARKER_GAP: f32 = S8;
    pub const PREVIEW_ITEM_GAP: f32 = 2.0;
    /// A table's cell: its padding over and under, and after it (the next column's gap).
    pub const PREVIEW_CELL_PAD: (f32, f32) = (S4, S16);
    /// A table's columns share its width by their longest cell, in characters, within these.
    pub const PREVIEW_COLUMN_CHARS: (f32, f32) = (4.0, 48.0);
    /// A fenced block's inset (not drawn: terminal-sized text, inset like a list).
    pub const PREVIEW_CODE_INSET: f32 = S16;
    /// A line: its height, its number's column and the space after it, its `+` / `−` column, the
    /// blue rule of a line selected.
    pub const DIFF_LINE_HEIGHT: f32 = 22.0;
    pub const DIFF_NUMBER_WIDTH: f32 = 44.0;
    pub const DIFF_NUMBER_PAD: f32 = 12.0;
    pub const DIFF_SIGN_WIDTH: f32 = 16.0;
    pub const DIFF_SELECTED_RULE: f32 = 2.0;
    /// The note to the agent under the lines selected (`oyez-review-comment`): its margins (top,
    /// right, bottom, left), corners, its field's padding (vertical, horizontal) and gap, its foot's
    /// padding and gaps (between lines, between parts).
    pub const COMPOSER_MARGIN: (f32, f32, f32, f32) = (6.0, S16, 10.0, 60.0);
    pub const COMPOSER_RADIUS: f32 = 6.0;
    pub const COMPOSER_PAD: (f32, f32) = (10.0, 12.0);
    pub const COMPOSER_GAP: f32 = 12.0;
    /// Between the words of the note's foot (`pastes into Claude with a.rs:4`), and a key and what
    /// it does (`↵ send`).
    pub const COMPOSER_WORD_GAP: f32 = 6.0;
    pub const COMPOSER_FOOT_PAD: (f32, f32) = (S8, 12.0);
    pub const COMPOSER_FOOT_GAP: (f32, f32) = (S4, S16);
    /// A key said in a chip (`.k`, `↵ send`): its height and side padding. The mockup draws it at
    /// 11 px; it is the meta size here, §16 having two.
    pub const KEY_HINT_HEIGHT: f32 = 18.0;
    pub const KEY_HINT_PAD_X: f32 = 5.0;
    /// The last column's cards shown before `27 more` (`oyez-board-calm`): it is quiet.
    pub const QUIET_COLUMN_SHOWN: usize = 8;
    /// Rows a list lays out beyond the visible ones, so a fast scroll never shows a gap.
    pub const LIST_OVERDRAW: f32 = 400.0;

    // Forms (`oyez-new-task`, `oyez-first-run`).
    /// A field: its label over its box, this far apart; the box this tall, padded this much.
    pub const FIELD_LABEL_GAP: f32 = S8;
    pub const FIELD_HEIGHT: f32 = 36.0;
    pub const FIELD_PAD_X: f32 = 12.0;
    /// Between what sits in a field's box (its text, a `choose…`, a `▾`).
    pub const FIELD_GAP: f32 = 12.0;
    /// A multi-line field's padding: vertical, horizontal.
    pub const TEXTAREA_PAD: (f32, f32) = (S8, 12.0);
    /// A multi-line field's line height (`line-height: 1.7`, at the meta size).
    pub const TEXTAREA_LINE_HEIGHT: f32 = 1.7;
    /// Rows a multi-line field shows (`rows="4"`).
    pub const TEXTAREA_ROWS: usize = 4;
    /// Buttons: as tall, padded across (solid, and text only); a shortcut this far after.
    pub const BUTTON_HEIGHT: f32 = 32.0;
    pub const BUTTON_PAD_X: f32 = S16;
    pub const TEXT_BUTTON_PAD_X: f32 = S4;
    pub const BUTTON_SHORTCUT_GAP: f32 = 12.0;
    /// How strongly a button's shortcut is drawn (`opacity: 0.7`).
    pub const BUTTON_SHORTCUT_STRENGTH: f32 = 0.7;
    /// A menu's item: padding vertical, horizontal (the mockups' `.mi`).
    pub const MENU_ITEM_PAD: (f32, f32) = (6.0, 10.0);
    /// The file reader (`oyez-file-reader`): its text's padding (vertical, horizontal), and the
    /// space between a line number and its line.
    pub const READER_PAD: (f32, f32) = (S16, S16);
    pub const READER_GUTTER_GAP: f32 = S16;
    /// Lines shown above the one the reader opens at, so you see what leads to it. A feel dial.
    pub const READER_CONTEXT_LINES: u32 = 6;
    /// Settings (`oyez-settings-agents`): its window, its tabs' column, its page's padding
    /// (vertical, horizontal) and the space between sections.
    pub const SETTINGS_SIZE: (f32, f32) = (960.0, 660.0);
    pub const SETTINGS_NAV_WIDTH: f32 = 180.0;
    pub const SETTINGS_PAD: (f32, f32) = (S24, 40.0);
    pub const SETTINGS_SECTION_GAP: f32 = S32;
    /// Settings › Boards (`oyez-settings-boards`): a setting's padding (vertical), its line's
    /// least height and the space between its title and its control, the space down to what it
    /// does, kept to a measure of 56 characters.
    pub const SETTING_PAD: f32 = S8;
    pub const SETTING_LINE: f32 = 28.0;
    pub const SETTING_LINE_GAP: f32 = S16;
    pub const SETTING_NOTE_GAP: f32 = 2.0;
    pub const SETTING_NOTE_MEASURE: f32 = 56.0 * super::text::ADVANCE * super::text::META;
    /// A switch: its track (width, height), its knob, and the knob's inset from the track's edge.
    pub const SWITCH: (f32, f32) = (28.0, S16);
    pub const SWITCH_KNOB: f32 = 12.0;
    pub const SWITCH_INSET: f32 = 2.0;
    /// Settings › Shortcuts (`oyez-settings-shortcuts`): its search field (height, padding,
    /// gap), the space between its groups (vertical, horizontal), a group's rows below its
    /// heading, a row's least height and padding, and a key's chip (height, padding, least width,
    /// the space between chips).
    pub const SHORTCUTS_FIELD_HEIGHT: f32 = 36.0;
    pub const SHORTCUTS_FIELD_PAD: (f32, f32) = (0.0, 12.0);
    pub const SHORTCUTS_FIELD_GAP: f32 = 12.0;
    pub const SHORTCUTS_GAP: (f32, f32) = (S24, 40.0);
    pub const SHORTCUT_ROWS_TOP: f32 = S4;
    pub const SHORTCUT_ROW_HEIGHT: f32 = S32;
    pub const SHORTCUT_ROW_PAD: f32 = S8;
    pub const KEY_CHIP_HEIGHT: f32 = 20.0;
    pub const KEY_CHIP_PAD_X: f32 = 6.0;
    pub const KEY_CHIP_MIN: f32 = 12.0;
    pub const KEY_CHIP_GAP: f32 = S4;
    /// An agent's row: its padding, the space between its lines, its four columns' shares
    /// (`span 3 / 4 / 3 / 2` of twelve) and the space between them.
    pub const AGENT_ROW_PAD: f32 = 12.0;
    pub const AGENT_ROW_GAP: f32 = 10.0;
    pub const AGENT_COLUMNS: [f32; 4] = [3.0, 4.0, 3.0, 2.0];
    pub const AGENT_COLUMN_GAP: f32 = S16;
    /// No agent found (`oyez-agents-none`): its title below the heading, the space above and
    /// below its sentence, a docs row's padding, the Look again line above its rows and between
    /// its parts, and another agent's line below its heading.
    pub const AGENTS_NONE_PAD_TOP: f32 = S16;
    pub const AGENTS_NONE_TEXT_GAP: (f32, f32) = (S4, S16);
    pub const AGENTS_NONE_ROW_PAD: f32 = S8;
    pub const AGENTS_NONE_ACTIONS_TOP: f32 = 20.0;
    pub const AGENTS_NONE_ACTIONS_GAP: f32 = S16;
    pub const AGENTS_NONE_OTHER_TOP: f32 = 12.0;
    /// A hook's event column (`28ch` at the meta size, so `tool_execution_start · bash` fits), and
    /// the space between its lines.
    pub const HOOK_EVENT_WIDTH: f32 = 28.0 * super::text::ADVANCE * super::text::META;
    pub const HOOK_LINE_GAP: f32 = S4;
    /// Above a connected row's hooks, once shown (`padding-top: 6px`).
    pub const HOOKS_SHOWN_PAD: f32 = 6.0;
    /// The title after the traffic lights in a bare title bar (`gap: 24px`).
    pub const BARE_TITLE_INSET: f32 = S8;
    /// A menu taller than this scrolls.
    pub const MENU_MAX_HEIGHT: f32 = 280.0;

    // Tabs in a pane (`oyez-tabs`).
    /// The strip, without its hairline: as tall as a one-tab pane's header without its own.
    pub const TAB_STRIP_HEIGHT: f32 = 34.0;
    /// A tab's padding across, and the space between its dot, label and close.
    pub const TAB_PAD_X: f32 = 14.0;
    pub const TAB_GAP: f32 = S8;
    /// The close button's icon, and the extra space before it (`margin-left: 2px`).
    pub const TAB_CLOSE_ICON: f32 = 10.0;
    pub const TAB_CLOSE_GAP: f32 = 2.0;
    /// What a click on a tab's close may hit: a square the icon sits in the middle of.
    pub const TAB_CLOSE_TARGET: f32 = 20.0;
    /// A tab dragged this near a pane's side, as a share of the pane, lands as a pane of its own
    /// there; nearer the middle, in the pane's strip. A feel dial (not in a mockup).
    pub const TAB_DROP_EDGE: f32 = 0.25;
    /// The field a tab's name is typed into (⌘R) in a strip (not in a mockup).
    pub const TAB_RENAME_WIDTH: f32 = 160.0;
    /// The most a pane's name takes, in its tab or its header, about 33 characters; the rest is
    /// cut with an ellipsis (David, 8 December 2026: a command as a tab's name ran across the pane).
    pub const TAB_LABEL_MOST: f32 = 240.0;
    /// A menu (a task's, a column's, the vaults'): its padding, corners, how far below what opened
    /// it, the space between an item and what it says at the right, its shadow (`0 16px 40px
    /// rgba(0,0,0,.45)`: offset down, blur, strength) and the margin around its rule.
    pub const MENU_PAD: f32 = S4;
    pub const MENU_RADIUS: f32 = 6.0;
    pub const MENU_BELOW: f32 = S4;
    pub const MENU_ITEM_GAP: f32 = S16;
    pub const MENU_SHADOW: (f32, f32, f32) = (S16, 40.0, 0.45);
    pub const MENU_RULE_MARGIN: f32 = S4;
    /// The task menu (`oyez-task-menu`) and its Move to submenu, 4 px beside it.
    pub const TASK_MENU_WIDTH: f32 = 230.0;
    pub const TASK_SUBMENU_WIDTH: f32 = 200.0;
    pub const SUBMENU_GAP: f32 = S4;

    // A sheet over the board (`oyez-new-task`).
    pub const SHEET_WIDTH: f32 = 600.0;
    pub const SHEET_TOP: f32 = 120.0;
    /// Kept from the window's edges when it is narrow.
    pub const SHEET_MARGIN: f32 = S16;
    pub const SHEET_RADIUS: f32 = S8;
    pub const SHEET_HEADER_HEIGHT: f32 = 40.0;
    pub const SHEET_HEADER_GAP: f32 = 12.0;
    /// The header's close cross: its icon, and its button pulled right so the glyph lines up with
    /// the sheet's padding (`margin-right: -8px`).
    pub const SHEET_CLOSE_ICON: f32 = 12.0;
    pub const SHEET_CLOSE_MARGIN: f32 = -8.0;
    pub const SHEET_PAD: f32 = S16;
    pub const SHEET_GAP: f32 = S16;
    /// The footer's padding: vertical, horizontal.
    pub const SHEET_FOOTER_PAD: (f32, f32) = (12.0, S16);
    /// The confirmation before a hook runs (`oyez-move-confirm`): its width and how far down;
    /// its header's padding (top, sides, bottom) and gap; its body's padding (vertical,
    /// horizontal), its label's gap to its hairline, a hook's row padding and the gap between its
    /// number (`2ch` wide) and its words; the most a command of several lines takes before it
    /// scrolls (`oyez-move-confirm-script`); its foot's padding; the box's size and corners,
    /// and its gap to its words.
    pub const HOOK_CONFIRM_WIDTH: f32 = 520.0;
    pub const HOOK_CONFIRM_TOP: f32 = 160.0;
    pub const HOOK_CONFIRM_HEAD_PAD: (f32, f32, f32) = (20.0, 20.0, S4);
    pub const HOOK_CONFIRM_HEAD_GAP: f32 = S4;
    pub const HOOK_CONFIRM_BODY_PAD: (f32, f32) = (S16, 20.0);
    pub const HOOK_CONFIRM_LABEL_PAD: f32 = S8;
    pub const HOOK_CONFIRM_ROW_PAD: f32 = S4;
    pub const HOOK_CONFIRM_NUMBER_GAP: f32 = S16;
    pub const HOOK_CONFIRM_NUMBER_WIDTH: f32 = 2.0 * super::text::ADVANCE * super::text::META;
    pub const HOOK_CONFIRM_COMMAND_MAX: f32 = 320.0;
    pub const HOOK_CONFIRM_FOOT_PAD: (f32, f32) = (12.0, 20.0);
    pub const HOOK_CONFIRM_BUTTON_GAP: f32 = S8;
    pub const CHECKBOX: f32 = 12.0;
    pub const CHECKBOX_RADIUS: f32 = 3.0;
    pub const CHECKBOX_GAP: f32 = S8;
    /// A hook's output (`oyez-check-failed`): its padding, as a terminal's, and its foot's.
    pub const CHECK_PAD: (f32, f32) = (S16, S16);
    pub const CHECK_FOOT_PAD: (f32, f32) = (12.0, S16);
    /// A dialog that asks first (`oyez-task-delete`): its width, how far down, its padding
    /// (vertical, horizontal), and its lines' padding and label column (`14ch` at the meta size).
    pub const DIALOG_WIDTH: f32 = 480.0;
    pub const DIALOG_TOP: f32 = 200.0;
    pub const DIALOG_PAD: (f32, f32) = (20.0, S24);
    pub const DIALOG_LINES_PAD: f32 = 12.0;
    pub const DIALOG_LABEL_WIDTH: f32 = 14.0 * super::text::ADVANCE * super::text::META;
    /// The sheet's shadow: offset down, blur, strength. Tighter than the mockups' `0 24px 64px
    /// rgba(0, 0, 0, 0.5)` (David, 7 December 2026): on the near-black ground a shadow spans only
    /// about five shades, and GPUI draws it without dithering, so 64 px of blur showed as rings.
    pub const SHEET_SHADOW: (f32, f32, f32) = (S8, S24, 0.5);

    // The vault switcher (`oyez-vault-menu`, `oyez-board`), at the top of the sidebar.
    /// Its button: padding, vertical and side; the gap between its name, chevron and dot.
    pub const SWITCHER_PAD: (f32, f32) = (6.0, S8);
    pub const SWITCHER_GAP: f32 = S8;
    pub const SWITCHER_CHEVRON: f32 = S8;
    /// Between it and the boards.
    pub const SWITCHER_BELOW: f32 = S8;
    /// Its menu: width; below the button.
    pub const VAULT_MENU_WIDTH: f32 = 300.0;
    pub const VAULT_MENU_BELOW: f32 = 2.0;
    /// A vault's own menu (right-click its row).
    pub const VAULT_ROW_MENU_WIDTH: f32 = 240.0;
    /// A board's menu (`docs/plans/board-menu.md`), as wide as a vault's.
    pub const BOARD_MENU_WIDTH: f32 = VAULT_ROW_MENU_WIDTH;
    /// A vault's row: the gap between its name and what is at its right; between its dots, its
    /// key and its check.
    pub const VAULT_ROW_GAP: f32 = 12.0;
    pub const VAULT_COUNT_GAP: f32 = 6.0;

    // Cloning a vault (`oyez-vault-add`): a sheet; its body's padding (vertical, side) and the
    // gap between its fields.
    pub const ADD_VAULT_WIDTH: f32 = 560.0;
    pub const ADD_VAULT_TOP: f32 = 140.0;
    pub const ADD_VAULT_PAD: (f32, f32) = (20.0, S16);
    pub const ADD_VAULT_GAP: f32 = 18.0;

    // Go to and commands (`oyez-go-to`, `oyez-commands`): a sheet's panel.
    pub const PALETTE_WIDTH: f32 = 560.0;
    /// From the window's top.
    pub const PALETTE_TOP: f32 = 120.0;
    /// The field: its height, its side padding, the gap after its `›`.
    pub const PALETTE_FIELD_HEIGHT: f32 = S48;
    pub const PALETTE_FIELD_PAD_X: f32 = S16;
    pub const PALETTE_FIELD_GAP: f32 = 12.0;
    /// Around the sections, and between them.
    pub const PALETTE_PAD: f32 = S8;
    /// A section's title (`recent`): its padding, vertical and side.
    pub const PALETTE_TITLE_PAD: (f32, f32) = (S4, 12.0);
    /// A row: its padding, vertical and side; the gap between its parts; its corners.
    pub const PALETTE_ROW_PAD: (f32, f32) = (S8, 12.0);
    pub const PALETTE_ROW_GAP: f32 = 12.0;
    pub const PALETTE_ROW_RADIUS: f32 = S4;
    /// The rule between sections, inset from the panel's sides.
    pub const PALETTE_RULE_INSET: f32 = S4;
    // Search (`oyez-search`): the palette's panel, wider, each row with the lines found in it.
    pub const SEARCH_WIDTH: f32 = 720.0;
    /// Between rows, and between a row's name and its lines.
    pub const SEARCH_ROW_SPACING: f32 = S4;
    /// A line's inset, past the row's dot, and its label's column (`spec :8`: 10ch of 12px mono), at
    /// least: a longer section's name takes more.
    pub const SEARCH_LINE_INSET: f32 = 18.0;
    pub const SEARCH_LABEL_WIDTH: f32 = 72.0;
    /// The footer: its padding, vertical and side, and the gap between its two sides.
    pub const SEARCH_FOOTER_PAD: (f32, f32) = (10.0, 20.0);
    pub const SEARCH_FOOTER_GAP: f32 = S16;

    // First run (`oyez-first-run`).
    /// The page's padding: top, sides, bottom; its widest; between its parts.
    pub const FIRST_RUN_PAD: (f32, f32, f32) = (120.0, 96.0, S48);
    pub const FIRST_RUN_MAX_WIDTH: f32 = 760.0;
    pub const FIRST_RUN_GAP: f32 = S48;
    /// The intro's widest (`max-width: 60ch`: sixty cells of the meta size).
    pub const FIRST_RUN_INTRO_WIDTH: f32 = 60.0 * super::text::ADVANCE * super::text::META;
    /// Between a section's button and what is said beside it.
    pub const FIRST_RUN_BUTTON_GAP: f32 = S16;
    /// Within a section; the space above its button.
    pub const SECTION_GAP: f32 = 12.0;
    pub const SECTION_BUTTON_TOP: f32 = S8;
}

/// The terminal pane (§16 Terminal, `mockups/oyez-space.html`).
pub mod terminal {
    use std::time::Duration;

    use oyez_terminal::screen::Palette;

    use super::colour::{GROUND_HEX, TEXT_HEX, TEXT_SECONDARY_HEX};

    pub const TEXT_SIZE: f32 = super::text::META;
    /// The mockup's terminal line height.
    pub const LINE_HEIGHT: f32 = 1.7;
    /// 12 px at the mockup's 1.7 line height, rounded so every row sits on whole pixels.
    pub const ROW_HEIGHT: f32 = 20.0;
    /// A light line's thickness where a pane draws a character itself (a box's `│`, powerline's
    /// thin arrow); heavy is twice it (`docs/plans/cell-glyphs.md`, not in a mockup).
    pub const BOX_LINE: f32 = 1.0;
    /// How far ⌃⌘= and ⌃⌘- take the text, 1 px a press (not in a mockup).
    pub const TEXT_SIZE_RANGE: (f32, f32) = (8.0, 32.0);

    /// A row for a text size: the line height, on whole pixels.
    pub fn row_height(text_size: f32) -> f32 {
        (text_size * LINE_HEIGHT).round()
    }

    /// The block cursor for a text size, in the mockup's proportion (14 px for 12 px text).
    pub fn cursor_height(text_size: f32) -> f32 {
        (text_size * CURSOR_HEIGHT / TEXT_SIZE).round()
    }
    pub const PADDING: f32 = super::space::S16;
    /// The cursor is the mockup's 14 px block, centred in its row; a beam or underline cursor is
    /// this thick (not in a mockup).
    pub const CURSOR_HEIGHT: f32 = 14.0;
    pub const CURSOR_BAR: f32 = 2.0;
    /// Selected text's wash (§16: neutral, so blue keeps its meaning).
    pub const SELECTION: gpui::Rgba = super::colour::BORDER;
    /// What find found, but the place shown (the selection): a quieter wash (`oyez-find`).
    pub const FOUND: gpui::Rgba = super::colour::HOVER;
    /// One blink of the cursor: shown for half, hidden for half.
    pub const BLINK: Duration = Duration::from_millis(1100);
    /// Lines kept above the screen.
    pub const SCROLLBACK: usize = 10_000;

    /// Programs' 16 colours: muted for the ground, legible on it, and clear of lime, blue and coral,
    /// so output never borrows the meaning of an agent working, your move, or a failure.
    pub const PALETTE: Palette = Palette {
        ansi: [
            // black, red, green, yellow, blue, magenta, cyan, white
            0x2A2B32, 0xC4615B, 0x93B87A, 0xCFAE63, 0x6A82B5, 0xAE88BA, 0x74AEAE, 0xB8BAC2,
            // and their bright variants
            0x5C5F6B, 0xCF9A93, 0xACCB95, 0xE0C584, 0x8A9BBA, 0xC4A2CE, 0x93C4C4, 0xE6E6EA,
        ],
        foreground: TEXT_HEX,
        background: GROUND_HEX,
        dim_foreground: TEXT_SECONDARY_HEX,
    };
}

/// Motion. Feel dials: change one per round, by name.
pub mod motion {
    use std::time::Duration;

    /// How long the pointer rests on a control before its shortcut hint shows (`hints`; David: 1 s,
    /// the drawing's 3 then 2 were slow). A feel dial.
    pub const HINT_REST: Duration = Duration::from_secs(1);
    /// After a hint, how long the pointer can be off controls with the next one showing its at once.
    pub const HINT_WARM: Duration = Duration::from_secs(1);

    /// How long the `+` menu stays once the pointer has left it and its button: long enough to
    /// cross the gap between them. A feel dial.
    pub const NEW_MENU_GRACE: Duration = Duration::from_millis(250);
    /// How long a pane says `copied` once a selection let go of is copied. A feel dial.
    pub const COPIED_SAID: Duration = Duration::from_millis(1500);
    /// With find open, how often output finds again at most: a flood is searched a few times a
    /// second, not once per batch, and the pane's reader is not kept waiting for its grid.
    pub const REFIND: Duration = Duration::from_millis(150);

    /// How often a run's header draws its time again while it runs (whole seconds).
    pub const RUN_TICK: Duration = Duration::from_secs(1);

    /// One breath of a working agent's dot (`thinking` in §7).
    pub const BREATH: Duration = Duration::from_millis(2400);
    /// The dot's opacity at the bottom of a breath.
    pub const BREATH_FLOOR: f32 = 0.3;
    /// A breath is slow: this many frames a second are enough, and spare the battery.
    pub const BREATH_FPS: f32 = 30.0;
    /// How long a pane's new size must hold before its program is told: a drag sends one resize.
    pub const RESIZE_SETTLE: Duration = Duration::from_millis(100);
    /// How long a space's layout holds still before it is saved: a drag or a run of key presses
    /// costs one write.
    pub const SAVE_SETTLE: Duration = Duration::from_millis(500);
    /// How long a task's file stays gone before its task is: a file moved to another board in
    /// Finder is a removal then a write, perhaps reported apart. Its space, agents included,
    /// goes with it, so this errs long.
    pub const REMOVED_SETTLE: Duration = Duration::from_millis(2000);
    /// How often a board says its rows' ages again (`2m ago`).
    pub const AGES: Duration = Duration::from_secs(60);
}

/// gpui-base's theme, filled from these tokens so its components (input, scrollbars, popovers) draw
/// in oyez's colours, type and radius rather than their own defaults.
pub fn base_theme() -> gpui_base::Theme {
    use gpui::{Hsla, px};
    use gpui_base::{ColorTokens, TextStyleToken, Theme, ThemeAppearance};

    let mut theme = Theme::default();
    theme.appearance = ThemeAppearance::Dark;

    let hsla = Hsla::from;
    let mut c = ColorTokens::dark();
    c.background = hsla(colour::GROUND);
    c.surface = hsla(colour::GROUND);
    c.foreground = hsla(colour::TEXT);
    c.surface_foreground = hsla(colour::TEXT);
    c.muted = hsla(colour::HOVER);
    c.muted_foreground = hsla(colour::TEXT_SECONDARY);
    c.accent = hsla(colour::HOVER);
    c.accent_foreground = hsla(colour::TEXT);
    c.secondary = hsla(colour::SELECTED);
    c.secondary_foreground = hsla(colour::TEXT);
    // Blue is where you can act: the primary control, the focus ring.
    c.primary = hsla(colour::YOU);
    c.primary_foreground = hsla(colour::GROUND);
    c.ring = hsla(colour::YOU);
    c.destructive = hsla(colour::FAILED);
    c.destructive_foreground = hsla(colour::GROUND);
    c.border = hsla(colour::HAIRLINE);
    c.input = hsla(colour::BORDER);
    // No mockup draws a text selection yet: a neutral wash keeps blue for what you can act on.
    c.selection = hsla(colour::BORDER);
    theme.tokens.colors = c;

    let style = |size: f32| {
        let mut style = TextStyleToken::default();
        style.size = px(size);
        style.line_height = px(size * text::LINE_HEIGHT);
        style.weight = text::REGULAR;
        style
    };
    let t = &mut theme.tokens.typography;
    t.sans = text::FAMILY.into();
    t.mono = text::FAMILY.into();
    t.xs = style(text::META);
    t.mono_md = style(text::META);
    for size in [&mut t.sm, &mut t.md, &mut t.lg, &mut t.xl] {
        *size = style(text::BODY);
    }

    let r = &mut theme.tokens.radius;
    for radius in [&mut r.sm, &mut r.md, &mut r.lg, &mut r.xl] {
        *radius = px(layout::RADIUS);
    }
    theme
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Golden values: a change here is a change to the visual system, so it changes §16 first.
    #[test]
    fn colours_match_the_spec() {
        use colour::*;
        let golden = [
            (GROUND, 0x0E0F13),
            (HAIRLINE, 0x1D1E24),
            (TEXT, 0xE6E6EA),
            (TEXT_SECONDARY, 0x8B8D98),
            (AGENT, 0xC9FF3B),
            (YOU, 0x7C9CFF),
            (YOU_HOVER, 0xA3B8FF),
            (FAILED, 0xFF7A6B),
            (AUTOMATION, 0xAE88BA),
            (IDLE_RING, 0x5C5F6B),
            (QUIET, 0x4A4C55),
            (BORDER, 0x2A2B32),
            (HOVER, 0x1A1B21),
            (SELECTED, 0x16171C),
            (DIFF_ADDED, 0x131C16),
            (DIFF_REMOVED, 0x1E1517),
            (DIFF_REMOVED_TEXT, 0xA9ABB4),
            (DIFF_HUNK, 0x111217),
            (SYNTAX_VALUE, 0xB8BAC2),
            (SYNTAX_LITERAL, 0x74AEAE),
        ];
        for (token, value) in golden {
            assert_eq!(token.a, 1.0);
            assert_eq!(hex_string(token), format!("#{value:06X}"));
        }
    }

    #[test]
    fn gpui_base_draws_with_our_tokens() {
        use gpui::{Hsla, px};
        let theme = base_theme();
        assert_eq!(theme.appearance, gpui_base::ThemeAppearance::Dark);
        let c = theme.tokens.colors;
        let hsla = |rgba: Rgba| Hsla::from(rgba);
        assert_eq!(
            (c.background, c.surface, c.foreground),
            (hsla(colour::GROUND), hsla(colour::GROUND), hsla(colour::TEXT))
        );
        assert_eq!((c.muted, c.muted_foreground), (hsla(colour::HOVER), hsla(colour::TEXT_SECONDARY)));
        assert_eq!((c.accent, c.accent_foreground), (hsla(colour::HOVER), hsla(colour::TEXT)));
        assert_eq!((c.primary, c.ring, c.destructive), (hsla(colour::YOU), hsla(colour::YOU), hsla(colour::FAILED)));
        assert_eq!((c.border, c.input), (hsla(colour::HAIRLINE), hsla(colour::BORDER)));
        let t = &theme.tokens.typography;
        assert_eq!((t.sans.as_ref(), t.mono.as_ref()), (text::FAMILY, text::FAMILY));
        assert_eq!(
            (t.xs.size, t.xs.line_height, t.sm.size, t.md.size, t.xl.size),
            (px(12.), px(18.), px(14.), px(14.), px(14.))
        );
        assert_eq!((theme.tokens.radius.sm, theme.tokens.radius.md, theme.tokens.radius.lg), (px(4.), px(4.), px(4.)));
    }

    #[test]
    fn the_terminal_matches_the_space_mockup() {
        use std::time::Duration;
        assert_eq!((terminal::TEXT_SIZE, terminal::ROW_HEIGHT, terminal::PADDING), (12.0, 20.0, 16.0));
        assert_eq!((terminal::BLINK, terminal::SCROLLBACK), (Duration::from_millis(1100), 10_000));
        assert_eq!((terminal::CURSOR_HEIGHT, terminal::CURSOR_BAR), (14.0, 2.0));
    }

    #[test]
    fn terminal_rows_stay_on_whole_pixels_at_every_size() {
        assert_eq!(terminal::row_height(terminal::TEXT_SIZE), terminal::ROW_HEIGHT);
        assert_eq!([11.0, 13.0, 16.0].map(terminal::row_height), [19.0, 22.0, 27.0]);
        assert_eq!(terminal::cursor_height(terminal::TEXT_SIZE), terminal::CURSOR_HEIGHT);
        assert_eq!(terminal::cursor_height(18.0), 21.0);
        assert_eq!(
            terminal::PALETTE.ansi,
            [
                0x2A2B32, 0xC4615B, 0x93B87A, 0xCFAE63, 0x6A82B5, 0xAE88BA, 0x74AEAE, 0xB8BAC2, //
                0x5C5F6B, 0xCF9A93, 0xACCB95, 0xE0C584, 0x8A9BBA, 0xC4A2CE, 0x93C4C4, 0xE6E6EA,
            ]
        );
    }

    /// WCAG relative luminance of `0xRRGGBB`.
    fn luminance(rgb: u32) -> f64 {
        let linear = |shift: u32| {
            let c = f64::from((rgb >> shift) & 0xff) / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
    }

    #[test]
    fn every_terminal_text_colour_is_legible_on_the_ground() {
        let ground = luminance(colour::GROUND_HEX);
        for (i, rgb) in terminal::PALETTE.ansi.into_iter().enumerate() {
            if i == 0 || i == 8 {
                continue; // black and bright black are meant to be dark
            }
            let ratio = (luminance(rgb) + 0.05) / (ground + 0.05);
            assert!(ratio >= 4.5, "colour {i} #{rgb:06X}: contrast {ratio:.2} under 4.5");
        }
    }

    #[test]
    fn no_terminal_colour_borrows_lime_blue_or_coral() {
        let distance = |a: u32, b: Rgba| {
            let b = u32::from_str_radix(&hex_string(b)[1..], 16).unwrap();
            let channel = |shift: u32| f64::from((a >> shift) & 0xff) - f64::from((b >> shift) & 0xff);
            (channel(16).powi(2) + channel(8).powi(2) + channel(0).powi(2)).sqrt()
        };
        for (i, rgb) in terminal::PALETTE.ansi.into_iter().enumerate() {
            for semantic in [colour::AGENT, colour::YOU, colour::FAILED] {
                let d = distance(rgb, semantic);
                assert!(d >= 65.0, "colour {i} #{rgb:06X} is {d:.0} from {}", hex_string(semantic));
            }
        }
    }

    #[test]
    fn hex_strings_read_like_the_spec() {
        assert_eq!(hex_string(colour::GROUND), "#0E0F13");
        assert_eq!(hex_string(colour::AGENT), "#C9FF3B");
    }

    #[test]
    fn the_smallest_window_still_holds_the_chrome() {
        use layout::*;
        assert_eq!(WINDOW_MIN_SIZE, (640.0, 400.0));
        let one_column = 220.0; // the board's narrowest column, `minmax(220px, 1fr)`
        assert!(WINDOW_MIN_SIZE.0 >= SIDEBAR_WIDTH + MAIN_PAD.1 * 2.0 + one_column);
    }

    #[test]
    fn type_matches_the_spec() {
        use gpui::FontWeight;
        assert_eq!((text::BODY, text::META), (14.0, 12.0));
        assert_eq!((text::REGULAR, text::SEMIBOLD), (FontWeight::NORMAL, FontWeight::SEMIBOLD));
        assert_eq!(text::LINE_HEIGHT, 1.5);
        assert_eq!((text::PREVIEW_TITLE, text::PREVIEW_TITLE_LINE_HEIGHT), (20.0, 1.3), "the one exception");
    }

    #[test]
    fn spacing_is_the_scale() {
        use space::*;
        assert_eq!([S4, S8, S16, S24, S32, S48], [4.0, 8.0, 16.0, 24.0, 32.0, 48.0]);
    }

    #[test]
    fn chrome_matches_the_board_mockup() {
        use layout::*;
        assert_eq!(WINDOW_SIZE, (1440.0, 900.0));
        assert_eq!(
            (TITLE_BAR_HEIGHT, TITLE_BAR_PAD_LEFT, TITLE_BAR_PAD_RIGHT, TITLE_BAR_GAP),
            (40.0, 20.0, 12.0, 16.0)
        );
        assert_eq!((TRAFFIC_LIGHT, TRAFFIC_LIGHTS_WIDTH, AFTER_TRAFFIC_LIGHTS), (12.0, 52.0, 4.0));
        assert_eq!((ICON_BUTTON, ICON, ICON_GAP), (28.0, 16.0, 4.0));
        assert_eq!((BREADCRUMB_INSET, BREADCRUMB_GAP), (4.0, 12.0));
        assert_eq!((SIDEBAR_WIDTH, SIDEBAR_PAD, SIDEBAR_FOOTER_PAD), (200.0, (12.0, 16.0, 20.0), (3.0, 16.0)));
        assert_eq!((MAIN_PAD, STATUS_BAR_PAD, STATUS_BAR_GAP), ((24.0, 48.0, 48.0), (8.0, 48.0), 16.0));
        assert_eq!((HAIRLINE, RADIUS, DOT), (1.0, 4.0, 6.0));
    }

    #[test]
    fn the_sidebar_and_status_bar_bottoms_line_up() {
        // The sidebar's bottom row (an icon button) and the status bar (one line of meta text) meet
        // the same hairline in the mockup: both are 34 px tall.
        use layout::*;
        let sidebar_footer = SIDEBAR_FOOTER_PAD.0 * 2.0 + ICON_BUTTON;
        let status_bar = STATUS_BAR_PAD.0 * 2.0 + text::META * text::LINE_HEIGHT;
        assert_eq!((sidebar_footer, status_bar), (34.0, 34.0));
    }

    #[test]
    fn tabs_match_their_mockup() {
        use layout::*;
        assert_eq!((hex_string(colour::STRIP), hex_string(colour::TAB_HOVER)), ("#0B0C0F".into(), "#121318".into()));
        assert_eq!((TAB_STRIP_HEIGHT, TAB_PAD_X, TAB_GAP), (34.0, 14.0, 8.0));
        assert_eq!((TAB_CLOSE_ICON, TAB_CLOSE_GAP, TAB_CLOSE_TARGET), (10.0, 2.0, 20.0));
        // Two tabs or one, the pane's top is as tall: the strip is the one-tab header's height.
        assert_eq!(TAB_STRIP_HEIGHT, PANE_HEADER_PAD.0 * 2.0 + text::META * text::LINE_HEIGHT);
        assert_eq!((MENU_PAD, MENU_RADIUS, MENU_BELOW, MENU_ITEM_GAP), (4.0, 6.0, 4.0, 16.0));
        assert_eq!((MENU_SHADOW, MENU_RULE_MARGIN), ((16.0, 40.0, 0.45), 4.0));
    }

    #[test]
    fn the_sheet_s_cross_lines_up_with_its_padding() {
        use layout::*;
        assert_eq!((SHEET_CLOSE_ICON, SHEET_CLOSE_MARGIN), (12.0, -8.0));
        assert_eq!(ICON_BUTTON - SHEET_CLOSE_ICON, -2.0 * SHEET_CLOSE_MARGIN);
    }

    /// `mockups/tokens.css` is this module as CSS, each token under its name (`--text-secondary`
    /// is `colour::TEXT_SECONDARY`): what a mockup draws with is what a view is built with.
    #[test]
    fn the_mockups_tokens_are_the_theme_s() {
        use colour::*;
        let css_colour = |c: Rgba| {
            let byte = |v: f32| (v * 255.0).round() as u8;
            if c.a == 1.0 {
                hex_string(c).to_lowercase()
            } else {
                format!("rgba({}, {}, {}, {})", byte(c.r), byte(c.g), byte(c.b), c.a)
            }
        };
        let colours = [
            ("GROUND", GROUND),
            ("HAIRLINE", HAIRLINE),
            ("TEXT", TEXT),
            ("TEXT_SECONDARY", TEXT_SECONDARY),
            ("AGENT", AGENT),
            ("YOU", YOU),
            ("YOU_HOVER", YOU_HOVER),
            ("FAILED", FAILED),
            ("AUTOMATION", AUTOMATION),
            ("IDLE_RING", IDLE_RING),
            ("QUIET", QUIET),
            ("BORDER", BORDER),
            ("HOVER", HOVER),
            ("CODE", CODE),
            ("SYNTAX_VALUE", SYNTAX_VALUE),
            ("SYNTAX_LITERAL", SYNTAX_LITERAL),
            ("SELECTED", SELECTED),
            ("SHEET", SHEET),
            ("DIFF_ADDED", DIFF_ADDED),
            ("DIFF_REMOVED", DIFF_REMOVED),
            ("DIFF_REMOVED_TEXT", DIFF_REMOVED_TEXT),
            ("DIFF_HUNK", DIFF_HUNK),
            ("STRIP", STRIP),
            ("TAB_HOVER", TAB_HOVER),
            ("BACKDROP", BACKDROP),
            ("ON_YOU", ON_YOU),
        ];
        // Every colour of the module, so a new one cannot be left out of the CSS.
        let source = include_str!("theme.rs");
        let module = &source[source.find("pub mod colour {").unwrap()..source.find("pub mod text {").unwrap()];
        let declared: Vec<&str> = module
            .lines()
            .filter_map(|line| line.trim().strip_prefix("pub const ")?.strip_suffix(";")?.split_once(": Rgba ="))
            .map(|(name, _)| name)
            .collect();
        assert_eq!(declared, colours.map(|(name, _)| name), "a colour of the module, missing from this test");

        let px = |v: f32| format!("{v}px");
        let mut expected: Vec<(String, String)> = colours
            .iter()
            .map(|(name, c)| (format!("--{}", name.to_lowercase().replace('_', "-")), css_colour(*c)))
            .collect();
        expected.extend(
            [
                ("--family", format!("\"{}\"", text::FAMILY)),
                ("--body", px(text::BODY)),
                ("--meta", px(text::META)),
                ("--regular", text::REGULAR.0.to_string()),
                ("--semibold", text::SEMIBOLD.0.to_string()),
                ("--line-height", text::LINE_HEIGHT.to_string()),
                ("--preview-title", px(text::PREVIEW_TITLE)),
                ("--preview-title-line-height", text::PREVIEW_TITLE_LINE_HEIGHT.to_string()),
                ("--s4", px(space::S4)),
                ("--s8", px(space::S8)),
                ("--s16", px(space::S16)),
                ("--s24", px(space::S24)),
                ("--s32", px(space::S32)),
                ("--s48", px(space::S48)),
                ("--radius", px(layout::RADIUS)),
                ("--dot", px(layout::DOT)),
                ("--breath", format!("{}s", motion::BREATH.as_secs_f32())),
                ("--breath-floor", motion::BREATH_FLOOR.to_string()),
            ]
            .map(|(name, value)| (name.to_string(), value)),
        );

        let tokens = include_str!("../../../mockups/tokens.css");
        let root = &tokens[tokens.find(":root {").expect("tokens under :root")..];
        let root = &root[..root.find('}').unwrap()];
        let found: Vec<(String, String)> = root
            .lines()
            .filter_map(|line| line.trim().strip_suffix(';')?.split_once(':'))
            .filter(|(name, _)| name.starts_with("--"))
            .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
            .collect();
        for (name, value) in &expected {
            let css = found.iter().find(|(css, _)| css == name).map(|(_, value)| value.as_str());
            assert_eq!(css, Some(value.as_str()), "{name} in mockups/tokens.css");
        }
        for (name, _) in &found {
            assert!(expected.iter().any(|(token, _)| token == name), "{name} in mockups/tokens.css is no token here");
        }
    }

    #[test]
    fn motion_matches_the_task_states_mockup() {
        use std::time::Duration;
        assert_eq!(motion::BREATH, Duration::from_millis(2400));
        assert_eq!((motion::BREATH_FLOOR, motion::BREATH_FPS), (0.3, 30.0));
    }
}
