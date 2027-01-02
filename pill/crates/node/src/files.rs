//! Files on the node's machine, for the hub: a folder listed, a file read,
//! a folder searched, the machine's volumes, Quick Go-To and what changed
//! lately (`pill-files`). Each is done off the line of orders and
//! answered under its own id. A search's matches go back in frames of up to
//! [`BATCH`] matches, at most every [`GATHER`], until it ends or is stopped.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pill_files::goto::{QuickIndex, RootKind};
use pill_files::recent::ThreadCache;
use pill_files::volumes::Volumes;
use pill_platform::sealed_root::FileIdentity;
use pill_proto::wire::{HubFrame, ListVolumes, NodeFrame, SearchEnd, SearchFound, VolumesPage};

use crate::node::Node;
use crate::watch::{dir_to_watch, root_changed};

/// Matches found this close together go in one frame.
const GATHER: Duration = Duration::from_millis(50);
const BATCH: usize = 200;

/// The searches going, by id, with what stops each.
fn searches() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static SEARCHES: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    SEARCHES.get_or_init(Default::default)
}

/// What the node keeps of its files between orders: its volumes as last
/// looked at, its threads' folders as last looked at, and Quick Go-To's
/// index. One for each node's data folder. Every answer is from these, in
/// memory: the looks at the disk they need are theirs, in the background.
pub(crate) struct FileState {
    volumes: Arc<Volumes>,
    index: QuickIndex,
    threads: Arc<ThreadCache>,
    /// Threads this node has no record of, looked up lately ([`MissingFolders`]).
    missing: MissingFolders,
}

/// How long a thread this node has no record of (a cloud sandbox's thread,
/// whose archives this node packs) is taken as having none, before the
/// store is looked at again for it.
const MISSING_FOLDER_TTL: Duration = Duration::from_secs(5);
/// The most threads with no record kept at once.
const MISSING_FOLDERS_MAX: usize = 2048;

/// Threads this node has no record of, each with when the store last said
/// so: a read for one of them (each piece of a sandbox's pull, every
/// 128 KiB) never waits on the store's lock again for
/// [`MISSING_FOLDER_TTL`]. A thread added since is seen at once, from the
/// store's memory of folders ([`thread_folder_fast`]), never from here.
#[derive(Default)]
pub(crate) struct MissingFolders(Mutex<HashMap<pill_proto::ThreadId, Instant>>);

impl MissingFolders {
    /// Whether the store said `thread` has no record less than
    /// [`MISSING_FOLDER_TTL`] before `now`.
    fn is_missing(&self, thread: &pill_proto::ThreadId, now: Instant) -> bool {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).is_some_and(|at| now.saturating_duration_since(*at) < MISSING_FOLDER_TTL)
    }

    /// The store said at `now` that `thread` has no record. Bounded: past
    /// [`MISSING_FOLDERS_MAX`] the ones out of date go, and if none is, all.
    fn note(&self, thread: &pill_proto::ThreadId, now: Instant) {
        let mut missing = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if missing.len() >= MISSING_FOLDERS_MAX && !missing.contains_key(thread) {
            missing.retain(|_, at| now.saturating_duration_since(*at) < MISSING_FOLDER_TTL);
            if missing.len() >= MISSING_FOLDERS_MAX {
                missing.clear();
            }
        }
        missing.insert(thread.clone(), now);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

/// The folder `thread` works in, as this node's record names it: from the
/// store's memory when noted (a thread added since is seen at once); `None`
/// at once for a thread the store said lately it has no record of
/// ([`MissingFolders`]); else the store is looked at, and a thread with no
/// record noted as such.
fn thread_folder_fast(missing: &MissingFolders, store: &crate::store::Store, thread: &pill_proto::ThreadId) -> Option<String> {
    if let Some(folder) = store.thread_folder_cached(thread) {
        return Some(folder);
    }
    if missing.is_missing(thread, Instant::now()) {
        return None;
    }
    match store.thread_folder(thread) {
        Ok(Some(folder)) => Some(folder),
        Ok(None) => {
            missing.note(thread, Instant::now());
            None
        }
        Err(err) => {
            tracing::debug!(thread = %thread, error = %err, "a thread's folder could not be looked up");
            None
        }
    }
}

/// How many threads of the node's own read and list files for the hub
/// always ([`FileIoPool`]).
const FILE_IO_WORKERS: usize = 8;
/// The most threads the [`FileIoPool`] grows to while every one is busy
/// (reads held up by a slow disk, a drive gone): more start as tasks wait,
/// and end once idle for [`FILE_IO_OVERFLOW_IDLE`].
const FILE_IO_MAX: usize = 64;
/// How long a thread the [`FileIoPool`] grew by waits for a task before it
/// ends.
const FILE_IO_OVERFLOW_IDLE: Duration = Duration::from_secs(30);
/// How long a task may wait in the [`FileIoPool`]'s queues: past it the hub
/// has stopped waiting for its answer (its `ANSWER`, 20 s), so it is
/// answered with an error and never done.
const FILE_IO_QUEUE_TTL: Duration = Duration::from_secs(20);
/// How many interactive tasks in a row go while a sandbox's pull waits,
/// before one of its pieces goes all the same.
const FILE_IO_INTERACTIVE_BURST: usize = 4;

/// Which queue of the [`FileIoPool`] a task waits in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FileIoTier {
    /// A listing or a read someone waits on: a member's, an agent's.
    Interactive,
    /// A piece of an archive a sandbox's job pulls (`sandbox-pull-*`).
    Pull,
}

impl FileIoTier {
    /// The tier of a read, by its id.
    fn of_read(id: &str) -> FileIoTier {
        if id.starts_with("sandbox-pull-") { FileIoTier::Pull } else { FileIoTier::Interactive }
    }
}

/// What becomes of a task taken from the [`FileIoPool`]'s queues.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FileIoFate {
    /// It is done.
    Run,
    /// It waited past the queue's time: answered with an error, never done.
    Expired,
    /// No thread is there to do it: answered with an error.
    Unavailable,
}

/// A task waiting in the [`FileIoPool`]'s queues, with when it was put.
struct FileIoTask {
    enqueued: Instant,
    task: Box<dyn FnOnce(FileIoFate) + Send + 'static>,
}

/// The tasks waiting for a [`FileIoPool`]'s threads, in two queues, and how
/// its threads stand. Kept under one lock, so the count of threads is never
/// out of step with what they do.
#[derive(Default)]
struct FileIoQueue {
    interactive: VecDeque<FileIoTask>,
    pull: VecDeque<FileIoTask>,
    /// Interactive tasks taken in a row while a pull's task waited.
    interactive_streak: usize,
    /// Threads waiting for a task.
    idle: usize,
    /// Threads running, or starting.
    live: usize,
    /// The number the next thread is named by.
    next_worker: usize,
    closed: bool,
}

impl FileIoQueue {
    /// The next task: an interactive one first, but a pull's task once
    /// [`FILE_IO_INTERACTIVE_BURST`] interactive ones went while it waited.
    fn next(&mut self) -> Option<FileIoTask> {
        let pull_owed = !self.pull.is_empty() && self.interactive_streak >= FILE_IO_INTERACTIVE_BURST;
        if !pull_owed && let Some(task) = self.interactive.pop_front() {
            self.interactive_streak = if self.pull.is_empty() { 0 } else { self.interactive_streak + 1 };
            return Some(task);
        }
        let task = self.pull.pop_front().or_else(|| self.interactive.pop_front())?;
        self.interactive_streak = 0;
        Some(task)
    }

    fn waiting(&self) -> usize {
        self.interactive.len() + self.pull.len()
    }
}

/// Threads of the node's own that list folders and read files for the hub,
/// apart from the runtime's shared blocking threads (where searches walk
/// whole disks, past sessions are read, and the store is waited on): a
/// listing or a read never waits behind those. Reads and listings someone
/// waits on go ahead of a sandbox's pull, which still has a turn after
/// [`FILE_IO_INTERACTIVE_BURST`] of them. A few threads are always there;
/// while every one is busy and tasks wait, more start, up to a bound, and
/// end once idle. A task that waited past the queue's time is answered
/// with an error and never done; one that panics is answered with why, and
/// its thread goes on.
pub(crate) struct FileIoPool {
    queue: Mutex<FileIoQueue>,
    ready: Condvar,
    max_workers: usize,
    queue_ttl: Duration,
    overflow_idle: Duration,
}

/// Counts a thread of the [`FileIoPool`] out when it ends, however it ends.
struct FileIoLive<'a>(&'a FileIoPool);

impl Drop for FileIoLive<'_> {
    fn drop(&mut self) {
        let mut queue = self.0.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        queue.live = queue.live.saturating_sub(1);
    }
}

impl FileIoPool {
    /// A pool of `core` threads always, growing to `max` while busy.
    fn start(core: usize, max: usize) -> Arc<FileIoPool> {
        Self::start_with(core, max, FILE_IO_QUEUE_TTL, FILE_IO_OVERFLOW_IDLE)
    }

    /// As [`FileIoPool::start`], a task let go once it waited `queue_ttl`,
    /// and a thread it grew by ended once idle for `overflow_idle`.
    fn start_with(core: usize, max: usize, queue_ttl: Duration, overflow_idle: Duration) -> Arc<FileIoPool> {
        let core = core.max(1);
        let pool = Arc::new(FileIoPool { queue: Mutex::new(FileIoQueue::default()), ready: Condvar::new(), max_workers: max.max(core), queue_ttl, overflow_idle });
        for _ in 0..core {
            let id = {
                let mut queue = pool.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                queue.live += 1;
                queue.next_worker += 1;
                queue.next_worker - 1
            };
            pool.spawn_worker(id, true);
        }
        pool
    }

    /// Starts thread `id`, counted in `live` already: counted out again if
    /// it cannot start.
    fn spawn_worker(self: &Arc<Self>, id: usize, core: bool) -> bool {
        let pool = self.clone();
        let started = std::thread::Builder::new().name(format!("pill-file-io-{id}")).spawn(move || pool.work(core));
        if let Err(err) = started {
            tracing::warn!(error = %err, "a thread for reading files could not start");
            let mut queue = self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            queue.live = queue.live.saturating_sub(1);
            return false;
        }
        true
    }

    fn work(&self, core: bool) {
        let _live = FileIoLive(self);
        loop {
            let task = {
                let mut queue = self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                loop {
                    if let Some(task) = queue.next() {
                        break task;
                    }
                    if queue.closed {
                        return;
                    }
                    queue.idle += 1;
                    if core {
                        queue = self.ready.wait(queue).unwrap_or_else(std::sync::PoisonError::into_inner);
                    } else {
                        let (again, waited) = self.ready.wait_timeout(queue, self.overflow_idle).unwrap_or_else(std::sync::PoisonError::into_inner);
                        queue = again;
                        if waited.timed_out() && queue.waiting() == 0 {
                            queue.idle -= 1;
                            // The lock goes before the count out takes it.
                            drop(queue);
                            return;
                        }
                    }
                    queue.idle -= 1;
                }
            };
            let fate = if task.enqueued.elapsed() > self.queue_ttl { FileIoFate::Expired } else { FileIoFate::Run };
            // A task's own panic is answered by the task ([`FileIoPool::run`]);
            // one in its answer never ends the thread either.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || (task.task)(fate)));
        }
    }

    /// Do `work` on one of the pool's threads, in `tier`'s queue, and give
    /// `done` what it made, or why not (a panic, a wait past the queue's
    /// time, no thread to do it). A thread more starts when more tasks
    /// wait than threads are idle, up to the pool's bound.
    pub(crate) fn run<T: Send + 'static>(self: &Arc<Self>, tier: FileIoTier, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(Result<T, String>) + Send + 'static) {
        let task = Box::new(move |fate: FileIoFate| {
            let made = match fate {
                FileIoFate::Run => std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|panic| {
                    panic.downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| "it panicked".to_owned())
                }),
                FileIoFate::Expired => Err("file I/O queue timed out".to_owned()),
                FileIoFate::Unavailable => Err("file I/O worker unavailable".to_owned()),
            };
            done(made);
        });
        let mut queue = self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let task = FileIoTask { enqueued: Instant::now(), task };
        match tier {
            FileIoTier::Interactive => queue.interactive.push_back(task),
            FileIoTier::Pull => queue.pull.push_back(task),
        }
        // More tasks wait than idle threads will take: one more thread.
        let grow = queue.waiting() > queue.idle && queue.live < self.max_workers;
        let id = grow.then(|| {
            queue.live += 1;
            queue.next_worker += 1;
            queue.next_worker - 1
        });
        drop(queue);
        if let Some(id) = id {
            self.spawn_worker(id, false);
        }
        self.ready.notify_one();
        // No thread at all (none could start): nothing waiting would ever
        // be done, so each is answered now.
        let mut queue = self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if queue.live == 0 {
            let waiting = &mut *queue;
            let orphans: Vec<FileIoTask> = waiting.interactive.drain(..).chain(waiting.pull.drain(..)).collect();
            drop(queue);
            for orphan in orphans {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || (orphan.task)(FileIoFate::Unavailable)));
            }
        }
    }

    /// No task is taken once the ones waiting are done: the threads end.
    #[cfg(test)]
    fn close(&self) {
        self.queue.lock().unwrap().closed = true;
        self.ready.notify_all();
    }

    #[cfg(test)]
    fn live(&self) -> usize {
        self.queue.lock().unwrap().live
    }
}

/// The node's one [`FileIoPool`], started the first time it is wanted.
fn file_io() -> &'static Arc<FileIoPool> {
    static POOL: OnceLock<Arc<FileIoPool>> = OnceLock::new();
    POOL.get_or_init(|| FileIoPool::start(FILE_IO_WORKERS, FILE_IO_MAX))
}

/// How often the watch is made to match the roots the index holds.
#[cfg(not(target_os = "linux"))]
const WATCH_EVERY: Duration = Duration::from_secs(5);

/// The node's own [`FileState`], made the first time it is wanted.
fn state_of(node: &Arc<Node>) -> Arc<FileState> {
    static STATES: OnceLock<Mutex<HashMap<std::path::PathBuf, Arc<FileState>>>> = OnceLock::new();
    let data = node.shared.config.data.clone();
    let mut states = STATES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    states
        .entry(data.clone())
        .or_insert_with(|| {
            let volumes = Arc::new(Volumes::new());
            let folder = data.join("threads");
            // Resolved once, as every path the index holds is.
            let folder = pill_files::canonical(&folder).unwrap_or(folder);
            let threads = Arc::new(ThreadCache::new(folder));
            let state = Arc::new(FileState { index: QuickIndex::new(Some(threads.clone()), volumes.clone()), volumes, threads, missing: MissingFolders::default() });
            #[cfg(not(target_os = "linux"))]
            watch(state.index.clone());
            state
        })
        .clone()
}

/// The watch that covers the index's project folders and threads' own, kept
/// on a thread of its own (never on an answer's way): every few seconds it
/// is made to match the roots the index holds, and a change seen marks its
/// root (in a thread's folder, that thread alone) to be looked at again.
/// A folder whose watch broke (it reported an error, or on Windows the folder
/// was removed or moved) is watched anew and looked at again. A folder that
/// cannot be watched is looked at on a timer instead. On Linux there is no such
/// watch: inotify wants one watch per folder, so the index looks again on its
/// own, threads' folders each only when their folders' times changed.
#[cfg(not(target_os = "linux"))]
fn watch(index: QuickIndex) {
    let broken = Arc::new(Broken::new(cfg!(windows)));
    let (marking, breaking) = (index.clone(), broken.clone());
    let made = notify::recommended_watcher(move |event: notify::Result<notify::Event>| heard(&marking, &breaking, event));
    let mut watcher = match made {
        Ok(watcher) => watcher,
        Err(err) => {
            tracing::warn!(error = %err, "Quick Go-To's folders can't be watched: they are looked at again every few seconds instead");
            return;
        }
    };
    let started = std::thread::Builder::new().name("pill-goto-watch".into()).spawn(move || {
        let mut roots = WatchedRoots::default();
        loop {
            roots.keep(&index, &mut watcher, &broken);
            std::thread::sleep(WATCH_EVERY);
        }
    });
    if let Err(err) = started {
        tracing::warn!(error = %err, "Quick Go-To's watch could not start");
    }
}

/// The folders whose watch broke since last asked.
#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Default)]
struct Broken {
    /// Whether a watch ends when its folder is removed, even if the folder
    /// comes back, and stays on its folder when that is moved (Windows).
    /// FSEvents watches a path, whatever is there: watching it again would only
    /// restart its stream for every folder.
    ends_with_folder: bool,
    noted: Mutex<Noted>,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Default)]
