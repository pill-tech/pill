//! Attachments taken in: one way every source (channel media, composer
//! uploads, discussion posts) stores a file. The bytes are streamed to a
//! private temporary file under a byte cap, hashed as they go, sniffed for
//! what they really are, and moved, atomically and exclusively, to
//! `<uploads>/<sha[0:2]>/<sha>/<safe name>`. The same bytes under the same
//! name are kept once.
//!
//! Nothing here trusts the sender: not the declared type (kept beside the
//! sniffed one), not the name (reduced to one safe component), not the
//! uploads folder's contents (no link is followed under it).

use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pill_proto::{AttachmentClass, AttachmentId, AttachmentMeta, Derivative, RunsAt};
use sha2::{Digest, Sha256};

pub use crate::sniff::{class_of, heif_dims_in, image_dims, safe_name, sniff};
pub use media::{AT_ONCE as MEDIA_AT_ONCE, DECODERS as MEDIA_DECODERS, MEDIA_PREVIEW_MOST, MEDIA_TOTAL};

mod media;

/// The most pixels an image may have to be kept (100 megapixels).
pub const MAX_PIXELS: u64 = 100_000_000;
/// Bytes read at a time.
const CHUNK: usize = 64 << 10;
/// Bytes kept in memory for sniffing and dimensions.
const HEAD: usize = 1 << 20;
/// The folder under the uploads root where files are written before they
/// are moved into place.
const INCOMING: &str = ".incoming";
/// The longest side of a preview.
const PREVIEW_SIDE: u32 = 2000;
/// How long a converter may run.
const CONVERT_FOR: Duration = Duration::from_secs(30);
/// How long every converter tried for one preview may run together.
const CONVERT_TOTAL: Duration = Duration::from_secs(45);
/// The CPU time a converter may use, and on Linux the memory it may map.
const CONVERT_CPU_SECONDS: u64 = 30;
#[cfg(target_os = "linux")]
const CONVERT_MEMORY: u64 = 4 << 30;
/// The largest preview kept.
const PREVIEW_MAX_BYTES: u64 = 64 << 20;
/// How long ImageMagick gives itself (`-limit time`): past it, it ends as it
/// does for a picture it cannot read.
const MAGICK_SECONDS: u64 = 20;
/// The room there must still be where a converter wrote, for its refusal to
/// be the picture's and not a full disk's ([`has_room`]).
const ROOM_TO_WRITE: usize = 16 << 20;

#[derive(Debug, Clone)]
pub struct IngestOptions<'a> {
    /// The root of the place's uploads folder; made (mode 0700) if missing.
    pub uploads: &'a Path,
    /// The most bytes taken: reading stops and fails as soon as it is passed.
    pub max_bytes: u64,
    /// What the sender or provider said the type is; kept, never trusted.
    pub declared_mime: Option<&'a str>,
    /// The name it came with (untrusted).
    pub name: Option<&'a str>,
    pub id: AttachmentId,
    pub runs_at: Option<RunsAt>,
    /// An image past [`MAX_PIXELS`] is kept as a plain file (no size, so
    /// no preview and never given to a model as a picture) rather than
    /// refused: for the owner's own files, held to no limit of the hub's.
    pub allow_oversized_images: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestError {
    TooLarge { max: u64 },
    TooManyPixels { width: u32, height: u32 },
    Empty,
    Unsafe(String),
    Io(String),
}

impl std::fmt::Display for IngestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IngestError::TooLarge { max } => write!(f, "the file is larger than the limit of {}", bytes(*max)),
            IngestError::TooManyPixels { width, height } => {
                write!(f, "the image is {width}×{height}, more than the limit of {} megapixels", MAX_PIXELS / 1_000_000)
            }
            IngestError::Empty => write!(f, "the file is empty"),
            IngestError::Unsafe(why) => write!(f, "the file was not stored because it would not be safe: {why}"),
            IngestError::Io(why) => write!(f, "the file could not be stored: {why}"),
        }
    }
}

impl std::error::Error for IngestError {}

fn bytes(n: u64) -> String {
    match n {
        n if n >= 1 << 30 && n % (1 << 30) == 0 => format!("{} GiB", n >> 30),
        n if n >= 1 << 20 && n % (1 << 20) == 0 => format!("{} MiB", n >> 20),
        n if n >= 1 << 10 && n % (1 << 10) == 0 => format!("{} KiB", n >> 10),
        n => format!("{n} bytes"),
    }
}

fn io_err(what: &str, path: &Path, e: io::Error) -> IngestError {
    IngestError::Io(format!("{what} {}: {e}", path.display()))
}

/// A temporary file, removed when dropped unless it was kept.
struct Temp {
    path: PathBuf,
    armed: bool,
}

impl Drop for Temp {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

// ----------------------------------------------------------------- folders

/// Why a file was not put in its content's folder just now.
#[derive(Debug)]
enum Unplaced {
    /// The folder, or what was in it, went as it was being put there: the
    /// last other id of the same content was forgotten. Tried again.
    Gone(IngestError),
    Refused(IngestError),
}

impl Unplaced {
    fn why(self) -> IngestError {
        match self {
            Unplaced::Gone(why) | Unplaced::Refused(why) => why,
        }
    }

    fn of(what: &str, path: &Path, e: io::Error) -> Unplaced {
        let gone = e.kind() == io::ErrorKind::NotFound;
        let why = io_err(what, path, e);
        if gone {
            Unplaced::Gone(why)
        } else {
            Unplaced::Refused(why)
        }
    }
}

/// Makes `dir` (mode 0700) if it is missing and checks it is a real folder,
/// not a link to one.
fn real_dir(dir: &Path) -> Result<(), IngestError> {
    make_real_dir(dir).map_err(Unplaced::why)
}

/// [`real_dir`], telling a folder that went as it was looked at from one
/// refused.
fn make_real_dir(dir: &Path) -> Result<(), Unplaced> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(Unplaced::of("could not make the folder", dir, e)),
    }
    let meta = std::fs::symlink_metadata(dir).map_err(|e| Unplaced::of("could not look at", dir, e))?;
    // On Windows any reparse point (a junction, a mount point) is a link.
    if pill_platform::sealed_root::is_link(&meta) {
        return Err(Unplaced::Refused(IngestError::Unsafe(format!("{} is a link", dir.display()))));
    }
    if !meta.is_dir() {
        return Err(Unplaced::Refused(IngestError::Unsafe(format!("{} is not a folder", dir.display()))));
    }
    Ok(())
}

/// The uploads root, made (mode 0700) if missing, resolved to an absolute
/// path. The root itself may be reached through links (it is the caller's
/// own configuration); nothing under it may.
fn uploads_root(uploads: &Path) -> Result<PathBuf, IngestError> {
    if !uploads.exists() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(uploads).map_err(|e| io_err("could not make the uploads folder", uploads, e))?;
    }
    let root = std::fs::canonicalize(uploads).map_err(|e| io_err("could not find the uploads folder", uploads, e))?;
    if !root.is_dir() {
        return Err(IngestError::Unsafe(format!("{} is not a folder", root.display())));
    }
    Ok(root)
}

fn unique(prefix: &str) -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{prefix}-{}-{n}-{nanos}", std::process::id())
}

/// A new file, exclusively created (never through a link, on Windows any
/// reparse point), mode 0600 on Unix.
fn create_new(path: &Path) -> io::Result<File> {
    let mut open = OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        open.open(path)
    }
    #[cfg(not(unix))]
    {
        pill_platform::sealed_root::open_no_follow(&mut open, path, false)
    }
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}
/// Elsewhere as the platform does it: on Windows the folder's buffers
/// flushed where it may be opened to write.
#[cfg(not(unix))]
fn sync_dir(dir: &Path) {
    let _ = pill_platform::sealed_root::sync_dir(dir);
}

// ------------------------------------------------------------------ ingest

/// Stores what `reader` yields, under the uploads root in `opts`, and says
/// what it is.
pub fn ingest(reader: &mut dyn Read, opts: &IngestOptions) -> Result<AttachmentMeta, IngestError> {
    let root = uploads_root(opts.uploads)?;
    let incoming = root.join(INCOMING);
    real_dir(&incoming)?;

    let temp_path = incoming.join(format!("{}.part", unique(opts.id.as_str())));
    let mut file = create_new(&temp_path).map_err(|e| io_err("could not make", &temp_path, e))?;
    let temp = Temp { path: temp_path, armed: true };

    // Stream it: hash, count and keep the head as it goes.
    let mut hasher = Sha256::new();
    let mut head: Vec<u8> = Vec::with_capacity(64 << 10);
    let mut buf = vec![0u8; CHUNK];
    let mut size: u64 = 0;
    loop {
        // Never ask for more than one byte past the cap.
        let room = opts.max_bytes.saturating_sub(size).saturating_add(1);
        let want = (CHUNK as u64).min(room) as usize;
        let n = match reader.read(&mut buf[..want]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(IngestError::Io(format!("could not read the file: {e}"))),
        };
        size += n as u64;
        if size > opts.max_bytes {
            return Err(IngestError::TooLarge { max: opts.max_bytes });
        }
        let chunk = &buf[..n];
        hasher.update(chunk);
        if head.len() < HEAD {
            let take = (HEAD - head.len()).min(n);
            head.extend_from_slice(&chunk[..take]);
        }
        file.write_all(chunk).map_err(|e| io_err("could not write", &temp.path, e))?;
    }
    if size == 0 {
        return Err(IngestError::Empty);
    }

    let (mime, class, dims, pdf) = what_it_is(&head, &temp.path, opts)?;
    drop(head);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|e| io_err("could not protect", &temp.path, e))?;
    }
    file.sync_all().map_err(|e| io_err("could not save", &temp.path, e))?;
    drop(file);

    let sha = hex(&hasher.finalize());
    let name = safe_name(opts.name, mime);
    let path = place(&root, &sha, &name, &temp, size)?;
    Ok(meta_of(opts, sha, size, mime, name, class, dims, path, pdf))
}

/// A file's type, its class, a picture's size, and what a PDF says of
/// itself ([`pdf_facts_of`]).
type WhatItIs = (&'static str, AttachmentClass, Option<(u32, u32)>, Option<crate::pdf_facts::PdfFacts>);

/// The largest PDF whose pages and encryption are read at ingest: past it
/// none is ever sent to a model natively anyway, so it is left unread
/// (its pages unknown, and so never sent natively).
const PDF_FACTS_MOST: u64 = 64 << 20;

/// What the PDF at `path` says of itself (whole, encrypted, its pages),
/// read whole within [`PDF_FACTS_MOST`]; None past it or unreadable.
fn pdf_facts_of(path: &Path) -> Option<crate::pdf_facts::PdfFacts> {
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > PDF_FACTS_MOST {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(PDF_FACTS_MOST + 1).read_to_end(&mut bytes).ok()?;
    Some(crate::pdf_facts::inspect(&bytes))
}

/// What a file is, from its first bytes (and the whole file at `path`, for
/// a HEIC/HEIF/AVIF whose size lies past them): its type, its class, and a
/// picture's size. An image past [`MAX_PIXELS`] is refused, or kept as a
/// plain file with no size where `opts` allow it.
fn what_it_is(head: &[u8], path: &Path, opts: &IngestOptions) -> Result<WhatItIs, IngestError> {
    let mime = sniff(head, opts.name);
    let mut class = class_of(mime);
    let mut dims = if class == AttachmentClass::Image { image_dims(head, mime) } else { None };
    // A HEIC/HEIF/AVIF whose `meta` lies past its first bytes: read from
    // the whole file, so its size is known and held to the most pixels.
    if dims.is_none() && is_heif(mime) {
        dims = File::open(path).ok().and_then(|mut written| heif_dims_in(&mut written));
    }
    if let Some((width, height)) = dims {
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            if !opts.allow_oversized_images {
                return Err(IngestError::TooManyPixels { width, height });
            }
            class = AttachmentClass::Binary;
            dims = None;
        }
    }
    // A PDF's pages and encryption, read once here, so the hub routes it
    // by them (`pill_proto::route_attachment_within`) without reading it again.
    let pdf = (class == AttachmentClass::Pdf).then(|| pdf_facts_of(path)).flatten();
    Ok((mime, class, dims, pdf))
}

#[allow(clippy::too_many_arguments)]
fn meta_of(opts: &IngestOptions, sha: String, size: u64, mime: &str, name: String, class: AttachmentClass, dims: Option<(u32, u32)>, path: PathBuf, pdf: Option<crate::pdf_facts::PdfFacts>) -> AttachmentMeta {
    AttachmentMeta {
        // A PDF cut short says no pages: never sent natively.
        pages: pdf.filter(|facts| facts.whole).and_then(|facts| facts.pages),
        encrypted: pdf.is_some_and(|facts| facts.encrypted),
        id: opts.id.clone(),
        sha256: sha,
        size,
        mime: mime.to_owned(),
        declared_mime: opts.declared_mime.map(str::to_owned),
        name,
        class,
        dims,
        runs_at: opts.runs_at.clone(),
        path: path.to_string_lossy().into_owned(),
        derivatives: vec![],
    }
}

/// Stores a file the hub put together under the uploads root itself (a
/// member's file sent in pieces, `<uploads>/.staging/<id>.part`) where it
/// lies: read once to hash and sniff it, then moved into place, never
/// copied (kept once where the same bytes already are, and let go). The
/// file is never left where it was, whatever comes of it. A link is not
/// followed, anything but a plain file is refused, and one outside the
/// uploads root is refused: it must be on the same file system to move.
pub fn ingest_staged_file(path: &Path, opts: &IngestOptions) -> Result<AttachmentMeta, IngestError> {
    let root = uploads_root(opts.uploads)?;
    let within = path.parent().and_then(|dir| std::fs::canonicalize(dir).ok()).is_some_and(|dir| dir.starts_with(&root));
    if !within {
        // Never let go of a file outside it: refused as it is.
        return Err(IngestError::Unsafe(format!("{} is not under the uploads folder", path.display())));
    }
    let temp = Temp { path: path.to_path_buf(), armed: true };
    let mut file = open_staged(path)?;
    let meta = file.metadata().map_err(|e| io_err("could not look at", path, e))?;
    if !meta.file_type().is_file() {
        return Err(IngestError::Unsafe(format!("{} is not a plain file", path.display())));
    }
    if meta.len() > opts.max_bytes {
        return Err(IngestError::TooLarge { max: opts.max_bytes });
    }
    let mut hasher = Sha256::new();
    let mut head: Vec<u8> = Vec::with_capacity(64 << 10);
    let mut buf = vec![0u8; CHUNK];
    let mut size: u64 = 0;
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(IngestError::Io(format!("could not read the file: {e}"))),
        };
        size += n as u64;
        if size > opts.max_bytes {
            return Err(IngestError::TooLarge { max: opts.max_bytes });
        }
        hasher.update(&buf[..n]);
        if head.len() < HEAD {
            let take = (HEAD - head.len()).min(n);
            head.extend_from_slice(&buf[..take]);
        }
    }
    if size == 0 {
        return Err(IngestError::Empty);
    }
    let (mime, class, dims, pdf) = what_it_is(&head, path, opts)?;
    drop(head);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|e| io_err("could not protect", path, e))?;
    }
    file.sync_all().map_err(|e| io_err("could not save", path, e))?;
    drop(file);
    let sha = hex(&hasher.finalize());
    let name = safe_name(opts.name, mime);
    // Linked into place (or found there already); `temp` lets go of the
    // staged name as it drops.
    let placed = place(&root, &sha, &name, &temp, size)?;
    Ok(meta_of(opts, sha, size, mime, name, class, dims, placed, pdf))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[usize::from(b >> 4)] as char);
        s.push(DIGITS[usize::from(b & 0xF)] as char);
    }
    s
}

