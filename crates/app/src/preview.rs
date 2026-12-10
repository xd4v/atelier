//! A markdown file's preview, the task file's and any other's (decisions.md §6 Markdown pane,
//! `atelier-review`'s `.md`): the blocks `core::markdown` reads, drawn in the theme's tones.
//! Headings as a document's, fields 12 px and quiet, tables lined up, the rest 14; strong text is
//! the second weight. ⌘E goes between it and the text.

use std::ops::Range;
use std::rc::Rc;

use atelier_core::markdown::{Block, Item, Span, Style};
use atelier_terminal::links::Opens;
use gpui::{
    AnyElement, App, FocusHandle, HighlightStyle, InteractiveElement, IntoElement, ParentElement, SharedString,
    Stateful, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use crate::theme::{colour, layout, text};

gpui::actions!(preview, [TogglePreview]);

/// A pane's preview was shown or left: the space saves it.
pub struct Previewed;

/// Whether `path` names a markdown file, the files ⌘E previews.
pub fn is_markdown(path: &std::path::Path) -> bool {
    atelier_core::highlight::Language::of(path) == Some(atelier_core::highlight::Language::Markdown)
}

/// The preview filling its pane, scrolling, its focus `focus` while the text's editor is not drawn.
/// Its text is selected as a document's (David, 8 December 2026: selectable and copyable): a drag
/// selects across headings, paragraphs and lists, in reading order, and is copied once let go of
/// in the pane, as a terminal's is (David, 9 December 2026), `copied` told to its owner; ⌘C copies
/// it too.
pub fn pane(
    selector: &'static str,
    focus: &FocusHandle,
    drawn: &[Block],
    finding: Option<&Finding>,
    scroll: &gpui::ScrollHandle,
    owner: Owner,
) -> AnyElement {
    let hits: Hits = Rc::default();
    let mut runs = Runs {
        selector,
        next: 0,
        found: Found::of(drawn, finding),
        scroll: scroll.clone(),
        hits: hits.clone(),
        size: text::BODY,
        line_height: layout::PREVIEW_LINE_HEIGHT,
        links: Vec::new(),
        hovered: owner.hovered.clone(),
        written: owner.written.clone(),
    };
    let Owner { folders, copied, opened, hovered, hover, written: _ } = owner;
    let (left, left_hovered) = (hover.clone(), hovered.is_some());
    let on_link = hovered.is_some();
    let (hits_up, folders_up, opened_up) = (hits.clone(), folders.clone(), opened.clone());
    let pointing =
        Pointing { hits: hits.clone(), now: hovered, folders: folders.clone(), hover, asked: Default::default() };
    let pointing = Rc::new(pointing);
    let moved = pointing.clone();

    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .track_focus(focus)
        .on_action(|_: &crate::terminal_view::Copy, window, cx| {
            copy(window, cx);
        })
        // Let go of in the pane: past it is another pane's release, a terminal's selection its own.
        // A click that selected nothing, on a link, opens it, as a document's (David, 9 December
        // 2026); with ⌘ its press did.
        .on_mouse_up(gpui::MouseButton::Left, move |event, window, cx| {
            if copy(window, cx) {
                copied(window, cx);
            } else if !event.modifiers.platform
                && let Some(hit) = link_at(&hits_up.borrow(), event.position, window)
                && let Some((_, to)) = hit.link
            {
                open_link(hit.text, hit.index, Some(to), folders_up.clone(), opened_up.clone(), cx);
            }
        })
        // ⌘-click, as in a terminal: a link's address, else the URL or path under the pointer.
        .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
            if event.modifiers.platform
                && let Some(hit) = link_at(&hits.borrow(), event.position, window)
            {
                let to = hit.link.map(|(_, to)| to);
                open_link(hit.text, hit.index, to, folders.clone(), opened.clone(), cx);
            }
        })
        // The link under the pointer, its owner told when it changes; ⌘ pressed or let go with
        // the pointer still counts as a move.
        .on_mouse_move(move |event, window, cx| moved.point(event.position, event.modifiers.platform, window, cx))
        .on_modifiers_changed(move |event, window, cx| {
            pointing.point(window.mouse_position(), event.modifiers.platform, window, cx)
        })
        // Over a link: a click opens it.
        .when(on_link, |pane| pane.cursor_pointer())
        // Left with the pointer on a link, it is drawn as any again.
        .on_hover(move |inside, _, cx| {
            if !inside && left_hovered {
                left(None, cx);
            }
        })
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .py(px(layout::PREVIEW_PAD.0))
        .px(px(layout::PREVIEW_PAD.1))
        .font_family(text::FAMILY)
        .text_size(px(text::BODY))
        .line_height(relative(layout::PREVIEW_LINE_HEIGHT))
        .text_color(colour::TEXT)
        .children(blocks(drawn, &mut runs))
        .into_any_element()
}

/// What is selected, to the clipboard, and whether there was any; nothing selected, the clipboard
/// as it was.
fn copy(window: &mut Window, cx: &mut App) -> bool {
    let selected = gpui_base::TextSelection::selected_text(window, cx);
    if selected.is_empty() {
        return false;
    }
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(selected));
    true
}

