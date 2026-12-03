//! Running another program: never on the UI thread, never hanging (a timeout, after which it is
//! stopped).

use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Runs `command` with no input, its output gathered; stopped, and `None`, past `timeout`.
pub fn output_within(mut command: Command, timeout: Duration) -> std::io::Result<Option<Output>> {
    let child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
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
