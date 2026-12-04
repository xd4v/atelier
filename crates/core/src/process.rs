//! Running another program: never on the UI thread, never hanging (a timeout, after which it is
//! stopped).

use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Runs `command` with no input, its output gathered; stopped, and `None`, past `timeout`.
pub fn output_within(command: Command, timeout: Duration) -> std::io::Result<Option<Output>> {
    output_given(command, None, timeout)
}

/// `output_within`, `input` written to the program as it runs (on a thread of its own, so a
/// program that answers as it reads never waits on us).
pub fn output_given(
    mut command: Command,
    input: Option<Vec<u8>>,
    timeout: Duration,
) -> std::io::Result<Option<Output>> {
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    let mut child = command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    if let (Some(input), Some(mut writing)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            use std::io::Write;
            // Closed when done: the program reads to its end.
            let _ = writing.write_all(&input);
        });
    }
    let id = child.id();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(child.wait_with_output());
    });
    match receive.recv_timeout(timeout) {
        Ok(output) => output.map(Some),
        Err(_) => {
            let _ = Command::new("kill").arg(id.to_string()).status();
            Ok(None)
        }
    }
}
