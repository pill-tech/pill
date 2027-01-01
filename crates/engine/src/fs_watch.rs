//! FsWatchHub — one `notify` watcher shared by every subsystem that live-watches
//! folders (diff-sync checkouts, space folders).
//!
//! Every `notify::RecommendedWatcher` owns a dedicated OS thread (the FSEvents
//! run loop on macOS, the inotify loop on Linux). One watcher per checkout and
//! per space folder put ~25-30 idle threads on a normal device at boot. The hub
//! instead installs every path on a single watcher and routes each event to
//! the registrations whose path covers it, so the whole engine pays for one
//! watcher thread. Exception: inotify/kqueue get one watcher per installed
//! root (see [`SHARED_WATCHER`]); they still share the routing and batching.
//!
//! Semantics match a private watcher per registration:
//!
//! - a [`notify::RecursiveMode::NonRecursive`] registration only sees events for
//!   its folder and that folder's direct children (notify's own rule);
//! - pathless events (inotify queue overflow → rescan) reach every registration,
//!   since an overflow loses events for all of them;
//! - a rescan that names a path (FSEvents: "look at this folder and all below
//!   it again") reaches the registrations that cover the path and those at or
//!   under it, no others;
//! - dropping the [`FsWatch`] handle stops delivery immediately and releases the
//!   OS watch once no other registration needs it.
//!
//! Handlers also receive synthetic *rescan* events
//! ([`notify::Event::need_rescan`]): once when the registration's watch goes
//! live (anything before that was unobserved), and whenever events may have
//! been lost (see below). Callers treat them like any change.
//!
//! **Batching.** Registration changes are coalesced on a worker thread
//! ([`BATCH_QUIET`] of quiet, at most [`BATCH_MAX`]) and applied in one pass, so
//! a boot or a burst of entries is one reconcile, not one per path. The worker
//! ends once all is applied, except on Windows ([`WATCHES_END`]): there it stays
//! while any OS watch is installed or waits to be tried again.
//!
//! **Restart gaps.** notify's FSEvents backend stops the stream, joins its
//! thread and starts a new one when a `watch`/`unwatch` changes the stream's
//! roots. notify 7 started it from "now", dropping every other path's events
//! for that moment; notify 9 resumes from the last event id, so the bridge
//! below is a second cover, and may deliver an event twice (callers
//! debounce). While a pass changes the main watcher, the hub runs
//! a temporary *bridge* stream on the surviving paths' common ancestor, started
//! before the first restart and stopped after the last: the surviving paths
//! stay covered throughout and nothing needs re-capturing. If the bridge cannot
//! be opened, the pass ends by sending a rescan to every registration that was
//! live across it (one per registration per pass; callers debounce). inotify
//! and Windows watches are per path and never restart, so neither applies.
//!
//! OS watches are the minimal cover of the registrations: identical paths are
//! installed once (recursive if any registration wants recursion) and a path
//! under a recursively watched ancestor is not installed separately. When the
//! covering watch of a live registration is replaced (a nested path takes over
//! from a dropped recursive ancestor, a mode change), the registration gets a
//! rescan: the swap itself was unobserved.
//!
//! Watch failures (the folder vanished, inotify limits) are logged and the
//! registration stays without a live watch, exactly like a private watcher
//! whose `watch()` failed — callers keep their repair ticks for that case.
//!
//! **Ended watches.** On Windows a live watch can end by itself
//! ([`WATCHES_END`]): notify reports a fatal read error, or the removal of the
//! watched folder, and drops the watch. The hub then installs it again, at once
//! and after that ever less often ([`Rewatch`]), for as long as something
//! registers it. Its registrations get a rescan when it is back, or, if it
//! can't be put back at once, one then and one when it is.
//!
//! **Moved roots.** There a watch holds the folder, not its path, and notify
//! says nothing when the folder is moved on its volume (Explorer's Delete moves
//! it to the Recycle Bin): the watch goes on reporting the moved folder under
//! the old path, deaf to a new one there. So every [`ROOT_CHECK_EVERY`] the hub
//! looks at whether each installed path still names the folder it was
//! installed on ([`root_changed`]); a watch whose path does not has ended.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use notify::Watcher as _;

/// A batch applies once registrations have been quiet this long…
const BATCH_QUIET: Duration = Duration::from_millis(100);
/// …or this long after its first change, whichever comes first.
const BATCH_MAX: Duration = Duration::from_secs(1);
/// Whether a watch change restarts the stream for every path (FSEvents).
const STREAM_RESTARTS_ON_CHANGE: bool = cfg!(target_os = "macos");
/// Whether every root can share one watcher. inotify (and kqueue) build a
/// recursive watch by walking the tree *following symlinks*, so in a shared
/// instance a checkout that symlinks into another checkout (`npm link`) would
/// alias that checkout's watch descriptors: its events would be relabelled
/// and unwatching either root would strip the other. Those backends get one
/// watcher per installed root instead, exactly as before the hub.
const SHARED_WATCHER: bool = cfg!(any(target_os = "macos", windows));
/// Whether the system ends a watch it reports an error for, and one whose
/// folder is removed, even if the folder comes back (Windows). FSEvents
/// watches a path, whatever is there, and reports no errors. inotify reports
/// one for each folder it couldn't add, which watching again would only
/// repeat.
pub(crate) const WATCHES_END: bool = cfg!(windows);
/// How long after a failed try an ended watch is tried again: this, then twice
/// as long each time…
const REWATCH_FIRST: Duration = Duration::from_secs(1);
/// …up to this. A folder gone for good costs one look at its path this often.
const REWATCH_MAX: Duration = Duration::from_secs(60);
/// How often a watched path is looked at, where [`WATCHES_END`], for whether it
/// still names the folder watched.
pub(crate) const ROOT_CHECK_EVERY: Duration = Duration::from_secs(2);

type Handler = Arc<dyn Fn(&notify::Event) + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The synthetic "anything may have changed" signal.
fn rescan_event() -> notify::Event {
    notify::Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan)
}

/// Whether `event` says the watch on `root` ended, where [`WATCHES_END`]:
/// Windows names the folder as it was watched, for an error and a removal both.
pub(crate) fn watch_ended(root: &Path, event: &notify::Result<notify::Event>) -> bool {
    match event {
        Ok(event) => {
            matches!(event.kind, notify::EventKind::Remove(_))
                && event.paths.iter().any(|path| path == root)
        }
        Err(err) => err.paths.is_empty() || err.paths.iter().any(|path| path == root),
    }
}

/// What makes a folder the same folder, wherever it is moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DirId {
    /// NTFS and ReFS.
    #[cfg(windows)]
    FileId128 { volume: u64, id: u128 },
    /// Drives that keep no such id (FAT32, exFAT, some shares).
    #[cfg(windows)]
    HandleIndex { volume: u32, index: u64 },
    #[cfg(unix)]
    Unix { dev: u64, ino: u64 },
}

/// What a look at a path found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DirProbe {
    /// A folder, and which one; `None` where its drive can't say.
    Dir(Option<DirId>),
    /// No folder: nothing, or something else. A share Windows can't find is
    /// one too: its watch is dead, and is tried ever less often.
    Gone,
    /// The look failed (access denied, say), which says nothing of the folder.
    Unknown,
}

/// Which folder `path` names, links followed as a watch follows them. The
/// folder is not held open past the look, which would keep it from being
/// removed.
pub(crate) fn probe_dir(path: &Path) -> DirProbe {
    look_at_dir(path).unwrap_or_else(|err| match err.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => DirProbe::Gone,
        _ => DirProbe::Unknown,
    })
}

#[cfg(unix)]
fn look_at_dir(path: &Path) -> std::io::Result<DirProbe> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::metadata(path)?;
    if !meta.is_dir() {
        return Ok(DirProbe::Gone);
    }
    Ok(DirProbe::Dir(Some(DirId::Unix {
        dev: meta.dev(),
        ino: meta.ino(),
    })))
}