/// What sits at `path` already: nothing, the same file (kept once), or
/// something that must not be touched.
fn existing(path: &Path, size: u64) -> Result<bool, IngestError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() && meta.len() == size => Ok(true),
        Ok(meta) if meta.file_type().is_file() => {
            Err(IngestError::Unsafe(format!("a different file of {} bytes already sits at {}", meta.len(), path.display())))
        }
        Ok(_) => Err(IngestError::Unsafe(format!("{} is not a plain file", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(io_err("could not look at", path, e)),
    }
}

/// How many times a file is put in its content's folder, should that folder
/// be let go of each time just before the file is in it.
const PLACE_TRIES: usize = 16;

/// Another name for a file: [`std::fs::hard_link`], but in tests.
type Link<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<()>;

/// Moves the temporary file to `<root>/<sha[0:2]>/<sha>/<name>`, never over
/// anything, and answers the final path. The file is there whole or not at
/// all: others look for it as it is put there.
fn place(root: &Path, sha: &str, name: &str, temp: &Temp, size: u64) -> Result<PathBuf, IngestError> {
    place_with(root, sha, name, temp, size, &|from, to| std::fs::hard_link(from, to))
}

fn place_with(root: &Path, sha: &str, name: &str, temp: &Temp, size: u64, link: Link<'_>) -> Result<PathBuf, IngestError> {
    let above = root.join(&sha[..2]);
    let dir = above.join(sha);
    let target = dir.join(name);
    let mut tries = PLACE_TRIES;
    loop {
        tries -= 1;
        let placed = make_real_dir(&above).and_then(|()| make_real_dir(&dir)).and_then(|()| place_in(&dir, &target, &temp.path, size, link));
        match placed {
            Ok(()) => return Ok(target),
            Err(Unplaced::Gone(_)) if tries > 0 => std::thread::yield_now(),
            Err(why) => return Err(why.why()),
        }
    }
}

/// Puts the file at `from` at `target` in `dir`, unless the same file is
/// there already.
fn place_in(dir: &Path, target: &Path, from: &Path, size: u64, link: Link<'_>) -> Result<(), Unplaced> {
    if existing(target, size).map_err(Unplaced::Refused)? {
        return Ok(());
    }
    match link(from, target) {
        Ok(()) => {}
        // Someone stored the same bytes under the same name just now.
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return found(target, size, e),
        // Never copied for this: the folder, not hard links, is missing.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Unplaced::of("could not store", target, e)),
        // A file system without hard links, or another one than `from`'s.
        Err(_) => copy_new(from, target, size, link)?,
    }
    sync_dir(dir);
    Ok(())
}

/// What was at `target` as a file was put there (`e`): the same file, or
/// one let go of since.
fn found(target: &Path, size: u64, e: io::Error) -> Result<(), Unplaced> {
    match existing(target, size) {
        Ok(true) => Ok(()),
        Ok(false) => Err(Unplaced::Gone(io_err("could not store", target, e))),
        Err(why) => Err(Unplaced::Refused(why)),
    }
}

/// A new name for a copy being written beside where it goes.
fn copy_name() -> String {
    format!(".{}.part", unique("copy"))
}

/// Whether a file by this `name` in an uploads folder is a copy still being
/// written there, or one a crash left, not a file kept: no kept name starts
/// with a dot ([`safe_name`]).
pub fn is_copy_part(name: &str) -> bool {
    name.starts_with(".copy-") && name.ends_with(".part")
}

/// Copies the file at `from` to `to`, never over anything: written and
/// synced under a name of its own beside it first, so nobody finds `to`
/// empty or cut short.
fn copy_new(from: &Path, to: &Path, size: u64, link: Link<'_>) -> Result<(), Unplaced> {
    let part = to.with_file_name(copy_name());
    let mut out = create_new(&part).map_err(|e| Unplaced::of("could not store", to, e))?;
    let mut temp = Temp { path: part, armed: true };
    let copied = (|| -> io::Result<u64> {
        let mut src = File::open(from)?;
        let copied = io::copy(&mut src, &mut out)?;
        out.sync_all()?;
        Ok(copied)
    })();
    // Closed before it is moved, or let go of: Windows does neither to an
    // open file.
    drop(out);
    let copied = copied.map_err(|e| Unplaced::of("could not store", to, e))?;
    if copied != size {
        return Err(Unplaced::Refused(IngestError::Io(format!("could not store {}: {copied} of its {size} bytes were copied", to.display()))));
    }
    match link(&temp.path, to) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => found(to, size, e),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Unplaced::of("could not store", to, e)),
        Err(_) => match rename_new(&temp.path, to) {
            Ok(()) => {
                temp.armed = false;
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => found(to, size, e),
            Err(e) => Err(Unplaced::of("could not store", to, e)),
        },
    }
}

/// Renames `from` to `to`, in the same folder, only while nothing is there
/// (else [`io::ErrorKind::AlreadyExists`]): at once where the system and the
/// drive can, else a look and then a rename. What is renamed over between
/// the two can only be another store of the same bytes: the folder is their
/// content's own.
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    if let (Some(dir), Some(from), Some(to)) = (to.parent(), from.file_name(), to.file_name()) {
        use pill_platform::sealed_root::at;
        let dir = at::open_root(dir)?;
        match at::rename_new_between(&dir, from, &dir, to) {
            Some(Err(e)) if matches!(e.raw_os_error(), Some(code) if code == libc::ENOSYS || code == libc::ENOTSUP || code == libc::EOPNOTSUPP || code == libc::EINVAL) => {}
            Some(done) => return done,
            None => {}
        }
    }
    match std::fs::symlink_metadata(to) {
        Ok(_) => Err(io::Error::from(io::ErrorKind::AlreadyExists)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => std::fs::rename(from, to),
        Err(e) => Err(e),
    }
}

/// Stores the file at `path`. A link is not followed and anything but a
/// plain file (a folder, a device, a pipe) is refused.
pub fn ingest_file(path: &Path, opts: &IngestOptions) -> Result<AttachmentMeta, IngestError> {
    let mut file = open_source(path)?;
    let meta = file.metadata().map_err(|e| io_err("could not look at", path, e))?;
    if !meta.file_type().is_file() {
        return Err(IngestError::Unsafe(format!("{} is not a plain file", path.display())));
    }
    if meta.len() > opts.max_bytes {
        return Err(IngestError::TooLarge { max: opts.max_bytes });
    }
    ingest(&mut file, opts)
}

#[cfg(unix)]
fn open_source(path: &Path) -> Result<File, IngestError> {
    use std::os::unix::fs::OpenOptionsExt;
    // O_NONBLOCK: opening a pipe must not wait for a writer; it is refused
    // once opened. It changes nothing for reading a plain file.
    let opened = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path);
    opened.map_err(|e| {
        let link = e.raw_os_error() == Some(libc::ELOOP)
            || std::fs::symlink_metadata(path).map(|m| m.file_type().is_symlink()).unwrap_or(false);
        if link {
            IngestError::Unsafe(format!("{} is a link", path.display()))
        } else {
            io_err("could not open", path, e)
        }
    })
}

/// The staged file [`ingest_staged_file`] reads, syncs and moves: on Unix
/// as any source is opened; on Windows to write as well, since a flush
/// (`FlushFileBuffers`) needs a handle that may write, and the staged file
/// is the hub's own, under the uploads root.
#[cfg(unix)]
fn open_staged(path: &Path) -> Result<File, IngestError> {
    open_source(path)
}

#[cfg(not(unix))]
fn open_staged(path: &Path) -> Result<File, IngestError> {
    open_source_with(path, true)
}

#[cfg(not(unix))]
fn open_source(path: &Path) -> Result<File, IngestError> {
    open_source_with(path, false)
}

/// Elsewhere: opened never through a link (on Windows any reparse point
/// that shows as one: a symbolic link, a junction, a mount point; a Cloud
/// Files placeholder shows as a plain file), what opened looked at again
/// once open, so none swapped in since a look is followed.
#[cfg(not(unix))]
fn open_source_with(path: &Path, write: bool) -> Result<File, IngestError> {
    let mut open = OpenOptions::new();
    open.read(true).write(write);
    pill_platform::sealed_root::open_no_follow(&mut open, path, false).map_err(|e| {
        let link = pill_platform::sealed_root::is_link_or_not_dir(&e) || std::fs::symlink_metadata(path).is_ok_and(|m| pill_platform::sealed_root::is_link(&m));
        if link {
            IngestError::Unsafe(format!("{} is a link", path.display()))
        } else {
            io_err("could not open", path, e)
        }
    })
}

// ----------------------------------------------------------------- preview

/// A JPEG preview, longest side at most 2000, of a HEIC/HEIF/AVIF image or
/// of any image larger than that, stored the same content-addressed way.
/// `None` when it needs none, no converter is installed, or converting
/// fails. A HEIC/HEIF/AVIF whose size could not be read from its bytes is
/// converted all the same, scaled down to at most 2000 on its longest side.
/// Never of a recording or a clip ([`make_media_preview`]).
pub fn make_preview(meta: &AttachmentMeta, uploads: &Path) -> Option<Derivative> {
    make_preview_using(meta, uploads, &|_| None)
}

/// [`make_preview`], each converter this machine has (on PATH, where
/// Homebrew and the system put them) followed by the one of that name
/// `also` finds, the FFmpeg a hub installed itself: tried too where this
/// machine's makes no preview (one before 7.1 reads a HEIC made of tiles as
/// its first tile).
pub fn make_preview_using(meta: &AttachmentMeta, uploads: &Path, also: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Derivative> {
    make_preview_using_cancel(meta, uploads, also, &Cancel::default())
}

/// [`make_preview_using`], ended early by `cancel`: the converter that runs
/// is killed at once, none is tried after it, and nothing is kept.
pub fn make_preview_using_cancel(meta: &AttachmentMeta, uploads: &Path, also: &dyn Fn(&str) -> Option<PathBuf>, cancel: &Cancel) -> Option<Derivative> {
    make_preview_outcome_using_cancel(meta, uploads, also, cancel).made()
}

/// [`make_preview_using_cancel`], and where none was made, what is known of
/// the picture by it ([`ImagePreview`]).
pub fn make_preview_outcome_using_cancel(meta: &AttachmentMeta, uploads: &Path, also: &dyn Fn(&str) -> Option<PathBuf>, cancel: &Cancel) -> ImagePreview {
    make_preview_of(meta, uploads, &|name| each_once([installed(name), also(name)]), cancel)
}

/// What asking for a picture's preview came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImagePreview {
    /// Made, and stored as its `preview`.
    Made(Derivative),
    /// Every converter there was ran to its own end and none made a preview
    /// that can be used, or it wants none: tried again with the same
    /// converters, it would come to the same.
    NotMade,
    /// One ran out of time, could not be started or was killed, or what it
    /// wrote could not be kept (a full disk, say): another try may make one,
    /// whatever the others came to.
    Transient,
    /// No converter here that could be asked: nothing was tried, so nothing
    /// is known of it (one installed later may make one).
    NoConverter,
    /// Whoever asked wanted it no longer ([`Cancel`]) before one was made:
    /// nothing is known of it either.
    Cancelled,
}

