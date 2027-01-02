//! A sealed folder: everything opened under it stays under it. No symbolic
//! link, junction, mount point or other reparse point leads out, no hard
//! link or other name reaches Pill's own records and keys (walled
//! identities), and no swap between a check and an open does either.
//!
//! - Unix: a walker from a folder descriptor, a part at a time, never
//!   through a link (`openat`/`O_NOFOLLOW`, [`at`]), and [`FileIdentity`]
//!   from the device and inode.
//! - Windows (W1c): a handle-anchored walker ([`at`]): each part opened with
//!   `NtCreateFile` relative to the folder handle before it, with
//!   `FILE_OPEN_REPARSE_POINT`, and every reparse point the system shows
//!   refused whatever its tag (symbolic links, junctions, mount points, App
//!   Execution aliases; likely also WOF-compressed, deduplicated and ProjFS
//!   files where they show as one, not yet seen live); [`FileIdentity`] from
//!   `FileIdInfo` (the volume's serial number and the 128-bit file id:
//!   NTFS and ReFS only, a FAT, FAT32 or exFAT drive refused as
//!   `Unsupported`); every name checked ([`check_windows_name`]) for
//!   alternate data streams, DOS device names, trailing dots and spaces,
//!   every full path ([`windows_absolute`]) for UNC, device and NT-namespace
//!   forms and drive-relative paths, and every path a caller is given checked
//!   as written ([`check_windows_input`]) before Windows resolves it (which
//!   would drop a `::$DATA` or a trailing dot unseen). A short (8.3) name is
//!   never refused by its look: it reaches the file its long name does,
//!   held by the same identity.
//! - Cloud Files placeholders (OneDrive and other sync engines) are, by
//!   decision, read as plain files: Windows hides their reparse points from
//!   every process that does not opt in
//!   (`RtlSetProcessPlaceholderCompatibilityMode(PHCM_EXPOSE_PLACEHOLDERS)`),
//!   and Pill does not, since opting in would make every OneDrive-backed
//!   Desktop and Documents file unreadable. A placeholder redirects nowhere
//!   (it is the file, its content fetched by the sync engine), so this opens
//!   no way out; reading one may download it.
//!
//! The ceiling on Windows is [`PlatformCapability::Available`] since the
//! adversarial NTFS tests (`tests/windows_ntfs.rs`) passed on a real
//! Windows 11 machine (W1c, live run #4); they stay the proof any change to
//! the walker is held to.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::Path;

use crate::PlatformCapability;

pub mod at;

#[cfg(windows)]
mod windows;

/// What makes a file the same file under any name: the device and inode on
/// Unix; the volume serial number and the 128-bit file id on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileIdentity {
    pub volume: u64,
    pub file: u128,
}

impl FileIdentity {
    /// What the file or folder held open as `file` is.
    pub fn of(file: &File) -> io::Result<FileIdentity> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = file.metadata()?;
            Ok(FileIdentity { volume: meta.dev(), file: u128::from(meta.ino()) })
        }
        #[cfg(windows)]
        {
            windows::identity(file)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = file;
            Err(unsupported())
        }
    }

    /// How many names the file held open as `file` has (its hard links).
    pub fn links(file: &File) -> io::Result<u64> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Ok(file.metadata()?.nlink())
        }
        #[cfg(windows)]
        {
            windows::links(file)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = file;
            Err(unsupported())
        }
    }

    /// [`FileIdentity::links`] of what `path` names itself, never where a
    /// link leads. On Windows it is opened for its attributes alone, so one
    /// another program has open, however it shares it, is still told.
    pub fn links_at(path: &Path) -> io::Result<u64> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Ok(std::fs::symlink_metadata(path)?.nlink())
        }
        #[cfg(windows)]
        {
            windows::links_at(path)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = path;
            Err(unsupported())
        }
    }

    /// The identity of what `path` names, links followed (as
    /// [`std::fs::metadata`] does).
    pub fn of_path(path: &Path) -> io::Result<FileIdentity> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::metadata(path)?;
            Ok(FileIdentity { volume: meta.dev(), file: u128::from(meta.ino()) })
        }
        #[cfg(windows)]
        {
            windows::identity_of_path(path, true).map(|(id, _)| id)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = path;
            Err(unsupported())
        }
    }

    /// The identity of what `path` names itself, never where a link leads:
    /// `None` when it is a link (on Windows any reparse point).
    pub fn of_path_unless_link(path: &Path) -> io::Result<Option<FileIdentity>> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::symlink_metadata(path)?;
            if meta.file_type().is_symlink() {
                return Ok(None);
            }
            Ok(Some(FileIdentity { volume: meta.dev(), file: u128::from(meta.ino()) }))
        }
        #[cfg(windows)]
        {
            windows::identity_of_path(path, false).map(|(id, reparse)| (!reparse).then_some(id))
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = path;
            Err(unsupported())
        }
    }

    /// The identity in two words, as a record keeps it: the device and
    /// inode on Unix, exactly. On Windows the volume serial and the file id
    /// when it fits 64 bits (NTFS); a wider one (ReFS) is folded (FNV-1a
    /// over its 16 bytes, top bit set). An NTFS id may have its top bit set
    /// too (a sequence number of `0x8000` or more), so the two forms are
    /// told apart only because one volume keeps one file system and one
    /// form of id. Only for what is kept and compared later; a check that
    /// walls a file compares [`FileIdentity`] whole.
    pub fn compact(self) -> [u64; 2] {
        let low = self.file as u64;
        if self.file >> 64 == 0 {
            return [self.volume, low];
        }
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in self.file.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        [self.volume, hash | 1 << 63]
    }
}

