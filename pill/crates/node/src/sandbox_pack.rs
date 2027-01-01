//! `pill-node sandbox-pack <list>`: the names in `<list>`, from the folder
//! it runs in, written to standard output as a gzipped tar, or as zstd's
//! where the hub says it reads that ([`Packing`]). The line that packs a folder
//! for a sandbox ([`pill_proto::sandbox_jobs::pack_line`]) runs it in `tar`'s
//! place, by the path the node gives its jobs
//! ([`pill_proto::sandbox_jobs::SANDBOX_PACKER_VAR`]).
//!
//! The folder may be one others write as it is packed (an Isolated VM mounts
//! it, another thread works in it). `tar` opens each name as a path, so a
//! folder in it swapped for a link once the names were listed had `tar` send
//! files from wherever the link leads, and no `tar` can be told not to. Here
//! every name is reached a part at a time from the one folder held open,
//! never through a link ([`at`]: `openat` with `O_NOFOLLOW` for each part,
//! on Linux and macOS alike, which leaves nothing for `openat2` to add: a
//! `..` is refused before anything is opened), and what is read is what was
//! opened. So nothing outside the folder is ever read, whatever is swapped,
//! and whenever.
//!
//! What a name is, is asked again as it is packed: a link is sent as a link,
//! never what it leads to; a name that leads through a link or out of the
//! folder, or is no longer a file, is left out. As with GNU `tar`, a file
//! that changed while it was read is said so in `tar`'s words and exits 1
//! (the pack is tried again), and anything else that fails exits 2. No
//! owner, extended attribute, ACL or file flag is sent.
//!
//! Told by variables that the hub has an earlier pack of the folder
//! ([`Ask`]), it looks at each name as it would to pack it and sends only
//! what is not as it was then: nothing, or a tar of what changed and
//! the names that are gone ([`delta`]), or, where most of it changed, the
//! whole. What it packed it writes down ([`Manifest`]) for the next, never
//! where a file changed as it was read or a name was left out.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pill_platform::sealed_root::at::{self, Dir, Kind, OpenFile};
use pill_platform::sealed_root::is_link_or_not_dir;
use pill_proto::sandbox_jobs::{self as wire, is_pack_sync_id};
use sha2::Digest;

/// The argument that runs it.
pub const ARG: &str = pill_proto::sandbox_jobs::SANDBOX_PACKER_ARG;

/// Its exit code when all that went wrong is that files changed as they
/// were read, as GNU `tar`'s.
const CHANGED: i32 = 1;
/// Its exit code when the archive is not whole.
const FAILED: i32 = 2;

/// What [`program`] is where the system does not say: a path with nothing at
/// it. A bare name would be looked for on the `PATH`, and what is found there
/// run in the node's place.
const UNAVAILABLE: &str = "/pill-node-unavailable";

/// The most folders held open on the way to a name ([`Folders`]): a path may
/// have more parts than a process may have files open (256 on a Mac).
const OPEN_DIRS_MOST: usize = 64;

/// This node's own program, for the jobs it runs. One replaced by an update
/// since it started (Linux says ` (deleted)` of it) is the one now in its
/// place. Always a full path: were it wrong, a pack fails, and never falls
/// back to `tar`.
pub fn program() -> PathBuf {
    program_of(std::env::current_exe().ok(), Path::exists)
}

/// [`program`], the system saying it is `exe`, `there` whether a path is.
fn program_of(exe: Option<PathBuf>, there: impl Fn(&Path) -> bool) -> PathBuf {
    let Some(exe) = exe.filter(|exe| exe.is_absolute()) else { return PathBuf::from(UNAVAILABLE) };
    match exe.as_os_str().as_bytes().strip_suffix(b" (deleted)") {
        Some(replaced) if !there(&exe) => PathBuf::from(OsStr::from_bytes(replaced)),
        _ => exe,
    }
}

/// `pill-node sandbox-pack <list>`: its exit code.
pub fn main(args: &[OsString]) -> i32 {
    let [list] = args else {
        eprintln!("pill-node: usage: pill-node {ARG} <list>");
        return FAILED;
    };
    let sync = Ask::asked(|name| std::env::var_os(name));
    let as_ = Packing::asked(|name| std::env::var_os(name));
    let packed = at::open_path(Path::new(".")).and_then(|root| {
        let names = || File::open(list).map(|list| io::BufReader::new(list).split(b'\n'));
        match &sync {
            Some(sync) => pack_synced(root, names, sync, as_, io::stdout().lock()),
            None => pack_whole(root, names, as_, io::stdout().lock()),
        }
    });
    match packed {
        Ok(packed) if !packed.changed.is_empty() => {
            // Nothing else is said beside it: the pack's line tells by that
            // alone that it may be tried again. Each is named, as `tar` does:
            // the hub says how many there are by their lines.
            let said = pill_proto::sandbox_jobs::TAR_FILE_CHANGED.trim_end_matches('$');
            for name in &packed.changed {
                eprintln!("pill-node: {}{said}", shown(name));
            }
            CHANGED
        }
        Ok(packed) => {
            if let Some(said) = packed.left_out.said() {
                eprintln!("pill-node: {said}");
            }
            0
        }
        Err(err) => {
            eprintln!("pill-node: {err}");
            FAILED
        }
    }
}

/// A name as a line of text shows it.
fn shown(name: &[u8]) -> String {
    String::from_utf8_lossy(name).chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// What a pack that wrote a whole archive says of it.
#[derive(Debug, Default)]
struct Packed {
    /// The files that changed as they were read: sent, perhaps torn.
    changed: Vec<Vec<u8>>,
    left_out: LeftOut,
    /// The others, as they are sent, and as each was when it was read.
    sent: Vec<(Vec<u8>, Seen)>,
}

/// The names not sent: through a link, out of the folder, or no file. The
/// first alone is kept, however many there are.
#[derive(Debug, Default, PartialEq)]
struct LeftOut {
    count: usize,
    first: Option<Vec<u8>>,
}

impl LeftOut {
    fn add(&mut self, name: Vec<u8>) {
        self.count += 1;
        self.first.get_or_insert(name);
    }

    /// What is said of them, on one line; nothing where there are none.
    fn said(&self) -> Option<String> {
        let first = shown(self.first.as_deref()?);
        Some(match self.count {
            1 => format!("1 file was not sent, reached through a link or no longer a file: {first}"),
            n => format!("{n} files were not sent, reached through a link or no longer files, first: {first}"),
        })
    }
}

/// How hard a pack is compressed: 2, as the hub does what a job brings back
/// (its `PULL_REMAKE_LEVEL`). It is sent twice, to the hub and on to the
/// sandbox, so its size counts as its making does. Of a 336 MB source tree
/// it makes 106.6 MB in 2.1 s, where 6 (gzip's own) makes 93.4 MB in 4.6 s;
/// 1, the fastest, makes 135.1 MB in 1.2 s, and what does not compress 5.5%
/// larger than it was (`zlib-rs` writes fixed codes alone there).
const PACK_LEVEL: flate2::Compression = flate2::Compression::new(2);

/// zstd's: its fastest but the negative ones. Of a 357 MB source tree it makes
/// 108.5 MB in 1.0 s, where gzip's 2 makes 113.8 MB in 2.6 s; 3 makes 95.8 MB
/// in 1.7 s. On one thread: packing goes on beside the thread's own work.
const PACK_ZSTD_LEVEL: i32 = 1;

/// What an archive is compressed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Packing {
    /// At the level that suits what is packed ([`level_of`]).
    Gzip,
    /// At [`PACK_ZSTD_LEVEL`], whatever is packed: what does not compress it
    /// soon gives up on, and stores.
    Zstd,
}

impl Packing {
    /// What the hub's line asks for by `var`: zstd only by the very word it
    /// says ([`wire::PACK_ZSTD_VAR`]), for a hub from before reads gzip alone.
    fn asked(var: impl Fn(&str) -> Option<OsString>) -> Packing {
        if var(wire::PACK_ZSTD_VAR).is_some_and(|said| said == "1") { Packing::Zstd } else { Packing::Gzip }
    }
}

/// How an archive is compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Gzip(flate2::Compression),
    Zstd(i32),
}