/// What a preview asks of its owner (a file's reader, the task file): its file's folder, for a
/// relative path; what to do once a selection is copied (say so), and once a link ⌘-clicked opens
/// (`file_links::open`, as a terminal's).
pub struct Owner {
    pub folders: crate::file_links::Folders,
    pub copied: Copied,
    pub opened: Opened,
    /// The link under the pointer as last told, and how to tell a new one.
    pub hovered: Hovered,
    pub hover: Hover,
    /// The URLs and paths written plain in it, once found (`WrittenLinks`).
    pub written: Written,
}

/// The URLs and paths written plain in a preview's text, by run in drawing order, where each is
/// in its run's text (bytes) and what it opens.
pub type Written = Rc<Vec<Vec<(Range<usize>, Opens)>>>;

/// What a preview's owner keeps of its plain links: found off the UI thread once for each reading
/// of its text and of its vault's task names, drawn once found.
#[derive(Default)]
pub struct WrittenLinks {
    blocks: Option<Rc<Vec<Block>>>,
    tasks: Option<crate::file_links::Tasks>,
    links: Written,
    _finding: Option<gpui::Task<()>>,
}

impl WrittenLinks {
    /// The links written plain in `blocks`, looked for in `folders`: none until found, then its
    /// owner (`field` of it) drawn again.
    pub fn of<V: 'static>(
        &mut self,
        blocks: &Rc<Vec<Block>>,
        folders: crate::file_links::Folders,
        field: fn(&mut V) -> &mut WrittenLinks,
        cx: &mut gpui::Context<V>,
    ) -> Written {
        if self.blocks.as_ref().is_some_and(|known| Rc::ptr_eq(known, blocks)) && self.tasks == folders.tasks {
            return self.links.clone();
        }
        self.blocks = Some(blocks.clone());
        self.tasks = folders.tasks.clone();
        self.links = Rc::default();
        let texts = run_texts(blocks);
        let finding = cx.background_executor().spawn(async move {
            texts.iter().map(|text| crate::file_links::written(text, &folders)).collect::<Vec<_>>()
        });
        let read = blocks.clone();
        self._finding = Some(cx.spawn(async move |this, cx| {
            let links = finding.await;
            let _ = this.update(cx, |owner, cx| {
                let written = field(owner);
                if written.blocks.as_ref().is_some_and(|known| Rc::ptr_eq(known, &read)) {
                    written.links = Rc::new(links);
                    cx.notify();
                }
            });
        }));
        self.links.clone()
    }
}

/// Tells a preview's owner the link under the pointer, to draw it so.
pub type Hover = Rc<dyn Fn(Hovered, &mut App)>;

/// The link under the pointer, if any.
pub type Hovered = Option<Pointed>;

/// A link under the pointer: the run it is in (in drawing order), where it is in its text, and
/// whether ⌘ is held (then it is underlined, and the pointer a hand: a click opens it).
#[derive(Clone, Debug, PartialEq)]
pub struct Pointed {
    pub run: usize,
    pub range: Range<usize>,
    pub command: bool,
}

/// What a preview reads the pointer against: its runs as drawn, the link it last told of, where
/// its paths are, and how to tell its owner.
struct Pointing {
    hits: Hits,
    now: Hovered,
    folders: crate::file_links::Folders,
    hover: Hover,
    /// The run and character last asked of the disk, with ⌘ held: a move within it asks nothing.
    asked: std::cell::Cell<Option<(usize, usize)>>,
}

impl Pointing {
    /// Whether the character `index` of run `run` is to be asked of the disk, noting it asked.
    fn ask(&self, run: usize, index: usize) -> bool {
        self.asked.replace(Some((run, index))) != Some((run, index))
    }

    /// What the pointer at `position` is on, `command` held or not: a markdown link, said at once;
    /// with ⌘, else the URL or path written there (the disk asked off the UI thread, as a ⌘-click
    /// reads it). Its owner told when it changes.
    fn point(&self, position: gpui::Point<gpui::Pixels>, command: bool, window: &mut Window, cx: &mut App) {
        let tell = |pointed: Hovered, cx: &mut App| {
            if pointed != self.now {
                (self.hover)(pointed, cx);
            }
        };
        // Most runs hold no link: theirs is laid out again only with ⌘ held.
        let linked =
            self.hits.borrow().iter().find(|run| run.bounds.contains(&position)).map(|run| !run.links.is_empty());
        let hit = match linked {
            Some(linked) if linked || command => link_at(&self.hits.borrow(), position, window),
            _ => None,
        };
        let Some(hit) = hit else { return tell(None, cx) };
        if let Some((range, _)) = hit.link {
            return tell(Some(Pointed { run: hit.order, range, command }), cx);
        }
        if !command {
            self.asked.set(None);
            return tell(None, cx);
        }
        if !self.ask(hit.order, hit.index) {
            return;
        }
        let at = hit.text.char_indices().nth(hit.index).map_or(hit.text.len(), |(at, _)| at);
        let covered = self.now.as_ref().is_some_and(|now| now.run == hit.order && now.range.contains(&at));
        if covered {
            return;
        }
        let (text, index, folders, hover) = (hit.text, hit.index, self.folders.clone(), self.hover.clone());
        let finding = cx.background_executor().spawn({
            let text = text.clone();
            async move { crate::file_links::found(&text, index, &folders).map(|(chars, _)| chars) }
        });
        let run = hit.order;
        cx.spawn(async move |cx| {
            let chars = finding.await;
            let pointed =
                chars.map(|chars| Pointed { run, range: crate::file_links::bytes(&text, chars), command: true });
            cx.update(|cx| hover(pointed, cx));
        })
        .detach();
    }
}

