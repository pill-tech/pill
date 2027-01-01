//! Noticing that files in a folder changed, without reading the folder again.
//!
//! On Linux the system says which file changed (inotify), for the folder and
//! every folder under it, new ones included. On macOS (FSEvents) and Windows
//! the `notify` crate's native watcher says the same for the whole tree;
//! Windows ends it on a fatal error and when the folder is removed, and leaves
//! it on a folder that is moved (to the Recycle Bin, say), without a word:
//! either way it is put back. Only when no native watch can be had is the
//! folder looked at again, once a minute: its names, sizes and times; no file
//! is read for that.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pill_platform::sealed_root::FileIdentity;

/// What a folder's watch reports.
#[derive(Debug, PartialEq)]
pub enum Change {
    /// This file was written, made, moved in or out, or removed.
    File(PathBuf),
    /// Look at the whole folder again: the system dropped events, or the
    /// folder itself went or came.
    All,
}

/// A watch on one folder. Dropping it ends the watch: the polling or inotify
/// thread stops within [`STOP_CHECK`], and a native watcher (an FSEvents
/// stream on macOS) is stopped and released with it.
pub struct Watch {
    stop: Arc<AtomicBool>,
    /// The native watcher, where one runs (`native::Native`); dropped (and so
    /// stopped) with the watch.
    _native: Option<Box<dyn Send>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// How often a folder is looked at again where the system cannot say what
/// changed: only when no native watch could be started. Every look is a walk
/// of the whole folder (tens of thousands of files for a harness's history),
/// so it is rare.
pub const FALLBACK_POLL: Duration = Duration::from_secs(60);

/// How soon a polling thread notices its watch was dropped.
const STOP_CHECK: Duration = Duration::from_millis(500);

/// The longest a watched folder goes without a look at the whole of it: a
/// safety net in case a native watch goes silent (an FSEvents stream after
/// `fseventsd` restarts), or for a session file that is a symlink to one
/// outside the folder, whose writes no watch of the folder reports. The
/// whole look enters no symlinked subfolder either, so it does not cover
/// those. Any look at the whole folder (a rescan, the fallback poll) puts
/// it off again, so a polled folder never gets an extra one.
pub const SAFETY_LOOK: Duration = Duration::from_secs(60 * 60);

/// The shortest safety look `PILL_NODE_SAFETY_LOOK_MS` may set: every look
/// walks the whole folder.
pub const MIN_SAFETY_LOOK: Duration = Duration::from_secs(60);

/// [`SAFETY_LOOK`], or `PILL_NODE_SAFETY_LOOK_MS`.
pub fn safety_look_every() -> Duration {
    parse_safety_look(std::env::var("PILL_NODE_SAFETY_LOOK_MS").ok().as_deref())
}

/// The safety look a `PILL_NODE_SAFETY_LOOK_MS` value sets: junk falls back
/// to [`SAFETY_LOOK`], and anything below [`MIN_SAFETY_LOOK`] (0 included)
/// is raised to it.
fn parse_safety_look(value: Option<&str>) -> Duration {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_millis)
        .map_or(SAFETY_LOOK, |every| every.max(MIN_SAFETY_LOOK))
}

/// What a look at a path found.
#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DirProbe {
    /// A folder, and which one; `None` where its drive can't say (FAT, exFAT).
    Dir(Option<FileIdentity>),
    /// No folder: nothing, or something else. A share Windows can't find is
    /// one too: its watch is dead, and is tried ever less often.
    Gone,
    /// The look failed (access denied, say), which says nothing of the folder.
    Unknown,
}

/// Which folder `path` names, links followed as a watch follows them. The
/// folder is not held open past the look, which would keep it from being
/// removed.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) fn probe_dir(path: &Path) -> DirProbe {
    use std::io::ErrorKind;
    let look = || {
        if !std::fs::metadata(path)?.is_dir() {
            return Err(ErrorKind::NotADirectory.into());
        }
        // One past `MAX_PATH` is reached by its verbatim form alone, though
        // std has just reached it as it is.
        FileIdentity::of_path(path).or_else(|err| if err.kind() == ErrorKind::NotFound { FileIdentity::of_path(&std::fs::canonicalize(path)?) } else { Err(err) })
    };
    match look() {
        Ok(id) => DirProbe::Dir(Some(id)),
        Err(err) => match err.kind() {
            ErrorKind::Unsupported => DirProbe::Dir(None),
            ErrorKind::NotFound | ErrorKind::NotADirectory => DirProbe::Gone,
            _ => DirProbe::Unknown,
        },
    }
}

/// Which folder `path` names, if that can be told. Asked *before* the path is
/// watched: a folder that changes in between is then only watched once more,
/// where asked after, the watch would be deaf for good.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) fn probe_dir_id(path: &Path) -> Option<FileIdentity> {
    match probe_dir(path) {
        DirProbe::Dir(id) => id,
        DirProbe::Gone | DirProbe::Unknown => None,
    }
}

/// As [`probe_dir_id`], to watch `path` again: an error where no folder is
/// there. A file would be watched too, and found to be no folder ever after.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) fn dir_to_watch(path: &Path) -> notify::Result<Option<FileIdentity>> {
    match probe_dir(path) {
        DirProbe::Dir(id) => Ok(id),
        DirProbe::Gone => Err(notify::Error::path_not_found().add_path(path.to_owned())),
        DirProbe::Unknown => Ok(None),
    }
}

/// Whether `path` no longer names the folder `expected` ([`probe_dir_id`]) that
/// is watched there. A look that failed is no change: a healthy watch stays.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) fn root_changed(path: &Path, expected: Option<FileIdentity>) -> bool {
    match probe_dir(path) {
        DirProbe::Dir(id) => id != expected,
        DirProbe::Gone => true,
        DirProbe::Unknown => false,
    }
}

/// Watch `root` and everything under it. Changes go to `send` until the watch
/// is dropped or the channel is closed.
pub fn watch(root: &Path, send: tokio::sync::mpsc::UnboundedSender<Change>) -> Watch {
    let stop = Arc::new(AtomicBool::new(false));
    #[cfg(not(target_os = "linux"))]
    match native::start(root, send.clone(), cfg!(windows)) {
        Ok(native) => return Watch { stop, _native: Some(Box::new(native)) },
        Err(err) => {
            tracing::warn!(folder = %root.display(), error = %err, "the system will not say what changes in this folder: it is looked at every 60 s instead");
        }
    }
    let (root, stopped) = (root.to_owned(), stop.clone());
    std::thread::Builder::new()
        .name("pill-node-watch".into())
        .spawn(move || {
            #[cfg(target_os = "linux")]
            if let Err(err) = inotify::run(&root, &send, &stopped) {
                tracing::warn!(folder = %root.display(), error = %err, "the system will not say what changes in this folder: it is looked at every 60 s instead");
            } else {
                return;
            }
            let _ = &root;
            poll(&send, &stopped, FALLBACK_POLL);
        })
        .expect("a thread for a folder's watch");
    Watch { stop, _native: None }
}

/// Where the system says nothing: ask for the whole folder to be looked at
/// again every `every`. Only names, sizes and times are compared. Ends soon
/// after the watch is dropped or the channel closes, not a whole `every` on.
fn poll(send: &tokio::sync::mpsc::UnboundedSender<Change>, stop: &AtomicBool, every: Duration) {
    loop {
        let due = std::time::Instant::now() + every;
        loop {
            if stop.load(Ordering::Acquire) || send.is_closed() {
                return;
            }
            let left = due.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(STOP_CHECK));
        }
        if send.send(Change::All).is_err() {
            return;
        }
    }
}