/// A folder nothing under it escapes. Every path given is relative to
/// [`SealedRoot::root`]; an absolute one, or one with `..`, is refused.
pub trait SealedRoot {
    /// This backend's capability (held under [`capability()`]).
    fn capability(&self) -> PlatformCapability;

    /// The folder sealed.
    fn root(&self) -> &Path;

    /// Opens an existing file under the root to read, following nothing.
    fn open_read(&self, relative: &Path) -> io::Result<File>;

    /// Creates a new file under the root, following nothing; fails when
    /// anything is there already.
    fn create_new(&self, relative: &Path) -> io::Result<File>;

    /// The identity of what is at `relative`, without following a link.
    fn identity(&self, relative: &Path) -> io::Result<FileIdentity>;
}

/// The OS's sealed folder: [`at`] from a folder held open.
#[derive(Debug)]
pub struct OsSealedRoot {
    root: std::path::PathBuf,
    held: at::Dir,
}

impl OsSealedRoot {
    /// `root` (a full path, as it really is: links on the way are refused,
    /// never followed), held open.
    pub fn open(root: &Path) -> io::Result<OsSealedRoot> {
        Ok(OsSealedRoot { root: root.to_path_buf(), held: at::open_root(root)? })
    }

    /// The folder holding the last part of `relative`, and that part.
    fn parent_of<'a>(&self, relative: &'a Path) -> io::Result<(at::Dir, &'a OsStr)> {
        let name = relative.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("{} names no file", relative.display())))?;
        let up = relative.parent().unwrap_or(Path::new(""));
        Ok((at::open_under(&self.held, up, false)?, name))
    }
}

impl SealedRoot for OsSealedRoot {
    fn capability(&self) -> PlatformCapability {
        capability()
    }

    fn root(&self) -> &Path {
        &self.root
    }

    fn open_read(&self, relative: &Path) -> io::Result<File> {
        let (dir, name) = self.parent_of(relative)?;
        at::open_file(&dir, name, at::OpenFile::read().nonblocking())
    }

    fn create_new(&self, relative: &Path) -> io::Result<File> {
        let (dir, name) = self.parent_of(relative)?;
        at::open_file(&dir, name, at::OpenFile::create_new(0o600))
    }

    fn identity(&self, relative: &Path) -> io::Result<FileIdentity> {
        let (dir, name) = self.parent_of(relative)?;
        at::stat(&dir, name).map(|now| now.identity)
    }
}

/// This build's ceiling for sealed folders on this OS.
pub fn capability() -> PlatformCapability {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        PlatformCapability::Available
    }
    #[cfg(windows)]
    {
        // The handle-anchored walker (W1c) passed its adversarial NTFS
        // suite on a real Windows 11 machine (live run #4: 179/179).
        PlatformCapability::Available
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    {
        PlatformCapability::blocked("sealed folders are checked on macOS and Linux only")
    }
    #[cfg(not(any(unix, windows)))]
    {
        PlatformCapability::blocked("sealed folders are built for Unix and Windows only")
    }
}

