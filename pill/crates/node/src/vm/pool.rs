//! The warm pool's first layer: VM overlays made ahead of time.
//!
//! A VM's shares are bound when its VMM starts, so a whole VM is never
//! booted ahead for a thread it does not yet belong to: that would hand one
//! thread's VM another's folder. What can be made ahead without isolating
//! anything less is the VM's own blank disk. Where this machine has
//! `mkfs.ext4` (or `mke2fs`), one ext4 template is formatted once in
//! `<node data>/vm/pool/` (owner only), and a few copies of it (`min(2,
//! VMs at once)`) are kept ready: cloned copy-on-write (APFS `clonefile` on
//! macOS, the `FICLONE` ioctl on Linux), or copied sparse where the disk
//! cannot clone. A new VM takes one for its `overlay.img`, so the guest's
//! init finds a filesystem and skips `mkfs.ext4` on its first boot.
//!
//! With no formatter (Windows has none, nor a Mac without e2fsprogs), or none
//! ready, the overlay is written from the one the guest image carries
//! ([`write_packed`]): an empty filesystem is a few dozen blocks, so none is
//! made ahead. An image that carries none leaves a VM a blank sparse overlay,
//! which its guest formats.
//!
//! Every file is made beside its final name (`.part`), never through a
//! link, owner-only, and renamed into place whole.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, RwLock};

use super::driver::find_program;
use super::image::{OVERLAY_BYTES, new_sparse_file};

/// The most overlays kept ready (fewer where fewer VMs may run at once).
pub const POOL_MOST: usize = 2;

/// The formatted, never-booted overlay copies are cloned from, named for
/// how it was made (this layout's version, the overlay's size): one made by
/// a node that formatted otherwise is never reused, and goes.
fn template_name() -> String {
    format!("template-v1-{}g.img", OVERLAY_BYTES >> 30)
}
const READY: &str = "ready-";
const READY_EXT: &str = ".img";

/// How long formatting the template may take.
const FORMAT_WITHIN: std::time::Duration = std::time::Duration::from_secs(60);

/// The filesystem label the guest's init looks for no further than "a
/// filesystem is there" (`blkid`), the same one it gives a blank overlay.
pub const LABEL: &str = "pill-overlay";

/// `mkfs.ext4` or `mke2fs` on this machine: `PILL_MKE2FS` names one, else
/// next to this program, on `PATH`, or in the usual system folders.
pub fn find_formatter() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("PILL_MKE2FS").filter(|v| !v.is_empty()) {
        let named = PathBuf::from(named);
        return named.is_file().then_some(named);
    }
    find_program("mkfs.ext4", None).or_else(|| find_program("mke2fs", None)).or_else(|| {
        ["/sbin/mkfs.ext4", "/usr/sbin/mkfs.ext4", "/sbin/mke2fs", "/usr/sbin/mke2fs", "/opt/homebrew/opt/e2fsprogs/sbin/mkfs.ext4", "/usr/local/opt/e2fsprogs/sbin/mkfs.ext4"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
    })
}

/// How an overlay was made from the template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    /// Copy-on-write: no data copied at all.
    Cloned,
    /// Only the template's written extents copied; its holes stay holes.
    Sparse,
}

pub struct OverlayPool {
    dir: PathBuf,
    target: AtomicUsize,
    formatter: RwLock<Option<PathBuf>>,
    /// Held while a file comes into or leaves the pool, and while it is
    /// drained: nothing made for a pool that was drained meanwhile lands.
    lock: Mutex<()>,
    filling: AtomicBool,
    /// Moved on by every drain: a fill that began before one stops.
    generation: AtomicU64,
    /// The template this machine formats cannot be used (a filesystem the
    /// guest's kernel would not mount, or a disk that cannot keep it
    /// sparse): the pool keeps nothing until its formatter changes.
    disabled: AtomicBool,
}

/// Clears the fill flag however the fill ends, a panic included.
struct Filling<'a>(&'a AtomicBool);

impl Drop for Filling<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl OverlayPool {
    /// The pool of the node whose folder is `data`, with this machine's
    /// formatter, keeping none ready until told how many.
    pub fn new(data: &Path) -> Self {
        Self::with_formatter(data, find_formatter())
    }

    pub fn with_formatter(data: &Path, formatter: Option<PathBuf>) -> Self {
        Self {
            dir: data.join("vm").join("pool"),
            target: AtomicUsize::new(0),
            formatter: RwLock::new(formatter),
            lock: Mutex::new(()),
            filling: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            disabled: AtomicBool::new(false),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The formatter used from now on (None: the pool keeps nothing). The
    /// template made with another goes.
    pub fn set_formatter(&self, formatter: Option<PathBuf>) {
        let mut now = self.formatter.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *now != formatter {
            *now = formatter;
            drop(now);
            self.disabled.store(false, Ordering::SeqCst);
            self.drain();
        }
    }

    pub fn formatter(&self) -> Option<PathBuf> {
        self.formatter.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// How many overlays to keep ready.
    pub fn set_target(&self, n: usize) {
        self.target.store(n.min(POOL_MOST), Ordering::SeqCst);
    }

    pub fn target(&self) -> usize {
        self.target.load(Ordering::SeqCst)
    }

    /// Whether there is anything to make: fewer ready than wanted, and a
    /// formatter to make them with.
    pub fn wants(&self) -> bool {
        self.target() > self.ready() && self.formatter().is_some() && !self.disabled()
    }

    /// Whether the template this machine formats was found unusable.
    pub fn disabled(&self) -> bool {
        self.disabled.load(Ordering::SeqCst)
    }

    fn ready_files(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(READY) && n.ends_with(READY_EXT)))
            // A regular file only: never a link planted in the pool.
            .filter(|e| std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.file_type().is_file()))
            .map(|e| e.path())
            .collect();
        files.sort();
        files
    }