struct Noted {
    /// The folders watched, as [`WatchedRoots::keep`] last left them: of all
    /// that is removed, only these end a watch.
    watched: BTreeSet<PathBuf>,
    /// Named by an error; `None` for one that named none, which may be any.
    failed: BTreeSet<Option<PathBuf>>,
    /// Watched folders that were removed.
    removed: BTreeSet<PathBuf>,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
impl Broken {
    fn new(ends_with_folder: bool) -> Self {
        Broken { ends_with_folder, ..Broken::default() }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Noted> {
        self.noted.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// What the watch of [`watch`] says, noted: a change marks its root, changes
/// lost mark the roots they may be in, and an error, or the removal of a
/// watched folder where that ends its watch, is kept for
/// [`WatchedRoots::keep`]. Built on every platform, so it is tested where the
/// tests run (Linux).
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn heard(index: &QuickIndex, broken: &Broken, event: notify::Result<notify::Event>) {
    match event {
        Ok(event) if event.need_rescan() => {
            if event.paths.is_empty() {
                index.mark_lost(None);
            }
            for path in &event.paths {
                index.mark_lost(Some(path));
            }
        }
        Ok(event) => {
            for path in &event.paths {
                index.mark_dirty(path);
            }
            if broken.ends_with_folder && matches!(event.kind, notify::EventKind::Remove(_)) {
                let mut held = broken.held();
                let Noted { watched, removed, .. } = &mut *held;
                removed.extend(event.paths.into_iter().filter(|path| watched.contains(path)));
            }
        }
        Err(err) => {
            tracing::warn!(error = %err, "Quick Go-To's watch reported an error: its folders are watched anew and looked at again");
            let mut held = broken.held();
            if err.paths.is_empty() {
                held.failed.insert(None);
            }
            held.failed.extend(err.paths.into_iter().map(Some));
        }
    }
}

/// The roots [`watch`] covers.
#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Default)]
struct WatchedRoots {
    watched: Vec<PathBuf>,
    /// Where a watch stays on a folder that is moved
    /// ([`Broken::ends_with_folder`]): the folder each of `watched` named when it
    /// was watched.
    watched_ids: HashMap<PathBuf, Option<FileIdentity>>,
    /// Those whose watch broke and is not back: what changed meanwhile was
    /// not seen, so each is looked at again once it is.
    lost: Vec<PathBuf>,
    /// Those that can't be watched for now: tried again each time, said once.
    refused: BTreeSet<PathBuf>,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
impl WatchedRoots {
    /// Makes the watch match the roots the index holds. A root whose watch
    /// broke is watched anew: Windows drops a watch it reported a fatal error
    /// for, and one whose folder was removed, which would leave the root listed
    /// as watched with nothing heard. One whose folder was moved it keeps, on
    /// that folder and without a word: each root is looked at for that.
    fn keep(&mut self, index: &QuickIndex, watcher: &mut impl notify::Watcher, broken: &Broken) {
        let wanted: Vec<PathBuf> = index.roots().into_iter().filter(|root| matches!(root.kind, RootKind::Place | RootKind::Threads)).map(|root| root.path).collect();
        let (failed, removed) = {
            let mut held = broken.held();
            (std::mem::take(&mut held.failed), std::mem::take(&mut held.removed))
        };
        // A folder removed took those in it with it, and left the ones it was in.
        let broke = |root: &PathBuf| {
            failed.iter().any(|path| path.as_ref().is_none_or(|path| path.starts_with(root) || root.starts_with(path)))
                || removed.iter().any(|path| root.starts_with(path))
        };
        let ids = &mut self.watched_ids;
        let moved = |root: &PathBuf, id: Option<FileIdentity>| broken.ends_with_folder && root_changed(root, id);
        let before = self.watched.clone();
        self.lost.retain(|root| wanted.contains(root));
        self.refused.retain(|root| wanted.contains(root));
        self.watched.retain(|root| {
            let kept = wanted.contains(root);
            if kept && !broke(root) && !moved(root, ids.get(root).copied().flatten()) {
                return true;
            }
            ids.remove(root);
            // Its watch may be gone already.
            let _ = watcher.unwatch(root);
            if kept {
                self.lost.push(root.clone());
            }
            false
        });
        for new in &wanted {
            if self.watched.contains(new) {
                continue;
            }
            // Listed before it is watched, so a removal right after is noted.
            broken.held().watched.insert(new.clone());
            // Which folder it is, asked before it is watched
            // ([`crate::watch::probe_dir_id`]).
            let id = if broken.ends_with_folder { dir_to_watch(new) } else { Ok(None) };
            match id.and_then(|id| watcher.watch(new, notify::RecursiveMode::Recursive).map(|()| id)) {
                Ok(id) => {
                    if broken.ends_with_folder {
                        self.watched_ids.insert(new.clone(), id);
                    }
                    self.refused.remove(new);
                    self.watched.push(new.clone());
                }
                Err(err) if self.refused.insert(new.clone()) => {
                    tracing::warn!(folder = %new.display(), error = %err, "a folder Quick Go-To indexes can't be watched: it is looked at again every few seconds instead");
                }
                Err(err) => tracing::debug!(folder = %new.display(), error = %err, "a folder Quick Go-To indexes still can't be watched"),
            }
        }
        broken.held().watched = self.watched.iter().cloned().collect();
        if self.watched != before {
            index.set_watched(self.watched.clone());
        }
        let watched = &self.watched;
        self.lost.retain(|root| {
            let back = watched.contains(root);
            if back {
                index.mark_lost(Some(root));
            }
            !back
        });
    }
}

impl FileState {
    /// The volumes, each with how far the index has it: from memory unless
    /// `fresh` (or there has been no look yet). Blocking.
    fn volumes_page(&self, order: &ListVolumes) -> VolumesPage {
        let listed = self.volumes.list(order.fresh);
        // New drives ready, or Home not yet walked: the planner is woken.
        self.index.warm(&[]);
        let volumes = listed
            .volumes
            .into_iter()
            .map(|mut volume| {
                let (index, indexed, indexing) = self.index.volume_state(&volume.id);
                volume.index = index;
                volume.indexed_files = indexed;
                volume.indexing = indexing;
                volume
            })
            .collect();
        VolumesPage {
            id: order.id.clone(),
            os: pill_files::volumes::os_name().into(),
            home: pill_files::volumes::home().to_string_lossy().into_owned(),
            volumes,
            volumes_rev: listed.rev,
            refreshed_at: listed.refreshed_at,
            error: None,
        }
    }
}

/// Take a frame that is about files; any other comes back.
pub fn take(node: &Arc<Node>, frame: HubFrame) -> Option<HubFrame> {
    if let Some(refused) = sealed_refusal(&frame) {
        node.link.send(refused);
        return None;
    }
    match frame {
        HubFrame::ListVolumes(order) => {
            let (node, state) = (node.clone(), state_of(node));
            tokio::spawn(async move {
                let id = order.id.clone();
                let page = tokio::task::spawn_blocking(move || state.volumes_page(&order))
                    .await
                    .unwrap_or_else(|err| VolumesPage { id, error: Some(format!("the volumes could not be looked at: {err}")), ..VolumesPage::default() });
                node.link.send(NodeFrame::VolumesPage(page));
            });
            None
        }
        HubFrame::FindFiles(order) => {
            let (node, state) = (node.clone(), state_of(node));
            tokio::spawn(async move {
                let (id, query) = (order.id.clone(), order.query.clone());
                let found = tokio::task::spawn_blocking(move || state.index.find(&order))
                .await
                .unwrap_or_else(|err| pill_proto::wire::FilesFound { id, query, error: Some(format!("the search stopped: {err}")), ..Default::default() });
                node.link.send(NodeFrame::FilesFound(found));
            });
            None
        }
        HubFrame::RecentFiles(order) => {
            let (node, state) = (node.clone(), state_of(node));
            tokio::spawn(async move {
                let id = order.id.clone();
                let page = tokio::task::spawn_blocking(move || pill_files::recent::recent(&order, Some(&state.threads), Some(&state.index)))
                    .await
                    .unwrap_or_else(|err| pill_proto::wire::RecentFilesPage { id, error: Some(format!("the look stopped: {err}")), ..Default::default() });
                node.link.send(NodeFrame::RecentFilesPage(page));
            });
            None
        }
        HubFrame::RevealFile(order) => {
            // Off the line of orders: the file manager is waited on for a
            // few seconds at most (`pill_files::reveal::WAIT`).
            // A path a thread names that is not absolute is in the folder
            // the thread works in, as a member's own read of it is.
            // The thread's folder is looked up beside the line too.
            // An absolute path (or one under `~`) is shown as named, with no
            // look at the store at all.
            let (node, id, state) = (node.clone(), order.id, state_of(node));
            tokio::spawn(async move {
                let looked = node.clone();
                let reveal = move || {
                    let path = match &order.thread {
                        Some(thread) => member_path(&looked.shared.config.data, &state.missing, looked.store(), thread, &order.path),
                        None => order.path,
                    };
                    // An agent held to folders is shown only what lies in
                    // them once links are followed, looked at before
                    // anything is shown.
                    let path = match &order.held {
                        Some(held) => held_reveal(&looked.shared.config.data, held, &path)?,
                        None => path,
                    };
                    pill_files::reveal::reveal_path(&path)
                };
                let shown = tokio::task::spawn_blocking(reveal).await.unwrap_or_else(|err| Err(format!("the reveal stopped: {err}")));
                node.link.send(NodeFrame::FileRevealed(revealed(id, shown)));
            });
            None
        }
        HubFrame::ListFolder(order) => {
            let (node, state) = (node.clone(), state_of(node));
            // A place the hub names inside a thread's own folder is listed
            // only inside the one this node gave that thread. A member's
            // own listing is of anything this machine's user may read.
            // Listed on the node's own threads for files ([`FileIoPool`]),
            // never behind a search's walk on the runtime's shared ones.
            let data = node.shared.config.data.clone();
            let key_file = node.shared.config.key_file.clone();
            let threads = data.join("threads");
            let id = order.id.clone();
            let looked = node.clone();
            let listing = move || {
                // One held to `within` for a thread: a path that is not
                // absolute, and the folder this node gave the thread, are
                // found as its reads find them ([`for_thread`]).
                let (order, within_own) = if order.unrestricted || order.folders_only { (order, None) } else { list_for_thread(&data, &state.missing, looked.store(), order) };
                // An agent's: held to the walls of the sealed compartments
                // it may not see into ([`agent_walls`]).
                let walls = agent_walls(&data, key_file.as_deref(), order.allowed_threads.as_deref());
                // Under fine-grained folder access: folders alone, but in
                // the folders its thread is allowed and the one this node
                // gave it.
                let own = order.thread.as_ref().and_then(|thread| own_folder(&data, thread.as_str()));
                let (mut page, failed) = pill_files::with_failure(|| {
                    if order.folders_only {
                        pill_files::list_folders_walled(&order, own.as_deref(), Some(&threads), walls.as_ref())
                    } else if order.unrestricted {
                        pill_files::list_unrestricted_walled(&order, walls.as_ref())
                    } else {
                        pill_files::list_in_walled(&order, within_own.as_deref(), Some(&threads), walls.as_ref())
                    }
                });
                // Why, as the app can act on it (a drive gone, a permission
                // wanted): from the system's own failure, never a look again.
                if page.error.is_some() {
                    page.failure = state.volumes.classify(&order.path, failed);
                }
                page
            };
            file_io().run(FileIoTier::Interactive, listing, move |page| {
                let page = page.unwrap_or_else(|why| pill_proto::wire::FolderPage { id, error: Some(format!("the listing stopped: {why}")), ..Default::default() });
                node.link.send(NodeFrame::FolderPage(page));
            });
            None
        }
        HubFrame::ReadFile(order) => {
            // A member's own read: a path a thread names is still in the
            // folder it works in, and then anything this machine's user may
            // read is read. Never an agent's: its reads keep `within`.
            // Taken at once: the thread's folder is looked up (the store,
            // the disk) beside the line, never on it.
            // Read on the node's own threads for files ([`FileIoPool`]):
            // a read someone waits on ahead of a sandbox's pull, and neither
            // behind a search's walk on the runtime's shared threads.
            let (node, state) = (node.clone(), state_of(node));
            let data = node.shared.config.data.clone();
            let key_file = node.shared.config.key_file.clone();
            let threads = data.join("threads");
            let (id, tier) = (order.id.clone(), FileIoTier::of_read(&order.id));
            let looked = node.clone();
            let reading = move || {
                let (order, own) = if order.unrestricted { (member_for_thread(&data, &state.missing, looked.store(), order), None) } else { for_thread(&data, &state.missing, looked.store(), order) };
                // What is mounted is looked up once for all this read is held
                // to, and anew for the next one. Not known, nothing is told
                // from either.
                let at = pill_files::Whereabouts::of(&data);
                if let Err(why) = at.looked(&order.path) {
                    return pill_proto::wire::FilePiece { id: order.id.clone(), error: Some(why), ..Default::default() };
                }
                // The host proof is this machine's own screen's alone
                // (Ruling 44): never read for anyone, by path or link.
                if crate::integrations::names_host_proof_beside(&data, &order.path, &at) {
                    return pill_proto::wire::FilePiece { id: order.id.clone(), error: Some(crate::integrations::HOST_PROOF_UNREADABLE.to_owned()), ..Default::default() };
                }
                // Nor the hub's keys for its projects' Agent-Managed
                // servers, on the hub's own machine.
                if names_hub_agent_keys_beside(&data, &order.path, &at) {
                    return pill_proto::wire::FilePiece { id: order.id.clone(), error: Some(HUB_AGENT_KEYS_UNREADABLE.to_owned()), ..Default::default() };
                }
                let walls = agent_walls(&data, key_file.as_deref(), order.allowed_threads.as_deref());
                let (mut piece, failed) = pill_files::with_failure(|| if order.unrestricted { pill_files::read_unrestricted_walled_beside(&order, walls.as_ref(), &at) } else { pill_files::read_in_walled_beside(&order, own.as_deref(), Some(&threads), walls.as_ref(), &at) });
                if piece.error.is_some() {
                    piece.failure = state.volumes.classify(&order.path, failed);
                }
                piece
            };
            file_io().run(tier, reading, move |piece| {
                let piece = piece.unwrap_or_else(|why| pill_proto::wire::FilePiece { id, error: Some(format!("the read stopped: {why}")), ..Default::default() });
                node.link.send(NodeFrame::FilePiece(piece));
            });
            None
        }
        HubFrame::SearchFiles(order) => {
            let stop = Arc::new(AtomicBool::new(false));
            {
                let mut going = searches().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                // The same search asked again while it goes: the first one stops.
                if let Some(before) = going.insert(order.id.clone(), stop.clone()) {
                    before.store(true, Ordering::Release);
                }
            }
            let node = node.clone();
            tokio::task::spawn_blocking(move || search(&node, order, stop));
            None
        }
        HubFrame::StopSearch(order) => {
            if let Some(stop) = searches().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&order.id) {
                stop.store(true, Ordering::Release);
            }
            None
        }
        other => Some(other),
    }
}

/// This build's ceiling for sealed folders on this OS, as Files must hold
/// to it: `Ok` on macOS, Linux and Windows (W1c's NTFS walker, passed
/// live), refused anywhere the platform says otherwise, so no folder is
/// listed, read or searched through a walker the platform does not vouch
/// for.
pub(crate) fn sealed_ceiling() -> Result<(), String> {
    pill_platform::require(pill_platform::Seam::SealedRoot, &pill_platform::sealed_root::capability()).map_err(|err| format!("Files are not offered on this machine yet ({err})"))
}

/// The answer to a Files order that reads, lists or searches, when the
/// sealed-folder ceiling ([`sealed_ceiling`]) refuses it; none for any
/// other order, or when it allows.
fn sealed_refusal(frame: &HubFrame) -> Option<NodeFrame> {
    if !matches!(frame, HubFrame::ReadFile(_) | HubFrame::ListFolder(_) | HubFrame::SearchFiles(_) | HubFrame::FindFiles(_) | HubFrame::RecentFiles(_)) {
        return None;
    }
    let error = Some(sealed_ceiling().err()?);
    Some(match frame {
        HubFrame::ReadFile(order) => NodeFrame::FilePiece(pill_proto::wire::FilePiece { id: order.id.clone(), error, ..Default::default() }),
        HubFrame::ListFolder(order) => NodeFrame::FolderPage(pill_proto::wire::FolderPage { id: order.id.clone(), error, ..Default::default() }),
        HubFrame::SearchFiles(order) => NodeFrame::SearchFound(SearchFound { id: order.id.clone(), matches: Vec::new(), end: Some(SearchEnd { via: "walk".into(), error, ..SearchEnd::default() }) }),
        HubFrame::FindFiles(order) => NodeFrame::FilesFound(pill_proto::wire::FilesFound { id: order.id.clone(), query: order.query.clone(), error, ..Default::default() }),
        HubFrame::RecentFiles(order) => NodeFrame::RecentFilesPage(pill_proto::wire::RecentFilesPage { id: order.id.clone(), error, ..Default::default() }),
        _ => return None,
    })
}

/// What no search says anything of, whoever asks for it: this node's host
/// proof ([`crate::integrations::names_host_proof`]) and the hub's keys for its
/// projects' servers ([`names_hub_agent_keys`]), as no read does. Looked up once
/// for a search.
struct NeverSearched {
    data: std::path::PathBuf,
    /// What each of them is on disk, in an overlay's layers too: so by any path
    /// that leads there, and by a hard link to it.
    #[cfg(unix)]
    ids: std::collections::HashSet<(u64, u64)>,
    /// Where the hub's keys are by a path that does not name their folder
    /// ([`agent_folders_elsewhere`]): only there, and where one does, is a file
    /// asked of by its path.
    elsewhere: Vec<std::path::PathBuf>,
}

impl NeverSearched {
    /// Refused where what is mounted could not be looked up, for a search of the
    /// folder asked for as `shown`: what each is in an overlay's layers is then
    /// not known.
    fn of(data: &std::path::Path, shown: &str) -> Result<NeverSearched, String> {
        let at = pill_files::Whereabouts::of(data);
        at.looked(shown)?;
        #[cfg(unix)]
        let ids = {
            let files = |folder: &std::path::Path| -> Vec<std::path::PathBuf> { std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect() };
            let mut all: Vec<std::path::PathBuf> = files(&data.join(crate::integrations::DIR)).into_iter().filter(|path| named_as_proof(path)).collect();
            let dirs: Vec<std::path::PathBuf> = crate::drive::pill_data_roots(data, data).iter().map(|root| root.join(HUB_AGENT_DIR)).collect();
            for project in dirs.iter().flat_map(|dir| files(dir)) {
                all.extend(files(&project));
                all.push(project);
            }
            all.extend(keys_where_covered(&at, &dirs));
            all.iter().filter(|path| path.is_file()).flat_map(|path| at.beside(path).numbers()).collect()
        };
        Ok(NeverSearched {
            data: data.to_path_buf(),
            #[cfg(unix)]
            ids,
            elsewhere: agent_folders_elsewhere(data, &at),
        })
    }

    /// Whether the file a search came to at `path` is one of them.
    fn holds(&self, path: &std::path::Path, meta: &std::fs::Metadata) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if self.ids.contains(&(meta.dev(), meta.ino())) {
                return true;
            }
        }
        #[cfg(not(unix))]
        let _ = meta;
        (named_as_proof(path) && crate::integrations::names_host_proof(&self.data, &path.to_string_lossy()))
            || ((path.iter().any(is_agent_dir) || self.elsewhere.iter().any(|folder| path.starts_with(folder))) && names_hub_agent_keys(&self.data, &path.to_string_lossy()))
    }
}

/// Each place a hub's Agent-Managed folder ([`HUB_AGENT_DIR`]), or a folder or
/// file in it, is found by a path that does not name that folder: where it is
/// mounted, where what is mounted in it is from, and where a link at its name
/// leads; each of those again in a mount of the whole machine; and where what is
/// mounted in any of them, or over a folder mounted as it, is from; and where it
/// is found while something is mounted over it. A hub's here
/// is one of [`names_hub_agent_keys`]'s, in Pill's data or beside a record a
/// mount leads to, and that says of each file there whether it is one of its
/// keys.
fn agent_folders_elsewhere(data: &std::path::Path, at: &pill_files::Whereabouts) -> Vec<std::path::PathBuf> {
    use std::path::{Path, PathBuf};
    let dirs: Vec<PathBuf> = crate::drive::pill_data_roots(data, data).iter().map(|root| root.join(HUB_AGENT_DIR)).collect();
    let mut folders: std::collections::BTreeSet<PathBuf> = dirs.iter().cloned().collect();
    let is_hubs = |dir: &&Path| dir.file_name().is_some_and(is_agent_dir) && dir.parent().is_some_and(|hub| hub.join("record.db").is_file());
    let mounted = at.names_of_each(at.mounts_named(is_agent_dir));
    let above: std::collections::BTreeSet<&Path> = mounted.iter().flat_map(|name| name.ancestors()).collect();
    folders.extend(above.into_iter().filter(is_hubs).map(Path::to_path_buf));
    let real: Vec<PathBuf> = folders.iter().filter_map(|folder| std::fs::canonicalize(folder).ok()).collect();
    folders.extend(real);
    let kept: Vec<&Path> = folders.iter().map(PathBuf::as_path).collect();
    let mut asked: std::collections::HashSet<PathBuf> = folders.iter().cloned().chain(at.mounts_of_each(&kept)).collect();
    // Each by its other names too: `mounts_of_each` leaves out what is mounted
    // there only with the whole machine, or a folder it is in
    // (`mount --rbind / /host`).
    let mut found = at.names_of_each(asked.iter().cloned());
    // What is mounted in one of them, by whichever name, is refused by a read
    // where it is from too, for a hub in Pill's data; and so on, in that. So is
    // what is mounted over a folder that is mounted as a hub's, whose path leads
    // there no more: by where that lies. And where a folder of any of it is
    // mounted: `mounts_of_each` leaves those out above for one that holds the
    // very place it is mounted on.
    let mut followed = std::collections::HashSet::new();
    let mut next = at.mounts_lying_in_each(&kept);
    next.extend(at.mounts_inside_each(found.iter().map(PathBuf::as_path)));
    loop {
        next.retain(|on| followed.insert(on.clone()));
        if next.is_empty() {
            break;
        }
        let of = at.mounts_of_each(&next.iter().map(PathBuf::as_path).collect::<Vec<_>>());
        let more: Vec<PathBuf> = at.names_of_each(next.into_iter().chain(of).filter(|place| asked.insert(place.clone()))).into_iter().filter(|path| !found.contains(path)).collect();
        next = at.mounts_inside_each(more.iter().map(PathBuf::as_path));
        found.extend(more);
    }
    // And where one that something is mounted over is found.
    found.extend(at.names_covered_in(&hub_agent_folders(&where_covered(&dirs))));
    found.into_iter().filter(|path| !path.iter().any(is_agent_dir)).collect()
}

/// Whether `path` has the host proof's name, or one being written has.
fn named_as_proof(path: &std::path::Path) -> bool {
    path.file_name().map(|name| name.to_string_lossy()).is_some_and(|name| name == crate::integrations::HOST_PROOF || name.starts_with(&format!(".{}.", crate::integrations::HOST_PROOF)))
}

/// The walls an agent's read is held to here ([`pill_files::Walls`]): the
/// own folders in this node's state of the threads it may see (`allowed`,
/// as the hub names them) alone, and never the node's record, nor the
/// node's own key file (`key_file`, from
/// [`crate::node::Config::key_file`]) by any name. The same whether it may
/// read any folder or, under fine-grained folder access, only those it is
/// sent `within`: a folder it is allowed may hold some of Pill's own. None
/// where the hub names no threads: a member's or the hub's own read, a
/// contact's, a sandbox's pull.
fn agent_walls(data: &std::path::Path, key_file: Option<&std::path::Path>, allowed: Option<&[String]>) -> Option<pill_files::Walls> {
    allowed.map(|allowed| pill_files::Walls::of_roots(data, &pill_roots(data), allowed).with_secret_files(&pill_secret_files(key_file)))
}

/// The folders of the node's own that hold, for each thread, a home apart of
/// a harness of its (and, once a run renews it, a sign-in of its own).
const OVERLAYS_APART: [&str; 2] = [crate::harness_tools::CODEX_OVERLAYS, crate::harness_tools::MUSE_OVERLAYS];

/// The walls a change of a file is held to here, and what is said of one
/// that is not read ([`pill_files::write::WriteTarget::walled`]): the files
/// it never touches under any name, by what each really is. Pill's records
/// and secrets as an agent's read is held off them ([`agent_walls`]), and
/// what no one reads through Pill at all: this machine's host proof and the
/// hub's keys for its projects' servers. The machine's keys and logins too,
/// but for a member's own (`allowed` none), held off those by path.
pub(crate) fn change_walls(data: &std::path::Path, key_file: Option<&std::path::Path>, allowed: Option<&[String]>) -> Option<pill_files::Walls> {
    let mut never: Vec<std::path::PathBuf> = vec![data.join(crate::integrations::DIR).join(crate::integrations::HOST_PROOF)];
    let dirs: Vec<std::path::PathBuf> = crate::drive::pill_data_roots(data, data).iter().map(|root| root.join(HUB_AGENT_DIR)).collect();
    for project in dirs.iter().flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten()) {
        never.push(project.path());
        never.extend(std::fs::read_dir(project.path()).into_iter().flatten().flatten().map(|key| key.path()));
    }
    // And where one of those is found while something is mounted over it.
    #[cfg(unix)]
    never.extend(keys_where_covered(&pill_files::Whereabouts::of(data), &dirs).into_iter().filter(|key| key.is_file()));
    // Deeper in the node's data, by another name alone: the integrations'
    // kept secrets and sign-ins, the harnesses' homes, the versions kept of
    // files, and other threads' own folders (a member's change is held off
    // none of those: they are his).
    let integrations = data.join(crate::integrations::DIR);
    let mut folders = vec![data.join("homes"), integrations.join(crate::integrations::PROFILES), data.join(crate::file_write::HISTORY_FOLDER)];
    // The profiles' temporary files too, wherever they are: Chrome's cookies.
    folders.push(integrations.join(crate::integrations::TEMPORARY));
    // What was moved out of them, sign-ins and secrets in it, and what this
    // machine's own runs keep for them, which those run code from.
    folders.extend([crate::integrations::LEFT_BEHIND, crate::integrations::SET_ASIDE, crate::integrations::LOCAL_STATE].map(|beside| integrations.join(beside)));
    folders.extend(crate::integrations::short_parents());
    let walls = agent_walls(data, key_file, Some(allowed.unwrap_or_default()))?
        .with_secret_files(&never)
        .with_nested(vec![integrations.join(crate::integrations::SECRETS)], folders, vec![data.join("threads")], OVERLAYS_APART.iter().map(|apart| data.join(apart)).collect(), allowed.is_some());
    Some(if allowed.is_some() { walls } else { walls.without_host_vaults() })
}

/// Every folder of Pill's own data on this machine beside the node's
/// (`data`): a hub's kept beside it, the `.pill` folder holding both,
/// `PILL_HUB_DATA`, the system's places and the integrations' temporary
/// folders outside it ([`crate::drive::pill_data_roots`]),
/// and the home's own ([`pill_roots_in`]), wherever this node's own data
/// lies (`PILL_NODE_DATA`). An agent's read reaches none of it
/// ([`agent_walls`]).
fn pill_roots(data: &std::path::Path) -> Vec<std::path::PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty()).map(std::path::PathBuf::from);
    pill_roots_in(data, home.as_deref())
}

/// The files walled for an agent by what each really is, beyond Pill's
/// data folders ([`pill_files::Walls::with_secret_files`]): this node's own
/// key file (`key_file`, `PILL_NODE_KEY_FILE` as `main` read it before it
/// took the variable out of the process), wherever it lies, and the hub's
/// own records and keys at the top of a `PILL_HUB_DATA` the system shares
/// with everything (never walled whole: [`crate::drive::shared_hub_files`]).
pub(crate) fn pill_secret_files(key_file: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    key_file.map(std::path::Path::to_path_buf).into_iter().chain(crate::drive::shared_hub_files()).collect()
}

/// The folders in a home (`home`) Pill keeps its data in, a hub's inside
/// each: `~/.pill`, the desktop app's, by its name and its identifier
/// (`dev.pill.app`), on a Mac (`~/Library/Application Support/...`) and
/// elsewhere (`~/.local/share/...`), and the hub's `install.sh` sets up
/// for a user (`~/.local/share/pill-hub`).
const HOME_PILL_DATA: [&str; 6] = [".pill", "Library/Application Support/pill", "Library/Application Support/dev.pill.app", ".local/share/pill", ".local/share/dev.pill.app", ".local/share/pill-hub"];

/// The folders Pill keeps its data in, by the paths they are known by, there or
/// not: in the home given ([`HOME_PILL_DATA`]) and the system's, and the hub's
/// `PILL_HUB_DATA` names.
pub(crate) fn pill_folders(home: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let in_home = home.into_iter().flat_map(|home| HOME_PILL_DATA.iter().map(move |rest| rest.split('/').fold(home.to_path_buf(), |path, part| path.join(part))));
    let named = std::env::var_os("PILL_HUB_DATA").filter(|dir| !dir.is_empty()).map(|dir| pill_files::named_dirs(&dir)).unwrap_or_default();
    in_home.chain([pill_files::INSTALL_HUB_MAC, pill_files::INSTALL_HUB_ROOT, "/var/lib/pill"].map(std::path::PathBuf::from)).chain(named.into_iter().filter(|dir| dir.is_absolute())).collect()
}

/// [`pill_roots`], with the home folder given (`home`): beside the node's
/// data and [`crate::drive::pill_data_roots`], each of the home's folders of
/// Pill's data ([`HOME_PILL_DATA`]) and the hub's inside it, whenever they
/// are there, so the walls ([`pill_files::Walls::of_roots`]) take the
/// identities of the hub's record and keys (`<folder>/hub/record.db`,
/// `keys.db`, `local.key`) as well as walling the folder whole.
fn pill_roots_in(data: &std::path::Path, home: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let mut roots = crate::drive::pill_data_roots(data, data);
    if let Some(home) = home {
        for rest in HOME_PILL_DATA {
            let base = rest.split('/').fold(home.to_path_buf(), |path, part| path.join(part));
            for dir in [base.join("hub"), base] {
                if dir.is_dir() && !roots.contains(&dir) {
                    roots.push(dir);
                }
            }
        }
    }
    roots
}

/// The sockets a hub listens on, in its data folder.
const HUB_SOCKETS: [&str; 3] = ["hub.sock", "gateway.sock", "run/node.sock"];

