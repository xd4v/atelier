//! `cargo xtask mockups`: the mockups served on this Mac, each page with the comment tool in it,
//! reloaded as its file changes. What a request asks for, a page with the tool and the index are
//! decided here, from text alone; `serve` does the sockets and the disk.

pub mod notes;
pub mod serve;

/// What a request asks for, from its request line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// `/`: every mockup, by its title.
    Index,
    /// A mockup, its path under `mockups/`: served with the comment tool.
    Page(String),
    /// Any other file under `mockups/` (a style sheet, an image), as it is.
    File(String),
    /// One of the app's fonts, by its file name in `crates/app/assets/fonts/`.
    Font(String),
    /// The comment tool's script or style sheet.
    Tool(&'static str),
    /// The changes pushed to the pages (server-sent events).
    Events,
    /// `GET /__feedback`: every note.
    Notes,
    /// `POST /__feedback`: a new note.
    AddNote,
    /// `POST /__feedback/reply`: an answer on a note's thread.
    Reply,
    /// `DELETE /__feedback?id=`: a note resolved.
    Resolve(String),
    NotFound,
}

/// Where the app's fonts are, from the workspace's root; served at the same path, so a mockup's
/// `../crates/app/assets/fonts/` finds them opened from Finder or from the server alike.
pub const FONTS: &str = "crates/app/assets/fonts";

/// The comment tool's files, served under `/__tool/`.
pub const TOOL_FILES: [&str; 2] = ["feedback.js", "feedback.css"];

/// What the request line `line` (`GET /oyez-board.html HTTP/1.1`) asks for. A path that leaves
/// `mockups/`, or names a hidden file (the notes), is not found.
pub fn route(line: &str) -> Route {
    let mut words = line.split(' ');
    let (Some(method), Some(target)) = (words.next(), words.next()) else { return Route::NotFound };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let Some(path) = path.strip_prefix('/').and_then(unescape) else { return Route::NotFound };
    match (method, path.as_str()) {
        ("GET", "") => Route::Index,
        ("GET", "__events") => Route::Events,
        ("GET", "__feedback") => Route::Notes,
        ("POST", "__feedback") => Route::AddNote,
        ("POST", "__feedback/reply") => Route::Reply,
        ("DELETE", "__feedback") => Route::Resolve(
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix("id="))
                .and_then(|id| unescape(&id.replace('+', " ")))
                .unwrap_or_default(),
        ),
        ("GET", path) => {
            if !path.split('/').all(|step| !step.is_empty() && !step.starts_with('.')) {
                return Route::NotFound;
            }
            if let Some(tool) = path.strip_prefix("__tool/") {
                return TOOL_FILES.iter().find(|file| **file == tool).map_or(Route::NotFound, |file| Route::Tool(file));
            }
            if let Some(rest) = path.strip_prefix("crates/") {
                return match rest.strip_prefix("app/assets/fonts/") {
                    Some(font) if !font.contains('/') => Route::Font(font.to_string()),
                    _ => Route::NotFound,
                };
            }
            if path.ends_with(".html") { Route::Page(path.to_string()) } else { Route::File(path.to_string()) }
        }
        _ => Route::NotFound,
    }
}

/// The comment tool, as a page asks for it.
pub const TOOL_TAGS: &str =
    r#"<link rel="stylesheet" href="/__tool/feedback.css"><script src="/__tool/feedback.js"></script>"#;

/// `page` with the comment tool before its last `</body>`, or at its end when it has none; the
/// file on disk never has it.
pub fn inject(page: &str) -> String {
    let at = page.to_ascii_lowercase().rfind("</body>").unwrap_or(page.len());
    format!("{}{TOOL_TAGS}{}", &page[..at], &page[at..])
}

/// A mockup as the index lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mockup {
    /// Its path under `mockups/`.
    pub file: String,
    /// Its `<title>`, if it has one.
    pub title: Option<String>,
    /// Its notes not resolved yet.
    pub notes: usize,
}

