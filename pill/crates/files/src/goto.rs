//! Quick Go-To: any file or folder on a node, found by a few letters of its
//! name or path in milliseconds.
//!
//! The index is held in memory, one segment per root: the home folder,
//! each ready external, USB or removable volume, the folders the hub says
//! projects work in, iCloud Drive and the cloud storage folders macOS keeps
//! under `~/Library`, and threads' own folders on the node.
//!
//! A query never touches the disk for the index: it notes what it needs
//! (the project folders named, a fresh look) and answers at once from what
//! is held, `indexing` while a walk goes. Everything else is a planner's,
//! on a thread of its own: resolving roots, walking them (each on a thread
//! of its own, breadth first, published a chunk at a time), and looking
//! again: threads' folders each only when it changed ([`ThreadCache`]),
//! project folders when the node's watcher says so (every ten seconds where
//! no watcher covers them), Home and volumes every minute, and only while
//! someone asks. Only a query that names a path looks at the disk, on a
//! worker held to [`JUMP_WAIT`]: a share that does not answer never holds a
//! keystroke up.
//!
//! At most [`ENTRIES_MOST`] entries in all: each root has a fixed share,
//! worked out from what the roots held when last walked whole, so no root
//! takes more than its share and none flips between two. One cut short is
//! said to be (`partial`). Version control, build output and caches are
//! never walked into; anything that holds secrets ([`crate::denied`],
//! [`crate::recent::secret_name`]) is never indexed nor said, whatever a
//! query asks; dot names are indexed but given only when asked.
//!
//! Ranking is a pure function of the query, the hit's name, path, kind and
//! time ([`score`]), from 0 to [`SCORE_MOST`], so hits from several machines
//! can be merged. Match positions are UTF-16 code-unit indices, as
//! JavaScript indexes a string: the first unit of each matched character.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

use pill_proto::wire::{FilesFound, FindFiles};
use pill_proto::{FindHit, FindKind, HitKind, HitVia, JumpStatus, PathJump, RecentFile, VolumeIndexState, VolumeKind, VolumeStatus, FIND_LIMIT, FIND_LIMIT_MOST, SCORE_MOST};

use crate::recent::{pruned, secret_name, ThreadCache, PRUNED_PATHS, THREADS_SCANNED, TOTAL_SCAN};
use crate::volumes::{Inflight, Volumes, HOME_ID};

/// The most entries indexed in all.
pub const ENTRIES_MOST: usize = 250_000;
/// Entries a chunk holds before it is published.
const CHUNK: usize = 4_096;
/// The most entries read from one folder.
const PER_DIR_MOST: usize = 50_000;
/// The most project folders indexed beside Home and the volumes.
const PLACES_MOST: usize = 64;
/// A project folder no query named for this long is let go.
const PLACE_KEPT: Duration = Duration::from_secs(10 * 60);
/// Roots are looked at again on their own only while someone asked in this
/// long; the index rests when no one does.
const IN_USE: Duration = Duration::from_secs(10 * 60);
/// How often the planner looks at what is due, while in use.
const TICK: Duration = Duration::from_secs(1);
/// The longest query, in characters.
const QUERY_CHARS_MOST: usize = 512;
/// The most entries of one folder looked at for a path a query names.
const JUMP_LISTED_MOST: usize = 5_000;
/// How long a path a query names is looked at before it is said not to
/// answer; and how many such looks may go at once.
pub const JUMP_WAIT: Duration = Duration::from_millis(300);
const JUMPS_MOST: usize = 4;
/// How long a project folder is resolved before it is passed over this time.
const RESOLVE_WAIT: Duration = Duration::from_millis(500);
/// How long the roots resolved are kept, nothing named changing.
const RESOLVE_KEPT: Duration = Duration::from_secs(30);
/// Folders at the top of a home never walked into (listed, not entered):
/// the system's and apps' own, huge and of no one's making.
const HOME_SHALLOW: &[&str] = &["Library", "AppData"];
/// iCloud Drive, under `~/Library`: indexed as a root of its own.
const ICLOUD_DRIVE: &[&str] = &["Library", "Mobile Documents", "com~apple~CloudDocs"];
/// The folder macOS keeps cloud storage in (Dropbox, OneDrive, Google
/// Drive, Box...): each folder in it a root of its own.
const CLOUD_STORAGE: &[&str] = &["Library", "CloudStorage"];

/// What a root is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RootKind {
    Home,
    Volume,
    Place,
    /// iCloud Drive or a cloud storage folder under `~/Library`.
    Cloud,
    Threads,
}

impl RootKind {
    /// How long a segment is good for before it is looked at again, while
    /// the index is in use: threads' folders are checked often (each looked
    /// at again only when it changed); a project folder the node's watcher
    /// covers waits for the watcher to say so.
    fn ttl(self, watched: bool) -> Duration {
        match self {
            RootKind::Threads if watched => Duration::from_secs(60),
            RootKind::Threads => Duration::from_secs(3),
            RootKind::Place if watched => Duration::from_secs(10 * 60),
            RootKind::Place => Duration::from_secs(10),
            RootKind::Home | RootKind::Volume | RootKind::Cloud => Duration::from_secs(60),
        }
    }

    /// How soon after its last walk a root the watcher marked is walked again.
    fn gap(self) -> Duration {
        match self {
            RootKind::Threads => Duration::from_secs(1),
            RootKind::Place | RootKind::Cloud => Duration::from_secs(2),
            RootKind::Home | RootKind::Volume => Duration::from_secs(15),
        }
    }
}

/// One folder indexed whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub kind: RootKind,
    pub path: PathBuf,
    pub volume_id: Option<String>,
}

// --- what is held --------------------------------------------------------------------

const FOLDER: u8 = 1;
const HIDDEN: u8 = 2;
const NO_TIME: i64 = i64::MIN;

/// One entry: its path is a slice of its chunk's text.
#[derive(Clone, Copy, Debug)]
struct Entry {
    off: u32,
    len: u32,
    /// Where its name starts in its path, in bytes.
    name: u32,
    mask: u64,
    size: u64,
    modified: i64,
    flags: u8,
}

#[derive(Default)]
struct Chunk {
    text: String,
    entries: Vec<Entry>,
}

impl Chunk {
    fn path(&self, entry: &Entry) -> &str {
        &self.text[entry.off as usize..(entry.off + entry.len) as usize]
    }
}

/// One root's entries, as walked once.
struct Segment {
    root: Root,
    chunks: RwLock<Vec<Arc<Chunk>>>,
    done: AtomicBool,
    truncated: AtomicBool,
    count: AtomicUsize,
    started: Instant,
    /// When its walk ended (ms since the epoch), 0 while it goes.
    finished_at: AtomicI64,
}

impl Segment {
    fn new(root: Root) -> Self {
        Segment { root, chunks: RwLock::new(Vec::new()), done: AtomicBool::new(false), truncated: AtomicBool::new(false), count: AtomicUsize::new(0), started: Instant::now(), finished_at: AtomicI64::new(0) }
    }

    fn chunks(&self) -> Vec<Arc<Chunk>> {
        self.chunks.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }
}

/// Fills a segment a chunk at a time, up to its share.
struct Filler<'a> {
    segment: &'a Segment,
    chunk: Chunk,
    budget: usize,
    count: usize,
}

impl<'a> Filler<'a> {
    fn new(segment: &'a Segment, budget: usize) -> Self {
        Filler { segment, chunk: Chunk::default(), budget, count: 0 }
    }

    /// One entry; false once the share is spent (the segment is cut short).
    fn push(&mut self, path: &str, name_at: usize, folder: bool, hidden: bool, size: u64, modified: Option<i64>) -> bool {
        if self.count >= self.budget {
            self.segment.truncated.store(true, Ordering::Release);
            return false;
        }
        let off = self.chunk.text.len();
        self.chunk.text.push_str(path);
        let flags = if folder { FOLDER } else { 0 } | if hidden { HIDDEN } else { 0 };
        self.chunk.entries.push(Entry { off: off as u32, len: path.len() as u32, name: name_at as u32, mask: mask_of(path.as_bytes()), size, modified: modified.unwrap_or(NO_TIME), flags });
        self.count += 1;
        if self.chunk.entries.len() >= CHUNK {
            self.publish();
        }
        true
    }

    fn publish(&mut self) {
        if self.chunk.entries.is_empty() {
            return;
        }
        let chunk = Arc::new(std::mem::take(&mut self.chunk));
        self.segment.chunks.write().unwrap_or_else(std::sync::PoisonError::into_inner).push(chunk);
        self.segment.count.store(self.count, Ordering::Release);
    }

