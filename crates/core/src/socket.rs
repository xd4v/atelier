//! The app's local socket (decisions.md §10, `docs/plans/socket-and-protocol.md`): where it is,
//! the client's call, and the listener's side. One request per connection, `protocol`'s lines.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::protocol::{self, Code, MAX_REQUEST, MAX_RESPONSE, Refusal, Request, Response, Sent};

/// The variable that tells a program in a pane which app owns its pane.
pub const SOCKET_ENV: &str = "ATELIER_SOCKET";

/// The variable that tells a program which pane it runs in (`atl status`, the live tools).
pub const PANE_ENV: &str = "ATELIER_PANE";

/// The socket's file name.
const NAME: &str = "atelier.sock";

/// The longest path a Unix socket can have on macOS (`sun_path` is 104 bytes, its NUL included).
const MAX_PATH: usize = 103;

/// How long a connection may take to ask, or the app to write its answer, before it is dropped:
/// a client that connects and says nothing never holds a thread for long.
const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a new app waits for one already at the socket to answer before treating it as live.
const LOOK_TIMEOUT: Duration = Duration::from_millis(500);

/// Where the app listens: Atelier's own folder, or the user's private temp folder when that path
/// is too long for a socket.
pub fn default_path(support: &Path, temp: &Path) -> PathBuf {
    let path = support.join(NAME);
    if path.as_os_str().len() <= MAX_PATH { path } else { temp.join(NAME) }
}

/// Why a call got no answer.
#[derive(Debug)]
pub enum ClientError {
    /// No app listens: nothing there, or nobody behind it.
    NotRunning,
    /// The app took longer than the call allows.
    NoAnswer,
    Failed(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::NotRunning => f.write_str("Atelier is not running"),
            ClientError::NoAnswer => f.write_str("Atelier did not answer in time"),
            ClientError::Failed(why) => f.write_str(why),
        }
    }
}

/// Asks the app at `path` one thing, waiting at most `timeout` for the answer. With no app it
/// fails at once.
pub fn call(path: &Path, request: &Sent, timeout: Duration) -> Result<Response, ClientError> {
    let mut stream = match UnixStream::connect(path) {
        Ok(stream) => stream,
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => {
            return Err(ClientError::NotRunning);
        }
        Err(e) => return Err(ClientError::Failed(format!("cannot reach Atelier: {e}"))),
    };
    let timed_out = |e: &io::Error| matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut);
    let failed = |e: io::Error| match timed_out(&e) {
        true => ClientError::NoAnswer,
        false => ClientError::Failed(format!("talking to Atelier: {e}")),
    };
    stream.set_read_timeout(Some(timeout)).and_then(|()| stream.set_write_timeout(Some(timeout))).map_err(failed)?;
    exchange(&mut stream, request).map_err(failed)?
}

/// Sends `request` on a connection and reads the answer. An app too busy answers before reading
/// and closes: the request then meets a broken pipe, and its answer is read all the same.
fn exchange(stream: &mut UnixStream, request: &Sent) -> io::Result<Result<Response, ClientError>> {
    match stream.write_all(request.to_line().as_bytes()) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {}
        written => written?,
    }
    let line = read_line(stream, MAX_RESPONSE)?;
    Ok(match line {
        Line::Read(line) => protocol::response_from_line(&line).map_err(ClientError::Failed),
        Line::Nothing => Err(ClientError::Failed("Atelier closed the connection without answering".into())),
        Line::TooLong => Err(ClientError::Failed("Atelier's answer was too long to read".into())),
    })
}

/// The app's listening socket; its file is removed when it goes, if it is still its own.
pub struct Listener {
    acceptor: Acceptor,
    path: PathBuf,
    /// The socket file made (device, inode): a newer app's file at the same path is not ours.
    made: Option<(u64, u64)>,
}

/// Listens at `preferred`: a stale file there (a crashed app) is taken over; an app there that
/// answers, or is too busy to, is left alone, and this one listens beside it at
/// `atelier-<pid>.sock`. Its folder is made private if it has to be made.
pub fn listen(preferred: &Path) -> io::Result<Listener> {
    if let Some(folder) = preferred.parent()
        && !folder.exists()
    {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    }
    match UnixListener::bind(preferred) {
        Ok(listener) => Ok(Listener::made(listener, preferred)),
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
            // Only a socket nobody answers is taken over: never a file of any other kind,
            // whatever error connecting to it gives.
            let socket_file = std::fs::symlink_metadata(preferred).is_ok_and(|m| m.file_type().is_socket());
            match call(preferred, &Request::Ping.into(), LOOK_TIMEOUT) {
                Err(ClientError::NotRunning) if socket_file => {
                    std::fs::remove_file(preferred)?;
                    Ok(Listener::made(UnixListener::bind(preferred)?, preferred))
                }
                // Someone is there: never take its place.
                _ => {
                    let beside = preferred.with_file_name(format!("atelier-{}.sock", std::process::id()));
                    // Named after this process: a file there is a stale one from a reused pid.
                    let _ = std::fs::remove_file(&beside);
                    Ok(Listener::made(UnixListener::bind(&beside)?, &beside))
                }
            }
        }
        Err(e) => Err(e),
    }
}

