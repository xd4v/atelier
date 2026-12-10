//! Watching a folder for changes, pushed by macOS (FSEvents), never polled: the board follows its
//! files as editors, agents and git change them. Our own small binding to the system frameworks,
//! not a crate (CLAUDE.md, dependencies).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, OsStr, c_char, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// What changed: a path under the watched folder (its real path, symlinks resolved).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub path: PathBuf,
    /// The system lost track below `path` (too many events at once): read it all again.
    pub rescan: bool,
}

/// How long the system gathers events into one batch. The first event of a quiet spell comes at
/// once (`NO_DEFER`); this only groups a burst.
const LATENCY_SECONDS: f64 = 0.03;

type Callback = Box<dyn Fn(Vec<Event>) + Send>;

/// Watches a folder while it lives; dropping it stops the events, none arriving after.
pub struct Watcher {
    id: u64,
}

/// Every watcher of the process and the one stream that follows all their folders. macOS lets a
/// process open about 512 streams, and Atelier watches a folder for each vault, work folder,
/// clone and open file, in every space running behind: one stream never runs out.
struct Hub {
    next: u64,
    watchers: BTreeMap<u64, Watching>,
    stream: Option<Stream>,
    /// The system's event id the stream has delivered up to (from its start, at least): a stream
    /// replacing it starts there, so what was on its way to the old one is not lost with it.
    delivered: Option<u64>,
}

/// A watcher in the hub: its folder, its callback, and what it was told.
struct Watching {
    root: PathBuf,
    callback: Callback,
    told: Told,
}

/// What a watcher was told, by the system's event ids: nothing from before it was watched, and
/// each change since once, whichever stream tells it and in whatever order. Streams overlap as one
/// replaces another and a new one replays: one may tell a change after the other told a later one.
struct Told {
    since: u64,
    /// The latest ids told, to know a change told again. Bounded, the oldest forgotten: one told
    /// again past them is read twice, never lost.
    ids: BTreeSet<u64>,
}

/// How many ids a watcher keeps: far more than streams overlapping ever tell twice.
const TOLD_KEPT: usize = 4096;

impl Told {
    /// Told everything up to `since`, the system's event id as it starts being watched: its
    /// folder's past, replayed for the others, is not news to it.
    fn since(since: u64) -> Told {
        Told { since, ids: BTreeSet::new() }
    }

    /// What of `events` (each with the system's id) it was not told yet; told from now on.
    fn fresh(&mut self, events: Vec<(u64, Event)>) -> Vec<Event> {
        let fresh = events.into_iter().filter(|(id, _)| *id > self.since && self.ids.insert(*id));
        let fresh = fresh.map(|(_, event)| event).collect();
        while self.ids.len() > TOLD_KEPT {
            self.ids.pop_first();
        }
        fresh
    }
}

static HUB: Mutex<Hub> = Mutex::new(Hub { next: 0, watchers: BTreeMap::new(), stream: None, delivered: None });

/// Held while the stream is replaced or stopped, one change at a time; never by a callback, and
/// taken before the hub, so a callback waiting on the hub never waits on it.
static CHANGING: Mutex<()> = Mutex::new(());

fn hub() -> MutexGuard<'static, Hub> {
    HUB.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn changing() -> MutexGuard<'static, ()> {
    CHANGING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// How many streams may wait to be stopped: a burst of watchers waits for the oldest rather than
/// hold more streams than the system allows.
const RETIRING: usize = 32;

/// Stops a stream replaced or no longer needed on a thread of its own: telling what it still holds
/// waits on the system, never on whoever changed the watchers (the UI thread, often). Stopped here
/// if that thread cannot start.
fn retire(stream: Stream) {
    static RETIRE: OnceLock<SyncSender<Stream>> = OnceLock::new();
    let retire = RETIRE.get_or_init(|| {
        let (send, streams) = mpsc::sync_channel::<Stream>(RETIRING);
        let _ =
            std::thread::Builder::new().name("atelier-watch".into()).spawn(move || streams.into_iter().for_each(drop));
        send
    });
    if let Err(mpsc::SendError(stream)) = retire.send(stream) {
        drop(stream);
    }
}