    fn finish(mut self) {
        self.publish();
        self.segment.count.store(self.count, Ordering::Release);
        self.segment.finished_at.store(crate::now_millis(), Ordering::Release);
        self.segment.done.store(true, Ordering::Release);
    }
}

/// A root and the segments it has: the last whole one, and the one being
/// walked.
struct Slot {
    root: Root,
    current: Option<Arc<Segment>>,
    next: Option<Arc<Segment>>,
    /// The watcher said something changed in it.
    dirty: bool,
    /// A query asked for it fresh.
    force: bool,
    /// How many entries it held when last walked whole; none when cut
    /// short, or never walked: what its share is worked out from.
    demand: Option<usize>,
}

impl Slot {
    fn new(root: Root) -> Self {
        Slot { root, current: None, next: None, dirty: false, force: false, demand: None }
    }

    fn due(&self, watched: bool, in_use: bool) -> bool {
        if self.next.is_some() {
            return false;
        }
        let Some(current) = &self.current else { return true };
        let age = current.started.elapsed();
        self.force || (in_use && age > self.root.kind.ttl(watched)) || (self.dirty && age >= self.root.kind.gap())
    }

    /// The segment a query reads: the last whole one, else the one going.
    fn readable(&self) -> Option<Arc<Segment>> {
        self.current.clone().or_else(|| self.next.clone())
    }
}

struct State {
    slots: Vec<Slot>,
    /// Project folders queries named, with when each was named last.
    places: HashMap<String, Instant>,
    /// Roots the node's watcher covers: no need to look at them on a timer.
    watched: HashSet<PathBuf>,
    /// When a query or a look last asked: the index rests after [`IN_USE`].
    used: Instant,
    /// A fresh look was asked for and not planned yet.
    fresh: bool,
    /// How many times the planner was asked to plan, and has planned.
    nudged: u64,
    planned: u64,
}

type VolumeRoots = Box<dyn Fn() -> Vec<Root> + Send + Sync>;

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    home: PathBuf,
    threads: Option<Arc<ThreadCache>>,
    volumes: Arc<Volumes>,
    volume_roots: VolumeRoots,
    cap: usize,
    /// Looks at the disk that may not answer, one at a time for each path:
    /// project folders resolved, and paths queries name, each apart so a
    /// path typed never holds a project folder's look up.
    probes: Arc<Inflight>,
    jump_probes: Arc<Inflight>,
    jumps: AtomicUsize,
    planning: AtomicBool,
    /// While set, no walk can tell what is mounted, though the planner can; and
    /// how many could not.
    #[cfg(test)]
    blind: (AtomicBool, AtomicUsize),
}

impl Shared {
    /// Whether a walk about to start, with `look`, cannot tell what is mounted.
    fn unread(&self, look: &crate::Beside) -> bool {
        #[cfg(test)]
        if self.blind.0.load(Ordering::Acquire) {
            self.blind.1.fetch_add(1, Ordering::AcqRel);
            return true;
        }
        look.unread().is_some()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The share of entries threads' folders get, when there are some.
    fn threads_budget(&self) -> usize {
        TOTAL_SCAN.min(self.cap / 5).max(1)
    }
}

/// The index of a node's files for Quick Go-To. Cheap to share: clone it.
#[derive(Clone)]
pub struct QuickIndex {
    shared: Arc<Shared>,
}

impl QuickIndex {
    /// The index of this machine: the home folder, `threads` (the node's
    /// own threads' folders, as `ThreadCache` keeps them) and every ready
    /// drive `volumes` lists.
    pub fn new(threads: Option<Arc<ThreadCache>>, volumes: Arc<Volumes>) -> Self {
        let listed = volumes.clone();
        let roots: VolumeRoots = Box::new(move || {
            listed
                .list(false)
                .volumes
                .into_iter()
                .filter(|v| v.status == VolumeStatus::Ready && matches!(v.kind, VolumeKind::External | VolumeKind::Removable))
                .map(|v| Root { kind: RootKind::Volume, path: PathBuf::from(v.path), volume_id: Some(v.id) })
                .collect()
        });
        Self::with(crate::volumes::home(), threads, volumes, roots, ENTRIES_MOST)
    }

