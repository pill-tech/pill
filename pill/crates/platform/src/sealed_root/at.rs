//! File system calls relative to a folder held open. A thread's working
//! folder is shared, read and write, with what runs in it (an Isolated VM
//! mounts it): a path in it may be a link by the next call, even one that
//! was checked. So nothing there is walked again by path: each folder is
//! opened a part at a time from one held open, never through a link, and
//! every read, write and removal is relative to it (B55 follow-up, Review 1
//! P1-1).
//!
//! On Unix a folder held open is a descriptor ([`Dir`] is [`OwnedFd`]) and
//! each call is the `*at` system call. On Windows it is a handle ([`Dir`]
//! is [`std::os::windows::io::OwnedHandle`]) and each part is opened with
//! `NtCreateFile` relative to it, `FILE_OPEN_REPARSE_POINT`, and refused when
//! it is any reparse point; names are held to [`super::check_windows_name`].
//! Windows makes no symbolic link here ([`symlink`] is refused) and reads
//! none ([`read_link`]): a link is never followed, so none is needed.

use std::ffi::{OsStr, OsString};
use std::hash::BuildHasher;
use std::io;
use std::path::{Component, Path};

use super::FileIdentity;

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use super::windows::at::*;

/// A folder listed holds at most this many names: more is refused.
pub const MAX_NAMES: usize = 1 << 16;

/// How [`open_file`] opens a file: to read, to write, or made new; on Unix
/// optionally never waiting (`O_NONBLOCK`: a pipe put in its place opens at
/// once). Never through a link, whatever is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenFile {
    pub(crate) write: bool,
    pub(crate) create_new: bool,
    pub(crate) nonblocking: bool,
    pub(crate) mode: u32,
}

impl OpenFile {
    /// An existing file, to read (`O_RDONLY`).
    pub const fn read() -> OpenFile {
        OpenFile { write: false, create_new: false, nonblocking: false, mode: 0 }
    }

    /// An existing file, to write, nothing cut (`O_WRONLY`).
    pub const fn write() -> OpenFile {
        OpenFile { write: true, create_new: false, nonblocking: false, mode: 0 }
    }

    /// A file made new, to write, failing when anything is there
    /// (`O_WRONLY | O_CREAT | O_EXCL`), with permissions `mode` (on Unix;
    /// less the umask, as any file made).
    pub const fn create_new(mode: u32) -> OpenFile {
        OpenFile { write: true, create_new: true, nonblocking: false, mode }
    }

    /// Never waiting to open (`O_NONBLOCK`, Unix): what is no plain file
    /// opens at once, to be refused.
    pub const fn nonblocking(self) -> OpenFile {
        OpenFile { nonblocking: true, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    /// A link; on Windows any reparse point the system shows (a symbolic
    /// link, a junction, a mount point, an App Execution alias; a Cloud
    /// Files placeholder is hidden from Pill and is a plain file).
    Link,
    Other,
}

/// What a name in a folder is: a link itself, never where it leads.
#[derive(Debug)]
pub struct Stat {
    pub kind: Kind,
    pub len: u64,
    /// Its permissions: on Unix its own; on Windows what its attributes
    /// say (`0o755` a folder, `0o644` a file, `0o444` read-only).
    pub mode: u32,
    pub modified: Option<std::time::SystemTime>,
    /// When it was last changed in any way (its content, its mode, its
    /// times): the system's own, never set back by a write.
    pub changed: Option<std::time::SystemTime>,
    /// Its identity in two words, as a record keeps it
    /// ([`FileIdentity::compact`]): its device and inode on Unix.
    pub id: [u64; 2],
    /// Its identity whole ([`FileIdentity`]).
    pub identity: FileIdentity,
    /// How many names it has (a file with more: a hard link).
    pub links: u64,
}

/// What a folder or file held open may be: a descriptor on Unix, a handle
/// on Windows ([`Dir`], [`std::fs::File`]).
#[cfg(unix)]
pub trait Held: std::os::fd::AsRawFd {}
#[cfg(unix)]
impl<T: std::os::fd::AsRawFd> Held for T {}
#[cfg(windows)]
pub trait Held: std::os::windows::io::AsRawHandle {}
#[cfg(windows)]
impl<T: std::os::windows::io::AsRawHandle> Held for T {}

/// The folder `relative` in `dir`, opened a part at a time, never
/// through a link; with `make`, a folder not there is made.
pub fn open_under(dir: &Dir, relative: &Path, make: bool) -> io::Result<Dir> {
    let mut here = dir.try_clone()?;
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a plain relative path", relative.display())));
        };
        here = match open_dir(&here, name) {
            Err(err) if make && err.kind() == io::ErrorKind::NotFound => {
                match make_dir(&here, name, 0o755) {
                    Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
                    _ => {}
                }
                open_dir(&here, name)?
            }
            opened => opened?,
        };
    }
    Ok(here)
}

/// Move `from` onto `to`, both in `dir`.
pub fn rename(dir: &Dir, from: &OsStr, to: &OsStr) -> io::Result<()> {
    rename_between(dir, from, dir, to)
}

/// Take away `name` in `dir` and all in it, never following a link (a
/// link is taken away itself), at most `depth` folders deep. Nothing
/// there is no error.
pub fn remove_all(dir: &Dir, name: &OsStr, depth: usize) -> io::Result<()> {
    match stat(dir, name) {
        Ok(now) if now.kind == Kind::Dir => {}
        Ok(_) => return remove_file(dir, name),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    }
    let Some(deeper) = depth.checked_sub(1) else {
        return Err(io::Error::other("folders too deep to take away"));
    };
    let inner = match open_dir(dir, name) {
        Ok(inner) => inner,
        // A link (or a file) put there since: taken away itself.
        Err(err) if super::is_link_or_not_dir(&err) => return remove_file(dir, name),
        Err(err) => return Err(err),
    };
    for entry in names(&inner)? {
        remove_all(&inner, &entry, deeper)?;
    }
    // Let go of it first: Windows takes no folder away while a handle to
    // it is open.
    drop(inner);
    remove_dir(dir, name)
}

/// How many folders [`remove_tree`] holds open at once.
const HELD: usize = 64;
/// How many names of one folder [`remove_tree`] keeps at once.
const LISTED: usize = 1024;

/// A folder [`remove_tree`] is emptying.
struct Emptying {
    name: OsString,
    held: Dir,
    /// The names in it still to go, and whether it has more than these.
    left: Vec<OsString>,
    more: bool,
}

/// Take away what is at `path`, and all in it where it is a folder: for what a
/// guest or an agent wrote, however deep and however wide. Nothing there is no
/// error. The way to `path` is the caller's own and may lead through a link;
/// `path` itself and all below it is never followed: a link, a junction or any
/// other reparse point goes itself, and what it leads to stays.
///
/// Neither the stack nor the folders held open grow with the depth
/// (`std::fs::remove_dir_all` calls itself for each folder in a folder, and some
/// 11,000 of them end the process): one found [`HELD`] folders deep is moved to
/// the top of the tree, and emptied from there. A folder its owner may not list or
/// change is opened up first. It ends at the first thing that will not go.
pub fn remove_tree(path: &Path) -> io::Result<()> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} names nothing in a folder", path.display())));
    };
    let parent = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
    let dir = match open_parent(parent) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        opened => opened?,
    };
    remove_tree_in(&dir, name)
}