/// Said by a preview once a selection is copied.
pub type Copied = Box<dyn Fn(&mut Window, &mut App)>;

/// Asked by a preview to open what a ⌘-clicked link names.
pub type Opened = Rc<dyn Fn(Opens, &mut App)>;

/// A run as last drawn: where, its text, its size and line height, and its links
/// (`[text](address)`) by where they are in its text. What a ⌘-click is read against.
struct DrawnRun {
    order: usize,
    bounds: gpui::Bounds<gpui::Pixels>,
    text: SharedString,
    size: f32,
    line_height: f32,
    links: Vec<(Range<usize>, LinkTo)>,
}

/// Where a link in a preview goes: the address a markdown link writes, or what a URL or path
/// written plain opens (found as the preview was read).
#[derive(Clone, Debug, PartialEq)]
pub enum LinkTo {
    Address(String),
    Opens(Opens),
}

/// The runs drawn in the last frame, filled as they paint.
type Hits = Rc<std::cell::RefCell<Vec<DrawnRun>>>;

/// The run under `position`, and the character of its text there (laid out again, as it was
/// drawn: the family is one, monospaced), with the address of a link that holds it.
fn link_at(hits: &[DrawnRun], position: gpui::Point<gpui::Pixels>, window: &mut Window) -> Option<Hit> {
    let run = hits.iter().find(|run| run.bounds.contains(&position))?;
    let style = gpui::TextRun {
        len: run.text.len(),
        font: gpui::font(text::FAMILY),
        color: gpui::Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line_height = px(run.size * run.line_height);
    let lines = window
        .text_system()
        .shape_text(run.text.clone(), px(run.size), &[style], Some(run.bounds.size.width), None)
        .ok()?;
    let line = lines.first()?;
    let local = position - run.bounds.origin;
    let at = line.index_for_position(local, line_height).ok()?;
    let link = run.links.iter().find(|(range, _)| range.contains(&at)).cloned();
    Some(Hit { order: run.order, text: run.text.clone(), index: run.text[..at].chars().count(), link })
}

/// What is under the pointer: its run (in drawing order) and its text, the character there, and
/// the link holding it, by where it is in the text.
struct Hit {
    order: usize,
    text: SharedString,
    index: usize,
    link: Option<(Range<usize>, LinkTo)>,
}

/// Opens what is at character `index` of `text`: `address` if a link holds it, else the URL or
/// path there; the disk asked off the UI thread, as a terminal's ⌘-click.
fn open_link(
    text: SharedString,
    index: usize,
    to: Option<LinkTo>,
    folders: crate::file_links::Folders,
    opened: Opened,
    cx: &mut App,
) {
    let address = match to {
        Some(LinkTo::Opens(opens)) => return opened(opens, cx),
        Some(LinkTo::Address(address)) => Some(address),
        None => None,
    };
    let finding = cx
        .background_executor()
        .spawn(async move { crate::file_links::opens(&text, index, address.as_deref(), &folders) });
    cx.spawn(async move |cx| {
        if let Some(opens) = finding.await {
            cx.update(|cx| opened(opens, cx));
        }
    })
    .detach();
}

/// The preview's runs of text as they are drawn, each a part of the window's selection, in
/// reading order. Each keeps its own selection, by its place: a run is one participant.
struct Runs {
    selector: &'static str,
    next: u64,
    found: Found,
    /// The preview's scroll, which the place find shows is brought into.
    scroll: gpui::ScrollHandle,
    /// Where each run is drawn, for ⌘-click; the size and line height of the block drawing now, and
    /// the links of the run drawing next.
    hits: Hits,
    size: f32,
    line_height: f32,
    links: Vec<(Range<usize>, LinkTo)>,
    /// The link under the pointer, drawn without its underline.
    hovered: Hovered,
    /// The URLs and paths written plain, by run.
    written: Written,
}

/// What find asks of a preview: its phrase, and which of its places is the one shown (from 0).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Finding {
    pub phrase: String,
    pub current: usize,
}

/// Find's places in a preview, run by run as it draws them, and the one shown: its run and range.
#[derive(Default)]
struct Found {
    texts: Vec<String>,
    places: Vec<Vec<Range<usize>>>,
    current: Option<(usize, Range<usize>)>,
}

impl Found {
    fn of(blocks: &[Block], finding: Option<&Finding>) -> Found {
        let Some(finding) = finding.filter(|finding| !finding.phrase.is_empty()) else { return Found::default() };
        let texts = run_texts(blocks);
        let places: Vec<Vec<Range<usize>>> = texts.iter().map(|text| places(text, &finding.phrase)).collect();
        let current = places
            .iter()
            .enumerate()
            .flat_map(|(run, found)| found.iter().map(move |range| (run, range.clone())))
            .nth(finding.current);
        Found { texts, places, current }
    }
}