// --------------------------------------------------------- Windows names

/// The DOS device names Windows keeps in every folder: a file of this
/// name, with any extension, is the device, never a file.
const DOS_DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// Whether `stem` (a name before its first `.`, trailing spaces taken off,
/// upper-cased) is a DOS device: one of [`DOS_DEVICES`], or `COM` or `LPT`
/// and one digit (`0`-`9`, or the superscripts `¹²³` Windows also takes).
fn dos_device(stem: &str) -> bool {
    if DOS_DEVICES.contains(&stem) {
        return true;
    }
    let mut chars = stem.chars();
    let head: String = chars.by_ref().take(3).collect();
    if head != "COM" && head != "LPT" {
        return false;
    }
    let rest: Vec<char> = chars.collect();
    matches!(rest.as_slice(), [digit] if digit.is_ascii_digit() || matches!(digit, '¹' | '²' | '³'))
}

fn refused(name: &OsStr, why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, format!("{name:?} is refused as a name on Windows: {why}"))
}

/// One part of a path as Windows would open it, refused unless it names
/// one plain file or folder: never empty, `.` or `..`; no separator (`\`,
/// `/`), no `:` (an alternate data stream, or a drive), none of `*?"<>|`,
/// no control character; no trailing dot or space (Windows drops them, so
/// another name would be reached); never a DOS device name (`CON`, `PRN`,
/// `AUX`, `NUL`, `COM0`-`COM9`, `LPT0`-`LPT9`, `CONIN$`, `CONOUT$`, in any
/// case, with any extension); and Unicode throughout. Checked the same on
/// every system, so its tests run everywhere.
pub fn check_windows_name(name: &OsStr) -> io::Result<&str> {
    let Some(text) = name.to_str() else { return Err(refused(name, "not Unicode")) };
    if text.is_empty() || text == "." || text == ".." {
        return Err(refused(name, "not one folder's or file's name"));
    }
    if let Some(bad) = text.chars().find(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || u32::from(*c) < 0x20) {
        let why = match bad {
            ':' => "a `:` names an alternate data stream or a drive",
            '\\' | '/' => "a separator in one part",
            _ => "a character Windows reserves",
        };
        return Err(refused(name, why));
    }
    if text.ends_with('.') || text.ends_with(' ') {
        return Err(refused(name, "a trailing dot or space, which Windows drops"));
    }
    let stem = text.split('.').next().unwrap_or(text).trim_end_matches(' ').to_uppercase();
    if dos_device(&stem) {
        return Err(refused(name, "a DOS device name"));
    }
    Ok(text)
}

/// A relative path's parts, each a plain name ([`check_windows_name`]):
/// refused when it is absolute or rooted, names a drive (`C:foo`, which is
/// relative to that drive's own working folder), or has `.` or `..`.
pub fn windows_relative(path: &Path) -> io::Result<Vec<&str>> {
    let Some(text) = path.to_str() else { return Err(refused(path.as_os_str(), "not Unicode")) };
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.starts_with(['\\', '/']) {
        return Err(refused(path.as_os_str(), "a rooted path, not a relative one"));
    }
    text.split(['\\', '/']).map(|part| check_windows_name(OsStr::new(part))).collect()
}