/// What a native watcher's events mean for a watch. Built on every platform,
/// so it is tested where the tests run (Linux), though only macOS and Windows
/// wire it to a live watcher.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) struct Mapper {
    /// The folder as it was named.
    root: PathBuf,
    /// The folder's real path, where that differs (a home moved to another
    /// disk, `/tmp` on macOS). notify 9 names a change under the folder as it
    /// was given to it, but a real path may still come (a rescan above the
    /// folder, a watcher that resolves links): it is renamed back under
    /// `root`, else it would not be found under it.
    real: Option<PathBuf>,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
impl Mapper {
    pub(crate) fn new(root: &Path) -> Self {
        let real = std::fs::canonicalize(root).ok().filter(|real| real != root);
        Self { root: root.to_owned(), real }
    }

    /// `path` under the folder as it was named.
    fn named(&self, path: &Path) -> PathBuf {
        if let Some(real) = &self.real
            && let Ok(rest) = path.strip_prefix(real)
        {
            return if rest.as_os_str().is_empty() { self.root.clone() } else { self.root.join(rest) };
        }
        path.to_owned()
    }

    /// The changes one native event stands for. Reads (`Access`) are none:
    /// the indexer's own reads must never wake it again.
    pub(crate) fn changes(&self, event: &notify::Event) -> Vec<Change> {
        use notify::EventKind;
        use notify::event::{ModifyKind, RemoveKind};
        if event.need_rescan() {
            return vec![Change::All];
        }
        if matches!(event.kind, EventKind::Access(_)) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for path in &event.paths {
            let path = self.named(path);
            let renamed = matches!(event.kind, EventKind::Modify(ModifyKind::Name(_)));
            if path == self.root {
                // The folder itself went or was moved: whoever reads it looks
                // again (and finds it gone). Anything else of its own (its
                // time, its attributes) says nothing of the files in it.
                if renamed || matches!(event.kind, EventKind::Remove(_)) {
                    return vec![Change::All];
                }
                continue;
            }
            if !path.starts_with(&self.root) {
                continue;
            }
            // A folder removed takes the files in it: they are not named one
            // by one, so the whole folder is looked at again.
            if matches!(event.kind, EventKind::Remove(RemoveKind::Folder)) {
                return vec![Change::All];
            }
            // A folder made or moved in brings what is in it, which the
            // system may not name file by file.
            if (renamed || matches!(event.kind, EventKind::Create(_) | EventKind::Any)) && path.is_dir() {
                files_under(&path, &mut out);
                continue;
            }
            out.push(Change::File(path));
        }
        out
    }
}

/// Every file under `dir`, as changes.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn files_under(dir: &Path, out: &mut Vec<Change>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            files_under(&entry.path(), out);
        } else {
            out.push(Change::File(entry.path()));
        }
    }
}

/// The native watcher where inotify is not used: FSEvents on macOS,
/// ReadDirectoryChangesW on Windows. Built for the tests on Linux too, over
/// `notify`'s inotify, which also ends the watch of a folder that is removed.
#[cfg(any(not(target_os = "linux"), test))]
mod native {
    use super::*;
    use notify::Watcher;
    use std::sync::{Condvar, Mutex, MutexGuard, PoisonError, Weak};
    use std::time::Instant;

    /// How long after a failed try an ended watch is tried again: this, then
    /// twice as long each time, up to [`FALLBACK_POLL`].
    const REWATCH_FIRST: Duration = Duration::from_secs(1);

    /// How often a watched folder's path is looked at, where a watch can end,
    /// for whether it still names the folder watched. A watch holds the folder,
    /// not its path, and Windows says nothing when the folder is moved.
    const ROOT_CHECK_EVERY: Duration = Duration::from_secs(2);

    /// A native watcher on one folder. Where a watch can end, a thread
    /// ([`Native::guard`]) puts it back, and ends when this is dropped.
    pub struct Native {
        root: PathBuf,
        send: tokio::sync::mpsc::UnboundedSender<Change>,
        /// `None` until it watches. Never held by the watcher's own callback:
        /// on Windows a watcher call waits for the thread that runs it.
        pub(super) watcher: Mutex<Option<notify::RecommendedWatcher>>,
        /// Never held across a watcher call, nor with `watcher`.
        pub(super) repair: Arc<Repair>,
    }

    /// What the thread that puts a watch back is told, kept apart from the
    /// watch so it can wait on it without holding the watch.
    #[derive(Debug, Default)]
    pub(super) struct Repair {
        pub(super) state: Mutex<RepairState>,
        told: Condvar,
    }

    #[derive(Debug, Default, PartialEq)]
    pub(super) struct RepairState {
        /// The watch ended, and the thread has not seen so yet.
        pub(super) ended: bool,
        /// The watch was dropped.
        stopped: bool,
        /// Tries since the watch last held.
        pub(super) tries: u32,
        /// When it was last put back.
        pub(super) back_at: Option<Instant>,
    }

    impl RepairState {
        /// How long to wait before the next try: none at first, then ever
        /// longer, until a watch put back has held for [`FALLBACK_POLL`]. So
        /// neither a folder gone for good nor a watch that ends as soon as it
        /// starts is tried in a tight loop.
        pub(super) fn wait(&mut self, now: Instant) -> Duration {
            if self.back_at.take().is_some_and(|at| now.saturating_duration_since(at) >= FALLBACK_POLL) {
                self.tries = 0;
            }
            let wait = match self.tries {
                0 => Duration::ZERO,
                tries => REWATCH_FIRST.saturating_mul(1 << (tries - 1).min(16)).min(FALLBACK_POLL),
            };
            self.tries = self.tries.saturating_add(1);
            wait
        }
    }

    impl Repair {
        fn tell(&self, tell: impl FnOnce(&mut RepairState)) {
            tell(&mut lock(&self.state));
            self.told.notify_all();
        }

        /// Waits up to `most`, or until the watch is dropped or `until` holds.
        fn wait(&self, most: Duration, until: impl Fn(&RepairState) -> bool) -> MutexGuard<'_, RepairState> {
            let waited = self.told.wait_timeout_while(lock(&self.state), most, |state| !state.stopped && !until(state));
            waited.unwrap_or_else(PoisonError::into_inner).0
        }
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Watch `root`. `ends`: whether the system ends a watch it reports an
    /// error for, and one whose folder is removed, even if the folder comes
    /// back, and keeps one on a folder that is moved (Windows): such a watch is
    /// put back. FSEvents watches a path, whatever is there, and needs none of
    /// it: no thread is started.
    pub fn start(root: &Path, send: tokio::sync::mpsc::UnboundedSender<Change>, ends: bool) -> notify::Result<Arc<Native>> {
        start_looking(root, send, ends.then_some(ROOT_CHECK_EVERY))
    }

    /// As [`start`]: where a watch `ends`, its folder's path is looked at every
    /// `look_every`.
    pub(super) fn start_looking(root: &Path, send: tokio::sync::mpsc::UnboundedSender<Change>, look_every: Option<Duration>) -> notify::Result<Arc<Native>> {
        let ends = look_every.is_some();
        let native = Arc::new(Native { root: root.to_owned(), send: send.clone(), watcher: Mutex::default(), repair: Arc::default() });
        let mapper = Mapper::new(root);
        let (folder, me) = (root.to_owned(), Arc::downgrade(&native));
        let mut watcher = notify::recommended_watcher(move |event| handle_event(&folder, &mapper, ends, &send, &me, event))?;
        // Before it is watched ([`probe_dir_id`]).
        let id = if ends { probe_dir_id(root) } else { None };
        watcher.watch(root, notify::RecursiveMode::Recursive)?;
        *lock(&native.watcher) = Some(watcher);
        if let Some(every) = look_every {
            let (me, repair) = (Arc::downgrade(&native), native.repair.clone());
            let guard = move || Native::guard(&me, &repair, id, every);
            if let Err(err) = std::thread::Builder::new().name("pill-node-rewatch".into()).spawn(guard) {
                tracing::warn!(folder = %root.display(), error = %err, "a folder's watch will not be put back if it ends");
            }
        }
        Ok(native)
    }

