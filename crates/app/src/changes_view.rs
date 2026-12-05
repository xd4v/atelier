//! A task's changes (M5.8, `mockups/atelier-diff-all.html`, `atelier-diff-file.html`,
//! `atelier-diff-split.html`, `docs/plans/calm-board-sign-off-diff.md`): at the left, its files;
//! at the right, each as a card, unified or split, unchanged lines folded. Read off the UI thread,
//! laid out as `core::diff::items` says, only the rows in view drawn.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use atelier_core::diff::{self, FileDiff, Item, Kind, Line, Row, SplitRow};
use atelier_core::task::TaskId;
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, ListAlignment, ListState, SharedString,
    Task, WeakEntity, Window, div, list, pattern_slash, px,
};

use crate::theme::{colour, layout, text};

/// A task's changes as read: its commits ahead, and each changed file with the worktree it is in
/// and the path it is shown by (its repo's name in front among several).
pub struct Loaded {
    pub commits: u64,
    pub files: Vec<Changed>,
    /// Why some or all could not be read.
    pub trouble: Option<String>,
    /// Split, as you left it last (`.atelier/changes.json`).
    pub split: bool,
}

pub struct Changed {
    pub worktree: PathBuf,
    pub shown: String,
    pub diff: FileDiff,
}

/// What the view asks of the window: another file, or every file (`None`), or back.
pub enum ChangesEvent {
    Show(Option<String>),
    Back,
    /// Unified or split chosen: kept for next time.
    Split(bool),
}

impl EventEmitter<ChangesEvent> for ChangesView {}

pub struct ChangesView {
    loaded: Option<Loaded>,
    split: bool,
    /// The file shown alone, by the path it is shown by; `None`: every file.
    only: Option<String>,
    /// Folds opened (a file, where on the new side it starts), and each file's text once read.
    opened: HashSet<(usize, u32)>,
    texts: HashMap<usize, Arc<Vec<String>>>,
    items: Rc<Vec<Item>>,
    list: ListState,
    focus: FocusHandle,
    _load: Option<Task<()>>,
}

impl ChangesView {
    /// `task`'s changes, `only` one file of them, read by `load` off the UI thread.
    pub fn new(
        task: TaskId,
        only: Option<String>,
        load: impl FnOnce() -> Loaded + Send + 'static,
        cx: &mut Context<Self>,
    ) -> ChangesView {
        let _ = task;
        let mut view = ChangesView {
            loaded: None,
            split: false,
            only,
            opened: HashSet::new(),
            texts: HashMap::new(),
            items: Rc::new(Vec::new()),
            list: ListState::new(0, ListAlignment::Top, px(layout::LIST_OVERDRAW)),
            focus: cx.focus_handle(),
            _load: None,
        };
        view.reload(load, cx);
        view
    }

    /// Reads the changes again (the task's code moved), keeping what is opened and chosen.
    pub fn reload(&mut self, load: impl FnOnce() -> Loaded + Send + 'static, cx: &mut Context<Self>) {
        let reading = cx.background_executor().spawn(async move { load() });
        self._load = Some(cx.spawn(async move |view, cx| {
            let loaded = reading.await;
            let _ = view.update(cx, |view, cx| {
                if view.loaded.is_none() {
                    view.split = loaded.split;
                }
                view.texts.clear();
                view.loaded = Some(loaded);
                view.lay_out(cx);
            });
        }));
    }

    #[cfg(test)]
    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    /// How many items it lays out, for tests.
    #[cfg(test)]
    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    /// Shows `only` that file, or every file.
    pub fn show(&mut self, only: Option<String>, cx: &mut Context<Self>) {
        if self.only != only {
            self.only = only;
            self.lay_out(cx);
        }
    }

    fn files(&self) -> &[Changed] {
        self.loaded.as_ref().map_or(&[], |loaded| loaded.files.as_slice())
    }