impl ImagePreview {
    /// The preview, where one was made.
    pub fn made(self) -> Option<Derivative> {
        match self {
            ImagePreview::Made(made) => Some(made),
            _ => None,
        }
    }
}

/// Why the converters made no preview: as [`ImagePreview`] says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unmade {
    Refused,
    Transient,
    NoConverter,
}

/// The programs found, in order, each path once.
fn each_once(found: [Option<PathBuf>; 2]) -> Vec<PathBuf> {
    let mut programs: Vec<PathBuf> = found.into_iter().flatten().collect();
    programs.dedup();
    programs
}

/// Whether a recording or a clip wants a smaller copy
/// ([`make_media_preview`]): one larger than [`MEDIA_PREVIEW_MOST`], or of
/// a type not every model that hears or watches takes. Reads only its
/// metadata on disk.
pub fn wants_media_preview(meta: &AttachmentMeta) -> bool {
    media::wanted(meta).is_some()
}

/// What asking for a smaller copy of a recording or a clip came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaPreview {
    /// Made, and stored as its `preview`.
    Made(Derivative),
    /// FFmpeg and FFprobe were there and none came of them (too long, a
    /// codec off the list, out of time, cut short), or it wants none.
    NotMade,
    /// No FFmpeg or no FFprobe here that runs (none found, or one that
    /// cannot start, its libraries gone in an upgrade): nothing was tried,
    /// so nothing is known of it (one installed or mended later, or another
    /// machine's, may make one).
    NoConverter,
    /// Whoever asked wanted it no longer ([`Cancel`]) before one was made:
    /// nothing is known of it either.
    Cancelled,
}

/// Says that a conversion is wanted no longer: what runs for it is killed at
/// once, and nothing of it is kept. Every clone is one and the same.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// Asks what it was given to to end, for good.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Cancels as what is given back is dropped: a conversion is never left
    /// running for one that stopped waiting for it.
    pub fn on_drop(&self) -> CancelOnDrop {
        CancelOnDrop(self.clone())
    }
}

/// [`Cancel::on_drop`].
#[derive(Debug)]
pub struct CancelOnDrop(Cancel);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl MediaPreview {
    /// The copy, where one was made.
    pub fn made(self) -> Option<Derivative> {
        match self {
            MediaPreview::Made(made) => Some(made),
            _ => None,
        }
    }
}

/// A smaller copy of a recording or a clip that wants one
/// ([`wants_media_preview`]), made by FFmpeg (an MP3, else a WAV; an MP4,
/// or an MP3 of a clip with no picture), within [`MEDIA_PREVIEW_MOST`]
/// and the whole of it, stored as its `preview` ([`MediaPreview`]). Slow
/// (up to [`MEDIA_TOTAL`] in all, asking FFmpeg whether it runs included):
/// never on a path anything waits on.
pub fn make_media_preview(meta: &AttachmentMeta, uploads: &Path) -> MediaPreview {
    make_media_preview_using(meta, uploads, &|_| None, &Cancel::default())
}

/// [`make_media_preview`], an FFmpeg or FFprobe this machine does not have
/// where they are looked for found by `also`: the ones a hub installed,
/// which are used too where this machine's do not run. Ended early by
/// `cancel`.
pub fn make_media_preview_using(meta: &AttachmentMeta, uploads: &Path, also: &dyn Fn(&str) -> Option<PathBuf>, cancel: &Cancel) -> MediaPreview {
    let own = |name: &str| installed(name).or_else(|| also(name));
    make_media_preview_of(meta, uploads, &[&own, also], MEDIA_TOTAL, cancel)
}

/// [`make_media_preview_using`], FFmpeg and FFprobe found by `find` alone.
pub fn make_media_preview_with(meta: &AttachmentMeta, uploads: &Path, find: &dyn Fn(&str) -> Option<PathBuf>, cancel: &Cancel) -> MediaPreview {
    make_media_preview_of(meta, uploads, &[find], MEDIA_TOTAL, cancel)
}

/// Where a program is, by its name, if it is anywhere this looks.
type Find<'a> = &'a dyn Fn(&str) -> Option<PathBuf>;

/// Every place a program of a name is, the first to try first.
type FindEach<'a> = &'a dyn Fn(&str) -> Vec<PathBuf>;

/// [`make_media_preview_with`], by the first pair of an FFmpeg and an
/// FFprobe that both run ([`media::answers`]) of those `finds` find, in
/// order; all of it, finding one included, within `total`.
fn make_media_preview_of(meta: &AttachmentMeta, uploads: &Path, finds: &[Find<'_>], total: Duration, cancel: &Cancel) -> MediaPreview {
    if !wants_media_preview(meta) {
        return MediaPreview::NotMade;
    }
    if cancel.cancelled() {
        return MediaPreview::Cancelled;
    }
    let by = Instant::now() + total;
    // Each program asked once, however many pairs it is in.
    let mut asked: Vec<(PathBuf, bool)> = Vec::new();
    let mut runs = |program: &Path| match asked.iter().find(|(known, _)| known == program) {
        Some((_, runs)) => *runs,
        None => {
            let runs = media::answers(program, by, cancel);
            asked.push((program.to_owned(), runs));
            runs
        }
    };
    let pair = finds.iter().filter_map(|find| Some((find("ffmpeg")?, find("ffprobe")?))).find(|(ffmpeg, ffprobe)| runs(ffmpeg) && runs(ffprobe));
    let made = pair.as_ref().and_then(|(ffmpeg, ffprobe)| {
        let find = |name: &str| match name {
            "ffmpeg" => Some(ffmpeg.clone()),
            "ffprobe" => Some(ffprobe.clone()),
            _ => None,
        };
        media::make(meta, uploads, &find, by.saturating_duration_since(Instant::now()), cancel)
    });
    match made {
        Some(made) => MediaPreview::Made(made),
        // Asked first: one cut short says nothing of the file or of FFmpeg.
        None if cancel.cancelled() => MediaPreview::Cancelled,
        None if pair.is_some() => MediaPreview::NotMade,
        None => MediaPreview::NoConverter,
    }
}

/// [`make_preview`], each converter the one `find` finds alone.
#[cfg(test)]
fn make_preview_with(meta: &AttachmentMeta, uploads: &Path, find: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Derivative> {
    make_preview_of(meta, uploads, &|name| find(name).into_iter().collect(), &Cancel::default()).made()
}

/// [`make_preview`], the converters of each name those `find` finds, in
/// order; ended early by `cancel`.
fn make_preview_of(meta: &AttachmentMeta, uploads: &Path, find: FindEach<'_>, cancel: &Cancel) -> ImagePreview {
    if cancel.cancelled() {
        return ImagePreview::Cancelled;
    }
    let Some((longest, dims)) = preview_wanted(meta) else { return ImagePreview::NotMade };
    let folders = || {
        let root = uploads_root(uploads).ok()?;
        let incoming = root.join(INCOMING);
        real_dir(&incoming).ok()?;
        Some((private_dir(&incoming)?, root))
    };
    let Some((work, root)) = folders() else { return ImagePreview::Transient };
    let out = work.join("preview.jpg");
    let made = convert_with(Path::new(&meta.path), &meta.mime, &out, longest, dims, find, cancel);
    let result = match made {
        // Asked first: one cut short says nothing of the picture.
        _ if cancel.cancelled() => ImagePreview::Cancelled,
        Ok(()) => match store_preview(&out, meta, &root) {
            Ok(made) => ImagePreview::Made(made),
            // Too large to keep, as it would be each time.
            Err(IngestError::TooLarge { .. }) => ImagePreview::NotMade,
            Err(_) => ImagePreview::Transient,
        },
        Err(Unmade::Refused) => ImagePreview::NotMade,
        Err(Unmade::Transient) => ImagePreview::Transient,
        Err(Unmade::NoConverter) => ImagePreview::NoConverter,
    };
    // (What is in it may be a guest's: however deep, and by no link.)
    let _ = pill_platform::sealed_root::at::remove_tree(&work);
    result
}

/// A JPEG preview of an attachment's file, as [`make_preview`] makes one,
/// written as `<stem>-preview.jpg` straight inside `dir` (a real folder,
/// made 0700 if missing) instead of into an uploads folder: for a machine
/// that holds a copy of a file whose own preview could not be made where
/// it was kept. Its path and size; `None` as for [`make_preview`].
pub fn preview_into(meta: &AttachmentMeta, dir: &Path) -> Option<(PathBuf, u64)> {
    preview_into_within(meta, dir, MEDIA_TOTAL, &Cancel::default())
}

/// [`preview_into`], ended early by `cancel`; of a recording or a clip a
/// smaller copy as [`make_media_preview`] makes one, within `within` (at
/// most [`MEDIA_TOTAL`]).
pub fn preview_into_within(meta: &AttachmentMeta, dir: &Path, within: Duration, cancel: &Cancel) -> Option<(PathBuf, u64)> {
    match media::kind_of(meta) {
        Some(_) => media::into(meta, dir, &installed, within.min(MEDIA_TOTAL), cancel),
        None => preview_into_with(meta, dir, &installed, cancel),
    }
}

fn preview_into_with(meta: &AttachmentMeta, dir: &Path, find: &dyn Fn(&str) -> Option<PathBuf>, cancel: &Cancel) -> Option<(PathBuf, u64)> {
    if cancel.cancelled() {
        return None;
    }
    let (longest, dims) = preview_wanted(meta)?;
    real_dir(dir).ok()?;
    let work = private_dir(dir)?;
    let out = work.join("preview.jpg");
    let made = convert_with(Path::new(&meta.path), &meta.mime, &out, longest, dims, &|name| find(name).into_iter().collect(), cancel).ok().and_then(|()| checked_jpeg(&out));
    let stem = meta.name.rsplit_once('.').map_or(meta.name.as_str(), |(stem, _)| stem);
    let named = crate::sniff::safe_name(Some(&format!("{stem}-preview.jpg")), "image/jpeg");
    // Never the original's own name (one cut to its most, ending `.jpg`).
    let original = Path::new(&meta.path).file_name().and_then(|name| name.to_str()).unwrap_or_default().to_owned();
    let named = if named == original { crate::sniff::safe_name(Some(&format!("preview-{named}")), "image/jpeg") } else { named };
    let kept = dir.join(&named);
    // Never put in place once whoever asked has stopped waiting.
    let result = made.filter(|_| named != original && !cancel.cancelled()).and_then(|_| {
        let size = std::fs::metadata(&out).ok()?.len();
        (size <= PREVIEW_MAX_BYTES).then_some(())?;
        // A link or folder planted where it goes is never written through.
        if std::fs::symlink_metadata(&kept).is_ok_and(|found| !found.file_type().is_file()) {
            return None;
        }
        std::fs::rename(&out, &kept).ok()?;
        Some((kept.clone(), size))
    });
    // (What is in it may be a guest's: however deep, and by no link.)
    let _ = pill_platform::sealed_root::at::remove_tree(&work);
    result
}

/// Whether an attachment wants a preview, and the longest side its
/// converter is told it has: an image of known size within
/// [`MAX_PIXELS`] larger than a preview, or any HEIC/HEIF/AVIF (one whose
/// size its bytes do not say is taken as larger than a preview, so it is
/// always scaled down). Never a file that is not a plain file. With it, its
/// size in pixels where known.
fn preview_wanted(meta: &AttachmentMeta) -> Option<(u32, Option<(u32, u32)>)> {
    if meta.class != AttachmentClass::Image {
        return None;
    }
    let heif = is_heif(&meta.mime);
    let src_meta = std::fs::symlink_metadata(&meta.path).ok()?;
    if !src_meta.file_type().is_file() {
        return None;
    }
    // Its size read from the whole file when its metadata does not say.
    let dims = meta.dims.or_else(|| if heif { File::open(&meta.path).ok().and_then(|mut file| heif_dims_in(&mut file)) } else { None });
    let longest = match dims {
        Some((w, h)) => {
            if u64::from(w) * u64::from(h) > MAX_PIXELS || w == 0 || h == 0 {
                return None;
            }
            w.max(h)
        }
        None if heif => PREVIEW_SIDE + 1,
        None => return None,
    };
    if !heif && longest <= PREVIEW_SIDE {
        return None;
    }
    Some((longest, dims))
}

fn is_heif(mime: &str) -> bool {
    matches!(mime, "image/heic" | "image/heif" | "image/avif")
}

/// An image file's size in pixels, from its first bytes, or for a
/// HEIC/HEIF/AVIF from the whole file ([`heif_dims_in`]) where they do not
/// say it.
pub fn image_dims_of_file(path: &Path, mime: &str) -> Option<(u32, u32)> {
    let mut head = Vec::new();
    File::open(path).ok()?.take(HEAD as u64).read_to_end(&mut head).ok()?;
    image_dims(&head, mime).or_else(|| if is_heif(mime) { File::open(path).ok().and_then(|mut file| heif_dims_in(&mut file)) } else { None })
}

/// A folder only this call made, inside `parent`, so nothing can be planted
/// where a converter writes.
fn private_dir(parent: &Path) -> Option<PathBuf> {
    let work = parent.join(format!(".{}", unique("preview")));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&work).ok()?;
    Some(work)
}

/// A converter's output, checked: a JPEG whose longest side is at most a
/// preview's. Its size in pixels.
fn checked_jpeg(out: &Path) -> Option<(u32, u32)> {
    jpeg_dims(out).filter(|(w, h)| *w.max(h) <= PREVIEW_SIDE)
}

/// The size in pixels of a file whose bytes say it is a JPEG, however large.
fn jpeg_dims(path: &Path) -> Option<(u32, u32)> {
    let mut head = Vec::new();
    File::open(path).ok()?.take(HEAD as u64).read_to_end(&mut head).ok()?;
    if sniff(&head, None) != "image/jpeg" {
        return None;
    }
    image_dims(&head, "image/jpeg")
}

fn store_preview(out: &Path, meta: &AttachmentMeta, root: &Path) -> Result<Derivative, IngestError> {
    // Check what the converter made before keeping it.
    checked_jpeg(out).ok_or_else(|| IngestError::Io("what was made is not there to keep".into()))?;
    let stem = meta.name.rsplit_once('.').map_or(meta.name.as_str(), |(stem, _)| stem);
    let name = format!("{stem}-preview.jpg");
    let opts = IngestOptions {
        uploads: root,
        max_bytes: PREVIEW_MAX_BYTES,
        declared_mime: Some("image/jpeg"),
        name: Some(&name),
        id: meta.id.clone(),
        runs_at: meta.runs_at.clone(),
        allow_oversized_images: false,
    };
    let stored = ingest_file(out, &opts)?;
    Ok(Derivative { purpose: "preview".into(), mime: "image/jpeg".into(), sha256: stored.sha256, path: stored.path, size: stored.size })
}

/// Where a program is installed: on PATH, or where Homebrew and the system
/// put it.
fn program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).filter(|d| d.is_absolute()).collect();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// The converters this machine has, by name: macOS's own `sips` only where
/// the system keeps it; ImageMagick 6's `convert` never on Windows, where
/// that name is the system's disk tool; any other on PATH ([`program`]).
fn installed(name: &str) -> Option<PathBuf> {
    match name {
        "sips" => Some(PathBuf::from("/usr/bin/sips")).filter(|sips| sips.is_file()),
        "convert" if cfg!(windows) => None,
        other => program(other),
    }
}