    /// An index of `home`, `threads` and the volumes `volume_roots` says,
    /// holding at most `cap` entries.
    pub fn with(home: PathBuf, threads: Option<Arc<ThreadCache>>, volumes: Arc<Volumes>, volume_roots: impl Fn() -> Vec<Root> + Send + Sync + 'static, cap: usize) -> Self {
        let home = crate::canonical(&home).unwrap_or(home);
        let state = State { slots: Vec::new(), places: HashMap::new(), watched: HashSet::new(), used: Instant::now(), fresh: false, nudged: 0, planned: 0 };
        QuickIndex {
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                wake: Condvar::new(),
                home,
                threads,
                volumes,
                volume_roots: Box::new(volume_roots),
                cap: cap.max(1),
                probes: Arc::default(),
                jump_probes: Arc::default(),
                jumps: AtomicUsize::new(0),
                planning: AtomicBool::new(false),
                #[cfg(test)]
                blind: Default::default(),
            }),
        }
    }

    /// What a query or a look needs noted, and the planner woken: the
    /// project folders named, whether a fresh look is asked for. No disk.
    fn note(&self, places: &[String], fresh: bool) {
        let now = Instant::now();
        {
            let mut state = self.shared.state();
            for place in places.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).take(PLACES_MOST) {
                state.places.insert(place.to_owned(), now);
            }
            state.used = now;
            state.fresh |= fresh;
            state.nudged += 1;
        }
        self.shared.wake.notify_all();
        self.start_planner();
    }

    /// The project folders the hub names, noted for the planner (never let
    /// go for being named by none in one call). No disk.
    pub fn note_places(&self, places: &[String]) {
        self.note(places, false);
    }

    /// The roots the node's watcher covers now.
    pub fn set_watched(&self, watched: Vec<PathBuf>) {
        if let Some(cache) = &self.shared.threads {
            cache.set_watched(watched.iter().any(|root| root == cache.root()));
        }
        self.shared.state().watched = watched.into_iter().collect();
    }

    /// Starts the planner, once: a thread that ends once the index is gone.
    fn start_planner(&self) {
        if self.shared.planning.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Arc::downgrade(&self.shared);
        let started = std::thread::Builder::new().name("pill-goto-plan".into()).spawn(move || plan(weak));
        if started.is_err() {
            self.shared.planning.store(false, Ordering::Release);
        }
    }

    /// Something changed at `path` (the node's watcher): the root it is in
    /// is walked again soon, and in a thread's folder, only that thread is
    /// looked at again. A change inside a folder never walked into (Git's,
    /// build output) changes nothing.
    pub fn mark_dirty(&self, path: &Path) {
        let thread = self.shared.threads.as_ref().and_then(|cache| cache.thread_of(path).map(|thread| (cache.clone(), thread)));
        let mut state = self.shared.state();
        let Some(slot) = state.slots.iter_mut().filter(|slot| path.starts_with(&slot.root.path)).max_by_key(|slot| slot.root.path.components().count()) else { return };
        if in_pruned(&slot.root.path, path) {
            return;
        }
        if let Some((cache, thread)) = &thread {
            cache.mark_dirty(thread);
        }
        slot.dirty = true;
        state.nudged += 1;
        drop(state);
        self.shared.wake.notify_all();
    }

    /// The node's watcher lost changes in the folder `under` and all below
    /// it, or can't say where (`None`). Only roots it covers are walked again
    /// soon: those at or under `under`, and the one `under` is in (in a
    /// thread's folder, that thread alone), unless it is in a folder never
    /// walked into. Home, drives and cloud folders lost nothing: they are not
    /// watched, and are looked at again on their own timer.
    pub fn mark_lost(&self, under: Option<&Path>) {
        let mut state = self.shared.state();
        let State { slots, watched, .. } = &mut *state;
        // The root `under` is in, as in [`Self::mark_dirty`]: a root of its own
        // inside another is no part of that one's walk.
        let holder = under.and_then(|under| slots.iter().map(|slot| &slot.root.path).filter(|root| under.starts_with(root)).max_by_key(|root| root.components().count()).cloned());
        let mut marked = false;
        for slot in slots.iter_mut().filter(|slot| watched.contains(&slot.root.path)) {
            let root = &slot.root.path;
            // The folder inside this root lost, when not the root whole.
            let inside = under.filter(|under| !root.starts_with(under));
            if inside.is_some_and(|inside| holder.as_ref() != Some(root) || in_pruned(root, inside)) {
                continue;
            }
            if let Some(cache) = self.shared.threads.as_ref().filter(|_| slot.root.kind == RootKind::Threads) {
                match inside {
                    None => cache.mark_all_dirty(),
                    Some(inside) => {
                        if let Some(thread) = cache.thread_of(inside) {
                            cache.mark_dirty(&thread);
                        }
                    }
                }
            }
            slot.dirty = true;
            marked = true;
        }
        if !marked {
            return;
        }
        state.nudged += 1;
        drop(state);
        self.shared.wake.notify_all();
    }

    /// The roots indexed now, for the node's watcher.
    pub fn roots(&self) -> Vec<Root> {
        self.shared.state().slots.iter().map(|slot| slot.root.clone()).collect()
    }

    /// Whether the planner has planned all it was asked, every root has a
    /// whole segment and none is being walked: waits up to `within`. For
    /// tests and warm-ups.
    pub fn settle(&self, within: Duration) -> bool {
        self.start_planner();
        let until = Instant::now() + within;
        loop {
            {
                let state = self.shared.state();
                let planned = state.planned >= state.nudged && state.nudged > 0;
                if planned && state.slots.iter().all(|slot| slot.next.is_none() && !slot.dirty && !slot.force && slot.current.as_ref().is_some_and(|c| c.done())) {
                    return true;
                }
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// How far a volume is indexed: its state, its entries, and whether a
    /// walk of it goes now. From memory.
    pub fn volume_state(&self, volume_id: &str) -> (VolumeIndexState, u64, bool) {
        let state = self.shared.state();
        let mine: Vec<&Slot> = state.slots.iter().filter(|slot| slot.root.kind != RootKind::Threads && slot.root.volume_id.as_deref() == Some(volume_id)).collect();
        if mine.is_empty() {
            return (VolumeIndexState::Off, 0, false);
        }
        let indexing = mine.iter().any(|slot| slot.next.is_some());
        let count: usize = mine.iter().filter_map(|slot| slot.readable()).map(|s| s.count.load(Ordering::Acquire)).sum();
        let index = if mine.iter().any(|slot| slot.current.is_none()) {
            VolumeIndexState::Building
        } else if mine.iter().any(|slot| slot.current.as_ref().is_some_and(|c| c.truncated.load(Ordering::Acquire))) {
            VolumeIndexState::Partial
        } else {
            VolumeIndexState::Ready
        };
        (index, count as u64, indexing)
    }

    /// Warm the index: the planner woken, nothing waited on.
    pub fn warm(&self, places: &[String]) {
        self.note(places, false);
    }

    /// The newest files across Home, the volumes, project folders and cloud
    /// folders (never threads' own folders, never dot names nor anything
    /// under them), newest first, at most `limit`. From memory.
    pub fn recent_files(&self, limit: usize) -> Vec<RecentFile> {
        self.note(&[], false);
        let segments: Vec<Arc<Segment>> = self.shared.state().slots.iter().filter(|slot| slot.root.kind != RootKind::Threads).filter_map(Slot::readable).collect();
        let held: Vec<(Arc<Segment>, Vec<Arc<Chunk>>)> = segments.into_iter().map(|s| (s.clone(), s.chunks())).collect();
        let mut times: Vec<(i64, u32, u32, u32)> = Vec::new();
        for (s, (_, chunks)) in held.iter().enumerate() {
            for (c, chunk) in chunks.iter().enumerate() {
                for (e, entry) in chunk.entries.iter().enumerate() {
                    if entry.flags & (FOLDER | HIDDEN) == 0 && entry.modified != NO_TIME {
                        times.push((entry.modified, s as u32, c as u32, e as u32));
                    }
                }
            }
        }
        let by = |a: &(i64, u32, u32, u32), b: &(i64, u32, u32, u32)| b.0.cmp(&a.0).then_with(|| (a.1, a.2, a.3).cmp(&(b.1, b.2, b.3)));
        if times.len() > limit {
            times.select_nth_unstable_by(limit, by);
            times.truncate(limit);
        }
        times.sort_by(by);
        times
            .into_iter()
            .map(|(_, s, c, e)| {
                let (segment, chunks) = &held[s as usize];
                let chunk = &chunks[c as usize];
                let entry = &chunk.entries[e as usize];
                let path = chunk.path(entry);
                let (parent, name) = split_at_name(path, entry.name as usize);
                RecentFile { path: path.to_owned(), name: name.to_owned(), parent: parent.to_owned(), kind: HitKind::File, volume_id: segment.root.volume_id.clone(), thread_id: None, size: entry.size, modified: Some(entry.modified) }
            })
            .collect()
    }

    /// Quick Go-To. Answered at once from what is indexed: never waits for
    /// a walk, and never looks at the disk but for a path a query names
    /// (for at most [`JUMP_WAIT`]). An empty query warms the index and
    /// says how far it is.
    pub fn find(&self, order: &FindFiles) -> FilesFound {
        let began = Instant::now();
        let now = crate::now_millis();
        let mut found = FilesFound { id: order.id.clone(), query: order.query.clone(), ..FilesFound::default() };
        self.note(&order.roots, order.fresh);
        let readable: Vec<(Arc<Segment>, bool)> = {
            let state = self.shared.state();
            found.indexing = state.slots.is_empty() || state.slots.iter().any(|slot| slot.next.is_some() || slot.current.is_none());
            state.slots.iter().filter_map(|slot| slot.readable().map(|s| (s, slot.current.is_some()))).collect()
        };
        let mut volumes: Vec<String> = Vec::new();
        let mut oldest: Option<i64> = None;
        for (segment, whole) in &readable {
            found.indexed_files += segment.count.load(Ordering::Acquire) as u64;
            found.truncated |= segment.truncated.load(Ordering::Acquire);
            if *whole && segment.done() {
                if let Some(id) = &segment.root.volume_id {
                    if !volumes.contains(id) {
                        volumes.push(id.clone());
                    }
                }
                let at = segment.finished_at.load(Ordering::Acquire);
                oldest = Some(oldest.map_or(at, |o: i64| o.min(at)));
            }
        }
        volumes.sort();
        found.volumes_indexed = volumes;
        found.indexed_at = oldest;
        let query = order.query.trim();
        if query.is_empty() {
            found.ms = began.elapsed().as_millis() as u64;
            return found;
        }
        if query.chars().count() > QUERY_CHARS_MOST || query.chars().any(char::is_control) {
            found.error = Some(format!("a query is one line of at most {QUERY_CHARS_MOST} characters"));
            return found;
        }
        let limit = order.limit.unwrap_or(FIND_LIMIT).clamp(1, FIND_LIMIT_MOST) as usize;
        // Held to a folder as written: never resolved on the way.
        let root = order.root.as_deref().map(str::trim).filter(|r| !r.is_empty()).map(|r| lexical(&crate::expand(r)));
        let filter = Filter { kind: order.kind, hidden: order.include_hidden, root };
        let segments: Vec<Arc<Segment>> = readable.into_iter().map(|(s, _)| s).filter(|s| order.volume.as_ref().is_none_or(|v| s.root.volume_id.as_ref() == Some(v))).collect();
        let threads_root = self.shared.threads.as_ref().map(|cache| cache.root().to_path_buf());
        let searched = search(&segments, query, &filter, limit, now, threads_root.as_deref());
        let mut hits = searched.hits;
        found.total_matched = searched.total as u64;
        found.thread_matches = searched.threads;
        if path_query(query) {
            let (jump, direct) = self.jump_within(query, &filter, limit, now);
            let mut merged: Vec<FindHit> = Vec::with_capacity(limit);
            for hit in direct {
                if !merged.iter().any(|had| had.path == hit.path) {
                    if !hits.iter().any(|had| had.path == hit.path) {
                        found.total_matched += 1;
                        if let Some(thread) = &hit.thread_id {
                            *found.thread_matches.entry(thread.clone()).or_default() += 1;
                        }
                    }
                    merged.push(hit);
                }
            }
            for hit in hits {
                if !merged.iter().any(|had| had.path == hit.path) {
                    merged.push(hit);
                }
            }
            merged.truncate(limit);
            hits = merged;
            found.path_jump = Some(jump);
        }
        found.hits = hits;
        found.ms = began.elapsed().as_millis() as u64;
        found
    }

    /// A whole segment of `entries` (path, folder, modified) for `root`,
    /// as a walk would have made it: for tests that need many entries.
    #[cfg(test)]
    fn install(&self, root: Root, entries: &[(String, bool, Option<i64>)]) {
        let segment = Arc::new(Segment::new(root.clone()));
        {
            let mut fill = Filler::new(&segment, usize::MAX);
            for (path, folder, modified) in entries {
                let name_at = path.rfind(['/', '\\']).map_or(0, |at| at + 1);
                fill.push(path, name_at, *folder, false, 0, *modified);
            }
            fill.finish();
        }
        let mut state = self.shared.state();
        state.slots.retain(|slot| slot.root != root);
        let mut slot = Slot::new(root);
        slot.demand = Some(entries.len());
        slot.current = Some(segment);
        state.slots.push(slot);
    }

    /// Whether a path may be said, and the thread whose own folder it is
    /// in: inside a thread's folder, only what holds no secret there; else
    /// nothing that is never read ([`crate::denied`]) nor named as a secret.
    /// By any path that leads there ([`crate::Beside::shut`]).
    fn visible(&self, path: &Path, look: &crate::Beside) -> Option<Option<String>> {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if secret_name(&name) {
            return None;
        }
        if let Some(cache) = &self.shared.threads {
            if let Ok(rest) = path.strip_prefix(cache.root()) {
                let mut parts = rest.components();
                let thread = parts.next()?.as_os_str().to_str()?.to_owned();
                pill_proto::ThreadId::parse(&thread).ok()?;
                let inside = parts.as_path().to_string_lossy().replace('\\', "/");
                return (!pill_proto::path_is_secret(&inside) && !look.shut(path, Some(&cache.root().join(&thread)))).then_some(Some(thread));
            }
        }
        (!crate::denied(path) && !look.shut(path, None)).then_some(None)
    }

    /// [`QuickIndex::jump`], on a worker given [`JUMP_WAIT`]: a path on a
    /// drive or share that does not answer is said so, never waited on. One
    /// look at a time for each path's drive, and a few at most in all.
    fn jump_within(&self, query: &str, filter: &Filter, limit: usize, now: i64) -> (PathJump, Vec<FindHit>) {
        let typed = lexical(&crate::expand(query));
        let not_answering = |hint: &str| {
            (PathJump { path: typed.to_string_lossy().into_owned(), status: JumpStatus::Unreadable, hint: Some(hint.to_owned()), ..PathJump::default() }, Vec::new())
        };
        if self.shared.jumps.fetch_add(1, Ordering::AcqRel) >= JUMPS_MOST {
            self.shared.jumps.fetch_sub(1, Ordering::AcqRel);
            return not_answering("Earlier looks at paths haven't answered yet. Check that the drive or share is connected, then retry.");
        }
        let (me, query, filter) = (self.clone(), query.to_owned(), filter.clone());
        let started = self.shared.jump_probes.start(&drive_of(&typed), move || {
            let done = me.jump(&query, &filter, limit, now);
            me.shared.jumps.fetch_sub(1, Ordering::AcqRel);
            done
        });
        let Some(started) = started else {
            self.shared.jumps.fetch_sub(1, Ordering::AcqRel);
            return not_answering("That drive or share hasn't answered an earlier look yet. Check that it's connected, then retry.");
        };
        match started.recv_timeout(JUMP_WAIT) {
            Ok(done) => done,
            Err(_) => not_answering("That path didn't answer in time: its drive or share may be offline. Check that it's connected, then retry."),
        }
    }

    /// A query that is a path: whether it is there, and it (or, for one
    /// not there yet, the names in its folder that start like its last
    /// part) as hits found by path. The path is taken as written, `.` and
    /// `..` worked out and any separator at its end left off. Blocking:
    /// see [`QuickIndex::jump_within`].
    fn jump(&self, query: &str, filter: &Filter, limit: usize, now: i64) -> (PathJump, Vec<FindHit>) {
        let subject = crate::volumes::permission_subject();
        let typed = lexical(&crate::expand(query));
        let text = typed.to_string_lossy().into_owned();
        let mut jump = PathJump { path: text.clone(), ..PathJump::default() };
        let refused = |jump: &mut PathJump, err: &std::io::Error, at: &Path| {
            let spot = crate::volumes::spot_of(at, &self.shared.home);
            let said = crate::volumes::verdict(err, spot, cfg!(target_os = "macos"), &subject);
            jump.status = match said.status {
                VolumeStatus::Ready => JumpStatus::Found,
                VolumeStatus::NeedsPermission => JumpStatus::NeedsPermission,
                VolumeStatus::Unmounted => JumpStatus::Unmounted,
                VolumeStatus::Unreadable | VolumeStatus::Unknown => JumpStatus::Unreadable,
            };
            jump.permission_subject = said.permission_kind.map(|_| subject.clone());
            jump.permission_kind = said.permission_kind;
            jump.hint = Some(said.hint);
        };
        let ends_open = query.ends_with('/') || query.ends_with('\\');
        let mut hits = Vec::new();
        let look = crate::Beside::now();
        // What is mounted not known: nor is whether it may be said.
        if let Some(code) = look.unread() {
            refused(&mut jump, &std::io::Error::from_raw_os_error(code), &typed);
            return (jump, hits);
        }
        match std::fs::symlink_metadata(&typed) {
            Ok(meta) => {
                let real = crate::canonical(&typed).unwrap_or_else(|_| typed.clone());
                let Some(thread) = self.visible(&real, &look) else { return (jump, hits) };
                // A link: the path as written must be one that may be said
                // as well as where it leads, and where it leads says the
                // kind (a linked folder is a folder, listed).
                if typed != real && self.visible(&typed, &look).is_none() {
                    return (jump, hits);
                }
                let meta = if meta.file_type().is_symlink() { std::fs::metadata(&typed).unwrap_or(meta) } else { meta };
                let kind = if meta.is_dir() { HitKind::Folder } else { HitKind::File };
                jump.status = JumpStatus::Found;
                jump.kind = Some(kind);
                jump.thread_id.clone_from(&thread);
                if filter.kind_ok(kind) {
                    let name_at = text.len() - typed.file_name().map_or(0, |n| n.to_string_lossy().len());
                    let (parent, name) = split_at_name(&text, name_at);
                    let parent_units = utf16_len(&text[..name_at]) as u32;
                    let name_matches = utf16_starts(name);
                    hits.push(FindHit {
                        path: text.clone(),
                        name: name.to_owned(),
                        parent: parent.to_owned(),
                        kind,
                        volume_id: self.shared.volumes.volume_of_path(&real).map(|v| v.id),
                        thread_id: thread,
                        size: if meta.is_file() { meta.len() } else { 0 },
                        modified: crate::millis(meta.modified()),
                        score: SCORE_MOST,
                        path_matches: name_matches.iter().map(|n| n + parent_units).collect(),
                        name_matches,
                        via: HitVia::Path,
                    });
                }
                if meta.is_dir() && ends_open {
                    match self.children(&typed, "", filter, limit, now) {
                        Ok(more) => hits.extend(more),
                        Err(err) => refused(&mut jump, &err, &typed),
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if let Some(root) = crate::volumes::gone_drive_root(&typed) {
                    jump.status = JumpStatus::Unmounted;
                    jump.hint = Some(format!("{} isn't mounted. Plug the drive in again, then retry.", root.to_string_lossy()));
                    return (jump, hits);
                }
                let (Some(parent), Some(prefix)) = (typed.parent(), typed.file_name().map(|n| n.to_string_lossy().into_owned())) else { return (jump, hits) };
                if ends_open {
                    return (jump, hits);
                }
                match self.children(parent, &prefix, filter, limit, now) {
                    Ok(more) => hits = more,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => refused(&mut jump, &err, parent),
                }
            }
            Err(err) => refused(&mut jump, &err, &typed),
        }
        (jump, hits)
    }

    /// The entries of `folder` whose names start with `prefix` (case aside),
    /// as hits found by path, best first.
    fn children(&self, folder: &Path, prefix: &str, filter: &Filter, limit: usize, now: i64) -> std::io::Result<Vec<FindHit>> {
        let real = crate::canonical(folder)?;
        let look = crate::Beside::now();
        if let Some(code) = look.unread() {
            return Err(std::io::Error::from_raw_os_error(code));
        }
        if self.visible(&real, &look).is_none() && real != self.shared.home {
            return Ok(Vec::new());
        }
        let wanted = prefix.to_lowercase();
        let prefix_chars = prefix.chars().count();
        let base = folder.to_string_lossy().into_owned();
        let sep = if base.ends_with(['/', '\\']) { "" } else { std::path::MAIN_SEPARATOR_STR };
        let mut out: Vec<FindHit> = Vec::new();
        for entry in std::fs::read_dir(folder)?.flatten().take(JUMP_LISTED_MOST) {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
            if !name.to_lowercase().starts_with(&wanted) {
                continue;
            }
            if name.starts_with('.') && !filter.hidden && !prefix.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            // A link is said as what it leads to, and only where that may be said.
            let led = if kind.is_symlink() { crate::canonical(&entry.path()).ok() } else { None };
            let is_dir = kind.is_dir() || led.as_ref().is_some_and(|to| to.is_dir());
            let hit_kind = if is_dir { HitKind::Folder } else { HitKind::File };
            if !filter.kind_ok(hit_kind) || (is_dir && pruned(&name)) {
                continue;
            }
            let Some(thread) = self.visible(&real.join(&name), &look) else { continue };
            if led.as_ref().is_some_and(|to| self.visible(to, &look).is_none()) {
                continue;
            }
            let meta = if kind.is_symlink() { None } else { entry.metadata().ok() };
            let modified = meta.as_ref().and_then(|m| crate::millis(m.modified()));
            let path = format!("{base}{sep}{name}");
            let parent_units = (utf16_len(&path) - utf16_len(&name)) as u32;
            let name_chars = name.chars().count();
            let closeness = (600 * prefix_chars.min(name_chars)).checked_div(name_chars).unwrap_or(0) as u32;
            // The first characters of the name, as many as the prefix has:
            // never a length taken from a lowercased form (`İ` is two).
            let name_matches: Vec<u32> = utf16_starts(&name).into_iter().take(prefix_chars).collect();
            out.push(FindHit {
                // The folder as written, `.`, `..` and a separator at its end
                // left off (`lexical`): `/` and `C:\` alone keep theirs.
                parent: base.clone(),
                kind: hit_kind,
                volume_id: self.shared.volumes.volume_of_path(&real).map(|v| v.id),
                thread_id: thread,
                size: meta.as_ref().filter(|m| m.is_file()).map_or(0, std::fs::Metadata::len),
                modified,
                score: (9_000 + closeness + recency(modified.unwrap_or(NO_TIME), now) + kind_bonus(hit_kind)).min(SCORE_MOST - 1),
                path_matches: name_matches.iter().map(|n| n + parent_units).collect(),
                name_matches,
                via: HitVia::Path,
                name,
                path,
            });
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
        out.truncate(limit);
        Ok(out)
    }
}

/// The drive a path is on, as one look at a time is held to: its first
/// parts (`/Volumes/<disk>`, `/mnt/<share>`, `C:\`), else its top.
pub(crate) fn drive_of(path: &Path) -> PathBuf {
    path.components().take(3).collect()
}

/// `path` with `.` and `..` worked out and no separator at its end, as
/// written: never resolved on the disk. `/` and `C:\` stay as they are.
pub fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The roots the planner resolved last: for the places named (sorted) and
/// the volumes then, when, and the roots they gave.
type Resolved = (Vec<String>, Vec<Root>, Instant, Vec<Root>);

/// What the planner does, on a thread of its own, until the index is gone:
/// once asked (a query, the watcher) or once a second while in use, it
/// resolves the roots there should be, makes the slots match, and starts
/// every walk that is due.
fn plan(weak: Weak<Shared>) {
    // The roots resolved last, for the places named and the volumes then:
    // resolved again only when those change, a fresh look is asked, or
    // [`RESOLVE_KEPT`] passes.
    let mut last: Option<Resolved> = None;
    // Where each folder resolved last: one whose look is late keeps it.
    let mut known: HashMap<PathBuf, PathBuf> = HashMap::new();
    loop {
        let Some(shared) = weak.upgrade() else { return };
        let (target, mut places, in_use, fresh) = {
            let mut state = shared.state();
            if state.planned >= state.nudged {
                let (waited, _) = shared.wake.wait_timeout(state, TICK).unwrap_or_else(std::sync::PoisonError::into_inner);
                state = waited;
            }
            let now = Instant::now();
            state.places.retain(|_, at| now.saturating_duration_since(*at) < PLACE_KEPT);
            let in_use = now.saturating_duration_since(state.used) < IN_USE;
            (state.nudged, state.places.keys().cloned().collect::<Vec<String>>(), in_use, state.fresh)
        };
        let asked = shared.state().planned < target;
        if asked || in_use {
            let look = crate::Beside::now();
            // What is mounted not known, nothing may be named: the roots stay as
            // they are, and all of it is tried again soon.
            if look.unread().is_some() {
                drop(shared);
                std::thread::sleep(TICK);
                continue;
            }
            places.sort();
            let volumes = (shared.volume_roots)();
            let kept = last.as_ref().filter(|(p, v, at, _)| !fresh && *p == places && *v == volumes && at.elapsed() < RESOLVE_KEPT).map(|(_, _, _, w)| w.clone());
            let wanted = match kept {
                Some(wanted) => wanted,
                None => {
                    let wanted = wanted(&shared, &places, volumes.clone(), &mut known, &look);
                    last = Some((places, volumes, Instant::now(), wanted.clone()));
                    wanted
                }
            };
            let mut state = shared.state();
            state.slots.retain(|slot| wanted.contains(&slot.root));
            for root in wanted {
                if !state.slots.iter().any(|slot| slot.root == root) {
                    state.slots.push(Slot::new(root));
                }
            }
            if std::mem::take(&mut state.fresh) {
                for slot in &mut state.slots {
                    slot.force = true;
                }
            }
            // Looked at again on a timer only while someone asks: a root
            // the watcher marked is due all the same.
            refresh(&shared, &mut state, in_use);
            state.planned = state.planned.max(target);
        }
        drop(shared);
    }
}

/// The roots there should be now: Home, the volumes, iCloud Drive and the
/// cloud storage folders, the project folders named lately (none inside
/// another, nor one that is Home or a volume), and threads' own folders.
/// The planner's: it looks at the disk, each project folder for at most
/// [`RESOLVE_WAIT`], passed over while one does not answer.
fn wanted(shared: &Arc<Shared>, places: &[String], volumes: Vec<Root>, known: &mut HashMap<PathBuf, PathBuf>, look: &crate::Beside) -> Vec<Root> {
    let mut roots = vec![Root { kind: RootKind::Home, path: shared.home.clone(), volume_id: Some(HOME_ID.into()) }];
    for volume in volumes {
        if !roots.iter().any(|r| r.path == volume.path) {
            roots.push(volume);
        }
    }
    let bases: Vec<(PathBuf, Option<String>)> = roots.iter().map(|r| (r.path.clone(), r.volume_id.clone())).collect();
    let volume_of = |path: &Path| bases.iter().filter(|(base, _)| path.starts_with(base)).max_by_key(|(base, _)| base.components().count()).and_then(|(_, id)| id.clone());
    let threads = shared.threads.as_ref().map(|cache| cache.root().to_path_buf());
    // iCloud Drive and each cloud storage folder, where there are any.
    let under_home = |parts: &[&str]| parts.iter().fold(shared.home.clone(), |at, part| at.join(part));
    let mut cloud: Vec<PathBuf> = Vec::new();
    if let Some(found) = resolve(shared, &under_home(ICLOUD_DRIVE), known) {
        cloud.push(found);
    }
    if let Ok(read) = std::fs::read_dir(under_home(CLOUD_STORAGE)) {
        for entry in read.flatten().filter(|e| e.file_type().is_ok_and(|k| k.is_dir())) {
            if let Some(found) = resolve(shared, &entry.path(), known) {
                cloud.push(found);
            }
        }
    }
    let shut = |path: &Path| crate::denied(path) || look.shut(path, None);
    for path in cloud {
        if !shut(&path) && !roots.iter().any(|r| r.path == path) {
            roots.push(Root { kind: RootKind::Cloud, path, volume_id: Some(HOME_ID.into()) });
        }
    }
    let mut found: Vec<PathBuf> = places
        .iter()
        .filter_map(|place| resolve(shared, &crate::expand(place.trim()), known))
        .filter(|path| !shut(path))
        .filter(|path| !bases.iter().any(|(base, _)| base == path))
        .filter(|path| threads.as_ref().is_none_or(|threads| !path.starts_with(threads)))
        .collect();
    found.sort_by_key(|path| path.components().count());
    let mut kept: Vec<PathBuf> = Vec::new();
    for path in found {
        if !kept.iter().any(|had| path.starts_with(had)) && !roots.iter().any(|r| r.path == path) {
            kept.push(path);
        }
    }
    for path in kept.into_iter().take(PLACES_MOST) {
        let volume_id = volume_of(&path);
        roots.push(Root { kind: RootKind::Place, path, volume_id });
    }
    if let Some(threads) = threads.filter(|t| t.is_dir()) {
        let volume_id = volume_of(&threads);
        roots.push(Root { kind: RootKind::Threads, path: threads, volume_id });
    }
    roots
}

/// What a look at a project folder said.
enum Resolve {
    /// It is a folder, here.
    Found(PathBuf),
    /// It is not there, or is no folder.
    Gone,
    /// It did not answer in time, one from before still goes, or it
    /// failed some other way: nothing is known anew.
    Late,
}

/// A folder resolved, links followed, when it is one. A look that is late
/// ([`RESOLVE_WAIT`]), one from before still going, or one that failed
/// some way other than not there keeps where it resolved last (`known`):
/// a disk waking from sleep or a busy machine never drops a root. Only a
/// path that is not there, or no folder, is dropped.
fn resolve(shared: &Arc<Shared>, path: &Path, known: &mut HashMap<PathBuf, PathBuf>) -> Option<PathBuf> {
    let at = path.to_path_buf();
    let said = shared
        .probes
        .start(path, move || match crate::canonical(&at) {
            Ok(real) if real.is_dir() => Resolve::Found(real),
            Ok(_) => Resolve::Gone,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Resolve::Gone,
            Err(_) => Resolve::Late,
        })
        .and_then(|started| started.recv_timeout(RESOLVE_WAIT).ok())
        .unwrap_or(Resolve::Late);
    match said {
        Resolve::Found(real) => {
            known.insert(path.to_path_buf(), real.clone());
            Some(real)
        }
        Resolve::Gone => {
            known.remove(path);
            None
        }
        Resolve::Late => known.get(path).cloned(),
    }
}

/// Shares of `total` entries for roots that held `demands` when last walked
/// whole (none: cut short, or never walked): the smallest first, each given
/// what it held and some room to grow, or an even part of what is left,
/// whichever is less. The same demands always give the same shares, and
/// they never add up to more than `total`.
fn shares(total: usize, demands: &[Option<usize>]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..demands.len()).collect();
    let want = |n: usize| demands[n].map_or(usize::MAX, |d| d.saturating_add(d / 8).saturating_add(256));
    order.sort_by_key(|n| (want(*n), *n));
    let mut out = vec![0; demands.len()];
    let mut left = total;
    for (done, n) in order.iter().enumerate() {
        let fair = left / (demands.len() - done);
        let give = want(*n).min(fair);
        out[*n] = give;
        left -= give;
    }
    out
}

/// Every due walk started, each with its share of entries and knowing the
/// roots inside it to leave to their own.
fn refresh(shared: &Arc<Shared>, state: &mut State, in_use: bool) {
    let roots: Vec<PathBuf> = state.slots.iter().map(|slot| slot.root.path.clone()).collect();
    let has_threads = state.slots.iter().any(|slot| slot.root.kind == RootKind::Threads);
    let walked: Vec<usize> = (0..state.slots.len()).filter(|n| state.slots[*n].root.kind != RootKind::Threads).collect();
    let rest = shared.cap.saturating_sub(if has_threads { shared.threads_budget() } else { 0 });
    let given = shares(rest, &walked.iter().map(|n| state.slots[*n].demand).collect::<Vec<_>>());
    let due: Vec<usize> = state.slots.iter().enumerate().filter(|(_, slot)| slot.due(state.watched.contains(&slot.root.path), in_use)).map(|(n, _)| n).collect();
    for n in due {
        let root = state.slots[n].root.clone();
        let budget = match root.kind {
            RootKind::Threads => shared.threads_budget(),
            _ => walked.iter().position(|w| *w == n).map_or(0, |at| given[at]).max(1),
        };
        let skip: Vec<PathBuf> = roots.iter().filter(|other| **other != root.path && other.starts_with(&root.path)).cloned().collect();
        let segment = Arc::new(Segment::new(root));
        let slot = &mut state.slots[n];
        slot.next = Some(segment.clone());
        let marked = (slot.dirty, slot.force);
        slot.dirty = false;
        slot.force = false;
        let (shared_for, cache) = (shared.clone(), shared.threads.clone());
        let started = std::thread::Builder::new().name("pill-goto-walk".into()).spawn(move || {
            let look = crate::Beside::now();
            // What is mounted not known, a walk would name nothing, and be kept
            // as that of an empty root: it is left due, for the planner to start
            // again. The walk before is read meanwhile. Only after a pause, its
            // slot kept till then: the planner may well be able to tell (too many
            // files open, on and off), and would start it again at once.
            if shared_for.unread(&look) {
                let waiting = Arc::downgrade(&shared_for);
                drop((shared_for, look));
                std::thread::sleep(TICK);
                let Some(shared_for) = waiting.upgrade() else { return };
                let mut state = shared_for.state();
                if let Some(slot) = state.slots.iter_mut().find(|slot| slot.next.as_ref().is_some_and(|next| Arc::ptr_eq(next, &segment))) {
                    slot.next = None;
                    slot.dirty |= marked.0;
                    slot.force |= marked.1;
                }
                // (Asked again: with no query since, only what is asked is planned.)
                if marked.0 || marked.1 {
                    state.nudged += 1;
                }
                // (Now, not at the planner's own next look, up to a pause later.)
                drop(state);
                shared_for.wake.notify_all();
                return;
            }
            match (segment.root.kind, &cache) {
                (RootKind::Threads, Some(cache)) => fill_threads(&segment, cache, budget, &look),
                (RootKind::Threads, None) => Filler::new(&segment, 0).finish(),
                _ => walk(&segment, &skip, budget, cache.as_ref().map(|c| c.root()), &look),
            }
            let mut state = shared_for.state();
            if let Some(slot) = state.slots.iter_mut().find(|slot| slot.next.as_ref().is_some_and(|next| Arc::ptr_eq(next, &segment))) {
                slot.demand = (!segment.truncated.load(Ordering::Acquire)).then(|| segment.count.load(Ordering::Acquire));
                slot.current = Some(segment.clone());
                slot.next = None;
            }
            let in_use = Instant::now().saturating_duration_since(state.used) < IN_USE;
            refresh(&shared_for, &mut state, in_use);
        });
        if started.is_err() {
            state.slots[n].next = None;
        }
    }
}

/// A folder read, a read macOS interrupts tried once more.
fn read_dir(path: &Path) -> std::io::Result<std::fs::ReadDir> {
    match std::fs::read_dir(path) {
        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => std::fs::read_dir(path),
        done => done,
    }
}

/// Whether `path`, in `root`, is or is in a folder never walked into.
fn in_pruned(root: &Path, path: &Path) -> bool {
    let rest = path.strip_prefix(root).unwrap_or(path);
    rest.components().any(|part| matches!(part, Component::Normal(name) if name.to_str().is_some_and(pruned)))
}

/// Whether a folder is one of [`PRUNED_PATHS`] (`Library/Caches`).
fn pruned_path(path: &Path) -> bool {
    let parts: Vec<&std::ffi::OsStr> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect();
    PRUNED_PATHS.iter().any(|tail| parts.len() >= tail.len() && parts[parts.len() - tail.len()..].iter().zip(tail.iter()).all(|(a, b)| *a == std::ffi::OsStr::new(b)))
}

/// A root walked breadth first, so what is near its top is indexed first
/// when its share runs out; `skip` (roots of their own inside it) and
/// `threads` (the node's threads' folders) left to their own segments.
fn walk(segment: &Segment, skip: &[PathBuf], budget: usize, threads: Option<&Path>, look: &crate::Beside) {
    let mut fill = Filler::new(segment, budget);
    let top = segment.root.kind;
    let mut queue: VecDeque<(PathBuf, bool, u32)> = VecDeque::from([(segment.root.path.clone(), false, 0)]);
    'walk: while let Some((dir, hidden_above, depth)) = queue.pop_front() {
        let Ok(read) = read_dir(&dir) else { continue };
        for (n, entry) in read.enumerate() {
            if n >= PER_DIR_MOST {
                segment.truncated.store(true, Ordering::Release);
                break;
            }
            let Ok(entry) = entry else { continue };
            let Ok(name) = entry.file_name().into_string() else { continue };
            let Ok(kind) = entry.file_type() else { continue };
            let is_dir = kind.is_dir();
            if is_dir && pruned(&name) {
                continue;
            }
            let path = entry.path();
            if (is_dir && pruned_path(&path)) || skip.contains(&path) || threads.is_some_and(|t| path == t) {
                continue;
            }
            if secret_name(&name) || crate::denied(&path) || look.shut(&path, None) || (kind.is_symlink() && crate::leads_to_secret_beside(&path, None, look)) {
                continue;
            }
            let Some(text) = path.to_str() else { continue };
            let hidden = hidden_above || name.starts_with('.');
            let meta = if kind.is_symlink() { None } else { entry.metadata().ok() };
            let size = meta.as_ref().filter(|m| m.is_file()).map_or(0, std::fs::Metadata::len);
            let modified = meta.as_ref().and_then(|m| crate::millis(m.modified()));
            if !fill.push(text, text.len() - name.len(), is_dir, hidden, size, modified) {
                break 'walk;
            }
            // A home's or a drive's own dot folders and the system's folders
            // at its top are listed, not entered: caches and app state.
            let shallow = depth == 0 && matches!(top, RootKind::Home | RootKind::Volume) && (name.starts_with('.') || (top == RootKind::Home && HOME_SHALLOW.contains(&name.as_str())));
            if is_dir && !shallow {
                queue.push_back((path, hidden, depth + 1));
            }
        }
    }
    fill.finish();
}

/// Threads' own folders, the newest first, as the cache keeps them: each
/// looked at again only when it changed; dot names included (given only
/// when asked), secrets never, nor what is never read that is mounted in one.
fn fill_threads(segment: &Segment, cache: &ThreadCache, budget: usize, look: &crate::Beside) {
    let mut fill = Filler::new(segment, budget);
    let newest = cache.newest(THREADS_SCANNED);
    'all: for scan in cache.scans(&newest, budget, look) {
        for entry in &scan.entries {
            let name_at = entry.path.len() - entry.name.len();
            if !fill.push(&entry.path, name_at, entry.kind == HitKind::Folder, entry.hidden, entry.size, entry.modified) {
                break 'all;
            }
        }
    }
    fill.finish();
}

// --- matching ---------------------------------------------------------------------

/// What a query keeps beside its words.
#[derive(Clone)]
struct Filter {
    kind: FindKind,
    hidden: bool,
    root: Option<PathBuf>,
}

impl Filter {
    fn kind_ok(&self, kind: HitKind) -> bool {
        match self.kind {
            FindKind::Any | FindKind::Unknown => true,
            FindKind::File => kind == HitKind::File,
            FindKind::Folder => kind == HitKind::Folder,
        }
    }

    fn entry_ok(&self, entry: &Entry) -> bool {
        (self.hidden || entry.flags & HIDDEN == 0)
            && self.kind_ok(if entry.flags & FOLDER != 0 { HitKind::Folder } else { HitKind::File })
    }
}

/// ASCII letters folded, every other byte as it is.
static LOWER: [u8; 256] = {
    let mut table = [0u8; 256];
    let mut n = 0;
    while n < 256 {
        table[n] = (n as u8).to_ascii_lowercase();
        n += 1;
    }
    table
};

/// Which kinds of bytes a text holds: a bit for each letter and digit
/// (case aside), a few marks, and any byte that is not ASCII. A query's
/// bits must all be in a path's for it to match.
fn mask_of(text: &[u8]) -> u64 {
    let mut mask = 0u64;
    for &byte in text {
        mask |= bit(byte);
    }
    mask
}

fn bit(byte: u8) -> u64 {
    let lower = LOWER[byte as usize];
    match lower {
        b'a'..=b'z' => 1 << (lower - b'a'),
        b'0'..=b'9' => 1 << (26 + lower - b'0'),
        b'.' => 1 << 36,
        b'-' => 1 << 37,
        b'_' => 1 << 38,
        b' ' => 1 << 39,
        0x80..=0xff => 1 << 40,
        _ => 1 << 41,
    }
}

/// Whether `query` (folded) is in `hay` in order, case aside: the quick
/// check every entry gets before it is ranked.
fn subsequence_ascii(query: &[u8], hay: &[u8]) -> bool {
    let mut at = 0;
    for &byte in hay {
        if LOWER[byte as usize] == query[at] {
            at += 1;
            if at == query.len() {
                return true;
            }
        }
    }
    false
}

/// A unit a query is matched by: a byte (ASCII queries) or a character.
trait Unit: Copy + Eq {
    fn fold(self) -> Self;
    fn is_sep(self) -> bool;
    fn is_upper(self) -> bool;
    fn is_lower_or_digit(self) -> bool;
}

impl Unit for u8 {
    fn fold(self) -> Self {
        LOWER[self as usize]
    }
    fn is_sep(self) -> bool {
        matches!(self, b' ' | b'-' | b'_' | b'.' | b'/' | b'\\' | b'(' | b')' | b'[' | b']' | b'+' | b'@' | b',')
    }
    fn is_upper(self) -> bool {
        self.is_ascii_uppercase()
    }
    fn is_lower_or_digit(self) -> bool {
        self.is_ascii_lowercase() || self.is_ascii_digit()
    }
}

impl Unit for char {
    fn fold(self) -> Self {
        fold_char(self)
    }
    fn is_sep(self) -> bool {
        matches!(self, ' ' | '-' | '_' | '.' | '/' | '\\' | '(' | ')' | '[' | ']' | '+' | '@' | ',')
    }
    fn is_upper(self) -> bool {
        self.is_uppercase()
    }
    fn is_lower_or_digit(self) -> bool {
        self.is_lowercase() || self.is_numeric()
    }
}

fn fold_char(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

fn starts_folded<U: Unit>(hay: &[U], query: &[U]) -> bool {
    hay.len() >= query.len() && hay.iter().zip(query).all(|(h, q)| h.fold() == *q)
}

/// Where `query` first is in `hay`, case aside; with `boundary`, only where
/// a word starts (after a mark, or a capital after a small letter).
fn find_folded<U: Unit>(hay: &[U], query: &[U], boundary: bool) -> Option<usize> {
    if query.is_empty() || hay.len() < query.len() {
        return None;
    }
    (0..=hay.len() - query.len()).find(|&at| {
        let starts = at == 0 || hay[at - 1].is_sep() || (hay[at].is_upper() && hay[at - 1].is_lower_or_digit());
        (!boundary || starts) && starts_folded(&hay[at..], query)
    })
}

/// The tightest span `query` is in `hay` in order, case aside: the first
/// end found going forward, then the latest start going back from it.
fn span<U: Unit>(hay: &[U], query: &[U]) -> Option<(usize, usize)> {
    let mut at = 0;
    let mut end = None;
    for (n, unit) in hay.iter().enumerate() {
        if unit.fold() == query[at] {
            at += 1;
            if at == query.len() {
                end = Some(n);
                break;
            }
        }
    }
    let end = end?;
    let mut left = query.len();
    for (n, unit) in hay[..=end].iter().enumerate().rev() {
        if unit.fold() == query[left - 1] {
            left -= 1;
            if left == 0 {
                return Some((n, end));
            }
        }
    }
    None
}

/// The positions `query` takes in `hay[start..]`, greedily.
fn positions_from<U: Unit>(hay: &[U], query: &[U], start: usize, out: &mut Vec<usize>) {
    let mut at = 0;
    for (n, unit) in hay.iter().enumerate().skip(start) {
        if at < query.len() && unit.fold() == query[at] {
            out.push(n);
            at += 1;
        }
    }
}

fn closeness(query: usize, of: usize) -> u32 {
    (600 * query.min(of.max(1)) / of.max(1)) as u32
}

/// How well `query` (folded) matches a path whose name starts at
/// `name_at`, before time and kind: exact name, its start, a word in it,
/// anywhere in it, its letters in order, the path's letters in order.
/// `positions`, when asked for, get where it matched in the path.
fn rank<U: Unit>(query: &[U], path: &[U], name_at: usize, mut positions: Option<&mut Vec<usize>>) -> Option<u32> {
    let name = &path[name_at..];
    let q = query.len();
    let mut run = |from: usize, len: usize| {
        if let Some(out) = positions.as_deref_mut() {
            out.extend(from..from + len);
        }
    };
    if name.len() == q && starts_folded(name, query) {
        run(name_at, q);
        return Some(9_000 + 600);
    }
    if starts_folded(name, query) {
        run(name_at, q);
        return Some(8_000 + closeness(q, name.len()));
    }
    if let Some(at) = find_folded(name, query, true) {
        run(name_at + at, q);
        return Some(7_000 + closeness(q, name.len()));
    }
    if let Some(at) = find_folded(name, query, false) {
        run(name_at + at, q);
        return Some(6_000 + closeness(q, name.len()));
    }
    if let Some((start, end)) = span(name, query) {
        if let Some(out) = positions.as_deref_mut() {
            positions_from(name, query, start, out);
            out.iter_mut().for_each(|n| *n += name_at);
        }
        return Some(4_000 + closeness(q, end - start + 1));
    }
    if let Some((start, end)) = span(path, query) {
        if let Some(out) = positions {
            positions_from(path, query, start, out);
        }
        return Some(2_000 + closeness(q, end - start + 1));
    }
    None
}

/// A mild lift for what changed lately.
fn recency(modified: i64, now: i64) -> u32 {
    if modified == NO_TIME {
        return 0;
    }
    let age = now.saturating_sub(modified).max(0);
    match age {
        a if a < 3_600_000 => 300,
        a if a < 86_400_000 => 200,
        a if a < 7 * 86_400_000 => 100,
        a if a < 30 * 86_400_000 => 50,
        _ => 0,
    }
}

fn kind_bonus(kind: HitKind) -> u32 {
    match kind {
        HitKind::Folder => 25,
        HitKind::File | HitKind::Unknown => 0,
    }
}

/// A query as it is matched: folded, its spaces left out.
struct Query {
    ascii: bool,
    bytes: Vec<u8>,
    chars: Vec<char>,
    mask: u64,
}

impl Query {
    fn of(text: &str) -> Self {
        let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).map(fold_char).collect();
        let folded: String = chars.iter().collect();
        let bytes = folded.as_bytes().to_vec();
        let mask = mask_of(folded.as_bytes()) & !(1 << 41);
        Query { ascii: folded.is_ascii(), bytes, chars, mask }
    }

    fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }
}

/// The score of a hit: how it matched, how close, how new, what kind.
/// `None` when it does not match. A pure function of what it is given.
pub fn score(query: &str, path: &str, name_at: usize, kind: HitKind, modified: Option<i64>, now: i64) -> Option<u32> {
    let query = Query::of(query);
    if query.is_empty() {
        return None;
    }
    let base = if query.ascii { rank(&query.bytes, path.as_bytes(), name_at, None) } else {
        let chars: Vec<char> = path.chars().collect();
        let at = path[..name_at].chars().count();
        rank(&query.chars, &chars, at, None)
    }?;
    Some((base + recency(modified.unwrap_or(NO_TIME), now) + kind_bonus(kind)).min(SCORE_MOST - 1))
}

/// UTF-16 code units in a text.
fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Where each character of a text starts, in UTF-16 code units.
fn utf16_starts(text: &str) -> Vec<u32> {
    let mut at = 0u32;
    text.chars()
        .map(|c| {
            let start = at;
            at += c.len_utf16() as u32;
            start
        })
        .collect()
}

/// Byte offsets in `text` (sorted) as UTF-16 indices; an offset inside a
/// character is that character's.
fn utf16_of_bytes(text: &str, offsets: &[usize]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::with_capacity(offsets.len());
    let mut units = 0u32;
    let mut next = offsets.iter().copied().peekable();
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        while let Some(&offset) = next.peek() {
            if offset >= end {
                break;
            }
            if out.last() != Some(&units) {
                out.push(units);
            }
            next.next();
        }
        units += c.len_utf16() as u32;
    }
    out
}