/// A full Windows path, taken apart: its drive letter (upper-cased) and its
/// parts below the drive's root, each a plain name ([`check_windows_name`]).
/// Only `X:\…` and its verbatim form `\\?\X:\…` are taken; refused: UNC
/// shares (`\\server\share`, `\\?\UNC\…`), device and NT-namespace paths
/// (`\\.\…`, `\??\…`, `\\?\Volume{…}`, `\\?\GLOBALROOT`), drive-relative
/// paths (`C:foo`), rooted paths with no drive (`\foo`), relative paths and
/// empty parts. Parsed by text, the same on every system.
pub fn windows_absolute(path: &Path) -> io::Result<(char, Vec<&str>)> {
    let shown = path.as_os_str();
    let Some(text) = path.to_str() else { return Err(refused(shown, "not Unicode")) };
    let (rest, separators): (&str, &[char]) = if let Some(rest) = text.strip_prefix(r"\\?\") {
        // Verbatim: Windows takes it as it is, `\` alone separating.
        (rest, &['\\'])
    } else if text.starts_with(r"\\") || text.starts_with("//") || text.starts_with(r"\/") || text.starts_with(r"/\") {
        return Err(refused(shown, "a UNC, device or NT-namespace path"));
    } else if text.starts_with(r"\??\") {
        return Err(refused(shown, "an NT-namespace path"));
    } else {
        (text, &['\\', '/'])
    };
    let mut chars = rest.chars();
    let (Some(letter), Some(':')) = (chars.next(), chars.next()) else {
        return Err(refused(shown, "no drive letter (a UNC share, a device, a volume or a relative path)"));
    };
    if !letter.is_ascii_alphabetic() {
        return Err(refused(shown, "no drive letter"));
    }
    let below = &rest[2..];
    if below.is_empty() {
        return Err(refused(shown, "a drive-relative path"));
    }
    let Some(below) = below.strip_prefix(separators) else {
        return Err(refused(shown, "a drive-relative path"));
    };
    if below.is_empty() {
        return Ok((letter.to_ascii_uppercase(), Vec::new()));
    }
    let parts = below.split(separators).map(|part| check_windows_name(OsStr::new(part))).collect::<io::Result<Vec<&str>>>()?;
    Ok((letter.to_ascii_uppercase(), parts))
}

/// A path as a caller gave it (a full path, before Windows resolves it),
/// refused unless every part of it is one Windows opens as written: never
/// `C:\a\f.txt::$DATA` (Windows would resolve it to `f.txt` and drop the
/// stream unseen), a trailing dot or space (dropped), a DOS device name, a
/// UNC share, a device or NT-namespace path or a drive-relative one. `.`
/// and `..` are taken in the plain form (Windows takes them away by name,
/// and what that leads to is checked once resolved), never in the verbatim
/// one (`\\?\`), where `/` is no separator either; empty parts likewise
/// (Windows drops them in the plain form). One trailing separator is a
/// folder's. Parsed by text, the same on every system.
pub fn check_windows_input(path: &Path) -> io::Result<()> {
    let shown = path.as_os_str();
    let Some(text) = path.to_str() else { return Err(refused(shown, "not Unicode")) };
    let (rest, verbatim) = match text.strip_prefix(r"\\?\") {
        Some(rest) => (rest, true),
        None if text.starts_with(['\\', '/']) => return Err(refused(shown, "a UNC, device or NT-namespace path, or one with no drive")),
        None => (text, false),
    };
    let mut chars = rest.chars();
    let (Some(letter), Some(':')) = (chars.next(), chars.next()) else {
        return Err(refused(shown, "no drive letter (a UNC share, a device, a volume or a relative path)"));
    };
    if !letter.is_ascii_alphabetic() {
        return Err(refused(shown, "no drive letter"));
    }
    let separators: &[char] = if verbatim { &['\\'] } else { &['\\', '/'] };
    let Some(below) = rest[2..].strip_prefix(separators) else {
        return Err(refused(shown, "a drive-relative path"));
    };
    let below = below.strip_suffix(separators).unwrap_or(below);
    if below.is_empty() {
        return Ok(());
    }
    for part in below.split(separators) {
        if !verbatim && (part.is_empty() || part == "." || part == "..") {
            continue;
        }
        check_windows_name(OsStr::new(part))?;
    }
    Ok(())
}

/// Whether `err` is a sealed walk's refusal of a link (or, on Windows, any
/// reparse point), or of a file where a folder was wanted: `ELOOP` or
/// `ENOTDIR` on Unix; on Windows `ERROR_STOPPED_ON_SYMLINK` (what the
/// walker says of a reparse point) or `ERROR_DIRECTORY`.
pub fn is_link_or_not_dir(err: &io::Error) -> bool {
    #[cfg(unix)]
    {
        matches!(err.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR))
    }
    #[cfg(windows)]
    {
        matches!(err.raw_os_error(), Some(681 | 267))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = err;
        false
    }
}

/// Whether `err` is a folder's removal refused because something is in
/// it: `ENOTEMPTY` or `EEXIST` on Unix, `ERROR_DIR_NOT_EMPTY` on Windows.
pub fn is_not_empty(err: &io::Error) -> bool {
    #[cfg(unix)]
    {
        matches!(err.raw_os_error(), Some(libc::ENOTEMPTY | libc::EEXIST))
    }
    #[cfg(windows)]
    {
        err.raw_os_error() == Some(145)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = err;
        false
    }
}