#[cfg(windows)]
fn look_at_dir(path: &Path) -> std::io::Result<DirProbe> {
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdInfo,
        GetFileInformationByHandle, GetFileInformationByHandleEx,
    };

    let unsupported = |err: &std::io::Error| {
        err.raw_os_error().is_some_and(|code| {
            [
                ERROR_INVALID_PARAMETER,
                ERROR_NOT_SUPPORTED,
                ERROR_INVALID_FUNCTION,
            ]
            .contains(&(code as u32))
        })
    };
    let dir = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    if !dir.metadata()?.is_dir() {
        return Ok(DirProbe::Gone);
    }
    let mut info = FILE_ID_INFO::default();
    // SAFETY: a handle held open, and a buffer of the class's own type and size.
    let known = unsafe {
        GetFileInformationByHandleEx(
            dir.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if known != 0 {
        return Ok(DirProbe::Dir(Some(DirId::FileId128 {
            volume: info.VolumeSerialNumber,
            id: u128::from_le_bytes(info.FileId.Identifier),
        })));
    }
    let err = std::io::Error::last_os_error();
    if !unsupported(&err) {
        return Err(err);
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: a handle held open, and the struct the call fills.
    if unsafe { GetFileInformationByHandle(dir.as_raw_handle(), &mut info) } != 0 {
        return Ok(DirProbe::Dir(Some(DirId::HandleIndex {
            volume: info.dwVolumeSerialNumber,
            index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        })));
    }
    let err = std::io::Error::last_os_error();
    if unsupported(&err) {
        return Ok(DirProbe::Dir(None));
    }
    Err(err)
}

/// Which folder `path` names, if that can be told. Asked *before* the path is
/// watched: a folder that changes in between is then only watched once more,
/// where asked after, the watch would be deaf for good.
pub(crate) fn probe_dir_id(path: &Path) -> Option<DirId> {
    match probe_dir(path) {
        DirProbe::Dir(id) => id,
        DirProbe::Gone | DirProbe::Unknown => None,
    }
}

/// As [`probe_dir_id`], to watch `path` again: an error where no folder is
/// there. A file would be watched too, and found to be no folder ever after.
pub(crate) fn dir_to_watch(path: &Path) -> notify::Result<Option<DirId>> {
    match probe_dir(path) {
        DirProbe::Dir(id) => Ok(id),
        DirProbe::Gone => Err(notify::Error::path_not_found().add_path(path.to_path_buf())),
        DirProbe::Unknown => Ok(None),
    }
}

/// Whether `path` no longer names the folder `expected` ([`probe_dir_id`]) that
/// is watched there. A look that failed is no change: a healthy watch stays.
pub(crate) fn root_changed(path: &Path, expected: Option<DirId>) -> bool {
    match probe_dir(path) {
        DirProbe::Dir(id) => id != expected,
        DirProbe::Gone => true,
        DirProbe::Unknown => false,
    }
}

/// When a watch that ended is put back: at once, unless it was put back less
/// than [`REWATCH_MAX`] ago, then ever less often. So neither a folder gone for
/// good nor a watch that ends as soon as it starts is tried in a tight loop.
#[derive(Debug, Default)]
pub(crate) struct Rewatch {
    /// Tries since the watch last held.
    tries: u32,
    /// When it was last put back; `None` while it is not.
    back_at: Option<Instant>,
    due: Option<Instant>,
}

impl Rewatch {
    /// The watch ended.
    pub(crate) fn ended(&mut self, now: Instant) {
        if self.due.is_some() {
            return;
        }
        if let Some(back_at) = self.back_at.take()
            && now.saturating_duration_since(back_at) >= REWATCH_MAX
        {
            self.tries = 0;
        }
        self.due = Some(now + self.delay());
    }

    /// A try to put it back failed.
    pub(crate) fn failed(&mut self, now: Instant) {
        self.tries = self.tries.saturating_add(1);
        self.due = Some(now + self.delay());
    }

    /// It is back.
    pub(crate) fn back(&mut self, now: Instant) {
        self.tries = self.tries.saturating_add(1);
        self.back_at = Some(now);
        self.due = None;
    }

    /// When to try next, while the watch is not back.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.due
    }

    fn delay(&self) -> Duration {
        match self.tries {
            0 => Duration::ZERO,
            tries => REWATCH_FIRST
                .saturating_mul(1 << (tries - 1).min(16))
                .min(REWATCH_MAX),
        }
    }
}

struct Registration {
    /// Canonical path — what FSEvents/inotify report events under.
    path: PathBuf,
    recursive: bool,
    handler: Handler,
    /// Shared with the [`FsWatch`]: an installed OS watch covers `path`.
    attached: Arc<AtomicBool>,
}

impl Registration {
    fn covers(&self, path: &Path) -> bool {
        path.starts_with(&self.path)
            && (self.recursive || path == self.path || path.parent() == Some(self.path.as_path()))
    }

    /// Whether `event` is this registration's to hear.
    fn hears(&self, event: &notify::Event) -> bool {
        event.paths.is_empty()
            || event.paths.iter().any(|path| {
                self.covers(path) || (event.need_rescan() && self.path.starts_with(path))
            })
    }
}

#[derive(Default)]
struct Routes {
    next_id: u64,
    regs: HashMap<u64, Registration>,
    /// Where [`WATCHES_END`]: the paths installed, one being installed
    /// included, whether or not anything still registers them.
    installed: HashSet<PathBuf>,
}

#[derive(Default)]
struct OsState {
    /// The shared watcher ([`SHARED_WATCHER`] backends). Created lazily on the
    /// first install. On macOS an FSEvents watcher with no paths has no
    /// run-loop thread at all.
    watcher: Option<notify::RecommendedWatcher>,
    /// One watcher per installed root on the other backends. Dropping one
    /// closes its instance, releasing every OS watch it added — including
    /// those a failed recursive `watch` left behind.
    roots: HashMap<PathBuf, notify::RecommendedWatcher>,
    /// Canonical path → recursive, as installed.
    installed: HashMap<PathBuf, bool>,
    /// Where [`WATCHES_END`]: the folder each installed path named when it was
    /// installed.
    installed_ids: HashMap<PathBuf, Option<DirId>>,
    /// When the installed paths are next looked at ([`root_changed`]).
    next_root_check: Option<Instant>,
    /// Wanted paths whose watch failed. Not retried while still wanted (every
    /// FSEvents watch/unwatch restarts the stream for *all* paths); forgotten
    /// once nothing registers them, so a fresh registration retries. Those in
    /// `rewatch` are retried when due.
    failed: HashSet<PathBuf>,
    /// Wanted paths that lost a live watch ([`WATCHES_END`]).
    rewatch: HashMap<PathBuf, Rewatch>,
}

#[derive(Default)]
struct Batch {
    /// Bumped on every registration change.
    generation: u64,
    /// A batch worker thread is pending or applying.
    worker: bool,
}

#[derive(Default)]
struct Stats {
    /// Passes that changed the main watcher.
    passes: AtomicUsize,
    /// Bridge streams opened.
    bridges: AtomicUsize,
    /// The last [`Batch::generation`] a worker applied.
    applied: AtomicU64,
}

pub(crate) struct FsWatchHub {
    /// Shared with the watcher callbacks. Never held across a watcher call:
    /// FSEvents `watch`/`unwatch`/drop stop and join the run-loop thread,
    /// which may be inside the callback waiting on this lock.
    routes: Arc<Mutex<Routes>>,
    /// Serializes OS watch changes. Held across watcher calls, which on
    /// Windows wait for the thread the callback runs on: the callback must
    /// never take it.
    os: Mutex<OsState>,
    /// Installed paths whose watch ended, as the callback was told; `None` for
    /// an error that named none, which may be any of them.
    ended: Mutex<HashSet<Option<PathBuf>>>,
    batch: Mutex<Batch>,
    /// Told of every registration change, for a worker waiting to retry.
    changed: Condvar,
    /// The hub itself, for the callbacks and the batch worker.
    me: Weak<FsWatchHub>,
    restarts_on_change: bool,
    /// [`SHARED_WATCHER`]; a field so tests can drive both modes.
    shared_watcher: bool,
    /// [`WATCHES_END`]; a field so tests can drive both modes.
    watches_end: bool,
    /// [`ROOT_CHECK_EVERY`]; a field so tests can look more often, or (`None`)
    /// never.
    root_check_every: Option<Duration>,
    bridge_enabled: AtomicBool,
    #[cfg_attr(not(test), allow(dead_code))]
    stats: Stats,
}

/// A registration. Dropping it stops delivery and releases the OS watch.
pub(crate) struct FsWatch {
    hub: Arc<FsWatchHub>,
    id: u64,
    attached: Arc<AtomicBool>,
}

impl FsWatch {
    /// Whether an installed OS watch currently covers the path. False until
    /// the registration's batch applies, and for good if the watch failed.
    pub(crate) fn is_live(&self) -> bool {
        self.attached.load(Ordering::Acquire)
    }
}

impl Drop for FsWatch {
    fn drop(&mut self) {
        if lock(&self.hub.routes).regs.remove(&self.id).is_some() {
            self.hub.schedule();
        }
    }
}

/// Resets [`Batch::worker`] if a pass panics, so later changes still get a
/// worker. A normal exit resets it in [`FsWatchHub::run_batches`] itself.
struct WorkerGuard<'a>(&'a FsWatchHub);

impl Drop for WorkerGuard<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            lock(&self.0.batch).worker = false;
        }
    }
}

impl FsWatchHub {
    pub(crate) fn new() -> Arc<Self> {
        Self::with(
            STREAM_RESTARTS_ON_CHANGE,
            SHARED_WATCHER,
            WATCHES_END,
            Some(ROOT_CHECK_EVERY),
        )
    }

