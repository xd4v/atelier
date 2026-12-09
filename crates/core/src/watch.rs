//! Watching a folder for changes, pushed by macOS (FSEvents), never polled: the board follows its
//! files as editors, agents and git change them. Our own small binding to the system frameworks,
//! not a crate (CLAUDE.md, dependencies).

use std::collections::BTreeMap;
use std::ffi::{CStr, OsStr, c_char, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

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

/// A watcher in the hub: its folder, its callback, and the last change it was told, by the
/// system's id. Streams overlap as one replaces another and a new one replays: each change
/// under its folder reaches it once, whatever the other folders' changes are.
struct Watching {
    root: PathBuf,
    callback: Callback,
    told: Option<u64>,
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
            // Told up to now: its folder's past, replayed for the others, is not news to it.
            hub.watchers.insert(id, Watching { root: root.clone(), callback: Box::new(on_events), told: Some(now) });
            let mut roots: Vec<PathBuf> = hub.watchers.values().map(|watching| watching.root.clone()).collect();
            roots.sort();
            roots.dedup();
            // Never after now: the new folder's changes from now on are in the new stream.
            (id, roots, hub.delivered.map_or(now, |delivered| delivered.min(now)))
        };
        // The new stream starts where the old one had delivered up to, and runs before the old one
        // stops: no change falls between them (what comes twice is told once).
        let Some(stream) = Stream::start(&roots, since) else {
            hub().watchers.remove(&id);
            return Err(io::Error::other(format!("cannot watch {}", root.display())));
        };
        let old = {
            let mut hub = hub();
            hub.delivered = hub.delivered.max(Some(since));
            hub.stream.replace(stream)
        };
        drop(old);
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
        drop(idle);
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
    /// A stream started over `roots`, or `None` if the system will not start it.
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
        // SAFETY: the stream is stopped and invalidated before it is released, and a barrier on
        // its queue waits out a callback already running.
        unsafe {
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
        let (batch, told) = fresh(routed(&events, &watching.root), watching.told);
        watching.told = told;
        if !batch.is_empty() {
            (watching.callback)(batch);
        }
    }
}

/// What of a watcher's `events` (each with the system's id, in order) it was not told yet, given
/// it was told everything up to `delivered`, and what it is told up to once they are. Two streams
/// overlap while one replaces the other, and a new one replays: each change is told once.
fn fresh(events: Vec<(u64, Event)>, delivered: Option<u64>) -> (Vec<Event>, Option<u64>) {
    let last = events.iter().map(|(id, _)| *id).max().max(delivered);
    let told = events.into_iter().filter(|(id, _)| delivered.is_none_or(|delivered| *id > delivered));
    (told.map(|(_, event)| event).collect(), last)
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
        let batch = vec![(10, event("/a")), (11, event("/b"))];
        assert_eq!(fresh(batch, None), (vec![event("/a"), event("/b")], Some(11)), "nothing told yet");
        let replayed = vec![(10, event("/a")), (11, event("/b")), (12, event("/c"))];
        assert_eq!(fresh(replayed, Some(11)), (vec![event("/c")], Some(12)), "up to 11 was told");
        assert_eq!(fresh(vec![(9, event("/z"))], Some(11)), (vec![], Some(11)), "never back");
        assert_eq!(fresh(vec![], Some(11)), (vec![], Some(11)));
    }
}
