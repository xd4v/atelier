//! Assignees on cards (`atelier-board-calm`): a small circle at the card's top right, the
//! assignee's GitHub picture once loaded (`core::avatars`), their initial until then and without
//! one. Each user is loaded once a launch, off the UI thread; what is loaded is kept for the app.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use std::time::SystemTime;

use atelier_core::avatars;
use gpui::{App, Global, RenderImage};

use crate::images;

/// What a card shows of its assignee.
#[derive(Clone)]
pub enum Avatar {
    Picture(Arc<RenderImage>),
    Initial(char),
}

/// Fetches a picture's URL to a file: `core::avatars::fetch`, or a test's own.
pub type Fetch = Arc<dyn Fn(&str, &Path) -> Result<(), String> + Send + Sync>;

/// Where pictures come from: Atelier's folder on this Mac, and how they are fetched.
#[derive(Clone)]
pub struct Source {
    pub support: PathBuf,
    pub fetch: Fetch,
}

enum State {
    Loading,
    Ready(Arc<RenderImage>),
    /// None to be had this launch (offline, no such user): the initial stays.
    Missing,
}

#[derive(Default)]
struct Avatars {
    source: Option<Source>,
    by_handle: HashMap<String, State>,
}

impl Global for Avatars {}

/// Where pictures come from, in place of this Mac's folder and GitHub (tests).
#[cfg(test)]
pub fn set_source(source: Source, cx: &mut App) {
    cx.default_global::<Avatars>().source = Some(source);
}

/// What a card shows of `assignee`: their picture once loaded, else their initial; nothing
/// without an assignee. The first ask for a user starts loading their picture.
pub fn avatar(assignee: Option<&str>, cx: &mut App) -> Option<Avatar> {
    let assignee = assignee?;
    let initial = Avatar::Initial(avatars::initial(assignee)?);
    let Some(handle) = avatars::handle(assignee) else { return Some(initial) };
    let known = cx.default_global::<Avatars>();
    match known.by_handle.get(&handle) {
        Some(State::Ready(image)) => return Some(Avatar::Picture(image.clone())),
        Some(State::Loading | State::Missing) => return Some(initial),
        None => {}
    }
    known.by_handle.insert(handle.clone(), State::Loading);
    let source = known.source.clone().or_else(this_mac);
    let Some(source) = source else {
        known.by_handle.insert(handle, State::Missing);
        return Some(initial);
    };
    let renderer = cx.svg_renderer();
    let loading = cx.background_executor().spawn({
        let handle = handle.clone();
        async move {
            let fetch = |url: &str, to: &Path| (source.fetch)(url, to);
            let bytes = avatars::load(&source.support, &handle, SystemTime::now(), fetch).ok()?;
            let format = images::format_of(&bytes)?;
            images::decode(&bytes, format, renderer).map(|(image, _)| image)
        }
    });
    cx.spawn(async move |cx| {
        let image = loading.await;
        cx.update(|cx| {
            let state = image.map_or(State::Missing, State::Ready);
            cx.default_global::<Avatars>().by_handle.insert(handle, state);
            cx.refresh_windows();
        });
    })
    .detach();
    Some(initial)
}

/// This Mac's folder for Atelier, and GitHub through `curl`.
#[cfg(not(test))]
fn this_mac() -> Option<Source> {
    let support = atelier_core::settings::support_dir(&std::env::home_dir()?);
    Some(Source { support, fetch: Arc::new(avatars::fetch) })
}

/// A test never reaches the network nor this Mac's folder: none without its own source.
#[cfg(test)]
fn this_mac() -> Option<Source> {
    None
}
