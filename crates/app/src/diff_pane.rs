//! The diff pane (`mockups/atelier-review.html`; decisions.md §9, revamp item 5): what a task
//! changed on its branch, a section per file, its header then its hunks line by line while it is
//! open. Read off the UI thread, read again as the task's code moves; only the rows in view laid
//! out (`core::diff::rows`).

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use atelier_core::diff::{self, FileDiff, Kind, Line, Row};
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Entity, FocusHandle, Focusable, ListAlignment, ListState, SharedString, Subscription, Task,
    WeakEntity, Window, div, list, px,
};

use crate::code_model::CodeModel;
use crate::pane;
use crate::theme::{colour, layout, text};

/// A task's changes as read: its branch and the one it is compared with, each changed file by the
/// path it is shown by (its repo's name in front among several).
pub struct Loaded {
    pub branch: String,
    pub base: Option<String>,
    pub files: Vec<Changed>,
    /// Why some or all could not be read.
    pub trouble: Option<String>,
}

pub struct Changed {
    pub shown: String,
    pub diff: FileDiff,
}

/// How the pane reads its task's changes: git, so off the UI thread, each time.
pub type Load = Arc<dyn Fn() -> Loaded + Send + Sync>;

pub struct DiffPane {
    load: Load,
    loaded: Option<Loaded>,
    /// Files closed, by the path they are shown by: kept as the diff is read again.
    closed: HashSet<String>,
    rows: Rc<Vec<Row>>,
    list: ListState,
    /// In a strip of tabs, which says what its header would.
    in_strip: bool,
    focus: FocusHandle,
    _reading: Option<Task<()>>,
    _follow: Option<Subscription>,
}

impl DiffPane {
    /// The pane, reading by `load`, and again each time `code` (the vault's code state) moves.
    pub fn new(load: Load, code: Option<Entity<CodeModel>>, cx: &mut Context<Self>) -> DiffPane {
        let follow = code.map(|code| cx.observe(&code, |pane, _, cx| pane.read(cx)));
        let mut pane = DiffPane {
            load,
            loaded: None,
            closed: HashSet::new(),
            rows: Rc::new(Vec::new()),
            list: ListState::new(0, ListAlignment::Top, px(layout::LIST_OVERDRAW)),
            in_strip: false,
            focus: cx.focus_handle(),
            _reading: None,
            _follow: follow,
        };
        pane.read(cx);
        pane
    }

    /// Reads the changes again, off the UI thread, keeping what is closed.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let load = self.load.clone();
        let reading = cx.background_executor().spawn(async move { load() });
        self._reading = Some(cx.spawn(async move |pane, cx| {
            let loaded = reading.await;
            let _ = pane.update(cx, |pane, cx| {
                pane.loaded = Some(loaded);
                pane.lay_out(cx);
            });
        }));
    }

    #[cfg(test)]
    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    fn files(&self) -> &[Changed] {
        self.loaded.as_ref().map_or(&[], |loaded| &loaded.files)
    }

    /// The rows for what is read and open, laid out anew.
    fn lay_out(&mut self, cx: &mut Context<Self>) {
        let files: Vec<&FileDiff> = self.files().iter().map(|file| &file.diff).collect();
        let shown: Vec<&str> = self.files().iter().map(|file| file.shown.as_str()).collect();
        let rows = diff::rows(&files, &|at| !self.closed.contains(shown[at]));
        self.list = ListState::new(rows.len(), ListAlignment::Top, px(layout::LIST_OVERDRAW));
        self.rows = Rc::new(rows);
        cx.notify();
    }

    /// A file's header clicked: it opens, or closes.
    fn toggle(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(shown) = self.files().get(at).map(|file| file.shown.clone()) else { return };
        if !self.closed.remove(&shown) {
            self.closed.insert(shown);
        }
        self.lay_out(cx);
    }

    pub fn set_in_strip(&mut self, in_strip: bool, cx: &mut Context<Self>) {
        if in_strip != self.in_strip {
            self.in_strip = in_strip;
            cx.notify();
        }
    }

    /// What its tab shows: `diff · task/pane-layout ← main`.
    pub fn face(&self) -> pane::Face {
        let label = match self.loaded.as_ref() {
            Some(Loaded { branch, base: Some(base), .. }) => format!("diff \u{b7} {branch} \u{2190} {base}"),
            Some(Loaded { branch, base: None, .. }) => format!("diff \u{b7} {branch}"),
            None => "diff".to_string(),
        };
        pane::Face { label: label.into(), dot: None, unsaved: false }
    }

    /// What its header says at the right: nothing yet (since you looked comes with it).
    pub fn header_right_element(&self) -> Option<AnyElement> {
        None
    }
}