/// [`remove_tree`], of `name` in the folder held open as `dir`: wherever that
/// one is moved to meanwhile, and whatever is put in its place, only what is in
/// it goes. For a folder whose own path what wrote the tree may change too.
/// `name` is one name, as the folder's own listing gives it.
pub fn remove_tree_in(dir: &Dir, name: &OsStr) -> io::Result<()> {
    only_a_name(name)?;
    let Some(top) = emptying(dir, name)? else { return Ok(()) };
    // Names nothing in the tree has: what wrote it could not know them.
    let up = std::hash::RandomState::new().hash_one(name);
    let mut moved = 0u64;
    let mut open = vec![top];
    while let Some(here) = open.last_mut() {
        if let Some(name) = here.left.pop() {
            let Some(inner) = emptying(&here.held, &name)? else { continue };
            if open.len() < HELD {
                open.push(inner);
                continue;
            }
            // Let go of first: Windows moves no folder that is open.
            drop(inner);
            moved += 1;
            let to = OsString::from(format!(".pill-gone-{up:016x}-{moved}"));
            gone(move_dir(&open[open.len() - 1].held, &name, &open[0].held, &to))?;
            open[0].more = true;
        } else if here.more {
            (here.left, here.more) = some_names(&here.held, LISTED)?;
        } else if let Some(Emptying { name, held, .. }) = open.pop() {
            // As above: nor is one taken away.
            drop(held);
            gone(remove_emptied(open.last().map_or(dir, |above| &above.held), &name))?;
        }
    }
    Ok(())
}

/// Refuses what is not one name in a folder: none, `.`, `..`, or a path, which
/// could lead through a link in that folder and out of it.
fn only_a_name(name: &OsStr) -> io::Result<()> {
    let mut parts = Path::new(name).components();
    if !matches!((parts.next(), parts.next()), (Some(Component::Normal(only)), None) if only == name) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{name:?} is not one name in a folder")));
    }
    Ok(())
}

/// Everything in the folder held open as `dir` removed, each name in it as
/// [`remove_tree_in`] would, however many there are. One that will not go stays
/// with what is left in it, and the others go all the same: the first of those
/// errors is given once nothing more goes.
pub fn empty_in(dir: &Dir) -> io::Result<()> {
    empty_by(dir, LISTED)
}

/// The folder `name` in the folder held open as `dir` taken away, read-only or
/// not: only an empty one, never a file or a link put in its place. `name` is
/// one name, as for [`remove_tree_in`].
pub fn remove_empty_in(dir: &Dir, name: &OsStr) -> io::Result<()> {
    only_a_name(name)?;
    remove_emptied(dir, name)
}

/// [`empty_in`], `most` names listed at a time.
fn empty_by(dir: &Dir, most: usize) -> io::Result<()> {
    let mut most = most;
    loop {
        let (names, more) = some_names(dir, most)?;
        let (mut stayed, mut first) = (0, None);
        for name in &names {
            if let Err(err) = remove_tree_in(dir, name) {
                stayed += 1;
                first = first.or(Some(err));
            }
        }
        if !more {
            return first.map_or(Ok(()), Err);
        }
        // Those that stay are listed again: past them, for the others.
        if stayed > 0 && stayed >= most / 2 {
            if most >= MAX_NAMES {
                return Err(first.unwrap_or_else(|| io::Error::other("too much in one folder will not go")));
            }
            most = (most * 2).min(MAX_NAMES);
        }
    }
}

/// The folder `name` in `dir`, held open to be emptied. What is no folder is
/// taken away at once: `None`, as where nothing is there.
fn emptying(dir: &Dir, name: &OsStr) -> io::Result<Option<Emptying>> {
    match open_to_empty(dir, name) {
        Ok(Some(held)) => Ok(Some(Emptying { name: name.to_owned(), held, left: Vec::new(), more: true })),
        Ok(None) => gone(remove_any_file(dir, name)).map(|()| None),
        Err(err) => gone(Err(err)).map(|()| None),
    }
}