// ----------------------------------------------- paths opened by their name

/// Opens `path` with `options`, never through a link: `O_NOFOLLOW` on Unix
/// (and `O_NONBLOCK` with `nonblocking`: a pipe put there opens at once, to
/// be refused); on Windows with `FILE_FLAG_OPEN_REPARSE_POINT`, and refused
/// (as [`is_link_or_not_dir`] says) when what opened is any reparse point.
/// Only the last part is held so: a caller that must hold every part walks
/// with [`at`].
pub fn open_no_follow(options: &mut std::fs::OpenOptions, path: &Path, nonblocking: bool) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | if nonblocking { libc::O_NONBLOCK } else { 0 });
        options.open(path)
    }
    #[cfg(windows)]
    {
        let _ = nonblocking;
        windows::open_no_reparse(options, path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (options, path, nonblocking);
        Err(unsupported())
    }
}

/// A file made new at `path` to write, never through a link (failing when
/// anything is there, a link included), with permissions `mode` on Unix
/// (`O_CREAT | O_EXCL | O_NOFOLLOW`); on Windows `CREATE_NEW` with
/// `FILE_FLAG_OPEN_REPARSE_POINT`, who may read it its folder's access list.
pub fn create_new_no_follow(path: &Path, mode: u32) -> io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode).custom_flags(libc::O_NOFOLLOW);
        options.open(path)
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        open_no_follow(&mut options, path, false)
    }
}

/// `path` and the folders above it made (as `create_dir_all`), each made
/// with permissions `mode` on Unix; on Windows each inherits its folder's
/// access list (owner-only folders are `storage`'s).
pub fn create_dir_all_mode(path: &Path, mode: u32) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    builder.create(path)
}

/// The permissions of what `path` names (links followed) set to `mode`:
/// on Unix exactly; on Windows a file's read-only attribute alone
/// ([`set_mode`]), a folder left as it is.
pub fn set_path_mode(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        if std::fs::metadata(path)?.is_dir() {
            return Ok(());
        }
        set_mode(&File::open(path)?, mode)
    }
}

/// The permissions `meta` says, as Unix keeps them (`& 0o777`); on Windows
/// `0o755` a folder, `0o444` a read-only file, `0o644` any other.
pub fn mode_of(meta: &std::fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    {
        if meta.is_dir() {
            0o755
        } else if meta.permissions().readonly() {
            0o444
        } else {
            0o644
        }
    }
}

/// `link` made a symbolic link to `target`, on Unix. Refused on Windows
/// (`Unsupported`): a link there needs a privilege, and a sealed folder
/// never follows one; a caller lays out a copy instead, or fails closed.
pub fn make_link(target: &Path, link: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(not(unix))]
    {
        let _ = (target, link);
        Err(io::Error::new(io::ErrorKind::Unsupported, "links are not made on this system"))
    }
}

/// A name or path kept as bytes ([`OsStr::as_encoded_bytes`], what any
/// system's name is on Unix), read back: on Unix the very bytes; on Windows
/// as UTF-8, anything else replaced (so never a name it was not).
pub fn name_from_bytes(bytes: &[u8]) -> std::ffi::OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        OsStr::from_bytes(bytes).to_owned()
    }
    #[cfg(not(unix))]
    {
        std::ffi::OsString::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// Refuses `file` (opened by a path) when it is a reparse point (Windows)
/// or a link: what [`open_no_follow`] checks once it is open.
pub fn refuse_link(file: &File) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows::refuse_reparse(file)
    }
    #[cfg(not(windows))]
    {
        if file.metadata()?.file_type().is_symlink() {
            return Err(link_refused());
        }
        Ok(())
    }
}