    fn with(
        restarts_on_change: bool,
        shared_watcher: bool,
        watches_end: bool,
        root_check_every: Option<Duration>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            routes: Arc::new(Mutex::new(Routes::default())),
            os: Mutex::new(OsState::default()),
            ended: Mutex::default(),
            batch: Mutex::new(Batch::default()),
            changed: Condvar::new(),
            me: me.clone(),
            restarts_on_change,
            shared_watcher,
            watches_end,
            root_check_every,
            bridge_enabled: AtomicBool::new(true),
            stats: Stats::default(),
        })
    }

    /// The process-wide hub.
    pub(crate) fn global() -> Arc<Self> {
        static HUB: OnceLock<Arc<FsWatchHub>> = OnceLock::new();
        HUB.get_or_init(Self::new).clone()
    }

    /// Route events under `path` to `handler` until the returned handle drops.
    /// Returns at once; the OS watch is installed by the next batch, which
    /// then sends `handler` a rescan event. Canonicalizes `path` (a blocking
    /// stat) — call from the blocking pool.
    pub(crate) fn watch(
        self: &Arc<Self>,
        path: &Path,
        mode: notify::RecursiveMode,
        handler: impl Fn(&notify::Event) + Send + Sync + 'static,
    ) -> FsWatch {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let attached = Arc::new(AtomicBool::new(false));
        let id = {
            let mut routes = lock(&self.routes);
            routes.next_id += 1;
            let id = routes.next_id;
            routes.regs.insert(
                id,
                Registration {
                    path,
                    recursive: matches!(mode, notify::RecursiveMode::Recursive),
                    handler: Arc::new(handler),
                    attached: attached.clone(),
                },
            );
            id
        };
        self.schedule();
        FsWatch {
            hub: self.clone(),
            id,
            attached,
        }
    }

    /// Note a registration change; start a batch worker unless one is pending.
    /// The worker is a plain thread (not the tokio blocking pool): a task queued
    /// on a runtime that shuts down before running it would leave `worker` set
    /// and wedge the hub for the rest of the process. It ends once all is
    /// applied; where [`WATCHES_END`] it stays while any OS watch is installed
    /// or waits to be tried again.
    fn schedule(self: &Arc<Self>) {
        if let Err(err) = self.wake_worker() {
            tracing::debug!(error = %err, "fs-watch: batch worker spawn failed; applying inline");
            self.apply();
        }
    }

    /// Have a batch worker apply what changed. Never applies it here, so the
    /// watcher callback may call it.
    fn wake_worker(self: &Arc<Self>) -> std::io::Result<()> {
        {
            let mut batch = lock(&self.batch);
            batch.generation += 1;
            if batch.worker {
                self.changed.notify_all();
                return Ok(());
            }
            batch.worker = true;
        }
        let hub = self.clone();
        std::thread::Builder::new()
            .name("fs-watch batch".into())
            .spawn(move || hub.run_batches())
            .map(drop)
            .inspect_err(|_| lock(&self.batch).worker = false)
    }

    /// What the watcher says: a change goes to the registrations it concerns,
    /// and a watch that ended is noted for the batch worker to put back.
    fn heard(me: &Weak<Self>, routes: &Mutex<Routes>, event: notify::Result<notify::Event>) {
        let hub = || me.upgrade().filter(|hub| hub.watches_end);
        match event {
            Ok(event) => {
                dispatch(routes, &event);
                if matches!(event.kind, notify::EventKind::Remove(_))
                    && let Some(hub) = hub()
                {
                    // An installed path may have no registration for a moment:
                    // its handle dropped, its batch not applied yet.
                    let ended: Vec<PathBuf> = {
                        let routes = lock(routes);
                        let watched = |path: &&PathBuf| {
                            routes.installed.contains(*path)
                                || routes.regs.values().any(|reg| reg.path == **path)
                        };
                        event.paths.iter().filter(watched).cloned().collect()
                    };
                    if !ended.is_empty() {
                        hub.note_ended(ended.into_iter().map(Some));
                    }
                }
            }
            Err(err) => {
                let Some(hub) = hub() else {
                    tracing::debug!(error = %err, "fs-watch: watcher error");
                    return;
                };
                tracing::warn!(error = %err, "fs-watch: a watch ended with an error; watching again");
                if err.paths.is_empty() {
                    hub.note_ended([None]);
                } else {
                    hub.note_ended(err.paths.into_iter().map(Some));
                }
            }
        }
    }

    fn note_ended(self: &Arc<Self>, ended: impl IntoIterator<Item = Option<PathBuf>>) {
        lock(&self.ended).extend(ended);
        if let Err(err) = self.wake_worker() {
            // The next registration change puts it back.
            tracing::warn!(error = %err, "fs-watch: batch worker spawn failed");
        }
    }

    fn run_batches(&self) {
        let _guard = WorkerGuard(self);
        loop {
            let started = Instant::now();
            let mut seen = lock(&self.batch).generation;
            loop {
                std::thread::sleep(BATCH_QUIET);
                let now = lock(&self.batch).generation;
                let quiet = now == seen;
                seen = now;
                if quiet || started.elapsed() >= BATCH_MAX {
                    break;
                }
            }
            self.apply();
            let next = self.next_due(&lock(&self.os));
            // Changes that landed during the pass need another one. Release
            // `worker` under the same lock as the check: a `schedule` between
            // the two would see a worker that is about to exit and be lost.
            let mut batch = lock(&self.batch);
            self.stats.applied.store(seen, Ordering::Relaxed);
            while batch.generation == seen {
                let Some(next) = next else {
                    batch.worker = false;
                    return;
                };
                // A watch that ended is not back, or one may yet end unsaid:
                // stay until its next try, or the next look.
                let left = next.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                batch = self
                    .changed
                    .wait_timeout(batch, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
    }

    /// How often the installed paths are looked at; `None` where no watch ends
    /// by itself.
    fn root_checks(&self) -> Option<Duration> {
        self.root_check_every.filter(|_| self.watches_end)
    }

    /// When a pass is next wanted though no registration changes: to try an
    /// ended watch again, or to look at the installed paths.
    fn next_due(&self, os: &OsState) -> Option<Instant> {
        let check = os
            .next_root_check
            .filter(|_| self.root_checks().is_some() && !os.installed.is_empty());
        os.rewatch
            .values()
            .filter_map(Rewatch::due)
            .chain(check)
            .min()
    }

    /// Bring the installed OS watches in line with the registrations and
    /// deliver the resulting rescan signals. Blocking. Idempotent.
    pub(crate) fn apply(&self) {
        self.apply_at(Instant::now());
    }

    fn apply_at(&self, now: Instant) {
        let rescans = {
            let mut os = lock(&self.os);
            self.reconcile_os(&mut os, now)
        };
        let event = rescan_event();
        for handler in rescans {
            handler(&event);
        }
    }

    fn reconcile_os(&self, os: &mut OsState, now: Instant) -> Vec<Handler> {
        // Wanted set: distinct paths, recursive if any registration recurses.
        let mut wanted: HashMap<PathBuf, bool> = HashMap::new();
        for reg in lock(&self.routes).regs.values() {
            *wanted.entry(reg.path.clone()).or_default() |= reg.recursive;
        }
        let before = os.installed.clone();
        let cut_off = self.drop_ended(os, now);
        os.failed.retain(|path| wanted.contains_key(path));
        os.rewatch.retain(|path, _| wanted.contains_key(path));
        // Ended watches whose time has come are installed like any other.
        for (path, rewatch) in &os.rewatch {
            if rewatch.due().is_some_and(|due| due <= now) {
                os.failed.remove(path);
            }
        }
        let mut bridge: Option<notify::RecommendedWatcher> = None;
        let mut bridge_tried = false;
        let mut touched = false;
        // A failed install may uncover paths it would have covered — iterate
        // until a pass adds no new failures (bounded: `failed` only grows).
        loop {
            let desired = minimal_cover(&wanted, &os.failed);
            if desired == os.installed {
                break;
            }
            if self.restarts_on_change && !bridge_tried {
                bridge_tried = true;
                bridge = self.open_bridge(&os.installed, &desired);
            }
            // Removals before additions, so an outgoing watch never overlaps an
            // incoming one on the same watcher.
            let stale: Vec<PathBuf> = os
                .installed
                .iter()
                .filter(|(path, recursive)| desired.get(*path) != Some(*recursive))
                .map(|(path, _)| path.clone())
                .collect();
            for path in stale {
                os.installed.remove(&path);
                os.installed_ids.remove(&path);
                if os.roots.remove(&path).is_some() {
                    touched = true;
                } else if let Some(watcher) = os.watcher.as_mut() {
                    touched = true;
                    if let Err(err) = watcher.unwatch(&path) {
                        tracing::debug!(path = %path.display(), error = %err, "fs-watch: unwatch failed");
                    }
                }
            }
            let mut new_failure = false;
            for (path, recursive) in desired {
                if os.installed.get(&path) == Some(&recursive) {
                    continue;
                }
                match self.install(os, &path, recursive, &mut touched) {
                    Ok(()) => {
                        if let Some(rewatch) = os.rewatch.get_mut(&path) {
                            rewatch.back(now);
                        }
                        os.installed.insert(path, recursive);
                    }
                    Err(err) => {
                        tracing::debug!(path = %path.display(), error = %err, "fs-watch: watch failed");
                        // A path that had a live watch, its own or one above
                        // it, is tried again.
                        if self.watches_end
                            && (os.rewatch.contains_key(&path) || is_covered(&path, &before))
                        {
                            os.rewatch.entry(path.clone()).or_default().failed(now);
                        }
                        os.installed_ids.remove(&path);
                        os.failed.insert(path);
                        new_failure = true;
                    }
                }
            }
            if !new_failure {
                break;
            }
        }
        // One now inside another's watch needs none of its own.
        let OsState {
            installed,
            failed,
            rewatch,
            ..
        } = &mut *os;
        rewatch.retain(|path, _| {
            let ridden = !installed.contains_key(path) && is_covered(path, installed);
            if ridden {
                failed.remove(path);
            }
            !ridden
        });
        if touched {
            self.stats.passes.fetch_add(1, Ordering::Relaxed);
        }
        // Only now — the main stream is back up — may the bridge stop.
        let bridged = bridge.is_some();
        drop(bridge);
        let gap = self.restarts_on_change && touched && !bridged;

        let mut routes = lock(&self.routes);
        if self.watches_end {
            routes.installed = os.installed.keys().cloned().collect();
        }
        let mut rescans = Vec::new();
        for (id, reg) in &routes.regs {
            if !is_covered(&reg.path, &os.installed) {
                reg.attached.store(false, Ordering::Release);
                // Its watch ended and is not back: what changed until now may
                // be lost, and nothing more is heard for a while.
                if cut_off.contains(id) {
                    rescans.push(reg.handler.clone());
                }
                continue;
            }
            let was_attached = reg.attached.swap(true, Ordering::AcqRel);
            // New: everything before the watch went live was unobserved.
            // Gap: events may have been dropped while the stream restarted.
            // Moved: the OS watch covering it was replaced (a recursive root
            // dropped for a nested one, a mode change) — the bridge only spans
            // unchanged roots, so the swap itself was unobserved.
            let moved =
                covering_roots(&reg.path, &before) != covering_roots(&reg.path, &os.installed);
            if !was_attached || moved || (gap && is_covered(&reg.path, &before)) {
                rescans.push(reg.handler.clone());
            }
        }
        rescans
    }

    /// Forget the installed watches that ended since the last pass, and, when
    /// a look is due, those whose path names another folder now or none; each is
    /// put back when its [`Rewatch`] says. Returns the registrations cut off.
    fn drop_ended(&self, os: &mut OsState, now: Instant) -> HashSet<u64> {
        let ended = std::mem::take(&mut *lock(&self.ended));
        let mut cut_off = HashSet::new();
        let mut gone: HashMap<PathBuf, bool> = HashMap::new();
        if !ended.is_empty() {
            gone.extend(os.installed.extract_if(|path, _| {
                ended.contains(&None) || ended.contains(&Some(path.clone()))
            }));
        }
        if let Some(every) = self.root_checks()
            && os.next_root_check.is_none_or(|at| at <= now)
        {
            let looking = Instant::now();
            let ids = &os.installed_ids;
            gone.extend(os.installed.extract_if(|path, _| {
                let moved = root_changed(path, ids.get(path).copied().flatten());
                if moved {
                    tracing::debug!(path = %path.display(), "fs-watch: a watched folder was moved or replaced");
                }
                moved
            }));
            // From the end of the look, which a share not answering draws out.
            os.next_root_check = Some(now + looking.elapsed() + every);
        }
        if gone.is_empty() {
            return cut_off;
        }
        for path in gone.keys() {
            os.installed_ids.remove(path);
            // A moved folder's watch is let go here, before any wait, so
            // nothing in it is reported under the old path from now on.
            if os.roots.remove(path).is_none()
                && let Some(watcher) = os.watcher.as_mut()
            {
                // An error: the watcher let go of it already.
                let _ = watcher.unwatch(path);
            }
            os.failed.insert(path.clone());
            os.rewatch.entry(path.clone()).or_default().ended(now);
        }
        for (id, reg) in &lock(&self.routes).regs {
            // No longer attached, so it gets a rescan once a watch covers it.
            if is_covered(&reg.path, &gone) && reg.attached.swap(false, Ordering::AcqRel) {
                cut_off.insert(*id);
            }
        }
        cut_off
    }

    /// Start a stream covering every installed path that survives this pass,
    /// so the main stream's restarts drop nothing for them. One recursive
    /// watch on their common ancestor: FSEvents filters a volume-wide journal
    /// by path prefix, so a broad path costs no per-directory watches — only
    /// unrelated events to filter in [`dispatch`] for the bridge's short life.
    fn open_bridge(
        &self,
        installed: &HashMap<PathBuf, bool>,
        desired: &HashMap<PathBuf, bool>,
    ) -> Option<notify::RecommendedWatcher> {
        if !self.bridge_enabled.load(Ordering::Relaxed) {
            return None;
        }
        let survivors: Vec<&PathBuf> = installed
            .iter()
            .filter(|(path, recursive)| desired.get(*path) == Some(*recursive))
            .map(|(path, _)| path)
            .collect();
        let ancestor = common_ancestor(&survivors)?;
        let routes = self.routes.clone();
        let opened = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if let Ok(event) = event {
                dispatch(&routes, &event);
            }
        })
        .and_then(|mut watcher| {
            watcher
                .watch(&ancestor, notify::RecursiveMode::Recursive)
                .map(|()| watcher)
        });
        match opened {
            Ok(watcher) => {
                self.stats.bridges.fetch_add(1, Ordering::Relaxed);
                Some(watcher)
            }
            Err(err) => {
                tracing::debug!(path = %ancestor.display(), error = %err,
                    "fs-watch: bridge failed; surviving watches get a rescan");
                None
            }
        }
    }

    fn install(
        &self,
        os: &mut OsState,
        path: &Path,
        recursive: bool,
        touched: &mut bool,
    ) -> Result<(), notify::Error> {
        // FSEvents restarts the stream for every path even when `watch` fails —
        // skip the obvious failure without touching the watcher.
        if !path.exists() {
            return Err(notify::Error::path_not_found().add_path(path.to_path_buf()));
        }
        if self.watches_end {
            let id = dir_to_watch(path)?;
            os.installed_ids.insert(path.to_path_buf(), id);
            // Listed before it is watched, so a removal right after is noted.
            lock(&self.routes).installed.insert(path.to_path_buf());
        }
        let new_watcher = || {
            // Only a watch that can end needs the hub: elsewhere the callback
            // never holds it, not even for a moment.
            let me = if self.watches_end {
                self.me.clone()
            } else {
                Weak::new()
            };
            let routes = self.routes.clone();
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                Self::heard(&me, &routes, event);
            })
        };
        let mode = if recursive {
            notify::RecursiveMode::Recursive
        } else {
            notify::RecursiveMode::NonRecursive
        };
        if !self.shared_watcher {
            // On failure the watcher drops here, with any partial watches.
            let mut watcher = new_watcher()?;
            *touched = true;
            watcher.watch(path, mode)?;
            os.roots.insert(path.to_path_buf(), watcher);
            return Ok(());
        }
        if os.watcher.is_none() {
            os.watcher = Some(new_watcher()?);
        }
        *touched = true;
        os.watcher
            .as_mut()
            .expect("watcher just created")
            .watch(path, mode)
    }

    #[cfg(test)]
    fn installed(&self) -> HashMap<PathBuf, bool> {
        lock(&self.os).installed.clone()
    }
}

