//! The mockups' server: its sockets, its disk and its file watcher. A thread per connection, on
//! this Mac only (127.0.0.1); every page is sent what changes as it changes (server-sent events,
//! from the file watcher), never asked for again.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use oyez_core::json::Json;
use oyez_core::watch::Watcher;

use super::notes::{self, Notes, Refused};
use super::{Change, FONTS, Mockup, NOTES, Route};

/// The largest request body read: a note is a few hundred bytes.
const MAX_BODY: usize = 1 << 20;
/// The most read of a request's line and headers: a browser's are a few kilobytes.
const MAX_HEAD: u64 = 64 << 10;
/// How many events a page may fall behind before it is let go (it reconnects, and reloads).
const EVENTS_BEHIND: usize = 64;
/// How long a request may take to arrive: a connection that never sends one is let go.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The server while it runs: its address. Dropping it stops the watching; the server's threads
/// end with the process.
pub struct Server {
    pub addr: SocketAddr,
    _watcher: Watcher,
}

struct Shared {
    /// The workspace's root, and its `mockups/` (real paths, as the watcher names them).
    root: PathBuf,
    mockups: PathBuf,
    /// Held while the notes' file is read, changed and written, so no change is lost to another.
    notes: Mutex<()>,
    /// The pages following the changes.
    pages: Mutex<Vec<SyncSender<String>>>,
}

/// Serves `root`'s `mockups/` on `listener`, on threads of its own.
pub fn start(root: &Path, listener: TcpListener) -> io::Result<Server> {
    let root = root.canonicalize()?;
    let mockups = root.join("mockups");
    let shared = Arc::new(Shared { root, mockups: mockups.clone(), notes: Mutex::new(()), pages: Mutex::default() });
    let watched = Arc::clone(&shared);
    let watcher = Watcher::new(&mockups, move |events| {
        // The system lost track: every page reloads (a change to no page in particular).
        if events.iter().any(|event| event.rescan) {
            return watched.tell(&super::event(&Change::Reload(String::new())));
        }
        let paths: Vec<String> = events
            .iter()
            .filter_map(|event| event.path.strip_prefix(&watched.mockups).ok())
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        for change in super::batch(&paths.iter().map(String::as_str).collect::<Vec<_>>()) {
            watched.tell(&super::event(&change));
        }
    })?;
    let addr = listener.local_addr()?;
    std::thread::Builder::new().name("mockups".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let shared = Arc::clone(&shared);
            // A connection that cannot get a thread is dropped: the browser asks again. One that
            // fails on the way is the page gone (a reload, a tab closed): no one to tell.
            let _ = std::thread::Builder::new().name("mockups-connection".into()).spawn(move || {
                let _ = shared.answer(stream);
            });
        }
    })?;
    Ok(Server { addr, _watcher: watcher })
}

/// A response: its status, its type and its body.
struct Response {
    status: &'static str,
    kind: &'static str,
    body: Vec<u8>,
}

impl Response {
    fn ok(kind: &'static str, body: impl Into<Vec<u8>>) -> Response {
        Response { status: "200 OK", kind, body: body.into() }
    }

    fn json(json: Json) -> Response {
        Response::ok("application/json", json.to_string())
    }

    fn error(status: &'static str, why: impl Into<String>) -> Response {
        Response {
            status,
            kind: "application/json",
            body: Json::object([("error", Json::str(why))]).to_string().into(),
        }
    }

    fn not_found() -> Response {
        Response::error("404 Not Found", "not found")
    }

    fn refused(refused: Refused) -> Response {
        match refused {
            Refused::NotFound(why) => Response::error("404 Not Found", why),
            Refused::Bad(why) => Response::error("400 Bad Request", why),
        }
    }
}

impl Shared {
    /// Tells every page following the changes `event`, letting go of those gone or too far behind.
    fn tell(&self, event: &str) {
        let mut pages = self.pages.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        pages.retain(|page| {
            !matches!(page.try_send(event.to_string()), Err(TrySendError::Disconnected(_) | TrySendError::Full(_)))
        });
    }