/// Character indices in `text` (sorted) as UTF-16 indices.
fn utf16_of_chars(text: &str, indices: &[usize]) -> Vec<u32> {
    let mut out = Vec::with_capacity(indices.len());
    let mut units = 0u32;
    let mut next = indices.iter().copied().peekable();
    for (n, c) in text.chars().enumerate() {
        while next.peek() == Some(&n) {
            if out.last() != Some(&units) {
                out.push(units);
            }
            next.next();
        }
        units += c.len_utf16() as u32;
    }
    out
}

/// A path's folder and name, at the byte its name starts.
fn split_at_name(path: &str, name_at: usize) -> (&str, &str) {
    let name = &path[name_at..];
    let parent = path[..name_at].trim_end_matches(['/', '\\']);
    let parent = if parent.is_empty() { &path[..name_at] } else { parent };
    (parent, name)
}

/// Whether a query names a path: `/...`, `~/...`, `~`, or `X:\...`.
pub fn path_query(query: &str) -> bool {
    let bytes = query.as_bytes();
    query.starts_with('/') || query == "~" || query.starts_with("~/") || query.starts_with("~\\") || (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/'))
}

/// What a search of the index found.
struct Searched {
    /// The best `limit` hits.
    hits: Vec<FindHit>,
    /// How many matched in all.
    total: usize,
    /// How many of those lie in each thread's own folder, by thread id.
    threads: BTreeMap<String, u64>,
}

/// The thread whose own folder a path in the threads' segment lies in.
fn thread_in(path: &str, threads: &Path) -> Option<String> {
    Path::new(path).strip_prefix(threads).ok().and_then(|rest| rest.components().next()).and_then(|c| c.as_os_str().to_str()).map(str::to_owned)
}

/// Every segment searched: the best `limit` hits, how many matched, and how
/// many of those in each thread's own folder.
fn search(segments: &[Arc<Segment>], query: &str, filter: &Filter, limit: usize, now: i64, threads: Option<&Path>) -> Searched {
    let query = Query::of(query);
    if query.is_empty() {
        return Searched { hits: Vec::new(), total: 0, threads: BTreeMap::new() };
    }
    let mut per_thread: BTreeMap<String, u64> = BTreeMap::new();
    let held: Vec<(Arc<Segment>, Vec<Arc<Chunk>>)> = segments.iter().map(|s| (s.clone(), s.chunks())).collect();
    let root_text = filter.root.as_ref().map(|r| r.to_string_lossy().into_owned());
    let under_root = |path: &str| match &root_text {
        None => true,
        Some(root) => path.len() >= root.len() && path.starts_with(root.as_str()) && (path.len() == root.len() || matches!(path.as_bytes()[root.len()], b'/' | b'\\') || root.ends_with(['/', '\\'])),
    };
    let mut matched: Vec<(u32, u32, u32, u32, u32)> = Vec::new();
    for (s, (_, chunks)) in held.iter().enumerate() {
        for (c, chunk) in chunks.iter().enumerate() {
            for (e, entry) in chunk.entries.iter().enumerate() {
                if entry.mask & query.mask != query.mask || !filter.entry_ok(entry) {
                    continue;
                }
                let path = chunk.path(entry);
                let base = if query.ascii {
                    if !subsequence_ascii(&query.bytes, path.as_bytes()) {
                        continue;
                    }
                    rank(&query.bytes, path.as_bytes(), entry.name as usize, None)
                } else {
                    let chars: Vec<char> = path.chars().collect();
                    let at = path[..entry.name as usize].chars().count();
                    rank(&query.chars, &chars, at, None)
                };
                let Some(base) = base else { continue };
                if !under_root(path) {
                    continue;
                }
                let kind = if entry.flags & FOLDER != 0 { HitKind::Folder } else { HitKind::File };
                let score = (base + recency(entry.modified, now) + kind_bonus(kind)).min(SCORE_MOST - 1);
                if let (RootKind::Threads, Some(threads)) = (held[s].0.root.kind, threads) {
                    if let Some(thread) = thread_in(path, threads) {
                        *per_thread.entry(thread).or_default() += 1;
                    }
                }
                matched.push((score, entry.len, s as u32, c as u32, e as u32));
            }
        }
    }
    let total = matched.len();
    let path_of = |m: &(u32, u32, u32, u32, u32)| {
        let chunk = &held[m.2 as usize].1[m.3 as usize];
        chunk.path(&chunk.entries[m.4 as usize])
    };
    let order = |a: &(u32, u32, u32, u32, u32), b: &(u32, u32, u32, u32, u32)| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)).then_with(|| path_of(a).cmp(path_of(b)));
    if matched.len() > limit {
        matched.select_nth_unstable_by(limit, order);
        matched.truncate(limit);
    }
    matched.sort_by(order);
    let hits = matched
        .into_iter()
        .map(|(score, _, s, c, e)| {
            let (segment, chunks) = &held[s as usize];
            let chunk = &chunks[c as usize];
            let entry = &chunk.entries[e as usize];
            let path = chunk.path(entry);
            let name_at = entry.name as usize;
            let (parent, name) = split_at_name(path, name_at);
            let mut positions = Vec::new();
            let (path_matches, name_matches) = if query.ascii {
                rank(&query.bytes, path.as_bytes(), name_at, Some(&mut positions));
                let in_name: Vec<usize> = positions.iter().filter(|p| **p >= name_at).map(|p| p - name_at).collect();
                (utf16_of_bytes(path, &positions), utf16_of_bytes(name, &in_name))
            } else {
                let chars: Vec<char> = path.chars().collect();
                let at = path[..name_at].chars().count();
                rank(&query.chars, &chars, at, Some(&mut positions));
                let in_name: Vec<usize> = positions.iter().filter(|p| **p >= at).map(|p| p - at).collect();
                (utf16_of_chars(path, &positions), utf16_of_chars(name, &in_name))
            };
            let thread_id = match (segment.root.kind, threads) {
                (RootKind::Threads, Some(threads)) => thread_in(path, threads),
                _ => None,
            };
            FindHit {
                path: path.to_owned(),
                name: name.to_owned(),
                parent: parent.to_owned(),
                kind: if entry.flags & FOLDER != 0 { HitKind::Folder } else { HitKind::File },
                volume_id: segment.root.volume_id.clone(),
                thread_id,
                size: entry.size,
                modified: (entry.modified != NO_TIME).then_some(entry.modified),
                score,
                name_matches,
                path_matches,
                via: HitVia::Index,
            }
        })
        .collect();
    Searched { hits, total, threads: per_thread }
}

#[cfg(test)]
mod tests;