/// What compresses an archive as it is written.
enum Compressor<W: Write> {
    Gzip(flate2::write::GzEncoder<W>),
    Zstd(zstd::stream::write::Encoder<'static, W>),
}

impl<W: Write> Compressor<W> {
    fn new(out: W, level: Level) -> io::Result<Compressor<W>> {
        Ok(match level {
            Level::Gzip(level) => Compressor::Gzip(flate2::write::GzEncoder::new(out, level)),
            Level::Zstd(level) => {
                let mut zstd = zstd::stream::write::Encoder::new(out, level)?;
                // As gzip has one of its own: what comes out torn is told.
                zstd.include_checksum(true)?;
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

/// The endings of files that are compressed already: to compress one again
/// takes a processor as long as any other, and makes it no smaller. (A
/// `.tar.gz` ends in `.gz`, a `.tar.zst` in `.zst`.)
const COMPRESSED: [&str; 23] = [
    "tgz", "gz", "zst", "xz", "bz2", "zip", "7z", "br", "mp4", "mov", "mkv", "webm", "webp", "jpg", "jpeg", "png", "avif", "woff2", "mp3", "m4a", "aac", "ogg", "flac",
];

/// The least bytes of files a pack is stored for, not compressed: a smaller
/// one is soon made either way.
const STORE_LEAST: u64 = 1024 * 1024;

/// The most an entry adds to an archive beside its file and its name: its
/// header, its padding, and the header and padding of a long name's own.
const ENTRY_MOST: u64 = 2048;

/// Whether `name` ends as a file compressed already does ([`COMPRESSED`]), in
/// any case.
fn is_compressed(name: &OsStr) -> bool {
    Path::new(name).extension().is_some_and(|ending| COMPRESSED.iter().any(|known| ending.eq_ignore_ascii_case(known)))
}

/// How hard the files `names` names in `root` are compressed: not at all
/// (stored in the gzip as they are, which any `gzip` or `tar -xz` reads too)
/// where there is [`STORE_LEAST`] of them and three quarters of their bytes are
/// in files compressed already, by their names; else at [`PACK_LEVEL`]. Packing
/// goes on beside the thread's own work, on a machine that may have two
/// processors.
///
/// Stored, it is as large as its files: where that may be past the most a
/// sandbox is sent it is compressed, as it may fit then.
///
/// Each name is looked at as [`pack`] looks at it, never through a link nor out
/// of the folder. One that cannot be is not counted: what is wrong with it is
/// `pack`'s to say.
fn level_of(root: Dir, names: impl Iterator<Item = io::Result<Vec<u8>>>) -> io::Result<flate2::Compression> {
    let mut folders = Folders::of(root);
    let (mut all, mut compressed, mut entries) = (0u64, 0u64, 0u64);
    for name in names {
        let name = name?;
        entries = entries.saturating_add(ENTRY_MOST + name.len() as u64);
        let Some((file, above)) = parts_of(&name) else { continue };
        let Ok(now) = folders.reach(&above).and_then(|folder| at::stat(folder, file)) else { continue };
        if now.kind == Kind::File {
            all = all.saturating_add(now.len);
            if is_compressed(file) {
                compressed = compressed.saturating_add(now.len);
            }
        }
    }
    // (What stores it adds five bytes to each block, far under a 256th.)
    const MOST: u64 = pill_proto::sandbox_jobs::SANDBOX_ARCHIVE_MOST;
    let fits = all.saturating_add(entries) <= MOST - MOST / 256;
    let store = all >= STORE_LEAST && u128::from(compressed) * 4 >= u128::from(all) * 3 && fits;
    Ok(if store { flate2::Compression::none() } else { PACK_LEVEL })
}

/// Packs all `names` gives `as_` the hub asked, for gzip at the level that suits
/// it ([`level_of`]).
fn pack_whole<I: Iterator<Item = io::Result<Vec<u8>>>>(root: Dir, names: impl Fn() -> io::Result<I>, as_: Packing, out: impl Write) -> io::Result<Packed> {
    let level = match as_ {
        Packing::Gzip => Level::Gzip(level_of(root.try_clone()?, names()?)?),
        Packing::Zstd => Level::Zstd(PACK_ZSTD_LEVEL),
    };
    pack(root, names()?, level, out)
}

/// Writes the files and links `names` names in `root` to `out`, a compressed
/// tar, each read as its name comes, and once: Git lists a file in conflict
/// once a side. A name not there, or that cannot be read, fails the pack.
///
/// Compressed at `level`: gzip's any `gzip` or `tar -xz` reads.
fn pack(root: Dir, names: impl Iterator<Item = io::Result<Vec<u8>>>, level: Level, out: impl Write) -> io::Result<Packed> {
    let mut archive = Archive::new(root, level, out)?;
    let mut listed: HashSet<Vec<u8>> = HashSet::new();
    for name in names {
        let name = name?;
        if listed.insert(sent_as(&name).to_vec()) {
            archive.send(name, b"")?;
        }
    }
    archive.finish()
}

/// An archive being written, and what it says of what it holds.
struct Archive<W: Write> {
    tar: tar::Builder<Compressor<io::BufWriter<W>>>,
    folders: Folders,
    packed: Packed,
}

impl<W: Write> Archive<W> {
    fn new(root: Dir, level: Level, out: W) -> io::Result<Archive<W>> {
        Ok(Archive { tar: tar::Builder::new(Compressor::new(io::BufWriter::new(out), level)?), folders: Folders::of(root), packed: Packed::default() })
    }

    /// Sends the file or link `name` names, its name after `under` in the
    /// archive.
    fn send(&mut self, name: Vec<u8>, under: &[u8]) -> io::Result<()> {
        if name.is_empty() {
            return Ok(());
        }
        match pack_one(&mut self.tar, &mut self.folders, &name, under).map_err(|err| naming(&name, &err))? {
            Sent::Whole(seen) => self.packed.sent.push((sent_as(&name).to_vec(), seen)),
            Sent::Changed => self.packed.changed.push(name),
            Sent::LeftOut => self.packed.left_out.add(name),
        }
        Ok(())
    }

    /// Writes an entry of the pack's own, no file of the folder's.
    fn note(&mut self, name: &str, text: &[u8]) -> io::Result<()> {
        append(&mut self.tar, &mut header(tar::EntryType::Regular, 0o600, 0, text.len() as u64), name.as_bytes(), None, text)
    }

    fn finish(self) -> io::Result<Packed> {
        self.tar.into_inner()?.finish()?.into_inner().map_err(io::IntoInnerError::into_error)?.flush()?;
        Ok(self.packed)
    }
}

/// `err`, saying which name it is of.
fn naming(name: &[u8], err: &io::Error) -> io::Error {
    io::Error::new(err.kind(), format!("{}: {err}", shown(name)))
}

/// How much older than the moment it was looked at a file's times must be for
/// them to tell a later write: one in the same tick of the disk's clock
/// leaves them as they were. Some disks' ticks are two seconds.
const SETTLED_AFTER: Duration = Duration::from_secs(2);

/// What a file or link was when it was read: were any of it other now, it
/// changed.
///
/// One change does not show: on Linux, a write through a shared memory map to
/// a page already written to and not yet on the disk moves no time of the
/// file, nor does its writing to the disk. The file is taken for the same until
/// it is next written to after that.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    /// A link's target; none for a file.
    target: Option<Vec<u8>>,
    mode: u32,
    len: u64,
    /// Its times, in seconds and nanoseconds: `changed` moves with any change
    /// to it but the one above, and no program sets it back.
    modified: (i64, u32),
    changed: (i64, u32),
    /// Its device and inode.
    id: [u64; 2],
    /// Whether its times were old enough ([`SETTLED_AFTER`]) to tell that it
    /// is still what was read. One whose are not is sent again.
    settled: bool,
}

impl Seen {
    fn new(target: Option<Vec<u8>>, mode: u32, len: u64, modified: (i64, u32), changed: (i64, u32), id: [u64; 2], looked_at: SystemTime) -> Seen {
        let old = |(secs, nanos): (i64, u32)| {
            let at = u64::try_from(secs).ok().and_then(|secs| UNIX_EPOCH.checked_add(Duration::new(secs, nanos)));
            at.and_then(|at| at.checked_add(SETTLED_AFTER)).is_some_and(|at| at <= looked_at)
        };
        Seen { target, mode: mode & 0o777, len, modified, changed, id, settled: old(modified) && old(changed) }
    }

    /// A file held open.
    fn file(meta: &std::fs::Metadata, looked_at: SystemTime) -> Seen {
        let nanos = |nanos: i64| u32::try_from(nanos).unwrap_or(0);
        Seen::new(None, meta.mode(), meta.len(), (meta.mtime(), nanos(meta.mtime_nsec())), (meta.ctime(), nanos(meta.ctime_nsec())), [meta.dev(), meta.ino()], looked_at)
    }

    /// A name in a folder, a link's `target` read.
    fn named(stat: &at::Stat, target: Option<Vec<u8>>, looked_at: SystemTime) -> Seen {
        // A time that cannot be told is never old enough.
        let time = |at: Option<SystemTime>| at.and_then(|at| at.duration_since(UNIX_EPOCH).ok()).and_then(|since| Some((i64::try_from(since.as_secs()).ok()?, since.subsec_nanos()))).unwrap_or((-1, 0));
        Seen::new(target, stat.mode, stat.len, time(stat.modified), time(stat.changed), stat.id, looked_at)
    }

    /// Whether what was read when this was seen is what `now` would be read as.
    fn still(&self, now: &Seen) -> bool {
        self.settled && Seen { settled: true, ..now.clone() } == *self
    }
}

/// What the hub's line tells a pack of the folder's earlier ones
/// ([`wire::pack_line_with_sync`]).
struct Ask {
    /// Where manifests are kept.
    dir: PathBuf,
    /// The real path of the folder packed.
    folder: Vec<u8>,
    /// The pack the hub has, and what this one is kept under.
    base: Option<String>,
    next: String,
    /// The file it says what it wrote in.
    result: PathBuf,
}

impl Ask {
    /// What `var` says; none where any of it is missing or is not what a hub
    /// says: the folder is then packed whole and nothing is kept.
    fn asked(var: impl Fn(&str) -> Option<OsString>) -> Option<Ask> {
        let id = |name| var(name).and_then(|id| id.into_string().ok()).filter(|id| is_pack_sync_id(id));
        let path = |name| var(name).map(PathBuf::from).filter(|path| path.is_absolute());
        Some(Ask {
            dir: path(wire::PACK_MANIFEST_DIR_VAR)?,
            folder: path(wire::PACK_FOLDER_REAL_VAR)?.into_os_string().as_bytes().to_vec(),
            base: id(wire::PACK_BASE_ID_VAR),
            next: id(wire::PACK_NEXT_ID_VAR)?,
            result: path(wire::PACK_RESULT_FILE_VAR)?,
        })
    }

    fn manifest(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{}{id}.bin", wire::PACK_MANIFEST_PREFIX))
    }

    /// Says what was written to standard output. What is not whole must be
    /// said so: where it cannot be, the pack fails.
    fn say(&self, what: &str) -> io::Result<()> {
        private_file(&self.result)?.write_all(format!("{what}\n").as_bytes())
    }

    /// Writes down what the folder was, whole or not at all, and lets go of
    /// the oldest manifests past [`MANIFESTS_MOST`]. (A pack reads its base's
    /// whole before it looks at a file, so none is taken from under one.)
    fn keep(&self, seen: HashMap<Vec<u8>, Seen>) -> io::Result<()> {
        let to = self.manifest(&self.next);
        let part = to.with_extension(format!("{}.part", std::process::id()));
        let written = private_file(&part).and_then(|mut file| file.write_all(&Manifest { folder: self.folder.clone(), seen }.to_bytes())).and_then(|()| std::fs::rename(&part, &to));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
            return written;
        }
        let kept = |entry: std::fs::DirEntry| {
            let name = entry.file_name();
            let ours = name.as_bytes().starts_with(wire::PACK_MANIFEST_PREFIX.as_bytes()) && name.as_bytes().ends_with(b".bin");
            Some((entry.metadata().ok().filter(|_| ours)?.modified().ok()?, entry.path()))
        };
        let mut all: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(&self.dir)?.flatten().filter_map(kept).filter(|(_, path)| *path != to).collect();
        all.sort();
        for (_, path) in all.iter().rev().skip(MANIFESTS_MOST - 1) {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }
}

/// The most manifests kept for one thread's folders, the last used first.
const MANIFESTS_MOST: usize = 8;

/// A file made anew for its owner alone.
fn private_file(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)
}

/// What a folder was when it was last packed: each file and link sent.
struct Manifest {
    folder: Vec<u8>,
    seen: HashMap<Vec<u8>, Seen>,
}

impl Manifest {
    const MAGIC: &[u8] = b"pill-pack-manifest 1\n";

    /// Its fields one after the other, each text's length before it, and the
    /// SHA-256 of all of it last.
    fn to_bytes(&self) -> Vec<u8> {
        fn text(out: &mut Vec<u8>, text: &[u8]) {
            out.extend((text.len() as u64).to_le_bytes());
            out.extend(text);
        }
        let mut out = Self::MAGIC.to_vec();
        text(&mut out, &self.folder);
        out.extend((self.seen.len() as u64).to_le_bytes());
        for (name, seen) in &self.seen {
            text(&mut out, name);
            out.push(u8::from(seen.target.is_some()) | (u8::from(seen.settled) << 1));
            text(&mut out, seen.target.as_deref().unwrap_or_default());
            out.extend(seen.mode.to_le_bytes());
            out.extend(seen.len.to_le_bytes());
            for (secs, nanos) in [seen.modified, seen.changed] {
                out.extend(secs.to_le_bytes());
                out.extend(nanos.to_le_bytes());
            }
            out.extend(seen.id.iter().flat_map(|part| part.to_le_bytes()));
        }
        let sum = sha2::Sha256::digest(&out);
        out.extend(sum);
        out
    }

    /// As [`Manifest::to_bytes`] wrote it; none for anything else.
    fn from_bytes(bytes: &[u8]) -> Option<Manifest> {
        struct Left<'a>(&'a [u8]);
        impl<'a> Left<'a> {
            fn take(&mut self, len: usize) -> Option<&'a [u8]> {
                let (taken, left) = self.0.split_at_checked(len)?;
                self.0 = left;
                Some(taken)
            }
            fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
                self.take(N)?.try_into().ok()
            }
            fn number(&mut self) -> Option<u64> {
                self.array().map(u64::from_le_bytes)
            }
            fn text(&mut self) -> Option<Vec<u8>> {
                let len = usize::try_from(self.number()?).ok()?;
                self.take(len).map(<[u8]>::to_vec)
            }
            fn time(&mut self) -> Option<(i64, u32)> {
                Some((i64::from_le_bytes(self.array()?), u32::from_le_bytes(self.array()?)))
            }
        }
        let (all, sum) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
        if sha2::Sha256::digest(all).as_slice() != sum {
            return None;
        }
        let mut left = Left(all.strip_prefix(Self::MAGIC)?);
        let folder = left.text()?;
        let mut seen = HashMap::new();
        for _ in 0..left.number()? {
            let name = left.text()?;
            let [flags] = left.array()?;
            let target = left.text()?;
            let one = Seen {
                target: (flags & 1 != 0).then_some(target),
                settled: flags & 2 != 0,
                mode: u32::from_le_bytes(left.array()?),
                len: left.number()?,
                modified: left.time()?,
                changed: left.time()?,
                id: [left.number()?, left.number()?],
            };
            seen.insert(name, one);
        }
        left.0.is_empty().then_some(Manifest { folder, seen })
    }
}

/// What is not in a folder as it was when it was last packed.
#[derive(Debug, Default)]
struct Changes {
    /// The names to send, as they are listed, and those gone, as they were
    /// sent.
    send: Vec<Vec<u8>>,
    gone: Vec<Vec<u8>>,
    /// The bytes of the files to send, and of every file listed.
    bytes: u64,
    all_bytes: u64,
    /// How many are as they were.
    same: usize,
}

/// The most bytes of changed files that are always sent alone, and the most
/// names: past them, only where they are at most half of the folder's.
const DELTA_BYTES: u64 = 8 * 1024 * 1024;
const DELTA_NAMES: usize = 1000;

impl Changes {
    /// Whether to send them alone is worth what the hub then does to put the
    /// folder together.
    fn worth_it(&self) -> bool {
        let names = self.send.len() + self.gone.len();
        (self.bytes <= DELTA_BYTES || self.bytes <= self.all_bytes / 2) && (names <= DELTA_NAMES || names <= (names + self.same) / 2)
    }
}

/// What of `names` in `root` is not as `then` says it was. Each is looked at as
/// [`pack_one`] looks at it, a part at a time from the folder held open and
/// never through a link; none is taken for the same on less than all of
/// [`Seen`]. None at all where one is no file or link, or is reached through
/// a link: what may be left out of a pack is the whole pack's to say. A name
/// that is not there fails it, as it does a pack.
fn changes(root: Dir, names: impl Iterator<Item = io::Result<Vec<u8>>>, then: &HashMap<Vec<u8>, Seen>) -> io::Result<Option<Changes>> {
    let mut folders = Folders::of(root);
    let mut found = Changes::default();
    // Git lists a file in conflict once a side.
    let mut listed: HashSet<Vec<u8>> = HashSet::new();
    for name in names {
        let name = name?;
        if name.is_empty() || !listed.insert(sent_as(&name).to_vec()) {
            continue;
        }
        let Some(now) = look(&mut folders, &name).map_err(|err| naming(&name, &err))? else { return Ok(None) };
        let len = if now.target.is_none() { now.len } else { 0 };
        found.all_bytes = found.all_bytes.saturating_add(len);
        if then.get(sent_as(&name)).is_some_and(|then| then.still(&now)) {
            found.same += 1;
        } else {
            found.bytes = found.bytes.saturating_add(len);
            found.send.push(name);
        }
    }
    found.gone = then.keys().filter(|name| !listed.contains(*name)).cloned().collect();
    found.gone.sort();
    Ok(Some(found))
}

/// What `name` names now; none where [`pack_one`] would leave it out.
fn look(folders: &mut Folders, name: &[u8]) -> io::Result<Option<Seen>> {
    let Some((file, above)) = parts_of(name) else { return Ok(None) };
    let Some(folder) = unless_link(folders.reach(&above))? else { return Ok(None) };
    let looked_at = SystemTime::now();
    let now = at::stat(folder, file)?;
    Ok(match now.kind {
        Kind::File => Some(Seen::named(&now, None, looked_at)),
        Kind::Link => Some(Seen::named(&now, Some(at::read_link(folder, file)?.into_os_string().as_bytes().to_vec()), looked_at)),
        Kind::Dir | Kind::Other => None,
    })
}

/// Packs what `names` gives for a hub that may have an earlier pack of it, and
/// says what it wrote ([`Ask::say`]).
fn pack_synced<I: Iterator<Item = io::Result<Vec<u8>>>>(root: Dir, names: impl Fn() -> io::Result<I>, sync: &Ask, as_: Packing, out: impl Write) -> io::Result<Packed> {
    // One that is not there, not whole or of another folder is none.
    let base = sync.base.as_ref().and_then(|id| Some((id, std::fs::read(sync.manifest(id)).ok()?)));
    let base = base.and_then(|(id, bytes)| Some((id, Manifest::from_bytes(&bytes).filter(|then| then.folder == sync.folder)?)));
    if let Some((id, then)) = base {
        match changes(root.try_clone()?, names()?, &then.seen)? {
            Some(found) if found.send.is_empty() && found.gone.is_empty() => {
                // Used now: not among the oldest, nor swept.
                let _ = File::open(sync.manifest(id)).and_then(|kept| kept.set_modified(SystemTime::now()));
                sync.say(&format!("unchanged {id}"))?;
                return Ok(Packed::default());
            }
            Some(found) if found.worth_it() => return delta(root, id, then, found, sync, as_, out),
            _ => {}
        }
    }
    let mut packed = pack_whole(root, names, as_, out)?;
    if packed.changed.is_empty() && packed.left_out.count == 0 && sync.keep(std::mem::take(&mut packed.sent).into_iter().collect()).is_ok() {
        sync.say(&format!("full {}", sync.next))?;
    }
    Ok(packed)
}

/// Writes what changed since the pack `base` alone: which pack that is and the
/// names that are gone, in entries no file's name can be taken for
/// ([`wire::PACK_DELTA_FILES`] begins each file's), then each file.
fn delta(root: Dir, base: &str, then: Manifest, found: Changes, sync: &Ask, as_: Packing, out: impl Write) -> io::Result<Packed> {
    let level = match as_ {
        Packing::Gzip => Level::Gzip(level_of(root.try_clone()?, found.send.iter().cloned().map(Ok))?),
        Packing::Zstd => Level::Zstd(PACK_ZSTD_LEVEL),
    };
    let mut archive = Archive::new(root, level, out)?;
    archive.note(wire::PACK_DELTA_INFO, format!("v=1\nbase={base}\n").as_bytes())?;
    let gone: Vec<u8> = found.gone.iter().flat_map(|name| name.iter().copied().chain([0])).collect();
    archive.note(wire::PACK_DELTA_DELETES, &gone)?;
    for name in found.send {
        archive.send(name, wire::PACK_DELTA_FILES.as_bytes())?;
    }
    let mut packed = archive.finish()?;
    // It was a file a moment ago, and what is sent already says nothing of
    // it: it changed as the folder was read, and is tried again.
    if packed.left_out.count > 0 {
        packed.changed.extend(std::mem::take(&mut packed.left_out).first);
    }
    if packed.changed.is_empty() {
        let mut seen = then.seen;
        for name in &found.gone {
            seen.remove(name);
        }
        seen.extend(std::mem::take(&mut packed.sent));
        // Not kept, the next pack finds no base, and sends the folder whole.
        let _ = sync.keep(seen);
        sync.say(&format!("delta {base} {}", sync.next))?;
    }
    Ok(packed)
}

/// How a name was sent.
enum Sent {
    Whole(Seen),
    Changed,
    LeftOut,
}

/// A name as it is sent: without the `./` it is listed with.
fn sent_as(name: &[u8]) -> &[u8] {
    name.strip_prefix(b"./").unwrap_or(name)
}

/// The file `name` names, and the folders on the way to it; none where it has a
/// part that is no name (`..`, `.`, or nothing, as a full path's first is).
fn parts_of(name: &[u8]) -> Option<(&OsStr, Vec<&OsStr>)> {
    let mut parts: Vec<&OsStr> = sent_as(name).split(|b| *b == b'/').map(OsStr::from_bytes).collect();
    if parts.iter().any(|part| part.is_empty() || *part == "." || *part == "..") {
        return None;
    }
    let file = parts.pop()?;
    Some((file, parts))
}

/// Sends one name, `under` before it in the archive.
fn pack_one<W: Write>(tar: &mut tar::Builder<W>, folders: &mut Folders, name: &[u8], under: &[u8]) -> io::Result<Sent> {
    let Some((file, above)) = parts_of(name) else { return Ok(Sent::LeftOut) };
    let name = &[under, sent_as(name)].concat();
    let Some(folder) = unless_link(folders.reach(&above))? else { return Ok(Sent::LeftOut) };
    let looked_at = SystemTime::now();
    let now = at::stat(folder, file)?;
    match now.kind {
        Kind::Link => {
            let target = at::read_link(folder, file)?;
            let modified = now.modified.and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |since| since.as_secs());
            let mut header = header(tar::EntryType::Symlink, 0o777, modified, 0);
            append(tar, &mut header, name, Some(target.as_os_str().as_bytes()), io::empty())?;
            Ok(Sent::Whole(Seen::named(&now, Some(target.into_os_string().as_bytes().to_vec()), looked_at)))
        }
        Kind::File => {
            // Never waiting, should a pipe have taken its place.
            let Some(opened) = unless_link(at::open_file(folder, file, OpenFile::read().nonblocking()))? else { return Ok(Sent::LeftOut) };
            let before = opened.metadata()?;
            if !before.is_file() {
                return Ok(Sent::LeftOut);
            }
            let mut header = header(tar::EntryType::Regular, before.mode() & 0o7777, u64::try_from(before.mtime()).unwrap_or(0), before.len());
            let mut whole = Whole { file: &opened, left: before.len(), short: false };
            append(tar, &mut header, name, None, &mut whole)?;
            let after = opened.metadata()?;
            // `ctime` too: whoever writes a file can set its `mtime` back. A
            // link made to it, or its mode changed, moves it as well: packed
            // once more, for nothing.
            let as_it_is = |meta: &std::fs::Metadata| (meta.len(), meta.mtime(), meta.mtime_nsec(), meta.ctime(), meta.ctime_nsec());
            let same = !whole.short && as_it_is(&before) == as_it_is(&after);
            // As it was before it was read: whatever is done to it since shows.
            Ok(if same { Sent::Whole(Seen::file(&before, looked_at)) } else { Sent::Changed })
        }
        Kind::Dir | Kind::Other => Ok(Sent::LeftOut),
    }
}