impl Watcher {
    /// Calls `on_events` on a background queue with each batch of changes under `root`, a few
    /// milliseconds after they happen (a burst, like a `git checkout`, comes as one batch).
    pub fn new(root: &Path, on_events: impl Fn(Vec<Event>) + Send + 'static) -> io::Result<Watcher> {
        // Events name real paths; watching the real one keeps them under it.
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, format!("{} is not a folder", root.display())));
        }
        let _changing = changing();
        // SAFETY: a plain query of the system's clock of events.
        let now = unsafe { ffi::FSEventsGetCurrentEventId() };
        let (id, roots, since) = {
            let mut hub = hub();
            let id = hub.next;
            hub.next += 1;
            hub.watchers
                .insert(id, Watching { root: root.clone(), callback: Box::new(on_events), told: Told::since(now) });
            let mut roots: Vec<PathBuf> = hub.watchers.values().map(|watching| watching.root.clone()).collect();
            roots.sort();
            roots.dedup();
            // Never after now: the new folder's changes from now on are in the new stream.
            (id, roots, hub.delivered.map_or(now, |delivered| delivered.min(now)))
        };
        // The new stream starts where the old one had delivered up to, and runs before the old one
        // stops, telling what it still holds first: no change falls between them (what comes twice
        // is told once).
        let Some(stream) = Stream::start(&roots, since) else {
            hub().watchers.remove(&id);
            return Err(io::Error::other(format!("cannot watch {}", root.display())));
        };
        let old = {
            let mut hub = hub();
            hub.delivered = hub.delivered.max(Some(since));
            hub.stream.replace(stream)
        };
        if let Some(old) = old {
            retire(old);
        }
        Ok(Watcher { id })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Callbacks run holding the hub: once it is out of the hub, none reaches it. The stream
        // keeps its folder until the next watcher starts one without it; the last one gone, it stops.
        let _changing = changing();
        let idle = {
            let mut hub = hub();
            hub.watchers.remove(&self.id);
            if hub.watchers.is_empty() {
                hub.delivered = None;
                hub.stream.take()
            } else {
                None
            }
        };
        if let Some(idle) = idle {
            retire(idle);
        }
    }
}

/// An FSEvents stream over some folders, delivering on its own queue.
struct Stream {
    stream: ffi::FSEventStreamRef,
    queue: ffi::DispatchQueue,
}

// SAFETY: a stream and its queue are used from any thread through calls documented as safe so;
// only the hub, behind its lock, holds one.
unsafe impl Send for Stream {}

impl Stream {
    /// A stream started over `roots`, from the system's event `since` (what came after it is told
    /// first), or `None` if the system will not start it.
    fn start(roots: &[PathBuf], since: u64) -> Option<Stream> {
        // SAFETY: each call gets live arguments of the types it documents; what is created is
        // released below or in `drop`, once.
        unsafe {
            let paths: Vec<_> = roots
                .iter()
                .map(|root| {
                    let bytes = root.as_os_str().as_encoded_bytes();
                    ffi::CFStringCreateWithBytes(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize, ffi::UTF8, 0)
                })
                .collect();
            let array = ffi::CFArrayCreate(
                std::ptr::null(),
                paths.as_ptr(),
                paths.len() as isize,
                &raw const ffi::kCFTypeArrayCallBacks,
            );
            let context = ffi::FSEventStreamContext {
                version: 0,
                info: std::ptr::null_mut(),
                retain: None,
                release: None,
                copy_description: None,
            };
            let stream = ffi::FSEventStreamCreate(
                std::ptr::null(),
                deliver,
                &context,
                array,
                since,
                LATENCY_SECONDS,
                ffi::FILE_EVENTS | ffi::NO_DEFER,
            );
            ffi::CFRelease(array);
            for path in paths {
                ffi::CFRelease(path);
            }
            if stream.is_null() {
                return None;
            }
            let queue = ffi::dispatch_queue_create(c"atelier.watch".as_ptr(), std::ptr::null());
            ffi::FSEventStreamSetDispatchQueue(stream, queue);
            if ffi::FSEventStreamStart(stream) == 0 {
                ffi::FSEventStreamInvalidate(stream);
                ffi::FSEventStreamRelease(stream);
                ffi::dispatch_release(queue);
                return None;
            }
            Some(Stream { stream, queue })
        }
    }
}