/// The ImageMagick coder for a sniffed type, so a file is read as what it
/// was sniffed as and nothing else.
fn coder(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "image/png" => "png",
        "image/jpeg" => "jpeg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        "image/heic" | "image/heif" => "heic",
        "image/avif" => "avif",
        _ => return None,
    })
}

/// ImageMagick (7's `magick` or 6's `convert`, the same arguments) reading
/// `source` as `coder` only, its first frame, turned upright and scaled down
/// to a preview, written as a JPEG.
fn imagemagick(program: &Path, coder: &str, source: &Path, out: &Path) -> Command {
    let mut c = Command::new(program);
    let mut input = std::ffi::OsString::from(format!("{coder}:"));
    input.push(source.as_os_str());
    input.push("[0]");
    let mut output = std::ffi::OsString::from("jpeg:");
    output.push(out.as_os_str());
    // Held to its own limits before it reads anything, on two threads.
    c.env("MAGICK_THREAD_LIMIT", "2");
    c.args(["-limit", "memory", "512MiB", "-limit", "map", "512MiB", "-limit", "area", "128MP", "-limit", "disk", "512MiB", "-limit", "time", &MAGICK_SECONDS.to_string()]);
    c.arg(input).args(["-auto-orient", "-resize", &format!("{PREVIEW_SIDE}x{PREVIEW_SIDE}>"), "-quality", "85"]).arg(output);
    c
}

/// FFmpeg reading `source` as a file (never another protocol), as the
/// picture type `mime` it was sniffed as where FFmpeg has a demuxer for it
/// alone ([`picture_demuxer`]), its first frame scaled down (never up) to a
/// preview, written as one JPEG.
fn ffmpeg(program: &Path, source: &Path, mime: &str, out: &Path) -> Command {
    let scale = format!("scale='min({PREVIEW_SIDE},iw)':'min({PREVIEW_SIDE},ih)':force_original_aspect_ratio=decrease");
    ffmpeg_jpeg(program, source, mime, out, Some(&scale))
}

/// [`ffmpeg`], its first frame at its full size: with no filter asked,
/// FFmpeg from 7.1 on puts a HEIC made of tiles together itself. It does so
/// by a filter graph of its own, and refuses one that also names a `-vf`.
fn ffmpeg_full(program: &Path, source: &Path, mime: &str, out: &Path) -> Command {
    ffmpeg_jpeg(program, source, mime, out, None)
}

fn ffmpeg_jpeg(program: &Path, source: &Path, mime: &str, out: &Path, filter: Option<&str>) -> Command {
    let mut c = Command::new(program);
    let mut input = std::ffi::OsString::from("file:");
    input.push(source.as_os_str());
    let mut output = std::ffi::OsString::from("file:");
    output.push(out.as_os_str());
    c.args(["-nostdin", "-loglevel", "error", "-y", "-protocol_whitelist", "file"]);
    if let Some(format) = picture_demuxer(mime) {
        c.args(["-f", format]);
    }
    c.arg("-i").arg(input).args(["-frames:v", "1"]);
    if let Some(filter) = filter {
        c.args(["-vf", filter]);
    }
    // Eight bits in the full range, as a JPEG's are: the encoder refuses the
    // limited range and the ten bits an iPhone's pictures may come in.
    c.args(["-strict", "unofficial", "-pix_fmt", "yuvj420p", "-q:v", "4", "-f", "image2", "-update", "1"]).arg(output);
    c
}

/// The FFmpeg demuxer a sniffed picture type is read with, so a file is
/// read as what it was sniffed as: HEIC, HEIF and AVIF through its ISO
/// media demuxer.
fn picture_demuxer(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "image/png" => "png_pipe",
        "image/jpeg" => "jpeg_pipe",
        "image/gif" => "gif",
        "image/webp" => "webp_pipe",
        "image/bmp" => "bmp_pipe",
        "image/tiff" => "tiff_pipe",
        "image/heic" | "image/heif" | "image/avif" => "mov",
        _ => return None,
    })
}

/// Converts `source` into a JPEG preview at `out` with the first converter
/// that works, every one of each name `find` finds tried in turn: macOS's `sips`, ImageMagick 7 then 6,
/// for HEIC/HEIF/AVIF `heif-convert` (which writes the full size, then
/// scaled down by any of the others that reads a JPEG), then FFmpeg. What it
/// writes must be a JPEG no larger than a preview on either side; what
/// FFmpeg makes of a HEIC/HEIF/AVIF must also be the whole picture
/// ([`whole_picture`]), so of one whose size (`dims`) is unknown it makes
/// none. A HEIC/HEIF it does not scale as it reads it, it writes at its full
/// size first ([`ffmpeg_full`]), then scales that. Ended early by `cancel`, none tried after it.
fn convert_with(source: &Path, mime: &str, out: &Path, longest: u32, dims: Option<(u32, u32)>, find: FindEach<'_>, cancel: &Cancel) -> Result<(), Unmade> {
    convert_within(source, mime, out, longest, dims, find, CONVERT_TOTAL, cancel)
}

/// Whether a preview `got` pixels in size is the whole of a picture `want`
/// in size, either way up: its longest side that of a preview of it, and
/// its shape the same, each within 2%. FFmpeg before 7.1 reads a HEIC made
/// of tiles (every iPhone photo: a grid of 512 px tiles) as its first tile
/// or its thumbnail, and either is a JPEG small enough to pass as a
/// preview.
fn whole_picture(got: (u32, u32), want: (u32, u32)) -> bool {
    let (long, short) = (u64::from(got.0.max(got.1)), u64::from(got.0.min(got.1)));
    let (want_long, want_short) = (u64::from(want.0.max(want.1)), u64::from(want.0.min(want.1)));
    if short == 0 || want_short == 0 {
        return false;
    }
    let side = want_long.min(u64::from(PREVIEW_SIDE));
    long * 100 >= side * 98 && (long * want_short).abs_diff(want_long * short) * 50 <= want_long * short
}

/// When a converter tried now must be done, of the time there is until `by`:
/// all of it for the last there is, else half of what is left, so one that
/// hangs never takes the time of those after it.
fn share_of(by: Instant, last: bool) -> Instant {
    let now = Instant::now();
    if last { by } else { now + by.saturating_duration_since(now) / 2 }
}

/// [`convert_with`], every converter it tries running within `total`
/// together: each program for its share of what is left of it
/// ([`share_of`]), however often it is run, and each run for at most
/// [`CONVERT_FOR`]. Refused only where one ran to its own end and nothing
/// else went wrong ([`Unmade`]).
#[allow(clippy::too_many_arguments)]
fn convert_within(source: &Path, mime: &str, out: &Path, longest: u32, dims: Option<(u32, u32)>, find: FindEach<'_>, total: Duration, cancel: &Cancel) -> Result<(), Unmade> {
    let heif = is_heif(mime);
    let end = Instant::now() + total;
    // Whether one ran to its own end and made nothing of use, and whether
    // one came to nothing for a reason that is not the picture's.
    let (refused, unsure) = (Cell::new(false), Cell::new(false));
    // Whether what a converter that finished well made is of use.
    let useful = |is: bool| {
        if !is {
            refused.set(true);
        }
        is
    };
    let renamed = |from: &Path| {
        let done = std::fs::rename(from, out).is_ok();
        if !done {
            unsure.set(true);
        }
        done
    };
    let run_by = |c: &mut Command, by: Instant| {
        let limit = by.saturating_duration_since(Instant::now()).min(CONVERT_FOR);
        let began = Instant::now();
        let ran = run_held(c, limit, CONVERT_CPU_SECONDS, cancel);
        match ran {
            Ran::Well => {}
            // It may be ImageMagick, out of the time it gives itself.
            Ran::Badly if began.elapsed() < Duration::from_secs(MAGICK_SECONDS) => refused.set(true),
            Ran::Badly | Ran::Unknown => unsure.set(true),
        }
        ran == Ran::Well
    };
    let tried = |mut c: Command, by: Instant| {
        let _ = std::fs::remove_file(out);
        run_by(&mut c, by) && useful(checked_jpeg(out).is_some())
    };
    // Every program to try, in order, found first: how many come after one
    // says how long it has.
    let sips = find("sips");
    let coder = coder(mime);
    let magicks: Vec<(PathBuf, &str)> = coder.map_or_else(Vec::new, |coder| ["magick", "convert"].iter().flat_map(|name| find(name)).map(|program| (program, coder)).collect());
    let heif_converts = if heif { find("heif-convert") } else { Vec::new() };
    // FFmpeg reads a HEIC/HEIF/AVIF made of tiles whole only from 7.1 on:
    // what it makes of one is kept only when it is the whole picture, and
    // of one whose size is unknown it is never asked for.
    let ffmpegs = if !heif || dims.is_some() { find("ffmpeg") } else { Vec::new() };
    let mut after = sips.len() + magicks.len() + heif_converts.len() + ffmpegs.len();
    let mut next_by = || {
        after -= 1;
        share_of(end, after == 0)
    };
    for sips in &sips {
        let mut c = Command::new(sips);
        c.args(["-s", "format", "jpeg", "-s", "formatOptions", "85"]);
        if longest > PREVIEW_SIDE {
            c.args(["-Z", &PREVIEW_SIDE.to_string()]);
        }
        c.arg(source).arg("--out").arg(out);
        if tried(c, next_by()) {
            return Ok(());
        }
    }
    for (program, coder) in &magicks {
        if tried(imagemagick(program, coder, source, out), next_by()) {
            return Ok(());
        }
    }
    // A picture written at its full size first, beside `out`.
    let full = out.with_file_name("full.jpg");
    for hc in &heif_converts {
        let by = next_by();
        // Scaled down when larger than a preview.
        let _ = std::fs::remove_file(&full);
        let mut c = Command::new(hc);
        c.args(["-q", "85"]).arg(source).arg(&full);
        let done = run_by(&mut c, by)
            && match jpeg_dims(&full) {
                Some((w, h)) if w.max(h) <= PREVIEW_SIDE => renamed(&full),
                Some(_) => {
                    let mut scalers: Vec<Command> = ["magick", "convert"].iter().flat_map(|name| find(name)).map(|program| imagemagick(&program, "jpeg", &full, out)).collect();
                    scalers.extend(find("ffmpeg").iter().map(|program| ffmpeg(program, &full, "image/jpeg", out)));
                    scalers.extend(find("sips").iter().map(|sips| {
                        let mut c = Command::new(sips);
                        c.args(["-s", "format", "jpeg", "-s", "formatOptions", "85", "-Z", &PREVIEW_SIDE.to_string()]).arg(&full).arg("--out").arg(out);
                        c
                    }));
                    // With none to scale it, nothing is known of the picture.
                    let most = scalers.len();
                    scalers.into_iter().enumerate().any(|(n, scaler)| tried(scaler, share_of(by, n + 1 == most)))
                }
                None => useful(false),
            };
        let _ = std::fs::remove_file(&full);
        if done {
            return Ok(());
        }
    }
    let whole = |made: &Path| !heif || dims.zip(jpeg_dims(made)).is_some_and(|(want, got)| whole_picture(got, want));
    for program in &ffmpegs {
        // One share for all this one is run for.
        let by = next_by();
        if tried(ffmpeg(program, source, mime, out), by) && useful(whole(out)) {
            return Ok(());
        }
        // One that puts the tiles together refuses to scale them as it
        // does: at its full size, then scaled down as any JPEG is.
        if matches!(mime, "image/heic" | "image/heif") {
            let _ = std::fs::remove_file(&full);
            let done = run_by(&mut ffmpeg_full(program, source, mime, &full), by)
                && useful(whole(&full))
                && match checked_jpeg(&full) {
                    Some(_) => renamed(&full),
                    None => tried(ffmpeg(program, &full, "image/jpeg", out), by) && useful(whole(out)),
                };
            let _ = std::fs::remove_file(&full);
            if done {
                return Ok(());
            }
        }
    }
    let _ = std::fs::remove_file(out);
    Err(match (unsure.get(), refused.get()) {
        (true, _) => Unmade::Transient,
        // A converter fails on a full disk as it does on a corrupt picture.
        (false, true) if !cancel.cancelled() && !has_room(out) => Unmade::Transient,
        (false, true) => Unmade::Refused,
        (false, false) => Unmade::NoConverter,
    })
}