    /// What the watcher on `root` says: its changes go to `send`, an error asks
    /// for a look at the whole folder, and a watch that ended with it (where one
    /// `ends`) is put back.
    pub(super) fn handle_event(
        root: &Path,
        mapper: &Mapper,
        ends: bool,
        send: &tokio::sync::mpsc::UnboundedSender<Change>,
        me: &Weak<Native>,
        event: notify::Result<notify::Event>,
    ) {
        let ended = ends && ended(root, &event);
        match event {
            Ok(event) => {
                for change in mapper.changes(&event) {
                    if send.send(change).is_err() {
                        return;
                    }
                }
            }
            Err(err) => {
                // Events may have been lost with it.
                tracing::warn!(folder = %root.display(), error = %err, "a folder's watch reported an error: the folder is looked at again");
                let _ = send.send(Change::All);
            }
        }
        if ended {
            Native::put_back(me);
        }
    }

    /// Whether `event` says the watch on `root` ended: Windows names the folder
    /// as it was watched, for an error and a removal both.
    pub(super) fn ended(root: &Path, event: &notify::Result<notify::Event>) -> bool {
        match event {
            Ok(event) => matches!(event.kind, notify::EventKind::Remove(_)) && event.paths.iter().any(|path| path == root),
            Err(err) => err.paths.is_empty() || err.paths.iter().any(|path| path == root),
        }
    }

    impl Drop for Native {
        fn drop(&mut self) {
            self.repair.tell(|state| state.stopped = true);
        }
    }

    impl Native {
        /// The watch ended: its thread puts it back.
        fn put_back(me: &Weak<Native>) {
            if let Some(native) = me.upgrade() {
                native.repair.tell(|state| state.ended = true);
            }
        }

        /// Puts the watch back whenever it ends, and when the folder's path no
        /// longer names the folder watched (`id`). It holds the watch only while
        /// it looks or tries, so a dropped one goes, and this with it.
        fn guard(me: &Weak<Native>, repair: &Repair, mut id: Option<FileIdentity>, every: Duration) {
            let mut watching = true;
            let mut looked = Instant::now();
            loop {
                let mut moved = false;
                if watching {
                    let told = repair.wait(every, |state| state.ended);
                    let ended = told.ended;
                    drop(told);
                    let Some(native) = me.upgrade() else { return };
                    if !ended {
                        if !root_changed(&native.root, id) {
                            continue;
                        }
                        moved = true;
                        tracing::debug!(folder = %native.root.display(), "a watched folder was moved or replaced");
                        if native.send.send(Change::All).is_err() {
                            return;
                        }
                    }
                }
                let wait = {
                    let mut state = lock(&repair.state);
                    // It may end again before it is back: tried once more then.
                    state.ended = false;
                    state.wait(Instant::now())
                };
                if !wait.is_zero() {
                    // Not to be heard meanwhile. Tried at once, the try lets go
                    // of the moved folder.
                    if moved {
                        let Some(native) = me.upgrade() else { return };
                        native.unwatch_root();
                    }
                    if repair.wait(wait, |_| false).stopped {
                        return;
                    }
                }
                let Some(native) = me.upgrade() else { return };
                watching = native.watch_again(&mut id);
                if watching {
                    lock(&repair.state).back_at = Some(Instant::now());
                } else if looked.elapsed() < FALLBACK_POLL || !native.root.exists() {
                    continue;
                }
                // Back: what changed meanwhile was not seen. Not back, though
                // the folder is there: looked at as one never watched is.
                looked = Instant::now();
                if native.send.send(Change::All).is_err() {
                    return;
                }
            }
        }

        fn unwatch_root(&self) {
            if let Some(watcher) = lock(&self.watcher).as_mut() {
                let _ = watcher.unwatch(&self.root);
            }
        }