impl Drop for Stream {
    /// Never with the hub held: a callback already running takes it, and this waits for it.
    fn drop(&mut self) {
        // SAFETY: the stream is flushed, stopped and invalidated before it is released, and a
        // barrier on its queue waits out a callback already running.
        unsafe {
            // What it holds back for its latency is told first: the stream replacing it replays
            // only after what was told, and another folder's later change may have been.
            ffi::FSEventStreamFlushSync(self.stream);
            ffi::FSEventStreamStop(self.stream);
            ffi::FSEventStreamInvalidate(self.stream);
            ffi::dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
            ffi::FSEventStreamRelease(self.stream);
            ffi::dispatch_release(self.queue);
        }
    }
}

extern "C" fn nothing(_: *mut c_void) {}

/// The stream's callback: turns the system's paths and flags into `Event`s, each to the watchers
/// it is under.
extern "C" fn deliver(
    _stream: ffi::FSEventStreamRef,
    _info: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const u32,
    ids: *const u64,
) {
    // SAFETY: the system hands `count` C strings, flags and ids, alive for this call.
    let events: Vec<(u64, Event)> = unsafe {
        let paths = std::slice::from_raw_parts(paths as *const *const c_char, count);
        let flags = std::slice::from_raw_parts(flags, count);
        let ids = std::slice::from_raw_parts(ids, count);
        paths
            .iter()
            .zip(flags)
            .zip(ids)
            // The end of what a stream replays says nothing changed.
            .filter(|((_, flags), _)| *flags & ffi::HISTORY_DONE == 0)
            .map(|((path, flags), id)| {
                let path = PathBuf::from(OsStr::from_bytes(CStr::from_ptr(*path).to_bytes()));
                (*id, Event { path, rescan: flags & ffi::MUST_SCAN_SUB_DIRS != 0 })
            })
            .collect()
    };
    let mut hub = hub();
    let last = events.iter().map(|(id, _)| *id).max();
    hub.delivered = hub.delivered.max(last);
    for watching in hub.watchers.values_mut() {
        let batch = watching.told.fresh(routed(&events, &watching.root));
        if !batch.is_empty() {
            (watching.callback)(batch);
        }
    }
}

/// What of `events` a watcher of `root` hears: what is under it, and a rescan over it (the system
/// lost track of a folder holding it) as a rescan of all of it.
fn routed(events: &[(u64, Event)], root: &Path) -> Vec<(u64, Event)> {
    events
        .iter()
        .filter_map(|(id, event)| match event.path.starts_with(root) {
            true => Some((*id, event.clone())),
            false if event.rescan && root.starts_with(&event.path) => {
                Some((*id, Event { path: root.to_path_buf(), rescan: true }))
            }
            false => None,
        })
        .collect()
}

/// The few CoreServices, CoreFoundation and libdispatch calls a watch needs.
mod ffi {
    use std::ffi::{c_char, c_void};

    pub type FSEventStreamRef = *mut c_void;
    pub type DispatchQueue = *mut c_void;
    type CFStringRef = *const c_void;
    type CFArrayRef = *const c_void;

    pub const UTF8: u32 = 0x0800_0100;
    pub const NO_DEFER: u32 = 0x02;
    pub const FILE_EVENTS: u32 = 0x10;
    pub const MUST_SCAN_SUB_DIRS: u32 = 0x01;
    pub const HISTORY_DONE: u32 = 0x10;