/// Whether [`ROOM_TO_WRITE`] can still be written at `out`, where the
/// converters wrote: nothing is left there.
fn has_room(out: &Path) -> bool {
    let block = vec![0x5A; 1 << 20];
    let wrote = File::create(out).and_then(|mut file| (0..ROOM_TO_WRITE / block.len()).try_for_each(|_| file.write_all(&block)));
    let _ = std::fs::remove_file(out);
    wrote.is_ok()
}

/// How a program run for a file ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ran {
    /// By itself, and well.
    Well,
    /// By itself, and not well: it refused the file, or crashed on it.
    Badly,
    /// Never started, killed (at its time, once cancelled, or by another),
    /// or not known: it says nothing of the file.
    Unknown,
}

impl Ran {
    fn of(status: std::process::ExitStatus) -> Ran {
        if status.success() {
            return Ran::Well;
        }
        #[cfg(unix)]
        if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
            // Its own crash; any other was sent to it (out of the machine's
            // memory, or of its CPU time).
            return if matches!(signal, libc::SIGSEGV | libc::SIGABRT | libc::SIGILL | libc::SIGFPE) { Ran::Badly } else { Ran::Unknown };
        }
        Ran::Badly
    }
}

/// Runs `cmd` (never through a shell) with no input or output, its CPU time
/// held to `cpu_seconds` (over all its threads), and kills it past `limit`
/// or once cancelled; cancelled already, or with no time at all, it is never
/// started. How it ended.
fn run_held(cmd: &mut Command, limit: Duration, cpu_seconds: u64, cancel: &Cancel) -> Ran {
    if limit.is_zero() || cancel.cancelled() {
        return Ran::Unknown;
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hold(cmd, cpu_seconds);
    let Ok(mut child) = cmd.spawn() else { return Ran::Unknown };
    finished(&mut child, limit, cancel)
}

/// Holds what `cmd` runs to `cpu_seconds` of CPU time, and on Linux the
/// memory it may map: a file made to blow up its decoder ends it, not the
/// machine. (Never the memory on macOS, where `sips` maps far more than it
/// uses.) It leads a process group of its own, so whatever it starts (one
/// that is a wrapper script) is ended with it ([`finished`]).
#[cfg_attr(not(unix), allow(unused_variables))]
fn hold(cmd: &mut Command, cpu_seconds: u64) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        // SAFETY: only `setrlimit` (a raw syscall on glibc and libSystem)
        // runs between fork and exec, and nothing is allocated.
        unsafe {
            cmd.pre_exec(move || {
                let cpu = libc::rlimit { rlim_cur: cpu_seconds as libc::rlim_t, rlim_max: cpu_seconds as libc::rlim_t };
                if libc::setrlimit(libc::RLIMIT_CPU, &cpu) != 0 {
                    return Err(io::Error::last_os_error());
                }
                // One that dies of its limits leaves no core behind.
                let core = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                if libc::setrlimit(libc::RLIMIT_CORE, &core) != 0 {
                    return Err(io::Error::last_os_error());
                }
                #[cfg(target_os = "linux")]
                {
                    let memory = libc::rlimit { rlim_cur: CONVERT_MEMORY as libc::rlim_t, rlim_max: CONVERT_MEMORY as libc::rlim_t };
                    if libc::setrlimit(libc::RLIMIT_AS, &memory) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
    }
}

/// Waits for `child` ([`hold`]) to end, killing it past `limit` or once
/// cancelled, and with it, or once it has ended by itself, whatever it
/// started and left running, which may hold its output open. How it ended.
fn finished(child: &mut std::process::Child, limit: Duration, cancel: &Cancel) -> Ran {
    let start = Instant::now();
    loop {
        match has_ended(child) {
            Ok(false) if start.elapsed() < limit && !cancel.cancelled() => std::thread::sleep(Duration::from_millis(25)),
            Ok(true) => {
                kill_group(child);
                return child.wait().map_or(Ran::Unknown, Ran::of);
            }
            ran_on => {
                // Not known: it may be reaped already, its id another's.
                if ran_on.is_ok() {
                    kill_group(child);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Ran::Unknown;
            }
        }
    }
}

/// Whether `child` has ended. It is not reaped yet: until it is, no other
/// process, nor group of them, is given its id ([`kill_group`]).
#[cfg(unix)]
fn has_ended(child: &std::process::Child) -> io::Result<bool> {
    // SAFETY: an all-zero `siginfo_t` is a valid one, and `waitid` writes
    // nothing but it.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    if unsafe { libc::waitid(libc::P_PID, child.id() as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) } != 0 {
        let err = io::Error::last_os_error();
        return if err.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(err) };
    }
    // Left all zero while it still runs.
    Ok(info.si_signo != 0)
}

#[cfg(not(unix))]
fn has_ended(child: &mut std::process::Child) -> io::Result<bool> {
    child.try_wait().map(|ended| ended.is_some())
}

/// Kills every process of the group `child` leads ([`hold`]), itself
/// included. Only before it is reaped: its group's id is its own till then.
#[cfg(unix)]
fn kill_group(child: &std::process::Child) {
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: only a signal is sent, to the group this child leads.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
}

#[cfg(not(unix))]
fn kill_group(_child: &std::process::Child) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(hex(&[0x00, 0xAB, 0x0F, 0xFF]), "00ab0fff");
    }

    #[test]
    fn errors_read_plainly() {
        assert_eq!(IngestError::TooLarge { max: 25 << 20 }.to_string(), "the file is larger than the limit of 25 MiB");
        assert_eq!(IngestError::TooLarge { max: 10 }.to_string(), "the file is larger than the limit of 10 bytes");
        assert_eq!(IngestError::Empty.to_string(), "the file is empty");
        assert!(IngestError::TooManyPixels { width: 20000, height: 20000 }.to_string().contains("100 megapixels"));
    }

    /// A HEIC of `w`×`h` whose `meta` box follows a `free` box of `free`
    /// bytes, as an encoder that writes its pixels first might lay it out.
    fn heic_with_meta_after(free: usize, w: u32, h: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(24u32.to_be_bytes());
        b.extend(b"ftypheic");
        b.extend(0u32.to_be_bytes());
        b.extend(b"mif1heic");
        b.extend(((free + 8) as u32).to_be_bytes());
        b.extend(b"free");
        b.extend(std::iter::repeat_n(0u8, free));
        b.extend(48u32.to_be_bytes());
        b.extend(b"meta");
        b.extend(0u32.to_be_bytes());
        b.extend(36u32.to_be_bytes());
        b.extend(b"iprp");
        b.extend(28u32.to_be_bytes());
        b.extend(b"ipco");
        b.extend(20u32.to_be_bytes());
        b.extend(b"ispe");
        b.extend(0u32.to_be_bytes());
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-ingest-{name}-{}", unique("t")));
        std::fs::create_dir_all(&dir).unwrap();
        // The temp folder may be behind a link (macOS's `/var`), which
        // `rename_new` does not follow.
        std::fs::canonicalize(dir).unwrap()
    }

    /// A copy's own name is told from every name a file is kept under.
    #[test]
    fn a_copy_being_written_is_told_by_its_name() {
        assert!(is_copy_part(&copy_name()));
        for kept in ["clip.mp4.part", "copy-1-2-3.part", ".copy-1-2-3.part", ".copy-.part"] {
            assert!(!is_copy_part(&safe_name(Some(kept), "text/plain")), "{kept}");
        }
    }

    /// A file system with no hard links, as a drive says it.
    fn no_links(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }

    /// Hard links within a folder alone, as where the staged file is on
    /// another file system.
    fn links_within(from: &Path, to: &Path) -> io::Result<()> {
        if from.parent() == to.parent() {
            std::fs::hard_link(from, to)
        } else {
            Err(io::Error::from(io::ErrorKind::CrossesDevices))
        }
    }

    fn real_links(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::hard_link(from, to)
    }

    type LinkFn = fn(&Path, &Path) -> io::Result<()>;
    const WAYS: [(&str, LinkFn); 3] = [("links", real_links), ("within", links_within), ("none", no_links)];

    fn staged(root: &Path, bytes: &[u8]) -> Temp {
        let path = root.join(unique("staged"));
        std::fs::write(&path, bytes).unwrap();
        Temp { path, armed: true }
    }

    fn names_in(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
    }

    /// Stored by several at once while others let the folder go and look on:
    /// none is refused for what another is storing, and the file is only
    /// ever seen whole.
    #[test]
    fn a_file_put_in_place_at_once_with_its_folder_let_go_is_only_ever_seen_whole() {
        const STORES: usize = 4;
        const ROUNDS: usize = 60;
        let bytes: Vec<u8> = (0..200_000u32).map(|n| n as u8).collect();
        let sha = "ab".repeat(32);
        for (way, link) in WAYS {
            let root = scratch_dir(&format!("place-{way}"));
            let dir = root.join("ab").join(&sha);
            let target = dir.join("a.txt");
            let storing = AtomicU64::new(STORES as u64);
            let stored = AtomicU64::new(0);
            std::thread::scope(|scope| {
                for _ in 0..STORES {
                    let (root, bytes, sha, target, storing, stored) = (&root, &bytes, &sha, &target, &storing, &stored);
                    scope.spawn(move || {
                        /// Counted out even by a panic, so the others end.
                        struct Done<'a>(&'a AtomicU64);
                        impl Drop for Done<'_> {
                            fn drop(&mut self) {
                                self.0.fetch_sub(1, Ordering::SeqCst);
                            }
                        }
                        let _done = Done(storing);
                        for round in 0..ROUNDS {
                            let temp = staged(root, bytes);
                            // One whose folder went every time of its tries is
                            // `keep_stored`'s to try again, with none let go.
                            match place_with(root, sha, "a.txt", &temp, bytes.len() as u64, &link) {
                                Ok(at) => {
                                    assert_eq!(&at, target);
                                    stored.fetch_add(1, Ordering::SeqCst);
                                }
                                Err(IngestError::Io(why)) => assert!(why.contains("could not"), "{way} round {round}: {why}"),
                                Err(why) => panic!("{way} round {round}: {why}"),
                            }
                        }
                    });
                }
                let (dir, target, bytes, storing) = (&dir, &target, &bytes, &storing);
                scope.spawn(move || {
                    while storing.load(Ordering::SeqCst) > 0 {
                        let _ = std::fs::remove_file(target);
                        let _ = std::fs::remove_dir(dir);
                        std::thread::yield_now();
                    }
                });
                scope.spawn(move || {
                    while storing.load(Ordering::SeqCst) > 0 {
                        if let Ok(seen) = std::fs::read(target) {
                            assert!(&seen == bytes, "{way}: seen with {} of {} bytes", seen.len(), bytes.len());
                        }
                    }
                });
            });
            assert!(stored.load(Ordering::SeqCst) > 0, "{way}: none was stored");
            let left: Vec<String> = if dir.exists() { names_in(&dir) } else { vec![] };
            assert!(left.iter().all(|name| name == "a.txt"), "{way}: no copy is left behind: {left:?}");
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// A folder gone just as the file goes into it is made again; and a file
    /// found there, then let go of before it is looked at, is stored again.
    #[test]
    fn a_folder_let_go_of_as_a_file_goes_into_it_is_made_again() {
        let root = scratch_dir("place-again");
        let sha = "cd".repeat(32);
        let target = root.join("cd").join(&sha).join("a.txt");
        let temp = staged(&root, b"some words");
        let calls = Cell::new(0);
        let link = |from: &Path, to: &Path| {
            calls.set(calls.get() + 1);
            match calls.get() {
                1 => {
                    std::fs::remove_dir(to.parent().unwrap()).unwrap();
                    std::fs::hard_link(from, to)
                }
                2 => Err(io::Error::from(io::ErrorKind::AlreadyExists)),
                _ => std::fs::hard_link(from, to),
            }
        };
        assert_eq!(place_with(&root, &sha, "a.txt", &temp, 10, &link), Ok(target.clone()));
        assert_eq!((calls.get(), std::fs::read(&target).unwrap()), (3, b"some words".to_vec()));
        // One that goes every time is given up on, never looped over.
        std::fs::remove_file(&target).unwrap();
        calls.set(0);
        let gone = |_: &Path, _: &Path| {
            calls.set(calls.get() + 1);
            Err(io::Error::from(io::ErrorKind::NotFound))
        };
        assert!(matches!(place_with(&root, &sha, "a.txt", &temp, 10, &gone), Err(IngestError::Io(_))));
        assert_eq!(calls.get(), PLACE_TRIES);
        assert!(names_in(target.parent().unwrap()).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Whatever else is where a file goes is left as it was, and refused;
    /// the same file there is kept. So too where it came as it was copied.
    #[test]
    fn what_is_there_already_is_never_written_over() {
        let sha = "ef".repeat(32);
        for (way, link) in WAYS {
            let root = scratch_dir(&format!("place-over-{way}"));
            let dir = root.join("ef").join(&sha);
            std::fs::create_dir_all(&dir).unwrap();
            let target = dir.join("a.txt");
            let temp = staged(&root, b"some words");
            let stores = || [place_with(&root, &sha, "a.txt", &temp, 10, &link).map(|_| ()), copy_new(&temp.path, &target, 10, &link).map_err(Unplaced::why)];
            let refused = |what: &str| {
                for stored in stores() {
                    assert!(matches!(&stored, Err(IngestError::Unsafe(why)) if why.contains(what)), "{way}: {stored:?}");
                }
                assert_eq!(names_in(&dir), ["a.txt"], "{way}: no copy is left behind");
            };

            std::fs::write(&target, b"another file").unwrap();
            refused("a different file of 12 bytes");
            assert_eq!(std::fs::read(&target).unwrap(), b"another file");
            std::fs::remove_file(&target).unwrap();

            std::fs::create_dir(&target).unwrap();
            refused("is not a plain file");
            std::fs::remove_dir(&target).unwrap();

            #[cfg(unix)]
            {
                let elsewhere = root.join("elsewhere");
                std::fs::write(&elsewhere, b"ten bytes!").unwrap();
                std::os::unix::fs::symlink(&elsewhere, &target).unwrap();
                refused("is not a plain file");
                assert_eq!(std::fs::read_link(&target).unwrap(), elsewhere);
                assert_eq!(std::fs::read(&elsewhere).unwrap(), b"ten bytes!");
                std::fs::remove_file(&target).unwrap();
            }

            for _ in 0..2 {
                assert_eq!(stores(), [Ok(()), Ok(())], "{way}");
            }
            assert_eq!(std::fs::read(&target).unwrap(), b"some words");
            assert_eq!(names_in(&dir), ["a.txt"], "{way}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::remove_file(&target).unwrap();
                copy_new(&temp.path, &target, 10, &link).unwrap();
                assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600, "{way}");
            }
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// MM-2: a PDF is kept with its pages and whether it is encrypted, as
    /// its bytes say them (the engine's own check, `crate::pdf_facts`), so
    /// the hub routes it natively only within a model's pages; one cut
    /// short, or whose pages cannot be read, says none (never sent natively).
    #[test]
    fn a_pdf_is_kept_with_its_pages_and_whether_it_is_encrypted() {
        use crate::pdf_facts::fixtures::{compressed, plain};
        let dir = scratch_dir("pdf-facts");
        let options = |name: &'static str| IngestOptions { uploads: &dir, max_bytes: 8 << 20, declared_mime: None, name: Some(name), id: pill_proto::IdGen::new().id(1), runs_at: None, allow_oversized_images: false };
        let kept = ingest(&mut &plain(12, "")[..], &options("deck.pdf")).unwrap();
        assert_eq!((kept.class, kept.pages, kept.encrypted), (AttachmentClass::Pdf, Some(12), false));
        let kept = ingest(&mut &compressed(150)[..], &options("long.pdf")).unwrap();
        assert_eq!((kept.pages, kept.encrypted), (Some(150), false));
        let kept = ingest(&mut &plain(2, "/Encrypt 9 0 R")[..], &options("locked.pdf")).unwrap();
        assert!(kept.encrypted);
        let whole = plain(2, "");
        let kept = ingest(&mut &whole[..whole.len() - 7], &options("cut.pdf")).unwrap();
        assert_eq!((kept.class, kept.pages), (AttachmentClass::Pdf, None), "cut short: no pages said");
        // Anything else says neither.
        let kept = ingest(&mut &b"just words"[..], &options("notes.txt")).unwrap();
        assert_eq!((kept.pages, kept.encrypted), (None, false));
    }

    #[test]
    fn a_heic_whose_meta_lies_past_its_first_bytes_is_sized_from_the_whole_file_and_held_to_the_most_pixels() {
        let dir = scratch_dir("meta-after");
        let id = || pill_proto::IdGen::new().id(1);
        let options = |id| IngestOptions { uploads: &dir, max_bytes: 8 << 20, declared_mime: None, name: Some("IMG_0454.heic"), id, runs_at: None, allow_oversized_images: false };
        // Its head says nothing of its size: 1.5 MiB of `free` come first.
        let photo = heic_with_meta_after(3 << 19, 4032, 3024);
        assert_eq!(image_dims(&photo[..HEAD], "image/heic"), None);
        let kept = ingest(&mut &photo[..], &options(id())).unwrap();
        assert_eq!((kept.mime.as_str(), kept.dims), ("image/heic", Some((4032, 3024))));
        assert_eq!(image_dims_of_file(Path::new(&kept.path), "image/heic"), Some((4032, 3024)));
        // One past the most pixels is refused, wherever its size is said.
        let huge = heic_with_meta_after(3 << 19, 20_000, 20_000);
        assert_eq!(ingest(&mut &huge[..], &options(id())), Err(IngestError::TooManyPixels { width: 20_000, height: 20_000 }));
        // The walk reads no `meta` past its most, and stops after so many boxes.
        let mut big_meta = heic_with_meta_after(16, 10, 10);
        let at = big_meta.len() - 48;
        big_meta[at..at + 4].copy_from_slice(&((sniff_meta_most() + 1) as u32).to_be_bytes());
        big_meta.extend(std::iter::repeat_n(0u8, sniff_meta_most() as usize));
        assert_eq!(heif_dims_in(&mut std::io::Cursor::new(&big_meta)), None);
        let mut many = Vec::new();
        for _ in 0..crate::sniff::TOP_BOXES_MOST {
            many.extend(8u32.to_be_bytes());
            many.extend(b"free");
        }
        many.extend(heic_with_meta_after(0, 10, 10));
        assert_eq!(heif_dims_in(&mut std::io::Cursor::new(&many)), None, "past the most boxes");
        assert_eq!(heif_dims_in(&mut std::io::Cursor::new(heic_with_meta_after(0, 10, 10))), Some((10, 10)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn sniff_meta_most() -> u64 {
        crate::sniff::META_MOST
    }

    #[cfg(unix)]
    #[test]
    fn a_converter_runs_held_to_its_cpu_time_and_with_no_core_dump() {
        if !Path::new("/bin/sh").is_file() {
            return;
        }
        let dir = scratch_dir("limits");
        let said = dir.join("limits.txt");
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(format!("echo \"$(ulimit -c) $(ulimit -t)\" > '{}'", said.display()));
        assert_eq!(run_held(&mut c, Duration::from_secs(10), CONVERT_CPU_SECONDS, &Cancel::default()), Ran::Well);
        assert_eq!(std::fs::read_to_string(&said).unwrap().trim(), format!("0 {CONVERT_CPU_SECONDS}"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_converter_that_hangs_is_killed() {
        if !Path::new("/bin/sleep").is_file() {
            return;
        }
        let start = Instant::now();
        let mut c = Command::new("/bin/sleep");
        c.arg("10");
        assert_eq!(run_held(&mut c, Duration::from_millis(200), CONVERT_CPU_SECONDS, &Cancel::default()), Ran::Unknown);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    /// Converters stood in for by shell scripts, found by name the way the
    /// real ones are.
    #[cfg(unix)]
    mod converters {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        /// The first bytes of a JPEG of this size: enough for its type and size.
        fn jpeg(w: u16, h: u16) -> Vec<u8> {
            let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0];
            b.extend([0xFF, 0xC0, 0x00, 0x11, 0x08]);
            b.extend(h.to_be_bytes());
            b.extend(w.to_be_bytes());
            b.extend([0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9]);
            b
        }

        fn scratch(name: &str) -> PathBuf {
            let dir = std::env::temp_dir().join(format!("pill-preview-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        /// A script that copies `from` to its last argument, less `strip` in
        /// front; it fails, writing nothing, when its first argument begins
        /// with `refuse`.
        fn writer(dir: &Path, name: &str, from: &Path, strip: &str, refuse: Option<&str>) -> PathBuf {
            let path = dir.join(name);
            let refuse = refuse.map(|r| format!("case \"$1\" in {r}*) exit 1;; esac\n")).unwrap_or_default();
            let body = format!("#!/bin/sh\n{refuse}for a; do last=$a; done\ncp '{}' \"${{last#{strip}}}\"\n", from.display());
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        fn heic(path: &Path, dims: Option<(u32, u32)>) -> AttachmentMeta {
            AttachmentMeta { pages: None, encrypted: false,
                id: pill_proto::IdGen::new().id(1),
                sha256: "67".repeat(32),
                size: 12,
                mime: "image/heic".into(),
                declared_mime: None,
                name: "IMG_0454.heic".into(),
                class: AttachmentClass::Image,
                dims,
                runs_at: None,
                path: path.display().to_string(),
                derivatives: vec![],
            }
        }

        /// A script written a moment ago may be busy for an instant while
        /// another test starts a process: tried a few times.
        fn again<T>(mut f: impl FnMut() -> Option<T>) -> Option<T> {
            for _ in 0..3 {
                if let Some(done) = f() {
                    return Some(done);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            None
        }

        /// `f`, and what its converters noted in `log`: tried again, a few
        /// times, until that is `ran` ([`again`]).
        fn until_ran<T>(log: &Path, ran: &str, mut f: impl FnMut() -> T) -> (T, String) {
            let mut tries = 3;
            loop {
                let _ = std::fs::remove_file(log);
                let done = f();
                let runs = std::fs::read_to_string(log).unwrap_or_default();
                tries -= 1;
                if runs == ran || tries == 0 {
                    return (done, runs);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        fn dims_of(path: &Path) -> Option<(u32, u32)> {
            image_dims(&std::fs::read(path).ok()?, "image/jpeg")
        }

        #[test]
        fn an_iphone_heic_whose_size_is_unread_is_converted_full_size_then_scaled_down() {
            let dir = scratch("iphone");
            let photo = dir.join("IMG_0454.heic");
            std::fs::write(&photo, b"not really a heic").unwrap();
            std::fs::write(dir.join("full.src"), jpeg(4032, 3024)).unwrap();
            std::fs::write(dir.join("small.src"), jpeg(2000, 1500)).unwrap();
            let bin = dir.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            // libheif writes the full size; ImageMagick 6 has no HEIC
            // reader here, but scales a JPEG down.
            let heif_convert = writer(&bin, "heif-convert", &dir.join("full.src"), "", None);
            let convert = writer(&bin, "convert", &dir.join("small.src"), "jpeg:", Some("heic:"));
            let find = |name: &str| match name {
                "heif-convert" => Some(heif_convert.clone()),
                "convert" => Some(convert.clone()),
                _ => None,
            };
            let meta = heic(&photo, None);
            assert_eq!(preview_wanted(&meta), Some((PREVIEW_SIDE + 1, None)), "a HEIC of unknown size is always scaled down");

            let out = dir.join("staged");
            let (path, size) = again(|| preview_into_with(&meta, &out, &find, &Cancel::default())).expect("a preview of a 4032x3024 HEIC");
            assert_eq!(path, out.join("IMG_0454-preview.jpg"));
            assert_eq!(size, jpeg(2000, 1500).len() as u64);
            assert_eq!(dims_of(&path), Some((2000, 1500)));
            let left: Vec<_> = std::fs::read_dir(&out).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(left.len(), 1, "nothing of the work is left: {left:?}");

            let uploads = dir.join("uploads");
            let derivative = again(|| make_preview_with(&meta, &uploads, &find)).expect("kept by content too");
            assert_eq!((derivative.purpose.as_str(), derivative.mime.as_str()), ("preview", "image/jpeg"));
            assert!(derivative.path.ends_with("IMG_0454-preview.jpg"), "{}", derivative.path);
            assert_eq!(dims_of(Path::new(&derivative.path)), Some((2000, 1500)));
        }

        #[test]
        fn a_small_heif_convert_output_is_kept_as_it_is_and_a_large_one_with_no_scaler_is_not() {
            let dir = scratch("heif-alone");
            let photo = dir.join("small.heic");
            std::fs::write(&photo, b"heic").unwrap();
            std::fs::write(dir.join("small.src"), jpeg(1200, 900)).unwrap();
            std::fs::write(dir.join("full.src"), jpeg(4032, 3024)).unwrap();
            let small = writer(&dir, "heif-convert-small", &dir.join("small.src"), "", None);
            let full = writer(&dir, "heif-convert-full", &dir.join("full.src"), "", None);
            let meta = heic(&photo, Some((1200, 900)));
            let made = again(|| preview_into_with(&meta, &dir.join("a"), &|name| (name == "heif-convert").then(|| small.clone()), &Cancel::default()));
            assert_eq!(made.map(|(path, _)| dims_of(&path)), Some(Some((1200, 900))));
            // Nothing can scale the full size down: no preview, rather than
            // one larger than a preview may be.
            let meta = heic(&photo, None);
            assert_eq!(preview_into_with(&meta, &dir.join("b"), &|name| (name == "heif-convert").then(|| full.clone()), &Cancel::default()), None);
            assert!(std::fs::read_dir(dir.join("b")).unwrap().next().is_none(), "nothing is left behind");
        }

        #[test]
        fn ffmpeg_is_the_last_resort_and_what_any_converter_writes_is_checked() {
            let dir = scratch("ffmpeg");
            let photo = dir.join("p.avif");
            std::fs::write(&photo, b"avif").unwrap();
            std::fs::write(dir.join("ok.src"), jpeg(2000, 2000)).unwrap();
            std::fs::write(dir.join("big.src"), jpeg(3000, 3000)).unwrap();
            std::fs::write(dir.join("text.src"), b"not a picture at all").unwrap();
            let ffmpeg = writer(&dir, "ffmpeg", &dir.join("ok.src"), "file:", None);
            // A converter that writes something too large, or not a JPEG,
            // is passed over for the next.
            let big = writer(&dir, "magick", &dir.join("big.src"), "jpeg:", None);
            let text = writer(&dir, "convert", &dir.join("text.src"), "jpeg:", None);
            let mut meta = heic(&photo, Some((3000, 3000)));
            meta.mime = "image/avif".into();
            let find = |name: &str| match name {
                "ffmpeg" => Some(ffmpeg.clone()),
                "magick" => Some(big.clone()),
                "convert" => Some(text.clone()),
                _ => None,
            };
            let made = again(|| preview_into_with(&meta, &dir.join("out"), &find, &Cancel::default())).expect("ffmpeg's preview");
            assert_eq!(dims_of(&made.0), Some((2000, 2000)));
            assert_eq!(preview_into_with(&meta, &dir.join("none"), &|_| None, &Cancel::default()), None, "no converter: no preview");
        }

        /// FFmpeg before 7.1 reads an iPhone HEIC (a grid of 512 px tiles)
        /// as one tile or its thumbnail: neither is kept as its preview, and
        /// a HEIC whose size is unknown is never given to FFmpeg at all.
        #[test]
        fn ffmpeg_s_preview_of_a_tiled_heic_is_kept_only_when_it_is_the_whole_picture() {
            let dir = scratch("ffmpeg-grid");
            let photo = dir.join("IMG_0454.heic");
            std::fs::write(&photo, b"an iphone heic").unwrap();
            let bin = dir.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let cases = [
                ("tile", jpeg(512, 512), false),
                ("thumb", jpeg(320, 240), false),
                ("whole", jpeg(2000, 1500), true),
                // `irot` applied: the whole picture, turned upright.
                ("upright", jpeg(1500, 2000), true),
            ];
            let meta = heic(&photo, Some((4032, 3024)));
            for (name, bytes, kept) in cases {
                let src = dir.join(format!("{name}.src"));
                std::fs::write(&src, &bytes).unwrap();
                let ffmpeg = writer(&bin, &format!("ffmpeg-{name}"), &src, "file:", None);
                let find = |n: &str| (n == "ffmpeg").then(|| ffmpeg.clone());
                let out = dir.join(format!("out-{name}"));
                let made = if kept { again(|| preview_into_with(&meta, &out, &find, &Cancel::default())) } else { preview_into_with(&meta, &out, &find, &Cancel::default()) };
                assert_eq!(made.is_some(), kept, "{name}");
                if kept {
                    assert_eq!(dims_of(&made.unwrap().0), image_dims(&bytes, "image/jpeg"), "{name}");
                } else {
                    assert!(std::fs::read_dir(&out).unwrap().next().is_none(), "{name}: nothing is left behind");
                }
            }
            // Its size unknown: FFmpeg is never asked, so nothing is made.
            let asked = dir.join("asked");
            let marker = bin.join("ffmpeg-marker");
            std::fs::write(&marker, format!("#!/bin/sh\ntouch '{}'\n", asked.display())).unwrap();
            std::fs::set_permissions(&marker, std::fs::Permissions::from_mode(0o755)).unwrap();
            let meta = heic(&photo, None);
            assert_eq!(preview_into_with(&meta, &dir.join("out-unknown"), &|n| (n == "ffmpeg").then(|| marker.clone()), &Cancel::default()), None);
            assert!(!asked.exists(), "ffmpeg was never run");
        }

        /// A stand-in FFmpeg that writes `full` for a HEIC asked with no
        /// filter, `scaled` for any other picture, and fails for a HEIC asked
        /// with one, as FFmpeg from 7.1 on does for one made of tiles. Each
        /// run's demuxer is noted in `log`.
        fn ffmpeg_of_tiles(path: &Path, full: &Path, scaled: &Path, log: &Path) {
            let body = format!(
                "#!/bin/sh\nfor a; do\n  case \"$prev\" in -f) [ -n \"$as\" ] || as=$a;; -vf) vf=1;; esac\n  prev=$a\ndone\necho \"$as${{vf:+ scaled}}\" >> '{}'\nout=${{prev#file:}}\n[ \"$as\" = mov ] || exec cp '{}' \"$out\"\n[ -z \"$vf\" ] || exit 234\nexec cp '{}' \"$out\"\n",
                log.display(),
                scaled.display(),
                full.display()
            );
            std::fs::write(path, body).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        /// FFmpeg from 7.1 on puts the tiles together, and will not scale
        /// them as it does: written at full size, then scaled; one within a
        /// preview's size kept as written; a lone tile never kept.
        #[test]
        fn a_tiled_heic_ffmpeg_will_not_scale_is_written_whole_then_scaled() {
            let dir = scratch("ffmpeg-tiles");
            let photo = dir.join("IMG_0454.heic");
            std::fs::write(&photo, b"an iphone heic").unwrap();
            // Its size, what is written of it whole, what that is scaled to,
            // the preview, and the runs it took.
            let cases = [
                ("screenshot", (1320, 2868), jpeg(1320, 2868), jpeg(921, 2000), Some((921, 2000)), "mov scaled\nmov\njpeg_pipe scaled\n"),
                ("upright", (4032, 3024), jpeg(3024, 4032), jpeg(1500, 2000), Some((1500, 2000)), "mov scaled\nmov\njpeg_pipe scaled\n"),
                ("small", (1200, 900), jpeg(1200, 900), jpeg(1, 1), Some((1200, 900)), "mov scaled\nmov\n"),
                ("tile", (4032, 3024), jpeg(512, 512), jpeg(512, 512), None, "mov scaled\nmov\n"),
                ("misscaled", (4032, 3024), jpeg(4032, 3024), jpeg(2000, 2000), None, "mov scaled\nmov\njpeg_pipe scaled\n"),
            ];
            for (name, dims, full, scaled, want, ran) in cases {
                let (full_src, scaled_src, log) = (dir.join(format!("{name}-full.src")), dir.join(format!("{name}-scaled.src")), dir.join(format!("{name}.log")));
                std::fs::write(&full_src, full).unwrap();
                std::fs::write(&scaled_src, scaled).unwrap();
                let program = dir.join(format!("ffmpeg-{name}"));
                ffmpeg_of_tiles(&program, &full_src, &scaled_src, &log);
                let meta = heic(&photo, Some(dims));
                let out = dir.join(format!("out-{name}"));
                let (made, runs) = until_ran(&log, ran, || preview_into_with(&meta, &out, &|n| (n == "ffmpeg").then(|| program.clone()), &Cancel::default()));
                assert_eq!(runs, ran, "{name}");
                assert_eq!(made.map(|(path, _)| dims_of(&path)), want.map(Some), "{name}");
                assert_eq!(std::fs::read_dir(&out).unwrap().count(), usize::from(want.is_some()), "{name}: nothing of the work is left");
            }
        }

        /// This machine's FFmpeg (one before 7.1) makes a tile, or nothing:
        /// the hub's is tried after it, of the picture itself and of what
        /// `heif-convert` wrote. The same program twice is run once.
        #[test]
        fn every_ffmpeg_found_is_tried_until_one_makes_the_whole_picture() {
            let dir = scratch("each-ffmpeg");
            let photo = dir.join("IMG_0454.heic");
            std::fs::write(&photo, b"an iphone heic").unwrap();
            for (name, bytes) in [("tile", jpeg(512, 512)), ("full", jpeg(4032, 3024)), ("small", jpeg(2000, 1500))] {
                std::fs::write(dir.join(format!("{name}.src")), bytes).unwrap();
            }
            let log = dir.join("ran.log");
            let hubs = dir.join("hubs-ffmpeg");
            ffmpeg_of_tiles(&hubs, &dir.join("full.src"), &dir.join("small.src"), &log);
            let tile = dir.join("own-ffmpeg-tile");
            std::fs::write(&tile, format!("#!/bin/sh\necho own >> '{}'\nfor a; do last=$a; done\nexec cp '{}' \"${{last#file:}}\"\n", log.display(), dir.join("tile.src").display())).unwrap();
            let fails = dir.join("own-ffmpeg-fails");
            std::fs::write(&fails, format!("#!/bin/sh\necho own >> '{}'\nexit 1\n", log.display())).unwrap();
            for program in [&tile, &fails] {
                std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let heif_convert = writer(&dir, "heif-convert", &dir.join("full.src"), "", None);
            let meta = heic(&photo, Some((4032, 3024)));
            for (name, own, by_libheif) in [("tile", &tile, false), ("fails", &fails, false), ("scaler", &fails, true)] {
                let uploads = dir.join(format!("uploads-{name}"));
                let find = |n: &str| match n {
                    "ffmpeg" => each_once([Some(own.clone()), Some(hubs.clone())]),
                    "heif-convert" if by_libheif => vec![heif_convert.clone()],
                    _ => vec![],
                };
                // This machine's first, then the hub's, in one log.
                let ran = if by_libheif { "own\njpeg_pipe scaled\n" } else { "own\nown\nmov scaled\nmov\njpeg_pipe scaled\n" };
                let (made, runs) = until_ran(&log, ran, || make_preview_of(&meta, &uploads, &find, &Cancel::default()).made());
                assert_eq!(runs, ran, "{name}");
                assert_eq!(made.map(|made| dims_of(Path::new(&made.path))), Some(Some((2000, 1500))), "{name}");
            }
            assert_eq!(each_once([Some(hubs.clone()), Some(hubs.clone())]), std::slice::from_ref(&hubs));
            assert_eq!(each_once([None, Some(hubs.clone())]), [hubs]);
        }

        #[test]
        fn a_whole_picture_is_told_from_a_tile_or_a_thumbnail() {
            assert!(whole_picture((2000, 1500), (4032, 3024)));
            assert!(whole_picture((1500, 2000), (4032, 3024)), "either way up");
            assert!(whole_picture((1999, 1499), (4032, 3024)), "rounding");
            assert!(whole_picture((1200, 900), (1200, 900)), "smaller than a preview, as it is");
            assert!(!whole_picture((512, 512), (4032, 3024)), "a tile");
            assert!(!whole_picture((320, 240), (4032, 3024)), "the thumbnail");
            assert!(!whole_picture((2000, 2000), (4032, 3024)), "the wrong shape");
            assert!(!whole_picture((0, 0), (4032, 3024)));
            assert!(!whole_picture((2000, 1500), (0, 3024)));
        }

        #[test]
        fn each_converter_reads_the_file_only_as_what_it_is() {
            let (src, out) = (Path::new("/u/a.heic"), Path::new("/w/preview.jpg"));
            let args = |c: &Command| c.get_args().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
            let im = imagemagick(Path::new("/usr/bin/convert"), "heic", src, out);
            assert_eq!(
                args(&im),
                [
                    "-limit", "memory", "512MiB", "-limit", "map", "512MiB", "-limit", "area", "128MP", "-limit", "disk", "512MiB", "-limit", "time", "20",
                    "heic:/u/a.heic[0]", "-auto-orient", "-resize", "2000x2000>", "-quality", "85", "jpeg:/w/preview.jpg"
                ]
            );
            assert!(im.get_envs().any(|(key, value)| key == "MAGICK_THREAD_LIMIT" && value == Some(std::ffi::OsStr::new("2"))), "its threads held");
            let ff = args(&ffmpeg(Path::new("/usr/bin/ffmpeg"), src, "image/heic", out));
            assert!(ff.contains(&"file:/u/a.heic".to_owned()) && ff.last().map(String::as_str) == Some("file:/w/preview.jpg"), "{ff:?}");
            // Read from a file alone, as the type it was sniffed as, before its input.
            let input = ff.iter().position(|a| a == "-i").unwrap();
            assert!(ff[..input].windows(2).any(|w| w == ["-protocol_whitelist", "file"]) && ff[..input].windows(2).any(|w| w == ["-f", "mov"]), "{ff:?}");
            assert!(ff.contains(&"scale='min(2000,iw)':'min(2000,ih)':force_original_aspect_ratio=decrease".to_owned()), "{ff:?}");
            assert!(ff.windows(2).any(|w| w == ["-frames:v", "1"]), "one frame: {ff:?}");
            // Its full size: the same but for the scaling.
            let full = args(&ffmpeg_full(Path::new("/usr/bin/ffmpeg"), src, "image/heic", out));
            let scaling = ff.iter().position(|a| a == "-vf").unwrap();
            assert_eq!(full, [&ff[..scaling], &ff[scaling + 2..]].concat());
            for made in [&ff, &full] {
                assert!(made.windows(4).any(|w| w == ["-strict", "unofficial", "-pix_fmt", "yuvj420p"]), "{made:?}");
            }
        }

        #[test]
        fn a_preview_never_takes_the_name_of_the_file_beside_it() {
            let dir = scratch("same-name");
            // A HEIC kept under a name at its most, ending `.jpg`: the
            // preview's name, cut to the most, would be the same.
            let name = format!("{}.jpg", "a".repeat(crate::sniff::NAME_MAX - 4));
            let photo = dir.join(&name);
            std::fs::write(&photo, b"the original").unwrap();
            std::fs::write(dir.join("small.src"), jpeg(1200, 900)).unwrap();
            let bin = dir.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let heif_convert = writer(&bin, "heif-convert", &dir.join("small.src"), "", None);
            let mut meta = heic(&photo, Some((1200, 900)));
            meta.name = name.clone();
            let (path, _) = again(|| preview_into_with(&meta, &dir, &|n| (n == "heif-convert").then(|| heif_convert.clone()), &Cancel::default())).expect("a preview");
            assert_ne!(path, photo);
            assert!(path.file_name().unwrap().to_string_lossy().starts_with("preview-"), "{}", path.display());
            assert_eq!(std::fs::read(&photo).unwrap(), b"the original", "the original is never written over");
        }

        #[test]
        fn the_whole_chain_of_converters_runs_within_one_budget() {
            let dir = scratch("budget");
            let photo = dir.join("slow.heic");
            std::fs::write(&photo, b"heic").unwrap();
            let slow = dir.join("slow.sh");
            std::fs::write(&slow, "#!/bin/sh\nsleep 5\n").unwrap();
            std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
            // Every converter there is, each of which would take 5 s.
            let find = |_: &str| vec![slow.clone()];
            let began = Instant::now();
            let made = convert_within(&photo, "image/heic", &dir.join("out.jpg"), PREVIEW_SIDE + 1, None, &find, Duration::from_millis(400), &Cancel::default());
            assert_eq!(made, Err(Unmade::Transient));
            assert!(began.elapsed() < Duration::from_secs(3), "the chain stopped at its budget, not 5 s a converter: {:?}", began.elapsed());
        }

        /// A converter that hangs takes its share of the time and no more:
        /// an FFmpeg on PATH that never ends leaves the hub's enough to make
        /// the preview, of the picture itself and of what `heif-convert`
        /// wrote; and the last there is has all that is left.
        #[test]
        fn one_that_hangs_leaves_the_next_the_time_to_make_it() {
            let dir = scratch("hangs");
            let photo = dir.join("IMG_0454.heic");
            std::fs::write(&photo, b"an iphone heic").unwrap();
            for (name, bytes) in [("full", jpeg(4032, 3024)), ("small", jpeg(2000, 1500))] {
                std::fs::write(dir.join(format!("{name}.src")), bytes).unwrap();
            }
            let log = dir.join("ran.log");
            let hubs = dir.join("hubs-ffmpeg");
            ffmpeg_of_tiles(&hubs, &dir.join("full.src"), &dir.join("small.src"), &log);
            let hung = dir.join("own-ffmpeg");
            std::fs::write(&hung, format!("#!/bin/sh\necho own >> '{}'\nexec sleep 60\n", log.display())).unwrap();
            std::fs::set_permissions(&hung, std::fs::Permissions::from_mode(0o755)).unwrap();
            let heif_convert = writer(&dir, "heif-convert", &dir.join("full.src"), "", None);
            let total = Duration::from_secs(8);
            for by_libheif in [false, true] {
                let find = |n: &str| match n {
                    "ffmpeg" => vec![hung.clone(), hubs.clone()],
                    "heif-convert" if by_libheif => vec![heif_convert.clone()],
                    _ => vec![],
                };
                let out = dir.join("out.jpg");
                // Its share gone, the one that hangs is not run again.
                let ran = if by_libheif { "own\njpeg_pipe scaled\n" } else { "own\nmov scaled\nmov\njpeg_pipe scaled\n" };
                let ((made, took), runs) = until_ran(&log, ran, || {
                    let began = Instant::now();
                    (convert_within(&photo, "image/heic", &out, 4032, Some((4032, 3024)), &find, total, &Cancel::default()), began.elapsed())
                });
                assert_eq!(runs, ran, "libheif {by_libheif}");
                assert_eq!((made, dims_of(&out)), (Ok(()), Some((2000, 1500))), "libheif {by_libheif}");
                assert!(took < total, "libheif {by_libheif}: {took:?}");
            }
            let end = Instant::now() + Duration::from_secs(40);
            assert_eq!(share_of(end, true), end);
            let half = share_of(end, false).saturating_duration_since(Instant::now());
            assert!(half <= Duration::from_secs(20) && half > Duration::from_secs(15), "{half:?}");
            assert!(share_of(Instant::now(), false) <= Instant::now(), "nothing left: no time");
        }

        /// Cancelled as a converter runs: it is killed, none after it is
        /// tried, and nothing is put in place or left behind, into a folder
        /// or an uploads folder alike. Cancelled
        /// before, none runs at all.
        #[test]
        fn a_pictures_preview_cancelled_ends_at_once_and_tries_no_other_converter() {
            let dir = scratch("cancelled");
            let photo = dir.join("IMG_0454.heic");
            std::fs::write(&photo, b"heic").unwrap();
            let ran = dir.join("ran");
            let slow = dir.join("slow.sh");
            std::fs::write(&slow, format!("#!/bin/sh\necho ran >> '{}'\nexec sleep 30\n", ran.display())).unwrap();
            std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
            let find = |_: &str| Some(slow.clone());
            let runs = || std::fs::read_to_string(&ran).map(|said| said.lines().count()).unwrap_or(0);
            let meta = heic(&photo, Some((4032, 3024)));
            let out = dir.join("out");
            let cancel = Cancel::default();
            let began = Instant::now();
            std::thread::scope(|scope| {
                let making = scope.spawn(|| preview_into_with(&meta, &out, &|name: &str| find(name), &cancel));
                while runs() == 0 {
                    assert!(began.elapsed() < Duration::from_secs(20), "no converter ever ran");
                    std::thread::sleep(Duration::from_millis(10));
                }
                cancel.cancel();
                assert_eq!(making.join().unwrap(), None);
            });
            assert!(began.elapsed() < Duration::from_secs(25), "{:?}", began.elapsed());
            let ran_once = runs();
            // Into an uploads folder: the same.
            let uploads = dir.join("uploads-running");
            let cancelled = Cancel::default();
            let began = Instant::now();
            std::thread::scope(|scope| {
                let making = scope.spawn(|| make_preview_of(&meta, &uploads, &|name: &str| find(name).into_iter().collect(), &cancelled));
                while runs() == ran_once {
                    assert!(began.elapsed() < Duration::from_secs(20), "no converter ever ran");
                    std::thread::sleep(Duration::from_millis(10));
                }
                cancelled.cancel();
                assert_eq!(making.join().unwrap(), ImagePreview::Cancelled);
            });
            assert!(began.elapsed() < Duration::from_secs(25), "{:?}", began.elapsed());
            assert!(std::fs::read_dir(uploads.join(INCOMING)).unwrap().next().is_none(), "nothing is left behind");
            assert_eq!(std::fs::read_dir(&uploads).unwrap().count(), 1, "nothing is kept");
            let ran_twice = runs();
            assert!(std::fs::read_dir(&out).unwrap().next().is_none(), "nothing is left behind");
            assert_eq!(preview_into_with(&meta, &out, &find, &cancel), None);
            assert_eq!(preview_into_within(&meta, &out, MEDIA_TOTAL, &cancel), None);
            // Nor for one kept by its content, whatever is on this machine.
            let uploads = dir.join("uploads");
            assert_eq!(make_preview_using_cancel(&meta, &uploads, &find, &cancel), None);
            assert_eq!(make_preview_outcome_using_cancel(&meta, &uploads, &find, &cancel), ImagePreview::Cancelled);
            assert_eq!((ran_once, ran_twice, runs()), (1, 2, 2), "one each, and no other");
        }

        /// None made is the picture's own doing only where every converter
        /// that was there ran to its own end: never where one ran out of
        /// time, could not start or was killed, where what it wrote had
        /// nowhere to go, nor with none to ask.
        #[test]
        fn a_preview_not_made_says_whether_another_try_may_make_it() {
            let dir = scratch("why-unmade");
            let photo = dir.join("IMG_0454.heic");
            std::fs::write(&photo, b"heic").unwrap();
            std::fs::write(dir.join("full.src"), jpeg(4032, 3024)).unwrap();
            let program = |name: &str, body: &str| {
                let path = dir.join(name);
                std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
                path
            };
            let refuses = program("refuses", "exit 1");
            let writes_none = program("writes-none", "exit 0");
            let crashes = program("crashes", "kill -SEGV $$");
            let killed = program("killed", "kill -KILL $$");
            let hangs = program("hangs", "exec sleep 60");
            let loses_its_folder = program("loses-its-folder", "for a; do last=$a; done\nrm -rf \"$(dirname \"${last#file:}\")\"\nexit 1");
            let cannot_start = dir.join("cannot-start");
            std::fs::write(&cannot_start, "#!/no/such/shell\n").unwrap();
            std::fs::set_permissions(&cannot_start, std::fs::Permissions::from_mode(0o755)).unwrap();
            let full = writer(&dir, "heif-convert", &dir.join("full.src"), "", None);
            let known = Some((4032, 3024));
            // What each name finds, the picture's size, and what none made
            // is put down to.
            type Found<'a> = Vec<(&'a str, Vec<&'a PathBuf>)>;
            type Case<'a> = (&'a str, Found<'a>, Option<(u32, u32)>, Unmade);
            let cases: Vec<Case<'_>> = vec![
                ("refused", vec![("magick", vec![&refuses]), ("ffmpeg", vec![&refuses, &writes_none])], known, Unmade::Refused),
                ("crashed on it", vec![("ffmpeg", vec![&crashes])], known, Unmade::Refused),
                ("out of time", vec![("ffmpeg", vec![&hangs])], known, Unmade::Transient),
                ("one refused, one out of time", vec![("magick", vec![&hangs]), ("ffmpeg", vec![&refuses])], known, Unmade::Transient),
                ("killed", vec![("magick", vec![&refuses]), ("ffmpeg", vec![&killed])], known, Unmade::Transient),
                ("cannot start", vec![("magick", vec![&cannot_start]), ("ffmpeg", vec![&refuses])], known, Unmade::Transient),
                ("nowhere to write", vec![("ffmpeg", vec![&loses_its_folder])], known, Unmade::Transient),
                ("none here", vec![], known, Unmade::NoConverter),
                ("none that is asked", vec![("ffmpeg", vec![&refuses])], None, Unmade::NoConverter),
                ("none to scale it", vec![("heif-convert", vec![&full])], known, Unmade::NoConverter),
            ];
            for (what, found, dims, want) in cases {
                let find = |name: &str| found.iter().filter(|(named, _)| *named == name).flat_map(|(_, programs)| programs.iter().map(|program| (*program).clone())).collect::<Vec<_>>();
                let work = dir.join("work");
                let mut made = Ok(());
                // A script just written may be held open by another test's
                // fork: it does not start then, and is asked again.
                for _ in 0..50 {
                    std::fs::create_dir_all(&work).unwrap();
                    made = convert_within(&photo, "image/heic", &work.join("out.jpg"), 4032, dims, &find, Duration::from_millis(1_500), &Cancel::default());
                    if made == Err(want) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                assert_eq!(made, Err(want), "{what}");
                assert!(std::fs::read_dir(&work).map_or(true, |mut left| left.next().is_none()), "{what}: nothing is left");
            }

            // Kept by its content, each is said as it is; with nowhere to
            // work, nothing is known of it.
            let meta = heic(&photo, known);
            let none: FindEach<'_> = &|_| Vec::new();
            assert_eq!(make_preview_of(&meta, &dir.join("uploads"), none, &Cancel::default()), ImagePreview::NoConverter);
            assert_eq!(make_preview_of(&heic(&photo, Some((20_000, 20_000))), &dir.join("uploads"), none, &Cancel::default()), ImagePreview::NotMade, "it wants none");
            std::fs::write(dir.join("a-file"), b"in the way").unwrap();
            assert_eq!(make_preview_of(&meta, &dir.join("a-file"), &|_| vec![refuses.clone()], &Cancel::default()), ImagePreview::Transient);

            let mut never = Command::new(dir.join("refuses"));
            assert_eq!(run_held(&mut never, Duration::ZERO, CONVERT_CPU_SECONDS, &Cancel::default()), Ran::Unknown, "no time: never started");
        }

        #[test]
        fn a_picture_of_unknown_size_that_is_not_heif_wants_no_preview() {
            let dir = scratch("unknown");
            let photo = dir.join("p.png");
            std::fs::write(&photo, b"png").unwrap();
            let mut meta = heic(&photo, None);
            meta.mime = "image/png".into();
            assert_eq!(preview_wanted(&meta), None);
            meta.dims = Some((800, 600));
            assert_eq!(preview_wanted(&meta), None, "small enough as it is");
            meta.dims = Some((4000, 3000));
            assert_eq!(preview_wanted(&meta), Some((4000, Some((4000, 3000)))));
            meta.dims = Some((20_000, 20_000));
            assert_eq!(preview_wanted(&meta), None, "past the most pixels kept");
        }
    }
}