fn root_covers(root: &Path, recursive: bool, path: &Path) -> bool {
    path == root || (recursive && path.starts_with(root))
}

fn is_covered(path: &Path, installed: &HashMap<PathBuf, bool>) -> bool {
    installed
        .iter()
        .any(|(root, recursive)| root_covers(root, *recursive, path))
}

fn covering_roots<'a>(
    path: &Path,
    installed: &'a HashMap<PathBuf, bool>,
) -> std::collections::BTreeSet<(&'a PathBuf, bool)> {
    installed
        .iter()
        .filter(|(root, recursive)| root_covers(root, **recursive, path))
        .map(|(root, recursive)| (root, *recursive))
        .collect()
}

fn common_ancestor(paths: &[&PathBuf]) -> Option<PathBuf> {
    let (first, rest) = paths.split_first()?;
    let mut ancestor: &Path = first;
    for path in rest {
        while !path.starts_with(ancestor) {
            ancestor = ancestor.parent()?;
        }
    }
    Some(ancestor.to_path_buf())
}

/// Paths to install: every wanted, non-failed path not already inside another
/// installable recursive path.
fn minimal_cover(
    wanted: &HashMap<PathBuf, bool>,
    failed: &HashSet<PathBuf>,
) -> HashMap<PathBuf, bool> {
    let candidates: Vec<(&PathBuf, bool)> = wanted
        .iter()
        .filter(|(path, _)| !failed.contains(*path))
        .map(|(path, recursive)| (path, *recursive))
        .collect();
    candidates
        .iter()
        .filter(|(path, _)| {
            !candidates
                .iter()
                .any(|(other, recursive)| *recursive && other != path && path.starts_with(other))
        })
        .map(|(path, recursive)| ((*path).clone(), *recursive))
        .collect()
}

