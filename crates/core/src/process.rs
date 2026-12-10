//! Running another program: never on the UI thread, never hanging (a timeout, after which it is
//! stopped).

use std::io;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard, mpsc};
use std::time::Duration;

/// Held while a child starts: Atelier starts its children one at a time. macOS has no `pipe2`, so
/// a pipe made for a child (its output, or the one `fork` reports a failed `exec` on) is open to
/// every child for a moment before it is marked close-on-exec: one another thread starts in that
/// moment holds it too, and whoever reads that pipe waits until that child ends (a pane's shell, a
/// hook: minutes, or for as long as the app runs).
pub fn spawning() -> MutexGuard<'static, ()> {
    static SPAWNING: Mutex<()> = Mutex::new(());
    SPAWNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// `command` started, holding `spawning`.
pub fn spawn(command: &mut Command) -> io::Result<Child> {
    let _spawning = spawning();
    command.spawn()
}

/// `command` run to its end with no input, its output and errors gathered.
pub fn output(command: &mut Command) -> io::Result<Output> {
    spawn(command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()))?.wait_with_output()
}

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
    let mut child = spawn(command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()))?;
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
            let _ = output(Command::new("kill").arg(id.to_string()));
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_starts_only_while_no_other_is_starting() {
        let starting = spawning();
        let (done, finished) = mpsc::channel();
        let other = std::thread::spawn(move || done.send(output(&mut Command::new("true")).unwrap().status.success()));
        let waited = finished.recv_timeout(Duration::from_millis(200));
        drop(starting);
        assert!(waited.is_err(), "it waits while another starts");
        assert!(finished.recv().unwrap());
        other.join().unwrap().unwrap();
    }
}
