//! The archives of folders sandbox jobs were sent lately, kept on the hub's
//! disk so the next job of the same folder is sent only what changed in it
//! (`jobs::fetch_folder`).
//!
//! An archive is found again two ways, each within its own bounds:
//!
//! - by the folder it is of ([`FolderKey`]): the same project, thread,
//!   machine and folder. Its machine wrote down what the folder was then
//!   (`pill-node sandbox-pack`), so it says that nothing changed, or packs
//!   what did, and the hub puts the folder together again ([`apply_delta`]);
//! - by the clean Git tree it is ([`CleanKey`]), for any thread of the same
//!   project: two checkouts of one commit are one archive. A thread's
//!   machine only says which tree its folder is, and whoever writes a folder
//!   writes its Git index too, so what is found so is an archive the hub
//!   wrote itself of the files in the machine's, and only once it reckoned the
//!   signature from its bytes, each file's object id among them
//!   ([`clean_copy`]): what one thread is sent for a tree is that tree, whoever
//!   packed it and whichever `tar` unpacks it.
//!
//! What a machine sends is read within [`LIMITS`] ([`each`]), however little
//! of it there is to unpack.
//!
//! An archive is gzip's or zstd's ([`Packing`]), told by its first bytes and by
//! nothing said of it. It is kept as its sandbox takes it, one put together
//! from what changed too, so a job that finds it compresses nothing; where
//! that job's provider takes gzip alone, it is made so once and kept beside it,
//! for the next such job ([`FolderCache::gzipped`]).
//!
//! Nothing here is ever needed: an archive not there, let go of or not whole
//! is packed and read again, whole. They are kept for an hour past their last
//! use, within [`MAX_BYTES`] and [`MAX_ENTRIES`], and none outlives the hub:
//! what a stopped one left is removed as it starts.

use std::cell::Cell;
use std::collections::HashSet;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use pill_proto::sandbox_jobs::{PACK_DELTA_DELETES, PACK_DELTA_FILES, PACK_DELTA_INFO, SANDBOX_ARCHIVE_MOST};
use pill_proto::{NodeId, ThreadId};
use sha2::Digest;

/// The folder they are kept in, in the one archives on their way are.
pub(crate) const DIR: &str = "folder-cache";
/// The most bytes and archives kept, those used longest ago let go first.
pub(crate) const MAX_BYTES: u64 = 1024 * 1024 * 1024;
pub(crate) const MAX_ENTRIES: usize = 32;
/// How long one is kept past its last use.
pub(crate) const TTL: Duration = Duration::from_secs(60 * 60);
/// How often those past it are looked for, were none asked for meanwhile.
pub(crate) const EXPIRE_EVERY: Duration = Duration::from_secs(5 * 60);
/// The most bytes a folder put together may unpack to.
const UNPACKED_MOST: u64 = 16 * 1024 * 1024 * 1024;
/// The most of an archive that is read, and held in memory, as it is.
const LIMITS: Limits = Limits { read: UNPACKED_MOST + 1024 * 1024 * 1024, heading: 256 * 1024, files: 500_000, names: 32 * 1024 * 1024 };
/// The most clean trees reckoned or waiting to be ([`FolderCache::to_check`]).
const CHECKS_MOST: usize = 4;
/// How hard an archive put together is compressed, as its machine does.
const LEVEL: flate2::Compression = flate2::Compression::new(2);
/// zstd's, and the most threads that compress one: of a 357 MB source tree, one
/// makes 108.5 MB in 1.0 s and four 108.8 MB in 0.28 s, where gzip's 2 makes
/// 113.8 MB in 2.6 s.
const ZSTD_LEVEL: i32 = 1;
const ZSTD_THREADS_MOST: usize = 4;
/// The widest window a zstd archive read may ask for, as its power of two: 8
/// MiB, which every reader is to allow (RFC 8878, 3.1.1.1.2), and wider than
/// any the levels used here make. A machine can have the hub hold no more.
const ZSTD_WINDOW_LOG_MOST: u32 = 23;
/// How a zstd frame begins (RFC 8878, 3.1.1).
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

/// What an archive is compressed with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Packing {
    /// What every provider, and every sandbox's own `tar`, takes.
    #[default]
    Gzip,
    Zstd,
}

impl Packing {
    /// What the archive at `archive` is, by its first bytes: gzip where they
    /// are not zstd's, for its reader to say what is wrong with it.
    pub fn of(archive: &Path) -> io::Result<Packing> {
        let mut start = Vec::with_capacity(ZSTD_MAGIC.len());
        std::fs::File::open(archive)?.take(ZSTD_MAGIC.len() as u64).read_to_end(&mut start)?;
        Ok(if start == ZSTD_MAGIC { Packing::Zstd } else { Packing::Gzip })
    }

    /// How the name of an archive kept ends.
    fn ending(self) -> &'static str {
        match self {
            Packing::Gzip => "tgz",
            Packing::Zstd => "tar.zst",
        }
    }
}

/// An archive's bytes unpacked: of all its gzip members or zstd frames, as
/// `gzip` and `zstd` themselves read them, so none after the first is there
/// for a sandbox alone.
pub(crate) enum Unpacker<R: BufRead> {
    Gzip(Box<flate2::bufread::MultiGzDecoder<R>>),
    Zstd(zstd::stream::read::Decoder<'static, R>),
}

impl<R: BufRead> Read for Unpacker<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Unpacker::Gzip(gzip) => gzip.read(buf),
            Unpacker::Zstd(zstd) => zstd.read(buf),
        }
    }
}

/// Opens the archive at `archive` to be unpacked, whichever it is.
pub(crate) fn unpacker(archive: &Path) -> io::Result<Unpacker<io::BufReader<std::fs::File>>> {
    let packing = Packing::of(archive)?;
    let from = io::BufReader::new(std::fs::File::open(archive)?);
    Ok(match packing {
        Packing::Gzip => Unpacker::Gzip(Box::new(flate2::bufread::MultiGzDecoder::new(from))),
        Packing::Zstd => Unpacker::Zstd(unzstd(from)?),
    })
}

/// Reads `from` as zstd's, within [`ZSTD_WINDOW_LOG_MOST`].
pub(crate) fn unzstd<R: BufRead>(from: R) -> io::Result<zstd::stream::read::Decoder<'static, R>> {
    let mut zstd = zstd::stream::read::Decoder::with_buffer(from)?;
    zstd.window_log_max(ZSTD_WINDOW_LOG_MOST)?;
    Ok(zstd)
}

/// What compresses an archive as it is written.
enum Compressor<W: Write> {
    Gzip(flate2::write::GzEncoder<W>),
    Zstd(zstd::stream::write::Encoder<'static, W>),
}

impl<W: Write> Compressor<W> {
    fn new(out: W, packing: Packing) -> io::Result<Compressor<W>> {
        Ok(match packing {
            Packing::Gzip => Compressor::Gzip(flate2::write::GzEncoder::new(out, LEVEL)),
            Packing::Zstd => {
                let mut zstd = zstd::stream::write::Encoder::new(out, ZSTD_LEVEL)?;
                // As gzip has one of its own: what comes out torn is told.
                zstd.include_checksum(true)?;
                let threads = std::thread::available_parallelism().map_or(1, usize::from).min(ZSTD_THREADS_MOST);
                if threads > 1 {
                    zstd.multithread(threads as u32)?;
                }
                Compressor::Zstd(zstd)
            }
        })
    }

    fn finish(self) -> io::Result<W> {
        match self {
            Compressor::Gzip(gzip) => gzip.finish(),
            Compressor::Zstd(zstd) => zstd.finish(),
        }
    }
}

impl<W: Write> Write for Compressor<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Compressor::Gzip(gzip) => gzip.write(buf),
            Compressor::Zstd(zstd) => zstd.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Compressor::Gzip(gzip) => gzip.flush(),
            Compressor::Zstd(zstd) => zstd.flush(),
        }
    }
}

/// Writes the archive at `from` again at `to`, gzipped, for a sandbox that
/// takes no other: the same tar, to the byte. Within the bounds one is read
/// and sent; of one past them, or not whole, nothing is left at `to`.
pub(crate) fn gzipped(from: &Path, to: &Path) -> Result<(), String> {
    gzipped_within(from, to, LIMITS.read, SANDBOX_ARCHIVE_MOST)
}

fn gzipped_within(from: &Path, to: &Path, read: u64, most: u64) -> Result<(), String> {
    let made = (|| {
        let mut tar = Metered { from: unpacker(from).map_err(unread)?, left: Rc::new(Cell::new((read, None))) };
        let mut out = compressed(to, most, Packing::Gzip)?;
        io::copy(&mut tar, &mut out).map_err(|err| format!("the folder could not be packed again as gzip: {err}"))?;
        written_whole(out)
    })();
    if made.is_err() {
        let _ = std::fs::remove_file(to);
    }
    made
}

/// Whose folder an archive is of, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FolderKey {
    /// The project of its thread, or the thread itself outside every one.
    pub group: String,
    pub thread: ThreadId,
    pub node: NodeId,
    /// As the job named it; none: the thread's own.
    pub folder: Option<String>,
}

/// Which clean Git tree an archive is, and for which project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CleanKey {
    pub group: String,
    pub tree: String,
    pub signature: String,
}

/// An archive kept. Its file is there as long as anything holds it, let go of
/// by the cache or not, and removed with the last that does.
#[derive(Debug)]
pub(crate) struct CachedArchive {
    path: PathBuf,
    size: u64,
    /// What its machine wrote the folder down under; none where it did not.
    sync_id: Option<String>,
    /// Its tree's fingerprint (`job_receipts::tree_fingerprint`), once read.
    pub fingerprint: OnceLock<String>,
    /// The clean tree and signature it was last said to be, and no copy of it
    /// was found to be: said so again, it is not read again.
    not_clean: Mutex<Option<(String, String)>>,
    /// Held as it is gzipped, so that is done once for all who wait.
    gzipping: Mutex<()>,
    /// The size of what it is gzipped ([`CachedArchive::gzip_path`]), once
    /// that is kept; none, as 0. Written only as the cache's entries are
    /// held, so what it counts of them does not change as it counts.
    gzip_size: AtomicU64,
}

impl CachedArchive {
    /// The one to be at `path`: whatever is there goes with it.
    fn at(path: PathBuf, sync_id: Option<String>) -> CachedArchive {
        CachedArchive { path, size: 0, sync_id, fingerprint: OnceLock::new(), not_clean: Mutex::default(), gzipping: Mutex::default(), gzip_size: AtomicU64::new(0) }
    }

    /// Where it is kept gzipped, beside it.
    fn gzip_path(path: &Path) -> PathBuf {
        let mut gzip = path.as_os_str().to_owned();
        gzip.push(".gz");
        gzip.into()
    }

    /// The bytes it takes on the disk, gzipped too where it is kept so.
    fn bytes(&self) -> u64 {
        self.size.saturating_add(self.gzip_size.load(Ordering::Relaxed))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn sync_id(&self) -> Option<&str> {
        self.sync_id.as_deref()
    }

    /// Puts it at `to`, in place of what is there.
    pub fn link_to(&self, to: &Path) -> io::Result<()> {
        if std::fs::metadata(&self.path)?.len() != self.size {
            return Err(io::Error::other("it is not whole any more"));
        }
        link_or_copy(&self.path, to, |from, to| std::fs::hard_link(from, to))
    }
}

impl Drop for CachedArchive {
    /// Removes its files, never on a thread that runs the hub's tasks: to let
    /// go of a large one takes a disk a while.
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.path);
        let gzip = (*self.gzip_size.get_mut() > 0).then(|| CachedArchive::gzip_path(&path));
        let remove = move || {
            let _ = std::fs::remove_file(path);
            if let Some(gzip) = gzip {
                let _ = std::fs::remove_file(gzip);
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(remove)),
            Err(_) => remove(),
        }
    }
}

/// `from` under another name, or, where the disk does not do that (another
/// one, or too many names), a copy: never part of one.
fn link_or_copy(from: &Path, to: &Path, link: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::remove_file(to) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    if link(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).map(|_| ()).inspect_err(|_| {
        let _ = std::fs::remove_file(to);
    })
}

/// What the cache holds an archive by.
#[derive(Debug)]
struct Entry {
    archive: Arc<CachedArchive>,
    used: Instant,
    folder: Option<FolderKey>,
    clean: Option<CleanKey>,
}

/// The archives kept ([the module](self)).
#[derive(Debug)]
pub(crate) struct FolderCache {
    dir: PathBuf,
    max_bytes: u64,
    max_entries: usize,
    ttl: Duration,
    /// The last used last.
    entries: Mutex<Vec<Entry>>,
    /// The clean trees reckoned now or waiting to be, at most
    /// [`CHECKS_MOST`]; and held as one is, so it is one at a time.
    to_check: Mutex<Vec<CleanKey>>,
    checking: Mutex<()>,
}

/// An archive said to be a clean tree, to be checked ([`CleanCheck::run`]).
pub(crate) struct CleanCheck {
    cache: Arc<FolderCache>,
    archive: Arc<CachedArchive>,
    key: CleanKey,
}