/// What drawing a row needs, shared by the list's rows.
struct Drawn {
    rows: Rc<Vec<Row>>,
    files: Rc<Vec<Shown>>,
    footer: SharedString,
    pane: WeakEntity<DiffPane>,
}

/// A file as its rows draw it.
struct Shown {
    path: SharedString,
    counts: SharedString,
    open: bool,
    said: Option<SharedString>,
    diff: FileDiff,
}

impl Focusable for DiffPane {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DiffPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = (!self.in_strip).then(|| pane::header().child(self.face().label));
        let files: Vec<Shown> = self
            .files()
            .iter()
            .map(|file| Shown {
                path: file.shown.clone().into(),
                counts: counts(&file.diff).into(),
                open: !self.closed.contains(&file.shown),
                said: diff::said(&file.diff).map(SharedString::from),
                diff: file.diff.clone(),
            })
            .collect();
        let (added, removed) =
            self.files().iter().map(|file| file.diff.counts()).fold((0, 0), |(a, r), (fa, fr)| (a + fa, r + fr));
        let footer = format!(
            "{} \u{b7} {} on the branch",
            atelier_core::words::count(files.len(), "file"),
            atelier_core::changes::counts_words(Some(added), Some(removed))
        );
        let body = match &self.loaded {
            None => said("diff-reading", "reading the branch\u{2026}".into(), false),
            Some(loaded) if loaded.files.is_empty() => {
                let words = loaded.trouble.clone().unwrap_or_else(|| "nothing changed on the branch".into());
                said("diff-empty", words, loaded.trouble.is_some())
            }
            Some(_) => {
                let drawn = Rc::new(Drawn {
                    rows: self.rows.clone(),
                    files: Rc::new(files),
                    footer: footer.into(),
                    pane: cx.entity().downgrade(),
                });
                list(self.list.clone(), move |ix, _, _| row(&drawn, ix)).flex_1().size_full().into_any_element()
            }
        };
        div()
            .id("diff-pane")
            .debug_selector(|| "diff-pane".into())
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(text::META))
            .text_color(colour::TEXT)
            .children(header)
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
    }
}

/// What the pane says in place of its files: reading, nothing changed, or why it cannot read.
fn said(selector: &'static str, words: String, failed: bool) -> AnyElement {
    let (pad_y, pad_x) = layout::DIFF_FOOTER_PAD;
    div()
        .debug_selector(move || selector.into())
        .py(px(pad_y))
        .px(px(pad_x))
        .text_color(if failed { colour::FAILED } else { colour::TEXT_SECONDARY })
        .child(words)
        .into_any_element()
}

/// A file's counts as its header says them: `+7 −1`.
fn counts(file: &FileDiff) -> String {
    let (added, removed) = file.counts();
    atelier_core::changes::counts_words(Some(added), Some(removed))
}