/// The words of `page`'s `<title>`, as a browser shows them; `None` without one.
pub fn title_of(page: &str) -> Option<String> {
    let lower = page.to_ascii_lowercase();
    let open = lower.find("<title>")? + "<title>".len();
    let close = open + lower[open..].find("</title>")?;
    let words = page[open..close].split_whitespace().collect::<Vec<_>>().join(" ");
    let words = [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")]
        .iter()
        .fold(words, |words, (entity, char)| words.replace(entity, char));
    (!words.is_empty()).then_some(words)
}

/// The page at `/`: each mockup by its title (its file, without one), in the order of their files,
/// with its open notes counted, and each of `problems` (what could not be read) said above them.
/// It follows the changes as the mockups do.
pub fn index(mockups: &[Mockup], problems: &[String]) -> String {
    let mut mockups: Vec<&Mockup> = mockups.iter().collect();
    mockups.sort_by(|a, b| a.file.cmp(&b.file));
    let rows: String = mockups
        .iter()
        .map(|mockup| {
            let notes = match mockup.notes {
                0 => String::new(),
                1 => "<span>1 note</span>".to_string(),
                n => format!("<span>{n} notes</span>"),
            };
            let title = mockup.title.as_deref().unwrap_or(&mockup.file);
            format!("<li><a href=\"/{}\">{}</a>{notes}</li>\n", escape_path(&mockup.file), escape_html(title))
        })
        .collect();
    let problems: String =
        problems.iter().map(|problem| format!("<p class=\"failed\">{}</p>\n", escape_html(problem))).collect();
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>oyez · mockups</title>
<link rel="stylesheet" href="/tokens.css">
<style>
body{{margin:0;background:var(--ground);color:var(--text);font-family:var(--family);font-size:var(--body);line-height:var(--line-height);-webkit-font-smoothing:antialiased}}
main{{max-width:720px;padding:var(--s48)}}
h1{{margin:0;padding-bottom:var(--s8);border-bottom:1px solid var(--hairline);display:flex;gap:var(--s8);font-size:var(--meta);font-weight:400;color:var(--text-secondary)}}
ul{{margin:0;padding:0;list-style:none}}
li{{display:flex;gap:var(--s16);padding:var(--s8) 0;border-bottom:1px solid var(--hairline)}}
a{{color:var(--text);text-decoration:none}}a:hover{{color:var(--you)}}
li span{{margin-left:auto;font-size:var(--meta);color:var(--text-secondary)}}
.failed{{margin:0 0 var(--s16);font-size:var(--meta);color:var(--failed)}}
</style>
</head>
<body data-mockups="index">
<main>
{problems}<h1>mockups<span>{}</span></h1>
<ul>
{rows}</ul>
</main>
{TOOL_TAGS}</body>
</html>
"#,
        mockups.len()
    )
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `path` as a URL's path: what is not plain in one escaped, its `/` kept.
pub(crate) fn escape_path(path: &str) -> String {
    path.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The notes' file, in `mockups/` (git ignores it).
pub const NOTES: &str = ".comments.json";

/// What a change under `mockups/` tells the pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A file changed, its path under `mockups/`: its page reloads, and every page for a file
    /// that is not a page (a style sheet, an image).
    Reload(String),
    /// The notes changed: the pages draw them again.
    Notes,
}

/// What a change to `path` (under `mockups/`) tells the pages; nothing for a hidden file (the
/// notes' being written, an editor's).
pub fn change_of(path: &str) -> Option<Change> {
    if path == NOTES {
        return Some(Change::Notes);
    }
    let hidden = path.split('/').any(|step| step.is_empty() || step.starts_with('.'));
    (!hidden).then(|| Change::Reload(path.to_string()))
}

/// What a batch of changed `paths` tells the pages, each change once: the system tells a file
/// renamed over another (the notes, written whole) more than once in a batch.
pub fn batch(paths: &[&str]) -> Vec<Change> {
    let mut changes = Vec::new();
    for change in paths.iter().filter_map(|path| change_of(path)) {
        if !changes.contains(&change) {
            changes.push(change);
        }
    }
    changes
}

/// `change` as the pages are sent it (a server-sent event).
pub fn event(change: &Change) -> String {
    match change {
        Change::Reload(file) => format!("event: reload\ndata: {file}\n\n"),
        Change::Notes => "event: notes\ndata: \n\n".to_string(),
    }
}

/// The type a file is sent as, from its extension.
pub fn content_type(path: &str) -> &'static str {
    let extension = path.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ttf" => "font/ttf",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// `text` with its `%XX` escapes read, or `None` when they do not make UTF-8.
fn unescape(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_line_routes_to_what_it_asks_for() {
        assert_eq!(route("GET / HTTP/1.1"), Route::Index);
        assert_eq!(route("GET /oyez-board.html HTTP/1.1"), Route::Page("oyez-board.html".into()));
        assert_eq!(route("GET /oyez-board.html?x=1 HTTP/1.1"), Route::Page("oyez-board.html".into()));
        assert_eq!(route("GET /tokens.css HTTP/1.1"), Route::File("tokens.css".into()));
        assert_eq!(route("GET /avatars/david.jpg HTTP/1.1"), Route::File("avatars/david.jpg".into()));
        assert_eq!(
            route("GET /crates/app/assets/fonts/JetBrainsMono-Regular.ttf HTTP/1.1"),
            Route::Font("JetBrainsMono-Regular.ttf".into())
        );
        assert_eq!(route("GET /__tool/feedback.js HTTP/1.1"), Route::Tool("feedback.js"));
        assert_eq!(route("GET /__tool/feedback.css HTTP/1.1"), Route::Tool("feedback.css"));
        assert_eq!(route("GET /__events HTTP/1.1"), Route::Events);
        assert_eq!(route("GET /__feedback HTTP/1.1"), Route::Notes);
        assert_eq!(route("POST /__feedback HTTP/1.1"), Route::AddNote);
        assert_eq!(route("POST /__feedback/reply HTTP/1.1"), Route::Reply);
        assert_eq!(route("DELETE /__feedback?id=mj3k2a HTTP/1.1"), Route::Resolve("mj3k2a".into()));
    }

    #[test]
    fn a_path_is_read_with_its_escapes() {
        assert_eq!(route("GET /a%20b.html HTTP/1.1"), Route::Page("a b.html".into()));
        assert_eq!(route("DELETE /__feedback?x=1&id=a%2Bb HTTP/1.1"), Route::Resolve("a+b".into()));
    }

    #[test]
    fn nothing_outside_the_mockups_or_hidden_is_served() {
        for line in [
            "GET /../Cargo.toml HTTP/1.1",
            "GET /%2e%2e/Cargo.toml HTTP/1.1",
            "GET /avatars/../../Cargo.toml HTTP/1.1",
            "GET /.comments.json HTTP/1.1",
            "GET /crates/app/assets/fonts/../../src/theme.rs HTTP/1.1",
            "GET /crates/app/src/theme.rs HTTP/1.1",
            "GET /__tool/other.js HTTP/1.1",
            "GET /%ff.html HTTP/1.1",
        ] {
            assert_eq!(route(line), Route::NotFound, "{line}");
        }
    }

    #[test]
    fn what_is_not_a_request_it_knows_is_not_found() {
        for line in [
            "",
            "GET",
            "PUT /__feedback HTTP/1.1",
            "POST /oyez-board.html HTTP/1.1",
            "DELETE /oyez-board.html HTTP/1.1",
            "GET oyez-board.html HTTP/1.1",
        ] {
            assert_eq!(route(line), Route::NotFound, "{line:?}");
        }
    }

    #[test]
    fn the_tool_goes_before_the_page_s_end() {
        let page = "<html><body><p>a</p></body>\n</html>\n";
        assert_eq!(inject(page), format!("<html><body><p>a</p>{TOOL_TAGS}</body>\n</html>\n"));
    }

    #[test]
    fn the_tool_goes_before_the_last_end_in_any_case() {
        let page = "<body><pre>&lt;/body&gt; </body></pre></BODY>";
        assert_eq!(inject(page), format!("<body><pre>&lt;/body&gt; </body></pre>{TOOL_TAGS}</BODY>"));
    }

    #[test]
    fn a_page_without_an_end_has_the_tool_at_its_end() {
        assert_eq!(inject("<p>a</p>"), format!("<p>a</p>{TOOL_TAGS}"));
    }

    #[test]
    fn a_mockup_is_called_by_its_title() {
        assert_eq!(title_of("<head><title>oyez · board</title>"), Some("oyez · board".into()));
        assert_eq!(title_of("<TITLE>\n  oyez · tabs\n</TITLE>"), Some("oyez · tabs".into()));
        assert_eq!(title_of("<title>a &amp; b</title>"), Some("a & b".into()), "read as the browser reads it");
        assert_eq!(title_of("<title></title>"), None);
        assert_eq!(title_of("<title>never closed"), None);
        assert_eq!(title_of("<p>no title</p>"), None);
    }

    fn mockup(file: &str, title: Option<&str>, notes: usize) -> Mockup {
        Mockup { file: file.into(), title: title.map(Into::into), notes }
    }

    #[test]
    fn the_index_links_each_mockup_by_its_title_in_order() {
        let page = index(&[mockup("oyez-tabs.html", Some("oyez · tabs"), 0), mockup("oyez-board.html", None, 0)], &[]);
        let board = page
            .find(r#"<a href="/oyez-board.html">oyez-board.html</a>"#)
            .expect("a mockup without a title, by its file");
        let tabs = page.find(r#"<a href="/oyez-tabs.html">oyez · tabs</a>"#).expect("a mockup by its title");
        assert!(board < tabs, "in the order of their files");
        assert!(page.contains(TOOL_TAGS), "the index follows the changes too");
    }

    #[test]
    fn the_index_counts_each_mockup_s_open_notes() {
        let page = index(
            &[mockup("a.html", Some("a"), 1), mockup("b.html", Some("b"), 3), mockup("c.html", Some("c"), 0)],
            &[],
        );
        assert!(page.contains("1 note<"), "{page}");
        assert!(page.contains("3 notes<"), "{page}");
        assert_eq!(page.matches(" note").count(), 2, "none said for a mockup without: {page}");
    }

    #[test]
    fn the_index_says_what_it_could_not_read() {
        let page = index(&[], &["mockups/.comments.json: not a list of notes".into()]);
        assert!(page.contains(r#"<p class="failed">mockups/.comments.json: not a list of notes</p>"#), "{page}");
        assert!(!index(&[], &[]).contains(r#"<p class="failed">"#));
    }

    #[test]
    fn the_index_escapes_what_it_writes() {
        let page = index(&[mockup("a b&.html", Some("<b>&"), 0)], &[]);
        assert!(page.contains(r#"<a href="/a%20b%26.html">&lt;b&gt;&amp;</a>"#), "{page}");
    }

    #[test]
    fn a_change_reloads_its_file_and_the_notes_redraw() {
        assert_eq!(change_of("oyez-board.html"), Some(Change::Reload("oyez-board.html".into())));
        assert_eq!(change_of("avatars/david.jpg"), Some(Change::Reload("avatars/david.jpg".into())));
        assert_eq!(change_of(NOTES), Some(Change::Notes));
    }

    #[test]
    fn a_hidden_file_changing_changes_nothing() {
        assert_eq!(change_of(".comments.json.4242-1.oyez-tmp"), None, "the notes' file being written");
        assert_eq!(change_of(".DS_Store"), None);
        assert_eq!(change_of("avatars/.x.swp"), None);
        assert_eq!(change_of(""), None, "the folder itself");
    }

    #[test]
    fn a_batch_tells_each_change_once() {
        // The notes written: their temp file, then the rename, told twice by the system.
        let paths = [".comments.json.4242-1.oyez-tmp", NOTES, NOTES, "a.html", "a.html", "b.html"];
        assert_eq!(batch(&paths), [Change::Notes, Change::Reload("a.html".into()), Change::Reload("b.html".into())]);
    }

    #[test]
    fn a_change_is_pushed_as_an_event() {
        assert_eq!(event(&Change::Reload("oyez-board.html".into())), "event: reload\ndata: oyez-board.html\n\n");
        assert_eq!(event(&Change::Notes), "event: notes\ndata: \n\n");
    }

    #[test]
    fn a_file_is_sent_as_what_it_is() {
        assert_eq!(content_type("tokens.css"), "text/css; charset=utf-8");
        assert_eq!(content_type("avatars/david.jpg"), "image/jpeg");
        assert_eq!(content_type("avatars/marie.PNG"), "image/png");
        assert_eq!(content_type("x.svg"), "image/svg+xml");
        assert_eq!(content_type("JetBrainsMono-Regular.ttf"), "font/ttf");
        assert_eq!(content_type("notes.txt"), "application/octet-stream");
    }

    #[test]
    fn resolving_without_an_id_names_none() {
        assert_eq!(route("DELETE /__feedback HTTP/1.1"), Route::Resolve(String::new()));
    }
}