    /// Overlays ready now.
    pub fn ready(&self) -> usize {
        self.ready_files().len()
    }

    /// Moves a ready overlay to `dest` (which must not exist yet), if there
    /// is one. Whether one was.
    pub fn take_into(&self, dest: &Path) -> bool {
        let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if std::fs::symlink_metadata(dest).is_ok() {
            return false;
        }
        for file in self.ready_files() {
            match std::fs::rename(&file, dest) {
                Ok(()) => return true,
                Err(err) => tracing::debug!(file = %file.display(), error = %err, "a ready overlay could not be taken"),
            }
        }
        false
    }

    /// Makes overlays until as many are ready as wanted, on this thread
    /// (it formats and copies: run it where blocking is allowed). One fill
    /// at a time; a drain meanwhile stops it. How many it made.
    pub fn fill(&self) -> usize {
        if self.disabled() || self.filling.swap(true, Ordering::SeqCst) {
            return 0;
        }
        let _filling = Filling(&self.filling);
        self.sweep();
        self.fill_now()
    }

    /// Removes what an earlier fill left part made (a node killed during
    /// one), and templates made another way. Links are removed, never
    /// followed.
    fn sweep(&self) {
        let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !std::fs::symlink_metadata(&self.dir).is_ok_and(|m| m.file_type().is_dir()) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        let template = template_name();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let left = (name.starts_with('.') && name.ends_with(".part")) || (name.starts_with("template") && name != template);
            if left {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    fn fill_now(&self) -> usize {
        let generation = self.generation.load(Ordering::SeqCst);
        let mut made = 0;
        while self.target() > self.ready() {
            let Some(template) = self.template(generation) else { break };
            let part = self.dir.join(format!(".{READY}{}.part", uuid::Uuid::new_v4().simple()));
            match copy_overlay(&template, &part) {
                Ok(how) => tracing::debug!(how = ?how, "an overlay was made ready"),
                Err(err) => {
                    let _ = std::fs::remove_file(&part);
                    tracing::info!(error = %err, "an overlay could not be made ready: new VMs format their own");
                    break;
                }
            }
            let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if self.generation.load(Ordering::SeqCst) != generation {
                let _ = std::fs::remove_file(&part);
                break;
            }
            let ready = self.dir.join(format!("{READY}{}{READY_EXT}", uuid::Uuid::new_v4().simple()));
            if let Err(err) = std::fs::rename(&part, &ready) {
                let _ = std::fs::remove_file(&part);
                tracing::info!(error = %err, "a ready overlay could not be put in place");
                break;
            }
            made += 1;
        }
        made
    }

    /// The formatted template, made once (None: no formatter, or it
    /// failed).
    fn template(&self, generation: u64) -> Option<PathBuf> {
        let template = self.dir.join(template_name());
        if std::fs::symlink_metadata(&template).is_ok_and(|m| m.file_type().is_file()) {
            return Some(template);
        }
        let formatter = self.formatter()?;
        if let Err(err) = make_private_dir(&self.dir) {
            tracing::info!(dir = %self.dir.display(), error = %err, "the overlay pool's folder could not be made");
            return None;
        }
        let part = self.dir.join(format!(".{}.{}.part", template_name(), uuid::Uuid::new_v4().simple()));
        let formatted = new_sparse_file(&part).and_then(|file| file.set_len(OVERLAY_BYTES)).map_err(|err| err.to_string()).and_then(|()| format(&formatter, &part));
        if let Err(why) = formatted {
            let _ = std::fs::remove_file(&part);
            tracing::info!(formatter = %formatter.display(), why, "the overlay template could not be formatted: new VMs format their own");
            return None;
        }
        // Formatted: only kept if the guest's kernel would mount it read and
        // write, and the disk keeps it sparse. Otherwise the pool keeps
        // nothing for this run, said once.
        if let Err(why) = usable_template(&part) {
            let _ = std::fs::remove_file(&part);
            self.disabled.store(true, Ordering::SeqCst);
            tracing::info!(formatter = %formatter.display(), why, "the overlay template this machine formats cannot be used: the warm pool is off, and new VMs format their own");
            return None;
        }
        let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.generation.load(Ordering::SeqCst) != generation {
            let _ = std::fs::remove_file(&part);
            return None;
        }
        std::fs::rename(&part, &template).ok().map(|()| template)
    }

    /// Removes every overlay ready and the template: the VM was turned off,
    /// or every VM stopped. A fill under way stops.
    pub fn drain(&self) {
        let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.generation.fetch_add(1, Ordering::SeqCst);
        match std::fs::symlink_metadata(&self.dir) {
            Ok(meta) if meta.file_type().is_dir() => {
                if let Err(err) = std::fs::remove_dir_all(&self.dir) {
                    tracing::warn!(dir = %self.dir.display(), error = %err, "the overlay pool could not be removed");
                }
            }
            // Never followed: a link where the pool was goes, not what it
            // points at.
            Ok(_) => {
                let _ = std::fs::remove_file(&self.dir);
            }
            Err(_) => {}
        }
    }
}

/// Makes `dir` (owner only), refusing a link in its place.
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir)?;
        let meta = std::fs::symlink_metadata(dir)?;
        if !meta.file_type().is_dir() {
            return Err(std::io::Error::other(format!("{} is not a folder", dir.display())));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        OsStorage.ensure_dir_private(dir)
    }
}

fn open_no_follow(path: &Path) -> std::io::Result<std::fs::File> {
    pill_platform::sealed_root::open_no_follow(std::fs::OpenOptions::new().read(true), path, false)
}