/// Whether `meta` (looked at without following) is a link: on Windows any
/// reparse point the system shows (a junction, a mount point; not a Cloud
/// Files placeholder, which it hides), not only what
/// [`std::fs::FileType::is_symlink`] calls one.
pub fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Makes a name made, renamed or removed in the folder `path` outlive a
/// crash: its own `fsync` on Unix, where what is no folder by then, as a pipe,
/// is refused and never waited for; on Windows the folder's buffers flushed
/// where the folder may be opened to write, and nothing else (NTFS keeps
/// its own log of names; a folder this user may not write is left to it).
pub fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::from(at::open_path(path)?).sync_all()
    }
    #[cfg(windows)]
    {
        windows::sync_dir(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Ok(())
    }
}

/// Whether this process may write `path`: a file's content, or a folder's
/// names (make a file in it). Links are followed, as `access(2)` follows
/// them. Unix asks `access(W_OK)`; Windows opens it for that right alone
/// (its access list asked, not just its read-only attribute), holding
/// nothing.
pub fn may_write(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
        // SAFETY: a path in a live C string.
        unsafe { libc::access(name.as_ptr(), libc::W_OK) == 0 }
    }
    #[cfg(windows)]
    {
        windows::may_write(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        false
    }
}

/// Sets the permissions of the file held open as `file` to `mode`: on Unix
/// exactly; on Windows only what it has of them, the read-only attribute
/// (set when the owner may not write), through the handle held, never by
/// the name. Who else may read is the folder's and the file's access list
/// (`storage`), never a mode.
pub fn set_mode(file: &File, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(mode))
    }
    #[cfg(windows)]
    {
        windows::set_read_only(file, mode & 0o200 == 0)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (file, mode);
        Ok(())
    }
}

/// The error a sealed walk gives for a link (any reparse point on
/// Windows): `ELOOP` on Unix, `ERROR_STOPPED_ON_SYMLINK` on Windows.
pub fn link_refused() -> io::Error {
    #[cfg(unix)]
    {
        io::Error::from_raw_os_error(libc::ELOOP)
    }
    #[cfg(windows)]
    {
        io::Error::from_raw_os_error(681)
    }
    #[cfg(not(any(unix, windows)))]
    {
        io::Error::other("a link, never followed")
    }
}

