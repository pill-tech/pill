//! What is done to names in a folder held open, so that no link put on the
//! way to it, or in its place, leads anywhere: each call is relative to the
//! folder's descriptor and names one thing in it.

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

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

/// One name in a folder: never empty, `.`, `..`, nor with a `/` in it.
fn one(name: &OsStr) -> io::Result<CString> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes == b"." || bytes == b".." || bytes.contains(&b'/') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{name:?} is not one name")));
    }
    c(name)
}

fn done(ret: libc::c_int) -> io::Result<()> {
    if ret < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn opened(ret: libc::c_int) -> io::Result<OwnedFd> {
    done(ret)?;
    // SAFETY: a descriptor the call just opened, owned by nothing else.
    Ok(unsafe { OwnedFd::from_raw_fd(ret) })
}

/// The folder at `path`, a path as it really is (canonical), opened a part at
/// a time from `/` and never through a link: to go through, not to be read.
pub fn folder(path: &Path) -> io::Result<OwnedFd> {
    let slash = c(OsStr::new("/"))?;
    // SAFETY: a NUL-terminated path; the flags open nothing to read or write.
    let mut here = opened(unsafe { libc::open(slash.as_ptr(), SEARCH | libc::O_DIRECTORY | libc::O_CLOEXEC) })?;
    for part in path.components() {
        match part {
            Component::RootDir => {}
            Component::Normal(name) => here = open_folder(&here, name, SEARCH)?,
            _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a plain full path", path.display()))),
        }
    }
    Ok(here)
}

fn open_folder(dir: &OwnedFd, name: &OsStr, how: libc::c_int) -> io::Result<OwnedFd> {
    let name = one(name)?;
    // SAFETY: a NUL-terminated name relative to a descriptor held open.
    opened(unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), how | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) })
}

/// The folder `name` in `dir`, never through a link.
pub fn inner(dir: &OwnedFd, name: &OsStr) -> io::Result<OwnedFd> {
    open_folder(dir, name, libc::O_RDONLY)
}

/// Makes the folder `name` in `dir`: never one that is there, or a link.
pub fn make_folder(dir: &OwnedFd, name: &OsStr) -> io::Result<()> {
    let name = one(name)?;
    // SAFETY: a NUL-terminated name relative to a descriptor held open.
    done(unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o777) })
}

/// Makes the file `name` in `dir`, to write: never one that is there, nor
/// where a link there leads.
pub fn make_file(dir: &OwnedFd, name: &OsStr) -> io::Result<File> {
    let name = one(name)?;
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: a NUL-terminated name relative to a descriptor held open, and
    // the mode `O_CREAT` reads.
    opened(unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags, 0o666 as libc::c_uint) }).map(File::from)
}

/// Whether anything is at `name` in `dir`, a link itself.
pub fn is_there(dir: &OwnedFd, name: &OsStr) -> bool {
    let Ok(name) = one(name) else { return false };
    // SAFETY: plain data, for the call to fill.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-terminated name relative to a descriptor held open.
    unsafe { libc::fstatat(dir.as_raw_fd(), name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) == 0 }
}

/// Makes `name` in `dir` a link that says `text`.
pub fn make_link(text: &OsStr, dir: &OwnedFd, name: &OsStr) -> io::Result<()> {
    let (text, name) = (c(text)?, one(name)?);
    // SAFETY: NUL-terminated strings, the name relative to a descriptor held
    // open.
    done(unsafe { libc::symlinkat(text.as_ptr(), dir.as_raw_fd(), name.as_ptr()) })
}

/// Takes away `name` in `dir`: a file or a link itself, or (`folder`) an
/// empty folder.
pub fn remove(dir: &OwnedFd, name: &OsStr, folder: bool) -> io::Result<()> {
    let name = one(name)?;
    // SAFETY: a NUL-terminated name relative to a descriptor held open.
    done(unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), if folder { libc::AT_REMOVEDIR } else { 0 }) })
}

/// Moves the folder at `from` (a path no one else writes on the way to) to
/// `name` in `dir`: over nothing but an empty folder.
pub fn move_folder(from: &Path, dir: &OwnedFd, name: &OsStr) -> io::Result<()> {
    let (from, name) = (c(from.as_os_str())?, one(name)?);
    // SAFETY: a NUL-terminated path, and a name relative to a descriptor held
    // open.
    done(unsafe { libc::renameat(libc::AT_FDCWD, from.as_ptr(), dir.as_raw_fd(), name.as_ptr()) })
}