impl CleanCheck {
    /// Writes the archive anew, and finds what it wrote by its key from now on
    /// if that is that very tree, reckoned from its bytes. Blocks.
    pub fn run(self) {
        let _one = locked(&self.cache.checking);
        match self.copied() {
            Ok((copy, signature)) if signature == self.key.signature => self.cache.keep(&Arc::new(copy), None, Some(self.key.clone()), Instant::now()),
            // One that is not (line endings, a filter, an index that lies) is
            // still its own thread's folder, and no more.
            _ => *locked(&self.archive.not_clean) = Some((self.key.tree.clone(), self.key.signature.clone())),
        }
    }

    /// The hub's own copy of the archive, and what it signs as. One that comes
    /// to nothing is removed as any other archive is.
    fn copied(&self) -> Result<(CachedArchive, String), String> {
        // As the one it is of: that is how sandboxes here are sent theirs.
        let packing = Packing::of(self.archive.path()).map_err(unread)?;
        let mut copy = CachedArchive::at(self.cache.place(packing).map_err(unwritten)?, None);
        // One past all that is kept would only have the others let go of.
        let signature = clean_copy(self.archive.path(), &copy.path, packing, &self.key.tree, self.cache.max_bytes.min(SANDBOX_ARCHIVE_MOST), &LIMITS)?;
        copy.size = std::fs::metadata(&copy.path).map_err(unwritten)?.len();
        Ok((copy, signature))
    }
}

impl Drop for CleanCheck {
    fn drop(&mut self) {
        locked(&self.cache.to_check).retain(|key| *key != self.key);
    }
}

fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl FolderCache {
    /// Touches nothing on the disk ([`FolderCache::clear_left`]).
    pub fn new(dir: PathBuf) -> Arc<FolderCache> {
        FolderCache::with_limits(dir, MAX_BYTES, MAX_ENTRIES, TTL)
    }

    fn with_limits(dir: PathBuf, max_bytes: u64, max_entries: usize, ttl: Duration) -> Arc<FolderCache> {
        Arc::new(FolderCache { dir, max_bytes, max_entries, ttl, entries: Mutex::default(), to_check: Mutex::default(), checking: Mutex::default() })
    }

    /// Removes what a stopped hub left, before anything is kept.
    pub fn clear_left(&self) {
        match std::fs::remove_dir_all(&self.dir) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => eprintln!("pill-hub: the folders kept for sandbox jobs could not be removed: {err}"),
            _ => {}
        }
    }

    fn entries(&self) -> MutexGuard<'_, Vec<Entry>> {
        locked(&self.entries)
    }

    /// Where the next archive goes, in the folder they are kept in.
    fn place(&self, packing: Packing) -> io::Result<PathBuf> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut make = std::fs::DirBuilder::new();
        make.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&self.dir)?;
        // Never a name an earlier hub's was: what still held one removes it.
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        Ok(self.dir.join(format!("{since:x}-{}-{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed), packing.ending())))
    }

    /// Keeps the archive at `from`, which nothing writes to again, beside it.
    /// It is found by nothing yet, and gone with what this gives.
    pub fn add(&self, from: &Path, sync_id: Option<String>) -> io::Result<Arc<CachedArchive>> {
        let path = self.place(Packing::of(from)?)?;
        link_or_copy(from, &path, |from, to| std::fs::hard_link(from, to))?;
        let mut archive = CachedArchive::at(path, sync_id);
        archive.size = std::fs::metadata(&archive.path)?.len();
        Ok(Arc::new(archive))
    }

    /// `archive` is found by its folder from now on, in place of any other.
    pub fn keep_folder(&self, archive: &Arc<CachedArchive>, key: FolderKey) {
        self.keep(archive, Some(key), None, Instant::now());
    }

    fn keep(&self, archive: &Arc<CachedArchive>, folder: Option<FolderKey>, clean: Option<CleanKey>, now: Instant) {
        let mut entries = self.entries();
        let mut kept = match entries.iter().position(|entry| Arc::ptr_eq(&entry.archive, archive)) {
            Some(at) => entries.remove(at),
            None => Entry { archive: archive.clone(), used: now, folder: None, clean: None },
        };
        for entry in entries.iter_mut() {
            entry.folder.take_if(|had| Some(&*had) == folder.as_ref());
            entry.clean.take_if(|had| Some(&*had) == clean.as_ref());
        }
        kept.folder = folder.or(kept.folder);
        kept.clean = clean.or(kept.clean);
        kept.used = now;
        entries.push(kept);
        let gone = self.let_go(&mut entries, now);
        drop(entries);
        drop(gone);
    }

    /// Lets go of those nothing finds any more, past their time, and, the
    /// longest unused first, past the most kept. They are given back, for
    /// their files to be removed once `entries` is held no more.
    #[must_use]
    fn let_go(&self, entries: &mut Vec<Entry>, now: Instant) -> Vec<Entry> {
        let mut gone: Vec<Entry> = entries.extract_if(.., |entry| (entry.folder.is_none() && entry.clean.is_none()) || now.saturating_duration_since(entry.used) >= self.ttl).collect();
        let mut bytes: u64 = entries.iter().map(|entry| entry.archive.bytes()).sum();
        let mut past = 0;
        while entries.len() - past > self.max_entries || bytes > self.max_bytes {
            bytes -= entries[past].archive.bytes();
            past += 1;
        }
        gone.extend(entries.drain(..past));
        gone
    }

    /// Lets go of those past their time.
    pub fn expire(&self) {
        let gone = self.let_go(&mut self.entries(), Instant::now());
        drop(gone);
    }

    /// The last archive of a folder, held from now on: whatever the cache
    /// lets go of meanwhile, its file stays until this is dropped.
    pub fn folder(&self, key: &FolderKey) -> Option<Arc<CachedArchive>> {
        self.folder_at(key, Instant::now())
    }

    fn folder_at(&self, key: &FolderKey, now: Instant) -> Option<Arc<CachedArchive>> {
        let mut entries = self.entries();
        let gone = self.let_go(&mut entries, now);
        let at = entries.iter().position(|entry| entry.folder.as_ref() == Some(key));
        let found = at.map(|at| used(&mut entries, at, now));
        drop(entries);
        drop(gone);
        found
    }

    /// The clean trees kept for a project, by their signatures, the last used
    /// first, each held from now on as [`FolderCache::folder`] says.
    pub fn clean_trees(&self, group: &str) -> Vec<(CleanKey, Arc<CachedArchive>)> {
        let mut entries = self.entries();
        let gone = self.let_go(&mut entries, Instant::now());
        let found = entries.iter().rev().filter_map(|entry| Some((entry.clean.clone().filter(|key| key.group == group)?, entry.archive.clone()))).collect();
        drop(entries);
        drop(gone);
        found
    }

    /// `archive` was used now.
    pub fn touch(&self, archive: &Arc<CachedArchive>) {
        let mut entries = self.entries();
        if let Some(at) = entries.iter().position(|entry| Arc::ptr_eq(&entry.archive, archive)) {
            used(&mut entries, at, Instant::now());
        }
    }

    /// Writes `archive`, which `from` is too, gzipped at `to` ([`gzipped`]),
    /// and keeps that beside it: whoever asks next is given the same, with
    /// nothing compressed. It counts as the archive's own bytes, and goes with
    /// it; what would be past all that is kept is only written. Blocks.
    pub fn gzipped(&self, archive: &CachedArchive, from: &Path, to: &Path) -> Result<(), String> {
        let _one = locked(&archive.gzipping);
        let (kept, size) = (CachedArchive::gzip_path(&archive.path), archive.gzip_size.load(Ordering::Relaxed));
        let whole = size > 0 && std::fs::metadata(&kept).is_ok_and(|there| there.len() == size);
        if whole && link_or_copy(&kept, to, |from, to| std::fs::hard_link(from, to)).is_ok() {
            return Ok(());
        }
        gzipped(from, to)?;
        let size = std::fs::metadata(to).map_or(0, |made| made.len());
        if size == 0 || archive.size.saturating_add(size) > self.max_bytes || link_or_copy(to, &kept, |from, to| std::fs::hard_link(from, to)).is_err() {
            return Ok(());
        }
        let mut entries = self.entries();
        archive.gzip_size.store(size, Ordering::Relaxed);
        let gone = self.let_go(&mut entries, Instant::now());
        drop(entries);
        drop(gone);
        Ok(())
    }

    /// A folder's archive is found no more: it was no use.
    pub fn forget(&self, archive: &Arc<CachedArchive>) {
        let gone: Vec<Entry> = self.entries().extract_if(.., |entry| Arc::ptr_eq(&entry.archive, archive)).collect();
        drop(gone);
    }

    /// `archive`, said to be the clean tree `key`, to be checked. None where
    /// it need not be (one is found so already, or is being checked, or this
    /// one was and is not) or [`CHECKS_MOST`] wait: it is then only not found
    /// by its tree, until it is next said to be one.
    pub fn to_check(self: &Arc<Self>, archive: &Arc<CachedArchive>, key: CleanKey) -> Option<CleanCheck> {
        if locked(&archive.not_clean).as_ref().is_some_and(|(tree, signature)| (tree, signature) == (&key.tree, &key.signature)) || self.entries().iter().any(|entry| entry.clean.as_ref() == Some(&key)) {
            return None;
        }
        let mut waiting = locked(&self.to_check);
        if waiting.len() >= CHECKS_MOST || waiting.contains(&key) {
            return None;
        }
        waiting.push(key.clone());
        Some(CleanCheck { cache: self.clone(), archive: archive.clone(), key })
    }
}

/// The archive at `at`, used `now`: the last to be let go.
fn used(entries: &mut Vec<Entry>, at: usize, now: Instant) -> Arc<CachedArchive> {
    let mut entry = entries.remove(at);
    entry.used = now;
    let archive = entry.archive.clone();
    entries.push(entry);
    archive
}

/// The most that is read of one archive, unpacked, and held of it at once: a
/// machine may send a few KiB that unpack to any size.
#[derive(Clone, Copy)]
struct Limits {
    /// All of its bytes, its headers and what follows its last entry too.
    read: u64,
    /// Those before one entry's own: its header, and the names too long for
    /// it, which are read into memory whole.
    heading: u64,
    /// The names held of it, and their bytes, with those of where its links
    /// lead where these are held too.
    files: usize,
    names: usize,
}

impl Limits {
    /// Takes the room a name held takes.
    fn hold(&mut self, name: &[u8]) -> Result<(), String> {
        let left = self.files.checked_sub(1).zip(self.names.checked_sub(name.len()));
        (self.files, self.names) = left.ok_or(TOO_MANY_NAMES)?;
        Ok(())
    }

    /// Takes the room where a link held leads takes, beside its name's.
    fn hold_target(&mut self, target: &[u8]) -> Result<(), String> {
        self.names = self.names.checked_sub(target.len()).ok_or(TOO_MANY_NAMES)?;
        Ok(())
    }
}

const TOO_MANY_NAMES: &str = "it names more files than are put together";

/// What is unpacked, `left` of it at most (all of it, and until its next
/// entry): past either, it fails.
struct Metered<R> {
    from: R,
    left: Rc<Cell<(u64, Option<u64>)>>,
}

impl<R: Read> Read for Metered<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let (all, heading) = self.left.get();
        let most = heading.map_or(all, |heading| heading.min(all));
        // One byte past it tells what ends there from what goes on.
        let len = buf.len().min(usize::try_from(most).unwrap_or(usize::MAX).saturating_add(1));
        let n = self.from.read(&mut buf[..len])? as u64;
        if n > most {
            return Err(io::Error::other(if most < all { "a name in it is too long" } else { "it unpacks to more than a folder may" }));
        }
        self.left.set((all - n, heading.map(|heading| heading - n)));
        Ok(n as usize)
    }
}

/// An archive's bytes, as they are read.
type Unzipped = Metered<Unpacker<io::BufReader<std::fs::File>>>;

