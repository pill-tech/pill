//! Files on the node's machine, for the hub: a folder listed, a file read,
//! a folder searched, the machine's volumes, Quick Go-To and what changed
//! lately (`pill-files`). Each is done off the line of orders and
//! answered under its own id. A search's matches go back in frames of up to
//! [`BATCH`] matches, at most every [`GATHER`], until it ends or is stopped.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pill_files::goto::QuickIndex;
#[cfg(not(target_os = "linux"))]
use pill_files::goto::RootKind;
use pill_files::recent::ThreadCache;
use pill_files::volumes::Volumes;
use pill_proto::wire::{HubFrame, ListVolumes, NodeFrame, SearchEnd, SearchFound, VolumesPage};

use crate::node::Node;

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
/// A folder that cannot be watched is looked at on a timer instead. On
/// Linux there is no such watch: inotify wants one watch per folder, so
/// the index looks again on its own, threads' folders each only when their
/// folders' times changed.
#[cfg(not(target_os = "linux"))]
fn watch(index: QuickIndex) {
    use notify::Watcher;
    let marking = index.clone();
    let made = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event {
            for path in &event.paths {
                marking.mark_dirty(path);
            }
        }
    });
    let mut watcher = match made {
        Ok(watcher) => watcher,
        Err(err) => {
            tracing::warn!(error = %err, "Quick Go-To's folders can't be watched: they are looked at again every few seconds instead");
            return;
        }
    };
    let started = std::thread::Builder::new().name("pill-goto-watch".into()).spawn(move || {
        let mut watched: Vec<std::path::PathBuf> = Vec::new();
        loop {
            let wanted: Vec<std::path::PathBuf> = index.roots().into_iter().filter(|root| matches!(root.kind, RootKind::Place | RootKind::Threads)).map(|root| root.path).collect();
            for gone in watched.iter().filter(|root| !wanted.contains(root)) {
                let _ = watcher.unwatch(gone);
            }
            let mut now: Vec<std::path::PathBuf> = watched.iter().filter(|root| wanted.contains(root)).cloned().collect();
            for new in wanted.iter().filter(|root| !watched.contains(root)) {
                match watcher.watch(new, notify::RecursiveMode::Recursive) {
                    Ok(()) => now.push(new.clone()),
                    Err(err) => tracing::warn!(folder = %new.display(), error = %err, "a folder Quick Go-To indexes can't be watched: it is looked at again every few seconds instead"),
                }
            }
            if now != watched {
                index.set_watched(now.clone());
                watched = now;
            }
            std::thread::sleep(WATCH_EVERY);
        }
    });
    if let Err(err) = started {
        tracing::warn!(error = %err, "Quick Go-To's watch could not start");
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
            let listing = move || {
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
                        pill_files::list_in(&order, Some(&threads))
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
                // The host proof is this machine's own screen's alone
                // (Ruling 44): never read for anyone, by path or link.
                if crate::integrations::names_host_proof(&data, &order.path) {
                    return pill_proto::wire::FilePiece { id: order.id.clone(), error: Some(crate::integrations::HOST_PROOF_UNREADABLE.to_owned()), ..Default::default() };
                }
                // Nor the hub's keys for its projects' Agent-Managed
                // servers, on the hub's own machine.
                if names_hub_agent_keys(&data, &order.path) {
                    return pill_proto::wire::FilePiece { id: order.id.clone(), error: Some(HUB_AGENT_KEYS_UNREADABLE.to_owned()), ..Default::default() };
                }
                let walls = agent_walls(&data, key_file.as_deref(), order.allowed_threads.as_deref());
                let (mut piece, failed) = pill_files::with_failure(|| if order.unrestricted { pill_files::read_unrestricted_walled(&order, walls.as_ref()) } else { pill_files::read_in_walled(&order, own.as_deref(), Some(&threads), walls.as_ref()) });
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

/// Whether a file a search came to is this node's host proof: by its name
/// in the integrations folder, or by what it is (a hard link elsewhere).
/// Never read through Pill ([`crate::integrations::names_host_proof`]).
fn host_proof_at(data: &std::path::Path, path: &std::path::Path, meta: &std::fs::Metadata) -> bool {
    let named = path.file_name().map(|name| name.to_string_lossy()).is_some_and(|name| name == crate::integrations::HOST_PROOF || name.starts_with(&format!(".{}.", crate::integrations::HOST_PROOF)));
    if named && crate::integrations::names_host_proof(data, &path.to_string_lossy()) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() > 1 {
            return std::fs::metadata(data.join(crate::integrations::DIR).join(crate::integrations::HOST_PROOF)).is_ok_and(|proof| (proof.dev(), proof.ino()) == (meta.dev(), meta.ino()));
        }
    }
    #[cfg(not(unix))]
    let _ = meta;
    false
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
    for root in crate::drive::pill_data_roots(data, data) {
        for project in std::fs::read_dir(root.join(HUB_AGENT_DIR)).into_iter().flatten().flatten() {
            never.push(project.path());
            never.extend(std::fs::read_dir(project.path()).into_iter().flatten().flatten().map(|key| key.path()));
        }
    }
    // Deeper in the node's data, by another name alone: the integrations'
    // kept secrets and sign-ins, the harnesses' homes, the versions kept of
    // files, and other threads' own folders (a member's change is held off
    // none of those: they are his).
    let integrations = data.join(crate::integrations::DIR);
    let folders = vec![data.join("homes"), integrations.join(crate::integrations::PROFILES), data.join(crate::file_write::HISTORY_FOLDER)];
    let walls = agent_walls(data, key_file, Some(allowed.unwrap_or_default()))?
        .with_secret_files(&never)
        .with_nested(vec![integrations.join(crate::integrations::SECRETS)], folders, vec![data.join("threads")], OVERLAYS_APART.iter().map(|apart| data.join(apart)).collect(), allowed.is_some());
    Some(if allowed.is_some() { walls } else { walls.without_host_vaults() })
}

/// Every folder of Pill's own data on this machine beside the node's
/// (`data`): a hub's kept beside it, the `.pill` folder holding both,
/// `PILL_HUB_DATA`, the system's places ([`crate::drive::pill_data_roots`]),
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
    let raw = path.trim();
    let raw = raw.strip_prefix("file://").unwrap_or(raw);
    let expanded = pill_files::expand(raw);
    let real = std::fs::canonicalize(&expanded).ok().or_else(|| {
        let parent = std::fs::canonicalize(expanded.parent()?).ok()?;
        Some(parent.join(expanded.file_name()?))
    });
    let roots = crate::drive::pill_data_roots(data, data);
    let dirs: Vec<std::path::PathBuf> = roots.iter().map(|root| root.join(HUB_AGENT_DIR)).collect();
    // The folder's name in any case: a case-blind disk (macOS, Windows)
    // opens `Agent_Managed` as the same folder.
    let is_agent_dir = |name: &std::ffi::OsStr| name.to_str().is_some_and(|name| name.eq_ignore_ascii_case(HUB_AGENT_DIR));
    // As written, its `..` taken back: a hub's folder wherever it is.
    let as_written = lexical(&expanded);
    for seen in [Some(&as_written), real.as_ref()].into_iter().flatten() {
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
            let same = |file: &std::path::Path| std::fs::metadata(file).is_ok_and(|kept| (kept.dev(), kept.ino()) == (asked.dev(), asked.ino()));
            for dir in &dirs {
                let Ok(projects) = std::fs::read_dir(dir) else { continue };
                for project in projects.flatten() {
                    if ["id_ed25519", "id_ed25519.pub"].iter().any(|key| same(&project.path().join(key))) {
                        return true;
                    }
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
                    if ["id_ed25519", "id_ed25519.pub"].iter().any(|key| same(&project.path().join(key))) {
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
            let passed = |path: &std::path::Path, meta: &std::fs::Metadata| host_proof_at(&data, path, meta);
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
