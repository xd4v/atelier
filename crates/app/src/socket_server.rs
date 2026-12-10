//! The app's end of its socket (decisions.md §10, `docs/plans/socket-and-protocol.md`): a thread
//! accepts connections and answers each on a thread of its own, never on the UI thread. Requests
//! that need the app's state (from M3.2) will reach the UI through a bounded queue.

use std::path::{Path, PathBuf};

use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use atelier_core::protocol::{Code, Refusal, Reply, Request, Response, Sent};
use atelier_core::socket::{self, Acceptor, Listener};
use atelier_terminal::wakeup::Wakeup;

/// Connections answered at once: `wait_for_exit` holds one for up to a minute (M3.5). Past this,
/// a connection is answered `busy`.
pub const MAX_CONNECTIONS: usize = 32;

/// How long a connection waits for the UI to answer what only it can: past this, the UI is
/// stuck, and the client hears so rather than wait on.
const UI_WAIT: Duration = Duration::from_secs(5);

/// The socket this app listens on, while it does.
pub struct AppSocket {
    path: PathBuf,
    listener: Option<Listener>,
    inbox: Arc<Inbox>,
}

/// What waits for the UI: bounded by `MAX_CONNECTIONS`, each held by its connection's thread.
#[derive(Default)]
pub struct Inbox {
    asked: Mutex<Vec<Asked>>,
    wakeup: Wakeup,
}

impl Inbox {
    /// What waits, oldest first.
    pub fn take(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.asked.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }
}

impl gpui::Global for AppSocket {}

/// `ATELIER_SOCKET` for what this app starts (a pane's programs, a column's hooks): `atl` there
/// reaches this app, even with two open. None before the app listens.
pub fn env(cx: &gpui::App) -> Option<(String, String)> {
    let socket = cx.try_global::<AppSocket>()?;
    Some((socket::SOCKET_ENV.to_string(), socket.path().to_string_lossy().into_owned()))
}

impl AppSocket {
    /// Listens at `preferred` (or beside it, if another app has it) and starts answering.
    pub fn start(preferred: &Path) -> Result<AppSocket, String> {
        let cannot = |e: std::io::Error| format!("agents cannot report to Atelier: {e}");
        let listener = socket::listen(preferred).map_err(cannot)?;
        let acceptor = listener.acceptor().map_err(cannot)?;
        let inbox = Arc::new(Inbox::default());
        let serving = inbox.clone();
        std::thread::Builder::new()
            .name("atelier-socket".into())
            .spawn(move || serve(acceptor, serving))
            .map_err(cannot)?;
        Ok(AppSocket { path: listener.path().to_path_buf(), listener: Some(listener), inbox })
    }

    /// Where programs in this app's panes reach it (`ATELIER_SOCKET`).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What was asked that needs the app's state, oldest first, for the UI to answer.
    #[cfg(test)]
    pub fn take_asked(&self) -> Vec<Asked> {
        self.inbox.take()
    }

    /// What the UI takes requests from, on its own side of the socket.
    pub fn inbox(&self) -> Arc<Inbox> {
        self.inbox.clone()
    }

    /// Signals when something waits in `take_asked`: the UI waits on it, never polls.
    pub fn wakeup(&self) -> Wakeup {
        self.inbox.wakeup.clone()
    }

    /// Stops listening: the socket file goes (quitting).
    pub fn stop(&mut self) {
        self.listener.take();
    }
}

/// A request for the UI to answer, and the connection waiting for it.
pub struct Asked {
    request: Request,
    /// The vault it comes from (its pane's), when it says.
    vault: Option<std::path::PathBuf>,
    reply: mpsc::SyncSender<Response>,
}

impl Asked {
    pub fn request(&self) -> &Request {
        &self.request
    }

    pub fn vault(&self) -> Option<&std::path::Path> {
        self.vault.as_deref()
    }

    /// Sends the answer to the waiting connection.
    pub fn answer(self, response: Response) {
        // The connection may have given up waiting; nobody left to tell.
        let _ = self.reply.send(response);
    }

    /// What was asked, and where its answer goes, for an answer given later (`wait_for_exit`).
    pub fn into_parts(self) -> (Request, Box<dyn FnOnce(Response) + Send>) {
        let reply = self.reply;
        // The connection may have given up waiting; nobody left to tell.
        (self.request, Box::new(move |response| drop(reply.send(response))))
    }
}

/// Accepts connections for as long as the app runs, each answered on a thread of its own.
fn serve(acceptor: Acceptor, inbox: Arc<Inbox>) {
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        let mut stream = match acceptor.accept() {
            Ok(stream) => stream,
            Err(_) => {
                // Out of file descriptors, most likely: a pause, not a spin.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        let busy = |mut stream: UnixStream| {
            let refusal = Refusal::new(Code::Busy, "Atelier is busy with other requests: try again");
            let _ = socket::answer(&mut stream, &Err(refusal));
        };
        let Some(counted) = Counted::admit(&open) else {
            busy(stream);
            continue;
        };
        // If the thread cannot start, the closure is dropped with its `Counted`: the count stays
        // right, and the client sees the connection close.
        let inbox = inbox.clone();
        let _ = std::thread::Builder::new().name("atelier-request".into()).spawn(move || {
            let _counted = counted;
            let response = socket::read_request(&mut stream).and_then(|request| answer(request, &inbox));
            // The client may have gone; nothing to tell anyone.
            let _ = socket::answer(&mut stream, &response);
        });
    }
}