#[cfg(not(any(unix, windows)))]
fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "sealed folders are built for Unix and Windows only")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name_ok(name: &str) -> bool {
        check_windows_name(OsStr::new(name)).is_ok()
    }

    #[test]
    fn plain_names_pass() {
        for name in ["a", "notes.md", "SKILL.md", ".git", ".pill-new.1.2", "console", "conx.txt", "COM10", "LPT", "nul-ish", "aux_", "file~1.txt", "名前", "a b", "...a"] {
            assert!(name_ok(name), "{name}");
        }
    }

    #[test]
    fn dos_device_names_are_refused_in_any_case_and_with_any_extension() {
        for name in ["CON", "con", "Con.txt", "PRN", "aux.tar.gz", "NUL", "nul.", "COM1", "com9.log", "COM0", "LPT1", "lpt9.x", "LPT0", "COM¹", "LPT³.txt", "CONIN$", "conout$.x", "CON .txt", "NUL  "] {
            assert!(!name_ok(name), "{name}");
        }
    }

    #[test]
    fn streams_separators_and_reserved_characters_are_refused() {
        for name in ["a:b", "file.txt::$DATA", "x:$I30:$INDEX_ALLOCATION", "a\\b", "a/b", "a*", "a?", "a\"b", "a<b", "a>b", "a|b", "a\u{1}", "a\tb", "C:"] {
            assert!(!name_ok(name), "{name}");
        }
    }

    #[test]
    fn trailing_dots_and_spaces_and_dot_names_are_refused() {
        for name in ["", ".", "..", "a.", "a ", "a. ", "a .", "secret.txt.", "dir..."] {
            assert!(!name_ok(name), "{name:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_not_unicode_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        assert!(check_windows_name(OsStr::from_bytes(b"a\xffb")).is_err());
    }

    #[test]
    fn relative_paths_take_only_plain_parts() {
        assert_eq!(windows_relative(Path::new("a\\b/c.txt")).unwrap(), vec!["a", "b", "c.txt"]);
        assert!(windows_relative(Path::new("")).unwrap().is_empty());
        for bad in ["C:foo", "C:\\foo", "\\foo", "/foo", "a\\..\\b", "a\\.\\b", "a\\\\b", "a\\CON", "a\\b:stream", "a\\b.", "\\\\server\\share\\x"] {
            assert!(windows_relative(Path::new(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn full_paths_take_a_drive_and_plain_parts() {
        assert_eq!(windows_absolute(Path::new(r"C:\Users\me\a.txt")).unwrap(), ('C', vec!["Users", "me", "a.txt"]));
        assert_eq!(windows_absolute(Path::new(r"\\?\d:\x\y")).unwrap(), ('D', vec!["x", "y"]));
        assert_eq!(windows_absolute(Path::new("c:/x/y")).unwrap(), ('C', vec!["x", "y"]));
        assert_eq!(windows_absolute(Path::new(r"C:\")).unwrap(), ('C', vec![]));
        assert_eq!(windows_absolute(Path::new(r"\\?\C:\")).unwrap(), ('C', vec![]));
    }

    #[test]
    fn unc_device_and_relative_forms_are_refused() {
        for bad in [
            r"\\server\share\x",
            r"//server/share/x",
            r"\\?\UNC\server\share\x",
            r"\\.\C:\x",
            r"\\.\PhysicalDrive0",
            r"\\.\pipe\x",
            r"\??\C:\x",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\x",
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\x",
            r"C:foo",
            r"C:",
            r"\foo",
            r"foo\bar",
            r"1:\x",
            r"C:\a\..\b",
            r"C:\a\.\b",
            r"C:\a\\b",
            r"C:\a\b\",
            r"\\?\C:\a/b",
            r"C:\a\CON",
            r"C:\a\nul.txt\b",
            r"C:\a\b.txt:hidden",
            r"C:\a\b::$DATA",
            r"C:\a\b. ",
            r"C:\a\b ",
        ] {
            assert!(windows_absolute(Path::new(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn input_paths_are_checked_as_written_before_windows_resolves_them() {
        for good in [r"C:\Users\me\a.txt", r"c:/Users/me/", r"C:\a\..\b\.\c", r"C:\a\\b", r"\\?\C:\a\b", r"\\?\C:\", r"C:\", r"D:\repo\notes.md"] {
            assert!(check_windows_input(Path::new(good)).is_ok(), "{good}");
        }
        for bad in [
            r"C:\a\f.txt::$DATA",
            r"C:\a\f.txt:hidden",
            r"C:\a\f.txt:hidden:$DATA",
            r"C:\a\CON",
            r"C:\a\nul.txt\b",
            r"C:\a\b.",
            r"C:\a\b \c",
            r"\\server\share\x",
            r"//server/share/x",
            r"\\?\UNC\server\share\x",
            r"\\.\C:\x",
            r"\\.\PhysicalDrive0",
            r"\??\C:\x",
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\x",
            r"\foo",
            r"C:foo",
            r"foo\bar",
            r"\\?\C:\a/../b",
            r"\\?\C:\a\..\b",
            r"\\?\C:\a\\b",
        ] {
            assert!(check_windows_input(Path::new(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_compact_identity_keeps_ntfs_ids_whole_and_folds_wider_ones_apart() {
        let ntfs = FileIdentity { volume: 7, file: 0x0001_0000_0000_002a };
        assert_eq!(ntfs.compact(), [7, 0x0001_0000_0000_002a]);
        let refs_a = FileIdentity { volume: 7, file: (1u128 << 64) | 42 };
        let refs_b = FileIdentity { volume: 7, file: (2u128 << 64) | 42 };
        assert_ne!(refs_a.compact(), refs_b.compact());
        assert_ne!(refs_a.compact()[1], 42);
        assert_eq!(refs_a.compact()[1] >> 63, 1);
    }

    #[cfg(unix)]
    #[test]
    fn identities_follow_or_stop_at_links_as_asked() {
        let dir = std::env::temp_dir().join(format!("pill-platform-ident-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("f");
        std::fs::write(&file, b"x").unwrap();
        std::os::unix::fs::symlink(&file, dir.join("l")).unwrap();
        std::fs::hard_link(&file, dir.join("h")).unwrap();
        let id = FileIdentity::of(&File::open(&file).unwrap()).unwrap();
        assert_eq!(FileIdentity::of_path(&dir.join("l")).unwrap(), id);
        assert_eq!(FileIdentity::of_path_unless_link(&dir.join("l")).unwrap(), None);
        assert_eq!(FileIdentity::of_path_unless_link(&dir.join("h")).unwrap(), Some(id));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