    fn only_index(&self) -> Option<usize> {
        let only = self.only.as_ref()?;
        self.files().iter().position(|file| file.shown == *only)
    }

    /// The items again, from the files, unified or split, one or all, the folds opened.
    fn lay_out(&mut self, cx: &mut Context<Self>) {
        let diffs: Vec<FileDiff> = self.files().iter().map(|file| file.diff.clone()).collect();
        let (opened, texts) = (&self.opened, &self.texts);
        let unfold = |file: usize, new_from: u32| -> Option<Arc<Vec<String>>> {
            opened.contains(&(file, new_from)).then(|| texts.get(&file).cloned()).flatten()
        };
        let items = diff::items(&diffs, self.split, self.only_index(), &unfold);
        self.list = ListState::new(items.len(), ListAlignment::Top, px(layout::LIST_OVERDRAW));
        self.items = Rc::new(items);
        cx.notify();
    }

    /// A fold clicked: its lines, read from the file as it is now (off the UI thread, once).
    fn open_fold(&mut self, file: usize, new_from: u32, cx: &mut Context<Self>) {
        self.opened.insert((file, new_from));
        if self.texts.contains_key(&file) {
            return self.lay_out(cx);
        }
        let Some(changed) = self.files().get(file) else { return };
        let path = changed.worktree.join(&changed.diff.path);
        let reading = cx.background_executor().spawn(async move {
            let text =
                std::fs::read(&path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
            Arc::new(text.lines().map(String::from).collect::<Vec<_>>())
        });
        cx.spawn(async move |view, cx| {
            let text = reading.await;
            let _ = view.update(cx, |view, cx| {
                view.texts.insert(file, text);
                view.lay_out(cx);
            });
        })
        .detach();
    }

    fn toggle_split(&mut self, cx: &mut Context<Self>) {
        self.split = !self.split;
        cx.emit(ChangesEvent::Split(self.split));
        self.lay_out(cx);
    }

    /// ↑ / ↓: the file before or after, `all files` first.
    fn step_file(&mut self, by: isize, cx: &mut Context<Self>) {
        let names: Vec<Option<String>> =
            std::iter::once(None).chain(self.files().iter().map(|file| Some(file.shown.clone()))).collect();
        let at = names.iter().position(|name| *name == self.only).unwrap_or(0);
        let next = at.saturating_add_signed(by).min(names.len().saturating_sub(1));
        if next != at {
            cx.emit(ChangesEvent::Show(names[next].clone()));
        }
    }

    /// n / p: the next or the previous change, from the top of what shows.
    fn step_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (_, changes) = diff::starts(&self.items);
        let top = self.list.logical_scroll_top().item_ix;
        let next = match forward {
            true => changes.into_iter().find(|at| *at > top),
            false => changes.into_iter().rev().find(|at| *at < top),
        };
        if let Some(at) = next {
            self.list.scroll_to_reveal_item(at);
            self.list.scroll_to(gpui::ListOffset { item_ix: at, offset_in_item: px(0.) });
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.number_of_modifiers() > 0 {
            return;
        }
        match event.keystroke.key.as_str() {
            "up" => self.step_file(-1, cx),
            "down" => self.step_file(1, cx),
            "n" => self.step_change(true, cx),
            "p" => self.step_change(false, cx),
            "s" => self.toggle_split(cx),
            "escape" => cx.emit(ChangesEvent::Back),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The files at the left: `changes · 2 commits`, `all files`, each file by name, then unified
    /// or split, and the keys.
    fn file_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let commits = self.loaded.as_ref().map_or(0, |loaded| loaded.commits);
        let (added, removed) =
            self.files().iter().map(|file| file.diff.counts()).fold((0, 0), |(a, r), (fa, fr)| (a + fa, r + fr));
        let entry = |selector: String, name: String, says: String, on: bool| {
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .flex()
                .gap(px(layout::KV_GAP))
                .py(px(layout::MENU_ITEM_PAD.0))
                .px(px(layout::MENU_ITEM_PAD.1))
                .rounded(px(layout::RADIUS))
                .cursor_pointer()
                .when(on, |entry| entry.bg(colour::SELECTED))
                .hover(|entry| entry.bg(colour::SELECTED))
                .child(div().min_w_0().truncate().child(name))
                .child(div().ml_auto().flex_none().text_color(colour::TEXT_SECONDARY).child(says))
        };
        let all = entry(
            "changes-all".into(),
            "all files".into(),
            atelier_core::changes::counts_words(Some(added), Some(removed)),
            self.only.is_none(),
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChangesEvent::Show(None))));
        let files = self.files().iter().enumerate().map(|(at, file)| {
            let (_, name) = atelier_core::changes::file_parts(&file.shown);
            let shown = file.shown.clone();
            let on = self.only.as_deref() == Some(file.shown.as_str());
            entry(format!("changes-file-{at}"), name.to_string(), counts(&file.diff), on)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChangesEvent::Show(Some(shown.clone())))))
        });
        let mode = |selector: &'static str, name: &'static str, on: bool| {
            div()
                .id(selector)
                .debug_selector(move || selector.into())
                .py(px(layout::KV_PAD))
                .px(px(layout::MENU_ITEM_PAD.1))
                .rounded(px(layout::RADIUS))
                .cursor_pointer()
                .text_color(if on { colour::TEXT } else { colour::TEXT_SECONDARY })
                .when(on, |mode| mode.bg(colour::SELECTED))
                .hover(|mode| mode.text_color(colour::TEXT))
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.split != (name == "split") {
                        view.toggle_split(cx);
                    }
                }))
                .child(name)
        };
        let keys = ["\u{2191} \u{2193} file", "n p next change", "s unified or split", "esc back"];
        div()
            .w(px(layout::DIFF_LIST_WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(layout::KV_PAD))
            .text_size(px(text::META))
            .child(
                div()
                    .mb(px(layout::SECTION_LABEL_GAP))
                    .pb(px(layout::COLUMN_HEADER_PAD_BOTTOM))
                    .border_b(px(layout::HAIRLINE))
                    .border_color(colour::HAIRLINE)
                    .text_color(colour::TEXT_SECONDARY)
                    .child(format!("changes \u{b7} {}", atelier_core::words::count(commits, "commit"))),
            )
            .child(all)
            .child(div().h(px(layout::KV_PAD)))
            .children(files)
            .child(
                div()
                    .mt(px(layout::DIFF_CARD_GAP))
                    .flex()
                    .gap(px(layout::DOT_GAP))
                    .child(mode("changes-unified", "unified", !self.split))
                    .child(mode("changes-split", "split", self.split)),
            )
            .child(
                div()
                    .mt(px(layout::SECTION_LABEL_GAP))
                    .px(px(layout::MENU_ITEM_PAD.1))
                    .flex()
                    .flex_col()
                    .gap(px(layout::KV_PAD))
                    .text_color(colour::TEXT_SECONDARY)
                    .children(keys.into_iter().map(|key| div().child(key))),
            )
            .children(
                self.loaded
                    .as_ref()
                    .and_then(|loaded| loaded.trouble.clone())
                    .map(|trouble| div().mt(px(layout::SECTION_LABEL_GAP)).text_color(colour::FAILED).child(trouble)),
            )
            .into_any_element()
    }
}