/// Formats `file` ext4, labelled as the guest's init labels a blank overlay,
/// without writing its inode tables or journal out in full (the guest's
/// kernel does that lazily), so it stays sparse.
fn format(formatter: &Path, file: &Path) -> Result<(), String> {
    let mut command = std::process::Command::new(formatter);
    command
        .args(["-q", "-F", "-t", "ext4", "-L", LABEL, "-E", "lazy_itable_init=1,lazy_journal_init=1"])
        .arg(file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = crate::process::spawn_std(&mut command)
        .map_err(|err| format!("it did not run: {err}"))?;
    let until = std::time::Instant::now() + FORMAT_WITHIN;
    let mut backoff = super::driver::Backoff::new();
    loop {
        match child.try_wait().map_err(|err| err.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => {
                let mut said = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut stderr, &mut said);
                }
                return Err(format!("it exited {status}: {}", said.trim()));
            }
            None if std::time::Instant::now() >= until => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("it did not finish in time".into());
            }
            None => std::thread::sleep(backoff.delay()),
        }
    }
}

/// Where an ext4 superblock starts, and its fields this reads.
const SUPERBLOCK_AT: u64 = 1024;
const S_MAGIC: usize = 0x38;
const S_FEATURE_INCOMPAT: usize = 0x60;
const S_FEATURE_RO_COMPAT: usize = 0x64;
const EXT4_MAGIC: u16 = 0xEF53;

/// The `incompat` features (Linux `fs/ext4/ext4.h`) the guest's kernel
/// (6.18, `crates/node/vm/image/kernel`) mounts read and write: filetype,
/// meta_bg, extents, 64bit, mmp, flex_bg, ea_inode, csum_seed, largedir,
/// inline_data. Not: compression, recover (a fresh filesystem needs none),
/// journal_dev, dirdata, encrypt (no `CONFIG_FS_ENCRYPTION`), casefold, or
/// any bit the kernel does not know.
pub const INCOMPAT_OK: u32 = 0x0002 | 0x0010 | 0x0040 | 0x0080 | 0x0100 | 0x0200 | 0x0400 | 0x2000 | 0x4000 | 0x8000;

/// The `ro_compat` features it mounts read and write: sparse_super,
/// large_file, huge_file, gdt_csum, dir_nlink, extra_isize, bigalloc,
/// metadata_csum, orphan_present. Not: quota and project (no
/// `CONFIG_QUOTA`: read only), readonly, verity, has_snapshot, replica,
/// shared_blocks, btree_dir, or any bit the kernel does not know.
pub const RO_COMPAT_OK: u32 = 0x0001 | 0x0002 | 0x0008 | 0x0010 | 0x0020 | 0x0040 | 0x0200 | 0x0400 | 0x1_0000;

/// Whether `superblock` (the 1024 bytes at offset 1024) is an ext4
/// filesystem the guest's kernel mounts read and write, or why not.
pub fn ext4_mountable(superblock: &[u8]) -> Result<(), String> {
    let u16_at = |at: usize| superblock.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |at: usize| superblock.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (Some(magic), Some(incompat), Some(ro_compat)) = (u16_at(S_MAGIC), u32_at(S_FEATURE_INCOMPAT), u32_at(S_FEATURE_RO_COMPAT)) else {
        return Err("its superblock is cut short".into());
    };
    if magic != EXT4_MAGIC {
        return Err(format!("it is not ext4 (magic {magic:#06x})"));
    }
    let incompat_other = incompat & !INCOMPAT_OK;
    if incompat_other != 0 {
        return Err(format!("it has incompatible features the guest's kernel does not mount ({incompat_other:#x})"));
    }
    let ro_other = ro_compat & !RO_COMPAT_OK;
    if ro_other != 0 {
        return Err(format!("it has features the guest's kernel mounts read only, or not at all ({ro_other:#x})"));
    }
    Ok(())
}

/// Whether a template just formatted may be kept: a filesystem the guest
/// mounts read and write ([`ext4_mountable`]), on a disk that keeps it
/// sparse (a disk that cannot, such as FAT or exFAT, would hold all 16 GB of
/// it, and of every copy).
fn usable_template(path: &Path) -> Result<(), String> {
    let file = open_no_follow(path).map_err(|err| err.to_string())?;
    let mut superblock = vec![0u8; 1024];
    offset_io::read_exact(&file, &mut superblock, SUPERBLOCK_AT).map_err(|err| format!("its superblock could not be read: {err}"))?;
    ext4_mountable(&superblock)?;
    let taken = pill_platform::storage::allocated_bytes(&file).map_err(|err| format!("how much of the disk it takes: {err}"))?;
    if taken >= OVERLAY_BYTES / 2 {
        return Err(format!("this disk does not keep it sparse ({} MB of it written)", taken >> 20));
    }
    Ok(())
}

/// The blocks a packed overlay is made of.
const PACKED_BLOCK: usize = 4096;
/// The most a packed overlay may unpack to (one is about 200 KB).
const PACKED_MOST: u64 = 16 << 20;
const S_BLOCKS_COUNT_LO: usize = 0x04;
const S_BLOCKS_COUNT_HI: usize = 0x150;
const S_LOG_BLOCK_SIZE: usize = 0x18;

