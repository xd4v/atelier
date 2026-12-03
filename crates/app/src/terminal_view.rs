//! One terminal pane: a `Session` from `atelier-terminal`, drawn as a grid by our own element
//! (decisions.md §13; Zed's terminal view is GPL and only a reference).
//!
//! Output wakes the view through the session's coalescing `Wakeup`, so a flood of output asks for at
//! most one repaint per frame. Each frame takes only the rows that changed, re-shapes just those,
//! and keeps the rest from before.

use std::ops::Range;
use std::time::Instant;

use atelier_terminal::keys::{self, Key, Modes, Mods};
use atelier_terminal::screen::{Cursor, CursorShape, Frame, Run};
use atelier_terminal::session::{Options, Session};
use atelier_terminal::size::{self, GridSize};
use gpui::{
    App, Bounds, Context, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable,
    Font, FontStyle, GlobalElementId, Hsla, InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent,
    Keystroke, LayoutId, MouseButton, ParentElement, Pixels, Render, ShapedLine, SharedString, StrikethroughStyle,
    Style, Styled, Subscription, Task, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, div, fill, font,
    outline, point, px, relative, size as gpui_size,
};

use crate::theme::{colour, hex, layout, terminal, text};

/// A terminal pane: its session (or why it could not start), and what was last drawn.
pub struct TerminalView {
    session: Result<Session, String>,
    focus: FocusHandle,
    /// One entry per line on screen: its runs, and their shaped text once shaped.
    rows: Vec<Row>,
    cursor: Option<Cursor>,
    modes: Modes,
    /// A cell's width, measured from the font once a window can measure it.
    cell_width: Option<f32>,
    /// Whether the cursor blinks now (see `blinks`), and whether it is in its shown half.
    blinking: bool,
    blink_shown: bool,
    exit_code: Option<i32>,
    /// Where the cursor was last drawn, for the input method's candidate window.
    cursor_bounds: Option<Bounds<Pixels>>,
    log_frames: bool,
    _wakeups: Option<Task<()>>,
    _blink: Task<()>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Default)]
struct Row {
    runs: Vec<Run>,
    /// Each run shaped, with its x offset in the row; `None` until shaped.
    shaped: Option<Vec<(Pixels, ShapedLine)>>,
}