/// A file's counts as its list entry and its header say them: `+12 −1`, `image`, `binary`.
fn counts(file: &FileDiff) -> String {
    match diff::said(file) {
        Some(_) if file.binary => match atelier_core::changes::is_picture(&file.path) {
            true => "image".into(),
            false => "binary".into(),
        },
        _ => {
            let (added, removed) = file.counts();
            atelier_core::changes::counts_words(Some(added), Some(removed))
        }
    }
}

impl Focusable for ChangesView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// What a row needs to be drawn, shared with the list's closure.
struct Drawn {
    items: Rc<Vec<Item>>,
    /// Each file's folder and name, its counts, and its place among those shown (`3 of 5`).
    heads: Rc<Vec<(String, String, String)>>,
    of: Option<(usize, usize)>,
    view: WeakEntity<ChangesView>,
}

impl Render for ChangesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let heads: Vec<(String, String, String)> = self
            .files()
            .iter()
            .map(|file| {
                let (folder, name) = atelier_core::changes::file_parts(&file.shown);
                (folder.to_string(), name.to_string(), counts(&file.diff))
            })
            .collect();
        let of = self.only_index().map(|at| (at + 1, self.files().len()));
        let drawn =
            Rc::new(Drawn { items: self.items.clone(), heads: Rc::new(heads), of, view: cx.entity().downgrade() });
        let rows = list(self.list.clone(), move |ix, _, _| item(&drawn, ix)).flex_1().h_full();
        let (pad_y, pad_x) = layout::DIFF_PAD;
        div()
            .id("changes-view")
            .debug_selector(|| "changes-view".into())
            .key_context("Changes")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .pt(px(pad_y))
            .px(px(pad_x))
            .flex()
            .gap(px(layout::DIFF_GAP))
            .text_size(px(text::META))
            .text_color(colour::TEXT)
            .child(self.file_list(cx))
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(rows))
    }
}