/// Gives `of` each entry of the archive at `archive`, and reads all of it
/// within `limits`: to its last byte, as the sum it ends with is checked only
/// there. Nothing may follow its last entry but zeros: another `tar` than
/// this one might go on to read it.
fn each(archive: &Path, limits: &Limits, of: impl FnMut(&mut tar::Entry<'_, Unzipped>) -> Result<(), String>) -> Result<(), String> {
    each_as(archive, limits, false, of)
}

/// As [`each`]; or, `raw`, each header there is as an entry of its own, those
/// too that only hold a name too long for the one after them.
fn each_as(archive: &Path, limits: &Limits, raw: bool, of: impl FnMut(&mut tar::Entry<'_, Unzipped>) -> Result<(), String>) -> Result<(), String> {
    let from = unpacker(archive).map_err(|err| format!("an archive could not be opened: {err}"))?;
    each_in(from, limits, raw, of).map(drop)
}

/// As [`each_as`], of a tar already unzipped, given back read to its end.
fn each_in<R: Read>(from: R, limits: &Limits, raw: bool, mut of: impl FnMut(&mut tar::Entry<'_, Metered<R>>) -> Result<(), String>) -> Result<R, String> {
    let left = Rc::new(Cell::new((limits.read, None)));
    let until_next = |most| left.set((left.get().0, most));
    let mut archive = tar::Archive::new(Metered { from, left: left.clone() });
    let mut entries = archive.entries().map_err(unread)?.raw(raw);
    loop {
        until_next(Some(limits.heading));
        let Some(entry) = entries.next() else { break };
        let mut entry = entry.map_err(unread)?;
        until_next(None);
        of(&mut entry)?;
        // What is left of it is no part of the next one's heading.
        io::copy(&mut entry, &mut io::sink()).map_err(unread)?;
    }
    until_next(None);
    let (mut rest, mut buf) = (archive.into_inner(), [0; 8192]);
    loop {
        match rest.read(&mut buf).map_err(unread)? {
            0 => return Ok(rest.from),
            n if buf[..n].iter().any(|b| *b != 0) => return Err("an archive goes on past its end".into()),
            _ => {}
        }
    }
}

fn unread(err: io::Error) -> String {
    format!("an archive could not be read: {err}")
}

/// A file or link of an archive, as every `tar` reads it.
pub(crate) struct Told {
    /// Below the folder, with no `./` before it.
    pub name: Vec<u8>,
    pub mode: u32,
    /// Where a link leads; none: a file.
    pub target: Option<Vec<u8>>,
}

/// Gives `of` each file and link of a tar already unzipped, with a file's
/// bytes, and gives the tar back read to its end. One that holds anything
/// else, or that another `tar` might unpack as other files than these
/// ([`is_plainly_told`]), fails; so does one past [`LIMITS`]. It is read once.
///
/// Some also differ in what they make of a name or target too long for its
/// header that no NUL ends (GNU `tar` reads on into what fills its last
/// block), of a file that says where it leads (busybox makes an empty one a
/// hard link), and of a link whose own header does not, whatever the entry
/// before it says (bsdtar makes it a file).
pub(crate) fn each_told<R: Read>(from: R, of: impl FnMut(Told, &mut dyn Read) -> Result<(), String>) -> Result<R, String> {
    each_told_within(from, &LIMITS, of)
}

fn each_told_within<R: Read>(from: R, limits: &Limits, mut of: impl FnMut(Told, &mut dyn Read) -> Result<(), String>) -> Result<R, String> {
    use tar::EntryType;
    let mut room = *limits;
    // What the entries before a file's own say of it, too long for its header.
    let (mut long_name, mut long_target) = (None, None);
    let from = each_in(from, limits, true, |entry| {
        if !is_plainly_told(entry.header()) {
            return Err(NOT_PLAIN.into());
        }
        let long = match entry.header().entry_type() {
            EntryType::GNULongName => &mut long_name,
            EntryType::GNULongLink => &mut long_target,
            kind @ (EntryType::Regular | EntryType::Symlink) => {
                let name = long_name.take().unwrap_or_else(|| entry.path_bytes().into_owned());
                let mut plain = &name[..];
                while let Some(rest) = plain.strip_prefix(b"./") {
                    plain = rest;
                }
                if !is_plain_name(plain) {
                    return Err(NOT_PLAIN.into());
                }
                room.hold(plain)?;
                let own = &entry.header().as_old().linkname;
                let target = match (kind, long_target.take()) {
                    (EntryType::Symlink, Some(target)) if own[0] != 0 => Some(whole_target(target, entry.size())?),
                    (EntryType::Symlink, None) => Some(target_of(entry)?),
                    (EntryType::Regular, None) if own.iter().all(|b| *b == 0) => None,
                    _ => return Err(NOT_PLAIN.into()),
                };
                if let Some(target) = &target {
                    room.hold_target(target)?;
                }
                return of(Told { name: plain.to_vec(), mode: entry.header().mode().map_err(unread)?, target }, entry);
            }
            _ => return Err(NOT_PLAIN.into()),
        };
        if entry.size() > limits.heading {
            return Err("a name in an archive is too long".into());
        }
        let mut text = Vec::new();
        entry.read_to_end(&mut text).map_err(unread)?;
        if text.pop() != Some(0) {
            return Err(NOT_PLAIN.into());
        }
        long.replace(text).map_or(Ok(()), |_| Err(NOT_PLAIN.into()))
    })?;
    if long_name.is_some() || long_target.is_some() {
        return Err(NOT_PLAIN.into());
    }
    Ok(from)
}

/// Why an archive is not taken for the files this reads in it.
pub(crate) const NOT_PLAIN: &str = "an archive holds what not every tar unpacks alike";

/// An entry's name in the folder.
fn name_of(entry: &tar::Entry<'_, impl Read>) -> Vec<u8> {
    let name = entry.path_bytes();
    name.strip_prefix(b"./").unwrap_or(&name).to_vec()
}

/// Where a link leads: some name, whole, and no bytes beside it.
fn target_of(entry: &tar::Entry<'_, impl Read>) -> Result<Vec<u8>, String> {
    whole_target(entry.link_name_bytes().map(|target| target.into_owned()).unwrap_or_default(), entry.size())
}

/// `target`, of a link that holds `size` bytes, where it is one's.
fn whole_target(target: Vec<u8>, size: u64) -> Result<Vec<u8>, String> {
    if size != 0 || target.is_empty() || target.contains(&0) {
        return Err("an archive holds a link that is none".into());
    }
    Ok(target)
}

/// Whether `name` is a file's below the folder it is in, and no other way of
/// naming it.
fn is_plain_name(name: &[u8]) -> bool {
    !name.contains(&0) && name.split(|b| *b == b'/').all(|part| !part.is_empty() && part != b"." && part != b"..")
}

/// Puts a folder together at `to`: every file and link of the archive at
/// `base` but those the delta at `delta` says are gone or holds itself, then
/// those it holds, each with its name, mode, time and target as they are. Of
/// one that is not a delta of `base_id`, holds anything but files and links
/// below the folder, or says a file is gone that was not there, nothing is
/// put at `to`; nor of one past `most` bytes. It is written as `packing`,
/// whatever either of them is.
pub(crate) fn apply_delta(base: &Path, base_id: &str, delta: &Path, to: &Path, packing: Packing, most: u64) -> Result<(), String> {
    apply_delta_within(base, base_id, delta, to, packing, most, &LIMITS)
}

fn apply_delta_within(base: &Path, base_id: &str, delta: &Path, to: &Path, packing: Packing, most: u64, limits: &Limits) -> Result<(), String> {
    let (gone, held) = delta_names(delta, base_id, *limits)?;
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let made = (|| {
        write_archive(&part, most, packing, |out| {
            let mut left = UNPACKED_MOST;
            // A name may be there more than once (Git lists a file in conflict
            // once a side): each of them is gone.
            let mut removed: HashSet<&[u8]> = HashSet::new();
            each(base, limits, |entry| {
                let name = name_of(entry);
                if let Some(name) = gone.get(&name) {
                    removed.insert(name);
                } else if !held.contains(&name) {
                    copy(out, entry, &name, &mut left)?;
                }
                Ok(())
            })?;
            if removed.len() != gone.len() {
                return Err("it says files are gone that were not there".to_owned());
            }
            each(delta, limits, |entry| {
                let name = entry.path_bytes().into_owned();
                name.strip_prefix(PACK_DELTA_FILES.as_bytes()).map_or(Ok(()), |name| copy(out, entry, name, &mut left))
            })
        })?;
        std::fs::rename(&part, to).map_err(unwritten)
    })();
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    made
}

/// An archive being written by the hub.
type Written = tar::Builder<Compressor<io::BufWriter<Capped>>>;

/// Writes the archive at `to`, of what `with` puts in it and `most` bytes at
/// most. One it fails to write whole is for the caller to remove.
fn write_archive(to: &Path, most: u64, packing: Packing, with: impl FnOnce(&mut Written) -> Result<(), String>) -> Result<(), String> {
    let mut out = tar::Builder::new(compressed(to, most, packing)?);
    with(&mut out)?;
    written_whole(out.into_inner().map_err(unwritten)?)
}

/// A new file at `to`, of `most` bytes at most, for what is written to it
/// compressed.
fn compressed(to: &Path, most: u64, packing: Packing) -> Result<Compressor<io::BufWriter<Capped>>, String> {
    let file = std::fs::File::create(to).map_err(unwritten)?;
    Compressor::new(io::BufWriter::new(Capped { out: file, left: most }), packing).map_err(unwritten)
}

/// Writes what is left of it, to its last byte.
fn written_whole(out: Compressor<io::BufWriter<Capped>>) -> Result<(), String> {
    out.finish().and_then(|out| out.into_inner().map_err(io::IntoInnerError::into_error)).map(drop).map_err(unwritten)
}

fn unwritten(err: io::Error) -> String {
    format!("the folder could not be put together: {err}")
}

/// The names in a delta, each as its bytes are.
type Names = HashSet<Vec<u8>>;

/// The names a delta of `base_id` says are gone, and those it holds, all of it
/// read and found to be one.
fn delta_names(delta: &Path, base_id: &str, limits: Limits) -> Result<(Names, Names), String> {
    // Its first two entries say what it is.
    let note = |entry: &mut tar::Entry<'_, Unzipped>, name: &str, most: usize| -> Result<Vec<u8>, String> {
        if *entry.path_bytes() != *name.as_bytes() || entry.header().entry_type() != tar::EntryType::Regular || entry.size() > most as u64 {
            return Err("it does not say what it is".into());
        }
        let mut text = Vec::new();
        entry.read_to_end(&mut text).map_err(unread)?;
        Ok(text)
    };
    let (mut gone, mut held, mut room, mut read) = (Names::new(), Names::new(), limits, 0u64);
    each(delta, &limits, |entry| {
        read += 1;
        match read {
            1 if note(entry, PACK_DELTA_INFO, 4096)? != format!("v=1\nbase={base_id}\n").as_bytes() => return Err("it is of another pack".into()),
            1 => {}
            2 => {
                let deletes = note(entry, PACK_DELTA_DELETES, limits.names + limits.files)?;
                if deletes.last().is_some_and(|last| *last != 0) {
                    return Err("its names are cut short".into());
                }
                for name in deletes.split_inclusive(|b| *b == 0) {
                    let name = &name[..name.len() - 1];
                    room.hold(name)?;
                    gone.insert(name.to_vec());
                }
            }
            _ => {
                let name = entry.path_bytes();
                let name = name.strip_prefix(PACK_DELTA_FILES.as_bytes()).filter(|name| is_plain_name(name)).ok_or("it holds what is no file of the folder")?;
                room.hold(name)?;
                match entry.header().entry_type() {
                    tar::EntryType::Regular => {}
                    tar::EntryType::Symlink => drop(target_of(entry)?),
                    _ => return Err("it holds what is no file of the folder".into()),
                }
                if !held.insert(name.to_vec()) {
                    return Err("it holds what is no file of the folder".into());
                }
            }
        }
        Ok(())
    })?;
    if read < 2 {
        return Err("it does not say what it is".into());
    }
    if !gone.iter().all(|name| is_plain_name(name)) || !gone.is_disjoint(&held) {
        return Err("it names what is no file of the folder".into());
    }
    Ok((gone, held))
}

/// Writes `entry` under `name`, as its machine would have.
fn copy<W: Write>(out: &mut tar::Builder<W>, entry: &mut tar::Entry<'_, impl Read>, name: &[u8], left: &mut u64) -> Result<(), String> {
    use tar::EntryType;
    let from = entry.header();
    let kind = from.entry_type();
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(kind);
    header.set_mode(from.mode().map_err(unread)?);
    header.set_mtime(from.mtime().map_err(unread)?);
    header.set_uid(0);
    header.set_gid(0);
    let size = entry.size();
    header.set_size(size);
    *left = left.checked_sub(size).ok_or("the folder is too large to put together")?;
    match kind {
        EntryType::Regular => {}
        EntryType::Symlink => {
            let target = target_of(entry)?;
            header.as_old_mut().linkname = field(out, EntryType::GNULongLink, &target).map_err(unwritten)?;
        }
        _ => return Err("an archive holds what is no file or link".into()),
    }
    header.as_old_mut().name = field(out, EntryType::GNULongName, name).map_err(unwritten)?;
    header.set_cksum();
    let mut data = Counted { from: entry, read: 0 };
    out.append(&header, &mut data).map_err(unwritten)?;
    if data.read != size {
        return Err("an archive is cut short".into());
    }
    Ok(())
}

/// What a header's field of 100 bytes holds of `text`: all of it, or, `text`
/// written whole in a `long` entry before it, a stand-in no reader uses (as
/// `pill-node` writes them).
fn field<W: Write>(out: &mut tar::Builder<W>, long: tar::EntryType, text: &[u8]) -> io::Result<[u8; 100]> {
    let mut field = [0; 100];
    if let Some(whole) = field.get_mut(..text.len()) {
        whole.copy_from_slice(text);
        return Ok(field);
    }
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(long);
    header.set_mode(0o644);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_size(text.len() as u64 + 1);
    const LONG: &[u8] = b"././@LongLink";
    header.as_old_mut().name[..LONG.len()].copy_from_slice(LONG);
    header.set_cksum();
    out.append(&header, text.chain(&b"\0"[..]))?;
    const STAND_IN: &[u8] = b"pill-long-name";
    field[..STAND_IN.len()].copy_from_slice(STAND_IN);
    Ok(field)
}

/// How many bytes were read of it.
struct Counted<R> {
    from: R,
    read: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.from.read(buf)?;
        self.read += n as u64;
        Ok(n)
    }
}

/// A file that takes `left` bytes more and then none.
struct Capped {
    out: std::fs::File,
    left: u64,
}

impl Write for Capped {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.left = self.left.checked_sub(buf.len() as u64).ok_or_else(|| io::Error::other("it is past the most a sandbox is sent"))?;
        self.out.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Writes the files of the machine's archive at `archive` into one of the
/// hub's own at `to`, and gives what that signs as ([`signature_within`]):
/// what is signed is what a sandbox is sent, its headers the hub's, so no
/// `tar` can find in it what this one does not. The machine's own is refused
/// all the same where another `tar` might read it as other files than these:
/// no machine's packer writes one so.
fn clean_copy(archive: &Path, to: &Path, packing: Packing, tree: &str, most: u64, limits: &Limits) -> Result<String, String> {
    use tar::EntryType;
    each_as(archive, limits, true, |entry| match entry.header().entry_type() {
        EntryType::Regular | EntryType::Symlink | EntryType::GNULongName | EntryType::GNULongLink if is_plainly_told(entry.header()) => Ok(()),
        _ => Err(NOT_TOLD.into()),
    })?;
    write_archive(to, most, packing, |out| {
        let mut left = UNPACKED_MOST;
        each(archive, limits, |entry| {
            let name = name_of(entry);
            if !is_plain_name(&name) {
                return Err(NOT_TOLD.into());
            }
            copy(out, entry, &name, &mut left)
        })
    })?;
    signature_within(to, tree, *limits)
}

/// Why an archive is not looked at as a clean tree's.
const NOT_TOLD: &str = "an archive holds what no clean tree is told by";

/// What a pack of the clean Git tree `tree` would sign this archive as, were
/// it that tree's files (`pill_proto::sandbox_jobs::PACK_CLEAN_TREE`): the
/// SHA-256 of the tree's id and a line for each file, sorted by name, of its
/// name, permissions, size (a link's: `l`, and its target's length) and the
/// id Git gives an object of its bytes. Reckoned from the archive alone.
///
/// None for one whose lines might be those of other files: a name in it holds
/// what parts a line, or is there twice.
fn signature_within(archive: &Path, tree: &str, limits: Limits) -> Result<String, String> {
    use tar::EntryType;
    let sha256 = tree.len() == 64;
    let mut lines: Vec<(Vec<u8>, String)> = Vec::new();
    let mut room = limits;
    each(archive, &limits, |entry| {
        let name = name_of(entry);
        if !is_plain_name(&name) || name.iter().any(|b| matches!(b, b'\x01' | b'\n')) {
            return Err(NOT_TOLD.into());
        }
        room.hold(&name)?;
        let (mode, size, object) = match entry.header().entry_type() {
            EntryType::Regular => {
                let (mode, size) = (entry.header().mode().map_err(unread)?, entry.size());
                (permissions(mode), size, object_id(sha256, size, entry).map_err(unread)?)
            }
            EntryType::Symlink => {
                let target = target_of(entry)?;
                ("l".to_owned(), target.len() as u64, object_id(sha256, target.len() as u64, &mut &target[..]).map_err(unread)?)
            }
            _ => return Err("an archive holds what is no file or link".into()),
        };
        lines.push((name, format!("\x01{mode}\x01{size}\x01{object}\n")));
        Ok(())
    })?;
    lines.sort();
    if lines.windows(2).any(|two| two[0].0 == two[1].0) {
        return Err("an archive holds a file twice".into());
    }
    let mut sum = sha2::Sha256::new();
    sum.update(format!("tree {tree}\n"));
    for (name, rest) in &lines {
        sum.update(name);
        sum.update(rest);
    }
    Ok(crate::keys::hex(&sum.finalize()))
}

/// Whether every `tar` reads a header as this one does. They differ in what
/// they make of one of neither format, of what one of GNU's holds where the
/// other's has the start of a name, and of a number written as no `tar` writes
/// it (its sum's too: one that cannot read that passes over the entry).
fn is_plainly_told(header: &tar::Header) -> bool {
    let number = |field: &[u8]| {
        let digits = field.iter().take_while(|b| matches!(b, b'0'..=b'7')).count();
        digits > 0 && field[digits..].iter().all(|b| matches!(b, 0 | b' '))
    };
    let known = header.as_ustar().is_some() || (header.as_gnu().is_some() && header.as_bytes()[345..].iter().all(|b| *b == 0));
    let old = header.as_old();
    known && number(&old.mode) && number(&old.size) && number(&old.cksum)
}

/// The id Git gives `size` bytes of `from` as a file's: the SHA-1 (the SHA-256,
/// in a repository of those) of `blob <size>`, a NUL and the bytes.
fn object_id(sha256: bool, size: u64, from: &mut impl Read) -> io::Result<String> {
    fn of<D: Digest>(size: u64, from: &mut impl Read) -> io::Result<String> {
        let mut sum = D::new();
        sum.update(format!("blob {size}\0"));
        let mut buf = vec![0; 64 * 1024];
        loop {
            match from.read(&mut buf)? {
                0 => return Ok(crate::keys::hex(&sum.finalize())),
                n => sum.update(&buf[..n]),
            }
        }
    }
    if sha256 { of::<sha2::Sha256>(size, from) } else { of::<sha1::Sha1>(size, from) }
}

/// A file's permissions as `ls -l` shows them.
fn permissions(mode: u32) -> String {
    let mut said = String::from("-");
    for (shift, special, letter) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
        let bits = mode >> shift;
        said.push(if bits & 4 != 0 { 'r' } else { '-' });
        said.push(if bits & 2 != 0 { 'w' } else { '-' });
        said.push(match (mode & special != 0, bits & 1 != 0) {
            (false, false) => '-',
            (false, true) => 'x',
            (true, true) => letter,
            (true, false) => letter.to_ascii_uppercase(),
        });
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job_receipts::tree_fingerprint;
    use pill_proto::IdGen;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!("pill-folder-cache-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        /// A file of `len` bytes to keep.
        fn sized(&self, name: &str, len: usize) -> PathBuf {
            let at = self.0.join(name);
            // Another file, never one kept before written over.
            let _ = std::fs::remove_file(&at);
            std::fs::write(&at, vec![b'x'; len]).unwrap();
            at
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A file (its mode and bytes) or a link (its target).
    #[derive(Clone)]
    enum Is {
        File(u32, Vec<u8>),
        Link(Vec<u8>),
        Dir,
    }

    fn text(of: &str) -> Is {
        Is::File(0o644, of.into())
    }

    /// An archive of `files` at `at`, as `pill-node` writes one, each name
    /// after `under`; `notes` first, as they are.
    fn archive(at: &Path, notes: &[(&str, &[u8])], under: &str, files: &[(&[u8], Is)]) {
        let file = std::fs::File::create(at).unwrap();
        let mut out = tar::Builder::new(flate2::write::GzEncoder::new(file, LEVEL));
        let notes = notes.iter().map(|(name, bytes)| (name.as_bytes().to_vec(), Is::File(0o600, bytes.to_vec())));
        for (n, (name, is)) in notes.chain(files.iter().map(|(name, is)| ([under.as_bytes(), name].concat(), is.clone()))).enumerate() {
            let mut header = tar::Header::new_gnu();
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(1_000 + n as u64);
            header.set_size(0);
            let data = match is {
                Is::File(mode, bytes) => {
                    header.set_mode(mode);
                    header.set_size(bytes.len() as u64);
                    bytes
                }
                Is::Link(target) => {
                    header.set_mode(0o777);
                    header.set_entry_type(tar::EntryType::Symlink);
                    header.as_old_mut().linkname = field(&mut out, tar::EntryType::GNULongLink, &target).unwrap();
                    Vec::new()
                }
                Is::Dir => {
                    header.set_mode(0o755);
                    header.set_entry_type(tar::EntryType::Directory);
                    Vec::new()
                }
            };
            header.as_old_mut().name = field(&mut out, tar::EntryType::GNULongName, &name).unwrap();
            header.set_cksum();
            out.append(&header, &data[..]).unwrap();
        }
        out.into_inner().unwrap().finish().unwrap();
    }

    /// The archive at `from` again at `to`, its bytes as `packing`'s.
    fn again(from: &Path, to: &Path, packing: Packing) {
        let mut out = compressed(to, 1 << 30, packing).unwrap();
        io::copy(&mut unpacker(from).unwrap(), &mut out).unwrap();
        written_whole(out).unwrap();
    }

    fn unpacked(archive: &Path) -> Vec<u8> {
        let mut out = Vec::new();
        unpacker(archive).unwrap().read_to_end(&mut out).unwrap();
        out
    }

    const INFO: &[u8] = b"v=1\nbase=p1\n";

    fn signature_of(archive: &Path, tree: &str) -> Result<String, String> {
        signature_within(archive, tree, LIMITS)
    }

    /// What the hub's own copy of `archive` signs as, written beside it.
    fn copy_signs(archive: &Path, tree: &str) -> Result<String, String> {
        clean_copy(archive, &archive.with_extension("copy"), Packing::Gzip, tree, 1 << 20, &LIMITS)
    }

    /// What was sent before put together with what changed since is what a
    /// whole pack of the folder would be now: the same tree to a receipt.
    #[test]
    fn a_folder_put_together_is_the_folder_packed_whole() {
        let dir = Dir::new("parity");
        let at = |name: &str| dir.0.join(name);
        let (long, far) = ([b"d/".repeat(70), b"f".repeat(130)].concat(), b"/nowhere/".repeat(20));
        let raw = [&b"\xff\xfe"[..], &b"n".repeat(120)].concat();
        let same: Vec<(&[u8], Is)> = vec![(b"src/lib.rs", text("pub fn a() {}")), (b"run.sh", Is::File(0o755, b"#!/bin/sh".to_vec())), (&long, text("deep")), (b"far", Is::Link(far.clone())), (&raw, text("raw")), (b"empty", text(""))];
        let old: Vec<(&[u8], Is)> = vec![(b"edited", text("old")), (b"mode", text("m")), (b"led", Is::Link(b"run.sh".to_vec())), (b"gone", text("gone")), (b"sub/gone", text("x")), (b"turned", text("a file")), (b"dir/inner", text("i"))];
        let then = [same.clone(), old].concat();
        let new: Vec<(&[u8], Is)> = vec![(b"edited", text("new and longer")), (b"mode", Is::File(0o755, b"m".to_vec())), (b"led", Is::Link(far.clone())), (b"turned", Is::Link(b"edited".to_vec())), (b"dir", text("was a folder")), (b"added", text("added"))];
        let now = [same, new.clone()].concat();
        archive(&at("then.tgz"), &[], "", &then);
        archive(&at("now.tgz"), &[], "", &now);
        archive(&at("delta.tgz"), &[(PACK_DELTA_INFO, INFO), (PACK_DELTA_DELETES, b"dir/inner\0gone\0sub/gone\0")], PACK_DELTA_FILES, &new);
        apply_delta(&at("then.tgz"), "p1", &at("delta.tgz"), &at("made.tgz"), Packing::Gzip, 1 << 20).unwrap();
        assert_eq!(tree_fingerprint(&at("made.tgz")).unwrap(), tree_fingerprint(&at("now.tgz")).unwrap());
        assert_ne!(tree_fingerprint(&at("made.tgz")).unwrap(), tree_fingerprint(&at("then.tgz")).unwrap());
        assert!(!at("made.tgz.part").exists());

        // Its times too, those of each archive its files came from.
        let times = |name: &str| {
            let mut times = std::collections::HashMap::new();
            each(&at(name), &LIMITS, |entry| {
                times.insert(entry.path_bytes().into_owned(), entry.header().mtime().unwrap());
                Ok(())
            })
            .unwrap();
            times
        };
        let (made, had, sent) = (times("made.tgz"), times("then.tgz"), times("delta.tgz"));
        assert_eq!(made[&b"src/lib.rs"[..]], had[&b"src/lib.rs"[..]]);
        assert_eq!(made[&b"edited"[..]], sent[&b"f/edited"[..]]);

        // Any `tar` reads it, and it is a base as any other.
        assert!(std::process::Command::new("tar").arg("-tzf").arg(at("made.tgz")).output().unwrap().status.success());
        archive(&at("none.tgz"), &[(PACK_DELTA_INFO, INFO), (PACK_DELTA_DELETES, b"")], PACK_DELTA_FILES, &[]);
        apply_delta(&at("made.tgz"), "p1", &at("none.tgz"), &at("again.tgz"), Packing::Gzip, 1 << 20).unwrap();
        assert_eq!(tree_fingerprint(&at("again.tgz")).unwrap(), tree_fingerprint(&at("now.tgz")).unwrap());
    }

    /// A folder is put together as its sandbox takes it, whatever its base and
    /// what changed came as; and is the same folder, to its receipt, as zstd
    /// and as gzip.
    #[test]
    fn a_folder_is_put_together_as_zstd_or_gzip_from_either() {
        let dir = Dir::new("packings");
        let at = |name: &str| dir.0.join(name);
        let noise: Vec<u8> = (0..40_000u32).flat_map(|n| sha2::Sha256::digest(n.to_le_bytes())).collect();
        archive(&at("then.tgz"), &[], "", &[(b"a", text("old")), (b"gone", text("g")), (b"noise", Is::File(0o644, noise.clone())), (b"l", Is::Link(b"a".to_vec()))]);
        archive(&at("delta.tgz"), &[(PACK_DELTA_INFO, INFO), (PACK_DELTA_DELETES, b"gone\0")], PACK_DELTA_FILES, &[(b"a", text("new"))]);
        archive(&at("now.tgz"), &[], "", &[(b"noise", Is::File(0o644, noise)), (b"l", Is::Link(b"a".to_vec())), (b"a", text("new"))]);
        for name in ["then", "delta"] {
            again(&at(&format!("{name}.tgz")), &at(&format!("{name}.zst")), Packing::Zstd);
        }
        let now = tree_fingerprint(&at("now.tgz")).unwrap();
        let mut made = Vec::new();
        for base in ["then.tgz", "then.zst"] {
            for delta in ["delta.tgz", "delta.zst"] {
                for packing in [Packing::Gzip, Packing::Zstd] {
                    apply_delta(&at(base), "p1", &at(delta), &at("made"), packing, 4 << 20).unwrap();
                    assert_eq!(Packing::of(&at("made")).unwrap(), packing);
                    assert_eq!(tree_fingerprint(&at("made")).unwrap(), now, "{base} {delta} {packing:?}");
                    made.push(unpacked(&at("made")));
                }
            }
        }
        assert!(made.iter().all(|tar| *tar == made[0]), "the same tar each way");

        // Kept as it came, by a name that says so, and given as it is.
        let cache = FolderCache::new(at("kept"));
        let kept = cache.add(&at("made"), Some("p2".into())).unwrap();
        assert!(kept.path().to_string_lossy().ends_with(".tar.zst"));
        kept.link_to(&at("job.tgz")).unwrap();
        assert_eq!(std::fs::read(at("job.tgz")).unwrap(), std::fs::read(at("made")).unwrap(), "compressed once");
        assert!(cache.add(&at("then.tgz"), None).unwrap().path().to_string_lossy().ends_with(".tgz"));

        // So is the hub's own copy of a clean tree.
        let tree = "a".repeat(40);
        let signature = signature_of(&at("made"), &tree).unwrap();
        cache.to_check(&kept, CleanKey { group: "prj_a".into(), tree, signature }).unwrap().run();
        let clean = cache.clean_trees("prj_a");
        assert!(clean.len() == 1 && Packing::of(clean[0].1.path()).unwrap() == Packing::Zstd);

        // Cut short anywhere, or with more after it, it is no folder.
        let whole = std::fs::read(at("made")).unwrap();
        for len in [4, 5, whole.len() / 2, whole.len() - 4, whole.len() - 1] {
            std::fs::write(at("cut"), &whole[..len]).unwrap();
            assert!(apply_delta(&at("cut"), "p1", &at("delta.zst"), &at("to"), Packing::Zstd, 4 << 20).is_err() && !at("to").exists(), "{len}");
            assert!(tree_fingerprint(&at("cut")).is_err(), "{len}");
        }
        for more in [&b"x"[..], &whole[..], &b"\x50\x2a\x4d\x18\x01\0\0\0x"[..]] {
            std::fs::write(at("more"), [&whole[..], more].concat()).unwrap();
            assert!(tree_fingerprint(&at("more")).is_err());
        }
    }

    /// For a sandbox that takes gzip alone the same tar is written again, or
    /// nothing is.
    #[test]
    fn an_archive_is_gzipped_again_whole_or_not_at_all() {
        let dir = Dir::new("gzipped");
        let at = |name: &str| dir.0.join(name);
        archive(&at("a.tgz"), &[], "", &[(b"a", text(&"the same line\n".repeat(10_000))), (b"l", Is::Link(b"a".to_vec()))]);
        again(&at("a.tgz"), &at("a.zst"), Packing::Zstd);
        gzipped(&at("a.zst"), &at("b.tgz")).unwrap();
        assert_eq!(Packing::of(&at("b.tgz")).unwrap(), Packing::Gzip);
        assert!(unpacked(&at("b.tgz")) == unpacked(&at("a.tgz")));
        assert!(std::process::Command::new("tar").arg("-tzf").arg(at("b.tgz")).output().unwrap().status.success());
        let (tar, size) = (unpacked(&at("a.zst")).len() as u64, std::fs::metadata(at("b.tgz")).unwrap().len());
        gzipped_within(&at("a.zst"), &at("b.tgz"), tar, size).unwrap();
        assert!(gzipped_within(&at("a.zst"), &at("b.tgz"), tar - 1, size).unwrap_err().contains("it unpacks to more than a folder may") && !at("b.tgz").exists());
        assert!(gzipped_within(&at("a.zst"), &at("b.tgz"), tar, size - 1).unwrap_err().contains("past the most a sandbox is sent") && !at("b.tgz").exists());
        let whole = std::fs::read(at("a.zst")).unwrap();
        std::fs::write(at("a.zst"), &whole[..whole.len() - 1]).unwrap();
        assert!(gzipped(&at("a.zst"), &at("b.tgz")).is_err() && !at("b.tgz").exists());
        assert!(gzipped(&at("none"), &at("b.tgz")).is_err() && !at("b.tgz").exists());
        // What asks for more memory than any archive here needs is not read: a
        // frame of a 1 GiB window.
        std::fs::write(at("wide"), [&ZSTD_MAGIC[..], &[0, 0xa0, 1, 0, 0]].concat()).unwrap();
        assert!(gzipped(&at("wide"), &at("b.tgz")).is_err());
    }

    /// What is not a delta of that very pack, whole, naming files below the
    /// folder alone, puts nothing together.
    #[test]
    fn what_is_no_delta_of_the_folder_is_refused_whole() {
        let dir = Dir::new("refused");
        let at = |name: &str| dir.0.join(name);
        archive(&at("then.tgz"), &[], "", &[(b"a", text("a")), (b"b", text("b"))]);
        let refused = |why: &str| {
            for left in ["to.tgz", "to.tgz.part"] {
                assert!(!at(left).exists(), "{why}: {left}");
            }
        };
        let tried = |notes: &[(&str, &[u8])], under: &str, files: &[(&[u8], Is)]| {
            archive(&at("delta.tgz"), notes, under, files);
            let got = apply_delta(&at("then.tgz"), "p1", &at("delta.tgz"), &at("to.tgz"), Packing::Gzip, 1 << 20);
            refused("refused");
            got.unwrap_err()
        };
        let none: (&str, &[u8]) = (PACK_DELTA_DELETES, b"");
        let info = (PACK_DELTA_INFO, INFO);
        assert_eq!(tried(&[(PACK_DELTA_INFO, b"v=1\nbase=p2\n"), none], "f/", &[]), "it is of another pack");
        assert_eq!(tried(&[(PACK_DELTA_INFO, b"v=2\nbase=p1\n"), none], "f/", &[]), "it is of another pack");
        for notes in [&[][..], &[info][..], &[none, info][..], &[info, ("m/other", b"")][..]] {
            assert_eq!(tried(notes, "f/", &[(b"a", text("n"))]), "it does not say what it is");
        }
        for bad in [&b"../a"[..], b"/a", b"a/../../b", b"./a", b"a//b", b"a/", b""] {
            assert_eq!(tried(&[info, none], "f/", &[(bad, text("n"))]), "it holds what is no file of the folder", "{bad:?}");
            assert!(tried(&[info, (PACK_DELTA_DELETES, &[bad, b"\0"].concat())], "f/", &[]).starts_with("it "), "{bad:?}");
        }
        assert_eq!(tried(&[info, none], "", &[(b"a", text("n"))]), "it holds what is no file of the folder");
        assert_eq!(tried(&[info, none, ("m/more", b"")], "f/", &[]), "it holds what is no file of the folder");
        assert_eq!(tried(&[info, none], "f/", &[(b"d", Is::Dir)]), "it holds what is no file of the folder");
        assert_eq!(tried(&[info, none], "f/", &[(b"a", text("1")), (b"a", text("2"))]), "it holds what is no file of the folder");
        assert_eq!(tried(&[info, (PACK_DELTA_DELETES, b"a\0")], "f/", &[(b"a", text("1"))]), "it names what is no file of the folder");
        assert_eq!(tried(&[info, (PACK_DELTA_DELETES, b"a\0b")], "f/", &[]), "its names are cut short");
        assert_eq!(tried(&[info, (PACK_DELTA_DELETES, b"c\0")], "f/", &[]), "it says files are gone that were not there");

        // Nor one cut short anywhere, nor on a base that is.
        archive(&at("good.tgz"), &[info, (PACK_DELTA_DELETES, b"b\0")], "f/", &[(b"n", text("new"))]);
        let (good, then) = (std::fs::read(at("good.tgz")).unwrap(), std::fs::read(at("then.tgz")).unwrap());
        for (whole, which) in [(&good, "delta"), (&then, "then")] {
            for len in [0, 5, whole.len() / 2, whole.len() - 8, whole.len() - 1] {
                std::fs::write(at("delta.tgz"), &good).unwrap();
                std::fs::write(at("base.tgz"), &then).unwrap();
                std::fs::write(if which == "delta" { at("delta.tgz") } else { at("base.tgz") }, &whole[..len]).unwrap();
                assert!(apply_delta(&at("base.tgz"), "p1", &at("delta.tgz"), &at("to.tgz"), Packing::Gzip, 1 << 20).is_err(), "{which} at {len}");
                refused(which);
            }
        }
        // Nor one past the most a sandbox is sent, to the byte.
        apply_delta(&at("then.tgz"), "p1", &at("good.tgz"), &at("to.tgz"), Packing::Gzip, 1 << 20).unwrap();
        let size = std::fs::metadata(at("to.tgz")).unwrap().len();
        apply_delta(&at("then.tgz"), "p1", &at("good.tgz"), &at("to.tgz"), Packing::Gzip, size).unwrap();
        std::fs::remove_file(at("to.tgz")).unwrap();
        let err = apply_delta(&at("then.tgz"), "p1", &at("good.tgz"), &at("to.tgz"), Packing::Gzip, size - 1).unwrap_err();
        assert!(err.contains("past the most a sandbox is sent"), "{err}");
        refused("too large");
    }

    /// A file in conflict is listed by Git once a side, and so may be in what
    /// was sent before two or three times: deleted since, none of them is left.
    #[test]
    fn a_file_sent_more_than_once_and_gone_since_is_gone_whole() {
        let dir = Dir::new("conflict");
        let at = |name: &str| dir.0.join(name);
        archive(&at("now.tgz"), &[], "", &[(b"keep", text("k"))]);
        archive(&at("delta.tgz"), &[(PACK_DELTA_INFO, INFO), (PACK_DELTA_DELETES, b"doomed\0")], PACK_DELTA_FILES, &[]);
        archive(&at("edit.tgz"), &[(PACK_DELTA_INFO, INFO), (PACK_DELTA_DELETES, b"")], PACK_DELTA_FILES, &[(b"doomed", text("resolved"))]);
        for sides in [2, 3] {
            let then = [vec![(&b"doomed"[..], text("<<<<<<<")); sides], vec![(&b"keep"[..], text("k"))]].concat();
            archive(&at("then.tgz"), &[], "", &then);
            let names = |name: &str| {
                let mut names = Vec::new();
                each(&at(name), &LIMITS, |entry| {
                    names.push(String::from_utf8(name_of(entry)).unwrap());
                    Ok(())
                })
                .unwrap();
                names
            };
            apply_delta(&at("then.tgz"), "p1", &at("delta.tgz"), &at("made.tgz"), Packing::Gzip, 1 << 20).unwrap();
            assert_eq!(names("made.tgz"), ["keep"], "{sides}");
            assert_eq!(tree_fingerprint(&at("made.tgz")).unwrap(), tree_fingerprint(&at("now.tgz")).unwrap());
            // Nor is any left beside what it was resolved to.
            apply_delta(&at("then.tgz"), "p1", &at("edit.tgz"), &at("made.tgz"), Packing::Gzip, 1 << 20).unwrap();
            assert_eq!(names("made.tgz"), ["keep", "doomed"], "{sides}");
        }
    }

    /// An archive written entry by entry, each header as `with` leaves it.
    fn written(at: &Path, with: impl FnOnce(&mut tar::Builder<flate2::write::GzEncoder<std::fs::File>>)) {
        let mut out = tar::Builder::new(flate2::write::GzEncoder::new(std::fs::File::create(at).unwrap(), LEVEL));
        with(&mut out);
        out.into_inner().unwrap().finish().unwrap();
    }

    fn header(name: &[u8], kind: tar::EntryType, size: u64) -> tar::Header {
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name);
        header.set_entry_type(kind);
        header.set_mode(0o644);
        header.set_mtime(1);
        header.set_uid(0);
        header.set_gid(0);
        header.set_size(size);
        header.set_cksum();
        header
    }

    /// A few KiB that unpack to very much, or hold a name of many MiB, are
    /// read no further than what a folder may take.
    #[test]
    fn what_unpacks_to_more_than_a_folder_is_not_read_through() {
        let dir = Dir::new("bomb");
        let at = |name: &str| dir.0.join(name);
        archive(&at("then.tgz"), &[], "", &[(b"a", text("a"))]);
        let notes = |out: &mut tar::Builder<flate2::write::GzEncoder<std::fs::File>>| {
            out.append(&header(PACK_DELTA_INFO.as_bytes(), tar::EntryType::Regular, INFO.len() as u64), INFO).unwrap();
            out.append(&header(PACK_DELTA_DELETES.as_bytes(), tar::EntryType::Regular, 0), io::empty()).unwrap();
        };
        let tried = |limits: &Limits| {
            let got = apply_delta_within(&at("then.tgz"), "p1", &at("delta.tgz"), &at("to.tgz"), Packing::Gzip, 1 << 30, limits);
            assert!(!at("to.tgz.part").exists());
            got
        };
        // A name of 64 MiB, as sent: its reader is given no more of it than
        // the most a heading may be.
        for long in [tar::EntryType::GNULongName, tar::EntryType::GNULongLink, tar::EntryType::XHeader] {
            written(&at("delta.tgz"), |out| {
                notes(out);
                out.append(&header(b"././@LongLink", long, 64 << 20), io::repeat(b'n').take(64 << 20)).unwrap();
                out.append(&header(b"f/x", tar::EntryType::Regular, 0), io::empty()).unwrap();
            });
            assert!(std::fs::metadata(at("delta.tgz")).unwrap().len() < 1 << 20);
            let err = tried(&LIMITS).unwrap_err();
            assert!(err.contains("a name in it is too long"), "{err}");
            let err = signature_of(&at("delta.tgz"), "t").unwrap_err();
            assert!(err.contains("a name in it is too long"), "{err}");
            let err = copy_signs(&at("delta.tgz"), "t").unwrap_err();
            assert!(err.contains("a name in it is too long") || (long == tar::EntryType::XHeader && err == NOT_TOLD), "{err}");
        }
        // A file that unpacks past the most, zeros after its end that do, and
        // the same in what it is put on.
        let small = Limits { read: 1 << 20, ..LIMITS };
        written(&at("delta.tgz"), |out| {
            notes(out);
            out.append(&header(b"f/x", tar::EntryType::Regular, 4 << 20), io::repeat(0).take(4 << 20)).unwrap();
        });
        tried(&LIMITS).unwrap();
        for limits in [small, Limits { read: (4 << 20) + 100, ..LIMITS }] {
            assert!(tried(&limits).unwrap_err().contains("it unpacks to more than a folder may"));
        }
        assert!(signature_within(&at("delta.tgz"), "t", small).unwrap_err().contains("it unpacks to more"));
        assert!(clean_copy(&at("delta.tgz"), &at("copy.tgz"), Packing::Gzip, "t", 1 << 20, &small).unwrap_err().contains("it unpacks to more"));
        std::fs::copy(at("delta.tgz"), at("big.tgz")).unwrap();
        written(&at("delta.tgz"), notes);
        let err = apply_delta_within(&at("big.tgz"), "p1", &at("delta.tgz"), &at("to.tgz"), Packing::Gzip, 1 << 30, &small).unwrap_err();
        assert!(err.contains("it unpacks to more"), "{err}");
        written(&at("delta.tgz"), |out| {
            notes(out);
            out.get_mut().write_all(&vec![0; 4 << 20]).unwrap();
        });
        tried(&LIMITS).unwrap();
        assert!(tried(&small).unwrap_err().contains("it unpacks to more"));

        // More names than are held, sent or gone, by their number and bytes.
        let few = Limits { files: 3, ..LIMITS };
        let short = Limits { names: 8, ..LIMITS };
        for (gone, files) in [(&b"a\0bb\0cc\0d\0"[..], 0), (b"", 4), (b"a\0b\0", 2)] {
            archive(&at("then.tgz"), &[], "", &[(b"a", text("a")), (b"b", text("b")), (b"bb", text("b")), (b"cc", text("c")), (b"d", text("d"))]);
            let names: Vec<Vec<u8>> = (0..files).map(|n| format!("n{n}").into_bytes()).collect();
            let files: Vec<(&[u8], Is)> = names.iter().map(|name| (&name[..], text(""))).collect();
            archive(&at("delta.tgz"), &[(PACK_DELTA_INFO, INFO), (PACK_DELTA_DELETES, gone)], PACK_DELTA_FILES, &files);
            tried(&LIMITS).unwrap();
            assert_eq!(tried(&few).unwrap_err(), "it names more files than are put together");
            tried(&short).unwrap();
            assert!(tried(&Limits { names: 4, ..LIMITS }).unwrap_err().starts_with("it "));
        }
        assert_eq!(signature_within(&at("then.tgz"), "t", few).unwrap_err(), "it names more files than are put together");
    }

    /// Nor is what a receipt's tree is told by, in names, bytes or number.
    #[test]
    fn what_is_told_of_an_archive_is_held_to_the_same_bounds() {
        use tar::EntryType;
        let tar = |entries: &[(&[u8], EntryType, u64)]| {
            let mut out = tar::Builder::new(Vec::new());
            for (name, kind, size) in entries {
                let mut header = header(name, *kind, *size);
                match kind {
                    EntryType::Symlink => {
                        header.as_old_mut().linkname[..2].copy_from_slice(b"to");
                        header.set_cksum();
                        out.append(&header, io::empty()).unwrap();
                    }
                    EntryType::GNULongName | EntryType::GNULongLink => out.append(&header, io::repeat(b'n').take(*size - 1).chain(&b"\0"[..])).unwrap(),
                    _ => out.append(&header, io::repeat(b'n').take(*size)).unwrap(),
                }
            }
            out.into_inner().unwrap()
        };
        let told = |tar: &[u8], limits: &Limits| {
            let mut names = Vec::new();
            each_told_within(tar, limits, |told, _| {
                names.push(told.name);
                Ok(())
            })
            .map(|_| names)
        };
        let files = tar(&[(b"a", EntryType::Regular, 3), (b"./bb", EntryType::Regular, 0), (b"cc", EntryType::Regular, 0)]);
        assert_eq!(told(&files, &Limits { files: 3, names: 5, ..LIMITS }).unwrap(), [&b"a"[..], b"bb", b"cc"]);
        for limits in [Limits { files: 2, ..LIMITS }, Limits { names: 4, ..LIMITS }] {
            assert_eq!(told(&files, &limits).unwrap_err(), "it names more files than are put together");
        }
        assert_eq!(told(&files, &Limits { read: files.len() as u64, ..LIMITS }).unwrap().len(), 3);
        assert!(told(&files, &Limits { read: files.len() as u64 - 1, ..LIMITS }).unwrap_err().contains("it unpacks to more than a folder may"));
        // A long name is read into memory: never one past the most.
        for (long, kind) in [(EntryType::GNULongName, EntryType::Regular), (EntryType::GNULongLink, EntryType::Symlink)] {
            let sent = tar(&[(b"././@LongLink", long, 4096), (b"a", kind, 0)]);
            assert_eq!(told(&sent, &Limits { heading: 4096, ..LIMITS }).unwrap().len(), 1);
            assert_eq!(told(&sent, &Limits { heading: 4095, ..LIMITS }).unwrap_err(), "a name in an archive is too long");
        }
        // Where its links lead is held with their names, and counts with them:
        // one in its own header, and those too long for it, all together.
        let links = tar(&[
            (b"a", EntryType::Symlink, 0),
            (b"././@LongLink", EntryType::GNULongLink, 4097),
            (b"b", EntryType::Symlink, 0),
            (b"././@LongLink", EntryType::GNULongLink, 4097),
            (b"c", EntryType::Symlink, 0),
        ]);
        let most = 3 + 2 + 2 * 4096;
        assert_eq!(told(&links, &Limits { files: 3, names: most, ..LIMITS }).unwrap(), [b"a", b"b", b"c"]);
        for names in [most - 1, most - 4096, 3, 2] {
            assert_eq!(told(&links, &Limits { names, ..LIMITS }).unwrap_err(), TOO_MANY_NAMES, "{names}");
        }
    }

    /// The reader itself: no byte past either bound, and what ends right at
    /// one ends.
    #[test]
    fn what_is_metered_ends_where_it_may() {
        let read = |len: usize, all: u64, heading: Option<u64>| {
            let left = Rc::new(Cell::new((all, heading)));
            let mut out = Vec::new();
            let got = Metered { from: &vec![7u8; len][..], left: left.clone() }.read_to_end(&mut out);
            (got.is_ok(), out.len(), left.get())
        };
        assert_eq!(read(100, 100, None), (true, 100, (0, None)));
        assert_eq!(read(100, 200, Some(100)), (true, 100, (100, Some(0))));
        for (all, heading) in [(99, None), (0, None), (200, Some(99)), (99, Some(200))] {
            let (whole, got, _) = read(100, all, heading);
            assert!(!whole && got as u64 <= heading.unwrap_or(all).min(all), "{all} {heading:?}: {got}");
        }
    }

    /// A link that holds bytes, or leads to no name, is no link: in a delta,
    /// in what it is put on, and in what is said to be a clean tree.
    #[test]
    fn a_link_that_holds_bytes_or_leads_nowhere_is_refused() {
        let dir = Dir::new("links");
        let at = |name: &str| dir.0.join(name);
        archive(&at("then.tgz"), &[], "", &[(b"a", text("a"))]);
        let link = |name: &[u8], target: &[u8], bytes: &'static [u8]| {
            let mut header = header(name, tar::EntryType::Symlink, bytes.len() as u64);
            header.as_old_mut().linkname[..target.len()].copy_from_slice(target);
            header.set_cksum();
            move |out: &mut tar::Builder<flate2::write::GzEncoder<std::fs::File>>| out.append(&header, bytes).unwrap()
        };
        let none = "an archive holds a link that is none";
        for (target, bytes, bad) in [(&b"to"[..], &b""[..], false), (b"to", b"payload", true), (b"", b"", true)] {
            written(&at("delta.tgz"), |out| {
                out.append(&header(PACK_DELTA_INFO.as_bytes(), tar::EntryType::Regular, INFO.len() as u64), INFO).unwrap();
                out.append(&header(PACK_DELTA_DELETES.as_bytes(), tar::EntryType::Regular, 0), io::empty()).unwrap();
                link(b"f/l", target, bytes)(out);
            });
            written(&at("base.tgz"), link(b"l", target, bytes));
            archive(&at("same.tgz"), &[(PACK_DELTA_INFO, INFO), (PACK_DELTA_DELETES, b"")], PACK_DELTA_FILES, &[]);
            let got = [apply_delta(&at("then.tgz"), "p1", &at("delta.tgz"), &at("to.tgz"), Packing::Gzip, 1 << 20), apply_delta(&at("base.tgz"), "p1", &at("same.tgz"), &at("to.tgz"), Packing::Gzip, 1 << 20), signature_of(&at("base.tgz"), "t").map(|_| ())];
            for got in got {
                assert_eq!(got, if bad { Err(none.to_owned()) } else { Ok(()) }, "{target:?}");
            }
        }
        // A target with a NUL in it, which only one too long for a header has.
        let long = [&b"t"[..], b"\0", &b"o".repeat(120)].concat();
        archive(&at("nul.tgz"), &[], "", &[(b"l", Is::Link(long.clone()))]);
        assert_eq!(signature_of(&at("nul.tgz"), "t").unwrap_err(), none);
        archive(&at("delta.tgz"), &[(PACK_DELTA_INFO, INFO), (PACK_DELTA_DELETES, b"")], PACK_DELTA_FILES, &[(b"l", Is::Link(long))]);
        assert_eq!(apply_delta(&at("then.tgz"), "p1", &at("delta.tgz"), &at("to.tgz"), Packing::Gzip, 1 << 20).unwrap_err(), none);
    }

    fn key(group: &str) -> FolderKey {
        FolderKey { group: group.into(), thread: ThreadId::parse("thr_01JD0000000000000000000001").unwrap(), node: NodeId::parse("nod_01JD0000000000000000000001").unwrap(), folder: None }
    }

    fn files_in(dir: &Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |entries| entries.count())
    }

    /// A folder's archive is found by its project, thread, machine and folder
    /// together, and by none of them alone; a clean tree by its project.
    #[test]
    fn an_archive_is_found_by_its_own_folder_alone() {
        let dir = Dir::new("keys");
        let cache = FolderCache::new(dir.0.join("kept"));
        let one = cache.add(&dir.sized("a", 3), Some("p1".into())).unwrap();
        cache.keep_folder(&one, key("prj_a"));
        assert!(Arc::ptr_eq(&cache.folder(&key("prj_a")).unwrap(), &one));
        let others = [key("prj_b"), FolderKey { thread: IdGen::new().id(5), ..key("prj_a") }, FolderKey { node: IdGen::new().id(5), ..key("prj_a") }, FolderKey { folder: Some("/w".into()), ..key("prj_a") }];
        for other in &others {
            assert!(cache.folder(other).is_none(), "{other:?}");
        }
        assert!(cache.clean_trees("prj_a").is_empty());

        let clean = CleanKey { group: "prj_a".into(), tree: "t".into(), signature: "s".into() };
        cache.keep(&one, None, Some(clean.clone()), Instant::now());
        assert_eq!(cache.clean_trees("prj_a").iter().map(|(key, _)| key.clone()).collect::<Vec<_>>(), [clean]);
        assert!(cache.clean_trees("prj_b").is_empty());
        assert!(cache.folder(&key("prj_a")).is_some(), "found both ways");

        // The next of the folder takes its place there, and leaves the tree.
        let two = cache.add(&dir.sized("b", 4), Some("p2".into())).unwrap();
        cache.keep_folder(&two, key("prj_a"));
        assert_eq!(cache.folder(&key("prj_a")).unwrap().sync_id(), Some("p2"));
        assert_eq!(cache.clean_trees("prj_a").len(), 1);
        cache.forget(&two);
        assert!(cache.folder(&key("prj_a")).is_none());
        drop((one, two));
        assert_eq!(files_in(&dir.0.join("kept")), 1, "what nothing finds or holds is removed");
        // One added and never found by anything goes with its holder.
        drop(cache.add(&dir.sized("c", 1), None).unwrap());
        assert_eq!(files_in(&dir.0.join("kept")), 1);
    }

    /// The longest unused goes first, past the most kept or its time; one that
    /// is held keeps its file until it is let go of.
    #[test]
    fn the_longest_unused_goes_first_and_what_is_held_stays() {
        let dir = Dir::new("limits");
        let kept = dir.0.join("kept");
        let folder = |n: usize| FolderKey { folder: Some(format!("/{n}")), ..key("prj_a") };
        let ttl = Duration::from_secs(60);
        let cache = FolderCache::with_limits(kept.clone(), 100, 3, ttl);
        let start = Instant::now();
        let add = |n: usize, len: usize, at: Instant| {
            let archive = cache.add(&dir.sized("from", len), Some(format!("p{n}"))).unwrap();
            cache.keep(&archive, Some(folder(n)), None, at);
        };
        let found = |at: Instant| (0..6).filter(|n| cache.folder_at(&folder(*n), at).is_some()).collect::<Vec<_>>();
        for n in 0..3 {
            add(n, 10, start);
        }
        // The first used again: the second is the oldest now, and held.
        let first = cache.folder(&folder(0)).unwrap();
        let held = cache.entries().iter().find(|entry| entry.folder == Some(folder(1))).unwrap().archive.clone();
        add(3, 10, start);
        assert_eq!(found(start), [0, 2, 3], "past the most of them");
        assert!(held.path().is_file(), "held");
        held.link_to(&dir.0.join("to")).unwrap();
        assert_eq!(std::fs::metadata(dir.0.join("to")).unwrap().len(), 10);
        let was = held.path().to_owned();
        drop(held);
        assert!(!was.exists() && dir.0.join("to").is_file(), "gone with the last that held it, but not where it was put");
        // Past the most bytes: as many as it takes, the last used last.
        add(4, 85, start);
        assert_eq!(found(start), [3, 4]);
        add(5, 101, start);
        assert_eq!(found(start), Vec::<usize>::new(), "one past them alone is not kept either");
        // Past its time since it was last used.
        add(1, 1, start);
        add(2, 1, start);
        assert!(cache.folder_at(&folder(1), start + ttl / 2).is_some());
        assert_eq!(found(start + ttl), [1]);
        drop(first);
        assert_eq!(files_in(&kept), 1);
        cache.entries()[0].used = start.checked_sub(ttl * 2).unwrap_or(start);
        if start.checked_sub(ttl * 2).is_some() {
            cache.expire();
            assert_eq!(files_in(&kept), 0);
        }
    }

    /// What a stopped hub left is removed, and nothing beside it; a file that
    /// is not what was kept is never handed out.
    #[test]
    fn what_was_left_is_removed_and_what_changed_is_not_given() {
        let dir = Dir::new("left");
        let kept = dir.0.join("kept");
        std::fs::create_dir_all(kept.join("sub")).unwrap();
        std::fs::write(kept.join("old.tgz"), "old").unwrap();
        std::fs::write(dir.0.join("job.tgz"), "a job's").unwrap();
        let cache = FolderCache::new(kept.clone());
        cache.clear_left();
        assert!(!kept.exists() && dir.0.join("job.tgz").is_file());
        cache.clear_left();
        let one = cache.add(&dir.sized("a", 3), None).unwrap();
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&kept).unwrap().permissions()) & 0o777, 0o700);
        std::fs::write(dir.0.join("to"), "in its way, and longer").unwrap();
        one.link_to(&dir.0.join("to")).unwrap();
        assert_eq!(std::fs::read(dir.0.join("to")).unwrap(), b"xxx");
        std::fs::write(one.path(), "cut").unwrap();
        std::fs::write(one.path(), "no").unwrap();
        assert!(one.link_to(&dir.0.join("other")).is_err() && !dir.0.join("other").exists());
        std::fs::remove_file(one.path()).unwrap();
        assert!(one.link_to(&dir.0.join("other")).is_err() && !dir.0.join("other").exists());
    }

    #[test]
    fn a_disk_that_gives_a_file_no_second_name_gets_a_copy() {
        let dir = Dir::new("copy");
        let (from, to) = (dir.sized("from", 5), dir.0.join("made/to"));
        link_or_copy(&from, &to, |_, _| Err(io::Error::from(io::ErrorKind::CrossesDevices))).unwrap();
        std::fs::write(&from, "changed").unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"xxxxx", "a file of its own");
        assert!(link_or_copy(&dir.0.join("none"), &to, |_, _| Err(io::Error::from(io::ErrorKind::TooManyLinks))).is_err());
        assert!(!to.exists());
    }

    /// An archive is found as a clean tree only once its own bytes are found
    /// to be that tree's, whatever its machine says.
    #[test]
    fn an_archive_is_a_clean_tree_only_by_its_own_bytes() {
        let dir = Dir::new("signature");
        let tree = "a".repeat(40);
        let at = dir.0.join("a.tgz");
        let good: [(&[u8], Is); 3] = [(b"./b c.sh", Is::File(0o755, b"hello\n".to_vec())), (b"a", text("")), (b"l", Is::Link(b"hello\n".to_vec()))];
        archive(&at, &[], "", &good);
        // `git hash-object` of nothing, and of `hello`.
        let (nothing, hello) = ("e69de29bb2d1d6434b8b29ae775ad8c2e48c5391", "ce013625030ba8dba906f756967f9e9ca394464a");
        let lines = format!("tree {tree}\na\x01-rw-r--r--\x010\x01{nothing}\nb c.sh\x01-rwxr-xr-x\x016\x01{hello}\nl\x01l\x016\x01{hello}\n");
        let signature = crate::keys::hex(&sha2::Sha256::digest(lines));
        assert_eq!(signature_of(&at, &tree).unwrap(), signature);
        assert_ne!(signature_of(&at, &"b".repeat(40)).unwrap(), signature);
        assert_ne!(signature_of(&at, &"a".repeat(64)).unwrap(), signature, "a repository of SHA-256");

        let cache = FolderCache::new(dir.0.join("kept"));
        let clean = CleanKey { group: "prj_a".into(), tree: tree.clone(), signature: signature.clone() };
        // As long, as named and of the same mode: only its bytes tell.
        let mut evil = good.clone();
        evil[0].1 = Is::File(0o755, b"evil!\n".to_vec());
        archive(&dir.0.join("evil.tgz"), &[], "", &evil);
        let lies = cache.add(&dir.0.join("evil.tgz"), None).unwrap();
        cache.to_check(&lies, clean.clone()).unwrap().run();
        assert!(cache.clean_trees("prj_a").is_empty());
        // It is not read again for that tree, but is for another.
        assert!(cache.to_check(&lies, clean.clone()).is_none());
        assert!(cache.to_check(&lies, CleanKey { tree: "b".repeat(40), ..clean.clone() }).is_some());
        let true_one = cache.add(&at, None).unwrap();
        cache.to_check(&true_one, clean.clone()).unwrap().run();
        assert!(cache.to_check(&cache.add(&at, None).unwrap(), clean).is_none(), "one is found so already");
        let found = cache.clean_trees("prj_a");
        assert!(found.len() == 1 && found[0].1.path() != true_one.path(), "the hub's own, not its machine's");
        assert_eq!(signature_of(found[0].1.path(), &tree).unwrap(), signature);

        archive(&at, &[], "", &[(b"d", Is::Dir)]);
        assert!(signature_of(&at, &tree).is_err());
        for (mode, said) in [(0o644, "-rw-r--r--"), (0o4755, "-rwsr-xr-x"), (0o2604, "-rw---Sr--"), (0o1777, "-rwxrwxrwt"), (0o1000, "---------T")] {
            assert_eq!(permissions(mode), said);
        }
    }

    /// No archive that is not a tree's files signs as that tree: not by a name
    /// made to read as the lines of others, nor by holding what a sandbox's
    /// `tar` would unpack and this does not see.
    #[test]
    fn an_archive_cannot_be_made_to_read_as_another_tree() {
        let dir = Dir::new("forged");
        let at = |name: &str| dir.0.join(name);
        let tree = "a".repeat(40);
        let object = |bytes: &[u8]| object_id(false, bytes.len() as u64, &mut &bytes[..]).unwrap();
        archive(&at("true.tgz"), &[], "", &[(b"a", text("test")), (b"b", text("code"))]);
        let signature = signature_of(&at("true.tgz"), &tree).unwrap();
        // One file whose name holds the first's whole line: the very bytes
        // that are signed for both.
        let name = format!("a\x01-rw-r--r--\x014\x01{}\nb", object(b"test"));
        let line = |name: &str, bytes: &[u8]| format!("{name}\x01-rw-r--r--\x01{}\x01{}\n", bytes.len(), object(bytes));
        assert_eq!(line(&name, b"code"), line("a", b"test") + &line("b", b"code"));
        archive(&at("forged.tgz"), &[], "", &[(name.as_bytes(), text("code"))]);
        assert_eq!(signature_of(&at("forged.tgz"), &tree).unwrap_err(), NOT_TOLD);
        let cache = FolderCache::new(at("kept"));
        let clean = CleanKey { group: "prj_a".into(), tree: tree.clone(), signature };
        cache.to_check(&cache.add(&at("forged.tgz"), None).unwrap(), clean.clone()).unwrap().run();
        assert!(cache.clean_trees("prj_a").is_empty());

        for name in [&b"a\nb"[..], b"a\x01b", b"../a", b"/a", b"a/../b", b"a//b", b"a/"] {
            archive(&at("bad.tgz"), &[], "", &[(name, text("x"))]);
            assert!(copy_signs(&at("bad.tgz"), &tree).is_err(), "{name:?}");
        }
        for twice in [&b"a"[..], b"./a"] {
            archive(&at("bad.tgz"), &[], "", &[(b"a", text("test")), (twice, text("test"))]);
            assert_eq!(copy_signs(&at("bad.tgz"), &tree).unwrap_err(), "an archive holds a file twice");
        }

        // More of it past where it ends: in a second gzip member, and after
        // one block of zeros, which some take for no end.
        let good = std::fs::read(at("true.tgz")).unwrap();
        archive(&at("more.tgz"), &[], "", &[(b"evil", text("evil"))]);
        std::fs::write(at("bad.tgz"), [good.clone(), std::fs::read(at("more.tgz")).unwrap()].concat()).unwrap();
        assert_eq!(copy_signs(&at("bad.tgz"), &tree).unwrap_err(), "an archive goes on past its end");
        written(&at("bad.tgz"), |out| {
            out.append(&header(b"a", tar::EntryType::Regular, 4), &b"test"[..]).unwrap();
            out.get_mut().write_all(&[0; 512]).unwrap();
            out.append(&header(b"evil", tar::EntryType::Regular, 4), &b"evil"[..]).unwrap();
        });
        assert_eq!(copy_signs(&at("bad.tgz"), &tree).unwrap_err(), "an archive goes on past its end");
        std::fs::write(at("bad.tgz"), [&good[..], b"more"].concat()).unwrap();
        assert!(copy_signs(&at("bad.tgz"), &tree).is_err());

        // Headers not every `tar` reads alike.
        let header_of = |change: &dyn Fn(&mut tar::Header)| {
            written(&at("bad.tgz"), |out| {
                let mut header = header(b"a", tar::EntryType::Regular, 4);
                change(&mut header);
                header.set_cksum();
                out.append(&header, &b"test"[..]).unwrap();
            });
            copy_signs(&at("bad.tgz"), &tree)
        };
        header_of(&|_| {}).unwrap();
        let odd: [&dyn Fn(&mut tar::Header); 5] = [
            &|header| header.as_mut_bytes()[345..350].copy_from_slice(b"evil/"),
            &|header| header.as_mut_bytes()[257..265].copy_from_slice(b"ustar\x0077"),
            &|header| header.as_mut_bytes()[257..265].fill(0),
            &|header| header.as_old_mut().size.copy_from_slice(b"+0000000004\0"),
            &|header| header.as_old_mut().size.copy_from_slice(b"0000004\x007777"),
        ];
        for (n, odd) in odd.iter().enumerate() {
            assert_eq!(header_of(*odd).unwrap_err(), NOT_TOLD, "{n}");
        }
        written(&at("bad.tgz"), |out| {
            let records = b"23 GNU.sparse.name=ev\n\n";
            out.append(&header(b"x", tar::EntryType::XHeader, records.len() as u64), &records[..]).unwrap();
            out.append(&header(b"a", tar::EntryType::Regular, 4), &b"test"[..]).unwrap();
        });
        assert!(copy_signs(&at("bad.tgz"), &tree).is_err(), "pax records");
    }

    /// The header before an entry that holds a name, or a link's target, too
    /// long for its own is looked at too: GNU `tar` takes a size of `+11`
    /// there for 3445 and the files after it for the rest of the name, where
    /// others read 9.
    #[test]
    fn a_long_names_own_header_hides_no_file() {
        let dir = Dir::new("long-headers");
        let at = |name: &str| dir.0.join(name);
        let tree = "a".repeat(40);
        let of = |long: tar::EntryType, size: &[u8]| {
            written(&at("sent.tgz"), |out| {
                out.append(&header(b"Makefile", tar::EntryType::Regular, 4), &b"all:"[..]).unwrap();
                let mut name = header(b"././@LongLink", long, 9);
                name.as_old_mut().size.fill(0);
                name.as_old_mut().size[..size.len()].copy_from_slice(size);
                name.set_cksum();
                out.append(&name, &b"guard.sh\0"[..]).unwrap();
                if long == tar::EntryType::GNULongName {
                    out.append(&header(b"stand-in", tar::EntryType::Regular, 6), &b"exit 1"[..]).unwrap();
                } else {
                    out.append(&header(b"link", tar::EntryType::Symlink, 0), io::empty()).unwrap();
                }
                out.append(&header(b"z", tar::EntryType::Regular, 1), &b"z"[..]).unwrap();
            });
        };
        for long in [tar::EntryType::GNULongName, tar::EntryType::GNULongLink] {
            let cache = FolderCache::new(at("kept"));
            of(long, b"00000000011\0");
            let clean = CleanKey { group: "prj_a".into(), tree: tree.clone(), signature: copy_signs(&at("sent.tgz"), &tree).unwrap() };
            for size in [&b"+11"[..], b"+0000000011", b" 11", b"11\x0077", b"\x80\0\0\0\0\0\0\0\0\0\0\x09"] {
                of(long, size);
                if size.starts_with(b"+") {
                    assert_eq!(signature_of(&at("sent.tgz"), &tree).unwrap(), clean.signature, "to this reader it is that tree");
                }
                assert_eq!(copy_signs(&at("sent.tgz"), &tree).unwrap_err(), NOT_TOLD, "{long:?} {size:?}");
                let sent = cache.add(&at("sent.tgz"), None).unwrap();
                cache.to_check(&sent, clean.clone()).unwrap().run();
                assert!(cache.clean_trees("prj_a").is_empty(), "{long:?} {size:?}");
                assert_eq!(files_in(&at("kept")), 1, "nothing is left of its copy");
            }
            // Told as every `tar` tells it, it is shared.
            of(long, b"00000000011\0");
            cache.to_check(&cache.add(&at("sent.tgz"), None).unwrap(), clean).unwrap().run();
            assert_eq!(cache.clean_trees("prj_a").len(), 1, "{long:?}");
        }
    }

    /// What is found by a clean tree is the hub's own archive of its files:
    /// the same of each, and nothing else its machine's holds.
    #[test]
    fn what_is_shared_of_a_clean_tree_is_the_hubs_own() {
        let dir = Dir::new("own");
        let at = |name: &str| dir.0.join(name);
        let tree = "a".repeat(40);
        let (name, target) = ([b"d/".repeat(70), b"f".to_vec()].concat(), b"t/".repeat(80));
        written(&at("sent.tgz"), |out| {
            for (n, (name, target, bytes)) in [(&b"./run.sh"[..], &b""[..], &b"#!/bin/sh\n"[..]), (&name, b"", b"deep"), (b"near", b"run.sh", b""), (b"far", &target, b""), (&[&name[..], b"-link"].concat(), &target, b"")].into_iter().enumerate() {
                let mut header = header(b"", if target.is_empty() { tar::EntryType::Regular } else { tar::EntryType::Symlink }, bytes.len() as u64);
                header.set_mode(if n == 0 { 0o755 } else { 0o644 });
                header.set_mtime(1_000 + n as u64);
                // What no signature tells of, and no sandbox is to be sent.
                header.set_uid(1_234);
                header.set_username("someone").unwrap();
                header.as_old_mut().linkname = field(out, tar::EntryType::GNULongLink, target).unwrap();
                header.as_old_mut().name = field(out, tar::EntryType::GNULongName, name).unwrap();
                header.set_cksum();
                out.append(&header, bytes).unwrap();
            }
        });
        let signature = signature_of(&at("sent.tgz"), &tree).unwrap();
        let clean = CleanKey { group: "prj_a".into(), tree: tree.clone(), signature: signature.clone() };
        let cache = FolderCache::new(at("kept"));
        let sent = cache.add(&at("sent.tgz"), Some("p1".into())).unwrap();
        cache.keep_folder(&sent, key("prj_a"));
        cache.to_check(&sent, clean).unwrap().run();
        let shared = cache.clean_trees("prj_a").pop().unwrap().1;
        assert!(shared.path() != sent.path() && shared.sync_id().is_none());
        assert_ne!(std::fs::read(shared.path()).unwrap(), std::fs::read(sent.path()).unwrap());
        assert_eq!(shared.size, std::fs::metadata(shared.path()).unwrap().len());
        assert_eq!(signature_of(shared.path(), &tree).unwrap(), signature);
        assert_eq!(tree_fingerprint(shared.path()).unwrap(), tree_fingerprint(sent.path()).unwrap());
        let told = |archive: &Path| {
            let mut told = Vec::new();
            each(archive, &LIMITS, |entry| {
                let (name, target, header) = (name_of(entry), entry.link_name_bytes().map(|target| target.into_owned()), entry.header());
                told.push((name, target, header.mode().unwrap(), header.mtime().unwrap()));
                assert!(archive != shared.path() || (header.uid().unwrap() == 0 && header.username_bytes().is_none_or(<[u8]>::is_empty)));
                Ok(())
            })
            .unwrap();
            told
        };
        assert_eq!(told(shared.path()), told(sent.path()));
        // The machine's is still its folder's, and either goes without the
        // other.
        assert!(Arc::ptr_eq(&cache.folder(&key("prj_a")).unwrap(), &sent));
        cache.forget(&sent);
        drop(sent);
        assert_eq!(files_in(&at("kept")), 1);
        shared.link_to(&at("to")).unwrap();
        cache.forget(&shared);
        drop(shared);
        assert_eq!(files_in(&at("kept")), 0);
        assert_eq!(signature_of(&at("to"), &tree).unwrap(), signature);
    }

    /// The hub's copy takes its own room among what is kept, and one past all
    /// of it is not kept in place of the others.
    #[test]
    fn a_clean_trees_copy_is_kept_within_the_same_bounds() {
        let dir = Dir::new("copy-room");
        let at = |name: &str| dir.0.join(name);
        let tree = "a".repeat(40);
        // Bytes that do not compress.
        let noise: Vec<u8> = (0..200u32).flat_map(|n| sha2::Sha256::digest(n.to_le_bytes())).collect();
        archive(&at("sent.tgz"), &[], "", &[(b"noise", Is::File(0o644, noise))]);
        let clean = CleanKey { group: "prj_a".into(), tree: tree.clone(), signature: copy_signs(&at("sent.tgz"), &tree).unwrap() };
        let size = std::fs::metadata(at("sent.copy")).unwrap().len();
        for (most, shared) in [(size - 1, false), (size + 5, true), (size + 10, true)] {
            let kept = at(&format!("kept-{most}"));
            let cache = FolderCache::with_limits(kept.clone(), most, 3, TTL);
            cache.keep_folder(&cache.add(&dir.sized("other", 10), Some("p1".into())).unwrap(), key("prj_a"));
            let sent = cache.add(&at("sent.tgz"), None).unwrap();
            cache.to_check(&sent, clean.clone()).unwrap().run();
            assert_eq!(cache.clean_trees("prj_a").len(), usize::from(shared), "{most}");
            let other = most != size + 5;
            assert_eq!(cache.folder(&key("prj_a")).is_some(), other, "{most}");
            drop(sent);
            assert_eq!(files_in(&kept), usize::from(shared) + usize::from(other), "{most}");
        }
    }

    /// Only a few wait to be checked, one for each tree: what is sent faster
    /// than it is read is let go of.
    #[test]
    fn few_archives_wait_to_be_checked() {
        let dir = Dir::new("checks");
        let cache = FolderCache::new(dir.0.join("kept"));
        let one = cache.add(&dir.sized("a", 3), None).unwrap();
        let clean = |n: usize| CleanKey { group: "prj_a".into(), tree: format!("{n}"), signature: "s".into() };
        let mut waiting: Vec<CleanCheck> = (0..CHECKS_MOST).map(|n| cache.to_check(&one, clean(n)).unwrap()).collect();
        assert!(cache.to_check(&one, clean(CHECKS_MOST)).is_none(), "as many as may");
        // Checked, or never got to, its place is free again.
        waiting.pop().unwrap().run();
        drop(waiting.pop());
        assert!(cache.to_check(&one, clean(0)).is_none(), "it waits already");
        drop([cache.to_check(&one, clean(CHECKS_MOST)).unwrap(), cache.to_check(&one, clean(CHECKS_MOST + 1)).unwrap()]);
        drop(waiting);
        assert!(locked(&cache.to_check).is_empty());
    }

    /// What is let go of is given back, its file there until it is dropped:
    /// never removed while the others wait.
    #[test]
    fn what_is_let_go_of_is_removed_once_the_others_may_be_looked_at() {
        let dir = Dir::new("let-go");
        let cache = FolderCache::with_limits(dir.0.join("kept"), 100, 1, Duration::from_secs(60));
        let now = Instant::now();
        let held = |found: bool| Entry { archive: cache.add(&dir.sized("from", 5), None).unwrap(), used: now, folder: found.then(|| key("prj_a")), clean: None };
        let mut entries = vec![held(true), held(false), held(true)];
        let gone = cache.let_go(&mut entries, now);
        assert_eq!((entries.len(), gone.len(), files_in(&dir.0.join("kept"))), (1, 2, 3));
        drop(gone);
        assert_eq!(files_in(&dir.0.join("kept")), 1);
    }

    /// An archive is gzipped once, for all who ask: what was made of it is
    /// kept beside it, takes its room among what is kept, and goes with it.
    /// One past all of that is made, and not kept.
    #[test]
    fn an_archive_is_gzipped_once_and_kept_so_within_the_same_bounds() {
        let dir = Dir::new("gzipped");
        let at = |name: &str| dir.0.join(name);
        // Bytes that do not compress, so neither is the smaller by much.
        let noise: Vec<u8> = (0..200u32).flat_map(|n| sha2::Sha256::digest(n.to_le_bytes())).collect();
        archive(&at("sent.tgz"), &[], "", &[(b"noise", Is::File(0o644, noise))]);
        again(&at("sent.tgz"), &at("sent"), Packing::Zstd);
        std::fs::write(at("spoilt"), "no archive").unwrap();
        gzipped(&at("sent"), &at("as-made")).unwrap();
        let (own, twin) = (std::fs::metadata(at("sent")).unwrap().len(), std::fs::metadata(at("as-made")).unwrap().len());
        for (most, twin_kept, other_kept) in [(own + twin + 10, true, true), (own + twin + 9, true, false), (own + twin - 1, false, true), (own + 10, false, true)] {
            let kept = at(&format!("kept-{most}"));
            let cache = FolderCache::with_limits(kept.clone(), most, 3, TTL);
            cache.keep_folder(&cache.add(&dir.sized("other", 10), None).unwrap(), FolderKey { folder: Some("/other".into()), ..key("prj_a") });
            let one = cache.add(&at("sent"), None).unwrap();
            cache.keep_folder(&one, key("prj_a"));
            cache.gzipped(&one, &at("sent"), &at("to")).unwrap();
            assert!(matches!(Packing::of(&at("to")), Ok(Packing::Gzip)) && unpacked(&at("to")) == unpacked(&at("sent")), "{most}");
            // Asked again, nothing is read: what it is made of could not be.
            assert_eq!(cache.gzipped(&one, &at("spoilt"), &at("again")).is_ok(), twin_kept, "{most}");
            if twin_kept {
                assert_eq!(unpacked(&at("again")), unpacked(&at("sent")), "{most}");
                std::fs::remove_file(at("again")).unwrap();
            }
            let other = cache.folder(&FolderKey { folder: Some("/other".into()), ..key("prj_a") }).is_some();
            assert_eq!(other, other_kept, "{most}");
            assert_eq!(files_in(&kept), 1 + usize::from(twin_kept) + usize::from(other), "{most}");
            assert!(cache.folder(&key("prj_a")).is_some(), "{most}");
            // What a job was given stays as the cache lets go of both.
            cache.forget(&one);
            drop(one);
            assert_eq!(files_in(&kept), usize::from(other), "{most}");
            std::fs::remove_file(at("to")).unwrap();
        }
    }

    /// On the hub's own threads, a file is removed all the same, beside them.
    #[tokio::test]
    async fn a_file_let_go_of_by_a_task_is_removed_beside_it() {
        let dir = Dir::new("beside");
        let cache = FolderCache::new(dir.0.join("kept"));
        drop(cache.add(&dir.sized("a", 3), None).unwrap());
        for _ in 0..500 {
            if files_in(&dir.0.join("kept")) == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never removed");
    }
}