impl Runs {
    /// A run of `spans`, selectable, each standing out as `span_look` says.
    fn styled(&mut self, spans: &[Span]) -> AnyElement {
        let mut joined = String::new();
        let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        for span in spans {
            let at = joined.len();
            joined.push_str(&span.text);
            let range = at..joined.len();
            if let Some(address) = &span.link {
                self.links.push((range.clone(), LinkTo::Address(address.clone())));
            }
            // Under the pointer without ⌘, its underline goes; with ⌘ it stays: a click opens it.
            let under_pointer = self
                .hovered
                .as_ref()
                .is_some_and(|pointed| pointed.run == self.next as usize && pointed.range == range && !pointed.command);
            if let Some(look) = span_look(span.style, span.link.as_ref().map(|_| under_pointer)) {
                highlights.push((at..joined.len(), look));
            }
        }
        self.run(joined, &highlights)
    }

    /// A run of plain text, selectable.
    fn plain(&mut self, text: String) -> AnyElement {
        self.run(text, &[])
    }

    /// A run of `text`, selectable, its `styles` with find's places washed over them (the shown one
    /// as a selection is, and brought into view), as a terminal's find lights them.
    fn run(&mut self, text: String, styles: &[(Range<usize>, HighlightStyle)]) -> AnyElement {
        // Where it is drawn, its text, size, line height and links: what a ⌘-click is read against.
        let (hits, shared, size, line_height) =
            (self.hits.clone(), SharedString::from(text.clone()), self.size, self.line_height);
        let mut links = std::mem::take(&mut self.links);
        let drawn_order = self.next as usize;
        // The URLs and paths written plain in it, drawn as links (not over a markdown link's).
        let marked = links.len();
        for (range, opens) in self.written.get(drawn_order).into_iter().flatten() {
            let overlaps = links[..marked].iter().any(|(link, _)| link.start < range.end && range.start < link.end);
            if !overlaps && range.end <= text.len() {
                links.push((range.clone(), LinkTo::Opens(opens.clone())));
            }
        }
        let under_pointer = |range: &Range<usize>| {
            self.hovered
                .as_ref()
                .is_some_and(|pointed| pointed.run == drawn_order && pointed.range == *range && !pointed.command)
        };
        let written_looks = links[marked..]
            .iter()
            .filter_map(|(range, _)| Some((range.clone(), span_look(Style::Plain, Some(under_pointer(range)))?)));
        // ⌘ held over a URL or path no link holds: drawn as a link too.
        let pointed = self.hovered.as_ref().filter(|pointed| {
            pointed.command && pointed.run == drawn_order && !links.iter().any(|(range, _)| *range == pointed.range)
        });
        let styles: Vec<(Range<usize>, HighlightStyle)> = pointed
            .and_then(|pointed| Some((pointed.range.clone(), span_look(Style::Plain, Some(false))?)))
            .into_iter()
            .chain(written_looks.collect::<Vec<_>>())
            .chain(styles.iter().cloned())
            .collect();
        let drawn = gpui::canvas(
            |_, _, _| (),
            move |bounds, (), _, _| {
                let run = DrawnRun {
                    order: drawn_order,
                    bounds,
                    text: shared.clone(),
                    size,
                    line_height,
                    links: links.clone(),
                };
                hits.borrow_mut().push(run);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let order = self.next;
        self.next += 1;
        let run = order as usize;
        if let Some(counted) = self.found.texts.get(run) {
            debug_assert_eq!(counted, &text, "find counts the runs as they are drawn");
        }
        let current = self.found.current.clone().filter(|(at, _)| *at == run).map(|(_, range)| range);
        let washes: Vec<(Range<usize>, gpui::Hsla)> = self
            .found
            .places
            .get(run)
            .into_iter()
            .flatten()
            .map(|range| {
                let shown = current.as_ref() == Some(range);
                let wash = if shown { crate::theme::terminal::SELECTION } else { crate::theme::terminal::FOUND };
                (range.clone(), wash.into())
            })
            .collect();
        let id = gpui::ElementId::NamedInteger(self.selector.into(), order);
        let text = gpui_base::SelectableText::new(id, text)
            .document_order(order)
            .selection_color(crate::theme::terminal::SELECTION.into())
            .highlights(washed(&styles, &washes));
        let text = match current {
            None => text,
            Some(range) => {
                let scroll = self.scroll.clone();
                text.reveal_range(range).on_reveal(move |line, _, _| {
                    let (view, offset) = (scroll.bounds(), scroll.offset());
                    let span = |top: gpui::Pixels, bottom: gpui::Pixels| (f32::from(top), f32::from(bottom));
                    let y = revealing(
                        f32::from(offset.y),
                        span(view.top(), view.bottom()),
                        span(line.top(), line.bottom()),
                    );
                    scroll.set_offset(gpui::point(offset.x, px(y)));
                })
            }
        };
        div().relative().child(text).child(drawn).into_any_element()
    }
}

/// The text of each run a preview draws, in the order it draws them: what find counts in and
/// lights, run by run.
pub fn run_texts(blocks: &[Block]) -> Vec<String> {
    let joined = |spans: &[Span]| spans.iter().map(|span| span.text.as_str()).collect::<String>();
    let mut texts = Vec::new();
    for block in blocks {
        match block {
            Block::Fields(fields) => texts.extend(fields.iter().map(|(key, value)| field_text(key, value))),
            Block::Heading { text, .. } | Block::Paragraph { text, .. } => texts.push(joined(text)),
            Block::List(items) => texts.extend(items.iter().map(|item| joined(&item.text))),
            Block::Code(code) => texts.extend(code.split('\n').map(code_line)),
            // Its header's cells, then each row's, as it draws them.
            Block::Table { header, rows } => {
                texts.extend(std::iter::once(header).chain(rows).flatten().map(|cell| joined(cell)))
            }
            Block::Rule => {}
        }
    }
    texts
}

/// A field's run: `key: value`.
fn field_text(key: &str, value: &str) -> String {
    format!("{key}: {value}")
}

/// A code line's run: a blank one keeps its height.
fn code_line(line: &str) -> String {
    if line.is_empty() { " ".to_string() } else { line.to_string() }
}

/// Where `phrase` is in `text`, letters in any case (as a terminal's find), each place apart.
fn places(text: &str, phrase: &str) -> Vec<Range<usize>> {
    let (bytes, wanted) = (text.as_bytes(), phrase.as_bytes());
    let mut found = Vec::new();
    if wanted.is_empty() {
        return found;
    }
    let mut at = 0;
    while at + wanted.len() <= bytes.len() {
        // On a character's start only, so every place is a range of whole characters.
        if text.is_char_boundary(at) && bytes[at..at + wanted.len()].eq_ignore_ascii_case(wanted) {
            found.push(at..at + wanted.len());
            at += wanted.len();
        } else {
            at += 1;
        }
    }
    found
}

/// How a table's columns share its width: each its longest cell's characters, within
/// `PREVIEW_COLUMN_CHARS`, so a column of long text is the wider and one of a word stays narrow.
fn column_weights(header: &[Vec<Span>], rows: &[Vec<Vec<Span>>]) -> Vec<f32> {
    let (least, most) = layout::PREVIEW_COLUMN_CHARS;
    let chars = |cell: &Vec<Span>| cell.iter().map(|span| span.text.chars().count()).sum::<usize>() as f32;
    let mut weights: Vec<f32> = Vec::new();
    for cells in std::iter::once(header).chain(rows.iter().map(Vec::as_slice)) {
        for (column, cell) in cells.iter().enumerate() {
            if weights.len() <= column {
                weights.push(least);
            }
            weights[column] = weights[column].max(chars(cell).clamp(least, most));
        }
    }
    weights
}

/// The scroll offset (GPUI's: 0 at the top, below it as it scrolls down) that brings a line
/// spanning `line` into a view spanning `view` (both as drawn now): unchanged if it is in view,
/// else the line a third of the way down.
fn revealing(offset: f32, view: (f32, f32), line: (f32, f32)) -> f32 {
    let in_view = line.0 >= view.0 && line.1 <= view.1;
    if in_view {
        return offset;
    }
    let third = view.0 + (view.1 - view.0) / 3.0;
    (offset - (line.0 - third)).min(0.0)
}

/// How many places of `phrase` a preview of `blocks` has.
pub fn count(blocks: &[Block], phrase: &str) -> usize {
    run_texts(blocks).iter().map(|text| places(text, phrase).len()).sum()
}

/// How a span stands out from the text around it, if it does: code on a wash, strong text heavier
/// and bright (in a quiet line too: tone first, §16), emphasis in italic. A link (`link`: whether
/// the pointer is on it) is blue, something to act on, and underlined as a hyperlink is, until the
/// pointer is on it (David, 9 December 2026).
fn span_look(style: Style, link: Option<bool>) -> Option<HighlightStyle> {
    let mut look = match style {
        Style::Plain => HighlightStyle::default(),
        Style::Code => HighlightStyle { background_color: Some(colour::CODE.into()), ..HighlightStyle::default() },
        Style::Strong => HighlightStyle {
            font_weight: Some(text::SEMIBOLD),
            color: Some(colour::TEXT.into()),
            ..HighlightStyle::default()
        },
        Style::Emphasis => HighlightStyle { font_style: Some(gpui::FontStyle::Italic), ..HighlightStyle::default() },
    };
    if let Some(under_pointer) = link {
        look.color = Some(colour::YOU.into());
        look.underline = (!under_pointer).then(|| gpui::UnderlineStyle {
            thickness: px(layout::HAIRLINE),
            color: Some(colour::YOU.into()),
            wavy: false,
        });
    }
    (look != HighlightStyle::default()).then_some(look)
}

/// A run's own styles (code, strong, a link) with find's washes over them, as the ranges a styled
/// text takes: in order, none overlapping; where styles meet they combine, the first one's first
/// (a link in code: blue, underlined, on the code's wash), a wash keeping the style it falls on.
fn washed(
    styles: &[(Range<usize>, HighlightStyle)],
    washes: &[(Range<usize>, gpui::Hsla)],
) -> Vec<(Range<usize>, HighlightStyle)> {
    let ranges = styles.iter().map(|(range, _)| range).chain(washes.iter().map(|(range, _)| range));
    let mut edges: Vec<usize> = ranges.flat_map(|range| [range.start, range.end]).collect();
    edges.sort_unstable();
    edges.dedup();
    let mut merged = Vec::new();
    for pair in edges.windows(2) {
        let segment = pair[0]..pair[1];
        let covers = |range: &Range<usize>| range.start <= segment.start && segment.end <= range.end;
        let style = styles.iter().filter(|(range, _)| covers(range)).map(|(_, style)| *style).reduce(|first, then| {
            HighlightStyle {
                color: first.color.or(then.color),
                font_weight: first.font_weight.or(then.font_weight),
                font_style: first.font_style.or(then.font_style),
                background_color: first.background_color.or(then.background_color),
                underline: first.underline.or(then.underline),
                strikethrough: first.strikethrough.or(then.strikethrough),
                fade_out: first.fade_out.or(then.fade_out),
            }
        });
        let wash = washes.iter().find(|(range, _)| covers(range)).map(|(_, wash)| *wash);
        if style.is_none() && wash.is_none() {
            continue;
        }
        let mut style = style.unwrap_or_default();
        style.background_color = wash.or(style.background_color);
        merged.push((segment, style));
    }
    merged
}

/// The one icon to the other mode (David, 5 December 2026): the eye while editing, the pencil while
/// previewing; `ids`, the control's while editing and while previewing (its hint's place).
pub fn switch(previewing: bool, ids: (&'static str, &'static str)) -> Stateful<gpui::Div> {
    let size = (layout::PANE_ICON_BUTTON, layout::PANE_ICON);
    let (id, icon) = if previewing { (ids.1, "icons/edit.svg") } else { (ids.0, "icons/preview.svg") };
    let switch = crate::chrome::toggle_button_sized(id, icon, false, size);
    crate::hints::hinted(switch, id, crate::keymap::Command::TogglePreview)
}

/// How a heading is drawn: its size and line height (a multiple of it), whether it wraps at the
/// paragraphs' measure, the second weight, the secondary tone, and the space over and under it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HeadingLook {
    size: f32,
    line_height: f32,
    measured: bool,
    semibold: bool,
    secondary: bool,
    space: (f32, f32),
}

/// A heading of `level`, as a document's in every preview, the task file's too (David, 9 December
/// 2026): its title semibold at the one third size and the paragraphs' measure (David, 10 December
/// 2026, decisions.md §16); a section and what is deeper at the text's size, by weight and tone, a
/// section semibold, what is deeper semibold and quieter.
fn heading_look(level: u8) -> HeadingLook {
    let section = |secondary, space| HeadingLook {
        size: text::BODY,
        line_height: layout::PREVIEW_LINE_HEIGHT,
        measured: false,
        semibold: true,
        secondary,
        space,
    };
    match level {
        1 => HeadingLook {
            size: text::PREVIEW_TITLE,
            line_height: text::PREVIEW_TITLE_LINE_HEIGHT,
            measured: true,
            ..section(false, layout::PREVIEW_H1_SPACE)
        },
        2 => section(false, layout::PREVIEW_H2_SPACE),
        _ => section(true, layout::PREVIEW_H3_SPACE),
    }
}

/// Every block, each spaced from the one before as the mockup's CSS spaces them: the larger of
/// the space under the one and over the other (margins collapse), none over the first.
fn blocks(blocks: &[Block], runs: &mut Runs) -> Vec<AnyElement> {
    let mut after = None;
    let mut drawn_blocks = Vec::with_capacity(blocks.len());
    for (at, block) in blocks.iter().enumerate() {
        let (before, under) = spacing(block, blocks.get(at + 1));
        let top = after.map_or(0.0, |after: f32| after.max(before));
        after = Some(under);
        drawn_blocks.push(
            div()
                .debug_selector(move || format!("preview-block-{at}"))
                .mt(px(top))
                .child(drawn(block, runs))
                .into_any_element(),
        );
    }
    drawn_blocks
}

/// The space over a block and under it; the quiet line heading a list sits close over it.
fn spacing(block: &Block, next: Option<&Block>) -> (f32, f32) {
    match block {
        Block::Fields(_) => (0.0, layout::PREVIEW_FIELDS_AFTER),
        Block::Heading { level, .. } => heading_look(*level).space,
        Block::Paragraph { quiet: true, .. } if matches!(next, Some(Block::List(_))) => {
            (0.0, layout::PREVIEW_LEAD_AFTER)
        }
        Block::Paragraph { .. } | Block::List(_) | Block::Code(_) => (0.0, layout::PREVIEW_BLOCK_AFTER),
        Block::Rule => (layout::PREVIEW_BLOCK_AFTER, layout::PREVIEW_BLOCK_AFTER),
        Block::Table { .. } => (0.0, layout::PREVIEW_BLOCK_AFTER),
    }
}

fn drawn(block: &Block, runs: &mut Runs) -> AnyElement {
    // The size and line height its runs are drawn at, for what a ⌘-click lays out again.
    (runs.size, runs.line_height) = match block {
        Block::Fields(_) | Block::Code(_) | Block::Table { .. } => (text::META, layout::PREVIEW_LINE_HEIGHT),
        Block::Heading { level, .. } => {
            let look = heading_look(*level);
            (look.size, look.line_height)
        }
        _ => (text::BODY, layout::PREVIEW_LINE_HEIGHT),
    };
    match block {
        Block::Fields(fields) => div()
            .flex()
            .flex_wrap()
            .gap_x(px(layout::PREVIEW_FIELDS_GAP))
            .text_size(px(text::META))
            .text_color(colour::TEXT_SECONDARY)
            .children(fields.iter().map(|(key, value)| div().child(runs.plain(field_text(key, value)))))
            .into_any_element(),
        Block::Heading { level, text: spans } => {
            let look = heading_look(*level);
            div()
                .when(*level == 1, |title| title.debug_selector(|| "preview-title".into()))
                .when(look.measured, |heading| heading.max_w(px(layout::PREVIEW_MEASURE)))
                .text_size(px(look.size))
                .line_height(relative(look.line_height))
                .when(look.semibold, |heading| heading.font_weight(text::SEMIBOLD))
                .text_color(if look.secondary { colour::TEXT_SECONDARY } else { colour::TEXT })
                .child(runs.styled(spans))
                .into_any_element()
        }
        Block::Paragraph { text: spans, quiet } => div()
            .max_w(px(layout::PREVIEW_MEASURE))
            .text_color(if *quiet { colour::TEXT_SECONDARY } else { colour::TEXT })
            .child(runs.styled(spans))
            .into_any_element(),
        Block::List(items) => div()
            .flex()
            .flex_col()
            .gap(px(layout::PREVIEW_ITEM_GAP))
            .children(items.iter().map(|it| item(it, runs)).collect::<Vec<_>>())
            .into_any_element(),
        Block::Code(code) => div()
            .pl(px(layout::PREVIEW_CODE_INSET))
            .text_size(px(text::META))
            // A blank line keeps its height.
            .children(
                code.split('\n')
                    .map(|line| div().whitespace_nowrap().overflow_hidden().child(runs.plain(code_line(line)))),
            )
            .into_any_element(),
        Block::Rule => div().h(px(layout::HAIRLINE)).bg(colour::HAIRLINE).into_any_element(),
        Block::Table { header, rows } => {
            // Every row shares the columns' weights, so they line up.
            let weights = column_weights(header, rows);
            let mut drawn_rows = Vec::with_capacity(rows.len() + 1);
            for (at, cells) in std::iter::once(header).chain(rows).enumerate() {
                let mut drawn_cells = Vec::with_capacity(cells.len());
                for (column, cell) in cells.iter().enumerate() {
                    let selector = format!("preview-cell-{at}-{column}");
                    drawn_cells.push(
                        div()
                            .debug_selector(move || selector)
                            .flex_basis(px(0.))
                            .flex_grow(weights.get(column).copied().unwrap_or(1.0))
                            .min_w_0()
                            .py(px(layout::PREVIEW_CELL_PAD.0))
                            .pr(px(layout::PREVIEW_CELL_PAD.1))
                            .child(runs.styled(cell)),
                    );
                }
                drawn_rows.push(
                    div()
                        .flex()
                        .border_b(px(layout::HAIRLINE))
                        .border_color(colour::HAIRLINE)
                        // Its header in the second weight, as a document's headings.
                        .when(at == 0, |row| row.font_weight(text::SEMIBOLD))
                        .children(drawn_cells),
                );
            }
            div().flex().flex_col().text_size(px(text::META)).children(drawn_rows).into_any_element()
        }
    }
}

/// An item: its marker at the end of the indent, a gap before its text.
fn item(item: &Item, runs: &mut Runs) -> AnyElement {
    let indent = layout::PREVIEW_LIST_INDENT;
    div()
        .flex()
        .pl(px(indent * item.depth as f32))
        .child(
            div()
                .flex_none()
                .w(px(indent))
                .pr(px(layout::PREVIEW_MARKER_GAP))
                .flex()
                .justify_end()
                .whitespace_nowrap()
                .child(item.marker.clone()),
        )
        .child(div().flex_1().min_w_0().max_w(px(layout::PREVIEW_MEASURE)).child(runs.styled(&item.text)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use atelier_core::markdown::Item;

    #[test]
    fn code_bold_and_italic_each_stand_out() {
        // David, 9 December 2026: none of them showed. Code was the text's own colour, in its font.
        assert_eq!(span_look(Style::Plain, None), None);
        let code = span_look(Style::Code, None).unwrap();
        assert_eq!(code.background_color, Some(colour::CODE.into()), "a wash, the text's own font");
        let strong = span_look(Style::Strong, None).unwrap();
        assert_eq!(
            (strong.font_weight, strong.color),
            (Some(text::SEMIBOLD), Some(colour::TEXT.into())),
            "heavier and bright, a quiet line's too"
        );
        assert_eq!(span_look(Style::Emphasis, None).unwrap().font_style, Some(gpui::FontStyle::Italic));
    }

    #[test]
    fn a_character_under_command_is_asked_of_the_disk_once() {
        let pointing = Pointing {
            hits: Rc::default(),
            now: None,
            folders: Default::default(),
            hover: Rc::new(|_, _| {}),
            asked: Default::default(),
        };
        assert!(pointing.ask(0, 5), "the first time");
        assert!(!pointing.ask(0, 5), "the pointer moved within it");
        assert!(pointing.ask(0, 6) && pointing.ask(1, 6), "another character, another run");
        pointing.asked.set(None);
        assert!(pointing.ask(1, 6), "asked again once ⌘ was let go");
    }

    #[test]
    fn a_link_is_blue_and_underlined_until_the_pointer_is_on_it() {
        // David, 9 December 2026: as a hyperlink is; blue, being something to act on (§16).
        let link = span_look(Style::Plain, Some(false)).unwrap();
        assert_eq!(link.color, Some(colour::YOU.into()));
        let underline = link.underline.expect("underlined");
        assert_eq!((underline.thickness, underline.color), (px(layout::HAIRLINE), Some(colour::YOU.into())));
        let under_pointer = span_look(Style::Plain, Some(true)).unwrap();
        assert_eq!((under_pointer.color, under_pointer.underline), (Some(colour::YOU.into()), None));
        // A link in code or bold keeps their look, in its blue.
        let strong = span_look(Style::Strong, Some(false)).unwrap();
        assert_eq!((strong.font_weight, strong.color), (Some(text::SEMIBOLD), Some(colour::YOU.into())));
    }

    fn plain(text: &str) -> Vec<Span> {
        vec![Span { text: text.into(), style: Style::Plain, link: None }]
    }

    #[test]
    fn a_place_found_out_of_view_is_scrolled_a_third_of_the_way_down() {
        assert_eq!(revealing(-100.0, (0.0, 300.0), (50.0, 70.0)), -100.0, "in view: nothing moves");
        assert_eq!(revealing(0.0, (0.0, 300.0), (700.0, 720.0)), -600.0, "below: up to a third");
        assert_eq!(revealing(-600.0, (0.0, 300.0), (-200.0, -180.0)), -300.0, "above: down to a third");
        assert_eq!(revealing(-50.0, (0.0, 300.0), (-40.0, -20.0)), 0.0, "never past the top");
    }

    #[test]
    fn a_table_s_columns_share_its_width_by_their_longest_cell() {
        let row = |cells: &[&str]| cells.iter().map(|cell| plain(cell)).collect::<Vec<_>>();
        let long = "x".repeat(200);
        let weights =
            column_weights(&row(&["Skill", "Pages"]), &[row(&["Org Chart", &long]), row(&["a", "b", "extra"])]);
        assert_eq!(weights, [9.0, 48.0, 5.0], "its longest, within the most, for every column there is");
        assert_eq!(column_weights(&row(&["", ""]), &[]), [4.0, 4.0], "an empty column keeps the least");
    }

    #[test]
    fn find_lights_each_place_in_any_case() {
        assert_eq!(places("Drag the drag, DRAG", "drag"), [0..4, 9..13, 15..19]);
        assert_eq!(places("aaaa", "aa"), [0..2, 2..4], "each place apart");
        assert!(places("drag", "").is_empty() && places("dr", "drag").is_empty());
        assert_eq!(places("café drag", "drag"), vec![6..10], "past letters of two bytes");
    }

    #[test]
    fn find_counts_in_every_run_a_preview_draws() {
        let blocks = vec![
            Block::Fields(vec![("status".into(), "todo".into())]),
            Block::Heading { level: 1, text: plain("To do") },
            Block::Paragraph { text: plain("todo and TODO"), quiet: false },
            Block::List(vec![Item { depth: 0, marker: "-".into(), text: plain("a todo") }]),
            Block::Code("todo()\n\nnone".into()),
            Block::Rule,
        ];
        let texts = run_texts(&blocks);
        assert_eq!(texts, ["status: todo", "To do", "todo and TODO", "a todo", "todo()", " ", "none"]);
        assert_eq!(count(&blocks, "todo"), 5);
    }

    #[test]
    fn a_wash_keeps_the_style_it_falls_on_and_nothing_overlaps() {
        let strong = HighlightStyle { font_weight: Some(text::SEMIBOLD), ..HighlightStyle::default() };
        let found: gpui::Hsla = gpui::red();
        let merged = washed(&[(4..10, strong)], &[(2..6, found)]);
        let ranges: Vec<Range<usize>> = merged.iter().map(|(range, _)| range.clone()).collect();
        assert_eq!(ranges, [2..4, 4..6, 6..10]);
        assert_eq!(merged[0].1.background_color, Some(found));
        assert_eq!((merged[1].1.background_color, merged[1].1.font_weight), (Some(found), Some(text::SEMIBOLD)));
        assert_eq!((merged[2].1.background_color, merged[2].1.font_weight), (None, Some(text::SEMIBOLD)));
    }

    #[test]
    fn styles_that_meet_combine_the_first_one_s_first() {
        // A path in code, as a link: blue and underlined, on the code's wash.
        let link = span_look(Style::Plain, Some(false)).unwrap();
        let code = span_look(Style::Code, None).unwrap();
        let merged = washed(&[(0..4, link), (0..6, code)], &[]);
        assert_eq!(merged.len(), 2);
        assert_eq!(
            (merged[0].1.color, merged[0].1.underline.is_some(), merged[0].1.background_color),
            (Some(colour::YOU.into()), true, Some(colour::CODE.into()))
        );
        assert_eq!((merged[1].1.color, merged[1].1.background_color), (None, Some(colour::CODE.into())));
    }

    #[test]
    fn a_preview_s_headings_follow_type_rules() {
        let look = heading_look;
        let (title, section, deeper) = (look(1), look(2), look(3));
        for heading in [title, section, deeper, look(6)] {
            assert!(heading.semibold);
            assert!(heading.space.0 > heading.space.1, "more over than under: it sits with what it heads");
        }
        // David, 10 December 2026: the title larger, by size and space, no hairline; the rest
        // within the two sizes, by tone and weight.
        assert_eq!((title.size, title.line_height), (text::PREVIEW_TITLE, text::PREVIEW_TITLE_LINE_HEIGHT));
        assert!(title.measured, "the title wraps at the paragraphs' measure");
        for heading in [section, deeper, look(6)] {
            assert_eq!((heading.size, heading.line_height), (text::BODY, layout::PREVIEW_LINE_HEIGHT));
        }
        assert!(!title.secondary && !section.secondary && deeper.secondary, "what is deeper is quieter");
        assert!(title.space.0 > section.space.0 && section.space.0 > deeper.space.0, "less room as they go deeper");
    }
}
