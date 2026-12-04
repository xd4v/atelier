//! The app's socket, for real: a client against nothing, a stale socket file, two apps at once, a
//! hung app, an over-long request (docs/plans/socket-and-protocol.md).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use atelier_core::protocol::{Code, Refusal, Reply, Request};
use atelier_core::socket::{self, ClientError, Listener};

/// A short folder for sockets: a socket's path must fit in 104 bytes, and the system temp folder
/// is long.
struct Short(PathBuf);

impl Short {
    fn new() -> Short {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = PathBuf::from(format!("/tmp/atl-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Short(dir)
    }
}

impl Drop for Short {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Answers pings on `listener` until it has answered `count`.
fn serve_pings(listener: Listener, count: usize) -> thread::JoinHandle<Listener> {
    thread::spawn(move || {
        for _ in 0..count {
            let mut stream = listener.accept().unwrap();
            let request = socket::read_request(&mut stream);
            assert_eq!(request, Ok(Request::Ping.into()));
            socket::answer(&mut stream, &Ok(Reply::Pong { version: "test".into(), pid: std::process::id() })).unwrap();
        }
        listener
    })
}

fn ping(path: &Path) -> Result<Reply, String> {
    match socket::call(path, &Request::Ping.into(), Duration::from_secs(2)) {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(refusal)) => Err(refusal.to_string()),
        Err(e) => Err(e.to_string()),
    }
}

#[test]
fn a_ping_round_trips() {
    let dir = Short::new();
    let path = dir.0.join("atelier.sock");
    let listener = socket::listen(&path).unwrap();
    assert_eq!(listener.path(), path);
    let server = serve_pings(listener, 1);
    assert!(matches!(ping(&path), Ok(Reply::Pong { .. })));
    drop(server.join().unwrap());
    assert!(!path.exists(), "the app's socket file goes with it");
}

#[test]
fn a_thread_can_accept_while_the_listener_stays_with_the_app() {
    let dir = Short::new();
    let path = dir.0.join("atelier.sock");
    let listener = socket::listen(&path).unwrap();
    let acceptor = listener.acceptor().unwrap();
    let server = thread::spawn(move || {
        let mut stream = acceptor.accept().unwrap();
        socket::read_request(&mut stream).unwrap();
        socket::answer(&mut stream, &Ok(Reply::Pong { version: "test".into(), pid: 1 })).unwrap();
    });
    assert!(ping(&path).is_ok());
    server.join().unwrap();
    drop(listener);
    assert!(!path.exists(), "the listener, kept by the app, removes the file");
}

#[test]
fn with_no_app_a_call_fails_at_once_and_says_so() {
    let dir = Short::new();
    let start = Instant::now();
    let failed = socket::call(&dir.0.join("atelier.sock"), &Request::Ping.into(), Duration::from_secs(5));
    assert!(matches!(failed, Err(ClientError::NotRunning)), "{failed:?}");
    assert!(start.elapsed() < Duration::from_millis(10), "{:?}", start.elapsed());
    assert!(ClientError::NotRunning.to_string().contains("not running"));
}

#[test]
fn a_crashed_app_s_socket_file_is_recovered() {
    let dir = Short::new();
    let path = dir.0.join("atelier.sock");
    // A socket file nobody listens on, as a crash leaves it.
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    assert!(path.exists());
    let start = Instant::now();
    assert!(matches!(socket::call(&path, &Request::Ping.into(), Duration::from_secs(5)), Err(ClientError::NotRunning)));
    assert!(start.elapsed() < Duration::from_millis(10), "refused at once");
    let listener = socket::listen(&path).unwrap();
    assert_eq!(listener.path(), path, "taken over");
    let server = serve_pings(listener, 1);
    assert!(ping(&path).is_ok());
    server.join().unwrap();
}

#[test]
fn a_file_that_is_not_a_socket_is_never_removed() {
    let dir = Short::new();
    let path = dir.0.join("atelier.sock");
    std::fs::write(&path, "someone's notes").unwrap();
    let listener = socket::listen(&path).unwrap();
    assert_ne!(listener.path(), path, "listening beside it");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "someone's notes");
}

#[test]
fn a_second_app_listens_beside_the_first_and_leaves_it_alone() {
    let dir = Short::new();
    let path = dir.0.join("atelier.sock");
    // The first answers the second's look (is anyone there?), then two of ours.
    let first = serve_pings(socket::listen(&path).unwrap(), 3);
    let second = socket::listen(&path).unwrap();
    let beside = dir.0.join(format!("atelier-{}.sock", std::process::id()));
    assert_eq!(second.path(), beside);
    let second = serve_pings(second, 1);
    assert!(ping(&path).is_ok(), "the first still answers at its path");
    assert!(ping(&beside).is_ok(), "the second at its own");
    drop(second.join().unwrap());
    assert!(path.exists() && !beside.exists(), "each removes only its own");
    assert!(ping(&path).is_ok());
    drop(first.join().unwrap());
}

#[test]
fn a_newer_app_s_socket_file_is_not_removed() {
    let dir = Short::new();
    let path = dir.0.join("atelier.sock");
    let old = socket::listen(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let newer = socket::listen(&path).unwrap();
    drop(old);
    assert!(path.exists(), "the newer one's file stays");
    drop(newer);
    assert!(!path.exists());
}

#[test]
fn an_app_that_does_not_answer_is_given_up_on_at_the_timeout() {
    let dir = Short::new();
    let path = dir.0.join("atelier.sock");
    let listener = socket::listen(&path).unwrap();
    let hung = thread::spawn(move || {
        let stream = listener.accept().unwrap();
        thread::sleep(Duration::from_millis(500));
        drop(stream);
    });
    let start = Instant::now();
    let failed = socket::call(&path, &Request::Ping.into(), Duration::from_millis(100));
    assert!(matches!(failed, Err(ClientError::NoAnswer)), "{failed:?}");
    assert!(start.elapsed() < Duration::from_millis(300), "{:?}", start.elapsed());
    hung.join().unwrap();
}

#[test]
fn an_over_long_request_is_refused() {
    let dir = Short::new();
    let path = dir.0.join("atelier.sock");
    let listener = socket::listen(&path).unwrap();
    let server = thread::spawn(move || {
        let mut stream = listener.accept().unwrap();
        let refused = socket::read_request(&mut stream);
        socket::answer(&mut stream, &refused.clone().map(|_| unreachable!())).unwrap();
        refused
    });
    let mut client = UnixStream::connect(&path).unwrap();
    let long =
        format!("{{\"v\":1,\"kind\":\"ping\",\"pad\":\"{}\"}}\n", "x".repeat(atelier_core::protocol::MAX_REQUEST));
    // The server may stop reading and answer before all of it is written.
    let _ = client.write_all(long.as_bytes());
    let mut line = String::new();
    BufReader::new(&client).read_line(&mut line).unwrap();
    let refused: Result<atelier_core::protocol::Sent, Refusal> = server.join().unwrap();
    assert_eq!(refused.unwrap_err().code, Code::TooLong);
    assert!(line.contains("too_long"), "{line}");
}

#[test]
fn the_socket_lives_in_atelier_s_folder_unless_the_path_is_too_long() {
    let home = Path::new("/Users/me");
    let support = atelier_core::settings::support_dir(home);
    assert_eq!(socket::default_path(&support, Path::new("/tmp/t")), support.join("atelier.sock"));
    let long = PathBuf::from(format!("/Users/{}/Library/Application Support/Atelier", "m".repeat(60)));
    assert_eq!(socket::default_path(&long, Path::new("/tmp/t")), Path::new("/tmp/t/atelier.sock"));
}
