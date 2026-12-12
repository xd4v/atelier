//! The mockups' server over a real socket, on a real folder.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use oyez_core::json::Json;
use xtask::mockups::{TOOL_TAGS, serve};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("oyez-xtask-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("mockups")).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The response to one request: its status line and its body.
fn request(addr: SocketAddr, method: &str, path: &str, body: &str) -> (String, String) {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n", body.len());
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap();
    (head.lines().next().unwrap().to_string(), body.to_string())
}

fn started(dir: &TempDir) -> serve::Server {
    serve::start(&dir.0, TcpListener::bind("127.0.0.1:0").unwrap()).unwrap()
}

#[test]
fn a_note_posted_is_read_back() {
    let dir = TempDir::new("mockups-note");
    let server = started(&dir);
    let note = r#"{"mockup":"oyez-board.html","selector":"main > h2","text":"todo 3","comment":"tighter"}"#;
    let (status, posted) = request(server.addr, "POST", "/__feedback", note);
    assert_eq!(status, "HTTP/1.1 200 OK", "{posted}");
    let id = Json::parse(&posted).unwrap().get("id").and_then(Json::as_str).unwrap().to_string();

    let (status, notes) = request(server.addr, "GET", "/__feedback", "");
    assert_eq!(status, "HTTP/1.1 200 OK");
    let notes = Json::parse(&notes).unwrap();
    let read = &notes.as_array().unwrap()[0];
    assert_eq!(read.get("id").and_then(Json::as_str), Some(id.as_str()));
    assert_eq!(read.get("comment").and_then(Json::as_str), Some("tighter"));
    let kept = std::fs::read_to_string(dir.0.join("mockups/.comments.json")).unwrap();
    assert!(kept.contains("\"comment\": \"tighter\""), "kept in the checkout: {kept}");

    let (status, _) = request(server.addr, "DELETE", "/__feedback?id=gone", "");
    assert_eq!(status, "HTTP/1.1 404 Not Found", "resolving a note not there");
}

#[test]
fn a_page_is_served_with_the_tool_and_reloads_as_its_file_changes() {
    let dir = TempDir::new("mockups-page");
    let page = dir.0.join("mockups/a.html");
    std::fs::write(&page, "<title>a</title><body>one</body>").unwrap();
    let server = started(&dir);

    let (status, served) = request(server.addr, "GET", "/a.html", "");
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert_eq!(served, format!("<title>a</title><body>one{TOOL_TAGS}</body>"));

    let mut events = TcpStream::connect(server.addr).unwrap();
    events.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    events.write_all(b"GET /__events HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
    let mut events = BufReader::new(events);
    let mut line = String::new();
    while line != "\r\n" {
        line.clear();
        events.read_line(&mut line).unwrap();
    }
    std::fs::write(&page, "<title>a</title><body>two</body>").unwrap();
    let mut said = Vec::new();
    loop {
        line.clear();
        events.read_line(&mut line).expect("an event within 10 seconds");
        said.push(line.clone());
        if line == "data: a.html\n" {
            break;
        }
    }
    assert!(said.contains(&"event: reload\n".to_string()), "{said:?}");
}