/// The item at `ix`: a card's header, a row, what a file says, a gap.
fn item(drawn: &Drawn, ix: usize) -> AnyElement {
    let Some(item) = drawn.items.get(ix) else { return div().into_any_element() };
    // A card's last row closes it: its border and its corners.
    let last = !matches!(drawn.items.get(ix + 1), Some(Item::Line(..) | Item::Pair(..) | Item::Said(..)));
    let body = |row: gpui::Div| {
        row.border_l(px(layout::HAIRLINE)).border_r(px(layout::HAIRLINE)).border_color(colour::HAIRLINE).when(
            last,
            |row| {
                row.border_b(px(layout::HAIRLINE))
                    .rounded_bl(px(layout::DIFF_RADIUS))
                    .rounded_br(px(layout::DIFF_RADIUS))
                    .overflow_hidden()
            },
        )
    };
    match item {
        Item::Gap => div().h(px(layout::DIFF_CARD_GAP)).into_any_element(),
        Item::Header(file) => {
            let (folder, name, says) = drawn.heads.get(*file).cloned().unwrap_or_default();
            let selector = format!("diff-header-{file}");
            div()
                .debug_selector(move || selector)
                .h(px(layout::DIFF_HEADER_HEIGHT))
                .px(px(layout::DIFF_HEADER_PAD_X))
                .flex()
                .items_center()
                .gap(px(layout::KV_GAP))
                .bg(colour::SHEET)
                .border(px(layout::HAIRLINE))
                .border_color(colour::HAIRLINE)
                .rounded_tl(px(layout::DIFF_RADIUS))
                .rounded_tr(px(layout::DIFF_RADIUS))
                .child(div().flex().min_w_0().child(div().text_color(colour::TEXT_SECONDARY).child(folder)).child(name))
                .children(drawn.of.map(|(at, of)| {
                    div()
                        .debug_selector(|| "changes-of".into())
                        .text_color(colour::TEXT_SECONDARY)
                        .child(format!("{at} of {of}"))
                }))
                .child(div().ml_auto().text_color(colour::TEXT_SECONDARY).child(says))
                .into_any_element()
        }
        Item::Said(_, words) => body(
            div()
                .px(px(layout::DIFF_HEADER_PAD_X))
                .py(px(layout::ROW_PAD))
                .text_color(colour::TEXT_SECONDARY)
                .child(words.clone()),
        )
        .into_any_element(),
        Item::Line(file, Row::Fold { hidden, new_from, .. })
        | Item::Pair(file, SplitRow::Fold { hidden, new_from, .. }) => {
            let (file, new_from, view) = (*file, *new_from, drawn.view.clone());
            let selector = format!("diff-fold-{ix}");
            body(
                div()
                    .h(px(layout::DIFF_LINE_HEIGHT + 2. * layout::KV_PAD))
                    .pl(px(layout::DIFF_FOLD_INSET))
                    .flex()
                    .items_center()
                    .bg(colour::DIFF_FOLD)
                    .border_t(px(layout::HAIRLINE))
                    .border_b(px(layout::HAIRLINE))
                    .text_color(colour::TEXT_SECONDARY),
            )
            .id(ix)
            .debug_selector(move || selector)
            .cursor_pointer()
            .hover(|fold| fold.text_color(colour::TEXT))
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |view, cx| view.open_fold(file, new_from, cx));
            })
            .child(format!("\u{b7}\u{b7}\u{b7} {} unchanged lines", hidden))
            .into_any_element()
        }
        Item::Line(_, Row::Line(line)) => {
            let selector = format!("diff-row-{ix}");
            body(side(line, &[line.old, line.new])).debug_selector(move || selector).into_any_element()
        }
        Item::Pair(_, SplitRow::Pair(old, new)) => {
            let selector = format!("diff-pair-{ix}");
            let half = |line: &Option<Line>, left: bool| match line {
                Some(line) => side(line, &[if left { line.old } else { line.new }]),
                None => div().h(px(layout::DIFF_LINE_HEIGHT)).bg(pattern_slash(
                    colour::SHEET,
                    layout::DIFF_HATCH.0,
                    layout::DIFF_HATCH.1,
                )),
            };
            body(
                div()
                    .debug_selector(move || selector)
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .border_r(px(layout::HAIRLINE))
                            .border_color(colour::HAIRLINE)
                            .child(half(old, true)),
                    )
                    .child(div().flex_1().min_w_0().child(half(new, false))),
            )
            .into_any_element()
        }
    }
}