fn dispatch(routes: &Mutex<Routes>, event: &notify::Event) {
    // Collect under the lock, call outside it: a handler must never be able to
    // stall registration bookkeeping.
    let handlers: Vec<Handler> = lock(routes)
        .regs
        .values()
        .filter(|reg| reg.hears(event))
        .map(|reg| reg.handler.clone())
        .collect();
    for handler in handlers {
        handler(event);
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
            2 => (
                28,
                u32::from_le_bytes(record.get(24..28)?.try_into().ok()?) as usize,
            ),
            _ => return None,
        };
        let path = record.get(at..)?.get(..units.checked_mul(2)?)?;
        let units = path
            .as_chunks()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .take_while(|unit| *unit != 0);
        String::from_utf16(&units.collect::<Vec<_>>()).ok()
    }

    #[test]
    fn a_record_says_where_its_folder_was() {
        let path = r"C:\Users\Zoë\projects\app";
        let units: Vec<u8> = path
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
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
        use windows_sys::Win32::Security::{
            GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
        };
        use windows_sys::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        use windows_sys::Win32::UI::Shell::{
            FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
            SHFILEOPSTRUCTW, SHFileOperationW,
        };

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
                let parent = std::env::var_os("PILL_WIN_RECYCLE_TEST_DIR")
                    .filter(|dir| !dir.is_empty())
                    .map_or_else(std::env::temp_dir, PathBuf::from);
                std::fs::create_dir_all(&parent).unwrap();
                // Long names, as the bin records them.
                let parent = plain(&std::fs::canonicalize(&parent).unwrap());
                let Some(Component::Prefix(prefix)) = parent.components().next() else {
                    panic!("{} is on no drive", parent.display());
                };
                let Prefix::Disk(drive) = prefix.kind() else {
                    panic!("{} is on no local drive: no bin", parent.display());
                };
                let bin = PathBuf::from(format!(
                    r"{}:\$Recycle.Bin\{}",
                    char::from(drive),
                    user_sid()
                ));
                let nanos = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos();
                let own = format!("{TEST_FOLDER}{tag}-{}-{nanos}", std::process::id());
                let base = parent.join(own);
                std::fs::create_dir(&base).unwrap();
                Self {
                    base,
                    bin,
                    entry: None,
                }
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
                let deleted = if path.is_dir() {
                    std::fs::remove_dir_all(path)
                } else {
                    std::fs::remove_file(path)
                };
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
                    .map(|(id, _)| Entry {
                        kept: bin.join(format!("$R{id}")),
                        record: bin.join(format!("$I{id}")),
                    })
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
            let mut order = SHFILEOPSTRUCTW {
                wFunc: FO_DELETE,
                pFrom: from.as_ptr(),
                fFlags: flags as u16,
                ..Default::default()
            };
            // SAFETY: a whole order, and its list outlives the call.
            let failed = unsafe { SHFileOperationW(&mut order) };
            // SAFETY: the apartment entered above.
            unsafe { CoUninitialize() };
            let aborted = order.fAnyOperationsAborted;
            assert!(
                failed == 0 && aborted == 0,
                "{} was not recycled: error {failed:#x}, aborted {aborted}",
                folder.display()
            );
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
            let known = unsafe {
                GetTokenInformation(token, TokenUser, user.as_mut_ptr().cast(), size, &mut size)
            };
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
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

    fn reg(path: &str, recursive: bool) -> Registration {
        Registration {
            path: PathBuf::from(path),
            recursive,
            handler: Arc::new(|_| {}),
            attached: Arc::default(),
        }
    }

    /// Kind of signal a test handler saw.
    #[derive(Debug, PartialEq)]
    enum Seen {
        Event,
        Rescan,
    }

    fn recorder() -> (
        impl Fn(&notify::Event) + Send + Sync + 'static,
        UnboundedReceiver<Seen>,
    ) {
        let (tx, rx): (UnboundedSender<Seen>, _) = unbounded_channel();
        let handler = move |event: &notify::Event| {
            let _ = tx.send(if event.need_rescan() {
                Seen::Rescan
            } else {
                Seen::Event
            });
        };
        (handler, rx)
    }

    fn drain(rx: &mut UnboundedReceiver<Seen>) -> Vec<Seen> {
        let mut seen = Vec::new();
        while let Ok(signal) = rx.try_recv() {
            seen.push(signal);
        }
        seen
    }

    /// Waits for `want`. The deadline only bounds a lost delivery: a met
    /// wait returns at once, so it is generous (a loaded parallel run).
    async fn expect(rx: &mut UnboundedReceiver<Seen>, want: Seen) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            let got = tokio::time::timeout_at(deadline, rx.recv())
                .await
                .unwrap_or_else(|_| panic!("{want:?} delivered before timeout"))
                .expect("channel open");
            if got == want {
                return;
            }
        }
    }

    /// Whether a worker has yet to apply a registration change. One that only
    /// waits to look at the installed paths has not.
    fn applying(hub: &FsWatchHub) -> bool {
        let batch = lock(&hub.batch);
        batch.worker && hub.stats.applied.load(Ordering::Relaxed) != batch.generation
    }

    /// Wait for the batch worker, then FSEvents' first deliveries, to settle.
    async fn settle(hub: &FsWatchHub) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while applying(hub) {
            assert!(Instant::now() < deadline, "batch worker idles");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    fn tree() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        (tmp, root)
    }

    #[test]
    fn non_recursive_registration_sees_only_direct_children() {
        let flat = reg("/r/space", false);
        assert!(flat.covers(Path::new("/r/space")));
        assert!(flat.covers(Path::new("/r/space/.git")));
        assert!(!flat.covers(Path::new("/r/space/src/main.rs")));
        assert!(!flat.covers(Path::new("/r/spaceship")));
        let deep = reg("/r/space", true);
        assert!(deep.covers(Path::new("/r/space/src/main.rs")));
        assert!(!deep.covers(Path::new("/r/other/x")));
    }

    #[test]
    fn cover_dedupes_merges_modes_and_skips_nested_paths() {
        let wanted: HashMap<PathBuf, bool> = [
            ("/r/main", true),
            ("/r/main/.git/worktrees/wt", true), // inside a recursive watch
            ("/r/flat", false),
            ("/r/flat/sub", true), // a non-recursive parent covers nothing
        ]
        .into_iter()
        .map(|(p, r)| (PathBuf::from(p), r))
        .collect();
        let cover = minimal_cover(&wanted, &HashSet::new());
        let mut paths: Vec<_> = cover.keys().cloned().collect();
        paths.sort();
        assert_eq!(
            paths,
            ["/r/flat", "/r/flat/sub", "/r/main"]
                .map(PathBuf::from)
                .to_vec()
        );
        // A failed ancestor no longer covers its descendants.
        let failed: HashSet<PathBuf> = [PathBuf::from("/r/main")].into();
        assert!(
            minimal_cover(&wanted, &failed).contains_key(Path::new("/r/main/.git/worktrees/wt"))
        );
    }

    #[test]
    fn common_ancestor_of_survivors() {
        let a = PathBuf::from("/u/me/projects/a");
        let b = PathBuf::from("/u/me/projects/b/.git");
        let c = PathBuf::from("/u/me/.zeron/wt");
        assert_eq!(common_ancestor(&[&a]), Some(a.clone()));
        assert_eq!(
            common_ancestor(&[&a, &b]),
            Some(PathBuf::from("/u/me/projects"))
        );
        assert_eq!(common_ancestor(&[&a, &b, &c]), Some(PathBuf::from("/u/me")));
        assert_eq!(common_ancestor(&[]), None);
    }

    #[test]
    fn events_route_by_path_rescans_by_their_folder_and_pathless_events_broadcast() {
        let routes = Mutex::new(Routes::default());
        let hits = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        for (id, (name, path, recursive)) in [
            ("a", "/r/a", true),
            ("b", "/r/b", true),
            ("flat", "/r", false),
        ]
        .into_iter()
        .enumerate()
        {
            let hits = hits.clone();
            lock(&routes).regs.insert(
                id as u64,
                Registration {
                    path: PathBuf::from(path),
                    recursive,
                    handler: Arc::new(move |_| lock(&hits).push(name)),
                    attached: Arc::default(),
                },
            );
        }
        let event =
            |path: &str| notify::Event::new(notify::EventKind::Any).add_path(PathBuf::from(path));
        dispatch(&routes, &event("/r/a/src/x.rs"));
        assert_eq!(std::mem::take(&mut *lock(&hits)), vec!["a"]);
        dispatch(&routes, &event("/r/b"));
        let mut got = std::mem::take(&mut *lock(&hits));
        got.sort();
        assert_eq!(got, vec!["b", "flat"]); // `/r/b` is a direct child of `/r`
        dispatch(&routes, &notify::Event::new(notify::EventKind::Other));
        assert_eq!(
            std::mem::take(&mut *lock(&hits)).len(),
            3,
            "a pathless event reaches every registration"
        );
        // A rescan names the folder to look at again, with all below it.
        let rescan = |path: &str| {
            dispatch(&routes, &rescan_event().add_path(PathBuf::from(path)));
            let mut got = std::mem::take(&mut *lock(&hits));
            got.sort();
            got
        };
        assert_eq!(rescan("/r"), vec!["a", "b", "flat"], "those under it too");
        assert_eq!(rescan("/"), vec!["a", "b", "flat"], "a folder above all");
        assert_eq!(rescan("/r/a/target"), vec!["a"], "one busy checkout alone");
        assert_eq!(rescan("/r/a"), vec!["a", "flat"], "a direct child of `/r`");
        assert!(rescan("/elsewhere").is_empty());
        assert!(rescan("/r/a-sibling/x").is_empty());
        // Only a rescan reaches down: a plain event above says nothing here.
        dispatch(&routes, &event("/"));
        assert!(lock(&hits).is_empty());
        dispatch(&routes, &rescan_event());
        assert_eq!(lock(&hits).len(), 3, "a pathless rescan reaches all");
    }

    /// End to end through one real watcher: two folders, each event reaches
    /// only its own registration, each gets one rescan when it goes live, and
    /// a dropped handle unwatches.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shared_watcher_routes_events_and_unwatches_on_drop() {
        let (_tmp, root) = tree();
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(a.join("deep")).unwrap();
        std::fs::create_dir_all(&b).unwrap();

        let hub = FsWatchHub::new();
        let (on_a, mut a_rx) = recorder();
        let (on_b, mut b_rx) = recorder();
        // Everything b is told, paths included, for the routing check below.
        let b_log = Arc::new(Mutex::new(Vec::<notify::Event>::new()));
        let on_b = {
            let b_log = b_log.clone();
            move |event: &notify::Event| {
                lock(&b_log).push(event.clone());
                on_b(event);
            }
        };
        let watch_a = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
        let watch_b = hub.watch(&b, notify::RecursiveMode::NonRecursive, on_b);
        expect(&mut a_rx, Seen::Rescan).await;
        expect(&mut b_rx, Seen::Rescan).await;
        assert!(
            watch_a.is_live() && watch_b.is_live(),
            "a live: {}, b live: {}, installed: {:?}",
            watch_a.is_live(),
            watch_b.is_live(),
            hub.installed()
        );
        assert_eq!(hub.installed().len(), 2, "{:?}", hub.installed());
        settle(&hub).await;
        drain(&mut a_rx);
        drain(&mut b_rx);
        lock(&b_log).clear();

        std::fs::write(a.join("deep/x.txt"), "x").unwrap();
        expect(&mut a_rx, Seen::Event).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        // Routed by path: nothing under a reaches b. A pathless event (an
        // overflow's rescan) reaches every registration by design, so it is
        // no routing failure; b's log says what it got if this fails.
        let told_b = std::mem::take(&mut *lock(&b_log));
        assert!(
            !told_b.iter().any(|event| event.paths.iter().any(|path| path.starts_with(&a))),
            "a's event must not reach b: {told_b:?}"
        );
        drain(&mut b_rx);

        std::fs::write(b.join("y.txt"), "y").unwrap();
        expect(&mut b_rx, Seen::Event).await;
        settle(&hub).await;
        drain(&mut a_rx);

        drop(watch_a);
        settle(&hub).await;
        assert_eq!(hub.installed().len(), 1, "dropped path unwatched: {:?}", hub.installed());
        // What a told before its drop (a late delivery of the first write
        // under load, after the drain above) is no delivery after it.
        drain(&mut a_rx);
        std::fs::write(a.join("deep/x.txt"), "xx").unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(
            drain(&mut a_rx).is_empty(),
            "a dropped handle receives nothing"
        );
        drop(watch_b);
    }

    /// A burst of registrations is one pass over the OS watcher (one stream
    /// restart on FSEvents), not one per path.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn registration_burst_applies_in_one_pass() {
        let (_tmp, root) = tree();
        let hub = FsWatchHub::new();
        let mut watches = Vec::new();
        for i in 0..8 {
            let dir = root.join(format!("d{i}"));
            std::fs::create_dir(&dir).unwrap();
            watches.push(hub.watch(&dir, notify::RecursiveMode::Recursive, |_| {}));
        }
        settle(&hub).await;
        assert!(watches.iter().all(FsWatch::is_live));
        assert_eq!(hub.installed().len(), 8);
        assert_eq!(hub.stats.passes.load(Ordering::Relaxed), 1);
        watches.clear();
        settle(&hub).await;
        assert!(hub.installed().is_empty());
        assert_eq!(
            hub.stats.passes.load(Ordering::Relaxed),
            2,
            "one pass for the drops"
        );
    }

    /// Changing the watch set restarts the FSEvents stream. With the bridge,
    /// surviving registrations stay covered and get no rescan; without it
    /// (bridge unavailable) each gets exactly one rescan per pass.
    #[cfg(target_os = "macos")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn restart_gap_is_bridged_or_compensated() {
        let (_tmp, root) = tree();
        let (a, b, c) = (root.join("a"), root.join("b"), root.join("c"));
        for dir in [&a, &b, &c] {
            std::fs::create_dir(dir).unwrap();
        }
        let hub = FsWatchHub::new();
        let (on_a, mut a_rx) = recorder();
        let _watch_a = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
        expect(&mut a_rx, Seen::Rescan).await;
        settle(&hub).await;
        drain(&mut a_rx);

        let watch_b = hub.watch(&b, notify::RecursiveMode::Recursive, |_| {});
        settle(&hub).await;
        assert!(watch_b.is_live());
        assert_eq!(
            hub.stats.bridges.load(Ordering::Relaxed),
            1,
            "bridge opened"
        );
        assert!(
            !drain(&mut a_rx).contains(&Seen::Rescan),
            "a bridged restart needs no rescan"
        );
        std::fs::write(a.join("x"), "x").unwrap();
        expect(&mut a_rx, Seen::Event).await;
        settle(&hub).await;
        drain(&mut a_rx);

        hub.bridge_enabled.store(false, Ordering::Relaxed);
        let _watch_c = hub.watch(&c, notify::RecursiveMode::Recursive, |_| {});
        drop(watch_b);
        settle(&hub).await;
        let seen = drain(&mut a_rx);
        assert_eq!(
            seen.iter().filter(|s| **s == Seen::Rescan).count(),
            1,
            "one compensating rescan per pass: {seen:?}"
        );
    }

    #[test]
    fn missing_path_is_not_live_and_does_not_block_others() {
        let (_tmp, root) = tree();
        let hub = FsWatchHub::new();
        let (on_gone, mut gone_rx) = recorder();
        let gone = hub.watch(
            &root.join("gone"),
            notify::RecursiveMode::Recursive,
            on_gone,
        );
        let here = hub.watch(&root, notify::RecursiveMode::NonRecursive, |_| {});
        hub.apply();
        assert!(!gone.is_live());
        assert!(
            drain(&mut gone_rx).is_empty(),
            "a failed watch never attaches"
        );
        assert!(here.is_live());
        assert_eq!(hub.installed().keys().collect::<Vec<_>>(), vec![&root]);
        drop(here);
        drop(gone);
        hub.apply();
        assert!(hub.installed().is_empty());
    }

    #[test]
    fn overlapping_registrations_share_one_install_until_the_last_drops() {
        let (_tmp, root) = tree();
        std::fs::create_dir_all(root.join("nested")).unwrap();
        let hub = FsWatchHub::new();
        let flat = hub.watch(&root, notify::RecursiveMode::NonRecursive, |_| {});
        let nested = hub.watch(
            &root.join("nested"),
            notify::RecursiveMode::Recursive,
            |_| {},
        );
        let deep = hub.watch(&root, notify::RecursiveMode::Recursive, |_| {});
        hub.apply();
        // Same path merges to recursive; the nested path rides along inside it.
        assert_eq!(hub.installed(), HashMap::from([(root.clone(), true)]));
        assert!(nested.is_live());
        drop(deep);
        hub.apply();
        assert_eq!(
            hub.installed(),
            HashMap::from([(root.clone(), false), (root.join("nested"), true)])
        );
        drop(flat);
        drop(nested);
        hub.apply();
        assert!(hub.installed().is_empty());
    }

    /// A hub configured like inotify's: a watcher per root, no restarts.
    fn per_root_hub() -> Arc<FsWatchHub> {
        FsWatchHub::with(false, false, false, Some(OFTEN))
    }

    /// How often the hubs here look at their installed paths, if they do.
    const OFTEN: Duration = Duration::from_millis(50);

    /// Hubs whose watches end as Windows's do. inotify drops the watch of a
    /// removed folder too, so on Linux these run for real. They never look at
    /// the installed paths, so only what they are told ends a watch.
    fn ending_hubs() -> [Arc<FsWatchHub>; 2] {
        [true, false].map(|shared| FsWatchHub::with(false, shared, true, None))
    }

    /// [`ending_hubs`] that look at their installed paths. inotify too stays on
    /// a folder that is moved, and says of no watch that it ended.
    fn looking_hubs() -> [Arc<FsWatchHub>; 2] {
        [true, false].map(|shared| FsWatchHub::with(false, shared, true, Some(OFTEN)))
    }

    /// Told to look again, `watch` is live by now or soon will be.
    async fn back(rx: &mut UnboundedReceiver<Seen>, watch: &FsWatch) {
        expect(rx, Seen::Rescan).await;
        let deadline = Instant::now() + Duration::from_secs(30);
        while !watch.is_live() {
            assert!(Instant::now() < deadline, "watched again");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Nothing but rescans reaches `rx` for a while.
    async fn hears_nothing(rx: &mut UnboundedReceiver<Seen>) {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let seen = drain(rx);
        assert!(!seen.contains(&Seen::Event), "{seen:?}");
    }

    /// Ends the watch on `path` as a fatal read error does on Windows: the
    /// system lets go of it, and the error names it.
    fn fail_watch(hub: &FsWatchHub, path: &Path) {
        {
            let mut os = lock(&hub.os);
            let OsState { roots, watcher, .. } = &mut *os;
            let watcher = roots.get_mut(path).or(watcher.as_mut()).expect("a watcher");
            watcher.unwatch(path).unwrap();
        }
        let error = notify::Error::io(std::io::Error::other("the read failed"));
        FsWatchHub::heard(
            &hub.me,
            &hub.routes,
            Err(error.add_path(path.to_path_buf())),
        );
    }

    #[test]
    fn rewatch_goes_at_once_then_ever_less_often_until_the_watch_holds() {
        let start = Instant::now();
        let after =
            |rewatch: &Rewatch, now: Instant| rewatch.due().map(|due| (due - now).as_secs());
        let mut rewatch = Rewatch::default();
        assert_eq!(rewatch.due(), None);
        rewatch.ended(start);
        assert_eq!(after(&rewatch, start), Some(0));
        let mut waits = Vec::new();
        for _ in 0..40 {
            rewatch.failed(start);
            waits.push(after(&rewatch, start).unwrap());
        }
        assert_eq!(waits[..8], [1, 2, 4, 8, 16, 32, 60, 60]);
        assert!(waits[8..].iter().all(|wait| *wait == 60));
        // Told again that it ended, while it is not back: no sooner.
        rewatch.ended(start);
        assert_eq!(after(&rewatch, start), Some(60));

        // A watch that ends as soon as it starts waits longer each time…
        let mut rewatch = Rewatch::default();
        let mut waits = Vec::new();
        for _ in 0..4 {
            rewatch.ended(start);
            waits.push(after(&rewatch, start).unwrap());
            rewatch.back(start);
            assert_eq!(rewatch.due(), None);
        }
        assert_eq!(waits, [0, 1, 2, 4]);
        // …and one that held starts over.
        let later = start + REWATCH_MAX;
        rewatch.ended(later);
        assert_eq!(after(&rewatch, later), Some(0));
    }

    #[test]
    fn a_watch_ends_with_its_own_folder_or_an_error_only() {
        use notify::event::{EventKind, ModifyKind, RemoveKind};
        let root = Path::new("/r/a");
        let event = |kind, path: &str| Ok(notify::Event::new(kind).add_path(path.into()));
        let error = || notify::Error::generic("the read failed");
        let removed = EventKind::Remove(RemoveKind::Folder);
        assert!(watch_ended(root, &event(removed, "/r/a")));
        assert!(watch_ended(root, &Err(error())), "any watch");
        assert!(watch_ended(root, &Err(error().add_path("/r/a".into()))));
        assert!(!watch_ended(root, &Err(error().add_path("/r/b".into()))));
        assert!(!watch_ended(root, &event(removed, "/r/a/deep")));
        assert!(!watch_ended(root, &event(removed, "/r")));
        assert!(!watch_ended(
            root,
            &event(EventKind::Modify(ModifyKind::Any), "/r/a")
        ));
        assert!(!watch_ended(root, &Ok(rescan_event())));
    }

    /// A fatal error: the watch is put back, its registrations alone are told
    /// to look again, and changes are heard as before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_watch_that_ended_with_an_error_is_put_back() {
        for hub in ending_hubs() {
            let (_tmp, root) = tree();
            let (a, b) = (root.join("a"), root.join("b"));
            std::fs::create_dir_all(a.join("nested")).unwrap();
            std::fs::create_dir(&b).unwrap();
            let (on_a, mut a_rx) = recorder();
            let (on_nested, mut nested_rx) = recorder();
            let (on_b, mut b_rx) = recorder();
            let watch_a = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
            let _nested = hub.watch(
                &a.join("nested"),
                notify::RecursiveMode::Recursive,
                on_nested,
            );
            let _b = hub.watch(&b, notify::RecursiveMode::Recursive, on_b);
            settle(&hub).await;
            for rx in [&mut a_rx, &mut nested_rx, &mut b_rx] {
                drain(rx);
            }

            fail_watch(&hub, &a);
            expect(&mut a_rx, Seen::Rescan).await;
            expect(&mut nested_rx, Seen::Rescan).await;
            settle(&hub).await;
            assert!(watch_a.is_live());
            assert_eq!(hub.installed().len(), 2);
            assert!(drain(&mut b_rx).is_empty(), "b's watch never ended");
            drain(&mut a_rx);
            std::fs::write(a.join("x"), "x").unwrap();
            expect(&mut a_rx, Seen::Event).await;
        }
    }

    /// An error that names no folder may be about any of them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_error_naming_no_folder_puts_every_watch_back() {
        for hub in ending_hubs() {
            let (_tmp, root) = tree();
            let mut told = Vec::new();
            let mut watches = Vec::new();
            for name in ["a", "b"] {
                std::fs::create_dir(root.join(name)).unwrap();
                let (on, rx) = recorder();
                watches.push(hub.watch(&root.join(name), notify::RecursiveMode::Recursive, on));
                told.push(rx);
            }
            settle(&hub).await;
            for rx in &mut told {
                drain(rx);
            }
            lock(&hub.ended).insert(None);
            hub.apply();
            for rx in &mut told {
                // inotify also reports its own look through the folder.
                assert!(drain(rx).contains(&Seen::Rescan));
            }
            assert!(watches.iter().all(FsWatch::is_live));
        }
    }

    /// The watched folder is removed and made again: its watch comes back by
    /// itself, with a rescan, and hears what is in the new folder.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_removed_and_made_again_is_heard_again() {
        for hub in ending_hubs() {
            let (_tmp, root) = tree();
            let a = root.join("a");
            std::fs::create_dir(&a).unwrap();
            let (on_a, mut a_rx) = recorder();
            let watch = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
            settle(&hub).await;
            drain(&mut a_rx);

            std::fs::remove_dir(&a).unwrap();
            // Told to look when it could not be put back…
            expect(&mut a_rx, Seen::Rescan).await;
            assert!(!watch.is_live());
            assert!(hub.installed().is_empty());
            // …and again once it was.
            std::fs::create_dir(&a).unwrap();
            expect(&mut a_rx, Seen::Rescan).await;
            assert!(watch.is_live());
            settle(&hub).await;
            drain(&mut a_rx);
            std::fs::write(a.join("x"), "x").unwrap();
            expect(&mut a_rx, Seen::Event).await;
        }
    }

    /// A folder gone for good is tried ever less often, tells its
    /// registrations once, and is let go with the last of them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_gone_for_good_is_not_tried_in_a_loop() {
        for hub in ending_hubs() {
            let (_tmp, root) = tree();
            let (a, b) = (root.join("a"), root.join("b"));
            std::fs::create_dir_all(a.join("nested")).unwrap();
            std::fs::create_dir(&b).unwrap();
            let (on_a, mut a_rx) = recorder();
            let watch = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
            let nested = hub.watch(&a.join("nested"), notify::RecursiveMode::Recursive, |_| {});
            let other = hub.watch(&b, notify::RecursiveMode::Recursive, |_| {});
            settle(&hub).await;
            // From here no worker starts: passes are run by hand, at the times
            // this test says.
            lock(&hub.batch).worker = true;
            std::fs::remove_dir_all(&a).unwrap();
            let deadline = Instant::now() + Duration::from_secs(30);
            while !lock(&hub.ended).contains(&Some(a.clone())) {
                assert!(Instant::now() < deadline, "the removal is heard");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            drain(&mut a_rx);
            let start = Instant::now();
            hub.apply_at(start);
            assert_eq!(
                drain(&mut a_rx)
                    .iter()
                    .filter(|seen| **seen == Seen::Rescan)
                    .count(),
                1
            );
            assert!(!watch.is_live() && !nested.is_live());
            assert!(other.is_live(), "the others stay");
            let tries = |hub: &FsWatchHub| lock(&hub.os).rewatch[&a].tries;
            let mut due = start;
            for (nth, wait) in [1, 2, 4, 8, 16, 32, 60, 60].into_iter().enumerate() {
                let next = lock(&hub.os).rewatch[&a].due().unwrap();
                assert_eq!(next - due, Duration::from_secs(wait));
                due = next;
                // A pass for another reason tries nothing sooner.
                hub.apply_at(due - Duration::from_millis(1));
                assert_eq!(tries(&hub), nth as u32 + 1);
                hub.apply_at(due);
                assert_eq!(tries(&hub), nth as u32 + 2);
            }
            assert!(!drain(&mut a_rx).contains(&Seen::Rescan), "told once");

            // Back with what was in it: one watch covers both again.
            std::fs::create_dir_all(a.join("nested")).unwrap();
            due = lock(&hub.os).rewatch[&a].due().unwrap();
            hub.apply_at(due);
            assert!(watch.is_live() && nested.is_live());
            assert!(drain(&mut a_rx).contains(&Seen::Rescan));
            assert_eq!(hub.installed().len(), 2);
            assert_eq!(lock(&hub.os).rewatch.keys().collect::<Vec<_>>(), [&a]);
            assert!(lock(&hub.os).failed.is_empty());

            drop(watch);
            drop(nested);
            hub.apply_at(due);
            assert!(lock(&hub.os).rewatch.is_empty());
            assert_eq!(hub.installed().keys().collect::<Vec<_>>(), [&b]);
            lock(&hub.batch).worker = false;
        }
    }

    #[test]
    fn a_path_is_known_by_the_folder_it_names() {
        let (_tmp, root) = tree();
        let (a, b) = (root.join("a"), root.join("b"));
        assert_eq!(probe_dir(&a), DirProbe::Gone);
        assert_eq!(probe_dir_id(&a), None);
        std::fs::create_dir(&a).unwrap();
        let id = probe_dir_id(&a);
        assert!(id.is_some());
        assert!(!root_changed(&a, id));
        // What is in the folder is not the folder.
        std::fs::write(a.join("x"), "x").unwrap();
        assert!(!root_changed(&a, id));
        // Not known when it was watched: watched once more.
        assert!(root_changed(&a, None));

        std::fs::rename(&a, &b).unwrap();
        assert!(root_changed(&a, id), "moved away");
        assert!(!root_changed(&b, id), "the same folder, elsewhere");
        std::fs::create_dir(&a).unwrap();
        assert!(root_changed(&a, id), "another folder in its place");
        std::fs::remove_dir(&a).unwrap();
        std::fs::write(&a, "x").unwrap();
        assert_eq!(probe_dir(&a), DirProbe::Gone, "a file is no folder");
        assert!(root_changed(&a, id));
        assert_eq!(probe_dir(&a.join("under")), DirProbe::Gone);
    }

    /// A look that fails (here a link that leads to itself) is no change.
    #[cfg(unix)]
    #[test]
    fn a_look_that_fails_ends_no_watch() {
        for hub in looking_hubs() {
            let (_tmp, root) = tree();
            let a = root.join("a");
            std::fs::create_dir(&a).unwrap();
            // Passes are run by hand.
            lock(&hub.batch).worker = true;
            let watch = hub.watch(&a, notify::RecursiveMode::Recursive, |_| {});
            hub.apply();
            assert!(watch.is_live());
            let passes = hub.stats.passes.load(Ordering::Relaxed);
            std::fs::rename(&a, root.join("b")).unwrap();
            std::os::unix::fs::symlink(&a, &a).unwrap();
            assert_eq!(probe_dir(&a), DirProbe::Unknown);
            for _ in 0..3 {
                let due = lock(&hub.os).next_root_check.unwrap();
                hub.apply_at(due);
                assert!(watch.is_live());
            }
            assert_eq!(hub.stats.passes.load(Ordering::Relaxed), passes);
            assert!(lock(&hub.os).rewatch.is_empty());
        }
    }

    /// The watched folder is moved and another made in its place, before a look
    /// or after: the new one is heard, the moved one is not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_moved_and_made_again_is_heard_again() {
        for hub in looking_hubs() {
            for looked_between in [false, true] {
                let (_tmp, root) = tree();
                let (a, b, moved) = (root.join("a"), root.join("b"), root.join("moved"));
                std::fs::create_dir_all(a.join("nested")).unwrap();
                std::fs::create_dir(&b).unwrap();
                let (on_a, mut a_rx) = recorder();
                let (on_nested, mut nested_rx) = recorder();
                let (on_b, mut b_rx) = recorder();
                let watch = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
                let nested = a.join("nested");
                let watch_nested = hub.watch(&nested, notify::RecursiveMode::Recursive, on_nested);
                let _b = hub.watch(&b, notify::RecursiveMode::Recursive, on_b);
                settle(&hub).await;
                for rx in [&mut a_rx, &mut nested_rx, &mut b_rx] {
                    drain(rx);
                }

                std::fs::rename(&a, &moved).unwrap();
                if looked_between {
                    // Told to look once it is known to be gone…
                    expect(&mut a_rx, Seen::Rescan).await;
                    expect(&mut nested_rx, Seen::Rescan).await;
                    assert!(!watch.is_live() && !watch_nested.is_live());
                    assert_eq!(hub.installed().keys().collect::<Vec<_>>(), [&b]);
                    // …and from then on told nothing of the moved folder.
                    drain(&mut a_rx);
                    std::fs::write(moved.join("nested/stale"), "x").unwrap();
                    hears_nothing(&mut a_rx).await;
                }
                std::fs::create_dir_all(&nested).unwrap();
                back(&mut a_rx, &watch).await;
                back(&mut nested_rx, &watch_nested).await;
                settle(&hub).await;
                drain(&mut a_rx);
                std::fs::write(moved.join("nested/stale"), "xx").unwrap();
                hears_nothing(&mut a_rx).await;
                std::fs::write(a.join("x"), "x").unwrap();
                expect(&mut a_rx, Seen::Event).await;
                assert!(drain(&mut b_rx).is_empty(), "b was never moved");
            }
        }
    }

    /// Moved away and back (restored from the Recycle Bin): the same folder,
    /// watched again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_moved_away_and_back_is_heard_again() {
        for hub in looking_hubs() {
            let (_tmp, root) = tree();
            let (a, bin) = (root.join("a"), root.join("bin"));
            std::fs::create_dir(&a).unwrap();
            let (on_a, mut a_rx) = recorder();
            let watch = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
            settle(&hub).await;
            drain(&mut a_rx);
            std::fs::rename(&a, &bin).unwrap();
            expect(&mut a_rx, Seen::Rescan).await;
            assert!(!watch.is_live());
            std::fs::rename(&bin, &a).unwrap();
            expect(&mut a_rx, Seen::Rescan).await;
            assert!(watch.is_live());
            settle(&hub).await;
            drain(&mut a_rx);
            std::fs::write(a.join("x"), "x").unwrap();
            expect(&mut a_rx, Seen::Event).await;
        }
    }

    /// A file where the folder was could be watched, but is not what was asked
    /// for: it is tried like a folder that is gone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_replaced_by_a_file_is_not_live_until_a_folder_is_back() {
        for hub in looking_hubs() {
            let (_tmp, root) = tree();
            let a = root.join("a");
            std::fs::create_dir(&a).unwrap();
            let (on_a, mut a_rx) = recorder();
            let watch = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
            settle(&hub).await;
            drain(&mut a_rx);
            std::fs::rename(&a, root.join("moved")).unwrap();
            std::fs::write(&a, "a file").unwrap();
            expect(&mut a_rx, Seen::Rescan).await;
            assert!(!watch.is_live());
            assert!(hub.installed().is_empty());
            std::fs::write(&a, "written again").unwrap();
            hears_nothing(&mut a_rx).await;
            assert!(!watch.is_live());
            std::fs::remove_file(&a).unwrap();
            std::fs::create_dir(&a).unwrap();
            expect(&mut a_rx, Seen::Rescan).await;
            assert!(watch.is_live());
            settle(&hub).await;
            drain(&mut a_rx);
            std::fs::write(a.join("x"), "x").unwrap();
            expect(&mut a_rx, Seen::Event).await;
        }
    }

    /// The installed paths are looked at when due, not at each pass, and the
    /// thread that does goes with the last registration.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_look_waits_its_turn_and_ends_with_the_last_registration() {
        let (_tmp, root) = tree();
        let a = root.join("a");
        std::fs::create_dir(&a).unwrap();
        let hub = FsWatchHub::with(false, true, true, Some(Duration::from_secs(3600)));
        lock(&hub.batch).worker = true;
        let watch = hub.watch(&a, notify::RecursiveMode::Recursive, |_| {});
        hub.apply();
        std::fs::rename(&a, root.join("moved")).unwrap();
        let due = lock(&hub.os).next_root_check.unwrap();
        hub.apply_at(due - Duration::from_millis(1));
        assert!(watch.is_live(), "not looked at yet");
        assert_eq!(hub.next_due(&lock(&hub.os)), Some(due));
        hub.apply_at(due);
        assert!(!watch.is_live());
        // Nothing left to look at: only the next try is waited for.
        let retry = lock(&hub.os).rewatch[&a].due();
        assert!(retry.is_some());
        assert_eq!(hub.next_due(&lock(&hub.os)), retry);
        drop(watch);
        hub.apply_at(due);
        assert_eq!(hub.next_due(&lock(&hub.os)), None);
        assert!(lock(&hub.os).installed_ids.is_empty());
        assert!(lock(&hub.routes).installed.is_empty());

        for hub in looking_hubs() {
            let watch = hub.watch(&root, notify::RecursiveMode::Recursive, |_| {});
            settle(&hub).await;
            assert!(lock(&hub.batch).worker, "a thread looks");
            drop(watch);
            let deadline = Instant::now() + Duration::from_secs(30);
            while lock(&hub.batch).worker || Arc::strong_count(&hub) > 1 {
                assert!(Instant::now() < deadline, "the thread ends");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }

    /// Removed after its last handle was dropped but before that is applied, and
    /// registered again: its watch is as dead as any removed folder's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_removed_between_two_registrations_is_not_taken_for_live() {
        for hub in ending_hubs() {
            let (_tmp, root) = tree();
            let a = root.join("a");
            std::fs::create_dir(&a).unwrap();
            let first = hub.watch(&a, notify::RecursiveMode::Recursive, |_| {});
            settle(&hub).await;
            // Passes are run by hand from here.
            lock(&hub.batch).worker = true;
            drop(first);
            std::fs::remove_dir(&a).unwrap();
            let deadline = Instant::now() + Duration::from_secs(30);
            while !lock(&hub.ended).contains(&Some(a.clone())) {
                assert!(Instant::now() < deadline, "the removal is heard");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let (on_a, mut a_rx) = recorder();
            let again = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
            hub.apply();
            assert!(!again.is_live(), "nothing watches it");
            assert!(hub.installed().is_empty());

            std::fs::create_dir(&a).unwrap();
            let due = lock(&hub.os).rewatch[&a].due().unwrap();
            hub.apply_at(due);
            assert!(again.is_live());
            assert!(drain(&mut a_rx).contains(&Seen::Rescan));
            std::fs::write(a.join("x"), "x").unwrap();
            expect(&mut a_rx, Seen::Event).await;

            // Removed with nothing registering it any more: let go at once.
            drop(again);
            FsWatchHub::heard(
                &hub.me,
                &hub.routes,
                Ok(notify::Event::new(notify::EventKind::Remove(
                    notify::event::RemoveKind::Folder,
                ))
                .add_path(a.clone())),
            );
            hub.apply_at(due);
            assert!(hub.installed().is_empty());
            assert_eq!(hub.next_due(&lock(&hub.os)), None);
        }
    }

    /// Where watches don't end by themselves no path is looked at, and a moved
    /// folder changes no watch.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn elsewhere_a_moved_folder_changes_no_watch() {
        let (_tmp, root) = tree();
        let a = root.join("a");
        std::fs::create_dir(&a).unwrap();
        let hub = per_root_hub();
        let (on_a, mut a_rx) = recorder();
        let watch = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
        settle(&hub).await;
        assert!(!lock(&hub.batch).worker, "no thread stays");
        drain(&mut a_rx);
        let passes = hub.stats.passes.load(Ordering::Relaxed);
        std::fs::rename(&a, root.join("moved")).unwrap();
        std::fs::create_dir(&a).unwrap();
        tokio::time::sleep(OFTEN * 6).await;
        hub.apply();
        assert!(watch.is_live());
        assert_eq!(hub.stats.passes.load(Ordering::Relaxed), passes);
        assert!(!drain(&mut a_rx).contains(&Seen::Rescan));
        let os = lock(&hub.os);
        assert!(os.next_root_check.is_none() && os.installed_ids.is_empty());
        assert!(lock(&hub.routes).installed.is_empty());
    }

    /// Where watches don't end by themselves, an error or a removal changes no
    /// watch: watching again would restart FSEvents for every path, or walk an
    /// inotify tree over and over.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn elsewhere_an_error_or_a_removal_changes_no_watch() {
        let (_tmp, root) = tree();
        let hub = per_root_hub();
        let (on_root, mut rx) = recorder();
        let _watch = hub.watch(&root, notify::RecursiveMode::Recursive, on_root);
        settle(&hub).await;
        drain(&mut rx);
        let removed = notify::EventKind::Remove(notify::event::RemoveKind::Folder);
        let passes = hub.stats.passes.load(Ordering::Relaxed);
        for event in [
            Err(notify::Error::generic("no watch left").add_path(root.clone())),
            Ok(notify::Event::new(removed).add_path(root.clone())),
        ] {
            FsWatchHub::heard(&hub.me, &hub.routes, event);
            assert!(lock(&hub.ended).is_empty());
        }
        hub.apply();
        assert_eq!(hub.stats.passes.load(Ordering::Relaxed), passes);
        assert_eq!(drain(&mut rx), [Seen::Event], "the removal itself is heard");
    }

    #[test]
    fn replaced_cover_rescans_the_registration() {
        let (_tmp, root) = tree();
        std::fs::create_dir_all(root.join("nested")).unwrap();
        for hub in [FsWatchHub::new(), per_root_hub()] {
            let (on_nested, mut nested_rx) = recorder();
            let _nested = hub.watch(
                &root.join("nested"),
                notify::RecursiveMode::Recursive,
                on_nested,
            );
            let deep = hub.watch(&root, notify::RecursiveMode::Recursive, |_| {});
            hub.apply();
            drain(&mut nested_rx);
            // `nested` rode inside `root`'s watch; it now gets its own, and
            // nothing observed the swap.
            drop(deep);
            hub.apply();
            assert_eq!(
                hub.installed(),
                HashMap::from([(root.join("nested"), true)])
            );
            assert!(drain(&mut nested_rx).contains(&Seen::Rescan));
            // A pass that leaves its cover alone sends nothing.
            let _other = hub.watch(&root, notify::RecursiveMode::NonRecursive, |_| {});
            hub.apply();
            assert!(!drain(&mut nested_rx).contains(&Seen::Rescan));
        }
    }

    #[tokio::test]
    async fn per_root_watchers_route_events_and_close_on_drop() {
        let (_tmp, root) = tree();
        let (a, b) = (root.join("a"), root.join("b"));
        for dir in [&a, &b] {
            std::fs::create_dir(dir).unwrap();
        }
        let hub = per_root_hub();
        let (on_a, mut a_rx) = recorder();
        let watch_a = hub.watch(&a, notify::RecursiveMode::Recursive, on_a);
        let (on_b, mut b_rx) = recorder();
        let _watch_b = hub.watch(&b, notify::RecursiveMode::Recursive, on_b);
        hub.apply();
        assert_eq!(lock(&hub.os).roots.len(), 2);
        assert!(lock(&hub.os).watcher.is_none());
        settle(&hub).await;
        drain(&mut a_rx);
        drain(&mut b_rx);
        std::fs::write(b.join("x"), "x").unwrap();
        expect(&mut b_rx, Seen::Event).await;
        assert!(!drain(&mut a_rx).contains(&Seen::Event));
        drop(watch_a);
        hub.apply();
        assert_eq!(lock(&hub.os).roots.keys().collect::<Vec<_>>(), [&b]);
    }

    /// Explorer's Delete on a watched folder: the hub the app uses finds it gone,
    /// hears nothing of it in the bin, and hears the one made in its place.
    #[cfg(windows)]
    #[ignore = "sends a folder to the Recycle Bin: needs a signed-in desktop session"]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn win_recycle_bin_fs_watch() {
        // Before the hub, so the watch is let go before the bin is cleared.
        let mut bin = recycle_bin::RecycleBin::new("fs-watch");
        let root = std::fs::canonicalize(bin.base()).unwrap().join("app");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("seed"), "x").unwrap();
        let hub = FsWatchHub::new();
        let (on_root, mut rx) = recorder();
        let watch = hub.watch(&root, notify::RecursiveMode::Recursive, on_root);
        back(&mut rx, &watch).await;
        settle(&hub).await;
        drain(&mut rx);
        std::fs::write(root.join("before"), "x").unwrap();
        expect(&mut rx, Seen::Event).await;

        let recycled = bin.recycle(&root);
        // Told to look once it is known to be gone…
        expect(&mut rx, Seen::Rescan).await;
        assert!(!watch.is_live());
        assert!(hub.installed().is_empty());
        // …and from then on told nothing of the folder in the bin.
        drain(&mut rx);
        std::fs::write(recycled.join("stale"), "x").unwrap();
        hears_nothing(&mut rx).await;

        std::fs::create_dir(&root).unwrap();
        back(&mut rx, &watch).await;
        settle(&hub).await;
        drain(&mut rx);
        std::fs::write(recycled.join("stale"), "xx").unwrap();
        hears_nothing(&mut rx).await;
        std::fs::write(root.join("after"), "x").unwrap();
        expect(&mut rx, Seen::Event).await;

        drop(watch);
        drop(hub);
        bin.clear();
    }
}