/// `done`, where what is not there any more is as good as taken away.
fn gone(done: io::Result<()>) -> io::Result<()> {
    match done {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// A time as the system keeps it, before 1970 too.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn time(secs: i64, nanos: i64) -> Option<std::time::SystemTime> {
    let nanos = u32::try_from(nanos).ok().filter(|nanos| *nanos < 1_000_000_000)?;
    match u64::try_from(secs) {
        Ok(secs) => std::time::UNIX_EPOCH.checked_add(std::time::Duration::new(secs, nanos)),
        Err(_) => std::time::UNIX_EPOCH.checked_sub(std::time::Duration::from_secs(secs.unsigned_abs()))?.checked_add(std::time::Duration::from_nanos(u64::from(nanos))),
    }
}

/// Every name of a folder ([`some_names`]), refused past [`MAX_NAMES`].
pub(super) fn every_name(listed: (Vec<OsString>, bool)) -> io::Result<Vec<OsString>> {
    match listed {
        (names, false) => Ok(names),
        (_, true) => Err(io::Error::other(format!("more than {MAX_NAMES} names in one folder"))),
    }
}

#[cfg(unix)]
mod unix {
    use std::ffi::{CStr, CString, OsStr, OsString};
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Component, Path, PathBuf};

    use super::{FileIdentity, Held, Kind, OpenFile, Stat};

    /// A folder held open: its descriptor.
    pub type Dir = OwnedFd;

    /// Open a folder only to go through it: search permission is enough.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const SEARCH: libc::c_int = libc::O_PATH;
    #[cfg(target_vendor = "apple")]
    const SEARCH: libc::c_int = libc::O_SEARCH;
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    const SEARCH: libc::c_int = libc::O_RDONLY;

    fn c(text: &OsStr) -> io::Result<CString> {
        CString::new(text.as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a name with a NUL in it"))
    }

    /// One part of a path: never empty, `.`, `..`, nor with a `/` in it.
    fn one(name: &OsStr) -> io::Result<CString> {
        let bytes = name.as_bytes();
        if bytes.is_empty() || bytes == b"." || bytes == b".." || bytes.contains(&b'/') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{name:?} is not one folder's name")));
        }
        c(name)
    }

    fn fd(ret: libc::c_int) -> io::Result<OwnedFd> {
        if ret < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a descriptor the call just opened, owned by nothing else.
        Ok(unsafe { OwnedFd::from_raw_fd(ret) })
    }

    fn done(ret: libc::c_int) -> io::Result<()> {
        if ret < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// The folder at `path`, held open: only for a path nothing else writes
    /// on the way to (the node's own folders).
    pub fn open_path(path: &Path) -> io::Result<OwnedFd> {
        let path = c(path.as_os_str())?;
        // SAFETY: a NUL-terminated path; the flags open no file for writing.
        fd(unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) })
    }

    /// The folder `name` in `dir`, never through a link.
    pub fn open_dir(dir: &OwnedFd, name: &OsStr) -> io::Result<OwnedFd> {
        let name = one(name)?;
        // SAFETY: a NUL-terminated name relative to a descriptor held open.
        fd(unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) })
    }

    /// Makes a name made, renamed or removed in the folder `name` in `dir` outlive a crash, as
    /// [`sync_dir`](crate::sealed_root::sync_dir) does: never through a link, and nothing but a
    /// folder is opened, so nothing is waited for (a pipe in its place would be, without end).
    pub fn sync_dir(dir: &OwnedFd, name: &OsStr) -> io::Result<()> {
        std::fs::File::from(open_dir(dir, name)?).sync_all()
    }

    /// A file `name` in `dir`, opened as `how` says, never through a link.
    pub fn open_file(dir: &OwnedFd, name: &OsStr, how: OpenFile) -> io::Result<std::fs::File> {
        let name = one(name)?;
        let mut flags = if how.write { libc::O_WRONLY } else { libc::O_RDONLY };
        if how.create_new {
            flags |= libc::O_CREAT | libc::O_EXCL;
        }
        if how.nonblocking {
            flags |= libc::O_NONBLOCK;
        }
        let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: a NUL-terminated name relative to a descriptor held open;
        // the mode is read only with O_CREAT.
        fd(unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags, how.mode as libc::c_uint) }).map(std::fs::File::from)
    }

    // `mode_t` is a `u32` on Linux and a `u16` on macOS; `dev_t` a `u64`
    // and an `i32`; `time_t` and its nanoseconds `i64` on both.
    #[allow(clippy::useless_conversion, clippy::unnecessary_cast)]
    fn from_raw(st: &libc::stat) -> Stat {
        let format = u32::from(st.st_mode) & u32::from(libc::S_IFMT);
        let kind = match format {
            f if f == u32::from(libc::S_IFDIR) => Kind::Dir,
            f if f == u32::from(libc::S_IFREG) => Kind::File,
            f if f == u32::from(libc::S_IFLNK) => Kind::Link,
            _ => Kind::Other,
        };
        Stat {
            kind,
            len: u64::try_from(st.st_size).unwrap_or(0),
            mode: u32::from(st.st_mode) & 0o777,
            modified: super::time(i64::from(st.st_mtime), i64::from(st.st_mtime_nsec)),
            changed: super::time(i64::from(st.st_ctime), i64::from(st.st_ctime_nsec)),
            // Only ever compared: a negative device number keeps its bits.
            id: [st.st_dev as u64, u64::from(st.st_ino)],
            identity: FileIdentity { volume: st.st_dev as u64, file: u128::from(u64::from(st.st_ino)) },
            links: st.st_nlink as u64,
        }
    }

    pub fn stat(dir: &OwnedFd, name: &OsStr) -> io::Result<Stat> {
        let name = one(name)?;
        // SAFETY: plain data, filled in whole by the call before it is read.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: a NUL-terminated name relative to a descriptor held open.
        done(unsafe { libc::fstatat(dir.as_raw_fd(), name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) })?;
        Ok(from_raw(&st))
    }

    /// What the folder or file held open as `held` is.
    pub fn fstat(held: &impl Held) -> io::Result<Stat> {
        // SAFETY: plain data, filled in whole by the call before it is read.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: a descriptor held open.
        done(unsafe { libc::fstat(held.as_raw_fd(), &mut st) })?;
        Ok(from_raw(&st))
    }

    /// The folder at the absolute `path`, opened a part at a time from `/`,
    /// never through a link: for a path as it really is (canonical), where
    /// a link put on the way since it was resolved must not be followed.
    ///
    /// The folders above it are opened only to go through them: search
    /// permission on them is enough, as it was for a path, so a skill below
    /// a home folder others may only pass through (`0711`) is still reached
    /// (#1852 Minor 2). The folder itself is opened to be read.
    pub fn open_root(path: &Path) -> io::Result<OwnedFd> {
        match walk_to(path)? {
            (above, Some(last)) => open_dir(&above, last),
            (_, None) => open_path(Path::new("/")),
        }
    }

    /// [`open_root`], the folder itself opened only to go through it too: for
    /// what is done to names in it, which takes no right to list it. (Not to
    /// be read or synced.)
    pub fn open_root_through(path: &Path) -> io::Result<OwnedFd> {
        match walk_to(path)? {
            (above, Some(last)) => pass_dir(&above, last),
            (root, None) => Ok(root),
        }
    }

    /// The folder `name` in `dir`, opened only to go through it, never
    /// through a link.
    pub fn pass_dir(dir: &OwnedFd, name: &OsStr) -> io::Result<OwnedFd> {
        let name = one(name)?;
        // SAFETY: a NUL-terminated name relative to a descriptor held open.
        fd(unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), SEARCH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) })
    }

    /// The folder above the absolute `path`, reached from `/` a part at a
    /// time and never through a link, and `path`'s last part in it (none for
    /// `/` itself).
    fn walk_to(path: &Path) -> io::Result<(OwnedFd, Option<&OsStr>)> {
        let rest = path.strip_prefix("/").map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a full path", path.display())))?;
        let parts: Vec<&OsStr> = rest
            .components()
            .map(|part| match part {
                Component::Normal(name) => Ok(name),
                _ => Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a plain full path", path.display()))),
            })
            .collect::<io::Result<_>>()?;
        let slash = c(OsStr::new("/"))?;
        // SAFETY: a NUL-terminated path; the flags open nothing to read or write.
        let mut here = fd(unsafe { libc::open(slash.as_ptr(), SEARCH | libc::O_DIRECTORY | libc::O_CLOEXEC) })?;
        let Some((last, up)) = parts.split_last() else { return Ok((here, None)) };
        for part in up {
            here = pass_dir(&here, part)?;
        }
        Ok((here, Some(last)))
    }

    /// Where the link `name` in `dir` leads, as it says.
    pub fn read_link(dir: &OwnedFd, name: &OsStr) -> io::Result<PathBuf> {
        let name = one(name)?;
        let mut buf = vec![0u8; 4096];
        // SAFETY: the buffer is as long as said; the name is NUL-terminated.
        let len = unsafe { libc::readlinkat(dir.as_raw_fd(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
        let len = usize::try_from(len).map_err(|_| io::Error::last_os_error())?;
        buf.truncate(len);
        Ok(PathBuf::from(OsString::from_vec(buf)))
    }

    /// Take away the name `name` in `dir`: a file or a link, never what a
    /// link leads to.
    pub fn remove_file(dir: &OwnedFd, name: &OsStr) -> io::Result<()> {
        let name = one(name)?;
        // SAFETY: a NUL-terminated name relative to a descriptor held open.
        done(unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) })
    }

    /// Take away the empty folder `name` in `dir` (a link there fails).
    pub fn remove_dir(dir: &OwnedFd, name: &OsStr) -> io::Result<()> {
        let name = one(name)?;
        // SAFETY: as above.
        done(unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) })
    }

    /// Set the permissions of the folder or file held open as `held`.
    #[allow(clippy::useless_conversion)]
    pub fn chmod(held: &impl Held, mode: u32) -> io::Result<()> {
        let mode = libc::mode_t::try_from(mode).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // SAFETY: a descriptor held open.
        done(unsafe { libc::fchmod(held.as_raw_fd(), mode) })
    }

    /// Set the permissions of `name` in `dir`, for what cannot be opened to have
    /// them set ([`chmod`]): a socket. Never a link's, nor what one leads to.
    #[allow(clippy::useless_conversion)]
    pub fn chmod_in(dir: &OwnedFd, name: &OsStr, mode: u32) -> io::Result<()> {
        let name = one(name)?;
        let mode = libc::mode_t::try_from(mode).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // Linux has no such call before 6.6, and glibc none of its own before
        // 2.32: what is there is held, and its permissions set through that.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            // SAFETY: a NUL-terminated name relative to a descriptor held open;
            // `O_PATH` opens nothing to read or write, a link as itself.
            let held = fd(unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC) })?;
            if fstat(&held)?.kind == Kind::Link {
                return Err(io::Error::from_raw_os_error(libc::ELOOP));
            }
            let held = c(OsStr::new(&format!("/proc/self/fd/{}", held.as_raw_fd())))?;
            // SAFETY: a NUL-terminated path, of the descriptor held above.
            done(unsafe { libc::chmod(held.as_ptr(), mode) })
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            if stat(dir, OsStr::from_bytes(name.as_bytes()))?.kind == Kind::Link {
                return Err(io::Error::from_raw_os_error(libc::ELOOP));
            }
            // SAFETY: as above; a link put there since has its own set, no other's.
            done(unsafe { libc::fchmodat(dir.as_raw_fd(), name.as_ptr(), mode, libc::AT_SYMLINK_NOFOLLOW) })
        }
    }

    /// Takes from the folder `name` in `dir` the flags its owner may have set so that
    /// neither it nor what is in it is moved, or its permissions set ([`chmod_in`]):
    /// `chflags uchg` and `uappnd`. Through the folder held open, never a link's.
    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    #[allow(clippy::useless_conversion, clippy::unnecessary_cast)]
    pub fn unlock_dir_in(dir: &OwnedFd, name: &OsStr) -> io::Result<()> {
        let held = open_dir(dir, name)?;
        // SAFETY: plain data, filled in whole by the call before it is read.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: a descriptor held open.
        done(unsafe { libc::fstat(held.as_raw_fd(), &mut st) })?;
        let unlocked = st.st_flags & !((libc::UF_IMMUTABLE | libc::UF_APPEND) as u32);
        if unlocked == st.st_flags {
            return Ok(());
        }
        // SAFETY: as above.
        done(unsafe { libc::fchflags(held.as_raw_fd(), unlocked.into()) })
    }

    /// The file `name` in `dir`, to read and write, made (with permissions `mode`,
    /// less the umask) where there is none: a lock's. Never through a link, and
    /// never waiting: a pipe there opens at once, to be refused.
    pub fn open_or_make(dir: &OwnedFd, name: &OsStr, mode: u32) -> io::Result<std::fs::File> {
        let name = one(name)?;
        let flags = libc::O_RDWR | libc::O_CREAT | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
        // SAFETY: a NUL-terminated name relative to a descriptor held open.
        fd(unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags, mode as libc::c_uint) }).map(std::fs::File::from)
    }

    /// Listens on a socket made as `name` in `dir`: in the folder held, whatever is in
    /// its place by now. A socket is bound by a path alone (there is no `bindat`): on
    /// Linux by one through the descriptor; on macOS by its name, on a thread of its own
    /// whose working folder `dir` is. Elsewhere there is no such way, and none is made.
    pub fn bind_in(dir: &OwnedFd, name: &OsStr) -> io::Result<std::os::unix::net::UnixListener> {
        one(name)?;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            std::os::unix::net::UnixListener::bind(Path::new("/proc/self/fd").join(dir.as_raw_fd().to_string()).join(name))
        }
        #[cfg(target_os = "macos")]
        {
            unsafe extern "C" {
                /// Darwin's (pthread/pthread.h, macOS 10.12), which `libc` does not name:
                /// the working folder of the calling thread alone.
                fn pthread_fchdir_np(fd: libc::c_int) -> libc::c_int;
            }
            let (dir, name) = (dir.try_clone()?, name.to_owned());
            let binds = move || {
                // SAFETY: a descriptor held open; this thread ends with its folder.
                done(unsafe { pthread_fchdir_np(dir.as_raw_fd()) })?;
                std::os::unix::net::UnixListener::bind(&name)
            };
            std::thread::Builder::new().name("bind".into()).spawn(binds)?.join().map_err(|_| io::Error::other("the thread that bound the socket ended"))?
        }
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
        {
            let _ = dir;
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    #[allow(clippy::useless_conversion)]
    pub fn make_dir(dir: &OwnedFd, name: &OsStr, mode: u32) -> io::Result<()> {
        let name = one(name)?;
        let mode = libc::mode_t::try_from(mode).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // SAFETY: as above.
        done(unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), mode) })
    }

    /// Make `name` in `dir` a link to `target`.
    pub fn symlink(target: &Path, dir: &OwnedFd, name: &OsStr) -> io::Result<()> {
        let (target, name) = (c(target.as_os_str())?, one(name)?);
        // SAFETY: NUL-terminated strings; the name is relative to a
        // descriptor held open.
        done(unsafe { libc::symlinkat(target.as_ptr(), dir.as_raw_fd(), name.as_ptr()) })
    }

    /// Move `from` in `from_dir` onto `to` in `to_dir`: each name in its own
    /// folder held open, never through a link on the way (one at `from`
    /// is moved itself).
    pub fn rename_between(from_dir: &OwnedFd, from: &OsStr, to_dir: &OwnedFd, to: &OsStr) -> io::Result<()> {
        let (from, to) = (one(from)?, one(to)?);
        // SAFETY: NUL-terminated names, each relative to a descriptor held
        // open.
        done(unsafe { libc::renameat(from_dir.as_raw_fd(), from.as_ptr(), to_dir.as_raw_fd(), to.as_ptr()) })
    }

    /// The folder at `path`, opened only to take away what is in it: search
    /// permission on it is enough, as it is for a path.
    pub(in crate::sealed_root) fn open_parent(path: &Path) -> io::Result<OwnedFd> {
        let path = c(path.as_os_str())?;
        // SAFETY: a NUL-terminated path; the flags open nothing to read or write.
        fd(unsafe { libc::open(path.as_ptr(), SEARCH | libc::O_DIRECTORY | libc::O_CLOEXEC) })
    }

    /// The folder `name` in `dir` to be emptied, its owner let into it whatever
    /// its permissions say; `None` for anything else, a link among them.
    pub(in crate::sealed_root) fn open_to_empty(dir: &OwnedFd, name: &OsStr) -> io::Result<Option<OwnedFd>> {
        let now = stat(dir, name)?;
        if now.kind != Kind::Dir {
            return Ok(None);
        }
        if now.mode & 0o700 != 0o700 {
            let name = one(name)?;
            // Its owner alone, whatever it let in: it is about to go. Where it
            // cannot be, opening it says why.
            // SAFETY: a NUL-terminated name relative to a descriptor held open.
            let _ = unsafe { libc::fchmodat(dir.as_raw_fd(), name.as_ptr(), 0o700, libc::AT_SYMLINK_NOFOLLOW) };
        }
        match open_dir(dir, name) {
            // Another took its place since.
            Err(err) if crate::sealed_root::is_link_or_not_dir(&err) => Ok(None),
            opened => opened.map(Some),
        }
    }

    pub(in crate::sealed_root) use self::remove_dir as remove_emptied;
    pub(in crate::sealed_root) use self::remove_file as remove_any_file;
    pub(in crate::sealed_root) use self::rename_between as move_dir;

    /// Another name, `to` in `to_dir`, for the file `from` in `from_dir` (a
    /// link there is given another name itself, never what it leads to):
    /// never over what is there.
    pub fn link_between(from_dir: &OwnedFd, from: &OsStr, to_dir: &OwnedFd, to: &OsStr) -> io::Result<()> {
        let (from, to) = (one(from)?, one(to)?);
        // SAFETY: NUL-terminated names, each relative to a descriptor held
        // open.
        done(unsafe { libc::linkat(from_dir.as_raw_fd(), from.as_ptr(), to_dir.as_raw_fd(), to.as_ptr(), 0) })
    }

    /// [`rename_between`] at once and only while nothing is at `to` (else
    /// [`io::ErrorKind::AlreadyExists`]): Linux's
    /// `renameat2(RENAME_NOREPLACE)`, macOS's `renameatx_np(RENAME_EXCL)`.
    /// None where the system has neither; a drive that has not says so
    /// (`EINVAL`, `ENOTSUP`).
    pub fn rename_new_between(from_dir: &OwnedFd, from: &OsStr, to_dir: &OwnedFd, to: &OsStr) -> Option<io::Result<()>> {
        let (from, to) = match (one(from), one(to)) {
            (Ok(from), Ok(to)) => (from, to),
            (Err(err), _) | (_, Err(err)) => return Some(Err(err)),
        };
        #[cfg(target_os = "linux")]
        {
            const RENAME_NOREPLACE: libc::c_uint = 1;
            // SAFETY: NUL-terminated names, each relative to a descriptor
            // held open, and a flag.
            let moved = unsafe { libc::syscall(libc::SYS_renameat2, from_dir.as_raw_fd(), from.as_ptr(), to_dir.as_raw_fd(), to.as_ptr(), RENAME_NOREPLACE) };
            Some(if moved == 0 { Ok(()) } else { Err(io::Error::last_os_error()) })
        }
        #[cfg(target_os = "macos")]
        {
            const RENAME_EXCL: libc::c_uint = 0x0000_0004;
            extern "C" {
                fn renameatx_np(from_dir: libc::c_int, from: *const libc::c_char, to_dir: libc::c_int, to: *const libc::c_char, flags: libc::c_uint) -> libc::c_int;
            }
            // SAFETY: as above.
            Some(done(unsafe { renameatx_np(from_dir.as_raw_fd(), from.as_ptr(), to_dir.as_raw_fd(), to.as_ptr(), RENAME_EXCL) }))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = (from_dir, from, to_dir, to);
            None
        }
    }

    /// No error, for a call that says one by `errno` alone. (Where it is not
    /// known how, one from before is taken for that call's.)
    fn no_error() {
        // SAFETY: this thread's own `errno`.
        #[cfg(target_os = "linux")]
        unsafe {
            *libc::__errno_location() = 0;
        }
        // SAFETY: as above.
        #[cfg(any(target_os = "android", target_os = "netbsd", target_os = "openbsd"))]
        unsafe {
            *libc::__errno() = 0;
        }
        // SAFETY: as above.
        #[cfg(any(target_vendor = "apple", target_os = "freebsd"))]
        unsafe {
            *libc::__error() = 0;
        }
    }

    /// The names in `dir`, `.` and `..` aside: at most [`super::MAX_NAMES`].
    pub fn names(dir: &OwnedFd) -> io::Result<Vec<OsString>> {
        super::every_name(some_names(dir, super::MAX_NAMES)?)
    }

    /// The first `most` names in `dir`, and whether it has more. An error where
    /// not all could be read, never those read until then as if they were all.
    pub(in crate::sealed_root) fn some_names(dir: &OwnedFd, most: usize) -> io::Result<(Vec<OsString>, bool)> {
        let own = dir.try_clone()?;
        // SAFETY: a descriptor of a folder; on success the stream owns it.
        let stream = unsafe { libc::fdopendir(own.as_raw_fd()) };
        if stream.is_null() {
            return Err(io::Error::last_os_error());
        }
        std::mem::forget(own);
        let mut out = Vec::new();
        let listed = (|| {
            // SAFETY: a stream opened above, read and closed here alone; a
            // copy of a descriptor shares its offset, so it starts over.
            unsafe { libc::rewinddir(stream) };
            loop {
                no_error();
                // SAFETY: as above; the entry is read before the next call.
                let entry = unsafe { libc::readdir(stream) };
                if entry.is_null() {
                    // Its end, or an error: `errno` alone says which.
                    let err = io::Error::last_os_error();
                    return match err.raw_os_error() {
                        // (A folder taken away meanwhile has no more in it.)
                        Some(0 | libc::ENOENT) => Ok(false),
                        _ => Err(err),
                    };
                }
                // SAFETY: an entry's name is NUL-terminated.
                let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_bytes();
                if name != b"." && name != b".." {
                    if out.len() >= most {
                        return Ok(true);
                    }
                    out.push(OsStr::from_bytes(name).to_owned());
                }
            }
        })();
        // SAFETY: the stream opened above, closed once.
        unsafe { libc::closedir(stream) };
        listed.map(|more| (out, more))
    }

    /// The file `source` cloned as `name` in `dir` (made new): a copy on
    /// write that shares its blocks until either is written (APFS
    /// `fclonefileat`, Linux `FICLONE` on btrfs or xfs), never a link to
    /// it. False where the disk cannot (another disk, another kind of
    /// disk): nothing is left then.
    pub fn clone_file(source: &std::fs::File, dir: &OwnedFd, name: &OsStr) -> bool {
        #[cfg(target_vendor = "apple")]
        {
            // One name in `dir`, as `open_file` holds it to elsewhere.
            let Ok(cname) = one(name) else { return false };
            // SAFETY: descriptors held open by the caller; a NUL-terminated name.
            unsafe { libc::fclonefileat(source.as_raw_fd(), dir.as_raw_fd(), cname.as_ptr(), 0) == 0 }
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let Ok(out) = open_file(dir, name, OpenFile::create_new(0o600)) else { return false };
            // SAFETY: two descriptors held open; FICLONE reads the source's.
            let cloned = unsafe { libc::ioctl(out.as_raw_fd(), libc::FICLONE, source.as_raw_fd()) } == 0;
            drop(out);
            if !cloned {
                let _ = remove_file(dir, name);
            }
            cloned
        }
        #[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "android")))]
        {
            let _ = (source, dir, name);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A folder the system stops listing with an error is not taken for one
    /// with nothing more in it; one that is gone is. The system is made to say
    /// so to this test's thread alone, by a filter of its calls.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_that_fails_to_be_listed_is_an_error() {
        /// What `names` says of `dir` where listing any folder ends in `errno`.
        fn names_failing(dir: &Dir, errno: libc::c_int) -> io::Result<Vec<std::ffi::OsString>> {
            let op = |code: u32, jf: u8, k: u32| libc::sock_filter { code: code as u16, jt: 0, jf, k };
            let mut filter = [
                // The call's number, the first of `seccomp_data`.
                op(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, 0),
                op(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, 1, libc::SYS_getdents64 as u32),
                op(libc::BPF_RET | libc::BPF_K, 0, libc::SECCOMP_RET_ERRNO | errno as u32),
                op(libc::BPF_RET | libc::BPF_K, 0, libc::SECCOMP_RET_ALLOW),
            ];
            let program = libc::sock_fprog { len: filter.len() as u16, filter: filter.as_mut_ptr() };
            let (one, none): (libc::c_ulong, libc::c_ulong) = (1, 0);
            // SAFETY: a program that outlives the calls, for this thread alone.
            let set = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, one, none, none, none) == 0 && libc::prctl(libc::PR_SET_SECCOMP, libc::c_ulong::from(libc::SECCOMP_MODE_FILTER), &program) == 0 };
            assert!(set, "{}", io::Error::last_os_error());
            names(dir)
        }
        let world = World::new("names-fail");
        std::fs::write(world.tree().join("there"), "").unwrap();
        let dir = open_path(&world.tree()).unwrap();
        let failing = |errno| std::thread::scope(|scope| scope.spawn(|| names_failing(&dir, errno)).join().unwrap());
        assert_eq!(failing(libc::EIO).unwrap_err().raw_os_error(), Some(libc::EIO));
        assert!(failing(libc::ENOENT).unwrap().is_empty());
        assert!(names(&dir).unwrap().contains(&"there".into()));
    }

    /// A socket is made in the folder held, not where a link put in its place leads,
    /// and the caller's own working folder is as it was.
    #[cfg(unix)]
    #[test]
    fn a_socket_is_bound_in_the_folder_held() {
        let world = World::new("bind-in");
        let (tree, aside) = (world.tree(), world.outside().join("aside"));
        let dir = open_path(&tree).unwrap();
        let here = std::env::current_dir().unwrap();
        std::fs::rename(&tree, &aside).unwrap();
        std::os::unix::fs::symlink(world.outside(), &tree).unwrap();
        let _listener = bind_in(&dir, "s".as_ref()).unwrap();
        assert!(!world.outside().join("s").exists());
        std::os::unix::net::UnixStream::connect(aside.join("s")).unwrap();
        assert_eq!(std::env::current_dir().unwrap(), here);
        assert_eq!(bind_in(&dir, "s".as_ref()).unwrap_err().kind(), io::ErrorKind::AddrInUse);
        for name in ["", ".", "..", "in/s", "/s"] {
            assert_eq!(bind_in(&dir, name.as_ref()).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{name}");
        }
    }

    /// A folder marked so that nobody may move it, nor what is in it, is unmarked;
    /// one a link leads to never is.
    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    #[test]
    fn a_folder_marked_unmovable_is_unmarked_never_through_a_link() {
        let world = World::new("unlock-in");
        let (tree, outside) = (world.tree(), world.outside());
        let dir = open_path(&tree).unwrap();
        let mark = |at: &Path, flag: &str| assert!(std::process::Command::new("chflags").arg(flag).arg(at).status().unwrap().success());
        for flag in ["uchg", "uappnd"] {
            let marked = tree.join(flag);
            std::fs::create_dir(&marked).unwrap();
            std::fs::write(marked.join("x"), b"x").unwrap();
            mark(&marked, flag);
            assert_eq!(rename(&dir, flag.as_ref(), "moved".as_ref()).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "the premise");
            unlock_dir_in(&dir, flag.as_ref()).unwrap();
            rename(&open_dir(&dir, flag.as_ref()).unwrap(), "x".as_ref(), "y".as_ref()).unwrap();
            rename(&dir, flag.as_ref(), format!("{flag}-moved").as_ref()).unwrap();
        }
        mark(&outside, "uchg");
        std::os::unix::fs::symlink(&outside, tree.join("link")).unwrap();
        let (linked, still) = (unlock_dir_in(&dir, "link".as_ref()), std::fs::write(outside.join("new"), b"x"));
        mark(&outside, "nouchg");
        assert!(linked.is_err() && still.is_err());
    }

    /// A socket's permissions are its own to have set, and a link's are nobody's;
    /// a lock is made once, and never where a link leads.
    #[cfg(unix)]
    #[test]
    fn a_socket_is_given_its_mode_and_a_lock_is_made_never_through_a_link() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let world = World::new("chmod-in");
        let (tree, kept) = (world.tree(), world.outside().join("kept"));
        let dir = open_path(&tree).unwrap();
        let mode = |at: &Path| std::fs::metadata(at).unwrap().permissions().mode() & 0o777;
        std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(tree.join("s")).unwrap();
        for wanted in [0o600, 0o640] {
            chmod_in(&dir, "s".as_ref(), wanted).unwrap();
            assert_eq!(mode(&tree.join("s")), wanted);
        }
        for name in ["link", "lock"] {
            symlink(&kept, tree.join(name)).unwrap();
        }
        assert_eq!(chmod_in(&dir, "link".as_ref(), 0o600).unwrap_err().raw_os_error(), Some(libc::ELOOP));
        assert_eq!(open_or_make(&dir, "lock".as_ref(), 0o600).unwrap_err().raw_os_error(), Some(libc::ELOOP));
        assert_eq!((mode(&kept), std::fs::read_to_string(&kept).unwrap().as_str()), (0o644, "the machine's own"));
        assert_eq!(chmod_in(&dir, "none".as_ref(), 0o600).unwrap_err().kind(), io::ErrorKind::NotFound);
        std::fs::remove_file(tree.join("lock")).unwrap();
        let made = open_or_make(&dir, "lock".as_ref(), 0o600).unwrap();
        assert_eq!(mode(&tree.join("lock")), 0o600);
        assert_eq!(fstat(&made).unwrap().identity, fstat(&open_or_make(&dir, "lock".as_ref(), 0o600).unwrap()).unwrap().identity);
    }

    /// A folder with one beside the tree to be removed (`tree`), which is to stay
    /// as it is (`outside`, a file `kept` in it).
    struct World(PathBuf);

    impl World {
        fn new(name: &str) -> World {
            let at = std::env::temp_dir().join(format!("pill-tree-{name}-{}-{:x}", std::process::id(), std::hash::RandomState::new().hash_one(name)));
            std::fs::create_dir_all(at.join("tree")).unwrap();
            std::fs::create_dir(at.join("outside")).unwrap();
            std::fs::write(at.join("outside").join("kept"), "the machine's own").unwrap();
            World(at)
        }

        fn tree(&self) -> PathBuf {
            self.0.join("tree")
        }

        fn outside(&self) -> PathBuf {
            self.0.join("outside")
        }

        /// The tree is gone, and nothing beside it was touched.
        fn only_the_tree_went(&self) {
            assert!(std::fs::symlink_metadata(self.tree()).is_err(), "the tree is still there");
            assert_eq!(std::fs::read_dir(&self.0).unwrap().count(), 1);
            assert_eq!(std::fs::read_dir(self.outside()).unwrap().count(), 1);
            assert_eq!(std::fs::read_to_string(self.outside().join("kept")).unwrap(), "the machine's own");
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = remove_tree(&self.0);
        }
    }

    fn file(dir: &Dir, name: &str) {
        drop(open_file(dir, name.as_ref(), OpenFile::create_new(0o600)).unwrap());
    }

    /// `depth` folders in one another under `top`, a file at the bottom, and here
    /// and there a folder with a file beside the next. The one at the bottom.
    fn nested(top: &Path, depth: usize) -> Dir {
        let mut here = open_path(top).unwrap();
        for level in 0..depth {
            if level % 100 == 0 {
                make_dir(&here, "b".as_ref(), 0o755).unwrap();
                file(&open_dir(&here, "b".as_ref()).unwrap(), "f");
            }
            make_dir(&here, "d".as_ref(), 0o755).unwrap();
            here = open_dir(&here, "d".as_ref()).unwrap();
        }
        file(&here, "leaf");
        here
    }

    /// As deep as a guest may well make one: on a stack no larger than a worker
    /// thread's, where a call for each folder ended the process.
    #[test]
    fn a_tree_of_thousands_of_folders_in_one_another_goes_on_a_small_stack() {
        // A call for each folder takes 190 bytes or more (`std`'s, as measured
        // on Linux; `remove_all` here, some 690): 2 MiB ends by 10,900 folders.
        // APFS takes ever longer to make one the deeper it is (minutes for
        // 12,500, a second for 1,000), so a Mac has fewer on a stack smaller
        // still: 131 bytes for each, where 128 KiB ends by 650.
        const DEEP: usize = if cfg!(target_os = "macos") { 1_000 } else { 12_500 };
        const STACK: usize = if cfg!(target_os = "macos") { 128 * 1024 } else { 2 * 1024 * 1024 };
        let w = World::new("deep");
        let bottom = nested(&w.tree(), DEEP);
        #[cfg(unix)]
        symlink(&w.outside(), &bottom, "out".as_ref()).unwrap();
        drop(bottom);
        let tree = w.tree();
        std::thread::Builder::new().stack_size(STACK).spawn(move || remove_tree(&tree)).unwrap().join().unwrap().unwrap();
        w.only_the_tree_went();
    }

    /// Just as deep as folders are held open, and one or two either side of it.
    #[test]
    fn a_tree_about_as_deep_as_folders_are_held_open_goes() {
        for depth in HELD - 2..=HELD + 2 {
            let w = World::new("held");
            drop(nested(&w.tree(), depth));
            remove_tree(&w.tree()).unwrap();
            w.only_the_tree_went();
        }
    }

    /// More in one folder than is listed at once, folders and files.
    #[test]
    fn a_folder_of_more_names_than_are_listed_at_once_goes() {
        let w = World::new("wide");
        for n in 0..LISTED * 2 + 7 {
            let at = w.tree().join(n.to_string());
            if n % 5 == 0 { std::fs::create_dir(at).unwrap() } else { std::fs::write(at, "").unwrap() }
        }
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    #[test]
    fn what_is_not_there_is_no_error_and_a_file_goes_as_one() {
        let w = World::new("none");
        remove_tree(&w.tree().join("none")).unwrap();
        remove_tree(&w.tree().join("none").join("nor this")).unwrap();
        let one = w.tree().join("one");
        std::fs::write(&one, "").unwrap();
        remove_tree(&one).unwrap();
        assert!(!one.exists());
        // Nothing but what has a name in a folder.
        for none in [Path::new(""), Path::new("/"), &w.tree().join("..")] {
            assert_eq!(remove_tree(none).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{}", none.display());
        }
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    /// Only a folder is made to outlive a crash by its name: a link, a file or a pipe there
    /// is refused, and never waited for.
    #[test]
    fn only_a_folder_is_synced_as_one() {
        let w = World::new("sync-dir");
        let held = open_path(&w.tree()).unwrap();
        std::fs::create_dir(w.tree().join("dir")).unwrap();
        sync_dir(&held, "dir".as_ref()).unwrap();
        assert_eq!(sync_dir(&held, "none".as_ref()).unwrap_err().kind(), io::ErrorKind::NotFound);
        std::fs::write(w.tree().join("file"), "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            std::os::unix::fs::symlink(w.outside(), w.tree().join("link")).unwrap();
            let pipe = std::ffi::CString::new(w.tree().join("pipe").as_os_str().as_bytes()).unwrap();
            // SAFETY: a NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
            assert!(sync_dir(&held, "pipe".as_ref()).is_err());
        }
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(w.tree().join("link")).arg(w.outside()).output().unwrap().status.success());
        for name in ["file", "link", "", "..", "dir/in"] {
            assert!(sync_dir(&held, name.as_ref()).is_err(), "{name}");
        }
        drop(held);
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    /// By its path too, where a link is followed: what is no folder is refused, and a pipe,
    /// though nobody writes to it, is never waited for.
    #[cfg(unix)]
    #[test]
    fn only_a_folder_is_synced_as_one_by_its_path() {
        use std::os::unix::ffi::OsStrExt;
        let w = World::new("sync-path");
        let at = |name: &str| w.tree().join(name);
        std::fs::create_dir(at("dir")).unwrap();
        std::fs::write(at("file"), "").unwrap();
        let pipe = std::ffi::CString::new(at("pipe").as_os_str().as_bytes()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        for name in ["dir", "file", "pipe", "none"] {
            std::os::unix::fs::symlink(at(name), at(&format!("to-{name}"))).unwrap();
        }
        for (name, synced) in [("dir", true), ("to-dir", true), ("file", false), ("to-file", false), ("pipe", false), ("to-pipe", false), ("none", false), ("to-none", false)] {
            let (path, (told, tells)) = (at(name), std::sync::mpsc::channel());
            std::thread::spawn(move || told.send(crate::sealed_root::sync_dir(&path).is_ok()));
            assert_eq!(tells.recv_timeout(std::time::Duration::from_secs(10)), Ok(synced), "{name}");
        }
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    /// Every name in a folder goes, however few are listed at a time, and the
    /// folder stays.
    #[test]
    fn a_folder_is_emptied_of_more_names_than_are_listed_at_once() {
        let w = World::new("empty-wide");
        let held = open_path(&w.tree()).unwrap();
        for most in [1, 2, 7, LISTED] {
            for n in 0..40 {
                let at = w.tree().join(n.to_string());
                if n % 5 == 0 { std::fs::create_dir_all(at.join("in/deep")).unwrap() } else { std::fs::write(at, "").unwrap() }
            }
            empty_by(&held, most).unwrap();
            assert_eq!(std::fs::read_dir(w.tree()).unwrap().count(), 0, "{most} at a time");
        }
        empty_in(&held).unwrap();
        drop(held);
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    /// Only an empty folder goes: never one with something in it, a file, or
    /// a link, nor what that leads to.
    #[test]
    fn only_an_empty_folder_is_taken_away_as_one() {
        let w = World::new("empty-one");
        let held = open_path(&w.tree()).unwrap();
        std::fs::create_dir_all(w.tree().join("full").join("in")).unwrap();
        std::fs::write(w.tree().join("file"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(w.outside(), w.tree().join("link")).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(w.tree().join("link")).arg(w.outside()).output().unwrap().status.success());
        for name in ["full", "file", "link"] {
            assert!(remove_empty_in(&held, name.as_ref()).is_err(), "{name}");
            assert!(w.tree().join(name).symlink_metadata().is_ok(), "{name}");
        }
        // Nor by a name that is a path: neither the folder held itself, nor an
        // empty one further in or past the link.
        std::fs::create_dir(w.outside().join("in")).unwrap();
        let inner = open_path(&w.tree().join("full").join("in")).unwrap();
        let mut paths = vec!["", ".", "..", "full/in", "link/in", "in/", "/"];
        if cfg!(windows) {
            paths.extend([r"full\in", r"link\in", r"in\", r"\", "C:", r"C:\in"]);
        }
        for path in paths {
            for dir in [&held, &inner] {
                assert_eq!(remove_empty_in(dir, path.as_ref()).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{path:?}");
            }
        }
        drop(inner);
        assert!(w.tree().join("full").join("in").is_dir());
        std::fs::remove_dir(w.outside().join("in")).unwrap();
        std::fs::remove_dir(w.tree().join("full").join("in")).unwrap();
        #[cfg(windows)]
        {
            let mut read_only = std::fs::metadata(w.tree().join("full")).unwrap().permissions();
            read_only.set_readonly(true);
            std::fs::set_permissions(w.tree().join("full"), read_only).unwrap();
        }
        remove_empty_in(&held, "full".as_ref()).unwrap();
        assert!(w.tree().join("full").symlink_metadata().is_err());
        drop(held);
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    /// What will not go (a file another program holds) stays alone: what is
    /// listed after it goes all the same, and the error is told.
    #[cfg(windows)]
    #[test]
    fn what_will_not_go_keeps_nothing_beside_it() {
        use std::os::windows::fs::OpenOptionsExt;
        let w = World::new("empty-stuck");
        let held = open_path(&w.tree()).unwrap();
        for n in 0..40 {
            std::fs::write(w.tree().join(format!("{n:02}")), "").unwrap();
        }
        // (Listed first, more of them than are listed at a time.)
        let stuck: Vec<_> = (0..5).map(|n| std::fs::OpenOptions::new().read(true).share_mode(0).open(w.tree().join(format!("{n:02}"))).unwrap()).collect();
        for most in [2, LISTED] {
            assert!(empty_by(&held, most).is_err());
            assert_eq!(std::fs::read_dir(w.tree()).unwrap().count(), stuck.len(), "{most} at a time");
        }
        drop(stuck);
        empty_in(&held).unwrap();
        assert_eq!(std::fs::read_dir(w.tree()).unwrap().count(), 0);
        drop(held);
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    /// By the folder held open: what is put at its path meanwhile is not
    /// touched, and a name that is a path is refused.
    #[test]
    fn a_tree_in_a_folder_held_open_goes_from_that_one_wherever_it_is_moved() {
        let w = World::new("in-held");
        let was = w.tree().join("was");
        std::fs::create_dir_all(was.join("in").join("deep")).unwrap();
        let held = open_path(&was).unwrap();
        std::fs::rename(&was, w.tree().join("moved")).unwrap();
        std::fs::create_dir_all(was.join("in")).unwrap();
        for path in ["", ".", "..", "in/deep", "../was", "/"] {
            assert_eq!(remove_tree_in(&held, path.as_ref()).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{path:?}");
        }
        remove_tree_in(&held, "in".as_ref()).unwrap();
        remove_tree_in(&held, "in".as_ref()).unwrap();
        assert_eq!(std::fs::read_dir(w.tree().join("moved")).unwrap().count(), 0, "gone from the folder held");
        assert!(was.join("in").is_dir(), "the one in its place is left");
        drop(held);
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    /// A link goes itself, wherever it is: what it leads to stays.
    #[cfg(unix)]
    #[test]
    fn a_link_goes_itself_and_what_it_leads_to_stays() {
        use std::os::unix::fs::symlink;
        let w = World::new("links");
        std::fs::create_dir(w.tree().join("in")).unwrap();
        for dir in [w.tree(), w.tree().join("in")] {
            symlink(w.outside(), dir.join("folder")).unwrap();
            symlink(w.outside().join("kept"), dir.join("file")).unwrap();
            symlink("nowhere", dir.join("nothing")).unwrap();
            symlink("..", dir.join("up")).unwrap();
        }
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
        // In the tree's own place too.
        symlink(w.outside(), w.tree()).unwrap();
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
        // But the way there may lead through one.
        symlink(&w.0, w.outside().join("way")).unwrap();
        std::fs::create_dir(w.tree()).unwrap();
        remove_tree(&w.outside().join("way").join("tree")).unwrap();
        std::fs::remove_file(w.outside().join("way")).unwrap();
        w.only_the_tree_went();
    }

    /// Folders a guest let nobody into, or nothing be taken from; and what is
    /// neither a file nor a folder.
    #[cfg(unix)]
    #[test]
    fn a_folder_its_owner_may_not_enter_or_change_goes() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new("shut");
        drop(nested(&w.tree(), HELD + 3));
        let _socket = std::os::unix::net::UnixListener::bind(w.tree().join("s")).unwrap();
        let mut at = w.tree();
        let mut all = vec![at.clone()];
        for _ in 0..HELD + 3 {
            at.push("d");
            all.push(at.clone());
        }
        for (n, at) in all.iter().enumerate().rev() {
            std::fs::set_permissions(at, std::fs::Permissions::from_mode([0o000, 0o500, 0o300][n % 3])).unwrap();
        }
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    /// A junction, which anyone may make, goes itself; so does what is read-only,
    /// and what has a name Windows would take for another.
    #[cfg(windows)]
    #[test]
    fn a_junction_goes_itself_and_what_it_leads_to_stays() {
        let w = World::new("junction");
        std::fs::create_dir(w.tree().join("in")).unwrap();
        let junction = |at: PathBuf| {
            let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&at).arg(w.outside()).output().unwrap();
            assert!(made.status.success(), "{made:?}");
        };
        junction(w.tree().join("one"));
        junction(w.tree().join("in").join("two"));
        for at in [w.tree().join("in").join("read-only"), w.tree().join("in")] {
            if !at.exists() {
                std::fs::write(&at, "").unwrap();
            }
            let set = std::process::Command::new("attrib").arg("+R").arg(&at).output().unwrap();
            assert!(set.status.success(), "{set:?}");
        }
        for odd in ["aux", "dot.", "space "] {
            let at = format!(r"\\?\{}\{odd}", w.tree().display());
            std::fs::create_dir(&at).unwrap();
            std::fs::write(format!(r"{at}\{odd}"), "").unwrap();
        }
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
        // In the tree's own place too.
        junction(w.tree());
        remove_tree(&w.tree()).unwrap();
        w.only_the_tree_went();
    }

    /// A copy is made under one name in the folder it is given, never where a
    /// path in that name leads, on every system.
    #[cfg(unix)]
    #[test]
    fn a_clone_is_named_in_its_folder_alone() {
        let root = std::env::temp_dir().join(format!("pill-clone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("in")).unwrap();
        std::fs::write(root.join("source"), "bytes").unwrap();
        let (source, dir) = (std::fs::File::open(root.join("source")).unwrap(), open_path(&root.join("in")).unwrap());
        let outside = root.join("absolute");
        for name in ["../out", "..", ".", "", "a/b", outside.to_str().unwrap()] {
            assert!(!clone_file(&source, &dir, OsStr::new(name)), "{name:?}");
        }
        assert!(!root.join("out").exists() && !outside.exists());
        // One name is, where the disk can.
        if clone_file(&source, &dir, OsStr::new("copy")) {
            assert_eq!(std::fs::read_to_string(root.join("in/copy")).unwrap(), "bytes");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_passed_through_is_reached_by_no_link_and_renames_over_nothing() {
        let root = std::env::temp_dir().join(format!("pill-pass-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        let root = root.canonicalize().unwrap();
        std::os::unix::fs::symlink(root.join("a"), root.join("link")).unwrap();
        assert!(open_root_through(&root.join("link/b")).is_err_and(|err| crate::sealed_root::is_link_or_not_dir(&err)));
        assert!(open_root_through(&root.join("link")).is_err() && open_root_through(Path::new("a")).is_err());
        assert!(stat(&open_root_through(Path::new("/")).unwrap(), OsStr::new("..")).is_err());
        let dir = open_root_through(&root.join("a/b")).unwrap();
        for name in ["one", "two"] {
            drop(open_file(&dir, OsStr::new(name), OpenFile::create_new(0o600)).unwrap());
        }
        let (one, two, three) = (OsStr::new("one"), OsStr::new("two"), OsStr::new("three"));
        assert_eq!(link_between(&dir, one, &dir, two).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        if let Some(Err(err)) = rename_new_between(&dir, one, &dir, two) {
            assert!(err.kind() == io::ErrorKind::AlreadyExists || matches!(err.raw_os_error(), Some(libc::EINVAL | libc::ENOTSUP | libc::ENOSYS)), "{err}");
        }
        link_between(&dir, one, &dir, three).unwrap();
        assert_eq!(stat(&dir, three).unwrap().links, 2);
        assert!(link_between(&dir, OsStr::new("../b/one"), &dir, OsStr::new("four")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