/// The blocks of `packed`, an image's formatted and never-booted overlay, each
/// with where it goes. As `build.sh` packs it: base64 of zlib of every 4 KiB
/// block that is not all zeros, in order, each after its number (a
/// little-endian `u32`). Refused unless it is whole, and a filesystem of this
/// node's overlay size that the guest's kernel mounts read and write: a guest
/// given any other would not format it, and would not start.
fn unpack_overlay(packed: &str) -> Result<Vec<(u64, Vec<u8>)>, String> {
    use base64::Engine;
    use std::io::Read;
    let zlib = base64::engine::general_purpose::STANDARD.decode(packed).map_err(|err| err.to_string())?;
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(&zlib[..]).take(PACKED_MOST + 1).read_to_end(&mut raw).map_err(|err| err.to_string())?;
    if raw.len() as u64 > PACKED_MOST {
        return Err(format!("it unpacks to more than {} MB", PACKED_MOST >> 20));
    }
    let (records, rest) = raw.as_chunks::<{ 4 + PACKED_BLOCK }>();
    if !rest.is_empty() {
        return Err("it is cut short".into());
    }
    let mut blocks: Vec<(u64, Vec<u8>)> = Vec::with_capacity(records.len());
    for record in records {
        let (number, block) = record.split_at(4);
        let at = u64::from(u32::from_le_bytes([number[0], number[1], number[2], number[3]])) * PACKED_BLOCK as u64;
        if at >= OVERLAY_BYTES || blocks.last().is_some_and(|(before, _)| *before >= at) {
            return Err("its blocks are out of order, or past the overlay's end".into());
        }
        blocks.push((at, block.to_vec()));
    }
    let Some((0, first)) = blocks.first() else { return Err("it has no superblock".into()) };
    let superblock = &first[SUPERBLOCK_AT as usize..][..1024];
    ext4_mountable(superblock)?;
    let u32_at = |at: usize| u32::from_le_bytes([superblock[at], superblock[at + 1], superblock[at + 2], superblock[at + 3]]);
    // Both halves, whether or not it has the 64bit feature: so the guest's
    // kernel counts them (`ext4_blocks_count`).
    let count = (u64::from(u32_at(S_BLOCKS_COUNT_HI)) << 32) | u64::from(u32_at(S_BLOCKS_COUNT_LO));
    let bytes = 1024u64.checked_shl(u32_at(S_LOG_BLOCK_SIZE)).and_then(|size| size.checked_mul(count));
    if bytes != Some(OVERLAY_BYTES) {
        return Err(format!("its filesystem is not {} GB", OVERLAY_BYTES >> 30));
    }
    Ok(blocks)
}

/// Writes the overlay `packed` in a guest image ([`unpack_overlay`]) to `dest`,
/// which must not exist yet: made beside it and renamed into place whole, and
/// as sparse as a blank one but for its few blocks.
pub fn write_packed(packed: &str, dest: &Path) -> Result<(), String> {
    let blocks = unpack_overlay(packed)?;
    let part = dest.with_extension("part");
    // What a node stopped part way left.
    let _ = std::fs::remove_file(&part);
    let written = new_sparse_file(&part).and_then(|file| {
        file.set_len(OVERLAY_BYTES)?;
        for (at, block) in &blocks {
            offset_io::write_all(&file, block, *at)?;
        }
        file.sync_all()
    });
    written.and_then(|()| std::fs::rename(&part, dest)).map_err(|err| {
        let _ = std::fs::remove_file(&part);
        err.to_string()
    })
}

/// Copies `template` to `part` (a new file): copy-on-write where the disk
/// can, else only its written extents.
pub fn copy_overlay(template: &Path, part: &Path) -> std::io::Result<Copied> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let src = std::ffi::CString::new(template.as_os_str().as_bytes())?;
        let dst = std::ffi::CString::new(part.as_os_str().as_bytes())?;
        // CLONE_NOFOLLOW: a link is never cloned through.
        // SAFETY: clonefile(2) on two NUL-terminated paths.
        if unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0x0001) } == 0 {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(part, std::fs::Permissions::from_mode(0o600))?;
            return Ok(Copied::Cloned);
        }
    }
    let src = open_no_follow(template)?;
    let dst = new_sparse_file(part)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: the FICLONE ioctl between two descriptors this function
        // owns.
        if unsafe { libc::ioctl(dst.as_raw_fd(), libc::FICLONE, src.as_raw_fd()) } == 0 {
            return Ok(Copied::Cloned);
        }
    }
    copy_sparse(&src, &dst)?;
    Ok(Copied::Sparse)
}

/// Copies what `src` holds into `dst`, its holes left holes: its data
/// extents (`SEEK_DATA`/`SEEK_HOLE`), or where the system cannot say, every
/// block that is not all zeros.
fn copy_sparse(src: &std::fs::File, dst: &std::fs::File) -> std::io::Result<()> {
    let len = src.metadata()?.len();
    dst.set_len(len)?;
    match extents(src, len) {
        Some(extents) => {
            for (start, end) in extents {
                copy_range(src, dst, start, end, false)?;
            }
        }
        None => copy_range(src, dst, 0, len, true)?,
    }
    dst.sync_all()
}

/// The data extents of `file`, or None where the system does not say.
#[cfg(unix)]
fn extents(file: &std::fs::File, len: u64) -> Option<Vec<(u64, u64)>> {
    use std::os::fd::AsRawFd;
    let fd = file.as_raw_fd();
    let mut found = Vec::new();
    let mut at: i64 = 0;
    while (at as u64) < len {
        // SAFETY: lseek(2) on a descriptor this function borrows.
        let data = unsafe { libc::lseek(fd, at as libc::off_t, libc::SEEK_DATA) };
        if data < 0 {
            let err = std::io::Error::last_os_error();
            // ENXIO: no data past `at`.
            if err.raw_os_error() == Some(libc::ENXIO) {
                break;
            }
            return None;
        }
        // SAFETY: as above.
        let hole = unsafe { libc::lseek(fd, data, libc::SEEK_HOLE) };
        if hole < 0 {
            return None;
        }
        let end = (hole as u64).min(len);
        found.push((data as u64, end));
        at = hole;
    }
    Some(found)
}

