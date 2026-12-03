//! The app's end of its socket (decisions.md §10, `docs/plans/socket-and-protocol.md`): a thread
//! accepts connections and answers each on a thread of its own, never on the UI thread. Requests
//! that need the app's state (from M3.2) will reach the UI through a bounded queue.

use std::path::{Path, PathBuf};

use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use atelier_core::protocol::{Code, Refusal, Reply, Request, Response};
use atelier_core::socket::{self, Acceptor, Listener};

/// Connections answered at once: `wait_for_exit` holds one for up to a minute (M3.5). Past this,
/// a connection is answered `busy`.
pub const MAX_CONNECTIONS: usize = 32;

/// The socket this app listens on, while it does.
pub struct AppSocket {
    path: PathBuf,
    listener: Option<Listener>,
}

impl gpui::Global for AppSocket {}

impl AppSocket {
    /// Listens at `preferred` (or beside it, if another app has it) and starts answering.
    pub fn start(preferred: &Path) -> Result<AppSocket, String> {
        let cannot = |e: std::io::Error| format!("agents cannot report to Atelier: {e}");
        let listener = socket::listen(preferred).map_err(cannot)?;
        let acceptor = listener.acceptor().map_err(cannot)?;
        std::thread::Builder::new().name("atelier-socket".into()).spawn(move || serve(acceptor)).map_err(cannot)?;
        Ok(AppSocket { path: listener.path().to_path_buf(), listener: Some(listener) })
    }

    /// Where programs in this app's panes reach it (`ATELIER_SOCKET`).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Stops listening: the socket file goes (quitting).
    pub fn stop(&mut self) {
        self.listener.take();
    }
}

/// Accepts connections for as long as the app runs, each answered on a thread of its own.
fn serve(acceptor: Acceptor) {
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
        let _ = std::thread::Builder::new().name("atelier-request".into()).spawn(move || {
            let _counted = counted;
            let response = socket::read_request(&mut stream).and_then(handle);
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

/// The answer to a request this app can give without its UI.
fn handle(request: Request) -> Response {
    match request {
        Request::Ping => Ok(Reply::Pong { version: env!("CARGO_PKG_VERSION").into(), pid: std::process::id() }),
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
        let answer = socket::call(&path, &Request::Ping, Duration::from_secs(2)).unwrap();
        assert_eq!(answer, Ok(Reply::Pong { version: env!("CARGO_PKG_VERSION").into(), pid: std::process::id() }));
        app.stop();
        assert!(!path.exists());
        assert!(matches!(
            socket::call(&path, &Request::Ping, Duration::from_secs(2)),
            Err(socket::ClientError::NotRunning)
        ));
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
        let answer = socket::call(&path, &Request::Ping, Duration::from_secs(2)).unwrap();
        assert_eq!(answer.unwrap_err().code, Code::Busy);
        assert!(start.elapsed() < Duration::from_millis(100), "{:?}", start.elapsed());
        drop(held);
        std::thread::sleep(Duration::from_millis(100));
        let answer = socket::call(&path, &Request::Ping, Duration::from_secs(2)).unwrap();
        assert!(answer.is_ok(), "free again once they go");
    }
}