/// What `opened` opened; none where a link, or what is no folder, stands in
/// the way.
fn unless_link<T>(opened: io::Result<T>) -> io::Result<Option<T>> {
    match opened {
        Ok(opened) => Ok(Some(opened)),
        Err(err) if is_link_or_not_dir(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

/// An entry's header. Its owner is left out: the sandbox's own is who
/// unpacks it.
fn header(kind: tar::EntryType, mode: u32, modified: u64, len: u64) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(kind);
    header.set_mode(mode);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(modified);
    header.set_size(len);
    header
}

/// Appends an entry, its name and a link's target as their bytes are. One too
/// long for the header goes whole in an entry of its own before it, as GNU
/// `tar` writes it, and the header holds a stand-in no reader uses. The `tar`
/// crate would have the header hold as much of the name as is UTF-8, and
/// refuses one that is not from its first byte.
fn append<W: Write>(tar: &mut tar::Builder<W>, header: &mut tar::Header, name: &[u8], target: Option<&[u8]>, data: impl Read) -> io::Result<()> {
    if let Some(target) = target {
        header.as_old_mut().linkname = field(tar, tar::EntryType::GNULongLink, target)?;
    }
    header.as_old_mut().name = field(tar, tar::EntryType::GNULongName, name)?;
    header.set_cksum();
    tar.append(header, data)
}

/// What a header's field of 100 bytes holds of `text`: all of it where it
/// fits, else a stand-in, `text` written to `tar` as a `long` entry.
fn field<W: Write>(tar: &mut tar::Builder<W>, long: tar::EntryType, text: &[u8]) -> io::Result<[u8; 100]> {
    let mut field = [0; 100];
    if let Some(whole) = field.get_mut(..text.len()) {
        whole.copy_from_slice(text);
        return Ok(field);
    }
    // The NUL that ends it is counted, as GNU `tar` does.
    let mut header = header(long, 0o644, 0, text.len() as u64 + 1);
    const LONG: &[u8] = b"././@LongLink";
    header.as_old_mut().name[..LONG.len()].copy_from_slice(LONG);
    header.set_cksum();
    tar.append(&header, text.chain(&b"\0"[..]))?;
    const STAND_IN: &[u8] = b"pill-long-name";
    field[..STAND_IN.len()].copy_from_slice(STAND_IN);
    Ok(field)
}

/// The folder packed, and the folders held open on the way to the last name:
/// names come a folder at a time, so few are opened twice. Past
/// [`OPEN_DIRS_MOST`] of them only the last is held, and those before it are
/// opened again for the next name.
struct Folders {
    root: Dir,
    open: Vec<(OsString, Dir)>,
    past: Option<Dir>,
}

impl Folders {
    fn of(root: Dir) -> Folders {
        Folders { root, open: Vec::new(), past: None }
    }

    /// The folder `parts` below the root, each part opened in the one
    /// before it, never through a link.
    fn reach(&mut self, parts: &[&OsStr]) -> io::Result<&Dir> {
        self.past = None;
        let shared = self.open.iter().zip(parts).take_while(|((name, _), part)| name == *part).count();
        self.open.truncate(shared);
        for part in &parts[shared..] {
            let next = at::open_dir(self.last(), part)?;
            if self.open.len() < OPEN_DIRS_MOST {
                self.open.push(((*part).to_owned(), next));
            } else {
                self.past = Some(next);
            }
        }
        Ok(self.last())
    }

    fn last(&self) -> &Dir {
        self.past.as_ref().or(self.open.last().map(|(_, dir)| dir)).unwrap_or(&self.root)
    }
}

/// A file read at the length its header says: what was added since is left,
/// and one cut short is made up with zeros, or every entry after it would be
/// read out of place.
struct Whole<'a> {
    file: &'a File,
    left: u64,
    short: bool,
}

impl Read for Whole<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let most = usize::try_from(self.left).unwrap_or(usize::MAX).min(buf.len());
        if most == 0 {
            return Ok(0);
        }
        let mut n = if self.short { 0 } else { self.file.read(&mut buf[..most])? };
        if n == 0 {
            self.short = true;
            buf[..most].fill(0);
            n = most;
        }
        self.left -= n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// [`super::pack`], at [`PACK_LEVEL`].
    fn pack(root: Dir, names: impl Iterator<Item = io::Result<Vec<u8>>>, out: impl Write) -> io::Result<Packed> {
        super::pack(root, names, Level::Gzip(PACK_LEVEL), out)
    }

    /// `len` bytes that do not compress.
    fn noise(len: usize) -> Vec<u8> {
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        std::iter::repeat_with(|| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .take(len)
        .collect()
    }

    struct Scratch(PathBuf);

    impl Scratch {
        /// A folder `work` to pack, and `outside` beside it with a file of
        /// the same name as one in `work/sub`.
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-sandbox-pack-{name}-{}", uuid::Uuid::new_v4().simple()));
            for (at, text) in [("work/a.txt", "a"), ("work/sub/f.txt", "inside"), ("work/sub/g.txt", "inside too"), ("outside/f.txt", "OUTSIDE"), ("outside/g.txt", "OUTSIDE")] {
                let at = dir.join(at);
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(at, text).unwrap();
            }
            Scratch(dir)
        }

        fn work(&self) -> PathBuf {
            self.0.join("work")
        }

        /// `work/sub` swapped for a link to `outside`.
        fn swap(&self) {
            std::fs::rename(self.work().join("sub"), self.work().join("moved")).unwrap();
            symlink(self.0.join("outside"), self.work().join("sub")).unwrap();
        }

        fn pack(&self, names: &[&str]) -> (Packed, Vec<Entry>) {
            self.pack_as(names, |_| {})
        }

        /// The level `names` are packed at.
        fn level(&self, names: &[&str]) -> flate2::Compression {
            level_of(at::open_path(&self.work()).unwrap(), names.iter().map(|name| Ok(name.as_bytes().to_vec()))).unwrap()
        }

        /// Writes `len` bytes at `name` in the folder packed.
        fn sized(&self, name: &str, len: u64) {
            File::create(self.work().join(name)).unwrap().set_len(len).unwrap();
        }

        /// Packs `names`, `before` run as each is asked for.
        fn pack_as(&self, names: &[&str], mut before: impl FnMut(&str)) -> (Packed, Vec<Entry>) {
            let mut out = Vec::new();
            let names = names.iter().map(|name| {
                before(name);
                Ok(name.as_bytes().to_vec())
            });
            let packed = pack(at::open_path(&self.work()).unwrap(), names, &mut out).unwrap();
            (packed, entries(&out))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Debug, PartialEq)]
    struct Entry {
        path: String,
        kind: tar::EntryType,
        mode: u32,
        link: Option<PathBuf>,
        text: Vec<u8>,
    }

    /// How zstd's frames begin (RFC 8878).
    const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

    fn entries(archive: &[u8]) -> Vec<Entry> {
        let tar: Box<dyn Read + '_> = if archive.starts_with(&ZSTD_MAGIC) { Box::new(zstd::stream::read::Decoder::new(archive).unwrap()) } else { Box::new(flate2::read::GzDecoder::new(archive)) };
        let mut tar = tar::Archive::new(tar);
        tar.entries()
            .unwrap()
            .map(|entry| {
                let mut entry = entry.unwrap();
                let mut text = Vec::new();
                entry.read_to_end(&mut text).unwrap();
                Entry {
                    path: entry.path().unwrap().to_string_lossy().into_owned(),
                    kind: entry.header().entry_type(),
                    mode: entry.header().mode().unwrap(),
                    link: entry.link_name().unwrap().map(|l| l.into_owned()),
                    text,
                }
            })
            .collect()
    }

    fn texts(entries: &[Entry]) -> Vec<(&str, &str)> {
        entries.iter().map(|e| (e.path.as_str(), std::str::from_utf8(&e.text).unwrap())).collect()
    }

    #[test]
    fn files_and_links_are_sent_as_they_are() {
        let dir = Scratch::new("plain");
        let work = dir.work();
        std::fs::set_permissions(work.join("a.txt"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(work.join("empty"), "").unwrap();
        let deep = format!("{}/{}", "d".repeat(120), "f".repeat(120));
        std::fs::create_dir(work.join("d".repeat(120))).unwrap();
        std::fs::write(work.join(&deep), "deep").unwrap();
        // Out of the folder, to nothing, and longer than a header holds.
        let far = format!("/nowhere/{}", "x".repeat(150));
        symlink("../outside/f.txt", work.join("link")).unwrap();
        symlink(&far, work.join("far")).unwrap();
        let (packed, sent) = dir.pack(&["./a.txt", "./empty", &format!("./{deep}"), "./sub/f.txt", "./link", "./far", ""]);
        assert!(packed.changed.is_empty() && packed.left_out == LeftOut::default(), "{packed:?}");
        assert_eq!(texts(&sent), [("a.txt", "a"), ("empty", ""), (deep.as_str(), "deep"), ("sub/f.txt", "inside"), ("link", ""), ("far", "")]);
        assert_eq!(sent[0].mode, 0o755);
        assert_eq!((sent[4].kind, sent[4].link.as_deref()), (tar::EntryType::Symlink, Some(Path::new("../outside/f.txt"))));
        assert_eq!((sent[5].kind, sent[5].link.as_deref()), (tar::EntryType::Symlink, Some(Path::new(&far))));
    }

    /// Packed at [`PACK_LEVEL`], it is a gzipped tar like any other: the
    /// `tar` a sandbox unpacks it with gives back every byte, of what
    /// compresses and of what does not, which comes out hardly larger.
    #[test]
    fn a_pack_at_its_level_unpacks_whole_with_tar() {
        let dir = Scratch::new("level");
        let text = "the same line, over and over\n".repeat(40_000);
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let noise: Vec<u8> = (0..1_500_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        std::fs::write(dir.work().join("text"), &text).unwrap();
        std::fs::write(dir.work().join("noise"), &noise).unwrap();
        let mut out = Vec::new();
        let names = ["./text", "./sub/f.txt", "./noise"].map(|name| Ok(name.as_bytes().to_vec()));
        let packed = pack(at::open_path(&dir.work()).unwrap(), names.into_iter(), &mut out).unwrap();
        assert!(packed.changed.is_empty() && packed.left_out == LeftOut::default(), "{packed:?}");
        // RFC 1952: a gzip member, deflated, by neither the fastest algorithm
        // (4, level 1 alone) nor the slowest (2).
        assert_eq!((&out[..3], out[8]), (&[0x1f, 0x8b, 8][..], 0));
        // The text to a hundredth, the noise at most 1% over: level 1 is 5.5%.
        assert!(out.len() < noise.len() + noise.len() / 100 + text.len() / 100, "{} bytes", out.len());
        let (archive, to) = (dir.0.join("level.tgz"), dir.0.join("unpacked"));
        std::fs::write(&archive, &out).unwrap();
        std::fs::create_dir(&to).unwrap();
        assert!(std::process::Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(&to).status().unwrap().success());
        assert!(std::fs::read(to.join("text")).unwrap() == text.as_bytes() && std::fs::read(to.join("noise")).unwrap() == noise);
        assert_eq!(std::fs::read(to.join("sub/f.txt")).unwrap(), b"inside");
    }

    /// A folder of files compressed already is stored, not compressed again: a
    /// gzipped tar all the same, that `tar` and any other reader gives back
    /// whole, hardly larger than its files.
    #[test]
    fn what_is_compressed_already_is_stored_and_unpacks_whole() {
        let dir = Scratch::new("stored");
        let (big, small) = (noise(1_500_000), noise(300_000));
        let text = "the same line, over and over\n".repeat(10_000);
        for (name, body) in [("app.tgz", big.as_slice()), ("sub/hero.WebP", &small), ("notes.txt", text.as_bytes())] {
            std::fs::write(dir.work().join(name), body).unwrap();
        }
        let listed = ["./app.tgz", "./notes.txt", "./sub/hero.WebP", "./sub/f.txt"];
        let level = dir.level(&listed);
        assert_eq!(level, flate2::Compression::none());
        let mut out = Vec::new();
        let names = listed.map(|name| Ok(name.as_bytes().to_vec()));
        let packed = super::pack(at::open_path(&dir.work()).unwrap(), names.into_iter(), Level::Gzip(level), &mut out).unwrap();
        assert!(packed.changed.is_empty() && packed.left_out == LeftOut::default(), "{packed:?}");
        // RFC 1952: a gzip member, deflated; RFC 1951: its first block stored.
        assert_eq!((&out[..3], (out[10] >> 1) & 3), (&[0x1f, 0x8b, 8][..], 0));
        let whole = big.len() + small.len() + text.len();
        assert!(out.len() > whole && out.len() < whole + whole / 256 + 5 * ENTRY_MOST as usize, "{} bytes of {whole}", out.len());
        let sent = entries(&out);
        assert_eq!(sent.iter().map(|entry| entry.path.as_str()).collect::<Vec<_>>(), ["app.tgz", "notes.txt", "sub/hero.WebP", "sub/f.txt"]);
        assert!(sent[0].text == big && sent[1].text == text.as_bytes() && sent[2].text == small && sent[3].text == b"inside");
        let (archive, to) = (dir.0.join("stored.tgz"), dir.0.join("unpacked"));
        std::fs::write(&archive, &out).unwrap();
        std::fs::create_dir(&to).unwrap();
        assert!(std::process::Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(&to).status().unwrap().success());
        assert!(std::fs::read(to.join("app.tgz")).unwrap() == big && std::fs::read(to.join("sub/hero.WebP")).unwrap() == small);
        assert!(std::fs::read(to.join("notes.txt")).unwrap() == text.as_bytes());
    }

    /// Asked for zstd, it is one frame any zstd reads, checksum and all,
    /// smaller than gzip's, and what it holds is the same to the byte.
    #[test]
    fn a_pack_asked_for_as_zstd_holds_what_a_gzipped_one_does() {
        let dir = Scratch::new("zstd");
        std::fs::write(dir.work().join("text"), "the same line, over and over\n".repeat(40_000)).unwrap();
        std::fs::write(dir.work().join("noise"), noise(1_500_000)).unwrap();
        symlink("text", dir.work().join("link")).unwrap();
        let pack = |as_| {
            let mut out = Vec::new();
            let names = || Ok(["./text", "./link", "./sub/f.txt", "./noise"].into_iter().map(|name| Ok(name.as_bytes().to_vec())));
            let packed = pack_whole(at::open_path(&dir.work()).unwrap(), names, as_, &mut out).unwrap();
            assert!(packed.changed.is_empty() && packed.left_out == LeftOut::default(), "{packed:?}");
            out
        };
        let (gzip, zstd) = (pack(Packing::Gzip), pack(Packing::Zstd));
        assert!(gzip.starts_with(&[0x1f, 0x8b, 8]) && zstd.starts_with(&ZSTD_MAGIC));
        assert!(zstd.len() <= gzip.len(), "{} and {}", zstd.len(), gzip.len());
        assert!(entries(&zstd) == entries(&gzip));
        // Its checksum is in it (RFC 8878, 3.1.1.1.1), and so a byte turned in
        // what was stored as it is is told.
        assert_eq!(zstd[4] & 4, 4);
        let mut torn = zstd.clone();
        torn[zstd.len() / 2] ^= 1;
        assert!(zstd::stream::read::Decoder::new(&torn[..]).unwrap().read_to_end(&mut Vec::new()).is_err());
        // By nothing but the word a hub that reads it says.
        for (said, as_) in [(None, Packing::Gzip), (Some(""), Packing::Gzip), (Some("0"), Packing::Gzip), (Some("yes"), Packing::Gzip), (Some("1"), Packing::Zstd)] {
            assert_eq!(Packing::asked(|name| (name == wire::PACK_ZSTD_VAR).then(|| said.map(OsString::from)).flatten()), as_, "{said:?}");
        }
    }

    /// What changed alone is sent as zstd too, of a pack before it that was
    /// either.
    #[test]
    fn a_delta_is_packed_as_asked_whatever_its_base_was() {
        let dir = Scratch::new("zstd-delta");
        let sync = Syncing::new(&dir);
        settle();
        let all = ["./a.txt", "./sub/f.txt", "./sub/g.txt"];
        assert_eq!(sync.pack(&all, None, "p1").said.as_deref(), Some("full p1\n"));
        std::fs::write(dir.work().join("a.txt"), "changed").unwrap();
        let second = sync.pack_as(&all, Some("p1"), "p2", Packing::Zstd);
        assert_eq!(second.said.as_deref(), Some("delta p1 p2\n"));
        assert!(second.sent.iter().any(|entry| entry.path.ends_with("a.txt") && entry.text == b"changed") && !second.sent.iter().any(|entry| entry.path.ends_with("g.txt")), "{:?}", second.sent);
    }

    /// Stored only from [`STORE_LEAST`] on, where three quarters of the bytes
    /// are in files compressed already, and where it is sure to fit.
    #[test]
    fn a_folder_is_stored_only_where_that_is_worth_it() {
        let dir = Scratch::new("worth");
        let stored = |names: &[&str]| {
            let level = dir.level(names);
            assert!(level == PACK_LEVEL || level == flate2::Compression::none(), "{level:?}");
            level != PACK_LEVEL
        };
        dir.sized("code.rs", 8 * STORE_LEAST);
        assert!(!stored(&["./code.rs", "./sub/f.txt"]), "source");
        assert!(!stored(&[]), "nothing");
        // From the least on, and not a byte before.
        dir.sized("a.zip", STORE_LEAST - 1);
        assert!(!stored(&["./a.zip"]));
        dir.sized("a.zip", STORE_LEAST);
        assert!(stored(&["./a.zip", ""]));
        // From three quarters on, and not a byte before.
        dir.sized("a.zip", 3 * STORE_LEAST);
        dir.sized("b.txt", STORE_LEAST);
        assert!(stored(&["./a.zip", "./b.txt"]));
        dir.sized("b.txt", STORE_LEAST + 1);
        assert!(!stored(&["./a.zip", "./b.txt"]));
        // One that is past the most a sandbox is sent as it is may fit compressed.
        dir.sized("a.zip", pill_proto::sandbox_jobs::SANDBOX_ARCHIVE_MOST - 4 * STORE_LEAST);
        assert!(stored(&["./a.zip"]));
        dir.sized("a.zip", pill_proto::sandbox_jobs::SANDBOX_ARCHIVE_MOST - STORE_LEAST);
        assert!(!stored(&["./a.zip"]));
        dir.sized("a.zip", 1 << 40);
        assert!(!stored(&["./a.zip"]));
    }

    /// What is not sent is not counted: nothing is looked at through a link nor
    /// out of the folder, and a name not there is left for the pack to say.
    #[test]
    fn what_is_not_a_file_in_the_folder_says_nothing_of_the_level() {
        let dir = Scratch::new("uncounted");
        std::fs::write(dir.0.join("outside/big.zip"), noise(2 << 20)).unwrap();
        symlink("../outside/big.zip", dir.work().join("link.zip")).unwrap();
        symlink("../outside", dir.work().join("out")).unwrap();
        std::fs::create_dir(dir.work().join("folder.zip")).unwrap();
        let whole = dir.0.join("outside/big.zip");
        let uncounted = ["./link.zip", "./out/big.zip", "./../outside/big.zip", whole.to_str().unwrap(), "./folder.zip", "./gone.zip", "./gone/a.zip", "./a.txt/a.zip"];
        assert_eq!(dir.level(&uncounted), PACK_LEVEL);
        // Nor do they keep what is there from being counted.
        dir.sized("in.zip", STORE_LEAST);
        assert_eq!(dir.level(&[&uncounted[..], &["./in.zip"]].concat()), flate2::Compression::none());
        // A list that cannot be read is no list.
        let broken = [Ok(b"./in.zip".to_vec()), Err(io::Error::other("torn"))];
        assert_eq!(level_of(at::open_path(&dir.work()).unwrap(), broken.into_iter()).unwrap_err().to_string(), "torn");
    }

    #[test]
    fn a_file_is_known_for_compressed_by_its_ending_in_any_case() {
        for name in ["a.tgz", "a.tar.gz", "a.gz", "a.zst", "a.tar.zst", "a.xz", "a.bz2", "a.zip", "a.7z", "a.mp4", "a.mov", "a.mkv", "a.webm", "a.webp", "a.jpg", "a.jpeg", "a.png", "a.avif", "a.woff2", "a.mp3", "a.m4a", "a.aac", "a.ogg", "a.flac", "a.br", "A.TAR.GZ", "photo.JPeG"] {
            assert!(is_compressed(OsStr::new(name)), "{name}");
        }
        for name in ["a.rs", "a.tar", "a.svg", "a.woff", "zip", ".gz", "a.zip.txt", "a.zipx", "agz", "a."] {
            assert!(!is_compressed(OsStr::new(name)), "{name}");
        }
        assert!(is_compressed(OsStr::from_bytes(b"\xff.zip")) && !is_compressed(OsStr::from_bytes(b"a.\xff")));
    }

    /// The race this program is for: a folder swapped for a link after the
    /// names were listed, before any file in it is opened and between two.
    #[test]
    fn a_folder_swapped_for_a_link_sends_nothing_from_where_it_leads() {
        let dir = Scratch::new("before");
        let (packed, sent) = dir.pack_as(&["./a.txt", "./sub/f.txt", "./sub/g.txt"], |name| {
            if name == "./sub/f.txt" {
                dir.swap();
            }
        });
        assert_eq!(texts(&sent), [("a.txt", "a")]);
        assert_eq!(packed.left_out, LeftOut { count: 2, first: Some(b"./sub/f.txt".to_vec()) });

        // The folder it held open is still the one it listed.
        let dir = Scratch::new("between");
        let (packed, sent) = dir.pack_as(&["./sub/f.txt", "./sub/g.txt"], |name| {
            if name == "./sub/g.txt" {
                dir.swap();
            }
        });
        assert_eq!(texts(&sent), [("sub/f.txt", "inside"), ("sub/g.txt", "inside too")]);
        assert_eq!(packed.left_out, LeftOut::default());
    }

    /// As a writer beside it would: the folder and the link change places
    /// over and over while it packs.
    #[test]
    fn a_folder_swapped_over_and_over_never_sends_what_is_outside() {
        let dir = Scratch::new("racing");
        let (work, stop) = (dir.work(), AtomicBool::new(false));
        symlink(dir.0.join("outside"), work.join("link")).unwrap();
        let (mut inside, mut left_out) = (0, 0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let (sub, link, moved) = (work.join("sub"), work.join("link"), work.join("moved"));
                while !stop.load(Ordering::Relaxed) {
                    std::fs::rename(&sub, &moved).unwrap();
                    std::fs::rename(&link, &sub).unwrap();
                    std::fs::rename(&sub, &link).unwrap();
                    std::fs::rename(&moved, &sub).unwrap();
                }
            });
            let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let mut tries = 0;
            while (tries < 2_000 || inside == 0 || left_out == 0) && std::time::Instant::now() < until {
                tries += 1;
                let mut out = Vec::new();
                // Between two swaps the name is not there at all: that pack
                // fails, sending nothing.
                let Ok(packed) = pack(at::open_path(&work).unwrap(), [Ok(b"./sub/f.txt".to_vec())].into_iter(), &mut out) else { continue };
                left_out += packed.left_out.count;
                for entry in entries(&out) {
                    if entry.text != b"inside" {
                        stop.store(true, Ordering::Relaxed);
                        panic!("sent from outside: {entry:?}");
                    }
                    inside += 1;
                }
            }
            stop.store(true, Ordering::Relaxed);
        });
        assert!(inside > 0 && left_out > 0, "the race was never met: {inside} sent, {left_out} left out");
    }

    #[test]
    fn names_that_lead_out_or_are_no_files_are_left_out() {
        let dir = Scratch::new("names");
        let work = dir.work();
        symlink(dir.0.join("outside"), work.join("out")).unwrap();
        let pipe = std::ffi::CString::new(work.join("pipe").as_os_str().as_bytes()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        let whole = dir.0.join("outside/f.txt");
        let bad = ["./../outside/f.txt", "./sub/../../outside/f.txt", whole.to_str().unwrap(), "./out/f.txt", "./a.txt/f.txt", "./sub", "./pipe", "./sub//f.txt", "./"];
        let (packed, sent) = dir.pack(&bad);
        assert!(sent.is_empty(), "{sent:?}");
        assert_eq!(packed.left_out, LeftOut { count: bad.len(), first: Some(bad[0].as_bytes().to_vec()) });
    }

    #[test]
    fn a_name_no_longer_there_fails_the_pack_naming_it() {
        let dir = Scratch::new("gone");
        for name in ["./gone.txt", "./gone/f.txt"] {
            let err = pack(at::open_path(&dir.work()).unwrap(), [Ok(name.as_bytes().to_vec())].into_iter(), io::sink()).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
            assert!(err.to_string().starts_with(name), "{err}");
        }
    }

    /// An archive that does `then` to a file as the file's entry begins.
    struct Meddling<F: FnMut()> {
        out: Vec<u8>,
        then: Option<F>,
    }

    impl<F: FnMut()> Write for Meddling<F> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if let Some(mut then) = self.then.take() {
                then();
            }
            self.out.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A file added to or cut short as it is read is said to have changed,
    /// its entry as long as its header says and the next one in its place.
    #[test]
    fn a_file_changed_as_it_is_read_is_said_and_the_archive_stays_whole() {
        for grows in [true, false] {
            let dir = Scratch::new("changing");
            let big = dir.work().join("big");
            // Past what is held back before the archive is first written to.
            let mut seed = 7u64;
            let noise: Vec<u8> = std::iter::repeat_with(|| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 33) as u8
            })
            .take(2 << 20)
            .collect();
            std::fs::write(&big, &noise).unwrap();
            let mut out = Meddling {
                out: Vec::new(),
                then: Some(|| {
                    if grows {
                        std::fs::OpenOptions::new().append(true).open(&big).unwrap().write_all(b"more").unwrap();
                    } else {
                        std::fs::OpenOptions::new().write(true).open(&big).unwrap().set_len(1).unwrap();
                    }
                }),
            };
            let packed = pack(at::open_path(&dir.work()).unwrap(), [Ok(b"./big".to_vec()), Ok(b"./a.txt".to_vec())].into_iter(), &mut out).unwrap();
            assert_eq!(packed.changed, [b"./big".to_vec()], "grows: {grows}");
            let sent = entries(&out.out);
            assert_eq!(sent[0].text.len(), noise.len());
            assert_eq!(sent[0].text == noise, grows);
            assert_eq!((sent[1].path.as_str(), sent[1].text.as_slice()), ("a.txt", &b"a"[..]));
        }
    }

    /// ... and so is one written to as it is read whose length is as it was
    /// and whose `mtime` is set back to what it was: its `ctime` tells.
    #[test]
    fn a_file_changed_as_it_is_read_with_its_time_set_back_is_said() {
        let dir = Scratch::new("backdated");
        let big = dir.work().join("big");
        std::fs::write(&big, noise(2 << 20)).unwrap();
        let before = std::fs::metadata(&big).unwrap();
        // Or the write may fall in the tick of the clock the file was made in.
        settle();
        let mut out = Meddling {
            out: Vec::new(),
            then: Some(|| {
                let file = std::fs::OpenOptions::new().write(true).open(&big).unwrap();
                std::os::unix::fs::FileExt::write_all_at(&file, b"other", before.len() - 5).unwrap();
                file.set_modified(before.modified().unwrap()).unwrap();
            }),
        };
        let packed = pack(at::open_path(&dir.work()).unwrap(), [Ok(b"./big".to_vec())].into_iter(), &mut out).unwrap();
        let after = std::fs::metadata(&big).unwrap();
        assert_eq!((after.len(), after.modified().unwrap()), (before.len(), before.modified().unwrap()), "only its `ctime` tells");
        assert_eq!(packed.changed, [b"./big".to_vec()]);
    }

    /// A name, or a link's target, past what a header holds and not UTF-8
    /// from its first byte is sent as it is; so is one of just that length.
    #[cfg(target_os = "linux")] // a Mac's disk refuses such a name
    #[test]
    fn a_long_name_that_is_not_utf8_is_sent_byte_for_byte() {
        let dir = Scratch::new("raw");
        let raw = |len: usize, with: u8| [vec![0xff], vec![with; len - 1]].concat();
        let (file, link, most, target) = (raw(120, b'f'), raw(130, b'l'), raw(100, b'm'), raw(140, b't'));
        let at = |name: &[u8]| dir.work().join(OsStr::from_bytes(name));
        std::fs::write(at(&file), "long").unwrap();
        std::fs::write(at(&most), "most").unwrap();
        symlink(OsStr::from_bytes(&target), at(&link)).unwrap();
        let mut out = Vec::new();
        let names = [&file, &link, &most].map(|name| Ok([b"./", name.as_slice()].concat()));
        let packed = pack(at::open_path(&dir.work()).unwrap(), names.into_iter(), &mut out).unwrap();
        assert!(packed.changed.is_empty() && packed.left_out == LeftOut::default(), "{packed:?}");

        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(&out[..]));
        let mut sent = Vec::new();
        for entry in tar.entries().unwrap() {
            let mut entry = entry.unwrap();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            sent.push((entry.path_bytes().into_owned(), entry.link_name_bytes().map(|l| l.into_owned()), text));
        }
        assert_eq!(sent, [(file.clone(), None, "long".to_owned()), (link.clone(), Some(target.clone()), String::new()), (most.clone(), None, "most".to_owned())]);

        // And the machine's own `tar`, as a sandbox unpacks it.
        let to = dir.0.join("unpacked");
        std::fs::create_dir(&to).unwrap();
        std::fs::write(dir.0.join("raw.tgz"), &out).unwrap();
        assert!(std::process::Command::new("tar").arg("-xzf").arg(dir.0.join("raw.tgz")).arg("-C").arg(&to).status().unwrap().success());
        assert_eq!(std::fs::read(to.join(OsStr::from_bytes(&file))).unwrap(), b"long");
        assert_eq!(std::fs::read(to.join(OsStr::from_bytes(&most))).unwrap(), b"most");
        assert_eq!(std::fs::read_link(to.join(OsStr::from_bytes(&link))).unwrap().as_os_str().as_bytes(), target);
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 3);
    }

    /// Folders past the most held open: each name is still read from its own,
    /// whichever came before it.
    #[test]
    fn a_path_deeper_than_the_folders_held_open_is_sent() {
        let dir = Scratch::new("deep");
        let deep = |last: &str| format!("{}{last}", "d/".repeat(OPEN_DIRS_MOST + 10));
        let names = [deep("one/f.txt"), deep("one/g.txt"), deep("two/f.txt"), "sub/f.txt".to_owned(), deep("f.txt")];
        for name in &names {
            let at = dir.work().join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, name).unwrap();
        }
        let (packed, sent) = dir.pack(&names.each_ref().map(String::as_str));
        assert!(packed.changed.is_empty() && packed.left_out == LeftOut::default(), "{packed:?}");
        assert_eq!(texts(&sent), names.each_ref().map(|name| (name.as_str(), name.as_str())));

        let mut folders = Folders::of(at::open_path(&dir.work()).unwrap());
        for name in &names {
            let parts: Vec<&OsStr> = Path::new(name).parent().unwrap().iter().collect();
            folders.reach(&parts).unwrap();
            assert_eq!((folders.open.len(), folders.past.is_some()), (parts.len().min(OPEN_DIRS_MOST), parts.len() > OPEN_DIRS_MOST), "{name}");
        }

        // Never through a link there either.
        let last = dir.work().join(deep("one"));
        std::fs::remove_dir_all(&last).unwrap();
        symlink(dir.0.join("outside"), &last).unwrap();
        let (packed, sent) = dir.pack(&[&names[0]]);
        assert!(sent.is_empty() && packed.left_out.count == 1, "{sent:?} {packed:?}");
    }

    #[test]
    fn the_nodes_program_is_always_a_full_path() {
        let of = |exe: Option<&str>, there: bool| program_of(exe.map(PathBuf::from), |_| there);
        assert_eq!(of(Some("/opt/pill/pill-node"), true), Path::new("/opt/pill/pill-node"));
        // Replaced by an update as it ran; and one really named so.
        assert_eq!(of(Some("/opt/pill/pill-node (deleted)"), false), Path::new("/opt/pill/pill-node"));
        assert_eq!(of(Some("/opt/pill/pill-node (deleted)"), true), Path::new("/opt/pill/pill-node (deleted)"));
        // Not known: nothing `sh` would look for on the `PATH`.
        for unknown in [of(None, false), of(Some("pill-node"), true)] {
            assert_eq!(unknown, Path::new(UNAVAILABLE));
            assert!(unknown.is_absolute() && !unknown.exists());
        }
        assert_eq!(program(), std::env::current_exe().unwrap());
    }

    #[test]
    fn names_left_out_are_said_on_one_line() {
        let mut left_out = LeftOut::default();
        assert_eq!(left_out.said(), None);
        left_out.add(b"./sub/f\n.txt".to_vec());
        assert_eq!(left_out.said().unwrap(), "1 file was not sent, reached through a link or no longer a file: ./sub/f?.txt");
        left_out.add(b"./b.txt".to_vec());
        assert_eq!(left_out.said().unwrap(), "2 files were not sent, reached through a link or no longer files, first: ./sub/f?.txt");
    }

    #[test]
    fn a_name_is_shown_on_one_line() {
        assert_eq!(shown(b"./a\r\x1b[2J\xffb"), "./a??[2J\u{fffd}b");
    }

    /// A folder packed as the hub's line has it packed, over and over: its
    /// manifests and what each pack says it wrote are kept beside it.
    struct Syncing<'a> {
        dir: &'a Scratch,
        kept: PathBuf,
    }

    /// What one such pack came to.
    struct Synced {
        packed: Packed,
        sent: Vec<Entry>,
        /// The bytes written, and what it said they are.
        bytes: usize,
        said: Option<String>,
    }

    impl Synced {
        fn paths(&self) -> Vec<&str> {
            self.sent.iter().map(|entry| entry.path.as_str()).collect()
        }

        /// The names a delta says are gone.
        fn gone(&self) -> Vec<&str> {
            assert_eq!(self.paths()[..2], ["m/info", "m/deletes"]);
            std::str::from_utf8(&self.sent[1].text).unwrap().split_terminator('\0').collect()
        }
    }

    impl<'a> Syncing<'a> {
        fn new(dir: &'a Scratch) -> Syncing<'a> {
            let kept = dir.0.join("kept");
            std::fs::create_dir_all(&kept).unwrap();
            Syncing { dir, kept }
        }

        fn ask(&self, base: Option<&str>, next: &str) -> Ask {
            Ask { dir: self.kept.clone(), folder: self.dir.work().into_os_string().as_bytes().to_vec(), base: base.map(str::to_owned), next: next.to_owned(), result: self.kept.join(format!("{next}.mode")) }
        }

        fn has(&self, id: &str) -> bool {
            self.kept.join(format!("pack-manifest-{id}.bin")).exists()
        }

        fn pack(&self, names: &[&str], base: Option<&str>, next: &str) -> Synced {
            self.pack_as(names, base, next, Packing::Gzip)
        }

        fn pack_as(&self, names: &[&str], base: Option<&str>, next: &str, as_: Packing) -> Synced {
            let mut out = Vec::new();
            let ask = self.ask(base, next);
            let list = || Ok(names.iter().map(|name| Ok(name.as_bytes().to_vec())));
            let packed = pack_synced(at::open_path(&self.dir.work()).unwrap(), list, &ask, as_, &mut out).unwrap();
            assert!(out.is_empty() || out.starts_with(&ZSTD_MAGIC) == (as_ == Packing::Zstd));
            Synced { packed, sent: if out.is_empty() { Vec::new() } else { entries(&out) }, bytes: out.len(), said: std::fs::read_to_string(&ask.result).ok() }
        }
    }

    /// Long enough that what was written before is told from what is after.
    fn settle() {
        std::thread::sleep(SETTLED_AFTER + Duration::from_millis(100));
    }

    /// A folder packed before is sent as what changed in it since alone: a
    /// file's bytes, its mode, a link's target, a name new or gone, each as
    /// it is now; and nothing at all where nothing did.
    #[test]
    fn a_pack_after_another_sends_only_what_changed() {
        let dir = Scratch::new("delta");
        let work = dir.work();
        symlink("a.txt", work.join("link")).unwrap();
        let long = format!("{}/{}", "d".repeat(120), "f".repeat(120));
        std::fs::create_dir(work.join("d".repeat(120))).unwrap();
        for name in ["run.sh", "gone.txt", &long] {
            std::fs::write(work.join(name), name).unwrap();
        }
        let sync = Syncing::new(&dir);
        settle();
        let all = ["./a.txt", "./sub/f.txt", "./sub/g.txt", "./link", "./run.sh", "./gone.txt", &format!("./{long}")];
        let whole = sync.pack(&all, None, "p1");
        assert_eq!(whole.said.as_deref(), Some("full p1\n"));
        assert_eq!(whole.sent.len(), all.len());
        assert!(whole.packed.changed.is_empty() && whole.packed.left_out == LeftOut::default());
        assert_eq!(std::fs::metadata(sync.kept.join("pack-manifest-p1.bin")).unwrap().permissions().mode() & 0o777, 0o600);

        let same = sync.pack(&all, Some("p1"), "p2");
        assert_eq!((same.bytes, same.said.as_deref()), (0, Some("unchanged p1\n")));
        assert!(!sync.has("p2"), "nothing new to keep");

        // As long as it was and its time set back: only `ctime` tells.
        let then = std::fs::metadata(work.join("a.txt")).unwrap().modified().unwrap();
        std::fs::write(work.join("a.txt"), "b").unwrap();
        File::options().write(true).open(work.join("a.txt")).unwrap().set_modified(then).unwrap();
        std::fs::set_permissions(work.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_file(work.join("link")).unwrap();
        symlink("run.sh", work.join("link")).unwrap();
        std::fs::remove_file(work.join("gone.txt")).unwrap();
        std::fs::write(work.join(&long), "deeper").unwrap();
        std::fs::write(work.join("new.txt"), "new").unwrap();
        let now = ["./a.txt", "./sub/f.txt", "./sub/g.txt", "./link", "./run.sh", &format!("./{long}"), "./new.txt", ""];
        let part = sync.pack(&now, Some("p1"), "p3");
        assert_eq!(part.said.as_deref(), Some("delta p1 p3\n"));
        assert_eq!(part.paths(), ["m/info", "m/deletes", "f/a.txt", "f/link", "f/run.sh", &format!("f/{long}"), "f/new.txt"]);
        assert_eq!((part.sent[0].text.as_slice(), part.gone()), (&b"v=1\nbase=p1\n"[..], vec!["gone.txt"]));
        assert_eq!((part.sent[2].text.as_slice(), part.sent[4].mode, part.sent[5].text.as_slice()), (&b"b"[..], 0o755, &b"deeper"[..]));
        assert_eq!((part.sent[3].kind, part.sent[3].link.as_deref()), (tar::EntryType::Symlink, Some(Path::new("run.sh"))));

        // The next starts from there: what was just written is sent once
        // more, and then no more.
        settle();
        let again = sync.pack(&now, Some("p3"), "p4");
        assert_eq!(again.said.as_deref(), Some("delta p3 p4\n"));
        assert_eq!(again.gone(), Vec::<&str>::new());
        assert_eq!(sync.pack(&now, Some("p4"), "p5").said.as_deref(), Some("unchanged p4\n"));
        // Gone and nothing else is a change too.
        let less = sync.pack(&now[1..], Some("p4"), "p6");
        assert_eq!((less.paths().len(), less.gone()), (2, vec!["a.txt"]));
    }

    /// A file in conflict, which Git lists once a side, is sent once; and gone
    /// since, or changed, is said so once.
    #[test]
    fn a_name_listed_more_than_once_is_sent_once() {
        for sides in [2, 3] {
            let dir = Scratch::new("conflict");
            let sync = Syncing::new(&dir);
            settle();
            let listed = [vec!["./a.txt"; sides], vec!["a.txt", "./sub/f.txt"]].concat();
            let whole = sync.pack(&listed, None, "p1");
            assert_eq!((whole.paths(), whole.said.as_deref()), (vec!["a.txt", "sub/f.txt"], Some("full p1\n")));
            let gone = sync.pack(&["./sub/f.txt"], Some("p1"), "p2");
            assert_eq!((gone.paths(), gone.gone()), (vec!["m/info", "m/deletes"], vec!["a.txt"]));
            std::fs::write(dir.work().join("a.txt"), "other").unwrap();
            let changed = sync.pack(&listed, Some("p1"), "p3");
            assert_eq!((changed.paths(), changed.gone()), (vec!["m/info", "m/deletes", "f/a.txt"], Vec::<&str>::new()));
        }
    }

    /// A file written in the last moment before it was read may be written
    /// again with its times as they were: it is sent again however alike.
    #[test]
    fn a_file_just_written_is_never_taken_for_the_same() {
        let dir = Scratch::new("racy");
        let sync = Syncing::new(&dir);
        settle();
        std::fs::write(dir.work().join("a.txt"), "x").unwrap();
        let names = ["./a.txt", "./sub/f.txt"];
        assert_eq!(sync.pack(&names, None, "p1").said.as_deref(), Some("full p1\n"));
        let again = sync.pack(&names, Some("p1"), "p2");
        assert_eq!(again.said.as_deref(), Some("delta p1 p2\n"));
        assert_eq!(again.paths(), ["m/info", "m/deletes", "f/a.txt"]);

        let at = UNIX_EPOCH + Duration::new(1_000, 5);
        let seen = |changed: i64, looked_at| Seen::new(None, 0o100644, 1, (900, 0), (changed, 5), [1, 2], looked_at);
        assert!(seen(998, at).settled && !seen(999, at).settled && !seen(2_000, at).settled && !seen(-1, at).settled);
        let then = seen(998, at);
        assert!(then.still(&seen(998, at)) && then.still(&seen(998, UNIX_EPOCH)), "what it is now alone is compared");
        assert!(!then.still(&seen(997, at)) && !seen(999, at).still(&seen(999, at)));
        for other in [Seen { mode: 0o755, ..then.clone() }, Seen { len: 2, ..then.clone() }, Seen { modified: (900, 1), ..then.clone() }, Seen { changed: (998, 6), ..then.clone() }, Seen { id: [1, 3], ..then.clone() }, Seen { id: [2, 2], ..then.clone() }, Seen { target: Some(Vec::new()), ..then.clone() }] {
            assert!(!then.still(&other), "{other:?}");
        }
    }

    /// A folder swapped for a link since the last pack: nothing is read
    /// through it, it is packed whole as ever, and that is no base.
    #[test]
    fn a_folder_swapped_for_a_link_is_never_read_through_for_what_changed() {
        let dir = Scratch::new("delta-swap");
        let sync = Syncing::new(&dir);
        settle();
        let names = ["./a.txt", "./sub/f.txt", "./sub/g.txt"];
        sync.pack(&names, None, "p1");
        dir.swap();
        let after = sync.pack(&names, Some("p1"), "p2");
        assert_eq!(texts(&after.sent), [("a.txt", "a")]);
        assert_eq!((after.packed.left_out.count, after.said.as_deref()), (2, None));
        assert!(!sync.has("p2"));
        for bad in ["./../outside/f.txt", "./sub/../a.txt", "./moved", dir.0.join("outside/f.txt").to_str().unwrap()] {
            let after = sync.pack(&["./a.txt", bad], Some("p1"), "p3");
            assert_eq!((after.paths(), after.packed.left_out.count, after.said.as_deref()), (vec!["a.txt"], 1, None), "{bad}");
        }
        // Listed itself, the link is sent as the link it is, and what was in
        // the folder it took the place of is gone.
        let link = sync.pack(&["./a.txt", "./sub"], Some("p1"), "p5");
        assert_eq!((link.paths(), link.gone()), (vec!["m/info", "m/deletes", "f/sub"], vec!["sub/f.txt", "sub/g.txt"]));
        assert_eq!((link.sent[2].kind, link.sent[2].link.as_deref(), link.sent[2].text.len()), (tar::EntryType::Symlink, Some(&*dir.0.join("outside")), 0));
        // And one that is not there fails it, as a whole pack.
        let list = || Ok([Ok(b"./no.txt".to_vec())].into_iter());
        let err = pack_synced(at::open_path(&dir.work()).unwrap(), list, &sync.ask(Some("p1"), "p4"), Packing::Gzip, io::sink()).unwrap_err();
        assert!(err.kind() == io::ErrorKind::NotFound && err.to_string().starts_with("./no.txt"), "{err}");
    }

    /// What changes as a delta is written is said to have, and what was
    /// written is no pack: nothing is kept, nor said of it.
    #[test]
    fn a_file_changed_as_a_delta_is_written_is_said_and_nothing_is_kept() {
        for swapped in [false, true] {
            let dir = Scratch::new("delta-changing");
            let sync = Syncing::new(&dir);
            settle();
            let names = ["./big", "./sub/f.txt"];
            let big = dir.work().join("big");
            std::fs::write(&big, noise(2 << 20)).unwrap();
            assert_eq!(sync.pack(&names, None, "p1").said.as_deref(), Some("full p1\n"));
            std::fs::write(dir.work().join("sub/f.txt"), "changed").unwrap();
            let mut out = Meddling {
                out: Vec::new(),
                then: Some(|| {
                    if swapped {
                        dir.swap();
                    } else {
                        std::fs::OpenOptions::new().append(true).open(&big).unwrap().write_all(b"more").unwrap();
                    }
                }),
            };
            let ask = sync.ask(Some("p1"), "p2");
            let list = || Ok(names.iter().map(|name| Ok(name.as_bytes().to_vec())));
            let packed = pack_synced(at::open_path(&dir.work()).unwrap(), list, &ask, Packing::Gzip, &mut out).unwrap();
            assert_eq!(packed.changed, [if swapped { b"./sub/f.txt".to_vec() } else { b"./big".to_vec() }]);
            assert!(entries(&out.out).iter().all(|entry| entry.text != b"OUTSIDE"));
            assert!(!sync.has("p2") && !ask.result.exists());
        }
    }

    /// A base that is not there, is not whole, or is another folder's is no
    /// base: the folder is sent whole.
    #[test]
    fn a_base_that_cannot_be_trusted_is_none() {
        let dir = Scratch::new("no-base");
        let sync = Syncing::new(&dir);
        settle();
        let names = ["./a.txt", "./sub/f.txt"];
        sync.pack(&names, None, "p1");
        let at = sync.kept.join("pack-manifest-p1.bin");
        let good = std::fs::read(&at).unwrap();
        let mut flipped = good.clone();
        flipped[good.len() / 2] ^= 1;
        let elsewhere = Manifest { folder: b"/elsewhere".to_vec(), ..Manifest::from_bytes(&good).unwrap() }.to_bytes();
        for (n, bad) in [flipped, good[..good.len() - 1].to_vec(), Vec::new(), elsewhere].iter().enumerate() {
            std::fs::write(&at, bad).unwrap();
            let next = format!("n{n}");
            let whole = sync.pack(&names, Some("p1"), &next);
            assert_eq!((whole.said.clone(), whole.paths()), (Some(format!("full {next}\n")), vec!["a.txt", "sub/f.txt"]), "{n}");
        }
        assert_eq!(sync.pack(&names, Some("never"), "n9").said.as_deref(), Some("full n9\n"));
        std::fs::write(&at, &good).unwrap();
        assert_eq!(sync.pack(&names, Some("p1"), "n10").said.as_deref(), Some("unchanged p1\n"));
    }

    #[test]
    fn a_folder_mostly_changed_is_sent_whole() {
        let dir = Scratch::new("mostly");
        let sync = Syncing::new(&dir);
        settle();
        let names = ["./big", "./a.txt"];
        dir.sized("big", DELTA_BYTES + 1);
        sync.pack(&names, None, "p1");
        let whole = sync.pack(&names, Some("p1"), "p2");
        assert_eq!((whole.said.as_deref(), whole.paths()), (Some("full p2\n"), vec!["big", "a.txt"]));
        assert!(sync.has("p2"));

        let found = |send, gone, bytes, all_bytes, same| Changes { send: vec![Vec::new(); send], gone: vec![Vec::new(); gone], bytes, all_bytes, same }.worth_it();
        assert!(found(1, 0, DELTA_BYTES, DELTA_BYTES, 0) && !found(1, 0, DELTA_BYTES + 1, DELTA_BYTES + 1, 0));
        assert!(found(1, 0, DELTA_BYTES + 1, 2 * DELTA_BYTES + 2, 1) && !found(1, 0, DELTA_BYTES + 2, 2 * DELTA_BYTES + 2, 1));
        assert!(found(DELTA_NAMES, 0, 0, 0, 0) && !found(DELTA_NAMES, 1, 0, 0, 0) && found(DELTA_NAMES, 1, 0, 0, DELTA_NAMES + 1));
    }

    /// Manifests come back as they were written, and only the last few used
    /// are kept; a file of anybody else's is let be.
    #[test]
    fn manifests_are_whole_and_few() {
        let dir = Scratch::new("manifests");
        let sync = Syncing::new(&dir);
        let one = Seen::new(None, 0o644, 7, (5, 6), (7, 8), [9, 10], SystemTime::now());
        let seen = HashMap::from([(b"a".to_vec(), one.clone()), (b"\xff\n".to_vec(), Seen { target: Some(b"\xfe".to_vec()), settled: false, ..one.clone() }), (Vec::new(), Seen { target: Some(Vec::new()), ..one })]);
        let bytes = Manifest { folder: b"/w \xff".to_vec(), seen: seen.clone() }.to_bytes();
        let back = Manifest::from_bytes(&bytes).unwrap();
        assert_eq!((back.folder.as_slice(), back.seen), (&b"/w \xff"[..], seen));
        // Whole by its sum and still not one: never read past its end.
        for cut in 0..bytes.len() - 32 {
            let sum = sha2::Sha256::digest(&bytes[..cut]);
            assert!(Manifest::from_bytes(&[&bytes[..cut], &sum[..]].concat()).is_none(), "{cut}");
        }
        std::fs::write(sync.kept.join("sandbox-job_x.tgz"), "").unwrap();
        for n in 0..MANIFESTS_MOST + 3 {
            sync.ask(None, &format!("m{n}")).keep(HashMap::new()).unwrap();
            let at = File::open(sync.kept.join(format!("pack-manifest-m{n}.bin"))).unwrap();
            // The first is used again and again.
            at.set_modified(UNIX_EPOCH + Duration::from_secs(if n == 0 { 9_999 } else { n as u64 })).unwrap();
        }
        assert!(sync.has("m0") && !sync.has("m3") && sync.has("m4") && sync.has(&format!("m{}", MANIFESTS_MOST + 2)));
        assert_eq!(std::fs::read_dir(&sync.kept).unwrap().count(), MANIFESTS_MOST + 1);
    }

    #[test]
    fn a_pack_is_told_of_others_whole_or_not_at_all() {
        let vars = [(wire::PACK_MANIFEST_DIR_VAR, "/o"), (wire::PACK_FOLDER_REAL_VAR, "/w"), (wire::PACK_BASE_ID_VAR, "job_1-1"), (wire::PACK_NEXT_ID_VAR, "job_2-1"), (wire::PACK_RESULT_FILE_VAR, "/o/a.mode")];
        let asked = |but: &str, is: Option<&str>| Ask::asked(|name| if name == but { is.map(OsString::from) } else { vars.iter().find(|(var, _)| *var == name).map(|(_, is)| OsString::from(is)) });
        let whole = asked("", None).unwrap();
        assert_eq!((whole.base.as_deref(), whole.next.as_str(), whole.manifest("x")), (Some("job_1-1"), "job_2-1", PathBuf::from("/o/pack-manifest-x.bin")));
        for (name, _) in vars {
            assert_eq!(asked(name, None).is_some(), name == wire::PACK_BASE_ID_VAR, "{name}");
        }
        for bad in ["", "../x", "a/b", "a b", ".."] {
            assert!(asked(wire::PACK_NEXT_ID_VAR, Some(bad)).is_none() && asked(wire::PACK_BASE_ID_VAR, Some(bad)).unwrap().base.is_none(), "{bad}");
        }
        assert!(asked(wire::PACK_MANIFEST_DIR_VAR, Some("o")).is_none());
    }
}
