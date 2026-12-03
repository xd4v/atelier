//! Watching a folder for changes, pushed by macOS (FSEvents), never polled: the board follows its
//! files as editors, agents and git change them. Our own small binding to the system frameworks,
//! not a crate (CLAUDE.md, dependencies).

use std::ffi::{CStr, OsStr, c_char, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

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
    stream: ffi::FSEventStreamRef,
    queue: ffi::DispatchQueue,
    /// Owned here, lent to the stream; freed only once the stream can no longer call it.
    callback: *mut Callback,
}

// The stream and queue are only touched through the system's thread-safe calls.
unsafe impl Send for Watcher {}

impl Watcher {
    /// Calls `on_events` on a background queue with each batch of changes under `root`, a few
    /// milliseconds after they happen (a burst, like a `git checkout`, comes as one batch).
    pub fn new(root: &Path, on_events: impl Fn(Vec<Event>) + Send + 'static) -> io::Result<Watcher> {
        // Events name real paths; watching the real one keeps them under it.
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, format!("{} is not a folder", root.display())));
        }
        let callback: *mut Callback = Box::into_raw(Box::new(Box::new(on_events)));
        let bytes = root.as_os_str().as_encoded_bytes();
        // SAFETY: each call gets live arguments of the types it documents; what is created is
        // released below or in `drop`, once.
        unsafe {
            let path =
                ffi::CFStringCreateWithBytes(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize, ffi::UTF8, 0);
            let paths = [path];
            let array = ffi::CFArrayCreate(std::ptr::null(), paths.as_ptr(), 1, &raw const ffi::kCFTypeArrayCallBacks);
            let context = ffi::FSEventStreamContext {
                version: 0,
                info: callback.cast(),
                retain: None,
                release: None,
                copy_description: None,
            };
            let stream = ffi::FSEventStreamCreate(
                std::ptr::null(),
                deliver,
                &context,
                array,
                ffi::SINCE_NOW,
                LATENCY_SECONDS,
                ffi::FILE_EVENTS | ffi::NO_DEFER,
            );
            ffi::CFRelease(array);
            ffi::CFRelease(path);
            if stream.is_null() {
                drop(Box::from_raw(callback));
                return Err(io::Error::other(format!("cannot watch {}", root.display())));
            }
            let queue = ffi::dispatch_queue_create(c"atelier.watch".as_ptr(), std::ptr::null());
            ffi::FSEventStreamSetDispatchQueue(stream, queue);
            let watcher = Watcher { stream, queue, callback };
            if ffi::FSEventStreamStart(stream) == 0 {
                return Err(io::Error::other(format!("cannot watch {}", root.display())));
            }
            Ok(watcher)
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // SAFETY: the stream is stopped and invalidated before anything it uses is freed, and a
        // barrier on its queue waits out a callback already running.
        unsafe {
            ffi::FSEventStreamStop(self.stream);
            ffi::FSEventStreamInvalidate(self.stream);
            ffi::dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
            ffi::FSEventStreamRelease(self.stream);
            ffi::dispatch_release(self.queue);
            drop(Box::from_raw(self.callback));
        }
    }
}

extern "C" fn nothing(_: *mut c_void) {}

/// The stream's callback: turns the system's paths and flags into `Event`s for ours.
extern "C" fn deliver(
    _stream: ffi::FSEventStreamRef,
    info: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const u32,
    _ids: *const u64,
) {
    // SAFETY: the system hands `count` C strings and as many flags; `info` is our callback, alive
    // until the stream is gone.
    let events = unsafe {
        let paths = std::slice::from_raw_parts(paths as *const *const c_char, count);
        let flags = std::slice::from_raw_parts(flags, count);
        paths
            .iter()
            .zip(flags)
            .map(|(path, flags)| Event {
                path: PathBuf::from(OsStr::from_bytes(CStr::from_ptr(*path).to_bytes())),
                rescan: flags & ffi::MUST_SCAN_SUB_DIRS != 0,
            })
            .collect()
    };
    let callback = unsafe { &*(info as *const Callback) };
    callback(events);
}

/// The few CoreServices, CoreFoundation and libdispatch calls a watch needs.
mod ffi {
    use std::ffi::{c_char, c_void};

    pub type FSEventStreamRef = *mut c_void;
    pub type DispatchQueue = *mut c_void;
    type CFStringRef = *const c_void;
    type CFArrayRef = *const c_void;

    pub const UTF8: u32 = 0x0800_0100;
    pub const SINCE_NOW: u64 = u64::MAX;
    pub const NO_DEFER: u32 = 0x02;
    pub const FILE_EVENTS: u32 = 0x10;
    pub const MUST_SCAN_SUB_DIRS: u32 = 0x01;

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
    }

    // libdispatch is part of libSystem, linked into every program.
    unsafe extern "C" {
        pub fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> DispatchQueue;
        pub fn dispatch_sync_f(queue: DispatchQueue, context: *mut c_void, work: extern "C" fn(*mut c_void));
        pub fn dispatch_release(object: DispatchQueue);
    }
}