impl Listener {
    fn made(listener: UnixListener, path: &Path) -> Listener {
        let made = std::fs::symlink_metadata(path).ok().map(|m| (m.dev(), m.ino()));
        Listener { acceptor: Acceptor { listener }, path: path.to_path_buf(), made }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A handle a thread accepts connections with, while the listener stays with the app.
    pub fn acceptor(&self) -> io::Result<Acceptor> {
        Ok(Acceptor { listener: self.acceptor.listener.try_clone()? })
    }

    /// The next connection from this user (see `Acceptor::accept`).
    pub fn accept(&self) -> io::Result<UnixStream> {
        self.acceptor.accept()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let now = std::fs::symlink_metadata(&self.path).ok().map(|m| (m.dev(), m.ino()));
        if now.is_some() && now == self.made {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Accepts the listener's connections on another thread; dropping it leaves the socket file.
pub struct Acceptor {
    listener: UnixListener,
}

impl Acceptor {
    /// The next connection from this user; another user's is closed unanswered and skipped.
    pub fn accept(&self) -> io::Result<UnixStream> {
        loop {
            let (stream, _) = self.listener.accept()?;
            if peer::is_this_user(&stream) {
                stream.set_read_timeout(Some(IO_TIMEOUT))?;
                stream.set_write_timeout(Some(IO_TIMEOUT))?;
                return Ok(stream);
            }
        }
    }
}

/// Reads one request, and the vault it comes from, from a connection, bounded by `MAX_REQUEST`.
pub fn read_request(stream: &mut UnixStream) -> Result<Sent, Refusal> {
    match read_line(stream, MAX_REQUEST) {
        Ok(Line::Read(line)) => Sent::from_line(&line),
        Ok(Line::Nothing) => Err(Refusal::new(Code::Malformed, "nothing was asked")),
        Ok(Line::TooLong) => {
            Err(Refusal::new(Code::TooLong, format!("a request is at most {} KiB", MAX_REQUEST / 1024)))
        }
        Err(e) => Err(Refusal::new(Code::Malformed, format!("the request could not be read: {e}"))),
    }
}

/// Writes the answer to a request.
pub fn answer(stream: &mut UnixStream, response: &Response) -> io::Result<()> {
    stream.write_all(protocol::response_line(response).as_bytes())
}

enum Line {
    Read(String),
    /// The other side closed before writing anything.
    Nothing,
    TooLong,
}

/// One line from `stream`, at most `max` bytes: never more is held in memory.
fn read_line(stream: &UnixStream, max: usize) -> io::Result<Line> {
    let mut bytes = Vec::new();
    BufReader::new(stream.take(max as u64 + 1)).read_until(b'\n', &mut bytes)?;
    if bytes.is_empty() {
        return Ok(Line::Nothing);
    }
    if !bytes.ends_with(b"\n") && bytes.len() > max {
        return Ok(Line::TooLong);
    }
    String::from_utf8(bytes).map(Line::Read).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not UTF-8"))
}

/// Who is at the other end of a connection: only this user's processes are answered.
mod peer {
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;

    unsafe extern "C" {
        fn getpeereid(socket: i32, uid: *mut u32, gid: *mut u32) -> i32;
        fn getuid() -> u32;
    }

    pub fn is_this_user(stream: &UnixStream) -> bool {
        let (mut uid, mut gid) = (u32::MAX, u32::MAX);
        // SAFETY: a plain query on an open socket this function borrows, writing two integers.
        let asked = unsafe { getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        // SAFETY: no arguments; it cannot fail.
        asked == 0 && uid == unsafe { getuid() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Code, Refusal};

    #[test]
    fn an_answer_given_before_the_request_was_sent_is_still_read() {
        // A busy app answers at once and closes: the request then meets a closed socket.
        let (mut client, mut app) = UnixStream::pair().unwrap();
        let busy: Response = Err(Refusal { code: Code::Busy, message: "busy".into() });
        app.write_all(protocol::response_line(&busy).as_bytes()).unwrap();
        drop(app);
        let answer = exchange(&mut client, &Request::Ping.into()).expect("read, not lost to the broken pipe");
        assert_eq!(answer.unwrap().unwrap_err().code, Code::Busy);
    }
}