/// A line number, quiet, right-aligned in its column.
fn number(at: Option<u32>) -> gpui::Div {
    div()
        .w(px(layout::DIFF_NUMBER_WIDTH))
        .flex_none()
        .pr(px(layout::KV_GAP - 4.))
        .flex()
        .justify_end()
        .text_color(colour::QUIET)
        .child(at.map(|at| at.to_string()).unwrap_or_default())
}

/// A line drawn on its ground: its numbers (both for unified, its side's for split), its `+` or
/// `−`, its text, kept on one line.
fn side(line: &Line, numbers: &[Option<u32>]) -> gpui::Div {
    let (ground, tone, sign) = match line.kind {
        Kind::Added => (Some(colour::DIFF_ADDED), colour::TEXT, "+"),
        Kind::Removed => (Some(colour::DIFF_REMOVED), colour::DIFF_REMOVED_TEXT, "\u{2212}"),
        Kind::Context => (None, colour::TEXT_SECONDARY, ""),
    };
    let text = line.text.replace('\t', "    ");
    div()
        .h(px(layout::DIFF_LINE_HEIGHT))
        .flex()
        .items_center()
        .when_some(ground, |row, ground| row.bg(ground))
        .text_color(tone)
        .children(numbers.iter().map(|at| number(*at)))
        .child(div().w(px(layout::DIFF_SIGN_WIDTH)).flex_none().text_color(colour::TEXT).child(sign))
        .child(div().min_w_0().flex_1().truncate().child(SharedString::from(text)))
}

/// A changed file's path as the changes view shows it: its repo's name in front among several.
pub fn shown_path(repo: Option<&str>, path: &str) -> String {
    match repo {
        Some(repo) => format!("{}/{path}", repo.rsplit('/').next().unwrap_or(repo)),
        None => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_shown_by_its_path_its_repo_in_front_among_several() {
        assert_eq!(shown_path(None, "src/a.rs"), "src/a.rs");
        assert_eq!(shown_path(Some("github.com/org/api"), "src/a.rs"), "api/src/a.rs");
    }
}
