//! How the PTY thread tells the UI there is something new to draw, without a channel that could
//! fill up: one flag. Any number of signals before the UI looks become one wake-up, so a flood of
//! output costs at most one repaint per frame.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// A wake-up shared between the thread that signals and the task that waits. Cloning shares it.
#[derive(Clone, Default)]
pub struct Wakeup {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Inner {
    pending: AtomicBool,
    closed: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl Inner {
    fn wake(&self) {
        let waker = self.waker.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// `Some(true)` if signalled, `Some(false)` if closed, `None` if neither yet.
    fn ready(&self) -> Option<bool> {
        if self.pending.swap(false, Ordering::SeqCst) {
            Some(true)
        } else if self.closed.load(Ordering::SeqCst) {
            Some(false)
        } else {
            None
        }
    }
}

impl Wakeup {
    pub fn new() -> Wakeup {
        Wakeup::default()
    }

    /// There is something new. Cheap: called after every batch of output.
    pub fn signal(&self) {
        self.inner.pending.store(true, Ordering::SeqCst);
        self.inner.wake();
    }

    /// Nothing more will come: the waiting task ends.
    pub fn close(&self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        self.inner.wake();
    }

    /// Resolves to `true` once signalled since the last wait, or `false` once closed.
    pub fn wait(&self) -> Wait<'_> {
        Wait { wakeup: self }
    }
}

pub struct Wait<'a> {
    wakeup: &'a Wakeup,
}

impl Future for Wait<'_> {
    type Output = bool;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<bool> {
        let inner = &self.wakeup.inner;
        if let Some(ready) = inner.ready() {
            return Poll::Ready(ready);
        }
        *inner.waker.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(cx.waker().clone());
        // A signal between the check above and storing the waker found no waker to wake: look again.
        match inner.ready() {
            Some(ready) => Poll::Ready(ready),
            None => Poll::Pending,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::task::Wake;
    use std::thread;
    use std::time::Duration;

    /// Counts how many times it was woken.
    struct CountingWaker(AtomicUsize);

    impl Wake for CountingWaker {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn poll_once(wakeup: &Wakeup, waker: &Waker) -> Poll<bool> {
        let mut wait = wakeup.wait();
        Pin::new(&mut wait).poll(&mut Context::from_waker(waker))
    }

    fn counting() -> (Arc<CountingWaker>, Waker) {
        let counter = Arc::new(CountingWaker(AtomicUsize::new(0)));
        (counter.clone(), Waker::from(counter))
    }

    #[test]
    fn a_signal_before_the_wait_is_ready_at_once() {
        let wakeup = Wakeup::new();
        let (_, waker) = counting();
        wakeup.signal();
        assert_eq!(poll_once(&wakeup, &waker), Poll::Ready(true));
        assert_eq!(poll_once(&wakeup, &waker), Poll::Pending);
    }

    #[test]
    fn many_signals_become_one_wake_up() {
        let wakeup = Wakeup::new();
        let (_, waker) = counting();
        for _ in 0..1000 {
            wakeup.signal();
        }
        assert_eq!(poll_once(&wakeup, &waker), Poll::Ready(true));
        assert_eq!(poll_once(&wakeup, &waker), Poll::Pending);
    }

    #[test]
    fn a_signal_from_another_thread_wakes_the_waiting_task() {
        let wakeup = Wakeup::new();
        let (counter, waker) = counting();
        assert_eq!(poll_once(&wakeup, &waker), Poll::Pending);
        let remote = wakeup.clone();
        thread::spawn(move || remote.signal()).join().unwrap();
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
        assert_eq!(poll_once(&wakeup, &waker), Poll::Ready(true));
    }

    #[test]
    fn closing_ends_the_wait() {
        let wakeup = Wakeup::new();
        let (counter, waker) = counting();
        assert_eq!(poll_once(&wakeup, &waker), Poll::Pending);
        wakeup.close();
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
        assert_eq!(poll_once(&wakeup, &waker), Poll::Ready(false));
    }

    #[test]
    fn a_signal_racing_the_wait_is_never_lost() {
        for _ in 0..200 {
            let wakeup = Wakeup::new();
            let (_, waker) = counting();
            let remote = wakeup.clone();
            let signaller = thread::spawn(move || {
                thread::sleep(Duration::from_micros(10));
                remote.signal();
            });
            let first = poll_once(&wakeup, &waker);
            signaller.join().unwrap();
            if first == Poll::Pending {
                assert_eq!(poll_once(&wakeup, &waker), Poll::Ready(true));
            }
        }
    }
}
