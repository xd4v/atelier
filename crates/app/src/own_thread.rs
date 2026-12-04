//! Work that may take minutes (a lifecycle hook) on a thread of its own, never on the background
//! executor's few threads, which disk and git share: waited for without polling, by a wake-up.

use std::future::Future;
use std::sync::{Arc, Mutex};

use atelier_terminal::wakeup::Wakeup;

/// Runs `work` on a thread named `name`; resolves to what it returned, or `None` if it could not
/// start or did not finish (it panicked).
pub fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = Option<T>> {
    /// Wakes the waiter when the thread is done with the work, however it ends: a panic too.
    struct Done(Wakeup);
    impl Drop for Done {
        fn drop(&mut self) {
            self.0.close();
        }
    }
    let wakeup = Wakeup::new();
    let slot = Arc::new(Mutex::new(None));
    let (done, put) = (Done(wakeup.clone()), slot.clone());
    let started = std::thread::Builder::new().name(name.to_string()).spawn(move || {
        let value = work();
        *put.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(value);
        drop(done);
    });
    async move {
        // Closed once the work is done (or the thread could not start, or panicked).
        if started.is_ok() {
            while wakeup.wait().await {}
        }
        slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    /// What `future` resolves to, run on the app, waited for as the app's tests wait.
    fn wait_for<T: 'static>(cx: &mut TestAppContext, future: impl Future<Output = T> + 'static) -> T {
        let got = std::rc::Rc::new(std::cell::RefCell::new(None));
        let landed = got.clone();
        cx.update(|cx| cx.spawn(async move |_| *landed.borrow_mut() = Some(future.await)).detach());
        for _ in 0..500 {
            cx.run_until_parked();
            if let Some(got) = got.borrow_mut().take() {
                return got;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never came back");
    }

    #[gpui::test]
    fn work_on_its_own_thread_comes_back_and_a_panic_is_no_answer(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let done = spawn("test-work", || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            std::thread::current().name().map(String::from)
        });
        assert_eq!(wait_for(cx, done), Some(Some("test-work".to_string())), "on its own thread");
        let panicked = spawn("test-panic", || -> u32 { panic!("a hook runner bug") });
        assert_eq!(wait_for(cx, panicked), None, "no answer, never a wait forever");
    }
}