#[cfg(not(unix))]
fn extents(_file: &std::fs::File, _len: u64) -> Option<Vec<(u64, u64)>> {
    None
}

fn copy_range(src: &std::fs::File, dst: &std::fs::File, start: u64, end: u64, skip_zeros: bool) -> std::io::Result<()> {
    let mut buf = vec![0u8; 1 << 20];
    let mut at = start;
    while at < end {
        let want = ((end - at) as usize).min(buf.len());
        let n = offset_io::read(src, &mut buf[..want], at)?;
        if n == 0 {
            break;
        }
        if !(skip_zeros && buf[..n].iter().all(|b| *b == 0)) {
            offset_io::write_all(dst, &buf[..n], at)?;
        }
        at += n as u64;
    }
    Ok(())
}

/// Reads and writes at an offset: `pread`/`pwrite` on Unix; on Windows
/// `seek_read`/`seek_write`, which move the file's cursor too (nothing here
/// reads or writes through the cursor).
mod offset_io {
    use std::fs::File;
    use std::io;

    #[cfg(unix)]
    pub fn read(file: &File, buf: &mut [u8], at: u64) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(file, buf, at)
    }

    #[cfg(windows)]
    pub fn read(file: &File, buf: &mut [u8], at: u64) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_read(file, buf, at)
    }

    #[cfg(unix)]
    pub fn read_exact(file: &File, buf: &mut [u8], at: u64) -> io::Result<()> {
        std::os::unix::fs::FileExt::read_exact_at(file, buf, at)
    }

    #[cfg(windows)]
    pub fn read_exact(file: &File, mut buf: &mut [u8], mut at: u64) -> io::Result<()> {
        while !buf.is_empty() {
            match read(file, buf, at) {
                Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "failed to fill whole buffer")),
                Ok(n) => {
                    buf = &mut buf[n..];
                    at += n as u64;
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    #[cfg(unix)]
    pub fn write_all(file: &File, buf: &[u8], at: u64) -> io::Result<()> {
        std::os::unix::fs::FileExt::write_all_at(file, buf, at)
    }

    #[cfg(windows)]
    pub fn write_all(file: &File, mut buf: &[u8], mut at: u64) -> io::Result<()> {
        while !buf.is_empty() {
            match std::os::windows::fs::FileExt::seek_write(file, buf, at) {
                Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "failed to write whole buffer")),
                Ok(n) => {
                    buf = &buf[n..];
                    at += n as u64;
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

/// The smallest packed overlay a node takes.
#[cfg(test)]
pub(super) fn packed_for_tests() -> String {
    tests::packed(&[(0, tests::first_block(tests::WHOLE))])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-vm-pool-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A formatter that only stamps the file (at its start and 1 GB in), as
    /// a filesystem's superblocks would be, so what a copy keeps is seen.
    #[cfg(unix)]
    fn fake_formatter(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-mkfs");
        // An ext4 superblock's magic (0xEF53, little-endian, at 1024 + 0x38)
        // and no features: what the template's check reads.
        let body = "#!/bin/sh\nfor f; do :; done\nprintf 'pill-ext4' | dd of=\"$f\" conv=notrunc 2>/dev/null\nprintf '\\123\\357' | dd of=\"$f\" bs=1 seek=1080 conv=notrunc 2>/dev/null\nprintf 'backup' | dd of=\"$f\" bs=1 seek=1073741824 conv=notrunc 2>/dev/null\necho \"$@\" >> \"$(dirname \"$0\")/formatted\"\n";
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Wait out another test's fork holding it open ("text file busy").
        for _ in 0..500 {
            match std::process::Command::new(&path).arg(dir.join("probe")).output() {
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(10)),
                _ => break,
            }
        }
        let _ = std::fs::remove_file(dir.join("probe"));
        let _ = std::fs::remove_file(dir.join("formatted"));
        path
    }

    #[cfg(unix)]
    #[test]
    fn a_pool_formats_once_keeps_copies_ready_and_hands_one_over_whole() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = scratch();
        let data = dir.join("data");
        let pool = OverlayPool::with_formatter(&data, Some(fake_formatter(&dir)));
        assert_eq!(pool.fill(), 0, "none wanted yet");
        pool.set_target(5);
        assert_eq!(pool.target(), POOL_MOST, "never more than the most");
        assert_eq!(pool.fill(), 2);
        assert_eq!(pool.ready(), 2);
        assert!(!pool.wants());
        // Formatted once, with the guest's label and lazily.
        let formatted = std::fs::read_to_string(dir.join("formatted")).unwrap();
        assert_eq!(formatted.lines().count(), 1, "{formatted}");
        assert!(formatted.contains("-L pill-overlay") && formatted.contains("lazy_itable_init=1"), "{formatted}");
        // Owner only.
        assert_eq!(std::fs::metadata(pool.dir()).unwrap().permissions().mode() & 0o777, 0o700);
        // Taken: a whole, formatted overlay of the full size, still sparse.
        let instance = dir.join("instance");
        std::fs::create_dir_all(&instance).unwrap();
        let overlay = instance.join("overlay.img");
        assert!(pool.take_into(&overlay));
        let meta = std::fs::metadata(&overlay).unwrap();
        assert_eq!(meta.len(), OVERLAY_BYTES);
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert!(meta.blocks() * 512 < 64 << 20, "the overlay takes almost nothing on disk");
        let mut head = [0u8; 9];
        std::os::unix::fs::FileExt::read_exact_at(&std::fs::File::open(&overlay).unwrap(), &mut head, 0).unwrap();
        assert_eq!(&head, b"pill-ext4");
        let mut backup = [0u8; 6];
        std::os::unix::fs::FileExt::read_exact_at(&std::fs::File::open(&overlay).unwrap(), &mut backup, 1 << 30).unwrap();
        assert_eq!(&backup, b"backup");
        // Never over a file already there.
        assert!(!pool.take_into(&overlay));
        assert_eq!(pool.ready(), 1);
        // Topped up from the same template.
        assert!(pool.wants());
        assert_eq!(pool.fill(), 1);
        assert_eq!(std::fs::read_to_string(dir.join("formatted")).unwrap().lines().count(), 1);
        // Drained: nothing left, and nothing handed over.
        pool.drain();
        assert!(!pool.dir().exists());
        assert!(!pool.take_into(&instance.join("other.img")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_no_formatter_the_pool_keeps_nothing() {
        let dir = scratch();
        let pool = OverlayPool::with_formatter(&dir.join("data"), None);
        pool.set_target(2);
        assert!(!pool.wants());
        assert_eq!(pool.fill(), 0);
        assert!(!pool.take_into(&dir.join("overlay.img")));
        // A formatter that fails: nothing ready either, and nothing left.
        let pool = OverlayPool::with_formatter(&dir.join("data"), Some(PathBuf::from("/bin/false")));
        pool.set_target(2);
        assert_eq!(pool.fill(), 0);
        assert_eq!(pool.ready(), 0);
        let left: Vec<_> = std::fs::read_dir(pool.dir()).map(|d| d.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_planted_in_the_pool_is_never_handed_over_or_followed() {
        let dir = scratch();
        let data = dir.join("data");
        let pool = OverlayPool::with_formatter(&data, Some(fake_formatter(&dir)));
        make_private_dir(pool.dir()).unwrap();
        let secret = dir.join("secret");
        std::fs::write(&secret, b"the machine's").unwrap();
        std::os::unix::fs::symlink(&secret, pool.dir().join(format!("{READY}planted{READY_EXT}"))).unwrap();
        assert_eq!(pool.ready(), 0);
        assert!(!pool.take_into(&dir.join("overlay.img")));
        // A link as the template is not used either: a real one is made.
        std::os::unix::fs::symlink(&secret, pool.dir().join(template_name())).unwrap();
        pool.set_target(1);
        assert_eq!(pool.fill(), 1, "a real template takes the link's place");
        assert!(std::fs::symlink_metadata(pool.dir().join(template_name())).unwrap().file_type().is_file());
        assert_eq!(std::fs::read(&secret).unwrap(), b"the machine's", "never written through the link");
        // A link where the pool's folder is: drained without following it.
        pool.drain();
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("keep"), b"x").unwrap();
        std::fs::create_dir_all(pool.dir().parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, pool.dir()).unwrap();
        assert_eq!(pool.fill(), 0);
        pool.drain();
        assert!(elsewhere.join("keep").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sparse_copy_keeps_what_was_written_and_its_holes() {
        let dir = scratch();
        let src = dir.join("src");
        {
            let file = new_sparse_file(&src).unwrap();
            file.set_len(256 << 20).unwrap();
            offset_io::write_all(&file, b"start", 0).unwrap();
            offset_io::write_all(&file, b"middle", 128 << 20).unwrap();
        }
        let dst = dir.join("dst");
        copy_sparse(&std::fs::File::open(&src).unwrap(), &new_sparse_file(&dst).unwrap()).unwrap();
        let read = |at: u64, n: usize| {
            let mut buf = vec![0u8; n];
            offset_io::read_exact(&std::fs::File::open(&dst).unwrap(), &mut buf, at).unwrap();
            buf
        };
        assert_eq!(std::fs::metadata(&dst).unwrap().len(), 256 << 20);
        assert_eq!(read(0, 5), b"start");
        assert_eq!(read(128 << 20, 6), b"middle");
        assert_eq!(read(64 << 20, 4), [0, 0, 0, 0]);
        let taken = pill_platform::storage::allocated_bytes(&std::fs::File::open(&dst).unwrap()).unwrap();
        assert!(taken < 32 << 20, "holes stay holes: {taken} bytes");
        // copy_overlay too, whichever way this disk copies.
        let part = dir.join("part");
        let how = copy_overlay(&src, &part).unwrap();
        assert!(matches!(how, Copied::Cloned | Copied::Sparse));
        let mut head = [0u8; 5];
        offset_io::read_exact(&std::fs::File::open(&part).unwrap(), &mut head, 0).unwrap();
        assert_eq!(&head, b"start");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `blocks` packed as `build.sh` packs them.
    pub(super) fn packed(blocks: &[(u32, Vec<u8>)]) -> String {
        use base64::Engine;
        use std::io::Write;
        let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        for (number, block) in blocks {
            zlib.write_all(&number.to_le_bytes()).unwrap();
            zlib.write_all(block).unwrap();
        }
        base64::engine::general_purpose::STANDARD.encode(zlib.finish().unwrap())
    }

    /// The first block of a filesystem of `blocks` 4 KiB blocks.
    pub(super) fn first_block(blocks: u32) -> Vec<u8> {
        let mut block = vec![0u8; PACKED_BLOCK];
        block[1024..2048].copy_from_slice(&superblock(EXT4_MAGIC, 0x0002 | 0x0040, 0x0001));
        block[1024 + S_BLOCKS_COUNT_LO..][..4].copy_from_slice(&blocks.to_le_bytes());
        block[1024 + S_LOG_BLOCK_SIZE..][..4].copy_from_slice(&2u32.to_le_bytes());
        block
    }

    pub(super) const WHOLE: u32 = (OVERLAY_BYTES / PACKED_BLOCK as u64) as u32;

    #[test]
    fn a_packed_overlay_is_written_whole_and_sparse() {
        let dir = scratch();
        let dest = dir.join("overlay.img");
        // What a node stopped part way left is no hindrance.
        std::fs::write(dir.join("overlay.part"), b"half").unwrap();
        write_packed(&packed(&[(0, first_block(WHOLE)), (WHOLE - 1, vec![7; PACKED_BLOCK])]), &dest).unwrap();
        let file = std::fs::File::open(&dest).unwrap();
        assert_eq!(file.metadata().unwrap().len(), OVERLAY_BYTES);
        let mut block = vec![0u8; PACKED_BLOCK];
        offset_io::read_exact(&file, &mut block, 0).unwrap();
        assert_eq!(block, first_block(WHOLE));
        offset_io::read_exact(&file, &mut block, OVERLAY_BYTES - PACKED_BLOCK as u64).unwrap();
        assert_eq!(block, vec![7; PACKED_BLOCK]);
        let taken = pill_platform::storage::allocated_bytes(&file).unwrap();
        assert!(taken < 1 << 20, "{taken} bytes on disk");
        drop(file);
        {
            use pill_platform::storage::{OsStorage, PrivateStorage};
            OsStorage.check_private(&dest).unwrap();
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing beside it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A guest formats a blank overlay and no other: one it could not mount
    /// must never be written.
    #[test]
    fn a_packed_overlay_the_guest_could_not_use_is_refused() {
        let dir = scratch();
        let whole = first_block(WHOLE);
        let mut unknown = whole.clone();
        unknown[1024 + S_FEATURE_INCOMPAT + 3] = 0x80;
        // The right size by the low half of its block count alone.
        let mut high = whole.clone();
        high[1024 + S_BLOCKS_COUNT_HI] = 1;
        let mut high_64bit = high.clone();
        high_64bit[1024 + S_FEATURE_INCOMPAT] |= 0x80;
        let short = {
            use base64::Engine;
            use std::io::Write;
            let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            zlib.write_all(&0u32.to_le_bytes()).and_then(|()| zlib.write_all(&whole[..4000])).unwrap();
            base64::engine::general_purpose::STANDARD.encode(zlib.finish().unwrap())
        };
        let many: Vec<_> = std::iter::once((0, whole.clone())).chain((1..5000).map(|n| (n, vec![0; PACKED_BLOCK]))).collect();
        for (what, packed, why) in [
            ("no base64", "not base64!".to_owned(), "nvalid"),
            ("nothing", packed(&[]), "no superblock"),
            ("no first block", packed(&[(1, whole.clone())]), "no superblock"),
            ("a block cut short", short, "cut short"),
            ("a block twice", packed(&[(0, whole.clone()), (0, whole.clone())]), "out of order"),
            ("a block past its end", packed(&[(0, whole.clone()), (WHOLE, whole.clone())]), "past the overlay's end"),
            ("no ext4", packed(&[(0, vec![1; PACKED_BLOCK])]), "not ext4"),
            ("a feature the kernel lacks", packed(&[(0, unknown)]), "incompatible"),
            ("a filesystem larger than the disk", packed(&[(0, first_block(WHOLE * 2))]), "not 16 GB"),
            ("a 64-bit one larger still", packed(&[(0, high_64bit)]), "not 16 GB"),
            ("the same, not said to be 64-bit", packed(&[(0, high)]), "not 16 GB"),
            ("a smaller one", packed(&[(0, first_block(WHOLE / 2))]), "not 16 GB"),
            ("far too much", packed(&many), "more than 16 MB"),
        ] {
            let said = write_packed(&packed, &dir.join("overlay.img")).unwrap_err();
            assert!(said.contains(why), "{what}: {said}");
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `build.sh`'s own block, run here: what it packs is a clean filesystem
    /// this node takes, the same each time. Skipped, by name, with no e2fsprogs
    /// new enough.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_overlay_an_image_is_built_with_unpacks_to_a_clean_filesystem() {
        let script = include_str!("../../vm/image/build.sh");
        let block = script.split_once("# --- overlay_template: begin").and_then(|(_, rest)| rest.split_once("# --- overlay_template: end")).expect("build.sh has the block").0;
        let block = block.split_once('\n').unwrap().1;
        let dir = scratch();
        let build = || {
            let out = std::process::Command::new("bash").args(["-euo", "pipefail", "-c", &format!("{block}\nprintf %s \"$overlay_template\"")]).env("work", &dir).env("SOURCE_DATE_EPOCH", "1700000000").output().unwrap();
            out.status.success().then(|| String::from_utf8(out.stdout).unwrap()).ok_or_else(|| String::from_utf8_lossy(&out.stderr).into_owned())
        };
        let packed = match build() {
            Ok(packed) => packed,
            Err(why) if find_formatter().is_none() || why.contains("assume_storage_prezeroed") => return eprintln!("skipped: no mkfs.ext4 1.47 or later here: {why}"),
            Err(why) => panic!("{why}"),
        };
        assert_eq!(build().unwrap(), packed, "the same bytes every time");
        assert!(packed.len() < 32 << 10, "it is in a manifest read often: {} bytes", packed.len());
        let dest = dir.join("overlay.img");
        write_packed(&packed, &dest).unwrap();
        let checked = std::process::Command::new("e2fsck").args(["-f", "-n"]).arg(&dest).output().unwrap();
        assert!(checked.status.success(), "{}{}", String::from_utf8_lossy(&checked.stdout), String::from_utf8_lossy(&checked.stderr));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A superblock with ext4's magic and these features.
    fn superblock(magic: u16, incompat: u32, ro_compat: u32) -> Vec<u8> {
        let mut sb = vec![0u8; 1024];
        sb[S_MAGIC..S_MAGIC + 2].copy_from_slice(&magic.to_le_bytes());
        sb[S_FEATURE_INCOMPAT..S_FEATURE_INCOMPAT + 4].copy_from_slice(&incompat.to_le_bytes());
        sb[S_FEATURE_RO_COMPAT..S_FEATURE_RO_COMPAT + 4].copy_from_slice(&ro_compat.to_le_bytes());
        sb
    }

    /// A template is judged by what it holds and by what it takes on disk, on
    /// every system: one as long as an overlay, made as the pool makes them.
    #[test]
    fn a_template_made_sparse_is_kept_and_one_with_no_filesystem_is_not() {
        let dir = scratch();
        let path = dir.join("template");
        let file = new_sparse_file(&path).unwrap();
        file.set_len(OVERLAY_BYTES).unwrap();
        // Closed first, as the pool does: on Windows none other opens it before.
        drop(file);
        let why = usable_template(&path).unwrap_err();
        assert!(why.contains("not ext4"), "{why}");
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        offset_io::write_all(&file, &superblock(EXT4_MAGIC, 0x0002 | 0x0040, 0x0001), SUPERBLOCK_AT).unwrap();
        drop(file);
        usable_template(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_an_ext4_the_guests_kernel_mounts_read_write_is_kept() {
        // What e2fsprogs 1.47's ext4 defaults set: filetype, extents, 64bit,
        // flex_bg, metadata_csum_seed; sparse_super, large_file, huge_file,
        // dir_nlink, extra_isize, metadata_csum.
        let defaults_incompat = 0x0002 | 0x0040 | 0x0080 | 0x0200 | 0x2000;
        let defaults_ro = 0x0001 | 0x0002 | 0x0008 | 0x0020 | 0x0040 | 0x0400;
        assert_eq!(ext4_mountable(&superblock(EXT4_MAGIC, defaults_incompat, defaults_ro)), Ok(()));
        assert_eq!(ext4_mountable(&superblock(EXT4_MAGIC, 0, 0)), Ok(()));
        assert_eq!(ext4_mountable(&superblock(EXT4_MAGIC, INCOMPAT_OK, RO_COMPAT_OK)), Ok(()));
        // Not ext4 at all.
        assert!(ext4_mountable(&superblock(0x1234, 0, 0)).unwrap_err().contains("not ext4"));
        assert!(ext4_mountable(&[0u8; 16]).unwrap_err().contains("cut short"));
        // A feature bit no kernel knows yet, in either set.
        assert!(ext4_mountable(&superblock(EXT4_MAGIC, defaults_incompat | 0x8000_0000, defaults_ro)).unwrap_err().contains("incompatible"));
        assert!(ext4_mountable(&superblock(EXT4_MAGIC, defaults_incompat, defaults_ro | 0x8000_0000)).unwrap_err().contains("read only"));
        // Known, but not for the guest: encrypt, casefold, recover,
        // compression, journal_dev; readonly, verity, quota, project.
        for bit in [0x1_0000, 0x2_0000, 0x0004, 0x0001, 0x0008] {
            assert!(ext4_mountable(&superblock(EXT4_MAGIC, bit, 0)).is_err(), "incompat {bit:#x}");
        }
        for bit in [0x1000, 0x8000, 0x0100, 0x2000] {
            assert!(ext4_mountable(&superblock(EXT4_MAGIC, 0, bit)).is_err(), "ro_compat {bit:#x}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_template_the_guest_could_not_mount_turns_the_pool_off_until_the_formatter_changes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch();
        let data = dir.join("data");
        // Formats "something": no ext4 magic where the superblock is.
        let bad = dir.join("bad-mkfs");
        std::fs::write(&bad, "#!/bin/sh\nfor f; do :; done\nprintf 'not-ext4' | dd of=\"$f\" conv=notrunc 2>/dev/null\n").unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        for _ in 0..500 {
            match std::process::Command::new(&bad).arg(dir.join("probe")).output() {
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(10)),
                _ => break,
            }
        }
        let pool = OverlayPool::with_formatter(&data, Some(bad));
        pool.set_target(2);
        assert_eq!(pool.fill(), 0);
        assert!(pool.disabled());
        assert!(!pool.wants());
        let left: Vec<_> = std::fs::read_dir(pool.dir()).map(|d| d.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
        assert!(left.is_empty(), "the template goes: {left:?}");
        assert_eq!(pool.fill(), 0, "off for this run: not formatted again");
        // Another formatter: tried again.
        pool.set_formatter(Some(fake_formatter(&dir)));
        assert!(!pool.disabled());
        assert_eq!(pool.fill(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn what_a_killed_fill_left_and_an_old_template_are_swept() {
        let dir = scratch();
        let data = dir.join("data");
        let pool = OverlayPool::with_formatter(&data, Some(fake_formatter(&dir)));
        make_private_dir(pool.dir()).unwrap();
        std::fs::write(pool.dir().join(".ready-dead.part"), b"half").unwrap();
        std::fs::write(pool.dir().join(".template-v1-16g.img.dead.part"), b"half").unwrap();
        std::fs::write(pool.dir().join("template.ext4"), b"from an older node").unwrap();
        let outside = dir.join("outside");
        std::fs::write(&outside, b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, pool.dir().join(".planted.part")).unwrap();
        pool.set_target(1);
        assert_eq!(pool.fill(), 1);
        let mut left: Vec<String> = std::fs::read_dir(pool.dir()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(left.contains(&template_name()), "{left:?}");
        assert!(left.iter().any(|n| n.starts_with(READY)), "{left:?}");
        assert_eq!(std::fs::read(&outside).unwrap(), b"keep", "a planted link is removed, never followed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_fill_that_panics_lets_the_next_one_run() {
        let flag = AtomicBool::new(true);
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _filling = Filling(&flag);
            panic!("a fill went wrong");
        }));
        assert!(caught.is_err());
        assert!(!flag.load(Ordering::SeqCst));
    }
}