impl TerminalView {
    /// A pane running `program`, or your login shell when `None`.
    pub fn new(program: Option<(String, Vec<String>)>, window: &mut Window, cx: &mut Context<Self>) -> TerminalView {
        let session = Session::spawn(Options {
            program,
            working_directory: None,
            env: Default::default(),
            size: GridSize { columns: 80, lines: 24 },
            cell_width: 7,
            cell_height: terminal::ROW_HEIGHT as u16,
            scrollback: terminal::SCROLLBACK,
            palette: terminal::PALETTE,
        })
        .map_err(|e| format!("could not start your shell: {e}"));

        let wakeups = session.as_ref().ok().map(|session| {
            let wakeup = session.wakeup();
            cx.spawn(async move |this, cx| {
                while wakeup.wait().await {
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
                // Closed: the program exited.
                let _ = this.update(cx, |view, cx| {
                    view.exit_code = view.session.as_ref().ok().and_then(Session::exit_code);
                    view.blinking = false;
                    cx.notify();
                });
            })
        });
        let blink = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(terminal::BLINK / 2).await;
                let ticked = this.update(cx, |view, cx| {
                    // A cursor that does not blink costs no repaint.
                    if view.blinking {
                        view.blink_shown = !view.blink_shown;
                        cx.notify();
                    }
                });
                if ticked.is_err() {
                    return;
                }
            }
        });

        let focus = cx.focus_handle();
        let subscriptions = vec![
            cx.on_focus(&focus, window, Self::refresh_blink),
            cx.on_blur(&focus, window, Self::refresh_blink),
            cx.observe_window_activation(window, Self::refresh_blink),
        ];

        TerminalView {
            session,
            focus,
            rows: Vec::new(),
            cursor: None,
            modes: Modes::default(),
            cell_width: None,
            blinking: false,
            blink_shown: true,
            exit_code: None,
            cursor_bounds: None,
            log_frames: std::env::var_os("ATELIER_FRAME_LOG").is_some(),
            _wakeups: wakeups,
            _blink: blink,
            _subscriptions: subscriptions,
        }
    }

    /// Decides again whether the cursor blinks, after focus or the window's activation changed.
    fn refresh_blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let running = self.session.is_ok() && self.exit_code.is_none();
        self.blinking = blinks(self.focus.is_focused(window), window.is_window_active(), cx.reduce_motion(), running);
        // At rest, the cursor shows.
        self.blink_shown |= !self.blinking;
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((key, mods)) = terminal_key(&event.keystroke) else { return };
        let Some(bytes) = keys::encode(key, mods, self.modes) else { return };
        self.send(bytes);
        cx.stop_propagation();
    }

    /// Sends input to the program and shows the cursor, as typing should.
    fn send(&mut self, bytes: Vec<u8>) {
        if let Ok(session) = &self.session {
            session.write(bytes);
        }
        self.blink_shown = true;
    }

    /// Takes in what changed since the last frame.
    fn apply(&mut self, frame: Frame) {
        if frame.full || self.rows.len() != frame.lines {
            self.rows.clear();
            self.rows.resize_with(frame.lines, Row::default);
        }
        for (line, runs) in frame.rows {
            if let Some(row) = self.rows.get_mut(line) {
                *row = Row { runs, shaped: None };
            }
        }
        self.cursor = frame.cursor;
        self.modes = frame.modes;
    }

    fn cell_width(&mut self, window: &mut Window) -> f32 {
        *self.cell_width.get_or_insert_with(|| {
            let font_id = window.text_system().resolve_font(&font(text::FAMILY));
            let size = px(terminal::TEXT_SIZE);
            window
                .text_system()
                .advance(font_id, size, 'm')
                .map_or(terminal::TEXT_SIZE * 0.6, |advance| f32::from(advance.width))
        })
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(terminal::PADDING))
            .bg(colour::GROUND)
            .track_focus(&self.focus)
            .key_context("Terminal")
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(|view, _, window, cx| window.focus(&view.focus, cx)));
        match &self.session {
            Err(why) => pane.child(div().text_color(colour::FAILED).text_size(px(text::META)).child(why.clone())),
            Ok(_) => pane.child(Grid { view: cx.entity() }).children(self.exit_code.map(|code| {
                div()
                    .flex_none()
                    .text_size(px(text::META))
                    .line_height(relative(text::LINE_HEIGHT))
                    .text_color(colour::TEXT_SECONDARY)
                    .child(format!("exited · {code}"))
            })),
        }
    }
}

/// The grid itself: sized by its parent, it fits the terminal to its bounds and paints the rows.
struct Grid {
    view: Entity<TerminalView>,
}

impl Element for Grid {
    type RequestLayoutState = ();
    type PrepaintState = Option<Instant>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_grow = 1.;
        style.min_size.height = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Instant> {
        let started = Instant::now();
        self.view.update(cx, |view, _| {
            let cell_width = view.cell_width(window);
            let grid = size::fit(
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
                cell_width,
                terminal::ROW_HEIGHT,
            );
            let Ok(session) = &mut view.session else { return };
            session.resize(grid);
            let frame = session.frame();
            view.apply(frame);
            for row in &mut view.rows {
                if row.shaped.is_none() {
                    row.shaped = Some(row.runs.iter().map(|run| shape(run, cell_width, window)).collect());
                }
            }
        });
        self.view.read(cx).log_frames.then_some(started)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint_started: &mut Option<Instant>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let painting = Instant::now();
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);

        // Painting text needs the app mutably, so the rows leave the view while they are painted,
        // and go back after: no copy.
        let (rows, cursor, cell_width, blink_shown, exit_code) = self.view.update(cx, |view, _| {
            let cell_width = view.cell_width.unwrap_or(terminal::TEXT_SIZE * 0.6);
            (std::mem::take(&mut view.rows), view.cursor, cell_width, view.blink_shown, view.exit_code)
        });
        let row_height = px(terminal::ROW_HEIGHT);
        let cell = |line: usize, column: usize, columns: usize| {
            Bounds::new(
                point(bounds.origin.x + px(cell_width * column as f32), bounds.origin.y + row_height * line as f32),
                gpui_size(px(cell_width * columns as f32), row_height),
            )
        };