    fn answer(&self, stream: TcpStream) -> io::Result<()> {
        stream.set_read_timeout(Some(READ_TIMEOUT))?;
        let mut reader = BufReader::new(stream.try_clone()?.take(MAX_HEAD + MAX_BODY as u64));
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let route = super::route(line.trim_end());
        let mut length = 0;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse().unwrap_or(0);
            }
        }
        if length > MAX_BODY {
            return send(stream, Response::error("413 Content Too Large", "a note is smaller than that"));
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        let body = String::from_utf8_lossy(&body);
        let response = match route {
            Route::Events => return self.follow(stream),
            Route::Index => Response::ok("text/html; charset=utf-8", {
                let (mockups, problems) = self.mockups_listed();
                super::index(&mockups, &problems)
            }),
            Route::Page(path) => match std::fs::read_to_string(self.mockups.join(&path)) {
                Ok(page) => Response::ok("text/html; charset=utf-8", super::inject(&page)),
                Err(_) => Response::not_found(),
            },
            Route::File(path) => file(&self.mockups.join(&path)),
            Route::Font(name) => file(&self.root.join(FONTS).join(name)),
            Route::Tool("feedback.js") => Response::ok("text/javascript; charset=utf-8", include_str!("feedback.js")),
            Route::Tool("feedback.css") => Response::ok("text/css; charset=utf-8", include_str!("feedback.css")),
            Route::Tool(_) => Response::not_found(),
            Route::Notes => match self.notes() {
                Ok(notes) => Response::json(Json::Array(notes.notes.iter().map(notes::Note::json).collect())),
                Err(why) => Response::error("500 Internal Server Error", why),
            },
            Route::AddNote => self.change(|notes, at, millis| {
                let id = notes.new_id(millis);
                notes.add(&body, at, id).map(notes::Note::json)
            }),
            Route::Reply => self.change(|notes, at, _| notes.reply(&body, at).map(notes::Note::json)),
            Route::Resolve(id) => {
                self.change(|notes, _, _| notes.resolve(&id).map(|()| Json::object([("ok", Json::Bool(true))])))
            }
            Route::NotFound => Response::not_found(),
        };
        send(stream, response)
    }

    /// Sends `stream` each change as it comes, until the page is gone.
    fn follow(&self, mut stream: TcpStream) -> io::Result<()> {
        let (sender, changes) = mpsc::sync_channel(EVENTS_BEHIND);
        // Reconnect at once when the server comes back.
        stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\n\r\nretry: 1000\n\n",
        )?;
        self.pages.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(sender);
        for change in changes {
            stream.write_all(change.as_bytes())?;
        }
        Ok(())
    }

    /// Each mockup at the top of `mockups/`, with its title and open notes, and what could not be
    /// read: never a list or a count left empty without saying why.
    fn mockups_listed(&self) -> (Vec<Mockup>, Vec<String>) {
        let mut problems = Vec::new();
        let notes = self.notes().unwrap_or_else(|why| {
            problems.push(format!("notes not counted, {why}"));
            Notes::default()
        });
        let entries = match std::fs::read_dir(&self.mockups) {
            Ok(entries) => entries,
            Err(e) => {
                problems.push(format!("mockups/: {e}"));
                return (Vec::new(), problems);
            }
        };
        let mockups = entries
            .flatten()
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                if !file.ends_with(".html") || file.starts_with('.') {
                    return None;
                }
                let title = std::fs::read_to_string(entry.path()).ok().as_deref().and_then(super::title_of);
                Some(Mockup { notes: notes.on(&file), file, title })
            })
            .collect();
        (mockups, problems)
    }

    fn notes_path(&self) -> PathBuf {
        self.mockups.join(NOTES)
    }

    fn notes(&self) -> Result<Notes, String> {
        let text = match std::fs::read_to_string(self.notes_path()) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("mockups/{NOTES}: {e}")),
        };
        Notes::read(&text).map_err(|why| format!("mockups/{NOTES}: {why}"))
    }

    /// The notes changed by `change` (given the time, as a note's and in milliseconds) and written
    /// whole, atomically; what it answers, or why not.
    fn change(&self, change: impl FnOnce(&mut Notes, &str, u64) -> Result<Json, Refused>) -> Response {
        let _held = self.notes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut notes = match self.notes() {
            Ok(notes) => notes,
            Err(why) => return Response::error("500 Internal Server Error", why),
        };
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        let answer = match change(&mut notes, &notes::at(now.as_secs()), now.as_millis() as u64) {
            Ok(answer) => answer,
            Err(refused) => return Response::refused(refused),
        };
        match oyez_core::fs::write_atomic(&self.notes_path(), notes.write().as_bytes()) {
            Ok(()) => Response::json(answer),
            Err(e) => Response::error("500 Internal Server Error", format!("mockups/{NOTES}: {e}")),
        }
    }
}

fn file(path: &Path) -> Response {
    match std::fs::read(path) {
        Ok(bytes) => Response::ok(super::content_type(&path.to_string_lossy()), bytes),
        Err(_) => Response::not_found(),
    }
}

fn send(mut stream: TcpStream, response: Response) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        response.status,
        response.kind,
        response.body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(&response.body)?;
    stream.flush()
}