/// One connection being answered, counted until it is dropped, however its thread ends: the
/// only place the count goes down.
struct Counted(Arc<AtomicUsize>);

impl Counted {
    /// Counts one more connection, unless `MAX_CONNECTIONS` are open.
    fn admit(open: &Arc<AtomicUsize>) -> Option<Counted> {
        let admitted = open.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n < MAX_CONNECTIONS).then_some(n + 1));
        admitted.is_ok().then(|| Counted(open.clone()))
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How long a request asks the app to wait before it answers (`wait_for_exit`), at most a minute.
fn waits(request: &Request) -> Duration {
    match request {
        Request::WaitForExit { seconds, .. } => Duration::from_secs(*seconds).min(atelier_core::runs::MAX_WAIT),
        _ => Duration::ZERO,
    }
}

/// How long a connection waits for the UI's answer: what the request waits for, then `UI_WAIT`.
fn wait_for(waits: &Duration) -> Duration {
    *waits + UI_WAIT
}

/// The answer to a request: here if it needs nothing of the app, else from the UI, waited for on
/// this connection's thread.
fn answer(sent: Sent, inbox: &Inbox) -> Response {
    let Sent { vault, request } = sent;
    match request {
        Request::Ping => Ok(Reply::Pong { version: env!("CARGO_PKG_VERSION").into(), pid: std::process::id() }),
        request => {
            let request_waits = waits(&request);
            let (reply, answered) = mpsc::sync_channel(1);
            let asked = Asked { request, vault, reply };
            inbox.asked.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(asked);
            inbox.wakeup.signal();
            answered
                .recv_timeout(wait_for(&request_waits))
                .unwrap_or_else(|_| Err(Refusal::failed("Atelier did not get to it: its window is busy or stuck")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::SocketDir;
    use std::time::Instant;

    #[test]
    fn a_ping_is_answered_with_this_app_s_version_and_pid_and_stopping_removes_the_file() {
        let dir = SocketDir::new();
        let path = dir.socket();
        let mut app = AppSocket::start(&path).unwrap();
        assert_eq!(app.path(), path);
        let answer = socket::call(&path, &Request::Ping.into(), Duration::from_secs(2)).unwrap();
        assert_eq!(answer, Ok(Reply::Pong { version: env!("CARGO_PKG_VERSION").into(), pid: std::process::id() }));
        app.stop();
        assert!(!path.exists());
        assert!(matches!(
            socket::call(&path, &Request::Ping.into(), Duration::from_secs(2)),
            Err(socket::ClientError::NotRunning)
        ));
    }

    fn status() -> Request {
        Request::Status {
            task: atelier_core::task::TaskId::parse("fix-auth").unwrap(),
            pane: atelier_core::space::PaneId(1),
            report: atelier_core::agents::Report::Working,
            detail: Default::default(),
        }
    }

    #[test]
    fn a_request_for_the_app_s_state_waits_for_the_ui_to_answer_it() {
        let dir = SocketDir::new();
        let app = AppSocket::start(&dir.socket()).unwrap();
        let path = dir.socket();
        let client = std::thread::spawn(move || socket::call(&path, &status().into(), Duration::from_secs(2)));
        // The UI's side: woken, it takes what was asked and answers it.
        let asked = loop {
            let asked = app.take_asked();
            if !asked.is_empty() {
                break asked;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].request(), &status());
        for asked in asked {
            asked.answer(Ok(Reply::Noted));
        }
        assert_eq!(client.join().unwrap().unwrap(), Ok(Reply::Noted));
    }

    #[test]
    fn a_ui_that_does_not_answer_is_given_up_on_by_the_client() {
        let dir = SocketDir::new();
        let _app = AppSocket::start(&dir.socket()).unwrap();
        let start = Instant::now();
        let failed = socket::call(&dir.socket(), &status().into(), Duration::from_millis(100));
        assert!(matches!(failed, Err(socket::ClientError::NoAnswer)), "{failed:?}");
        assert!(start.elapsed() < Duration::from_millis(300));
    }

    #[test]
    fn a_connection_is_counted_once_and_let_go_once() {
        let open = Arc::new(AtomicUsize::new(0));
        let all: Vec<Counted> = (0..MAX_CONNECTIONS).map(|_| Counted::admit(&open).unwrap()).collect();
        assert!(Counted::admit(&open).is_none(), "full");
        assert_eq!(open.load(Ordering::SeqCst), MAX_CONNECTIONS, "a refusal counts nothing");
        drop(all);
        assert_eq!(open.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn too_many_connections_at_once_are_answered_busy_at_once() {
        let dir = SocketDir::new();
        let path = dir.socket();
        let _app = AppSocket::start(&path).unwrap();
        // Clients that connect and say nothing hold their threads.
        let held: Vec<UnixStream> = (0..MAX_CONNECTIONS).map(|_| UnixStream::connect(&path).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(100));
        let start = Instant::now();
        let answer = socket::call(&path, &Request::Ping.into(), Duration::from_secs(2)).unwrap();
        assert_eq!(answer.unwrap_err().code, Code::Busy);
        assert!(start.elapsed() < Duration::from_millis(100), "{:?}", start.elapsed());
        drop(held);
        std::thread::sleep(Duration::from_millis(100));
        let answer = socket::call(&path, &Request::Ping.into(), Duration::from_secs(2)).unwrap();
        assert!(answer.is_ok(), "free again once they go");
    }
}