        for (line, row) in rows.iter().enumerate() {
            for run in &row.runs {
                if let Some(background) = run.background {
                    window.paint_quad(fill(cell(line, run.column, run.columns), colour_of(background)));
                }
            }
        }
        for (line, row) in rows.iter().enumerate() {
            for (x, shaped) in row.shaped.iter().flatten() {
                let origin = point(bounds.origin.x + *x, bounds.origin.y + row_height * line as f32);
                // A glyph the font cannot draw leaves its cell empty; nothing to report per frame.
                let _ = shaped.paint(origin, row_height, TextAlign::Left, None, window, cx);
            }
        }

        let focused = focus.is_focused(window);
        let blinking_off = !blink_shown;
        let mut cursor_bounds = None;
        if let Some(cursor) = cursor.filter(|_| exit_code.is_none() && !blinking_off) {
            let wide = rows.get(cursor.line).is_some_and(|row| {
                row.runs.iter().any(|run| run.wide && (run.column..run.column + run.columns).contains(&cursor.column))
            });
            let cell = cell(cursor.line, cursor.column, if wide { 2 } else { 1 });
            let block_top = cell.origin.y + (row_height - px(terminal::CURSOR_HEIGHT)) / 2.;
            let block =
                Bounds::new(point(cell.origin.x, block_top), gpui_size(cell.size.width, px(terminal::CURSOR_HEIGHT)));
            let cursor_colour = Hsla::from(colour::YOU);
            match (cursor.shape, focused) {
                (CursorShape::Block, true) => window.paint_quad(fill(block, cursor_colour)),
                (CursorShape::Beam, true) => window.paint_quad(fill(
                    Bounds::new(block.origin, gpui_size(px(terminal::CURSOR_BAR), block.size.height)),
                    cursor_colour,
                )),
                (CursorShape::Underline, true) => window.paint_quad(fill(
                    Bounds::new(
                        point(block.origin.x, block.bottom() - px(terminal::CURSOR_BAR)),
                        gpui_size(block.size.width, px(terminal::CURSOR_BAR)),
                    ),
                    cursor_colour,
                )),
                // Unfocused, or a program asked for it: a hollow block.
                _ => window.paint_quad(outline(block, cursor_colour, gpui::BorderStyle::Solid)),
            }
            cursor_bounds = Some(cell);
        }

        if let Some(started) = prepaint_started {
            let prepare = painting.duration_since(*started);
            eprintln!("atelier: frame prepare {prepare:?}, paint {:?}", painting.elapsed());
        }
        self.view.update(cx, |view, _| {
            view.rows = rows;
            view.cursor_bounds = cursor_bounds;
        });
    }
}

/// One run as shaped text, every glyph pinned to its cells.
fn shape(run: &Run, cell_width: f32, window: &mut Window) -> (Pixels, ShapedLine) {
    let foreground = colour_of(run.foreground);
    let line = |thickness: f32| (px(thickness), Some(foreground));
    let text_run = TextRun {
        len: run.text.len(),
        font: Font {
            weight: if run.bold { text::SEMIBOLD } else { text::REGULAR },
            style: if run.italic { FontStyle::Italic } else { FontStyle::Normal },
            ..font(text::FAMILY)
        },
        color: foreground,
        background_color: None,
        underline: run.underline.then(|| {
            let (thickness, color) = line(layout::HAIRLINE);
            UnderlineStyle { thickness, color, wavy: false }
        }),
        strikethrough: run.strikeout.then(|| {
            let (thickness, color) = line(layout::HAIRLINE);
            StrikethroughStyle { thickness, color }
        }),
    };
    let glyph_width = px(cell_width * if run.wide { 2.0 } else { 1.0 });
    let shaped = window.text_system().shape_line(
        SharedString::from(run.text.clone()),
        px(terminal::TEXT_SIZE),
        &[text_run],
        Some(glyph_width),
    );
    (px(cell_width * run.column as f32), shaped)
}

fn colour_of(rgb: u32) -> Hsla {
    Hsla::from(hex(rgb))
}

/// Text from the keyboard and the input method goes straight to the program. A terminal has no
/// editable text of its own, so there is nothing to select or mark.
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.send(text.as_bytes().to_vec());
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        // An input method is composing; the text arrives when it commits.
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// Whether the cursor blinks: only where you would see it blink. Anything else holds it still, and
/// costs no repaint.
fn blinks(focused: bool, window_active: bool, reduce_motion: bool, running: bool) -> bool {
    focused && window_active && !reduce_motion && running
}