    #[repr(C)]
    pub struct FSEventStreamContext {
        pub version: isize,
        pub info: *mut c_void,
        pub retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
        pub release: Option<extern "C" fn(*const c_void)>,
        pub copy_description: Option<extern "C" fn(*const c_void) -> CFStringRef>,
    }

    #[repr(C)]
    pub struct CFArrayCallBacks {
        _opaque: [u8; 0],
    }

    pub type Callback = extern "C" fn(FSEventStreamRef, *mut c_void, usize, *mut c_void, *const u32, *const u64);

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        pub static kCFTypeArrayCallBacks: CFArrayCallBacks;
        pub fn CFStringCreateWithBytes(
            allocator: *const c_void,
            bytes: *const u8,
            length: isize,
            encoding: u32,
            external: u8,
        ) -> CFStringRef;
        pub fn CFArrayCreate(
            allocator: *const c_void,
            values: *const *const c_void,
            count: isize,
            callbacks: *const CFArrayCallBacks,
        ) -> CFArrayRef;
        pub fn CFRelease(object: *const c_void);
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        pub fn FSEventStreamCreate(
            allocator: *const c_void,
            callback: Callback,
            context: *const FSEventStreamContext,
            paths: CFArrayRef,
            since: u64,
            latency: f64,
            flags: u32,
        ) -> FSEventStreamRef;
        pub fn FSEventStreamSetDispatchQueue(stream: FSEventStreamRef, queue: DispatchQueue);
        pub fn FSEventStreamStart(stream: FSEventStreamRef) -> u8;
        pub fn FSEventStreamFlushSync(stream: FSEventStreamRef);
        pub fn FSEventStreamStop(stream: FSEventStreamRef);
        pub fn FSEventStreamInvalidate(stream: FSEventStreamRef);
        pub fn FSEventStreamRelease(stream: FSEventStreamRef);
        pub fn FSEventsGetCurrentEventId() -> u64;
    }

    // libdispatch is part of libSystem, linked into every program.
    unsafe extern "C" {
        pub fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> DispatchQueue;
        pub fn dispatch_sync_f(queue: DispatchQueue, context: *mut c_void, work: extern "C" fn(*mut c_void));
        pub fn dispatch_release(object: DispatchQueue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(path: &str) -> Event {
        Event { path: PathBuf::from(path), rescan: false }
    }

    #[test]
    fn a_change_two_streams_tell_is_told_once() {
        let mut told = Told::since(9);
        let batch = vec![(10, event("/a")), (11, event("/b"))];
        assert_eq!(told.fresh(batch), [event("/a"), event("/b")], "nothing told yet");
        let replayed = vec![(10, event("/a")), (11, event("/b")), (12, event("/c"))];
        assert_eq!(told.fresh(replayed), [event("/c")], "10 and 11 were told");
        assert_eq!(told.fresh(vec![(9, event("/z"))]), [], "from before it was watched");
        assert_eq!(told.fresh(vec![]), []);
    }

    #[test]
    fn a_change_one_stream_tells_after_another_told_a_later_one_is_still_told() {
        // Found by core's watch tests, 10 December 2026: a new stream replaying told w10 before the
        // old one told w6, and w6 was dropped as told already.
        let mut told = Told::since(10);
        assert_eq!(told.fresh(vec![(12, event("/later"))]), [event("/later")]);
        assert_eq!(told.fresh(vec![(11, event("/earlier")), (12, event("/later"))]), [event("/earlier")]);
    }

    #[test]
    fn what_a_watcher_keeps_of_what_it_was_told_is_bounded() {
        let mut told = Told::since(0);
        let many: Vec<(u64, Event)> = (1..=TOLD_KEPT as u64 + 10).map(|id| (id, event("/a"))).collect();
        assert_eq!(told.fresh(many).len(), TOLD_KEPT + 10);
        assert_eq!(told.ids.len(), TOLD_KEPT, "the oldest forgotten");
        assert_eq!(told.fresh(vec![(TOLD_KEPT as u64 + 10, event("/a"))]), [], "the latest still known");
    }
}