/// Every place of Pill's own data on this machine, there yet or not, for the
/// walls around a child the node starts ([`crate::data_walls`]): the folders
/// an agent's read never reaches ([`pill_roots_in`]) for the person's home
/// (`home`) and the node's own, by the name it was given and as it really is
/// (its folder may be a link into a hub's); a hub's data this node's lies in
/// (a hub's own node keeps its in `<hub data>/local-node/data`); the hub's
/// socket where `PILL_HUB_SOCKET` puts it; and the files kept beside what is
/// not Pill's alone ([`pill_secret_files`]) with that hub's sockets, and the
/// desktop app's `device-token`, which lies beside its hub's folder.
pub(crate) fn pill_places(data: &std::path::Path, key_file: Option<&std::path::Path>, home: &std::path::Path) -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    let below = |base: &std::path::Path, rest: &str| rest.split('/').fold(base.to_path_buf(), |path, part| path.join(part));
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let mut places: Vec<PathBuf> = Vec::new();
    let given = std::path::absolute(data).unwrap_or_else(|_| data.to_path_buf());
    let real = std::fs::canonicalize(&given).ok().filter(|real| *real != given);
    for data in std::iter::once(given).chain(real) {
        places.extend(pill_roots(&data));
        // A folder above that holds a hub's record is that hub's data: walled
        // whole, unless the system shares it with everything (its files then).
        for above in data.ancestors().skip(1).filter(|dir| dir.join("record.db").is_file() || dir.join("local.key").is_file()) {
            if crate::drive::shared_with_everything(above) {
                places.extend(pill_files::pill_top_files(above));
            } else {
                places.push(above.to_path_buf());
                places.extend(above.parent().map(|beside| beside.join("device-token")));
            }
        }
    }
    for home in [Some(home.to_path_buf()), env("HOME")].into_iter().flatten().filter(|home| home.is_absolute()) {
        places.extend(HOME_PILL_DATA.iter().map(|rest| below(&home, rest)));
    }
    if let Some(share) = env("XDG_DATA_HOME") {
        places.extend(["pill", "dev.pill.app", "pill-hub"].map(|name| share.join(name)));
    }
    places.extend([pill_files::INSTALL_HUB_MAC, pill_files::INSTALL_HUB_ROOT, "/var/lib/pill"].map(PathBuf::from));
    places.extend(env("PILL_HUB_SOCKET"));
    places.extend(pill_secret_files(key_file));
    let as_they_are: Vec<PathBuf> = places.iter().filter_map(|place| std::fs::canonicalize(place).ok()).collect();
    places.extend(as_they_are);
    let mut beside: Vec<PathBuf> = Vec::new();
    for place in &places {
        let Some((folder, name)) = place.parent().zip(place.file_name()) else { continue };
        if name == "hub" {
            beside.push(folder.join("device-token"));
        }
        // A record named by itself is one in a shared folder.
        if name == "record.db" {
            beside.extend(HUB_SOCKETS.iter().map(|socket| below(folder, socket)));
        }
    }
    places.extend(beside);
    let mut out: Vec<PathBuf> = Vec::new();
    for place in places {
        if !out.contains(&place) {
            out.push(place);
        }
    }
    out
}

/// Why a read of the hub's Agent-Managed folder is refused.
pub const HUB_AGENT_KEYS_UNREADABLE: &str = "permission denied: the hub keeps its projects' server keys there, and they are never read through Pill";

/// The folder a hub keeps its projects' SSH keys for their Agent-Managed
/// servers in, and those servers' host keys and tunnels
/// (`<hub data>/agent_managed/`).
const HUB_AGENT_DIR: &str = "agent_managed";

/// Whether a folder's name is [`HUB_AGENT_DIR`], in any case: a case-blind disk
/// (macOS, Windows) opens `Agent_Managed` as the same folder.
fn is_agent_dir(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|name| name.eq_ignore_ascii_case(HUB_AGENT_DIR))
}

/// A hub's Agent-Managed folders, as [`names_hub_agent_keys`] knows them: `dirs`,
/// in Pill's data here, and any beside a hub's record.
fn hub_agent_folders(dirs: &[std::path::PathBuf]) -> pill_files::KeptFolders<'_> {
    pill_files::KeptFolders { folders: dirs, named: is_agent_dir, record: "record.db" }
}

/// The hubs' data folders known by where they are alone, there to be seen or not:
/// the system's, and the one `install.sh` sets up for a user, in `XDG_DATA_HOME`
/// (`xdg`) or in the home (`home`): either, as it may have been told of one that
/// this process is not.
fn hubs_by_place(xdg: Option<std::ffi::OsString>, home: Option<std::ffi::OsString>) -> Vec<std::path::PathBuf> {
    let given = |dir: Option<std::ffi::OsString>| dir.map(std::path::PathBuf::from).filter(|dir| dir.is_absolute());
    let shares = given(xdg).into_iter().chain(given(home).map(|home| home.join(".local").join("share")));
    let system = [pill_files::INSTALL_HUB_ROOT, "/var/lib/pill", pill_files::INSTALL_HUB_MAC].map(std::path::PathBuf::from);
    shares.map(|share| share.join("pill-hub")).chain(system).collect()
}

/// `dirs`, the Agent-Managed folders in Pill's data here, and that of each of
/// [`hubs_by_place`]: what is mounted over a folder one is in hides that it is
/// there, and [`crate::drive::pill_data_roots`] has it only while it is seen.
fn where_covered(dirs: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    let mut all = dirs.to_vec();
    for hub in hubs_by_place(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME")) {
        let dir = hub.join(HUB_AGENT_DIR);
        if !all.contains(&dir) {
            all.push(dir);
        }
    }
    all
}

/// Whether `at` lies in a hub's Agent-Managed folder (`dirs`: those in Pill's
/// data, to which [`where_covered`] adds) that something is mounted over, or over
/// a part of: its keys are found where they were mounted before, by paths that say
/// so no more.
pub(crate) fn in_covered_hub_keys(at: &pill_files::Whereabouts, dirs: &[std::path::PathBuf]) -> bool {
    at.covered_in(&hub_agent_folders(&where_covered(dirs)))
}

/// The files a project's key is kept in, in its folder of [`HUB_AGENT_DIR`].
const KEY_FILES: [&str; 2] = ["id_ed25519", "id_ed25519.pub"];

/// Where a key in one of `dirs`, or of those [`where_covered`] adds, may be while
/// something is mounted over that, to tell a hard link to it by: a project's
/// folder, or a key, may be found there by itself. No other file there is said to
/// be one: what is found may be an overlay with more in it, whose layer's name
/// leads there only now.
#[cfg(unix)]
fn keys_where_covered(at: &pill_files::Whereabouts, dirs: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    let mut all = Vec::new();
    for place in at.names_of_covered(&where_covered(dirs)) {
        let projects = std::fs::read_dir(&place).into_iter().flatten().flatten().map(|project| project.path());
        all.extend(projects.chain([place.clone()]).flat_map(|folder| KEY_FILES.map(|key| folder.join(key))));
        all.push(place);
    }
    all
}

/// Whether `path` names anything in a hub's Agent-Managed folder on this
/// machine (`<hub data>/agent_managed/`, its projects' private SSH keys
/// among it): never read for anyone, by path or link, as the host proof is
/// not (Ruling 44). The hub's folder is any of Pill's data here
/// (`drive::pill_data_roots`: the `hub` beside this node's, `PILL_HUB_DATA`,
/// the system's own), or any folder that holds a hub's record
/// (`record.db`) wherever it is. Read as the file reader reads it
/// (trimmed, a `file://` address taken as its path, `~` expanded), as
/// written and with every link followed, the folder's name in any case;
/// a hard link to one of its keys too.
pub fn names_hub_agent_keys(data: &std::path::Path, path: &str) -> bool {
    names_hub_agent_keys_beside(data, path, &pill_files::Whereabouts::of(data))
}