/// The row at `ix`.
fn row(drawn: &Drawn, ix: usize) -> AnyElement {
    let Some(&row) = drawn.rows.get(ix) else { return div().into_any_element() };
    match row {
        Row::File(at) => file_header(drawn, at),
        Row::Said(at) => {
            let words = drawn.files[at].said.clone().unwrap_or_default();
            let (pad_y, pad_x) = layout::DIFF_HUNK_PAD;
            div()
                .debug_selector(move || format!("diff-said-{at}"))
                .py(px(pad_y))
                .px(px(pad_x))
                .border_b(px(layout::HAIRLINE))
                .border_color(colour::HAIRLINE)
                .text_color(colour::TEXT_SECONDARY)
                .child(words)
                .into_any_element()
        }
        Row::Hunk(at, hunk) => {
            let section = &drawn.files[at].diff.hunks[hunk].section;
            let (pad_y, pad_x) = layout::DIFF_HUNK_PAD;
            div()
                .debug_selector(move || format!("diff-hunk-{at}-{hunk}"))
                .py(px(pad_y))
                .px(px(pad_x))
                .bg(colour::DIFF_HUNK)
                .text_color(colour::TEXT_SECONDARY)
                .child(format!("@@ {section}").trim_end().to_string())
                .into_any_element()
        }
        Row::Line(at, hunk, line) => {
            line_row(&drawn.files[at].diff.hunks[hunk].lines[line], format!("diff-line-{at}-{hunk}-{line}"))
        }
        Row::Footer => {
            let (pad_y, pad_x) = layout::DIFF_FOOTER_PAD;
            div()
                .debug_selector(|| "diff-footer".into())
                .py(px(pad_y))
                .px(px(pad_x))
                .text_color(colour::TEXT_SECONDARY)
                .child(drawn.footer.clone())
                .into_any_element()
        }
    }
}

/// A file's header: `▾ src/space/layout.rs   +7 −1`, a click opening or closing it.
fn file_header(drawn: &Drawn, at: usize) -> AnyElement {
    let file = &drawn.files[at];
    let pane = drawn.pane.clone();
    let (pad_y, pad_x) = layout::DIFF_FILE_PAD;
    div()
        .id(("diff-file", at))
        .debug_selector(move || format!("diff-file-{at}"))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(layout::DIFF_FILE_GAP))
        .py(px(pad_y))
        .px(px(pad_x))
        .border_b(px(layout::HAIRLINE))
        .border_color(colour::HAIRLINE)
        .on_click(move |_, _, cx| {
            let _ = pane.update(cx, |pane, cx| pane.toggle(at, cx));
        })
        .child(div().text_color(colour::TEXT_SECONDARY).child(if file.open { "\u{25be}" } else { "\u{25b8}" }))
        .child(div().min_w_0().truncate().child(file.path.clone()))
        .child(div().ml_auto().flex_none().text_color(colour::TEXT_SECONDARY).child(file.counts.clone()))
        .into_any_element()
}

/// A line: its number (the new side's, a removed line's old one), `+` / `−`, its text, on the
/// added or removed ground.
fn line_row(line: &Line, selector: String) -> AnyElement {
    let (ground, sign, text_colour) = match line.kind {
        Kind::Added => (Some(colour::DIFF_ADDED), "+", colour::TEXT),
        Kind::Removed => (Some(colour::DIFF_REMOVED), "\u{2212}", colour::DIFF_REMOVED_TEXT),
        Kind::Context => (None, " ", colour::TEXT),
    };
    let number = line.new.or(line.old).map(|number| number.to_string()).unwrap_or_default();
    div()
        .debug_selector(move || selector)
        .h(px(layout::DIFF_LINE_HEIGHT))
        .flex()
        .items_center()
        .when_some(ground, |row, ground| row.bg(ground))
        .child(
            div()
                .flex_none()
                .w(px(layout::DIFF_NUMBER_WIDTH))
                .pr(px(layout::DIFF_NUMBER_PAD))
                .flex()
                .justify_end()
                .text_color(colour::QUIET)
                .child(number),
        )
        .child(div().flex_none().w(px(layout::DIFF_SIGN_WIDTH)).text_color(colour::TEXT_SECONDARY).child(sign))
        .child(div().flex_1().min_w_0().whitespace_nowrap().text_color(text_colour).child(line.text.clone()))
        .into_any_element()
}

/// A changed file's path as the pane shows it: its repo's name in front among several.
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