        /// Whether it is watched again, and then which folder, in `id`.
        fn watch_again(&self, id: &mut Option<FileIdentity>) -> bool {
            // An error: the watcher let go of it already.
            self.unwatch_root();
            let again = dir_to_watch(&self.root).and_then(|now| {
                let mut slot = lock(&self.watcher);
                let watcher = slot.as_mut().ok_or_else(|| notify::Error::generic("it is still being started"))?;
                watcher.watch(&self.root, notify::RecursiveMode::Recursive)?;
                Ok(now)
            });
            match again {
                Ok(now) => {
                    *id = now;
                    true
                }
                Err(err) => {
                    tracing::debug!(folder = %self.root.display(), error = %err, "a folder's watch could not be put back yet");
                    false
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod inotify {
    use super::*;
    use std::collections::HashMap;
    use std::ffi::{CString, OsStr};
    use std::os::unix::ffi::OsStrExt;

    const FILE_EVENTS: u32 = libc::IN_CLOSE_WRITE | libc::IN_MODIFY | libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO;
    const SELF_EVENTS: u32 = libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;

    struct Fd(i32);

    impl Drop for Fd {
        fn drop(&mut self) {
            // SAFETY: the descriptor is ours and closed once.
            unsafe { libc::close(self.0) };
        }
    }

    fn add(fd: &Fd, dir: &Path, folders: &mut HashMap<i32, PathBuf>) {
        let Ok(name) = CString::new(dir.as_os_str().as_bytes()) else {
            return;
        };
        // SAFETY: a valid descriptor and a NUL-ended path.
        let wd = unsafe { libc::inotify_add_watch(fd.0, name.as_ptr(), FILE_EVENTS | SELF_EVENTS | libc::IN_ONLYDIR) };
        if wd < 0 {
            tracing::warn!(folder = %dir.display(), error = %std::io::Error::last_os_error(), "a folder could not be watched");
            return;
        }
        folders.insert(wd, dir.to_owned());
    }

    /// Watch `dir` and every folder under it. With `found`, the files in
    /// them are reported too: they came with a folder that was moved in.
    fn add_tree(fd: &Fd, dir: &Path, folders: &mut HashMap<i32, PathBuf>, found: Option<&tokio::sync::mpsc::UnboundedSender<Change>>) {
        add(fd, dir, folders);
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                add_tree(fd, &entry.path(), folders, found);
            } else if let Some(found) = found {
                let _ = found.send(Change::File(entry.path()));
            }
        }
    }

    pub fn run(root: &Path, send: &tokio::sync::mpsc::UnboundedSender<Change>, stop: &AtomicBool) -> std::io::Result<()> {
        // SAFETY: plain system call.
        let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let fd = Fd(raw);
        let mut folders = HashMap::new();
        add_tree(&fd, root, &mut folders, None);
        if folders.is_empty() {
            return Err(std::io::Error::other("the folder itself could not be watched"));
        }
        let mut buffer = vec![0u8; 64 * 1024];
        let header = std::mem::size_of::<libc::inotify_event>();
        while !stop.load(Ordering::Acquire) {
            let mut wait = libc::pollfd { fd: fd.0, events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            let ready = unsafe { libc::poll(&mut wait, 1, 500) };
            if ready <= 0 {
                if send.is_closed() {
                    return Ok(());
                }
                continue;
            }
            // SAFETY: the buffer is ours and as long as we say.
            let read = unsafe { libc::read(fd.0, buffer.as_mut_ptr().cast(), buffer.len()) };
            if read <= 0 {
                continue;
            }
            let mut at = 0usize;
            while at + header <= read as usize {
                // SAFETY: the kernel writes whole events; the header is read
                // unaligned from the buffer.
                let event: libc::inotify_event = unsafe { std::ptr::read_unaligned(buffer.as_ptr().add(at).cast()) };
                let name_bytes = &buffer[at + header..at + header + event.len as usize];
                at += header + event.len as usize;
                if event.mask & libc::IN_Q_OVERFLOW != 0 {
                    if send.send(Change::All).is_err() {
                        return Ok(());
                    }
                    continue;
                }
                let Some(dir) = folders.get(&event.wd).cloned() else {
                    continue;
                };
                if event.mask & (SELF_EVENTS | libc::IN_IGNORED) != 0 {
                    folders.remove(&event.wd);
                    if dir == root {
                        // The folder itself went: whoever reads it looks again.
                        let _ = send.send(Change::All);
                        return Ok(());
                    }
                    continue;
                }
                let end = name_bytes.iter().position(|b| *b == 0).unwrap_or(name_bytes.len());
                if end == 0 {
                    continue;
                }
                let path = dir.join(OsStr::from_bytes(&name_bytes[..end]));
                if event.mask & libc::IN_ISDIR != 0 {
                    if event.mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 {
                        add_tree(&fd, &path, &mut folders, Some(send));
                    } else if event.mask & libc::IN_MOVED_FROM != 0 && send.send(Change::All).is_err() {
                        return Ok(());
                    }
                    continue;
                }
                if send.send(Change::File(path)).is_err() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// A folder sent to the Recycle Bin as Explorer's Delete sends it, for the
/// `win_recycle_bin_*` tests of what watches folders here. They need a signed-in
/// desktop session with the bin on, so they run only when asked for, on Windows:
/// `cargo test -- --ignored win_recycle_bin_`.
#[cfg(test)]
pub(crate) mod recycle_bin {
    #[cfg(windows)]
    pub(crate) use shell::RecycleBin;

    /// The path a `$I` record of the bin says its `$R` was deleted from: 260
    /// UTF-16 units in version 1 (up to Windows 8.1), as many as it says in
    /// version 2 (Windows 10 on), NUL-ended in both.
    fn deleted_from(record: &[u8]) -> Option<String> {
        let version = u64::from_le_bytes(record.get(..8)?.try_into().ok()?);
        let (at, units) = match version {
            1 => (24, 260),
            2 => (28, u32::from_le_bytes(record.get(24..28)?.try_into().ok()?) as usize),
            _ => return None,
        };
        let path = record.get(at..)?.get(..units.checked_mul(2)?)?;
        let units = path.as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).take_while(|unit| *unit != 0);
        String::from_utf16(&units.collect::<Vec<_>>()).ok()
    }

    #[test]
    fn a_record_says_where_its_folder_was() {
        let path = r"C:\Users\Zoë\projects\app";
        let units: Vec<u8> = path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        // The version; then the size and the time it was deleted, not read.
        let head = |version: u64| [version.to_le_bytes(), [7; 8], [9; 8]].concat();
        let mut one = [head(1), units.clone()].concat();
        one.resize(24 + 520, 0);
        assert_eq!(deleted_from(&one).as_deref(), Some(path));
        let count = (units.len() as u32 / 2).to_le_bytes();
        let two = [head(2), count.to_vec(), units].concat();
        assert_eq!(deleted_from(&two).as_deref(), Some(path));
        // Cut short, of another version, or no record at all.
        assert_eq!(deleted_from(&one[..one.len() - 1]), None);
        assert_eq!(deleted_from(&two[..two.len() - 1]), None);
        assert_eq!(deleted_from(&two[..26]), None);
        assert_eq!(deleted_from(&[head(3), vec![0; 600]].concat()), None);
        assert_eq!(deleted_from(&[]), None);
    }

    #[cfg(windows)]
    mod shell {
        use std::collections::BTreeSet;
        use std::io::{Error, ErrorKind};
        use std::os::windows::ffi::OsStrExt as _;
        use std::path::{Component, Path, PathBuf, Prefix};
        use std::ptr::{null, null_mut};
        use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
        use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
        use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
        use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        use windows_sys::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW, SHFileOperationW};

        /// What every test's folder is named, then its own part.
        const TEST_FOLDER: &str = "pill-recycle-bin-test-";

        /// A test's folder of its own, and what it put in the bin of that drive.
        /// Dropped, both are deleted, and nothing else in the bin is touched: made
        /// before a watcher, it goes after it.
        pub(crate) struct RecycleBin {
            base: PathBuf,
            /// This user's part of the drive's bin.
            bin: PathBuf,
            entry: Option<Entry>,
        }

        /// One thing in the bin.
        #[derive(Clone)]
        struct Entry {
            /// `$R…`: the folder itself, moved.
            kept: PathBuf,
            /// `$I…`: where it was.
            record: PathBuf,
        }

        impl RecycleBin {
            /// A new empty folder for the test `tag`, in `PILL_WIN_RECYCLE_TEST_DIR`
            /// or else the temporary folder.
            pub(crate) fn new(tag: &str) -> Self {
                let parent = std::env::var_os("PILL_WIN_RECYCLE_TEST_DIR").filter(|dir| !dir.is_empty()).map_or_else(std::env::temp_dir, PathBuf::from);
                std::fs::create_dir_all(&parent).unwrap();
                // Long names, as the bin records them.
                let parent = plain(&std::fs::canonicalize(&parent).unwrap());
                let Some(Component::Prefix(prefix)) = parent.components().next() else {
                    panic!("{} is on no drive", parent.display());
                };
                let Prefix::Disk(drive) = prefix.kind() else {
                    panic!("{} is on no local drive: no bin", parent.display());
                };
                let bin = PathBuf::from(format!(r"{}:\$Recycle.Bin\{}", char::from(drive), user_sid()));
                let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
                let own = format!("{TEST_FOLDER}{tag}-{}-{nanos}", std::process::id());
                let base = parent.join(own);
                std::fs::create_dir(&base).unwrap();
                Self { base, bin, entry: None }
            }

            /// The test's folder, with no `\\?\` before it.
            pub(crate) fn base(&self) -> &Path {
                &self.base
            }

            /// Sends `folder`, in [`RecycleBin::base`], to the bin, and answers
            /// where it is now. Fails where it was deleted for good instead.
            pub(crate) fn recycle(&mut self, folder: &Path) -> PathBuf {
                let folder = plain(folder);
                assert!(folder.starts_with(&self.base) && folder != self.base);
                assert!(self.entry.is_none(), "one folder for each test");
                let sent = folder.clone();
                // The shell wants an apartment of its own.
                std::thread::spawn(move || send(&sent)).join().unwrap();
                assert!(!folder.exists(), "{} is still there", folder.display());
                let entry = find(&self.bin, &folder).unwrap_or_else(|| {
                    panic!(
                        "{} is gone, but {} has no $I and $R for it: run this in a signed-in \
                         desktop session (Remote Desktop, not SSH or a service), with the \
                         Recycle Bin on for that drive",
                        folder.display(),
                        self.bin.display()
                    )
                });
                self.entry.insert(entry).kept.clone()
            }

            /// Deletes what the test made, and checks that its folder and its own
            /// entry in the bin went and no other entry did.
            pub(crate) fn clear(self) {
                let Entry { kept, record } = self.entry.clone().expect("a folder was recycled");
                let (base, bin) = (self.base.clone(), self.bin.clone());
                let before = others(&bin);
                drop(self);
                assert!(!kept.exists(), "{} is still there", kept.display());
                assert!(!record.exists(), "{} is still there", record.display());
                assert!(!base.exists(), "{} is still there", base.display());
                assert!(before.is_subset(&others(&bin)), "another entry went too");
            }
        }

        impl Drop for RecycleBin {
            fn drop(&mut self) {
                if let Some(Entry { kept, record }) = self.entry.take() {
                    // The record last: without it the folder is in the bin unseen.
                    if delete(&kept) {
                        delete(&record);
                    }
                }
                delete(&self.base);
            }
        }

        /// Deletes `path`, tried for a while if something still has it open.
        /// Whether it is gone.
        fn delete(path: &Path) -> bool {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                let deleted = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
                match deleted {
                    Ok(()) => return true,
                    Err(err) if err.kind() == ErrorKind::NotFound => return true,
                    Err(err) if Instant::now() >= until => {
                        eprintln!("{} is left behind: {err}", path.display());
                        return false;
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        }

        /// `path` without `\\?\`, which the shell does not take.
        fn plain(path: &Path) -> PathBuf {
            let text = path.to_str().expect("a path in Unicode");
            PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
        }

        /// The records in `bin`: what follows `$I` in each one's name, and the
        /// path it says.
        fn records(bin: &Path) -> Vec<(String, String)> {
            let Ok(entries) = std::fs::read_dir(bin) else {
                return Vec::new();
            };
            entries
                .flatten()
                .filter_map(|entry| {
                    let id = entry.file_name().to_str()?.strip_prefix("$I")?.to_owned();
                    let from = super::deleted_from(&std::fs::read(entry.path()).ok()?)?;
                    Some((id, from))
                })
                .collect()
        }

        /// What `folder` became in `bin`, waited for a moment.
        fn find(bin: &Path, folder: &Path) -> Option<Entry> {
            let folder = folder.to_str()?.to_lowercase();
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                let found = records(bin)
                    .into_iter()
                    .filter(|(_, from)| from.to_lowercase() == folder)
                    .map(|(id, _)| Entry { kept: bin.join(format!("$R{id}")), record: bin.join(format!("$I{id}")) })
                    .find(|entry| entry.kept.is_dir());
                if found.is_some() || Instant::now() >= until {
                    return found;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }

        /// The records in `bin` of all but these tests, which may run at once.
        fn others(bin: &Path) -> BTreeSet<String> {
            let mut records = records(bin);
            records.retain(|(_, from)| !from.contains(TEST_FOLDER));
            records.into_iter().map(|(id, _)| id).collect()
        }

        /// Explorer's Delete, asking nothing and showing nothing. On a thread that
        /// has no COM apartment yet.
        fn send(folder: &Path) {
            // A list of paths, ended by an empty one.
            let from: Vec<u16> = folder.as_os_str().encode_wide().chain([0, 0]).collect();
            // SAFETY: undone below, on this thread.
            let com = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
            assert!(com >= 0, "no COM apartment: {com:#x}");
            let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT;
            let mut order = SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: from.as_ptr(), fFlags: flags as u16, ..Default::default() };
            // SAFETY: a whole order, and its list outlives the call.
            let failed = unsafe { SHFileOperationW(&mut order) };
            // SAFETY: the apartment entered above.
            unsafe { CoUninitialize() };
            let aborted = order.fAnyOperationsAborted;
            assert!(failed == 0 && aborted == 0, "{} was not recycled: error {failed:#x}, aborted {aborted}", folder.display());
        }

        /// The SID of the user this process runs as, as text: the name of their
        /// part of each drive's bin.
        fn user_sid() -> String {
            let mut token: HANDLE = null_mut();
            // SAFETY: this process's own pseudo-handle, and a place for the token.
            let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
            assert_ne!(opened, 0, "{}", Error::last_os_error());
            let mut size = 0;
            // SAFETY: asked with no buffer, it says how long one must be.
            unsafe { GetTokenInformation(token, TokenUser, null_mut(), 0, &mut size) };
            // Aligned for the pointer in it.
            let mut user = vec![0u64; (size as usize).div_ceil(8)];
            // SAFETY: an open token, and a buffer of the length given.
            let known = unsafe { GetTokenInformation(token, TokenUser, user.as_mut_ptr().cast(), size, &mut size) };
            let err = Error::last_os_error();
            // SAFETY: opened above, closed once.
            unsafe { CloseHandle(token) };
            assert!(known != 0 && !user.is_empty(), "{err}");
            let mut text = null_mut();
            // SAFETY: the call filled the buffer with a `TOKEN_USER` and the SID it
            // points to, in the same buffer.
            let written = unsafe {
                let user = &*user.as_ptr().cast::<TOKEN_USER>();
                ConvertSidToStringSidW(user.User.Sid, &mut text)
            };
            assert_ne!(written, 0, "{}", Error::last_os_error());
            // SAFETY: a NUL-ended string, read up to its end, then freed once as
            // the call asks.
            unsafe {
                let units = (0..).take_while(|at| *text.add(*at) != 0).count();
                let sid = String::from_utf16(std::slice::from_raw_parts(text, units));
                LocalFree(text.cast());
                sid.expect("a SID is ASCII")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, DataChange, Flag, ModifyKind, RemoveKind, RenameMode};
    use notify::{Event, EventKind};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn event(kind: EventKind, path: &Path) -> Event {
        Event::new(kind).add_path(path.to_owned())
    }

    #[test]
    fn a_written_made_moved_or_removed_file_is_named() {
        let root = scratch("files");
        let mapper = Mapper::new(&root);
        let file = root.join("a/b.jsonl");
        for kind in [
            EventKind::Create(CreateKind::File),
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            EventKind::Modify(ModifyKind::Name(RenameMode::Any)),
            EventKind::Remove(RemoveKind::File),
            EventKind::Any,
        ] {
            assert_eq!(mapper.changes(&event(kind, &file)), vec![Change::File(file.clone())], "{kind:?}");
        }
    }

    /// The indexer reads every file it is told of: a read must not tell it
    /// again, or it reads forever.
    #[test]
    fn a_read_is_no_change() {
        let root = scratch("reads");
        let mapper = Mapper::new(&root);
        for kind in [EventKind::Access(AccessKind::Read), EventKind::Access(AccessKind::Any)] {
            assert!(mapper.changes(&event(kind, &root.join("a.jsonl"))).is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn dropped_events_or_the_folder_going_mean_look_at_it_all() {
        let root = scratch("rescan");
        let mapper = Mapper::new(&root);
        assert_eq!(mapper.changes(&Event::new(EventKind::Other).set_flag(Flag::Rescan)), vec![Change::All]);
        assert_eq!(mapper.changes(&event(EventKind::Remove(RemoveKind::Folder), &root)), vec![Change::All]);
        assert_eq!(mapper.changes(&event(EventKind::Modify(ModifyKind::Name(RenameMode::From)), &root)), vec![Change::All]);
        assert_eq!(mapper.changes(&event(EventKind::Remove(RemoveKind::Folder), &root.join("project"))), vec![Change::All]);
        // The folder's own time or attributes: nothing under it changed.
        assert!(mapper.changes(&event(EventKind::Modify(ModifyKind::Any), &root)).is_empty());
    }

    #[test]
    fn a_folder_moved_in_names_the_files_in_it() {
        let root = scratch("moved-in");
        let mapper = Mapper::new(&root);
        let folder = root.join("project");
        std::fs::create_dir_all(folder.join("deeper")).unwrap();
        std::fs::write(folder.join("one.jsonl"), "{}").unwrap();
        std::fs::write(folder.join("deeper/two.jsonl"), "{}").unwrap();
        let mut changes = mapper.changes(&event(EventKind::Modify(ModifyKind::Name(RenameMode::To)), &folder));
        changes.sort_by_key(|change| format!("{change:?}"));
        assert_eq!(changes, vec![Change::File(folder.join("deeper/two.jsonl")), Change::File(folder.join("one.jsonl"))]);
    }

    #[test]
    fn paths_outside_the_folder_are_not_its_changes() {
        let root = scratch("outside");
        let mapper = Mapper::new(&root);
        assert!(mapper.changes(&event(EventKind::Create(CreateKind::File), Path::new("/elsewhere/x.jsonl"))).is_empty());
    }

    /// FSEvents names files by their real path: a folder reached through a
    /// symlink still gets its changes, under the name it was watched by.
    #[cfg(unix)]
    #[test]
    fn a_folder_reached_through_a_symlink_gets_its_changes_under_its_own_name() {
        let base = scratch("symlinked");
        let real = base.join("disk/projects");
        std::fs::create_dir_all(&real).unwrap();
        let link = base.join("projects");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mapper = Mapper::new(&link);
        let real_file = std::fs::canonicalize(&real).unwrap().join("p/s.jsonl");
        assert_eq!(mapper.changes(&event(EventKind::Create(CreateKind::File), &real_file)), vec![Change::File(link.join("p/s.jsonl"))]);
        let real_root = std::fs::canonicalize(&real).unwrap();
        assert_eq!(mapper.changes(&event(EventKind::Remove(RemoveKind::Folder), &real_root)), vec![Change::All]);
    }

    /// Everything told until nothing more is for a moment.
    async fn quiet(changes: &mut tokio::sync::mpsc::UnboundedReceiver<Change>) {
        while tokio::time::timeout(Duration::from_millis(400), changes.recv()).await.is_ok_and(|change| change.is_some()) {}
    }

    async fn told(changes: &mut tokio::sync::mpsc::UnboundedReceiver<Change>, want: &Change) {
        tokio::time::timeout(Duration::from_secs(30), async { while changes.recv().await.expect("the watch holds the channel") != *want {} })
            .await
            .unwrap_or_else(|_| panic!("{want:?} is told in time"));
    }

    #[test]
    fn a_native_watch_ends_with_its_own_folder_or_an_error_only() {
        let root = Path::new("/r/a");
        let removed = |path: &str| Ok(event(EventKind::Remove(RemoveKind::Folder), Path::new(path)));
        let error = || notify::Error::generic("the read failed");
        assert!(native::ended(root, &removed("/r/a")));
        assert!(native::ended(root, &Err(error())), "any folder");
        assert!(native::ended(root, &Err(error().add_path("/r/a".into()))));
        assert!(!native::ended(root, &Err(error().add_path("/r/b".into()))));
        assert!(!native::ended(root, &removed("/r/a/deep")));
        assert!(!native::ended(root, &removed("/r")));
        assert!(!native::ended(root, &Ok(event(EventKind::Modify(ModifyKind::Any), root))));
        assert!(!native::ended(root, &Ok(Event::new(EventKind::Other).set_flag(Flag::Rescan))));
    }

    /// At once, then ever less often, until a watch put back has held a while.
    #[test]
    fn an_ended_watch_is_not_put_back_in_a_loop() {
        let start = std::time::Instant::now();
        let mut repair = native::RepairState::default();
        let waits: Vec<u64> = (0..40).map(|_| repair.wait(start).as_secs()).collect();
        assert_eq!(waits[..9], [0, 1, 2, 4, 8, 16, 32, 60, 60]);
        assert!(waits[9..].iter().all(|wait| *wait == 60));
        // Put back, and ended again as soon: still the long wait.
        repair.back_at = Some(start);
        assert_eq!(repair.wait(start + Duration::from_secs(1)), FALLBACK_POLL);
        // Put back, and held.
        repair.back_at = Some(start);
        assert_eq!(repair.wait(start + FALLBACK_POLL), Duration::ZERO);
    }

    #[tokio::test]
    async fn a_native_watch_comes_back_with_its_folder() {
        let root = scratch("native-gone");
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let native = native::start(&root, send, true).unwrap();
        std::fs::remove_dir(&root).unwrap();
        // It went.
        told(&mut changes, &Change::All).await;
        quiet(&mut changes).await;
        std::fs::create_dir(&root).unwrap();
        // It is watched again.
        told(&mut changes, &Change::All).await;
        let file = root.join("s.jsonl");
        std::fs::write(&file, "{}").unwrap();
        told(&mut changes, &Change::File(file)).await;
        // The thread that put it back is done once the watch is.
        let repair = native.repair.clone();
        drop(native);
        thread_ended(&repair).await;
    }

    /// The thread that puts a watch back holds its [`native::Repair`] as long as
    /// it runs, as this test does.
    async fn thread_ended(repair: &Arc<native::Repair>) {
        let ended = tokio::time::timeout(Duration::from_secs(5), async {
            while Arc::strong_count(repair) > 1 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        assert!(ended.await.is_ok(), "{repair:?}");
    }

    /// Waits until the watcher holds nothing watched.
    async fn let_go(native: &native::Native) {
        use notify::Watcher;
        let gone = tokio::time::timeout(Duration::from_secs(30), async {
            while !native.watcher.lock().unwrap().as_ref().unwrap().watched_paths().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        assert!(gone.await.is_ok(), "the moved folder is still watched");
    }

    /// Writes `file` until it is told: its folder is watched by now, or soon.
    async fn heard_again(changes: &mut tokio::sync::mpsc::UnboundedReceiver<Change>, file: &Path) {
        let heard = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                std::fs::write(file, "{}").unwrap();
                let told = tokio::time::timeout(Duration::from_millis(200), changes.recv()).await;
                if told.is_ok_and(|change| change == Some(Change::File(file.to_owned()))) {
                    return;
                }
            }
        });
        assert!(heard.await.is_ok(), "the new folder is heard");
    }

    /// Nothing is told for a while.
    async fn told_nothing(changes: &mut tokio::sync::mpsc::UnboundedReceiver<Change>) {
        let told = tokio::time::timeout(Duration::from_millis(600), changes.recv()).await;
        assert!(told.is_err(), "{told:?}");
    }

    /// How often the tests look at the folder's path.
    const OFTEN: Option<Duration> = Some(Duration::from_millis(50));

    #[test]
    fn a_path_is_known_by_the_folder_it_names() {
        let base = scratch("probe");
        let (a, b) = (base.join("a"), base.join("b"));
        assert_eq!(probe_dir(&a), DirProbe::Gone);
        std::fs::create_dir(&a).unwrap();
        let id = probe_dir_id(&a);
        assert!(id.is_some());
        assert!(!root_changed(&a, id));
        assert!(root_changed(&a, None), "not known when it was watched: watched once more");
        std::fs::rename(&a, &b).unwrap();
        assert!(root_changed(&a, id), "moved away");
        assert!(!root_changed(&b, id), "the same folder, elsewhere");
        assert!(dir_to_watch(&a).is_err());
        std::fs::create_dir(&a).unwrap();
        assert!(root_changed(&a, id), "another folder in its place");
        std::fs::remove_dir(&a).unwrap();
        std::fs::write(&a, "x").unwrap();
        assert_eq!(probe_dir(&a), DirProbe::Gone, "a file is no folder");
        assert!(root_changed(&a, id) && dir_to_watch(&a).is_err());
        #[cfg(unix)]
        {
            // A look that fails says nothing.
            std::fs::remove_file(&a).unwrap();
            std::os::unix::fs::symlink(&a, &a).unwrap();
            assert_eq!(probe_dir(&a), DirProbe::Unknown);
            assert!(!root_changed(&a, id) && !root_changed(&a, None));
        }
    }

    /// Neither Windows nor inotify says that the watch stayed on a folder that
    /// was moved: the look at its path does, whether another is there or not.
    #[tokio::test]
    async fn a_native_watch_leaves_a_moved_folder_for_the_one_in_its_place() {
        for looked_between in [false, true] {
            let base = scratch("native-moved");
            let (root, moved) = (base.join("projects"), base.join("bin"));
            std::fs::create_dir(&root).unwrap();
            let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
            let native = native::start_looking(&root, send, OFTEN).unwrap();
            quiet(&mut changes).await;
            std::fs::rename(&root, &moved).unwrap();
            if looked_between {
                told(&mut changes, &Change::All).await;
                let_go(&native).await;
                quiet(&mut changes).await;
                // Nothing in the moved folder is told as this one's.
                std::fs::write(moved.join("stale.jsonl"), "{}").unwrap();
                told_nothing(&mut changes).await;
            }
            std::fs::create_dir(&root).unwrap();
            told(&mut changes, &Change::All).await;
            // Put back by now, or within its first waits.
            heard_again(&mut changes, &root.join("s.jsonl")).await;
            quiet(&mut changes).await;
            std::fs::write(moved.join("stale.jsonl"), "{ }").unwrap();
            told_nothing(&mut changes).await;
        }
    }

    /// A folder moved again right after its watch was put back is not listened
    /// to while the next try waits; moved back, it is watched again.
    #[tokio::test]
    async fn a_native_watch_lets_go_of_a_moved_folder_before_it_waits() {
        let base = scratch("native-waits");
        let (root, moved) = (base.join("projects"), base.join("bin"));
        std::fs::create_dir(&root).unwrap();
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let native = native::start_looking(&root, send, OFTEN).unwrap();
        // As after a few tries, the last of them just now: the next waits.
        {
            let mut state = native.repair.state.lock().unwrap();
            (state.tries, state.back_at) = (2, Some(std::time::Instant::now()));
        }
        quiet(&mut changes).await;
        std::fs::rename(&root, &moved).unwrap();
        std::fs::create_dir(&root).unwrap();
        told(&mut changes, &Change::All).await;
        let_go(&native).await;
        std::fs::remove_dir(&root).unwrap();
        std::fs::rename(&moved, &root).unwrap();
        quiet(&mut changes).await;
        told(&mut changes, &Change::All).await;
        let file = root.join("s.jsonl");
        std::fs::write(&file, "{}").unwrap();
        told(&mut changes, &Change::File(file)).await;
    }

    /// A file in the folder's place could be watched, but holds no files.
    #[tokio::test]
    async fn a_native_watch_waits_for_a_folder_where_a_file_replaced_it() {
        let base = scratch("native-file");
        let root = base.join("projects");
        std::fs::create_dir(&root).unwrap();
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let native = native::start_looking(&root, send, OFTEN).unwrap();
        quiet(&mut changes).await;
        std::fs::rename(&root, base.join("bin")).unwrap();
        std::fs::write(&root, "a file").unwrap();
        told(&mut changes, &Change::All).await;
        let_go(&native).await;
        quiet(&mut changes).await;
        std::fs::write(&root, "written again").unwrap();
        told_nothing(&mut changes).await;
        std::fs::remove_file(&root).unwrap();
        std::fs::create_dir(&root).unwrap();
        told(&mut changes, &Change::All).await;
        let file = root.join("s.jsonl");
        std::fs::write(&file, "{}").unwrap();
        told(&mut changes, &Change::File(file)).await;
    }

    /// Dropped, the thread ends at once, not at its next look.
    #[tokio::test]
    async fn the_thread_that_looks_ends_with_its_watch() {
        let root = scratch("native-thread");
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let native = native::start_looking(&root, send, Some(Duration::from_secs(3600))).unwrap();
        let repair = native.repair.clone();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(Arc::strong_count(&repair), 3, "this test's, the watch's and its thread's");
        drop(native);
        thread_ended(&repair).await;
        let ended = tokio::time::timeout(Duration::from_secs(5), async { while changes.recv().await.is_some() {} }).await;
        assert!(ended.is_ok(), "the watch still holds the channel after it was dropped");
    }

    /// Tells `native`, a watch that can end, of `err` as its watcher would.
    fn tell_error(native: &Arc<native::Native>, root: &Path, send: &tokio::sync::mpsc::UnboundedSender<Change>, err: notify::Error) {
        native::handle_event(root, &Mapper::new(root), true, send, &Arc::downgrade(native), Err(err));
    }

    fn read_failed() -> notify::Error {
        notify::Error::io(std::io::Error::other("the read failed"))
    }

    /// A fatal error, which names the folder or none.
    #[tokio::test]
    async fn a_native_watch_that_ended_with_an_error_is_put_back() {
        use notify::Watcher;
        for named in [true, false] {
            let root = scratch("native-error");
            let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
            let native = native::start(&root, send.clone(), true).unwrap();
            quiet(&mut changes).await;
            // As Windows does: the system lets go of the watch, then says so.
            native.watcher.lock().unwrap().as_mut().unwrap().unwatch(&root).unwrap();
            tell_error(&native, &root, &send, if named { read_failed().add_path(root.clone()) } else { read_failed() });
            // Told to look at once…
            assert_eq!(changes.try_recv(), Ok(Change::All));
            // …and again once it is watched.
            told(&mut changes, &Change::All).await;
            assert_eq!(native.watcher.lock().unwrap().as_ref().unwrap().watched_paths().unwrap().len(), 1);
            assert_eq!(native.repair.state.lock().unwrap().tries, 1);
            let file = root.join("s.jsonl");
            std::fs::write(&file, "{}").unwrap();
            told(&mut changes, &Change::File(file)).await;
        }
    }

    /// An error that names another folder is no end of this one's watch, though
    /// changes may have been lost with it.
    #[tokio::test]
    async fn an_error_for_another_folder_puts_no_native_watch_back() {
        let root = scratch("native-other");
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let native = native::start(&root, send.clone(), true).unwrap();
        quiet(&mut changes).await;
        tell_error(&native, &root, &send, read_failed().add_path(root.with_extension("other")));
        assert_eq!(changes.try_recv(), Ok(Change::All));
        told_nothing(&mut changes).await;
        assert_eq!(*native.repair.state.lock().unwrap(), native::RepairState::default());
        let file = root.join("s.jsonl");
        std::fs::write(&file, "{}").unwrap();
        told(&mut changes, &Change::File(file)).await;
    }

    /// Removed with what was in it: let go while it is gone, and watched again
    /// once it is back.
    #[tokio::test]
    async fn a_native_watch_comes_back_with_a_folder_removed_with_its_files() {
        let root = scratch("native-emptied");
        std::fs::create_dir(root.join("deep")).unwrap();
        for file in ["one.jsonl", "deep/two.jsonl"] {
            std::fs::write(root.join(file), "{}").unwrap();
        }
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let native = native::start(&root, send, true).unwrap();
        quiet(&mut changes).await;
        std::fs::remove_dir_all(&root).unwrap();
        told(&mut changes, &Change::All).await;
        let_go(&native).await;
        quiet(&mut changes).await;
        std::fs::create_dir(&root).unwrap();
        told(&mut changes, &Change::All).await;
        let file = root.join("s.jsonl");
        std::fs::write(&file, "{}").unwrap();
        told(&mut changes, &Change::File(file)).await;
    }

    /// Made again before anything could be put back: the new folder is heard,
    /// however the end of the old one's watch was told.
    #[tokio::test]
    async fn a_native_watch_hears_a_folder_removed_and_made_again_at_once() {
        use notify::Watcher;
        for _ in 0..5 {
            let root = scratch("native-at-once");
            std::fs::write(root.join("one.jsonl"), "{}").unwrap();
            let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
            let native = native::start(&root, send, true).unwrap();
            quiet(&mut changes).await;
            std::fs::remove_dir_all(&root).unwrap();
            // Windows may keep the name until the watch lets go of the folder.
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while let Err(err) = std::fs::create_dir(&root) {
                assert!(std::time::Instant::now() < until, "{err}");
                std::thread::sleep(Duration::from_millis(5));
            }
            heard_again(&mut changes, &root.join("s.jsonl")).await;
            assert_eq!(native.watcher.lock().unwrap().as_ref().unwrap().watched_paths().unwrap().len(), 1);
        }
    }

    /// Explorer's Delete on a watched folder: the watch the node starts finds it
    /// gone, says nothing of it in the bin, and hears the one made in its place.
    #[cfg(windows)]
    #[ignore = "sends a folder to the Recycle Bin: needs a signed-in desktop session"]
    #[tokio::test]
    async fn win_recycle_bin_node_watch() {
        // Before the watch, so that is let go before the bin is cleared.
        let mut bin = recycle_bin::RecycleBin::new("node-watch");
        let root = bin.base().join("projects");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("seed.jsonl"), "{}").unwrap();
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let watch = watch(&root, send);
        assert!(watch._native.is_some(), "the system's own watcher, not the fallback");
        quiet(&mut changes).await;
        let before = root.join("before.jsonl");
        std::fs::write(&before, "{}").unwrap();
        told(&mut changes, &Change::File(before)).await;
        quiet(&mut changes).await;

        let recycled = bin.recycle(&root);
        // Known to be gone at the next look, and let go right after.
        told(&mut changes, &Change::All).await;
        quiet(&mut changes).await;
        std::fs::write(recycled.join("stale.jsonl"), "{}").unwrap();
        told_nothing(&mut changes).await;

        std::fs::create_dir(&root).unwrap();
        told(&mut changes, &Change::All).await;
        let after = root.join("after.jsonl");
        std::fs::write(&after, "{}").unwrap();
        told(&mut changes, &Change::File(after)).await;
        quiet(&mut changes).await;
        std::fs::write(recycled.join("stale.jsonl"), "{ }").unwrap();
        told_nothing(&mut changes).await;

        drop(watch);
        bin.clear();
    }

    /// Dropped while its folder is gone, the watch ends with the thread that
    /// would put it back.
    #[tokio::test]
    async fn a_native_watch_dropped_while_gone_lets_go_of_the_channel() {
        let root = scratch("native-dropped");
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let native = native::start(&root, send, true).unwrap();
        std::fs::remove_dir(&root).unwrap();
        told(&mut changes, &Change::All).await;
        quiet(&mut changes).await;
        assert!(native.repair.state.lock().unwrap().tries > 0);
        let repair = native.repair.clone();
        drop(native);
        thread_ended(&repair).await;
        let ended = tokio::time::timeout(Duration::from_secs(5), async { while changes.recv().await.is_some() {} }).await;
        assert!(ended.is_ok(), "the watch still holds the channel after it was dropped");
    }

    /// macOS watches the path, whatever is there: nothing is put back or looked
    /// at, and no thread is started to.
    #[tokio::test]
    async fn a_native_watch_that_does_not_end_is_left_alone() {
        let root = scratch("native-left");
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let native = native::start(&root, send, false).unwrap();
        std::fs::remove_dir(&root).unwrap();
        told(&mut changes, &Change::All).await;
        quiet(&mut changes).await;
        std::fs::create_dir(&root).unwrap();
        std::fs::rename(&root, root.with_extension("moved")).unwrap();
        told_nothing(&mut changes).await;
        assert_eq!(*native.repair.state.lock().unwrap(), native::RepairState::default());
        assert_eq!(Arc::strong_count(&native.repair), 1);
        let _ = std::fs::remove_dir(root.with_extension("moved"));
    }

    #[test]
    fn the_fallback_looks_again_at_most_once_a_minute() {
        assert!(FALLBACK_POLL >= Duration::from_secs(60));
    }

    /// The safety look is hourly unless told otherwise, and no setting makes
    /// it walk the folder more than once a minute.
    #[test]
    fn the_safety_look_is_hourly_and_floored_at_a_minute() {
        assert_eq!(SAFETY_LOOK, Duration::from_secs(3600));
        assert_eq!(parse_safety_look(None), SAFETY_LOOK);
        assert_eq!(parse_safety_look(Some("soon")), SAFETY_LOOK);
        assert_eq!(parse_safety_look(Some("-1")), SAFETY_LOOK);
        assert_eq!(parse_safety_look(Some("0")), MIN_SAFETY_LOOK);
        assert_eq!(parse_safety_look(Some("10")), MIN_SAFETY_LOOK);
        assert_eq!(parse_safety_look(Some("59999")), MIN_SAFETY_LOOK);
        assert_eq!(MIN_SAFETY_LOOK, Duration::from_secs(60));
        assert_eq!(parse_safety_look(Some(" 120000 ")), Duration::from_secs(120));
    }

    #[test]
    fn the_fallback_asks_for_the_whole_folder_and_stops_when_dropped() {
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || poll(&send, &stopped, Duration::from_millis(20)));
        assert_eq!(changes.blocking_recv(), Some(Change::All));
        stop.store(true, Ordering::Release);
        let asked = std::time::Instant::now();
        thread.join().unwrap();
        assert!(asked.elapsed() < STOP_CHECK * 3, "{:?}", asked.elapsed());
    }

    /// A long interval does not keep the thread alive past its watch.
    #[test]
    fn the_fallback_does_not_outlive_its_watch_by_its_interval() {
        let (send, _changes) = tokio::sync::mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || poll(&send, &stopped, FALLBACK_POLL));
        std::thread::sleep(Duration::from_millis(50));
        stop.store(true, Ordering::Release);
        let asked = std::time::Instant::now();
        thread.join().unwrap();
        assert!(asked.elapsed() < STOP_CHECK * 3, "{:?}", asked.elapsed());
    }

    /// The live watch (inotify on Linux, FSEvents on macOS): a file made
    /// and written is named, and dropping the watch lets go of the channel.
    #[tokio::test]
    async fn a_live_watch_names_a_new_file_and_ends_when_dropped() {
        let root = scratch("live");
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let watch = watch(&root, send);
        // FSEvents starts its stream a moment after it is asked.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let file = root.join("s.jsonl");
        std::fs::write(&file, "{}\n").unwrap();
        let named = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match changes.recv().await {
                    Some(Change::File(path)) if path == file => return true,
                    Some(_) => continue,
                    None => return false,
                }
            }
        })
        .await
        .expect("the new file is named in time");
        assert!(named);
        drop(watch);
        let ended = tokio::time::timeout(Duration::from_secs(5), async {
            while changes.recv().await.is_some() {}
        })
        .await;
        assert!(ended.is_ok(), "the watch still holds the channel after it was dropped");
    }
}