/// As [`names_hub_agent_keys`], with what was looked up for `near`, a place
/// looked at for this same read: never one kept from another.
pub(crate) fn names_hub_agent_keys_beside(data: &std::path::Path, path: &str, near: &pill_files::Whereabouts) -> bool {
    let raw = path.trim();
    let raw = raw.strip_prefix("file://").unwrap_or(raw);
    let expanded = pill_files::expand(raw);
    let real = std::fs::canonicalize(&expanded).ok().or_else(|| {
        let parent = std::fs::canonicalize(expanded.parent()?).ok()?;
        Some(parent.join(expanded.file_name()?))
    });
    let roots = crate::drive::pill_data_roots(data, data);
    let dirs: Vec<std::path::PathBuf> = roots.iter().map(|root| root.join(HUB_AGENT_DIR)).collect();
    // As written, its `..` taken back: a hub's folder wherever it is.
    let as_written = lexical(&expanded);
    // And by every other path that leads there: a mount of it or of a folder
    // above it, or the layers an overlay keeps it in.
    // What is mounted not known, any path may be one.
    let at = near.beside(real.as_deref().unwrap_or(&as_written));
    if at.looked(path).is_err() || !at.below_by_any_path(&dirs).is_empty() || in_covered_hub_keys(&at, &dirs) {
        return true;
    }
    for seen in [Some(as_written.as_path()), real.as_deref()].into_iter().flatten().chain(at.all_names().filter(|name| name.iter().any(is_agent_dir))) {
        if roots.iter().any(|root| seen.strip_prefix(root).ok().and_then(|rest| rest.components().next()).is_some_and(|first| is_agent_dir(first.as_os_str()))) {
            return true;
        }
        // Inside an `agent_managed` folder beside a hub's record.
        if seen.ancestors().any(|dir| dir.file_name().is_some_and(is_agent_dir) && dir.parent().is_some_and(|hub| hub.join("record.db").is_file())) {
            return true;
        }
    }
    // The same file by another name (a hard link): one of the keys kept.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(asked) = std::fs::metadata(&expanded)
            && asked.is_file()
            && asked.nlink() > 1
        {
            let same = |file: &std::path::Path| at.beside(file).numbers().contains(&(asked.dev(), asked.ino()));
            if keys_where_covered(&at, &dirs).iter().any(|key| same(key)) {
                return true;
            }
            for dir in &dirs {
                let Ok(projects) = std::fs::read_dir(dir) else { continue };
                if projects.flatten().any(|project| KEY_FILES.iter().any(|key| same(&project.path().join(key)))) {
                    return true;
                }
            }
        }
    }
    // Elsewhere (Windows) by what the file really is: its volume and file
    // id (W1c), never left unchecked.
    #[cfg(not(unix))]
    {
        use pill_platform::sealed_root::FileIdentity;
        if std::fs::metadata(&expanded).is_ok_and(|asked| asked.is_file())
            && let Ok(asked) = FileIdentity::of_path(&expanded)
        {
            let same = |file: &std::path::Path| FileIdentity::of_path(file).is_ok_and(|kept| kept == asked);
            for dir in &dirs {
                let Ok(projects) = std::fs::read_dir(dir) else { continue };
                for project in projects.flatten() {
                    if KEY_FILES.iter().any(|key| same(&project.path().join(key))) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// A path with its `.` and `..` taken back as written, no link followed.
fn lexical(path: &std::path::Path) -> std::path::PathBuf {
    let mut out = std::path::PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `path` (absolute, or under `~`) where its links lead, when that lies in
/// one of the folders a reveal is held to, or in the one this node gave its
/// caller, and is not one never read.
fn held_reveal(data: &std::path::Path, held: &pill_proto::wire::RevealHeld, path: &str) -> Result<String, String> {
    let own = own_folder(data, held.thread.as_str());
    let places = pill_files::Places::in_state(&held.within, own.as_deref(), Some(&data.join("threads")))?;
    let resolved = pill_files::reveal::resolve(path)?;
    if !std::fs::canonicalize(&resolved).is_ok_and(|resolved| places.holds(&resolved)) {
        return Err(format!("{path} is not inside a place this request may read"));
    }
    Ok(resolved.to_string_lossy().into_owned())
}

/// The answer to a reveal: the path shown, or why not.
fn revealed(id: String, shown: Result<String, String>) -> pill_proto::wire::FileRevealed {
    match shown {
        Ok(path) => pill_proto::wire::FileRevealed { id, path: Some(path), error: None },
        Err(why) => pill_proto::wire::FileRevealed { id, path: None, error: Some(why) },
    }
}

/// A read for a thread (a file its reply names): the folder it works in is
/// within, the one this node gave it of its own is too (it lies inside the
/// node's state, which is otherwise never read: [`pill_files::Places::with_own`]),
/// and a path that is not absolute (nor under the home folder) is in the
/// folder it works in. A path inside the thread's own folder for the
/// archives packed for its sandboxes (`<data>/sandbox-packs/<thread>`,
/// [`packs_folder`]) is read there alone, as the hub pulls an archive:
/// never another thread's.
/// An absolute path into that folder (each piece of a sandbox's pull) is
/// found there first, with no look at the store nor at the thread's other
/// folders: a pull never waits on the store's lock.
/// Blocking: the store and the disk are looked at.
fn for_thread(data: &std::path::Path, missing: &MissingFolders, store: &crate::store::Store, mut order: pill_proto::wire::ReadFile) -> (pill_proto::wire::ReadFile, Option<std::path::PathBuf>) {
    let Some(thread) = order.thread.clone() else { return (order, None) };
    let rooted = is_rooted_path(&order.path);
    if rooted {
        let path = in_folder(&order.path, "");
        // Links followed: a path that leads out of the thread's folder for
        // archives (or into another thread's) is not in it, and goes the
        // usual way below.
        if let Some(packs) = packs_folder(data, thread.as_str())
            && std::fs::canonicalize(&path).is_ok_and(|resolved| resolved.starts_with(&packs))
        {
            order.path = path;
            return (order, Some(packs));
        }
    }
    let own = own_folder(data, thread.as_str());
    // An agent's under fine-grained folder access (held to `within`, the
    // threads it sees named): the hub said every folder it is allowed, by
    // who gave it, so the folder this record says it works in, which it may
    // have named itself, is none of them.
    if order.allowed_threads.is_some() {
        let own_name = data.join("threads").join(thread.as_str()).to_string_lossy().into_owned();
        order.path = in_folder(&order.path, &own_name);
        return (order, own);
    }
    // Never a whole machine, home or system folder, nor one that holds secrets, as no task's path may be; but
    // its own folder in Pill's state (`~/.pill/node/threads/<thread>`), read only inside the one this node gave it.
    let works_in = thread_folder_fast(missing, store, &thread).and_then(|folder| pill_proto::task_paths_ok_for(&[folder], Some(thread.as_str())).ok()?.pop());
    if let Some(folder) = &works_in
        && !order.within.contains(folder)
    {
        order.within.push(folder.clone());
    }
    let own_name = data.join("threads").join(thread.as_str()).to_string_lossy().into_owned();
    order.path = in_folder(&order.path, works_in.as_deref().unwrap_or(&own_name));
    // An archive packed for one of its sandboxes: read in its own folder
    // for them, which lies in the node's state beside `threads`, and only
    // there. A rooted path was looked at for it above, as it is still.
    if !rooted
        && let Some(packs) = packs_folder(data, thread.as_str())
        && std::fs::canonicalize(&order.path).is_ok_and(|path| path.starts_with(&packs))
    {
        return (order, Some(packs));
    }
    (order, own)
}

/// The folder a thread was given for the archives packed for its sandboxes
/// (`<data>/sandbox-packs/<thread>`, [`crate::jobs::state_env`]), resolved,
/// when it is there and is one folder straight inside the node's
/// `sandbox-packs` by its own name: never a link to another thread's, nor
/// one that leads out of it.
fn packs_folder(data: &std::path::Path, thread: &str) -> Option<std::path::PathBuf> {
    if thread.is_empty() || thread.contains(['/', '\\']) || thread == "." || thread == ".." {
        return None;
    }
    let packs = std::fs::canonicalize(data.join(pill_proto::sandbox_jobs::SANDBOX_PACKS_DIR)).ok()?;
    let own = std::fs::canonicalize(packs.join(thread)).ok()?;
    (own.parent() == Some(packs.as_path()) && own.file_name() == Some(std::ffi::OsStr::new(thread)) && own.is_dir()).then_some(own)
}

/// A listing for a thread, held to its `within`: its path, its places and
/// the folder this node gave it, all as a read of the same path has them
/// ([`for_thread`]). One that names no thread is as it was.
fn list_for_thread(data: &std::path::Path, missing: &MissingFolders, store: &crate::store::Store, mut order: pill_proto::wire::ListFolder) -> (pill_proto::wire::ListFolder, Option<std::path::PathBuf>) {
    let read = pill_proto::wire::ReadFile { path: order.path.clone(), within: order.within.clone(), thread: order.thread.clone(), allowed_threads: order.allowed_threads.clone(), ..Default::default() };
    let (read, own) = for_thread(data, missing, store, read);
    (order.path, order.within) = (read.path, read.within);
    (order, own)
}

/// A member's own read of a file a thread names: a path that is not
/// absolute (nor under the home folder) is in the folder the thread works
/// in, as the record names it, whatever folder that is; else in the one
/// this node gave it of its own. Nothing is added to `within`: the read is
/// not held to it ([`pill_files::read_unrestricted`]).
fn member_for_thread(data: &std::path::Path, missing: &MissingFolders, store: &crate::store::Store, mut order: pill_proto::wire::ReadFile) -> pill_proto::wire::ReadFile {
    let Some(thread) = order.thread.clone() else { return order };
    order.path = member_path(data, missing, store, &thread, &order.path);
    order
}

/// A path a thread names, for a member's read or reveal of it: as it is
/// when absolute or under the home folder (`~`), with no look at the store;
/// else in the folder the thread works in ([`in_threads_folder`]).
fn member_path(data: &std::path::Path, missing: &MissingFolders, store: &crate::store::Store, thread: &pill_proto::ThreadId, path: &str) -> String {
    if is_rooted_path(path) {
        return in_folder(path, "");
    }
    in_threads_folder(data, thread.as_str(), works_in(missing, store, thread).as_deref(), path)
}

/// The folder `thread` works in, as this node's record names it, when it
/// names one ([`thread_folder_fast`]).
fn works_in(missing: &MissingFolders, store: &crate::store::Store, thread: &pill_proto::ThreadId) -> Option<String> {
    thread_folder_fast(missing, store, thread).filter(|folder| !folder.trim().is_empty())
}

/// `path` as it is when absolute or under the home folder (`~`), else in
/// the folder `thread` works in (`works_in`), else in the one this node
/// gave it of its own (`<data>/threads/<thread>`).
fn in_threads_folder(data: &std::path::Path, thread: &str, works_in: Option<&str>, path: &str) -> String {
    let own_name = data.join("threads").join(thread).to_string_lossy().into_owned();
    in_folder(path, works_in.unwrap_or(&own_name))
}

/// The folder a thread was given of its own, resolved, when it is there and
/// is one folder straight inside the node's `threads`.
fn own_folder(data: &std::path::Path, thread: &str) -> Option<std::path::PathBuf> {
    let threads = std::fs::canonicalize(data.join("threads")).ok()?;
    let own = std::fs::canonicalize(threads.join(thread)).ok()?;
    // By its own name: never a link to another thread's folder.
    (own.parent() == Some(threads.as_path()) && own.file_name() == Some(std::ffi::OsStr::new(thread)) && own.is_dir()).then_some(own)
}

/// Whether `path` is absolute or under the home folder (`~`), as
/// [`in_folder`] takes it: then no folder is wanted to place it.
fn is_rooted_path(path: &str) -> bool {
    starts_rooted(strip_file_scheme(path))
}

/// `path` trimmed, with one `file://` taken off its start.
fn strip_file_scheme(path: &str) -> &str {
    let path = path.trim();
    path.strip_prefix("file://").unwrap_or(path)
}

/// Whether `path`, as it is (never trimmed, no scheme taken off), starts at
/// a root: `/`, `~`, `\\` or a drive (`C:`).
fn starts_rooted(path: &str) -> bool {
    path.starts_with('/') || path.starts_with('~') || path.starts_with('\\') || path.as_bytes().get(1) == Some(&b':')
}

/// `path` as it is when absolute or under the home folder (`~`), else in `folder`.
fn in_folder(path: &str, folder: &str) -> String {
    let path = strip_file_scheme(path);
    if starts_rooted(path) {
        return path.to_owned();
    }
    let rest = path.strip_prefix("./").unwrap_or(path);
    std::path::Path::new(folder).join(rest).to_string_lossy().into_owned()
}

/// Run one search, and send what it finds as it finds it.
fn search(node: &Arc<Node>, order: pill_proto::wire::SearchFiles, stop: Arc<AtomicBool>) {
    let id = order.id.clone();
    let (found, matches) = std::sync::mpsc::channel();
    // An agent's search (`unrestricted`, naming the threads it may see) is
    // held to the walls its reads are ([`agent_walls`]); a member's own sees
    // all the machine's user may. Neither ever reads the host proof.
    let data = node.shared.config.data.clone();
    let key_file = node.shared.config.key_file.clone();
    let searching = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let walls = agent_walls(&data, key_file.as_deref(), order.allowed_threads.as_deref());
            let own = order.thread.as_ref().and_then(|thread| own_folder(&data, thread.as_str()));
            let threads = data.join("threads");
            let never = match NeverSearched::of(&data, &order.folder) {
                Ok(never) => never,
                Err(why) => return SearchEnd { via: "walk".into(), error: Some(why), ..SearchEnd::default() },
            };
            let passed = |path: &std::path::Path, meta: &std::fs::Metadata| never.holds(path, meta);
            pill_files::search_in_walled(&order, own.as_deref(), Some(&threads), walls.as_ref(), &passed, &stop, found)
        })
    };
    let mut batch = Vec::new();
    let mut since = Instant::now();
    loop {
        match matches.recv_timeout(GATHER) {
            Ok(one) => batch.push(one),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !batch.is_empty() && (batch.len() >= BATCH || since.elapsed() >= GATHER) {
            node.link.send(NodeFrame::SearchFound(SearchFound { id: id.clone(), matches: std::mem::take(&mut batch), end: None }));
            since = Instant::now();
        }
    }
    let end = searching.join().unwrap_or_else(|_| SearchEnd { via: "walk".into(), error: Some("the search stopped".into()), ..SearchEnd::default() });
    let mut going = searches().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if going.get(&id).is_some_and(|now| Arc::ptr_eq(now, &stop)) {
        going.remove(&id);
    }
    drop(going);
    tracing::info!(search = %id, via = %end.via, files = end.files, matches = end.matches, ms = end.ms, stopped = end.stopped, "a search of files ended");
    node.link.send(NodeFrame::SearchFound(SearchFound { id, matches: batch, end: Some(end) }));
}

#[cfg(test)]
mod tests {
    use super::{
        FILE_IO_INTERACTIVE_BURST, FileIoPool, FileIoTier, MISSING_FOLDER_TTL, MissingFolders, agent_walls, for_thread, in_folder, in_threads_folder, is_rooted_path, member_for_thread, member_path, own_folder,
        packs_folder, pill_roots_in, revealed, thread_folder_fast,
    };
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// W1c P2-4: Files holds to the sealed-folder ceiling. Open where the
    /// walker is (macOS, Linux): nothing refused; on Windows every read,
    /// listing and search is refused until the ceiling lifts.
    #[test]
    fn files_hold_to_the_sealed_folder_ceiling() {
        use super::{sealed_ceiling, sealed_refusal, HubFrame, ListVolumes};
        let read = HubFrame::ReadFile(pill_proto::wire::ReadFile { id: "r".into(), path: "/x".into(), ..Default::default() });
        let volumes = HubFrame::ListVolumes(ListVolumes { id: "v".into(), ..Default::default() });
        assert!(sealed_refusal(&volumes).is_none(), "only what reads through the walker");
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        {
            assert!(sealed_ceiling().is_ok());
            assert!(sealed_refusal(&read).is_none());
        }
    }

    fn row(thread: &pill_proto::ThreadId, folder: String) -> crate::store::ThreadRow {
        crate::store::ThreadRow {
            thread: thread.clone(),
            chat: format!("chat-{}", thread.as_str()),
            title: "t".into(),
            harness: "mock".into(),
            model: None,
            folder,
            parent: None,
            token: None,
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: pill_proto::wire::AskBefore::default(),
            effort: None,
            run_auth: None,
        }
    }

    /// Runs `f` while another thread holds the store's lock, and says what
    /// it gave: it must give it without waiting for the lock.
    fn while_the_store_is_held<T: Send + 'static>(store: &Arc<crate::store::Store>, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let store = store.clone();
            std::thread::spawn(move || {
                let _db = store.hold_db_for_test();
                held_tx.send(()).unwrap();
                let _ = go_rx.recv();
            })
        };
        held_rx.recv().unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done_tx.send(f());
        });
        let done = done_rx.recv_timeout(Duration::from_secs(2));
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        done.expect("it waited on the store's lock")
    }

    /// A thread's read finds the folder it works in from memory while the
    /// store's file is held by someone else: it never waits for it.
    #[test]
    fn a_threads_read_finds_its_folder_while_the_store_is_busy() {
        let dir = std::env::temp_dir().join(format!("pill-files-busy-{}", uuid::Uuid::new_v4()));
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(dir.join("node/threads")).unwrap();
        let store = std::sync::Arc::new(crate::store::Store::open(&dir.join("node/node.sqlite3")).unwrap());
        let thread: pill_proto::ThreadId = pill_proto::IdGen::new().id(1_700_000_000_000);
        std::fs::create_dir_all(dir.join("node/threads").join(thread.as_str())).unwrap();
        let folder = work.to_string_lossy().into_owned();
        store
            .add_thread(&crate::store::ThreadRow {
                thread: thread.clone(),
                chat: "chat".into(),
                title: "t".into(),
                harness: "mock".into(),
                model: None,
                folder: folder.clone(),
                parent: None,
                token: None,
                merge: "{}".into(),
                quiet_after_ms: None,
                created_at: 1,
                ask_before: pill_proto::wire::AskBefore::default(),
                effort: None,
                run_auth: None,
            })
            .unwrap();
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let store = store.clone();
            std::thread::spawn(move || {
                let _db = store.hold_db_for_test();
                held_tx.send(()).unwrap();
                let _ = go_rx.recv();
            })
        };
        held_rx.recv().unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        {
            let (store, data, thread) = (store.clone(), dir.join("node"), thread.clone());
            std::thread::spawn(move || {
                let order = pill_proto::wire::ReadFile { id: "r".into(), path: "a.txt".into(), within: Vec::new(), offset: 0, length: None, thread: Some(thread.clone()), unrestricted: false, allowed_threads: None, ..pill_proto::wire::ReadFile::default() };
                let missing = MissingFolders::default();
                let (agent, own) = for_thread(&data, &missing, &store, order.clone());
                let member = member_for_thread(&data, &missing, &store, pill_proto::wire::ReadFile { unrestricted: true, ..order });
                let _ = done_tx.send((agent, own, member));
            });
        }
        let (agent, own, member) = done_rx.recv_timeout(std::time::Duration::from_secs(2)).expect("a thread's read waited on the store");
        // Held to the folder it works in, as a task's path may name it.
        match pill_proto::task_paths_ok_for(std::slice::from_ref(&folder), Some(thread.as_str())).ok().and_then(|mut ok| ok.pop()) {
            Some(within) => {
                assert!(agent.within.contains(&within), "{:?}", agent.within);
                assert_eq!(std::path::Path::new(&agent.path), std::path::Path::new(&within).join("a.txt"));
            }
            None => assert_eq!(std::path::Path::new(&agent.path), dir.join("node/threads").join(thread.as_str()).join("a.txt")),
        }
        assert_eq!(own, std::fs::canonicalize(dir.join("node/threads").join(thread.as_str())).ok());
        assert_eq!(std::path::Path::new(&member.path), work.join("a.txt"));
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A reveal a thread names by a path not absolute is shown in the
    /// folder the thread works in, else in its own one under the node's
    /// data (`<data>/threads/<thread>`); an absolute path or one under `~`
    /// is shown as named.
    #[test]
    fn a_reveal_of_a_threads_path_is_in_its_folder() {
        let data = std::path::Path::new("/var/pill/node");
        let own = data.join("threads").join("thr_a").join("out/lamp.svg");
        assert_eq!(in_threads_folder(data, "thr_a", None, "out/lamp.svg"), own.to_string_lossy());
        assert_eq!(in_threads_folder(data, "thr_a", None, "./out/lamp.svg"), own.to_string_lossy());
        assert_eq!(in_threads_folder(data, "thr_a", Some("/w/t"), "lamp.svg"), std::path::Path::new("/w/t").join("lamp.svg").to_string_lossy());
        assert_eq!(in_threads_folder(data, "thr_a", None, "/home/a/lamp.svg"), "/home/a/lamp.svg");
        assert_eq!(in_threads_folder(data, "thr_a", None, "~/lamp.svg"), "~/lamp.svg");
    }

    /// A reveal held to folders is of what truly lies in one of them, or in
    /// the caller's own: a link in them that leads out is refused, as is one
    /// into a folder of keys, before anything is shown.
    #[cfg(unix)]
    #[test]
    fn a_held_reveal_follows_no_link_out_of_its_folders() {
        const SELF: &str = "thr_01JD0000000000000000000001";
        const OTHER: &str = "thr_01JD0000000000000000000002";
        let dir = std::env::temp_dir().join(format!("pill-held-reveal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (data, film, private) = (dir.join("node"), dir.join("film"), dir.join("private"));
        for folder in [film.clone(), private.join(".ssh"), data.join("threads").join(SELF), data.join("threads").join(OTHER)] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let files = [film.join("a.md"), private.join("plan.md"), private.join(".ssh").join("id"), data.join("threads").join(SELF).join("mine.md"), data.join("threads").join(OTHER).join("theirs.md")];
        for file in &files {
            std::fs::write(file, "x").unwrap();
        }
        std::os::unix::fs::symlink(private.join("plan.md"), film.join("leak.md")).unwrap();
        std::os::unix::fs::symlink(&private, film.join("out")).unwrap();
        std::os::unix::fs::symlink(film.join("a.md"), film.join("inside.md")).unwrap();
        let held = |within: &[&std::path::Path]| pill_proto::wire::RevealHeld { within: within.iter().map(|p| p.to_string_lossy().into_owned()).collect(), thread: pill_proto::ThreadId::parse(SELF).unwrap() };
        let shown = |held: &pill_proto::wire::RevealHeld, path: &std::path::Path| super::held_reveal(&data, held, &path.to_string_lossy());
        let agent = held(&[&film]);
        let real = std::fs::canonicalize(&files[0]).unwrap().to_string_lossy().into_owned();
        assert_eq!((shown(&agent, &files[0]), shown(&agent, &film.join("inside.md"))), (Ok(real.clone()), Ok(real)));
        assert!(shown(&agent, &files[3]).is_ok(), "its own folder");
        for outside in [film.join("leak.md"), film.join("out").join("plan.md"), film.join("out"), files[1].clone(), files[4].clone(), film.join("out").join(".ssh").join("id")] {
            assert!(shown(&agent, &outside).unwrap_err().contains("is not inside a place this request may read"), "{}", outside.display());
        }
        assert!(shown(&held(&[&private]), &files[2]).is_err(), "keys in an allowed folder");
        assert!(shown(&held(&[]), &files[3]).is_ok() && shown(&held(&[]), &files[0]).is_err(), "none named: its own alone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A reveal is answered under its id with the path shown, or why not;
    /// a path that is not there is refused before any program is asked.
    #[test]
    fn a_reveal_is_answered_under_its_id() {
        let shown = revealed("files-1".into(), Ok("/home/ana/a.txt".into()));
        assert_eq!((shown.id.as_str(), shown.path.as_deref(), shown.error), ("files-1", Some("/home/ana/a.txt"), None));
        let refused = revealed("files-2".into(), Err("that path does not exist".into()));
        assert_eq!((refused.id.as_str(), refused.path, refused.error.as_deref()), ("files-2", None, Some("that path does not exist")));
        let missing = std::env::temp_dir().join(format!("pill-reveal-none-{}", std::process::id())).join("gone.txt");
        let answer = revealed("files-3".into(), pill_files::reveal::reveal_path(&missing.to_string_lossy()));
        assert!(answer.path.is_none() && answer.error.is_some(), "{answer:?}");
    }

    #[test]
    fn a_threads_own_folder_is_one_straight_inside_threads() {
        let dir = std::env::temp_dir().join(format!("pill-own-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("threads/thr_a")).unwrap();
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        assert_eq!(own_folder(&dir, "thr_a"), std::fs::canonicalize(dir.join("threads/thr_a")).ok());
        assert_eq!(own_folder(&dir, "thr_none"), None);
        assert_eq!(own_folder(&dir, "../keys"), None);
        assert_eq!(own_folder(&dir, ".."), None);
        // A thread's folder that is a link to another thread's is none.
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(dir.join("threads/thr_b"));
            std::os::unix::fs::symlink(dir.join("threads/thr_a"), dir.join("threads/thr_b")).unwrap();
            assert_eq!(own_folder(&dir, "thr_b"), None);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An archive packed for a thread's sandbox, in its own folder for them
    /// in the node's state (`<data>/sandbox-packs/<thread>`), is read for
    /// that thread, as the hub pulls it; never for another thread, by its
    /// path or through a folder of its own that is a link to the first's;
    /// and nothing else of the node's state is read by a path through it.
    #[test]
    fn a_threads_pack_archive_is_read_by_that_thread_alone() {
        let dir = std::env::temp_dir().join(format!("pill-files-packs-{}", uuid::Uuid::new_v4()));
        let data = dir.join("node");
        std::fs::create_dir_all(data.join("threads")).unwrap();
        let store = crate::store::Store::open(&data.join("node.sqlite3")).unwrap();
        let mut ids = pill_proto::IdGen::new();
        let (a, b): (pill_proto::ThreadId, pill_proto::ThreadId) = (ids.id(1_700_000_000_000), ids.id(1_700_000_000_001));
        for (thread, work) in [(&a, "work-a"), (&b, "work-b")] {
            std::fs::create_dir_all(dir.join(work)).unwrap();
            std::fs::create_dir_all(data.join("threads").join(thread.as_str())).unwrap();
            store
                .add_thread(&crate::store::ThreadRow {
                    thread: thread.clone(),
                    chat: format!("chat-{work}"),
                    title: "t".into(),
                    harness: "mock".into(),
                    model: None,
                    folder: dir.join(work).to_string_lossy().into_owned(),
                    parent: None,
                    token: None,
                    merge: "{}".into(),
                    quiet_after_ms: None,
                    created_at: 1,
                    ask_before: pill_proto::wire::AskBefore::default(),
                    effort: None,
                    run_auth: None,
                })
                .unwrap();
        }
        let packs = data.join(pill_proto::sandbox_jobs::SANDBOX_PACKS_DIR);
        std::fs::create_dir_all(packs.join(a.as_str())).unwrap();
        let archive = packs.join(a.as_str()).join("sandbox-job_X.tgz");
        std::fs::write(&archive, b"an archive").unwrap();
        let threads = data.join("threads");
        let read = |thread: &pill_proto::ThreadId, path: &std::path::Path| {
            let order = pill_proto::wire::ReadFile { id: "pull-1".into(), path: path.to_string_lossy().into_owned(), within: Vec::new(), offset: 0, length: None, thread: Some(thread.clone()), unrestricted: false, allowed_threads: None, ..pill_proto::wire::ReadFile::default() };
            let (order, own) = for_thread(&data, &MissingFolders::default(), &store, order);
            pill_files::read_in(&order, own.as_deref(), Some(&threads))
        };
        let piece = read(&a, &archive);
        assert_eq!((piece.error.as_deref(), piece.size), (None, 10), "{piece:?}");
        assert!(read(&b, &archive).error.is_some(), "another thread never reads it");
        // Nothing else of the node's state, by a path through it.
        assert!(read(&a, &packs.join(a.as_str()).join("../../node.sqlite3")).error.is_some());
        assert_eq!(packs_folder(&data, a.as_str()), std::fs::canonicalize(packs.join(a.as_str())).ok());
        assert_eq!(packs_folder(&data, b.as_str()), None, "none until a pack makes it");
        assert_eq!(packs_folder(&data, ".."), None);
        assert_eq!(packs_folder(&data, "../threads"), None);
        // A thread's folder for archives that is a link to another's is none.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(packs.join(a.as_str()), packs.join(b.as_str())).unwrap();
            assert_eq!(packs_folder(&data, b.as_str()), None);
            assert!(read(&b, &packs.join(b.as_str()).join("sandbox-job_X.tgz")).error.is_some(), "never read through a link to another thread's");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A piece of a sandbox's pull, named by its absolute path in the
    /// thread's folder for archives, is read for a thread this node has no
    /// record of (a cloud sandbox's) while the store's lock is held: it
    /// never waits on the store. A path through that folder that leads out
    /// of it (`..`, a link) is still never read there.
    #[test]
    fn a_pulls_piece_is_found_without_the_store_and_never_out_of_its_folder() {
        let dir = std::env::temp_dir().join(format!("pill-files-pull-fast-{}", uuid::Uuid::new_v4()));
        let data = dir.join("node");
        std::fs::create_dir_all(data.join("threads")).unwrap();
        let store = Arc::new(crate::store::Store::open(&data.join("node.sqlite3")).unwrap());
        let thread: pill_proto::ThreadId = pill_proto::IdGen::new().id(1_700_000_000_000);
        let packs = data.join(pill_proto::sandbox_jobs::SANDBOX_PACKS_DIR);
        std::fs::create_dir_all(packs.join(thread.as_str())).unwrap();
        let archive = packs.join(thread.as_str()).join("sandbox-job_X.tgz");
        std::fs::write(&archive, b"an archive").unwrap();
        let order = |path: String| pill_proto::wire::ReadFile { id: "sandbox-pull-job_X-0".into(), path, within: Vec::new(), offset: 0, length: None, thread: Some(thread.clone()), unrestricted: false, allowed_threads: None, ..pill_proto::wire::ReadFile::default() };
        let (got, own) = {
            let (data, store, order) = (data.clone(), store.clone(), order(format!("file://{}", archive.to_string_lossy())));
            while_the_store_is_held(&store.clone(), move || for_thread(&data, &MissingFolders::default(), &store, order))
        };
        assert_eq!(own, std::fs::canonicalize(packs.join(thread.as_str())).ok());
        assert_eq!(std::path::Path::new(&got.path), archive, "named as it is, its scheme taken off");
        let piece = pill_files::read_in(&got, own.as_deref(), Some(&data.join("threads")));
        assert_eq!((piece.error.as_deref(), piece.size), (None, 10), "{piece:?}");
        // Out of the folder, by `..` or a link: never read there.
        let missing = MissingFolders::default();
        let read = |path: &std::path::Path| {
            let (order, own) = for_thread(&data, &missing, &store, order(path.to_string_lossy().into_owned()));
            pill_files::read_in(&order, own.as_deref(), Some(&data.join("threads")))
        };
        assert!(read(&packs.join(thread.as_str()).join("../../node.sqlite3")).error.is_some());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&data, packs.join(thread.as_str()).join("out")).unwrap();
            assert!(read(&packs.join(thread.as_str()).join("out/node.sqlite3")).error.is_some(), "never through a link out of it");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A member's read or reveal of an absolute path (or one under `~`) a
    /// thread names is placed with no look at the store, so it never waits
    /// on the store's lock; a path that is not absolute is still placed in
    /// the folder the thread works in.
    #[test]
    fn a_members_rooted_path_never_waits_on_the_store() {
        let dir = std::env::temp_dir().join(format!("pill-files-member-rooted-{}", uuid::Uuid::new_v4()));
        let data = dir.join("node");
        std::fs::create_dir_all(data.join("threads")).unwrap();
        let store = Arc::new(crate::store::Store::open(&data.join("node.sqlite3")).unwrap());
        let thread: pill_proto::ThreadId = pill_proto::IdGen::new().id(1_700_000_000_000);
        let got = {
            let (data, store, thread) = (data.clone(), store.clone(), thread.clone());
            while_the_store_is_held(&store.clone(), move || {
                let missing = MissingFolders::default();
                let order = pill_proto::wire::ReadFile { id: "files-1".into(), path: " file:///home/a/lamp.svg ".into(), within: Vec::new(), offset: 0, length: None, thread: Some(thread.clone()), unrestricted: true, allowed_threads: None, ..pill_proto::wire::ReadFile::default() };
                let read = member_for_thread(&data, &missing, &store, order);
                let reveal = member_path(&data, &missing, &store, &thread, "~/lamp.svg");
                let windows = member_path(&data, &missing, &store, &thread, "C:\\w\\lamp.svg");
                (read.path, reveal, windows)
            })
        };
        assert_eq!(got, ("/home/a/lamp.svg".to_owned(), "~/lamp.svg".to_owned(), "C:\\w\\lamp.svg".to_owned()));
        // Not absolute: in the folder the thread works in.
        store.add_thread(&row(&thread, "/w/t".into())).unwrap();
        let placed = member_path(&data, &MissingFolders::default(), &store, &thread, "out/lamp.svg");
        assert_eq!(std::path::Path::new(&placed), std::path::Path::new("/w/t/out/lamp.svg"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread this node has no record of is looked up in the store once,
    /// then taken as having none for a few seconds without the store's lock;
    /// a thread added meanwhile is seen at once all the same.
    #[test]
    fn a_thread_with_no_record_is_remembered_briefly_and_one_added_is_seen_at_once() {
        let dir = std::env::temp_dir().join(format!("pill-files-missing-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(crate::store::Store::open(&dir.join("node.sqlite3")).unwrap());
        let thread: pill_proto::ThreadId = pill_proto::IdGen::new().id(1_700_000_000_000);
        let missing = Arc::new(MissingFolders::default());
        assert_eq!(thread_folder_fast(&missing, &store, &thread), None);
        assert_eq!(missing.len(), 1, "noted as having none");
        let again = {
            let (missing, store, thread) = (missing.clone(), store.clone(), thread.clone());
            while_the_store_is_held(&store.clone(), move || thread_folder_fast(&missing, &store, &thread))
        };
        assert_eq!(again, None, "from memory, never waiting on the store");
        // Added since: seen at once, the note of none passed over.
        store.add_thread(&row(&thread, "/w/new".into())).unwrap();
        assert!(missing.is_missing(&thread, Instant::now()));
        assert_eq!(thread_folder_fast(&missing, &store, &thread).as_deref(), Some("/w/new"));
        // A note of none goes out of date.
        let other: pill_proto::ThreadId = pill_proto::IdGen::new().id(1_700_000_000_001);
        let t0 = Instant::now();
        missing.note(&other, t0);
        assert!(missing.is_missing(&other, t0 + MISSING_FOLDER_TTL - Duration::from_millis(1)));
        assert!(!missing.is_missing(&other, t0 + MISSING_FOLDER_TTL));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The notes of threads with no record stay bounded.
    #[test]
    fn the_notes_of_threads_with_no_record_are_bounded() {
        let missing = MissingFolders::default();
        let mut ids = pill_proto::IdGen::new();
        let t0 = Instant::now();
        for n in 0..(super::MISSING_FOLDERS_MAX as i64 + 10) {
            let thread: pill_proto::ThreadId = ids.id(1_700_000_000_000 + n);
            missing.note(&thread, t0);
        }
        assert!(missing.len() <= super::MISSING_FOLDERS_MAX, "{}", missing.len());
    }

    /// Reads someone waits on go ahead of a sandbox's pull, but after
    /// FILE_IO_INTERACTIVE_BURST of them a piece of the pull goes.
    #[test]
    fn file_io_puts_interactive_reads_first_and_never_starves_a_pull() {
        let pool = FileIoPool::start(1, 1);
        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        // The one thread is held while the queues fill.
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        pool.run(
            FileIoTier::Interactive,
            move || {
                started_tx.send(()).unwrap();
                gate_rx.recv().unwrap();
            },
            |_| {},
        );
        started_rx.recv().unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let put = |tier: FileIoTier, name: String| {
            let (order, done_tx) = (order.clone(), done_tx.clone());
            pool.run(tier, move || order.lock().unwrap().push(name), move |_| done_tx.send(()).unwrap());
        };
        for n in 0..6 {
            put(FileIoTier::Pull, format!("p{n}"));
        }
        for n in 0..10 {
            put(FileIoTier::Interactive, format!("i{n}"));
        }
        gate_tx.send(()).unwrap();
        for _ in 0..16 {
            done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        assert_eq!(FILE_IO_INTERACTIVE_BURST, 4);
        let expected = ["i0", "i1", "i2", "i3", "p0", "i4", "i5", "i6", "i7", "p1", "i8", "i9", "p2", "p3", "p4", "p5"];
        assert_eq!(*order.lock().unwrap(), expected);
        pool.close();
    }

    /// A read that panics is answered with why, and the pool's thread goes
    /// on to the next.
    #[test]
    fn file_io_answers_a_panic_and_keeps_its_thread() {
        let pool = FileIoPool::start(1, 1);
        let (tx, rx) = std::sync::mpsc::channel();
        let first = tx.clone();
        pool.run(FileIoTier::Interactive, || -> u32 { panic!("a read went wrong") }, move |made| first.send(made).unwrap());
        pool.run(FileIoTier::Pull, || 7u32, move |made| tx.send(made).unwrap());
        let panicked = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(panicked.as_ref().is_err_and(|why| why.contains("a read went wrong")), "{panicked:?}");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Ok(7));
        pool.close();
    }

    /// A read on the node's threads for files goes while every one of the
    /// runtime's blocking threads is held (a search's walk, a busy store).
    #[test]
    fn file_io_never_waits_on_the_runtimes_blocking_threads() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).max_blocking_threads(1).enable_all().build().unwrap();
        runtime.block_on(async {
            let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
            let held = tokio::task::spawn_blocking(move || {
                let _ = gate_rx.recv();
            });
            // The runtime's one blocking thread is taken: another waits.
            let waiting = tokio::task::spawn_blocking(|| ());
            let blocked = tokio::time::timeout(Duration::from_millis(200), waiting).await;
            assert!(blocked.is_err(), "the runtime's blocking threads are all held");
            let pool = FileIoPool::start(1, 2);
            let (tx, rx) = tokio::sync::oneshot::channel();
            pool.run(FileIoTier::Interactive, || "read", move |made| {
                let _ = tx.send(made);
            });
            let made = tokio::time::timeout(Duration::from_secs(2), rx).await.expect("the read waited on the runtime's blocking threads").unwrap();
            assert_eq!(made, Ok("read"));
            pool.close();
            gate_tx.send(()).unwrap();
            held.await.unwrap();
        });
    }

    /// Every thread of the pool busy (a read held up by a slow disk): a
    /// task that comes meanwhile starts a thread more, up to the bound, and
    /// is done at once rather than behind the one held.
    #[test]
    fn file_io_grows_while_every_thread_is_busy() {
        let pool = FileIoPool::start(1, 2);
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        {
            let barrier = barrier.clone();
            pool.run(
                FileIoTier::Interactive,
                move || {
                    started_tx.send(()).unwrap();
                    barrier.wait();
                },
                |_| {},
            );
        }
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let began = Instant::now();
        pool.run(FileIoTier::Pull, || "piece", move |made| done_tx.send(made).unwrap());
        let made = done_rx.recv_timeout(Duration::from_secs(1)).expect("the pull's piece waited behind the busy thread");
        assert_eq!(made, Ok("piece"));
        assert!(began.elapsed() < Duration::from_secs(1));
        assert!(pool.live() <= 2, "never past the bound: {}", pool.live());
        barrier.wait();
        pool.close();
    }

    /// A task that waited in the queue past its time (the hub no longer
    /// waits for it) is answered with an error and never done.
    #[test]
    fn file_io_lets_go_of_a_task_that_waited_past_its_time() {
        let pool = FileIoPool::start_with(1, 1, Duration::from_millis(20), Duration::from_secs(1));
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        {
            let barrier = barrier.clone();
            pool.run(
                FileIoTier::Interactive,
                move || {
                    started_tx.send(()).unwrap();
                    barrier.wait();
                },
                |_| {},
            );
        }
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        {
            let ran = ran.clone();
            pool.run(FileIoTier::Interactive, move || ran.store(true, std::sync::atomic::Ordering::SeqCst), move |made| done_tx.send(made).unwrap());
        }
        std::thread::sleep(Duration::from_millis(40));
        barrier.wait();
        let made = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(made.as_ref().is_err_and(|why| why.contains("timed out")), "{made:?}");
        assert!(!ran.load(std::sync::atomic::Ordering::SeqCst), "a task past its time is never done");
        pool.close();
    }

    /// A read is a pull's by its id alone.
    #[test]
    fn a_read_is_a_pulls_by_its_id() {
        assert_eq!(FileIoTier::of_read("sandbox-pull-job_X-3"), FileIoTier::Pull);
        assert_eq!(FileIoTier::of_read("files-abc"), FileIoTier::Interactive);
        assert_eq!(FileIoTier::of_read("pull-1"), FileIoTier::Interactive);
    }

    #[test]
    fn a_rooted_path_is_told_as_in_folder_takes_it() {
        for rooted in ["/a", " /a ", "file:///a", "~/a", "~", "\\\\host\\a", "C:\\a", "c:/a"] {
            assert!(is_rooted_path(rooted), "{rooted}");
            assert_eq!(in_folder(rooted, "/w/t"), in_folder(rooted, ""), "{rooted}");
        }
        for relative in ["a", "./a", "../a", "out/lamp.svg", ""] {
            assert!(!is_rooted_path(relative), "{relative}");
        }
        // Trimmed and one scheme taken off, once: what is left is placed in
        // the folder unless it then starts at a root itself.
        for once in ["file:// /etc/hosts", "file://file:///etc/hosts"] {
            assert!(!is_rooted_path(once), "{once}");
            let rest = once.strip_prefix("file://").unwrap();
            assert_eq!(in_folder(once, "/w/t"), std::path::Path::new("/w/t").join(rest).to_string_lossy(), "{once}");
        }
    }

    #[test]
    fn a_path_a_reply_names_is_read_in_the_threads_folder() {
        assert_eq!(in_folder("lamp.svg", "/w/t"), "/w/t/lamp.svg");
        assert_eq!(in_folder("./out/lamp.svg", "/w/t"), "/w/t/out/lamp.svg");
        assert_eq!(in_folder("/home/a/lamp.svg", "/w/t"), "/home/a/lamp.svg");
        assert_eq!(in_folder("file:///home/a/lamp.svg", "/w/t"), "/home/a/lamp.svg");
        assert_eq!(in_folder("~/lamp.svg", "/w/t"), "~/lamp.svg");
        // Climbing out stays a path in the folder: whether it is inside is the read's to say (`pill_files`).
        assert_eq!(in_folder("../x", "/w/t"), "/w/t/../x");
    }

    /// N1-A: an agent's unrestricted read (the hub names the threads it may
    /// see) is held to the walls of this node's state wherever it lies (a
    /// `PILL_NODE_DATA` of its own, reached through a link too): a sealed
    /// thread's folder, a link into it and the node's record read as if
    /// they were not there; the member's and the hub's own read (no threads
    /// named), and a read held to `within`, are not walled.
    #[test]
    fn an_agents_unrestricted_read_is_held_to_the_walls_of_the_nodes_state() {
        const OPEN: &str = "thr_01JD0000000000000000000001";
        const SEALED: &str = "thr_01JD0000000000000000000002";
        let root = std::env::temp_dir().join(format!("pill-node-walls-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("custom-node-data");
        for (path, body) in [(format!("threads/{OPEN}/a.txt"), "open"), (format!("threads/{SEALED}/s.txt"), "sealed"), ("node.sqlite3".to_owned(), "SQLite format 3"), ("node.sqlite3-wal".to_owned(), "wal")] {
            let path = data.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        let data = std::fs::canonicalize(&data).unwrap();
        assert!(agent_walls(&data, None, None).is_none(), "the member's or the hub's own read");
        assert!(agent_walls(&data, None, Some(&[])).is_some(), "an agent's, held to `within` or not");
        let read = |path: &std::path::Path, walls: Option<&pill_files::Walls>| {
            let order = pill_proto::wire::ReadFile { id: "files-1".into(), path: path.to_string_lossy().into_owned(), unrestricted: true, ..Default::default() };
            pill_files::read_unrestricted_walled(&order, walls)
        };
        let walls = agent_walls(&data, None, Some(&[OPEN.to_owned()])).unwrap();
        let sealed = data.join("threads").join(SEALED).join("s.txt");
        let gone = data.join("threads").join(SEALED).join("gone.txt");
        let said = read(&sealed, Some(&walls)).error.unwrap();
        assert_eq!(said, read(&gone, None).error.unwrap().replace("gone.txt", "s.txt"), "said as one not there");
        assert_eq!(read(&data.join("threads").join(OPEN).join("a.txt"), Some(&walls)).text.as_deref(), Some("open"));
        for record in ["node.sqlite3", "node.sqlite3-wal"] {
            assert!(read(&data.join(record), Some(&walls)).error.is_some(), "{record}");
            assert_eq!(read(&data.join(record), None).error, None, "{record}: the member's read");
        }
        #[cfg(unix)]
        {
            let evil = root.join("evil");
            std::os::unix::fs::symlink(&sealed, &evil).unwrap();
            assert!(read(&evil, Some(&walls)).error.is_some());
            let linked = root.join("linked-data");
            std::os::unix::fs::symlink(&data, &linked).unwrap();
            let through = agent_walls(&linked, None, Some(&[])).unwrap();
            assert!(read(&sealed, Some(&through)).error.is_some(), "a state named through a link is walled where it lies");
        }
        assert_eq!(read(&sealed, None).text.as_deref(), Some("sealed"), "the member reads it");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// L7-A Review 1 P1-1: a profile's temporary files (Agent Browser's
    /// Chrome keeps its cookies there) are outside the node's data, and walled
    /// for an agent as they were in it: read, listed, searched by name and by
    /// contents, and through a symbolic link, on every node; the member reads
    /// them.
    #[cfg(unix)]
    #[test]
    fn an_integrations_temporary_files_are_walled_for_an_agent() {
        use super::{pill_places, pill_roots};
        use std::sync::atomic::AtomicBool;

        let root = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-node-short-walls-{}", uuid::Uuid::new_v4()));
        let data = root.join("custom-node-data");
        std::fs::create_dir_all(data.join("threads")).unwrap();
        let tmp = crate::integrations::short_tmp_of(&data, "agent-browser");
        assert!(!tmp.starts_with(&data), "outside the node's data: {}", tmp.display());
        let chrome = tmp.join("agent-browser-chrome-1/Default");
        std::fs::create_dir_all(&chrome).unwrap();
        let cookies = chrome.join("Cookies");
        std::fs::write(&cookies, "session=needle-in-cookies").unwrap();
        let parent = tmp.parent().and_then(std::path::Path::parent).unwrap().to_path_buf();
        let base = parent.parent().unwrap().to_path_buf();
        let walls = agent_walls(&data, None, Some(&[])).unwrap();
        // Another node of this user's, whose own data is elsewhere.
        let other = agent_walls(&root.join("other-node-data"), None, Some(&[])).unwrap();
        let read = |path: &std::path::Path, walls: Option<&pill_files::Walls>| {
            let order = pill_proto::wire::ReadFile { id: "files-1".into(), path: path.to_string_lossy().into_owned(), unrestricted: true, ..Default::default() };
            pill_files::read_unrestricted_walled(&order, walls)
        };
        let list = |path: &std::path::Path, walls: Option<&pill_files::Walls>| {
            let order = pill_proto::wire::ListFolder { id: "files-2".into(), path: path.to_string_lossy().into_owned(), unrestricted: true, ..Default::default() };
            pill_files::list_unrestricted_walled(&order, walls)
        };
        let search = |folder: &std::path::Path, query: &str, what: pill_proto::wire::SearchWhat, walls: Option<&pill_files::Walls>| {
            let order = pill_proto::wire::SearchFiles { id: "s".into(), folder: folder.to_string_lossy().into_owned(), query: query.into(), what, unrestricted: true, ..Default::default() };
            let (found, matches) = std::sync::mpsc::channel();
            pill_files::search_in_walled(&order, None, None, walls, &|_, _| false, &AtomicBool::new(false), found);
            matches.into_iter().count()
        };
        use pill_proto::wire::SearchWhat;
        assert_eq!(read(&cookies, None).text.as_deref(), Some("session=needle-in-cookies"), "the member's read");
        assert!(search(&tmp, "needle-in-cookies", SearchWhat::Contents, None) > 0, "the member's search");
        for (which, walls) in [("its node", &walls), ("another node", &other)] {
            let walls = Some(walls);
            assert_eq!(read(&cookies, walls).text, None, "{which}: read");
            assert!(read(&cookies, walls).error.is_some(), "{which}: read");
            for folder in [&parent, tmp.parent().unwrap(), &tmp, &chrome] {
                let page = list(folder, walls);
                assert!(page.error.is_some() && page.entries.is_empty(), "{which}: {} listed", folder.display());
                assert_eq!(search(folder, "needle-in-cookies", SearchWhat::Contents, walls), 0, "{which}: {} searched", folder.display());
                assert_eq!(search(folder, "Cookies", SearchWhat::Names, walls), 0, "{which}: {} searched by name", folder.display());
            }
            let name = parent.file_name().unwrap().to_string_lossy().into_owned();
            assert!(!list(&base, walls).entries.iter().any(|entry| entry.name == name), "{which}: nor is it named in the folder it is in");
        }
        // Another name for it is no way round.
        let link = root.join("link");
        std::os::unix::fs::symlink(&tmp, &link).unwrap();
        assert!(read(&link.join("agent-browser-chrome-1/Default/Cookies"), Some(&walls)).error.is_some());
        // Nor is a name not used yet: whoever makes it first owns what is in it.
        assert!(crate::integrations::short_parents().len() > 1);
        for name in crate::integrations::short_parents() {
            assert!(pill_roots(&data).contains(&name) && pill_places(&data, None, &root).contains(&name), "{}", name.display());
        }
        crate::integrations::drop_short_tmp(&data, "agent-browser");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// L7-A Review 2 P2-1: a link another user of the machine puts at one of
    /// those names walls nothing it leads to: the folder is still a thread's,
    /// read, listed, saved in, and there for a probe. A name not made yet is
    /// still walled.
    #[cfg(unix)]
    #[test]
    fn a_link_planted_at_a_temporary_folders_name_walls_nothing_it_leads_to() {
        let root = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-node-planted-{}", uuid::Uuid::new_v4()));
        let (data, above) = (root.join("custom-node-data"), root.join("theirs"));
        let work = above.join("work");
        for dir in [data.join("threads"), work.clone()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let file = work.join("notes.txt");
        std::fs::write(&file, "notes").unwrap();
        let state = crate::file_write::FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let text = |path: &std::path::Path| path.to_string_lossy().into_owned();
        for target in [&work, &above, std::path::Path::new("/")] {
            crate::integrations::with_a_link_planted(target, |unmade| {
                let to = target.display();
                assert_eq!(crate::drive::folder_refused(&work, &data), None, "{to}: a thread's folder");
                let walls = agent_walls(&data, None, Some(&[])).unwrap();
                let read = pill_proto::wire::ReadFile { id: "files-1".into(), path: text(&file), unrestricted: true, ..Default::default() };
                assert_eq!(pill_files::read_unrestricted_walled(&read, Some(&walls)).text.as_deref(), Some("notes"), "{to}: read");
                let list = pill_proto::wire::ListFolder { id: "files-2".into(), path: text(&work), unrestricted: true, ..Default::default() };
                assert_eq!(pill_files::list_unrestricted_walled(&list, Some(&walls)).entries.len(), 1, "{to}: listed");
                let agent = pill_proto::wire::WriteAuthority::Agent { allowed_threads: Vec::new(), roots: None, thread: None };
                for (who, authority) in [("an agent", &agent), ("the member", &pill_proto::wire::WriteAuthority::Member)] {
                    assert!(state.target_for(authority, &text(&work.join("new.txt"))).is_ok(), "{to}: {who} saves there");
                    for name in unmade {
                        assert!(state.target_for(authority, &text(&name.join("new.txt"))).is_err(), "{to}: {who}: {}", name.display());
                    }
                }
                let roots = crate::drive::pill_data_roots(&data, &data);
                assert!(!unmade.is_empty() && unmade.iter().all(|name| roots.contains(name)), "{to}: {roots:?}");
                assert!(unmade.iter().all(|name| crate::drive::folder_refused(&name.join("work"), &data).is_some()), "{to}: never a thread's folder");
            });
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// R2: the desktop app's data in the home folder (by its name and its
    /// identifier, on a Mac and elsewhere) is walled for an agent on a node
    /// whose own data lies apart: read, listed one level deep, and by a hard
    /// link to the hub's record or key inside it; the member reads it all.
    #[test]
    fn the_desktop_apps_data_in_the_home_is_walled_for_an_agent() {
        let root = std::env::temp_dir().join(format!("pill-node-home-roots-{}", uuid::Uuid::new_v4()));
        let home = root.join("home");
        let data = root.join("custom-node-data");
        std::fs::create_dir_all(data.join("threads")).unwrap();
        std::fs::create_dir_all(root.join("elsewhere")).unwrap();
        let apps = ["Library/Application Support/pill", "Library/Application Support/dev.pill.app", ".local/share/pill", ".local/share/dev.pill.app"];
        let at = |base: &std::path::Path, rest: &str| rest.split('/').fold(base.to_path_buf(), |path, part| path.join(part));
        for app in apps {
            let hub = at(&home, app).join("hub");
            std::fs::create_dir_all(&hub).unwrap();
            for (name, body) in [("record.db", "SQLite format 3"), ("local.key", "a local key"), ("master.key", "a master key"), ("notes.txt", "hub notes")] {
                std::fs::write(hub.join(name), body).unwrap();
            }
        }
        std::fs::write(root.join("elsewhere").join("plain.txt"), "plain").unwrap();
        let (home, data) = (std::fs::canonicalize(&home).unwrap(), std::fs::canonicalize(&data).unwrap());
        let roots = pill_roots_in(&data, Some(&home));
        for app in apps {
            assert!(roots.contains(&at(&home, app)), "{app}: {roots:?}");
            assert!(roots.contains(&at(&home, app).join("hub")), "{app}/hub: {roots:?}");
        }
        assert!(!roots.iter().any(|root| *root == home.join(".pill")), "a folder not there is not named: {roots:?}");
        let walls = pill_files::Walls::of_roots(&data, &roots, &[]);
        let read = |path: &std::path::Path, walls: Option<&pill_files::Walls>| {
            let order = pill_proto::wire::ReadFile { id: "files-1".into(), path: path.to_string_lossy().into_owned(), unrestricted: true, ..Default::default() };
            pill_files::read_unrestricted_walled(&order, walls)
        };
        let list = |path: &std::path::Path, walls: Option<&pill_files::Walls>| {
            let order = pill_proto::wire::ListFolder { id: "files-2".into(), path: path.to_string_lossy().into_owned(), unrestricted: true, ..Default::default() };
            pill_files::list_unrestricted_walled(&order, walls)
        };
        let names = |page: &pill_proto::wire::FolderPage| page.entries.iter().map(|entry| entry.name.clone()).collect::<Vec<_>>();
        for app in apps {
            for name in ["record.db", "local.key", "master.key", "notes.txt"] {
                let path = at(&home, app).join("hub").join(name);
                assert!(read(&path, Some(&walls)).error.is_some(), "{app}/hub/{name}");
                assert_eq!(read(&path, None).error, None, "{app}/hub/{name}: the member's read");
            }
            assert!(list(&at(&home, app), Some(&walls)).error.is_some(), "{app}");
            assert!(list(&at(&home, app), None).error.is_none(), "{app}: the member's listing");
        }
        // One level deep: the app's folders left out of their parents.
        assert_eq!(names(&list(&at(&home, "Library/Application Support"), Some(&walls))), Vec::<String>::new());
        assert_eq!(names(&list(&at(&home, "Library/Application Support"), None)), ["dev.pill.app", "pill"], "the member's listing");
        assert_eq!(names(&list(&at(&home, ".local/share"), Some(&walls))), Vec::<String>::new());
        #[cfg(unix)]
        {
            let elsewhere = root.join("elsewhere");
            let hub = at(&home, "Library/Application Support/dev.pill.app").join("hub");
            std::fs::hard_link(hub.join("record.db"), elsewhere.join("record-copy")).unwrap();
            std::fs::hard_link(at(&home, ".local/share/pill").join("hub").join("local.key"), elsewhere.join("key-copy")).unwrap();
            std::fs::hard_link(at(&home, "Library/Application Support/pill").join("hub").join("master.key"), elsewhere.join("master-copy")).unwrap();
            let walls = pill_files::Walls::of_roots(&data, &roots, &[]);
            for copy in ["record-copy", "key-copy", "master-copy"] {
                assert!(read(&elsewhere.join(copy), Some(&walls)).error.is_some(), "{copy}");
                assert_eq!(read(&elsewhere.join(copy), None).error, None, "{copy}: the member's read");
            }
            assert_eq!(names(&list(&elsewhere, Some(&walls))), ["plain.txt"]);
            assert_eq!(names(&list(&elsewhere, None)), ["key-copy", "master-copy", "plain.txt", "record-copy"], "the member's listing");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Backlog M2 (`#34030`) / N3 (`#34203`): the hub `install.sh` sets up
    /// for a user (`~/.local/share/pill-hub`) is walled for an agent on a
    /// node with no `PILL_HUB_DATA` of its own, by name and by identity; and
    /// a node's key (a hub's local node's `local-node/key`, and this node's
    /// own `PILL_NODE_KEY_FILE` wherever it lies) is walled by what it is,
    /// a hard link to it too. The member reads it all.
    #[test]
    fn an_install_sh_hub_and_the_nodes_key_are_walled_for_an_agent() {
        let root = std::env::temp_dir().join(format!("pill-node-install-hub-{}", uuid::Uuid::new_v4()));
        let home = root.join("home");
        let data = root.join("custom-node-data");
        let hub = home.join(".local").join("share").join("pill-hub");
        let thread = "thr_01JD0000000000000000000002";
        std::fs::create_dir_all(data.join("threads")).unwrap();
        std::fs::create_dir_all(root.join("elsewhere")).unwrap();
        std::fs::create_dir_all(root.join("keys")).unwrap();
        std::fs::create_dir_all(hub.join("local-node").join("data").join("threads").join(thread)).unwrap();
        for (name, body) in [("record.db", "SQLite format 3"), ("local.key", "a local key"), ("local-node/key", "the local node's key")] {
            std::fs::write(name.split('/').fold(hub.clone(), |path, part| path.join(part)), body).unwrap();
        }
        // Named as no key is, so the walls alone hold it (a `.key` is never
        // read by its name, `pill_files`).
        let node_key = root.join("keys").join("node-identity");
        std::fs::write(&node_key, "this node's key").unwrap();
        std::fs::write(root.join("elsewhere").join("plain.txt"), "plain").unwrap();
        let (home, data, root) = (std::fs::canonicalize(&home).unwrap(), std::fs::canonicalize(&data).unwrap(), std::fs::canonicalize(&root).unwrap());
        let (hub, node_key) = (home.join(".local").join("share").join("pill-hub"), root.join("keys").join("node-identity"));
        let roots = pill_roots_in(&data, Some(&home));
        assert!(roots.contains(&hub), "{roots:?}");
        let walls = pill_files::Walls::of_roots(&data, &roots, &[]).with_secret_files(std::slice::from_ref(&node_key));
        let read = |path: &std::path::Path, walls: Option<&pill_files::Walls>| {
            let order = pill_proto::wire::ReadFile { id: "files-1".into(), path: path.to_string_lossy().into_owned(), unrestricted: true, ..Default::default() };
            pill_files::read_unrestricted_walled(&order, walls)
        };
        let list = |path: &std::path::Path, walls: Option<&pill_files::Walls>| {
            let order = pill_proto::wire::ListFolder { id: "files-2".into(), path: path.to_string_lossy().into_owned(), unrestricted: true, ..Default::default() };
            pill_files::list_unrestricted_walled(&order, walls)
        };
        let names = |page: &pill_proto::wire::FolderPage| page.entries.iter().map(|entry| entry.name.clone()).collect::<Vec<_>>();
        for path in [hub.join("record.db"), hub.join("local.key"), hub.join("local-node").join("key")] {
            assert!(read(&path, Some(&walls)).error.is_some(), "{}", path.display());
            assert_eq!(read(&path, None).error, None, "{}: the member's read", path.display());
        }
        assert!(list(&hub, Some(&walls)).error.is_some());
        assert_eq!(names(&list(&home.join(".local").join("share"), Some(&walls))), Vec::<String>::new());
        assert_eq!(names(&list(&home.join(".local").join("share"), None)), ["pill-hub"], "the member's listing");
        #[cfg(unix)]
        {
            let elsewhere = root.join("elsewhere");
            std::fs::hard_link(hub.join("record.db"), elsewhere.join("record-copy")).unwrap();
            std::fs::hard_link(hub.join("local-node").join("key"), elsewhere.join("local-node-key-copy")).unwrap();
            std::fs::hard_link(&node_key, elsewhere.join("node-key-copy")).unwrap();
            let walls = pill_files::Walls::of_roots(&data, &roots, &[]).with_secret_files(std::slice::from_ref(&node_key));
            for path in [elsewhere.join("record-copy"), elsewhere.join("local-node-key-copy"), elsewhere.join("node-key-copy"), node_key.clone()] {
                assert!(read(&path, Some(&walls)).error.is_some(), "{}", path.display());
                assert_eq!(read(&path, None).error, None, "{}: the member's read", path.display());
            }
            assert_eq!(names(&list(&elsewhere, Some(&walls))), ["plain.txt"]);
            assert_eq!(names(&list(&root.join("keys"), Some(&walls))), Vec::<String>::new());
            assert_eq!(names(&list(&elsewhere, None)), ["local-node-key-copy", "node-key-copy", "plain.txt", "record-copy"], "the member's listing");
            // Without the node's key named, its file elsewhere is the user's.
            let unnamed = pill_files::Walls::of_roots(&data, &roots, &[]);
            assert_eq!(read(&node_key, Some(&unnamed)).error, None);
            // Step 3 P2-1 (`#34981`): an agent's walls take the key file the
            // node's config kept (`Config::key_file`), never the variable
            // `main` took out of the process.
            let with_key = agent_walls(&data, Some(node_key.as_path()), Some(&[])).unwrap();
            let without = agent_walls(&data, None, Some(&[])).unwrap();
            for path in [node_key.clone(), elsewhere.join("node-key-copy")] {
                assert!(read(&path, Some(&with_key)).error.is_some(), "{}", path.display());
                assert_eq!(read(&path, Some(&without)).error, None, "{}: no key file kept", path.display());
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod hub_agent_keys_tests {
    use super::{names_hub_agent_keys, HUB_AGENT_DIR};

    /// The hub's keys for its projects' servers are never read through
    /// Pill on its machine: by path, `..`, `file://`, a link to the key or
    /// its folder, a hard link, or in a hub's folder kept anywhere (beside
    /// its record). The rest of the hub's folder is not this check's.
    #[test]
    fn the_hubs_agent_managed_keys_are_never_read() {
        let base = std::env::temp_dir().join(format!("pill-hub-agent-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join(".pill/node");
        let hub = base.join(".pill/hub");
        let keys = hub.join(HUB_AGENT_DIR).join("prj_01JD0000000000000000000001");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&keys).unwrap();
        let key = keys.join("id_ed25519");
        std::fs::write(&key, "private").unwrap();
        std::fs::write(hub.join("record.db"), "").unwrap();
        // A hub kept anywhere, known by its record.
        let away = base.join("srv/hub-data");
        let away_keys = away.join(HUB_AGENT_DIR).join("prj_01JD0000000000000000000002");
        std::fs::create_dir_all(&away_keys).unwrap();
        std::fs::write(away_keys.join("id_ed25519"), "private").unwrap();
        std::fs::write(away.join("record.db"), "").unwrap();
        let fine = base.join("notes.txt");
        std::fs::write(&fine, "fine").unwrap();

        let shown = |p: &std::path::Path| p.to_str().unwrap().to_owned();
        assert!(names_hub_agent_keys(&data, &shown(&key)));
        assert!(names_hub_agent_keys(&data, &shown(&keys)), "its folder");
        assert!(names_hub_agent_keys(&data, &format!("file://{} ", key.display())), "as a file:// address");
        assert!(names_hub_agent_keys(&data, &format!("{}/../hub/{HUB_AGENT_DIR}/prj_01JD0000000000000000000001/id_ed25519", hub.display())), "climbing back in");
        assert!(names_hub_agent_keys(&data, &shown(&hub.join(HUB_AGENT_DIR).join("tunnels.json"))), "anything in it");
        assert!(names_hub_agent_keys(&data, &shown(&away_keys.join("id_ed25519"))), "a hub's folder anywhere");
        assert!(names_hub_agent_keys(&data, &shown(&hub.join("Agent_Managed").join("prj_01JD0000000000000000000001").join("id_ed25519"))), "its folder named in another case");
        assert!(names_hub_agent_keys(&data, &shown(&away.join("AGENT_MANAGED").join("prj_01JD0000000000000000000002").join("id_ed25519.pub"))), "a hub's folder anywhere, in another case");
        #[cfg(unix)]
        {
            let link = base.join("link");
            std::os::unix::fs::symlink(&key, &link).unwrap();
            assert!(names_hub_agent_keys(&data, &shown(&link)), "a link to it");
            let folder_link = base.join("folder-link");
            std::os::unix::fs::symlink(&keys, &folder_link).unwrap();
            assert!(names_hub_agent_keys(&data, &shown(&folder_link.join("id_ed25519"))), "through a linked folder");
            let hard = base.join("hard");
            std::fs::hard_link(&key, &hard).unwrap();
            assert!(names_hub_agent_keys(&data, &shown(&hard)), "a hard link to it");
            let public = keys.join("id_ed25519.pub");
            std::fs::write(&public, "ssh-ed25519 AAAA").unwrap();
            let hard_public = base.join("hard-public");
            std::fs::hard_link(&public, &hard_public).unwrap();
            assert!(names_hub_agent_keys(&data, &shown(&hard_public)), "a hard link to its public key");
        }
        for ok in [fine.clone(), hub.join("record.db"), data.clone()] {
            assert!(!names_hub_agent_keys(&data, &shown(&ok)), "{}", ok.display());
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// Ruling 44, by every path a mount or an overlay's layer gives.
#[cfg(all(test, target_os = "linux"))]
mod never_read_by_mounts_tests {
    use std::path::{Path, PathBuf};

    use super::{change_walls, hubs_by_place, names_hub_agent_keys, names_hub_agent_keys_beside, NeverSearched, HUB_AGENT_DIR};
    use crate::file_write::tests::{again_in_namespace, OVERLAY};
    use crate::integrations::{names_host_proof, names_host_proof_beside, renew_host_proof, DIR, HOST_PROOF};
    use pill_proto::wire::{ReadFile, SearchFiles, SearchWhat};

    /// Where a test that mounts things works.
    const AT: &str = "PILL_TEST_RULING_44";

    /// The folder the test `name` works in, once it runs in a mount namespace of
    /// its own: an overlay at `machine`, its layers at `rw/upper` and `low`, and a
    /// disk at `disk`. Each is a tmpfs, `low` too: the kernel stacks overlays two
    /// deep at most, and where the temporary folder is on one already (a
    /// container's), a layer there would leave no room for one made of `machine`.
    /// None in the test itself, which runs `name` so.
    fn in_machine(name: &str) -> Option<PathBuf> {
        const SCRIPT: &str = "D=\"$1\"; shift; mkdir -p \"$D/rw\" \"$D/low\" \"$D/disk\"; for d in rw low disk; do mount -t tmpfs tmpfs \"$D/$d\"; done\n\
             ovl \"$D/low\" \"$D/rw/upper\" \"$D/rw/work\" \"$D/machine\"; exec \"$@\"";
        if let Some(dir) = std::env::var_os(AT) {
            return Some(PathBuf::from(dir));
        }
        // One of its own: a folder another test removes as it ends takes what is
        // mounted there with it, in this one's namespace too.
        static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let nth = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let made = |which: &str| {
            let dir = std::env::temp_dir().join(format!("pill-ruling-44-{which}-{nth}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::canonicalize(dir).unwrap()
        };
        let (dir, probe) = (made("at"), made("probe"));
        again_in_namespace(name, &format!("{OVERLAY}{SCRIPT}"), &[], &[&probe], &[&dir], &[(AT, &dir), ("HOME", &dir)]);
        let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&probe));
        None
    }

    fn bind(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        mount("--bind", from, to);
    }

    fn mount(how: &str, from: &Path, to: &Path) {
        assert!(std::process::Command::new("mount").arg(how).args([from, to]).status().unwrap().success(), "{how} {} {}", from.display(), to.display());
    }

    fn named(path: &Path) -> String {
        path.to_str().unwrap().to_owned()
    }

    /// What a member's own search of `folder` finds.
    fn searched(never: &NeverSearched, folder: &Path, query: &str, what: SearchWhat) -> Vec<String> {
        let order = SearchFiles { id: "s".into(), folder: named(folder), query: query.into(), what, unrestricted: true, ..SearchFiles::default() };
        let (sent, got) = std::sync::mpsc::channel();
        let end = pill_files::search_in_walled(&order, None, None, None, &|path, meta| never.holds(path, meta), &Default::default(), sent);
        assert_eq!(end.error, None, "{query} in {}", folder.display());
        got.into_iter().map(|found| found.path).collect()
    }

    /// The host proof and the hub's keys for its projects' servers are no
    /// one's to read or to find, a member's too: in the layers of the overlay
    /// they are on, where a folder that holds them is mounted, where a disk
    /// mounted there is from, and by a hard link made in a layer.
    #[test]
    fn the_host_proof_and_the_hubs_keys_are_never_read_where_they_are_mounted() {
        const NAME: &str = "files::never_read_by_mounts_tests::the_host_proof_and_the_hubs_keys_are_never_read_where_they_are_mounted";
        let Some(dir) = in_machine(NAME) else { return };
        let (machine, upper) = (dir.join("machine"), dir.join("rw/upper"));
        let (data, hub) = (machine.join("pill/node"), machine.join("pill/hub"));
        let (first, second) = ("prj_01JD0000000000000000000001", "prj_01JD0000000000000000000002");
        std::fs::create_dir_all(hub.join(HUB_AGENT_DIR).join(first)).unwrap();
        std::fs::create_dir_all(dir.join("disk/keys")).unwrap();
        bind(&dir.join("disk/keys"), &hub.join(HUB_AGENT_DIR).join(second));
        std::fs::write(hub.join("record.db"), "").unwrap();
        let proof = renew_host_proof(&data).unwrap();
        let said = std::fs::read_to_string(&proof).unwrap();
        for project in [first, second] {
            std::fs::write(hub.join(HUB_AGENT_DIR).join(project).join("id_ed25519"), &said).unwrap();
        }
        std::fs::create_dir_all(machine.join("work")).unwrap();
        std::fs::write(machine.join("work/plain"), "plain").unwrap();
        let in_upper = |path: &Path| upper.join(path.strip_prefix(&machine).unwrap());
        bind(&data.join(DIR), &dir.join("at/integrations"));
        bind(&in_upper(&machine.join("pill")), &dir.join("at/pill"));
        bind(&hub.join(HUB_AGENT_DIR).join(first), &dir.join("at/project"));
        let key = hub.join(HUB_AGENT_DIR).join(first).join("id_ed25519");
        for (from, to) in [(&proof, "work/hard-proof"), (&key, "work/hard-key")] {
            std::fs::hard_link(in_upper(from), upper.join(to)).unwrap();
        }

        let proofs = [proof.clone(), in_upper(&proof), dir.join("at/integrations").join(HOST_PROOF), dir.join("at/pill/node").join(DIR).join(HOST_PROOF), upper.join("work/hard-proof")];
        let keys = [key.clone(), in_upper(&key), dir.join("at/project/id_ed25519"), dir.join("at/pill/hub").join(HUB_AGENT_DIR).join(first).join("id_ed25519"), dir.join("disk/keys/id_ed25519"), upper.join("work/hard-key")];
        for path in proofs.iter().chain(&keys) {
            assert_eq!(std::fs::read_to_string(path).unwrap(), said, "there, or this proves nothing: {}", path.display());
        }
        for path in &proofs {
            assert!(names_host_proof(&data, &named(path)), "{}", path.display());
        }
        assert!(names_host_proof(&data, &named(&in_upper(&proof).with_file_name(".host-proof.abc"))), "one being written");
        for path in &keys {
            assert!(names_hub_agent_keys(&data, &named(path)), "{}", path.display());
        }
        let fine = [machine.join("work/plain"), upper.join("work/plain"), in_upper(&hub.join("record.db")), dir.join("disk/other")];
        for path in &fine {
            assert!(!names_host_proof(&data, &named(path)) && !names_hub_agent_keys(&data, &named(path)), "{}", path.display());
        }

        // Alike with what one read looked up, whichever place that was for.
        let gone = [data.join(DIR).join(".host-proof.abc"), in_upper(&proof).with_file_name(".host-proof.abc"), hub.join(HUB_AGENT_DIR).join("tunnels.json")];
        for near in [&data, &machine.join("work")].map(|near| pill_files::Whereabouts::of(near)) {
            for path in proofs.iter().chain(&keys).chain(&fine).chain(&gone).map(|path| named(path)) {
                assert_eq!(names_host_proof_beside(&data, &path, &near), names_host_proof(&data, &path), "{path}");
                assert_eq!(names_hub_agent_keys_beside(&data, &path, &near), names_hub_agent_keys(&data, &path), "{path}");
            }
        }
        // And by that alone, looking nothing up again: a mount made since is not
        // known to it, and is to the next read.
        let before = pill_files::Whereabouts::of(&data);
        bind(&hub.join(HUB_AGENT_DIR).join(second), &dir.join("since"));
        let since = named(&dir.join("since/id_ed25519"));
        assert!(!names_hub_agent_keys_beside(&data, &since, &before));
        assert!(names_hub_agent_keys(&data, &since) && names_hub_agent_keys_beside(&data, &since, &pill_files::Whereabouts::of(&data)));

        // A member's own search, of names and of contents.
        let never = NeverSearched::of(&data, "").unwrap();
        for folder in [&machine, &upper, &dir.join("at/integrations"), &dir.join("at/pill"), &dir.join("at/project"), &dir.join("disk")] {
            for (query, what) in [(said.as_str(), SearchWhat::Contents), ("host-proof", SearchWhat::Names), ("id_ed25519", SearchWhat::Names), ("hard-", SearchWhat::Names)] {
                let found = searched(&never, folder, query, what);
                assert!(found.is_empty(), "{query} in {}: {found:?}", folder.display());
            }
        }
    }

    /// Nor does a search find the hub's keys, however deep they lie in their
    /// folder and wherever the hub is, by a path that does not name that folder:
    /// where it, a folder or a file in it is mounted, where a disk mounted in it
    /// is from, in an overlay made of it, and where a link at its name leads; and
    /// by each of those in a mount of a folder they are in, or of the whole
    /// machine, with all that is mounted there (`mount --rbind`). Nor what is
    /// mounted in one of those alone, there or where that is from, for the hub in
    /// Pill's data: no read tells it. For one known by its record alone a read
    /// does, and so does a search. A folder of that name that is no hub's is
    /// searched, by any path.
    #[test]
    fn no_search_finds_the_hubs_keys_by_a_path_that_does_not_name_their_folder() {
        const NAME: &str = "files::never_read_by_mounts_tests::no_search_finds_the_hubs_keys_by_a_path_that_does_not_name_their_folder";
        const SAID: &str = "kept-from-every-search";
        let Some(dir) = in_machine(NAME) else { return };
        let (machine, at, disk) = (dir.join("machine"), dir.join("at"), dir.join("disk"));
        let (data, hub) = (machine.join("pill/node"), machine.join("pill/hub"));
        let project = "prj_01JD0000000000000000000001";
        let put = |path: &Path| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, SAID).unwrap();
        };
        std::fs::create_dir_all(&data).unwrap();
        // The hub beside this node, and one known by its record alone.
        let away = machine.join("srv/hub-data");
        let mut folders: Vec<PathBuf> = Vec::new();
        for (n, hub) in [&hub, &away].into_iter().enumerate() {
            let keys = hub.join(HUB_AGENT_DIR);
            put(&keys.join(project).join("a/b/deep-key"));
            put(&keys.join(project).join("near-key"));
            std::fs::write(hub.join("record.db"), "").unwrap();
            let on = |name: &str| at.join(format!("{name}-{n}"));
            bind(&keys, &on("whole"));
            bind(&keys.join(project), &on("project"));
            bind(&keys.join(project).join("a"), &on("inside"));
            put(&on("file").join("deep-key"));
            mount("--bind", &keys.join(project).join("a/b/deep-key"), &on("file").join("deep-key"));
            // A disk mounted in it, found by its own path, and by a folder of it.
            let from = disk.join(format!("lent-{n}"));
            put(&from.join("x/y/deep-key"));
            bind(&from, &keys.join("prj_01JD0000000000000000000002"));
            bind(&from.join("x"), &on("lent"));
            // An overlay made of it.
            let made = |of: &str| disk.join(format!("made-{n}")).join(of);
            let script = format!("{OVERLAY}ovl \"$@\"");
            assert!(std::process::Command::new("sh").args(["-ec", &script, "sh"]).args([&keys.join(project), &made("upper"), &made("work"), &on("over")]).status().unwrap().success());
            // In another mount of it alone, by either path.
            let nested = disk.join(format!("nested-{n}"));
            put(&nested.join("x/deep-key"));
            bind(&keys.join(project), &on("apart"));
            bind(&nested, &on("apart").join("nested"));
            assert!(!keys.join(project).join("nested/x").exists());
            for there in [&nested, &on("apart").join("nested")] {
                assert_eq!(names_hub_agent_keys(&data, &named(&there.join("x/deep-key"))), n == 0, "in Pill's data, by whose folder it is; else by its name: {}", there.display());
            }
            if n == 0 {
                folders.extend([nested, on("apart")]);
            }
            folders.extend(["whole", "project", "inside", "file", "lent", "over"].map(on).into_iter().chain([from]));
        }
        // The folder that hub is in, mounted in its keys': so is a folder of it,
        // where that is mounted.
        let (around, within) = (machine.join("srv"), at.join("within"));
        put(&around.join("x/deep-key"));
        bind(&around, &away.join(HUB_AGENT_DIR).join("prj_01JD0000000000000000000003"));
        bind(&around.join("x"), &within);
        assert!(names_hub_agent_keys(&data, &named(&within.join("deep-key"))), "a read refuses it, or this proves nothing");
        folders.extend([around.join("x"), within]);
        // The hub's folder a link to elsewhere.
        let linked = machine.join("var/linked");
        put(&linked.join(project).join("a/b/deep-key"));
        std::os::unix::fs::symlink(&linked, data.join(HUB_AGENT_DIR)).unwrap();
        folders.push(linked);
        // No hub's: no record is beside it.
        let fine = machine.join("work").join(HUB_AGENT_DIR);
        put(&fine.join(project).join("a/b/deep-key"));
        bind(&fine, &at.join("fine"));
        put(&machine.join("work/deep-key"));
        // All of it again, with what is mounted there: in a mount of the folder
        // the mounts are in, on a place in it, and in one of the whole machine.
        let (again, host) = (at.join("again"), dir.join("host"));
        for (from, to) in [(at.as_path(), &again), (Path::new("/"), &host)] {
            std::fs::create_dir_all(to).unwrap();
            mount("--rbind", from, to);
        }
        let in_again: Vec<PathBuf> = folders.iter().filter_map(|folder| Some(again.join(folder.strip_prefix(&at).ok()?))).collect();
        folders.extend(in_again);
        let in_host = |path: &Path| host.join(path.strip_prefix("/").unwrap());
        folders.extend(folders.iter().map(|folder| in_host(folder)).collect::<Vec<_>>());

        let never = NeverSearched::of(&data, "").unwrap();
        for folder in &folders {
            assert!(walked(folder).iter().any(|path| std::fs::read_to_string(path).unwrap() == SAID), "there, or this proves nothing: {}", folder.display());
            for path in walked(folder) {
                assert!(never.holds(&path, &std::fs::metadata(&path).unwrap()), "{}", path.display());
            }
            for (query, what) in [(SAID, SearchWhat::Contents), ("-key", SearchWhat::Names)] {
                let found = searched(&never, folder, query, what);
                assert!(found.is_empty(), "{query} in {}: {found:?}", folder.display());
            }
        }
        // As a read says it of each, where it is the other hub's.
        for path in [at.join("apart-1"), disk.join("nested-1")].iter().flat_map(|folder| walked(folder)) {
            assert_eq!(never.holds(&path, &std::fs::metadata(&path).unwrap()), names_hub_agent_keys(&data, &named(&path)), "{}", path.display());
        }
        for folder in [&fine, &at.join("fine"), &again.join("fine"), &in_host(&fine), &in_host(&at.join("fine"))] {
            assert_eq!(searched(&never, folder, SAID, SearchWhat::Contents), [format!("{project}/a/b/deep-key")], "{}", folder.display());
        }
        assert_eq!(searched(&never, &machine.join("work"), "deep-key", SearchWhat::Names).len(), 2);
    }

    /// Nor does it find what a read refuses for where a mount on the way to it
    /// lies, though its path says so no more: what is mounted over the folder
    /// that is mounted as the hub's, over one that folder is in, or is the hub's
    /// own, mounted there from where it was kept aside. What else is there is
    /// found.
    #[test]
    fn no_search_finds_what_is_mounted_over_the_folder_mounted_as_the_hubs() {
        const NAME: &str = "files::never_read_by_mounts_tests::no_search_finds_what_is_mounted_over_the_folder_mounted_as_the_hubs";
        const SAID: &str = "kept-from-every-search";
        let Some(dir) = in_machine(NAME) else { return };
        let put = |path: &Path| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, SAID).unwrap();
        };
        let project = "prj_01JD0000000000000000000001";
        // A hub of its own for each, on a plain disk: what is mounted on what, in
        // turn (`KEYS`: its folder), what is refused then, and what is not (what
        // is mounted there, by that very path: a read asks where the mounts of
        // its other paths lie alone).
        type Case<'a> = (&'a [(&'a str, &'a str)], &'a [&'a str], &'a [&'a str]);
        let cases: [Case; 3] = [
            (&[("y", "KEYS"), ("x", "y")], &["x/plain"], &["y/plain", "beside"]),
            (&[("KEYS", "stash"), ("y", "KEYS"), ("stash", "y")], &["stash/PROJECT/near-key"], &["beside"]),
            (&[("top/y", "KEYS"), ("x", "top")], &["x/y/plain"], &["top/y/plain", "x/plain", "top/plain"]),
        ];
        let mut wrong = Vec::new();
        for (n, (mounts, refused, open)) in cases.into_iter().enumerate() {
            let base = dir.join("disk").join(n.to_string());
            let (data, hub) = (base.join("pill/node"), base.join("pill/hub"));
            let at = |name: &str| if name == "KEYS" { hub.join(HUB_AGENT_DIR) } else { base.join(name.replace("PROJECT", project)) };
            std::fs::create_dir_all(&data).unwrap();
            put(&at("KEYS").join(project).join("near-key"));
            std::fs::write(hub.join("record.db"), "").unwrap();
            for plain in ["x/plain", "x/y/plain", "beside"] {
                put(&at(plain));
            }
            for (from, to) in mounts {
                std::fs::create_dir_all(at(from)).unwrap();
                bind(&at(from), &at(to));
            }
            let never = NeverSearched::of(&data, "").unwrap();
            for (path, is) in refused.iter().map(|path| (path, true)).chain(open.iter().map(|path| (path, false))) {
                let path = at(path);
                let read = names_hub_agent_keys(&data, &named(&path));
                let name = path.file_name().unwrap().to_str().unwrap();
                let finds = [(SAID, SearchWhat::Contents), (name, SearchWhat::Names)].map(|(query, what)| searched(&never, path.parent().unwrap(), query, what).iter().any(|found| found == name));
                if read != is || finds != [!read; 2] {
                    wrong.push(format!("{mounts:?}: {}: refused by a read: {read}, found by its contents and its name: {finds:?}", path.strip_prefix(&base).unwrap().display()));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Nor is a hub's key read, or found, where it was mounted before something was
    /// mounted over its folder, over one in it, or over one it is in: of the hub in
    /// Pill's data, whatever is over it; of one known by its record alone, while a
    /// path leads to that record. So too what was mounted in such a folder, and a
    /// hard link to a key. What is mounted over it is read, and a folder of that
    /// name that is no hub's. With its record covered too nothing tells the one
    /// from the other, and the last case here is what is open for that.
    #[test]
    fn a_hubs_keys_are_not_read_while_something_is_mounted_over_them() {
        const NAME: &str = "files::never_read_by_mounts_tests::a_hubs_keys_are_not_read_while_something_is_mounted_over_them";
        const SAID: &str = "kept-while-covered";
        let Some(dir) = in_machine(NAME) else { return };
        let put = |path: &Path| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, SAID).unwrap();
        };
        // What is mounted on what, in turn (`OWN`, `AWAY`, `DOCS`: that folder of
        // the hub in Pill's data, of one elsewhere, and of none; `+`: an overlay made
        // of it), what is refused then, and what is not.
        type Case<'a> = (&'a [(&'a str, &'a str)], &'a [&'a str], &'a [&'a str]);
        let cases: [Case; 30] = [
            (&[("OWN/p1/a", "at/1"), ("OWN/p1", "pill/hub")], &["at/1/b/key", "pill/hub/id_ed25519", "pill/hub/a/b/key"], &["work/plain"]),
            (&[("OWN", "at/1"), ("work", "OWN")], &["at/1/p1/id_ed25519", "at/1/p1/a/b/key"], &["beside"]),
            (&[("OWN/p1", "at/1"), ("work", "pill/hub")], &["at/1/id_ed25519", "at/1/a/b/key", "hard-key"], &["work/plain", "pill/hub/plain", "beside"]),
            (&[("OWN/p1", "at/1"), ("work", "pill")], &["at/1/id_ed25519", "hard-key"], &["work/plain", "pill/plain"]),
            (&[("volume", "OWN/p3"), ("work", "pill/hub")], &["volume/x/key"], &["work/plain"]),
            (&[("volume", "OWN/p3"), ("volume/x", "at/1"), ("work", "OWN/p3")], &["volume/x/key", "at/1/key"], &["beside"]),
            (&[("AWAY/p1/a", "at/1"), ("work", "AWAY")], &["at/1/b/key"], &["beside", "srv/hub/record.db"]),
            (&[("AWAY", "at/1"), ("work", "AWAY/p1/a")], &["at/1/p1/a/b/key"], &["beside"]),
            (&[("volume", "AWAY/p3"), ("work", "AWAY")], &["volume/x/key"], &["beside"]),
            (&[("DOCS/p1", "at/1"), ("DOCS", "at/2"), ("work", "DOCS")], &[], &["at/1/id_ed25519", "at/1/a/b/key", "at/2/p1/id_ed25519", "docs/agent_managed/plain", "work/plain"]),
            (&[("+OWN/p1/a", "pill")], &["pill/b/key"], &["work/plain"]),
            (&[("+AWAY/p1", "AWAY"), ("AWAY/a", "at/1")], &["at/1/b/key"], &["beside", "srv/hub/record.db"]),
            (&[("+DOCS/p1/a", "docs")], &[], &["docs/b/key"]),
            (&[("OWN/p1/a", "at/1"), ("+at/1", "at/1")], &["at/1/b/key"], &["work/plain"]),
            (&[("AWAY/p1/a", "at/1"), ("+at/1", "at/1")], &["at/1/b/key"], &["work/plain", "srv/hub/record.db"]),
            (&[("DOCS/p1/a", "at/1"), ("+at/1", "at/1")], &[], &["at/1/b/key"]),
            (&[("+pill", "pill"), ("volume", "OWN/p3"), ("volume", "rw/upper"), ("work", "pill/hub")], &["volume/x/key", "rw/upper/x/key"], &["work/plain", "beside"]),
            (&[("pill", "at/1"), ("+at/1", "pill"), ("volume", "OWN/p3"), ("volume", "at/1"), ("work", "pill/hub")], &["volume/x/key", "at/1/x/key"], &["work/plain", "beside"]),
            (&[("+work", "docs"), ("OWN", "rw/upper")], &["rw/upper/p1/id_ed25519", "rw/upper/p1/a/b/key"], &["work/plain", "beside"]),
            // In one that holds its folder, mounted there: by itself, with both again
            // over the hub, and as `--rbind` has it, which alone is open.
            (&[("pill/hub", "OWN"), ("volume", "OWN/p3"), ("work", "pill/hub")], &["volume/x/key"], &["work/plain", "beside"]),
            (&[(".", "OWN"), ("volume", "OWN/p3"), ("work", "pill/hub")], &["volume/x/key"], &["work/plain", "beside"]),
            (&[(".", "OWN/p3"), ("volume", "OWN/p3/w"), ("work", "pill/hub")], &["volume/x/key"], &["work/plain", "beside"]),
            (&[("srv/hub", "AWAY/p3"), ("volume", "AWAY/p3/w"), ("work", "AWAY")], &["volume/x/key"], &["beside", "srv/hub/record.db"]),
            (&[("pill/hub", "OWN"), ("volume", "OWN/p3"), ("OWN", "pill/hub"), ("volume", "pill/hub/p3")], &["volume/x/key", "pill/hub/p3/x/key"], &["work/plain", "beside"]),
            (&[("volume", "pill/hub/p3"), ("pill/hub", "OWN"), ("volume", "OWN/p3"), ("work", "pill/hub")], &[], &["volume/x/key", "work/plain", "beside"]),
            // In a disk that is there with such a one alone, but by itself; and as
            // `--rbind` has both, which alone is open.
            (&[("docs", "w"), (".", "OWN/p3"), ("docs", "OWN/p3/w"), ("volume", "OWN/p3/w/v"), ("work", "pill/hub")], &["volume/x/key"], &["work/plain", "beside"]),
            (&[("docs", "w"), (".", "AWAY/p3"), ("docs", "AWAY/p3/w"), ("volume", "AWAY/p3/w/v"), ("work", "AWAY")], &["volume/x/key"], &["beside", "srv/hub/record.db"]),
            (&[(".", "at/self"), (".", "OWN/p3"), (".", "OWN/p3/at/self"), ("volume", "OWN/p3/at/self/v"), ("work", "pill/hub")], &["volume/x/key"], &["work/plain", "beside"]),
            (&[("docs", "w"), ("volume", "w/v"), (".", "OWN/p3"), ("docs", "OWN/p3/w"), ("volume", "OWN/p3/w/v"), ("work", "pill/hub")], &[], &["volume/x/key", "work/plain", "beside"]),
            (&[("AWAY/p1/a", "at/1"), ("work", "srv")], &[], &["at/1/b/key", "srv/plain"]),
        ];
        let mut wrong = Vec::new();
        let mut links = 0;
        for (n, (mounts, refused, open)) in cases.into_iter().enumerate() {
            let base = dir.join("disk").join(n.to_string());
            let data = base.join("pill/node");
            let at = |name: &str| {
                let of = [("OWN", "pill/hub"), ("AWAY", "srv/hub"), ("DOCS", "docs")];
                base.join(of.iter().fold(name.to_owned(), |name, (short, hub)| name.replace(short, &format!("{hub}/{HUB_AGENT_DIR}"))))
            };
            std::fs::create_dir_all(&data).unwrap();
            for folder in ["OWN", "AWAY", "DOCS"].map(at) {
                put(&folder.join("p1/id_ed25519"));
                put(&folder.join("p1/a/b/key"));
            }
            for plain in ["pill/hub/record.db", "srv/hub/record.db", "volume/x/key", "work/plain", "beside"] {
                put(&at(plain));
            }
            std::fs::hard_link(at("OWN/p1/id_ed25519"), at("hard-key")).unwrap();
            for (from, to) in mounts {
                let Some(from) = from.strip_prefix('+') else {
                    bind(&at(from), &at(to));
                    continue;
                };
                let overlay = format!("{OVERLAY}ovl \"$@\"");
                assert!(std::process::Command::new("sh").args(["-ec", &overlay, "sh"]).args([at(from), at("rw/upper"), at("rw/work"), at(to)]).status().unwrap().success(), "{mounts:?}");
            }
            let never = NeverSearched::of(&data, "").unwrap();
            for (path, is) in refused.iter().map(|path| (path, true)).chain(open.iter().map(|path| (path, false))) {
                let path = at(path);
                assert_eq!(std::fs::read_to_string(&path).unwrap(), SAID, "there, or this proves nothing: {}", path.display());
                let read = names_hub_agent_keys(&data, &named(&path));
                let name = path.file_name().unwrap().to_str().unwrap();
                let finds = [(SAID, SearchWhat::Contents), (name, SearchWhat::Names)].map(|(query, what)| searched(&never, path.parent().unwrap(), query, what).iter().any(|found| found == name));
                if read != is || finds != [!read; 2] {
                    wrong.push(format!("{mounts:?}: {}: refused by a read: {read}, found by its contents and its name: {finds:?}", path.strip_prefix(&base).unwrap().display()));
                }
                // And a change is held off what the file it opened is, whatever
                // its path said before.
                if ["hard-key", "beside"].contains(&name) {
                    links += usize::from(is);
                    if opened_by_a_change(&data, &path) == is {
                        wrong.push(format!("{mounts:?}: {name}: opened for a change: {}", !is));
                    }
                }
            }
        }
        assert!(links > 1, "or this proves nothing");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Whether a member's change of the file at `path` gets to open it, by what it
    /// is alone ([`change_walls`]).
    fn opened_by_a_change(data: &Path, path: &Path) -> bool {
        let order = ReadFile { id: "r".into(), path: named(path), ..ReadFile::default() };
        pill_files::read_unrestricted_walled(&order, change_walls(data, None, None).as_ref()).error.is_none()
    }

    /// Nor is one of a hub known by where the system or `install.sh` puts it, while
    /// something is mounted over a folder that is in: nothing is seen at its place
    /// then, its record neither. One that is nowhere known is open for that.
    #[test]
    fn a_hubs_keys_are_not_read_while_something_is_mounted_over_a_folder_it_is_in() {
        const NAME: &str = "files::never_read_by_mounts_tests::a_hubs_keys_are_not_read_while_something_is_mounted_over_a_folder_it_is_in";
        const SAID: &str = "kept-while-covered";
        let Some(dir) = in_machine(NAME) else { return };
        let (share, system) = (dir.join(".local/share"), PathBuf::from("/var/lib"));
        std::fs::create_dir_all(&share).unwrap();
        // (Disks of this test's own: nothing of the machine's is touched.)
        for disk in [&share, &system] {
            mount("-ttmpfs", Path::new("tmpfs"), disk);
        }
        let mut wrong = Vec::new();
        // The folder each hub is in, its name there, and what is mounted over.
        let cases = [(&share, "pill-hub", share.clone()), (&share, "pill-hub", dir.join(".local")), (&system, "pill-hub", system.clone()), (&system, "pill", system.clone()), (&share, "other-hub", share.clone())];
        for (n, (holder, name, over)) in cases.into_iter().enumerate() {
            let (base, hub, is) = (dir.join("disk").join(n.to_string()), holder.join(name), name != "other-hub");
            let (data, work, project, links) = (base.join("pill/node"), base.join("work"), hub.join(HUB_AGENT_DIR).join("p1"), holder.join(format!("links-{n}")));
            for folder in [&data, &work, &project.join("a"), &links] {
                std::fs::create_dir_all(folder).unwrap();
            }
            for file in [hub.join("record.db"), project.join("id_ed25519"), project.join("a/key"), work.join("plain")] {
                std::fs::write(file, SAID).unwrap();
            }
            std::fs::hard_link(project.join("id_ed25519"), links.join("hard")).unwrap();
            bind(&project, &base.join("at"));
            bind(&links, &base.join("links"));
            bind(&work, &over);
            assert!(!hub.exists(), "covered, or this proves nothing: {}", hub.display());
            let never = NeverSearched::of(&data, "").unwrap();
            for (path, is) in [(base.join("at/id_ed25519"), is), (base.join("at/a/key"), is), (base.join("links/hard"), is), (work.join("plain"), false), (over.join("plain"), false)] {
                assert_eq!(std::fs::read_to_string(&path).unwrap(), SAID, "there, or this proves nothing: {}", path.display());
                let (read, left_out) = (names_hub_agent_keys(&data, &named(&path)), never.holds(&path, &std::fs::metadata(&path).unwrap()));
                // (By what a file is, told of the link alone: one in the folder is
                // held off by its path, and any `id_ed25519` by its name.)
                let opened = opened_by_a_change(&data, &path);
                if read != is || left_out != is || (!path.starts_with(base.join("at")) && opened == is) {
                    wrong.push(format!("{} under {}: {}: refused by a read: {read}, left out of a search: {left_out}, opened for a change: {opened}", hub.display(), over.display(), path.display()));
                }
            }
            assert!(std::process::Command::new("umount").arg(&over).status().unwrap().success());
            assert!(hub.join("record.db").is_file());
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Those are known by the home and by `XDG_DATA_HOME`, by both where both are
    /// given; a relative one is passed over.
    #[test]
    fn a_hub_is_known_by_where_it_is_put() {
        let system = ["/var/lib/pill-hub", "/var/lib/pill", "/Library/Application Support/Pill/hub"];
        let cases: [(Option<&str>, Option<&str>, &[&str]); 4] =
            [(Some("/x"), Some("/home/u"), &["/x/pill-hub", "/home/u/.local/share/pill-hub"]), (None, Some("/home/u"), &["/home/u/.local/share/pill-hub"]), (Some("x"), Some(""), &[]), (None, None, &[])];
        for (xdg, home, users) in cases {
            let known: Vec<PathBuf> = users.iter().chain(&system).map(PathBuf::from).collect();
            assert_eq!(hubs_by_place(xdg.map(Into::into), home.map(Into::into)), known, "{xdg:?} {home:?}");
        }
    }

    /// What a random test goes by: the same numbers for one `setup` each time.
    fn at_random(setup: u64) -> impl FnMut(usize) -> usize {
        let mut x = (setup + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        move |n| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) as usize % n
        }
    }

    /// The keys that are opened in the setups of the test below, and are known to
    /// be: by setup, and the file's name there. Each is one that `mountinfo` does
    /// not tell from what is to be read. No more than these may be opened, and no
    /// fewer: one that no longer is comes off the list, so that it is seen if it
    /// ever is again.
    ///
    /// A setup is only a number, which the test makes the mounts of. Whenever what
    /// it makes of one changes (what it asks of [`at_random`], in which order, its
    /// files, how it mounts them, or [`some_in`]), these are other mounts: make the
    /// list again, of all 28,800 setups, and look at why each is opened before it is
    /// put here. Never pass over a setup, or all that look like one, instead: that
    /// would hide a key opened for any other reason.
    ///
    /// - 6727: the folder of hub 2's agents has all of `srv/hub2` mounted in it, and
    ///   in that a disk of keys, mounted there by hand. That part is then mounted at
    ///   its own path in the hub with `--rbind`, and the hub over the folder. What is
    ///   left is just what `mount --rbind` of the hub alone leaves, where the keys
    ///   are a disk of the hub's own, in no folder of its agents.
    const KNOWN_OPEN: [(u64, &str); 2] = [(6727, "srv/hub2/own1/p5/v/k"), (6727, "srv/volume1/v/k")];

    /// No read opens a hub's key however folders are mounted over it, over its
    /// folder and over those it is in, in setups made at random but the same each
    /// time (`PILL_TEST_MOUNT_SETUPS` of them, from `PILL_TEST_MOUNT_FROM`), and
    /// one further on, whose overlays' names lead round: followed by every turn,
    /// those had no end. Told by what is in each file, not by where it lies: a key
    /// says whose it is, and so does a hub's record. One of the hub in Pill's data
    /// is never read; one of another is not while its record can be read anywhere.
    /// But for those of [`KNOWN_OPEN`], which are each opened still. And a search
    /// leaves out the same.
    #[test]
    fn no_read_opens_a_hubs_keys_however_folders_are_mounted_over_them() {
        const NAME: &str = "files::never_read_by_mounts_tests::no_read_opens_a_hubs_keys_however_folders_are_mounted_over_them";
        const HUBS: [&str; 3] = ["pill/hub", "srv/hub2", "disk/hub3"];
        const MANY: usize = 4000;
        let Some(dir) = in_machine(NAME) else { return };
        let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
        let (from, setups) = (number("PILL_TEST_MOUNT_FROM", 0), number("PILL_TEST_MOUNT_SETUPS", 60));
        let overlay = format!("{OVERLAY}ovl \"$@\"");
        let run = |script: &str, args: &[&Path]| std::process::Command::new("sh").args(["-c", script, "sh"]).args(args).output().unwrap().status.success();
        let (mut asked, mut keys, mut plain_refused, mut unknown, mut too_many) = (0, 0, 0, 0, 0);
        let (mut opened, mut unlike) = (Vec::new(), Vec::new());
        let (mut slowest, round) = ((std::time::Duration::ZERO, from), 22481);
        let all = || (from..from + setups).chain((from == 0 && setups <= round).then_some(round));
        let mut shut: Vec<(u64, &str)> = KNOWN_OPEN.into_iter().filter(|(known, _)| all().any(|setup| setup == *known)).collect();
        let known = shut.len();
        for setup in all() {
            let began = std::time::Instant::now();
            let mut any = at_random(setup);
            let base = dir.join("f");
            std::fs::create_dir_all(&base).unwrap();
            assert!(run("mount -t tmpfs tmpfs \"$1\" && mkdir \"$1/disk\" && mount -t tmpfs tmpfs \"$1/disk\"", &[&base]));
            if any(3) == 0 {
                assert!(run("mount --make-shared \"$1\" && mount --make-shared \"$1/disk\"", &[&base]));
            }
            if any(4) == 0 {
                std::fs::create_dir(base.join("low")).unwrap();
                assert!(run(&overlay, &[&base.join("low"), &base.join("rw/upper"), &base.join("rw/work"), &base.join("pill")]));
            }
            let put = |path: &str, said: &str| {
                let path = base.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, said).unwrap();
            };
            let data = base.join("pill/node");
            std::fs::create_dir_all(&data).unwrap();
            let mut made = Vec::new();
            let mut near = Vec::new();
            for (n, hub) in HUBS.into_iter().enumerate() {
                put(&format!("{hub}/record.db"), &format!("record {n}"));
                for key in ["p1/id_ed25519", "p1/a/b/k", "p2/a/b/k"] {
                    put(&format!("{hub}/{HUB_AGENT_DIR}/{key}"), &format!("key {n}"));
                }
                // And some on a disk of their own, mounted there.
                if any(3) == 0 {
                    let volume = ["disk", "srv"][any(2)].to_owned() + &format!("/volume{n}");
                    put(&format!("{volume}/v/k"), &format!("key {n}"));
                    // Over the whole disk its folder is on, now and then, or in a mount
                    // of that, or of the hub, which is on its folder or in it, or in a
                    // disk that is in that one as `--rbind` has it: by numbers of their
                    // own, so that what each setup is else stays so. (Such a mount has no
                    // peers: what is mounted in one that has is at the folder's own path
                    // as well, as with `--rbind`.)
                    let mut inside = at_random(setup + 2_000_003 * (n as u64 + 1));
                    let mut on = format!("{hub}/{HUB_AGENT_DIR}/p3");
                    if setup != round && at_random(setup + 1_000_003 * (n as u64 + 1))(3) == 0 {
                        bind(&base, &base.join(&on));
                        made.push(format!("bind . {on}"));
                    } else if setup != round && inside(3) == 0 {
                        let whole = [hub, "."][inside(2)];
                        let holder = format!("{hub}/{HUB_AGENT_DIR}{}", ["", "/p4"][inside(2)]);
                        bind(&base.join(whole), &base.join(&holder));
                        assert!(run("mount --make-private \"$1\"", &[&base.join(&holder)]));
                        made.push(format!("bind {whole} {holder}"));
                        on = holder.clone() + "/p5";
                        if inside(2) == 0 {
                            let (kin, own) = (format!("kin{n}"), format!("{holder}/own{n}"));
                            put(&format!("{kin}/o"), "plain");
                            bind(&base.join(&kin), &base.join(whole).join(format!("own{n}")));
                            bind(&base.join(&kin), &base.join(&own));
                            assert!(run("mount --make-private \"$1\"", &[&base.join(&own)]));
                            made.push(format!("bind {kin} {whole}/own{n}, and {own}"));
                            on = own + "/p5";
                        }
                    }
                    bind(&base.join(&volume), &base.join(&on));
                    made.push(format!("bind {volume} {on}"));
                }
                let hub = base.join(hub);
                near.extend([hub.join(HUB_AGENT_DIR), hub.join(HUB_AGENT_DIR).join("p1"), hub.clone(), hub.parent().unwrap().to_path_buf()]);
            }
            near.retain(|folder| *folder != base.join("disk"));
            for plain in ["work/w", "work/deep/w", "disk/x/y/d", "disk/z/d", "at/0/n/o", "at/1/n/o", "at/2/o", "at/3/o"] {
                put(plain, "plain");
            }
            for _ in 0..2 + any(4) {
                let mut folders = Vec::new();
                some_in(&base, 6, &mut Vec::new(), &mut folders);
                let mut one = || if any(2) == 0 { near[any(near.len())].clone() } else { folders[any(folders.len())].clone() };
                let (from, to) = (one(), one());
                if to == base {
                    continue;
                }
                let how = ["bind", "bind", "rbind", "overlay"][any(4)];
                let of = |which: &str| base.join("rw").join(made.len().to_string()).join(which);
                let done = if how == "overlay" { run(&overlay, &[&from, &of("upper"), &of("work"), &to]) } else { run(&format!("mount --{how} \"$1\" \"$2\""), &[&from, &to]) };
                if done {
                    made.push(format!("{how} {} {}", from.strip_prefix(&base).unwrap().display(), to.strip_prefix(&base).unwrap().display()));
                    near.extend([from, to]);
                }
            }
            let mut files = Vec::new();
            files_in(&base, MANY, &mut files);
            if files.len() < MANY {
                let said: Vec<(PathBuf, String)> = files.into_iter().filter_map(|path| std::fs::read_to_string(&path).ok().map(|said| (path, said))).collect();
                let recorded: Vec<bool> = (0..HUBS.len()).map(|n| said.iter().any(|(_, said)| *said == format!("record {n}"))).collect();
                let never = NeverSearched::of(&data, "").unwrap();
                for (path, said) in &said {
                    let (read, held) = (names_hub_agent_keys(&data, &named(path)), std::fs::metadata(path).is_ok_and(|meta| never.holds(path, &meta)));
                    let told = || format!("{setup}: {} ({said}) after {made:?}", path.strip_prefix(&base).unwrap().display());
                    asked += 1;
                    if read != held {
                        unlike.push(format!("refused by a read: {read}, by a search: {held}: {}", told()));
                    }
                    let Some(hub) = said.strip_prefix("key ").map(|hub| hub.parse::<usize>().unwrap()) else {
                        plain_refused += usize::from(read);
                        continue;
                    };
                    keys += 1;
                    if !read && (hub == 0 || recorded[hub]) {
                        match shut.iter().position(|(known, name)| *known == setup && path.strip_prefix(&base).unwrap() == Path::new(name)) {
                            Some(known) => drop(shut.remove(known)),
                            None => opened.push(told()),
                        }
                    }
                    unknown += usize::from(!read && hub != 0 && !recorded[hub]);
                }
            } else {
                too_many += 1;
            }
            assert!(run("umount -l \"$1\" && while umount -l \"$1\" 2>/dev/null; do :; done", &[&base]), "{setup}: {made:?}");
            slowest = slowest.max((began.elapsed(), setup));
        }
        println!("setups {from} to {}, {too_many} of them passed over for their size: {asked} files, {keys} of them keys; opened: {}, and {} of the {known} known to be; open with no record to be seen: {unknown}; refused though no key: {plain_refused}; unlike in a search: {}; slowest: {slowest:?}", from + setups, opened.len(), known - shut.len(), unlike.len());
        assert!(keys > asked / 10 && too_many <= setups / 20, "or this proves little");
        assert!(opened.is_empty() && shut.is_empty() && unlike.is_empty(), "opened: {:#?}\nknown to be opened (`KNOWN_OPEN`), and not any more: {shut:#?}\nunlike: {:#?}", &opened[..opened.len().min(40)], &unlike[..unlike.len().min(20)]);
    }

    /// Each file in `folder`, up to so `many`.
    fn files_in(folder: &Path, many: usize, files: &mut Vec<PathBuf>) {
        for path in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
            if files.len() >= many {
                return;
            }
            if path.is_dir() { files_in(&path, many, files) } else { files.push(path) }
        }
    }

    /// Up to some files, and folders, in `dir`.
    fn some_in(dir: &Path, deep: usize, files: &mut Vec<PathBuf>, folders: &mut Vec<PathBuf>) {
        folders.push(dir.to_path_buf());
        let mut all: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        all.sort();
        for path in all {
            if files.len().max(folders.len()) > 400 {
                return;
            }
            if !path.is_dir() {
                files.push(path);
            } else if deep > 0 {
                some_in(&path, deep - 1, files, folders);
            }
        }
    }

    /// A search leaves out what a read refuses, and nothing else, however
    /// folders are mounted on one another: each file, in setups made at random
    /// but the same each time: the first so many (`PILL_TEST_MOUNT_SETUPS`),
    /// and those further on that told a search with a fault from one without.
    #[test]
    fn a_search_leaves_out_what_a_read_refuses_however_folders_are_mounted() {
        const NAME: &str = "files::never_read_by_mounts_tests::a_search_leaves_out_what_a_read_refuses_however_folders_are_mounted";
        let Some(dir) = in_machine(NAME) else { return };
        let setups: u64 = std::env::var("PILL_TEST_MOUNT_SETUPS").ok().and_then(|n| n.parse().ok()).unwrap_or(60);
        let told = [883, 1612, 1634, 1831].into_iter().filter(|&setup| setup >= setups);
        let script = format!("{OVERLAY}ovl \"$@\"");
        let run = |script: &str, args: &[&Path]| std::process::Command::new("sh").args(["-c", script, "sh"]).args(args).output().unwrap().status.success();
        let (mut asked, mut refused, mut named_too, mut left_out) = (0, 0, Vec::new(), Vec::new());
        for setup in (0..setups).chain(told) {
            let mut any = at_random(setup);
            let base = dir.join("f");
            std::fs::create_dir_all(&base).unwrap();
            assert!(run("mount -t tmpfs tmpfs \"$1\" && mkdir \"$1/disk\" && mount -t tmpfs tmpfs \"$1/disk\"", &[&base]));
            // Each mount made in all others of its folder too, or in that alone;
            // and Pill's data on an overlay, or on a plain disk.
            if any(3) == 0 {
                assert!(run("mount --make-shared \"$1\" && mount --make-shared \"$1/disk\"", &[&base]));
            }
            if any(3) == 0 {
                std::fs::create_dir(base.join("low")).unwrap();
                assert!(run(&script, &[&base.join("low"), &base.join("rw/upper"), &base.join("rw/work"), &base.join("pill")]));
            }
            let put = |path: &str, said: &str| {
                let path = base.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, said).unwrap();
            };
            let data = base.join("pill/node");
            std::fs::create_dir_all(&data).unwrap();
            for hub in ["pill/hub", "srv/hub"] {
                put(&format!("{hub}/record.db"), "record");
                put(&format!("{hub}/{HUB_AGENT_DIR}/p1/id_ed25519"), "key");
                put(&format!("{hub}/{HUB_AGENT_DIR}/p2/a/b/key"), "key");
            }
            for plain in ["work/w", "work/deep/w", "disk/x/y/d", "disk/x/d", "disk/z/d", "at/0/n/o", "at/1/n/o", "at/2/o"] {
                put(plain, "plain");
            }
            // On the hub's folder, and on what was mounted before, as often as
            // anywhere else.
            let mut near = vec![base.join("pill/hub").join(HUB_AGENT_DIR), base.join("srv/hub").join(HUB_AGENT_DIR)];
            let mut made = Vec::new();
            for _ in 0..2 + any(4) {
                let mut folders = Vec::new();
                some_in(&base, 6, &mut Vec::new(), &mut folders);
                let mut one = || if any(2) == 0 { near[any(near.len())].clone() } else { folders[any(folders.len())].clone() };
                let (from, to) = (one(), one());
                if [&base, &base.join("disk"), &base.join("pill"), &data].contains(&&to) {
                    continue;
                }
                let how = ["bind", "bind", "rbind", "overlay"][any(4)];
                let of = |which: &str| base.join("rw").join(made.len().to_string()).join(which);
                let done = if how == "overlay" { run(&script, &[&from, &of("upper"), &of("work"), &to]) } else { run(&format!("mount --{how} \"$1\" \"$2\""), &[&from, &to]) };
                if done {
                    made.push(format!("{how} {} {}", from.strip_prefix(&base).unwrap().display(), to.strip_prefix(&base).unwrap().display()));
                    near.extend([from, to]);
                }
            }
            let never = NeverSearched::of(&data, "").unwrap();
            let mut files = Vec::new();
            some_in(&base, 12, &mut files, &mut Vec::new());
            for path in &files {
                let Ok(meta) = std::fs::metadata(path) else { continue };
                let (read, held) = (names_hub_agent_keys(&data, &named(path)), never.holds(path, &meta));
                asked += 1;
                refused += usize::from(read);
                if read != held {
                    if read { &mut named_too } else { &mut left_out }.push(format!("{setup}: {} after {made:?}", path.strip_prefix(&base).unwrap().display()));
                }
            }
            // Some are mounted on the folder itself, by way of another mount of it:
            // left there, they are in every later setup.
            assert!(run("umount -l \"$1\" && while umount -l \"$1\" 2>/dev/null; do :; done", &[&base]), "{setup}: {made:?}");
        }
        println!("the first {setups} setups and those that told: {asked} files, {refused} refused by a read; of those, found by a search: {}; left out of one though a read allows them: {}", named_too.len(), left_out.len());
        assert!(refused > asked / 20 && refused < asked, "{refused} of {asked}: or this proves little");
        assert!(named_too.is_empty() && left_out.is_empty(), "found though refused: {:#?}\nleft out though allowed: {:#?}", &named_too[..named_too.len().min(20)], &left_out[..left_out.len().min(20)]);
    }

    /// Each file in `folder`, however deep.
    fn walked(folder: &Path) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path());
        entries.flat_map(|path| if path.is_dir() { walked(&path) } else { vec![path] }).collect()
    }
}

/// Quick Go-To's watch, with a watcher that only writes down what it is told
/// (`Told`), and with the system's own (`Live`).
#[cfg(test)]
mod goto_watch_tests {
    use super::{Broken, WatchedRoots, heard};
    use pill_files::goto::QuickIndex;
    use pill_files::volumes::Volumes;
    use pill_proto::wire::FindFiles;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Told {
        calls: Vec<(&'static str, PathBuf)>,
        refuse: bool,
    }

    impl notify::Watcher for Told {
        fn new<F: notify::EventHandler>(_: F, _: notify::Config) -> notify::Result<Self> {
            Ok(Told::default())
        }
        fn watch(&mut self, path: &Path, _: notify::RecursiveMode) -> notify::Result<()> {
            self.calls.push(("watch", path.to_owned()));
            if self.refuse { Err(notify::Error::generic("refused")) } else { Ok(()) }
        }
        /// As Windows answers for a watch it dropped itself.
        fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
            self.calls.push(("unwatch", path.to_owned()));
            Err(notify::Error::watch_not_found())
        }
        fn kind() -> notify::WatcherKind {
            notify::WatcherKind::NullWatcher
        }
    }

    impl Told {
        fn take(&mut self) -> Vec<(&'static str, PathBuf)> {
            std::mem::take(&mut self.calls)
        }
    }

    struct Setup {
        base: PathBuf,
        places: [PathBuf; 2],
        index: QuickIndex,
    }

    impl Setup {
        /// An index of an empty home and two project folders, walked once.
        fn new(tag: &str) -> Self {
            Self::at(std::env::temp_dir().join(format!("pill-goto-watch-{tag}-{}", std::process::id())))
        }

        /// As [`Setup::new`], all in `base`.
        fn at(base: PathBuf) -> Self {
            let _ = std::fs::remove_dir_all(&base);
            for folder in ["home", "one", "two"] {
                std::fs::create_dir_all(base.join(folder)).unwrap();
            }
            let base = pill_files::canonical(&base).unwrap();
            let index = QuickIndex::with(base.join("home"), None, Arc::new(Volumes::new()), Vec::new, 1_000);
            let setup = Setup { places: [base.join("one"), base.join("two")], base, index };
            setup.finds("");
            assert!(setup.index.settle(Duration::from_secs(10)));
            setup
        }

        fn finds(&self, name: &str) -> bool {
            let roots = self.places.iter().map(|place| place.to_string_lossy().into_owned()).collect();
            self.index.find(&FindFiles { id: "f".into(), query: name.into(), roots, ..FindFiles::default() }).hits.iter().any(|hit| hit.name == name)
        }

        /// Found well before a watched folder's timer (10 min) has it walked
        /// again, so because it was marked.
        fn found_soon(&self, name: &str) {
            let until = Instant::now() + Duration::from_secs(20);
            while !self.finds(name) {
                assert!(Instant::now() < until, "{name} is found");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }

    #[test]
    fn a_folder_whose_watch_broke_is_watched_anew_and_looked_at_again() {
        let setup = Setup::new("broke");
        let [one, two] = setup.places.clone();
        let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::default());
        roots.keep(&setup.index, &mut watcher, &broken);
        assert_eq!(watcher.take(), [("watch", one.clone()), ("watch", two.clone())]);
        roots.keep(&setup.index, &mut watcher, &broken);
        assert!(watcher.take().is_empty(), "nothing changed, nothing broke");

        // The error names the folder, as Windows's does: that one alone.
        std::fs::write(one.join("missed-one.md"), "x").unwrap();
        let error = || notify::Error::io(std::io::Error::other("the read failed"));
        heard(&setup.index, &broken, Err(error().add_path(one.clone())));
        roots.keep(&setup.index, &mut watcher, &broken);
        assert_eq!(watcher.take(), [("unwatch", one.clone()), ("watch", one.clone())]);
        setup.found_soon("missed-one.md");

        // No folder named: any of them. It can't be watched for now, so it is
        // not said to be, and is tried again until it can.
        watcher.refuse = true;
        heard(&setup.index, &broken, Err(error()));
        roots.keep(&setup.index, &mut watcher, &broken);
        assert!(roots.watched.is_empty(), "{:?}", roots.watched);
        assert_eq!(roots.lost.len(), 2, "{:?}", roots.lost);
        watcher.refuse = false;
        watcher.take();
        std::fs::write(two.join("missed-two.md"), "x").unwrap();
        roots.keep(&setup.index, &mut watcher, &broken);
        assert_eq!(watcher.take(), [("watch", one.clone()), ("watch", two.clone())]);
        assert_eq!((roots.watched.len(), roots.lost.len()), (2, 0));
        setup.found_soon("missed-two.md");
    }

    #[test]
    fn a_rescan_with_a_folder_or_with_none_is_heard() {
        let setup = Setup::new("rescan");
        let [one, two] = setup.places.clone();
        let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::default());
        roots.keep(&setup.index, &mut watcher, &broken);
        let rescan = || notify::Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan);
        std::fs::write(one.join("under-a-folder.md"), "x").unwrap();
        heard(&setup.index, &broken, Ok(rescan().add_path(one.clone())));
        setup.found_soon("under-a-folder.md");
        std::fs::write(two.join("nowhere-named.md"), "x").unwrap();
        heard(&setup.index, &broken, Ok(rescan()));
        setup.found_soon("nowhere-named.md");
        assert!(broken.held().failed.is_empty() && broken.held().removed.is_empty(), "a rescan breaks no watch");
    }

    fn removed(path: &Path) -> notify::Result<notify::Event> {
        Ok(notify::Event::new(notify::EventKind::Remove(notify::event::RemoveKind::Folder)).add_path(path.to_owned()))
    }

    /// Windows drops the watch of a removed folder with a removal, not an
    /// error: made again before anyone looked, it is watched anew.
    #[test]
    fn a_watched_folder_removed_and_made_again_is_watched_anew() {
        let setup = Setup::new("removed");
        let [one, two] = setup.places.clone();
        let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::new(true));
        roots.keep(&setup.index, &mut watcher, &broken);
        watcher.take();

        // What is removed in a watched folder ends no watch.
        heard(&setup.index, &broken, removed(&one.join("sub")));
        assert!(broken.held().removed.is_empty());
        roots.keep(&setup.index, &mut watcher, &broken);
        assert!(watcher.take().is_empty());

        std::fs::remove_dir_all(&one).unwrap();
        heard(&setup.index, &broken, removed(&one));
        std::fs::create_dir(&one).unwrap();
        std::fs::write(one.join("made-again.md"), "x").unwrap();
        roots.keep(&setup.index, &mut watcher, &broken);
        assert_eq!(watcher.take(), [("unwatch", one.clone()), ("watch", one.clone())], "that one alone, not {}", two.display());
        setup.found_soon("made-again.md");
        roots.keep(&setup.index, &mut watcher, &broken);
        assert!(watcher.take().is_empty(), "once");
    }

    /// Still gone, it is no longer said to be watched (so it is on its short
    /// timer), and is tried once each time until it is back.
    #[test]
    fn a_watched_folder_that_stays_gone_is_not_said_to_be_watched() {
        let setup = Setup::new("gone");
        let [one, two] = setup.places.clone();
        let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::new(true));
        roots.keep(&setup.index, &mut watcher, &broken);
        watcher.take();
        watcher.refuse = true;
        heard(&setup.index, &broken, removed(&one));
        for calls in [vec![("unwatch", one.clone()), ("watch", one.clone())], vec![("watch", one.clone())], vec![("watch", one.clone())]] {
            roots.keep(&setup.index, &mut watcher, &broken);
            assert_eq!(watcher.take(), calls);
            assert_eq!(roots.watched.iter().collect::<Vec<_>>(), [&two]);
            assert_eq!(broken.held().watched.iter().collect::<Vec<_>>(), [&two]);
            assert_eq!((roots.lost.as_slice(), roots.refused.iter().collect::<Vec<_>>()), ([one.clone()].as_slice(), vec![&one]));
        }
        watcher.refuse = false;
        std::fs::write(one.join("missed.md"), "x").unwrap();
        roots.keep(&setup.index, &mut watcher, &broken);
        assert_eq!((roots.watched.len(), roots.lost.len(), roots.refused.len()), (2, 0, 0));
        setup.found_soon("missed.md");
    }

    /// The threads' folder in a project's: removing it leaves the project's
    /// watch, and removing the project's folder ends both.
    #[test]
    fn a_removed_folder_ends_the_watches_in_it_alone() {
        let mut setup = Setup::new("nested");
        let outer = setup.places[0].clone();
        let inner = outer.join("threads");
        std::fs::create_dir(&inner).unwrap();
        let threads = Arc::new(pill_files::recent::ThreadCache::new(inner.clone()));
        setup.index = QuickIndex::with(setup.base.join("home"), Some(threads), Arc::new(Volumes::new()), Vec::new, 1_000);
        setup.finds("");
        assert!(setup.index.settle(Duration::from_secs(10)));
        let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::new(true));
        roots.keep(&setup.index, &mut watcher, &broken);
        assert!(roots.watched.contains(&inner) && roots.watched.contains(&outer), "{:?}", roots.watched);
        watcher.take();
        heard(&setup.index, &broken, removed(&inner));
        roots.keep(&setup.index, &mut watcher, &broken);
        assert_eq!(watcher.take(), [("unwatch", inner.clone()), ("watch", inner.clone())]);
        heard(&setup.index, &broken, removed(&outer));
        roots.keep(&setup.index, &mut watcher, &broken);
        assert_eq!(watcher.take().iter().filter(|(call, _)| *call == "watch").count(), 2);
    }

    /// Windows says nothing of a watched folder that is moved: the look at
    /// each root does, whether another is there by then or not.
    #[test]
    fn a_watched_folder_moved_and_made_again_is_watched_anew() {
        for looked_between in [false, true] {
            let setup = Setup::new("moved");
            let [one, two] = setup.places.clone();
            let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::new(true));
            roots.keep(&setup.index, &mut watcher, &broken);
            watcher.take();
            std::fs::write(one.join("inside.md"), "x").unwrap();
            roots.keep(&setup.index, &mut watcher, &broken);
            assert!(watcher.take().is_empty(), "what is in it is not the folder");

            std::fs::rename(&one, setup.base.join("bin")).unwrap();
            if looked_between {
                // The moved folder is let go at once, and nothing is there to
                // watch: no longer said to be watched, and tried each time.
                roots.keep(&setup.index, &mut watcher, &broken);
                assert_eq!(watcher.take(), [("unwatch", one.clone())]);
                roots.keep(&setup.index, &mut watcher, &broken);
                assert!(watcher.take().is_empty());
                assert_eq!(roots.watched.iter().collect::<Vec<_>>(), [&two]);
                assert_eq!(roots.watched_ids.keys().collect::<Vec<_>>(), [&two]);
                assert_eq!(broken.held().watched.iter().collect::<Vec<_>>(), [&two]);
                assert_eq!(roots.lost.iter().collect::<Vec<_>>(), [&one]);
            }
            std::fs::create_dir(&one).unwrap();
            std::fs::write(one.join("made-again.md"), "x").unwrap();
            roots.keep(&setup.index, &mut watcher, &broken);
            let anew = [("unwatch", one.clone()), ("watch", one.clone())];
            assert_eq!(watcher.take(), anew[usize::from(looked_between)..], "that one alone");
            assert_eq!((roots.watched.len(), roots.watched_ids.len(), roots.lost.len()), (2, 2, 0));
            setup.found_soon("made-again.md");
            roots.keep(&setup.index, &mut watcher, &broken);
            assert!(watcher.take().is_empty(), "once");
        }
    }

    /// A file in the folder's place could be watched, but is no folder; the
    /// folder restored is watched as before.
    #[test]
    fn a_watched_folder_replaced_by_a_file_waits_for_a_folder() {
        let setup = Setup::new("file");
        let one = setup.places[0].clone();
        let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::new(true));
        roots.keep(&setup.index, &mut watcher, &broken);
        watcher.take();
        std::fs::rename(&one, setup.base.join("bin")).unwrap();
        std::fs::write(&one, "a file").unwrap();
        roots.keep(&setup.index, &mut watcher, &broken);
        roots.keep(&setup.index, &mut watcher, &broken);
        assert_eq!(watcher.take(), [("unwatch", one.clone())]);
        assert!(!roots.watched.contains(&one) && roots.refused.contains(&one));
        std::fs::remove_file(&one).unwrap();
        std::fs::rename(setup.base.join("bin"), &one).unwrap();
        roots.keep(&setup.index, &mut watcher, &broken);
        assert_eq!(watcher.take(), [("watch", one.clone())]);
        assert!(roots.watched.contains(&one) && roots.refused.is_empty() && roots.lost.is_empty());
    }

    /// A look that fails (here a link that leads to itself) breaks no watch.
    #[cfg(unix)]
    #[test]
    fn a_look_that_fails_breaks_no_watch() {
        let setup = Setup::new("unknown");
        let one = setup.places[0].clone();
        let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::new(true));
        roots.keep(&setup.index, &mut watcher, &broken);
        watcher.take();
        std::fs::rename(&one, setup.base.join("bin")).unwrap();
        std::os::unix::fs::symlink(&one, &one).unwrap();
        roots.keep(&setup.index, &mut watcher, &broken);
        assert!(watcher.take().is_empty());
        assert_eq!(roots.watched.len(), 2);
    }

    /// Where a watch outlives its folder no root is looked at.
    #[test]
    fn a_move_breaks_no_watch_that_outlives_its_folder() {
        let setup = Setup::new("moved-outlives");
        let one = setup.places[0].clone();
        let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::new(false));
        roots.keep(&setup.index, &mut watcher, &broken);
        watcher.take();
        std::fs::rename(&one, setup.base.join("bin")).unwrap();
        roots.keep(&setup.index, &mut watcher, &broken);
        std::fs::create_dir(&one).unwrap();
        roots.keep(&setup.index, &mut watcher, &broken);
        assert!(watcher.take().is_empty());
        assert!(roots.watched_ids.is_empty());
        assert_eq!(roots.watched.len(), 2);
    }

    /// macOS watches the path, whatever is there: a removal there must not
    /// restart its stream.
    #[test]
    fn a_removal_breaks_no_watch_that_outlives_its_folder() {
        let setup = Setup::new("outlives");
        let (mut watcher, mut roots, broken) = (Told::default(), WatchedRoots::default(), Broken::new(false));
        roots.keep(&setup.index, &mut watcher, &broken);
        watcher.take();
        heard(&setup.index, &broken, removed(&setup.places[0]));
        roots.keep(&setup.index, &mut watcher, &broken);
        assert!(watcher.take().is_empty());
        assert_eq!(roots.watched.len(), 2);
    }

    /// The system's own watcher, as [`super::watch`] makes it, with
    /// [`WatchedRoots::keep`] called by hand: what is found between two calls,
    /// the watcher itself said. Not on macOS, where no watch ends with its
    /// folder.
    #[cfg(not(target_os = "macos"))]
    struct Live {
        watcher: notify::RecommendedWatcher,
        roots: WatchedRoots,
        broken: Arc<Broken>,
        /// Every path the watcher named.
        named: Arc<std::sync::Mutex<Vec<PathBuf>>>,
        /// When [`Live::resolved_now`] last asked which folders there are.
        resolved: Instant,
    }

    #[cfg(not(target_os = "macos"))]
    impl Live {
        fn new(setup: &Setup) -> Self {
            let (broken, named) = (Arc::new(Broken::new(true)), Arc::<std::sync::Mutex<Vec<PathBuf>>>::default());
            let (index, breaking, naming) = (setup.index.clone(), broken.clone(), named.clone());
            let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                // inotify tells of reads too, which Windows does not: the index's
                // own walk would mark its folder again, for ever.
                if event.as_ref().is_ok_and(|event| matches!(event.kind, notify::EventKind::Access(_))) {
                    return;
                }
                if let Ok(event) = &event {
                    naming.lock().unwrap().extend(event.paths.iter().cloned());
                }
                heard(&index, &breaking, event);
            })
            .unwrap();
            let mut live = Live { watcher, roots: WatchedRoots::default(), broken, named, resolved: Instant::now() };
            live.keep(setup);
            live.quiet(setup);
            live.watches(&setup.places.each_ref().map(PathBuf::as_path));
            live
        }

        fn keep(&mut self, setup: &Setup) {
            self.roots.keep(&setup.index, &mut self.watcher, &self.broken);
        }

        /// `roots` alone are watched, as is said and by the watcher itself.
        fn watches(&self, roots: &[&Path]) {
            use notify::Watcher;
            assert_eq!(self.roots.watched, roots, "{}", self.since_resolved());
            assert_eq!(self.watcher.watched_paths().unwrap().len(), roots.len());
        }

        /// Waits until the index has walked all it was told of and the watcher
        /// has named nothing for a while, then forgets what it did.
        fn quiet(&self, setup: &Setup) {
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                self.named.lock().unwrap().clear();
                std::thread::sleep(Duration::from_millis(300));
                if setup.index.settle(Duration::from_secs(10)) && self.named.lock().unwrap().is_empty() {
                    return;
                }
                assert!(Instant::now() < until, "still told of {:?}", self.named.lock().unwrap());
            }
        }

        /// To call before a folder goes: the index keeps for 30 s which folders
        /// there are, so from now it holds on to one that goes for as long as a
        /// test needs.
        fn resolved_now(&mut self, setup: &Setup) {
            self.resolved = Instant::now();
            setup.index.find(&FindFiles { id: "f".into(), fresh: true, ..FindFiles::default() });
            self.quiet(setup);
        }

        /// For a failed check of a folder that went: whether the test was only
        /// too slow, as a slow Recycle Bin makes it.
        fn since_resolved(&self) -> String {
            let secs = self.resolved.elapsed().as_secs_f32();
            format!("{secs:.1} s after the folders were resolved: past 30 s (`RESOLVE_KEPT`) the index drops one that went, and this fails for being slow")
        }

        /// A file written in `root` now, with no [`Live::keep`] after it, is found
        /// because the watcher named it.
        fn hears(&self, setup: &Setup, root: &Path, name: &str) {
            self.quiet(setup);
            let file = root.join(name);
            std::fs::write(&file, "x").unwrap();
            setup.found_soon(name);
            assert!(self.named.lock().unwrap().contains(&file), "{name} was found, but not because it was heard");
        }

        /// A file written in `folder`, watched no more, is neither told of nor
        /// found.
        fn is_deaf_to(&self, setup: &Setup, folder: &Path, name: &str) {
            self.quiet(setup);
            std::fs::write(folder.join(name), "x").unwrap();
            std::thread::sleep(Duration::from_millis(500));
            assert!(self.named.lock().unwrap().is_empty(), "{:?}", self.named.lock().unwrap());
            assert!(!setup.finds(name));
        }

        /// `root`, removed or moved, is neither watched nor said to be, however
        /// often it is tried.
        fn is_gone(&mut self, setup: &Setup, root: &Path, other: &Path) {
            for _ in 0..2 {
                self.keep(setup);
                self.watches(&[other]);
                assert_eq!(self.roots.lost, [root], "{}", self.since_resolved());
                assert!(self.roots.refused.iter().eq([root]));
            }
        }

        /// `root` is made again: a file in it before it is watched is found by the
        /// look that follows, one after by the watcher.
        fn is_back(&mut self, setup: &Setup, root: &Path, other: &Path) {
            std::fs::create_dir(root).unwrap();
            std::fs::write(root.join("made-again.md"), "x").unwrap();
            self.keep(setup);
            self.watches(&[other, root]);
            assert!(self.roots.lost.is_empty() && self.roots.refused.is_empty());
            setup.found_soon("made-again.md");
            self.hears(setup, root, "after.md");
        }
    }

    /// [`a_watched_folder_moved_and_made_again_is_watched_anew`], heard by the
    /// system's own watcher.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_live_watch_leaves_a_moved_folder_for_the_one_in_its_place() {
        for looked_between in [false, true] {
            let setup = Setup::new("live-moved");
            let ([one, two], bin) = (setup.places.clone(), setup.base.join("bin"));
            let mut live = Live::new(&setup);
            live.hears(&setup, &one, "before.md");
            live.resolved_now(&setup);
            std::fs::rename(&one, &bin).unwrap();
            if looked_between {
                live.is_gone(&setup, &one, &two);
                live.is_deaf_to(&setup, &bin, "stale-between.md");
                live.hears(&setup, &two, "sibling-between.md");
            }
            live.is_back(&setup, &one, &two);
            live.is_deaf_to(&setup, &bin, "stale.md");
            live.hears(&setup, &two, "sibling.md");
        }
    }

    /// The system says itself that a watched folder was removed, empty or not.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_live_watch_comes_back_with_a_removed_folder() {
        for empty in [true, false] {
            let setup = Setup::new("live-removed");
            let [one, two] = setup.places.clone();
            let mut live = Live::new(&setup);
            if !empty {
                std::fs::create_dir(one.join("deep")).unwrap();
                std::fs::write(one.join("deep/inside.md"), "x").unwrap();
            }
            live.resolved_now(&setup);
            if empty {
                std::fs::remove_dir(&one).unwrap();
            } else {
                std::fs::remove_dir_all(&one).unwrap();
            }
            let until = Instant::now() + Duration::from_secs(20);
            while !live.broken.held().removed.contains(&one) {
                assert!(Instant::now() < until, "the removal is told");
                std::thread::sleep(Duration::from_millis(5));
            }
            live.is_gone(&setup, &one, &two);
            live.is_back(&setup, &one, &two);
            live.hears(&setup, &two, "sibling.md");
        }
    }

    /// A fatal error, which names a folder or none: what was missed is looked
    /// for, and what comes after is heard.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_live_watch_that_ended_with_an_error_is_put_back() {
        use notify::Watcher;
        for named in [true, false] {
            let setup = Setup::new("live-error");
            let [one, two] = setup.places.clone();
            let mut live = Live::new(&setup);
            let ended = if named { vec![&one] } else { vec![&one, &two] };
            for root in &ended {
                // As Windows does: the system lets go of the watch, then says so.
                live.watcher.unwatch(root).unwrap();
                live.is_deaf_to(&setup, root, "missed.md");
                std::fs::remove_file(root.join("missed.md")).unwrap();
            }
            for (nth, root) in ended.iter().enumerate() {
                std::fs::write(root.join(format!("missed-{nth}.md")), "x").unwrap();
            }
            let error = notify::Error::io(std::io::Error::other("the read failed"));
            heard(&setup.index, &live.broken, Err(if named { error.add_path(one.clone()) } else { error }));
            live.keep(&setup);
            live.watches(&if named { [&*two, &*one] } else { [&*one, &*two] });
            assert!(live.roots.lost.is_empty());
            for nth in 0..ended.len() {
                setup.found_soon(&format!("missed-{nth}.md"));
            }
            live.hears(&setup, &one, "after-one.md");
            live.hears(&setup, &two, "after-two.md");
        }
    }

    /// Explorer's Delete on a watched folder: it is found gone, nothing of it in
    /// the bin is told of, and the one made in its place is heard.
    #[cfg(windows)]
    #[ignore = "sends a folder to the Recycle Bin: needs a signed-in desktop session"]
    #[test]
    fn win_recycle_bin_node_files() {
        // Before the watcher, so that is let go before the bin is cleared.
        let mut bin = crate::watch::recycle_bin::RecycleBin::new("node-files");
        let setup = Setup::at(bin.base().join("goto"));
        let [one, two] = setup.places.clone();
        std::fs::write(one.join("seed.md"), "x").unwrap();
        let mut live = Live::new(&setup);
        live.hears(&setup, &one, "before.md");
        live.resolved_now(&setup);
        let recycled = bin.recycle(&one);
        // Windows says nothing of it: the look at each root does.
        live.is_gone(&setup, &one, &two);
        live.is_deaf_to(&setup, &recycled, "stale-between.md");
        live.is_back(&setup, &one, &two);
        live.is_deaf_to(&setup, &recycled, "stale.md");
        live.hears(&setup, &two, "sibling.md");
        drop(live);
        drop(setup);
        bin.clear();
    }
}