/// The terminal key a keystroke names, if any. Command combinations are the app's shortcuts.
fn terminal_key(keystroke: &Keystroke) -> Option<(Key, Mods)> {
    let modifiers = keystroke.modifiers;
    if modifiers.platform {
        return None;
    }
    let key = match keystroke.key.as_str() {
        "enter" => Key::Enter,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "escape" => Key::Escape,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "insert" => Key::Insert,
        "delete" => Key::Delete,
        "space" => Key::Char(' '),
        name => match name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
            Some(n @ 1..=12) => Key::F(n),
            Some(_) => return None,
            None => {
                let mut chars = name.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Key::Char(c),
                    _ => return None,
                }
            }
        },
    };
    Some((key, Mods { shift: modifiers.shift, alt: modifiers.alt, ctrl: modifiers.control }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use std::time::Duration;

    /// The text on screen, row by row, as the view last took it in.
    fn screen(view: &Entity<TerminalView>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |view, _| {
            view.rows
                .iter()
                .map(|row| row.runs.iter().map(|run| run.text.as_str()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// Lets the program run and the window redraw until `done` holds, for up to five seconds.
    fn wait_for(
        view: &Entity<TerminalView>,
        cx: &mut VisualTestContext,
        done: impl Fn(&Entity<TerminalView>, &mut VisualTestContext) -> bool,
    ) -> bool {
        for _ in 0..500 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if done(view, cx) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[gpui::test]
    fn typing_reaches_the_program_and_its_output_reaches_the_screen(cx: &mut TestAppContext) {
        // A real program on a real PTY: its reader thread wakes the view from outside the scheduler.
        cx.executor().allow_parking();
        let (view, cx) =
            cx.add_window_view(|window, cx| TerminalView::new(Some(("/bin/cat".into(), Vec::new())), window, cx));
        cx.update(|window, cx| window.focus(&view.focus_handle(cx), cx));
        cx.simulate_input("hello");
        cx.simulate_keystrokes("enter");
        // The PTY echoes the line as typed, then `cat` prints it back.
        assert!(
            wait_for(&view, cx, |view, cx| screen(view, cx).matches("hello").count() == 2),
            "{}",
            screen(&view, cx)
        );
        cx.simulate_keystrokes("ctrl-d");
        assert!(
            wait_for(&view, cx, |view, cx| view.read_with(cx, |view, _| view.exit_code) == Some(0)),
            "cat should exit on ctrl-d"
        );
    }

    fn key(text: &'static str) -> Option<(Key, Mods)> {
        terminal_key(&Keystroke::parse(text).unwrap())
    }

    const NONE: Mods = Mods { shift: false, alt: false, ctrl: false };

    #[test]
    fn the_cursor_blinks_only_where_you_would_see_it() {
        assert!(blinks(true, true, false, true));
        assert!(!blinks(false, true, false, true), "another pane has focus");
        assert!(!blinks(true, false, false, true), "Atelier is in the background");
        assert!(!blinks(true, true, true, true), "motion is reduced");
        assert!(!blinks(true, true, false, false), "the program exited");
    }

    #[test]
    fn named_keys() {
        assert_eq!(key("enter"), Some((Key::Enter, NONE)));
        assert_eq!(key("backspace"), Some((Key::Backspace, NONE)));
        assert_eq!(key("escape"), Some((Key::Escape, NONE)));
        assert_eq!(key("pageup"), Some((Key::PageUp, NONE)));
        assert_eq!(key("insert"), Some((Key::Insert, NONE)));
        assert_eq!(key("f12"), Some((Key::F(12), NONE)));
        assert_eq!(key("shift-tab"), Some((Key::Tab, Mods { shift: true, ..NONE })));
        assert_eq!(key("alt-left"), Some((Key::Left, Mods { alt: true, ..NONE })));
    }

    #[test]
    fn characters_and_control() {
        assert_eq!(key("ctrl-c"), Some((Key::Char('c'), Mods { ctrl: true, ..NONE })));
        assert_eq!(key("space"), Some((Key::Char(' '), NONE)));
        assert_eq!(key("a"), Some((Key::Char('a'), NONE)));
    }

    #[test]
    fn command_belongs_to_the_app() {
        assert_eq!(key("cmd-c"), None);
        assert_eq!(key("cmd-left"), None);
        assert_eq!(key("f13"), None);
    }
}
