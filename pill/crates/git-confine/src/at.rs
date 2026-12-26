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
    // (Else it would be looked for from `/`.)
    if !path.is_absolute() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a full path", path.display())));
    }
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

/// The folder `name` in `dir`, never through a link: to go through, not to
/// be read.
pub fn through(dir: &OwnedFd, name: &OsStr) -> io::Result<OwnedFd> {
    open_folder(dir, name, SEARCH)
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

/// The file `name` in `dir`, to read: never where a link there leads, nor
/// waited on (a pipe's other end).
pub fn open_file(dir: &OwnedFd, name: &OsStr) -> io::Result<File> {
    let name = one(name)?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    // SAFETY: a NUL-terminated name relative to a descriptor held open.
    opened(unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) }).map(File::from)
}

/// Whether anything is at `name` in `dir`, a link itself.
pub fn is_there(dir: &OwnedFd, name: &OsStr) -> bool {
    let Ok(name) = one(name) else { return false };
    // SAFETY: plain data, for the call to fill.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-terminated name relative to a descriptor held open.
    unsafe { libc::fstatat(dir.as_raw_fd(), name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) == 0 }
}

/// The mode of the file `name` in `dir`; none for a link, or anything else.
pub fn file_mode(dir: &OwnedFd, name: &OsStr) -> Option<u32> {
    let name = one(name).ok()?;
    // SAFETY: plain data, for the call to fill.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-terminated name relative to a descriptor held open.
    let told = unsafe { libc::fstatat(dir.as_raw_fd(), name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } == 0;
    // (Some systems' `mode_t` is a `u16`.)
    #[allow(clippy::unnecessary_cast)]
    let mode = st.st_mode as u32;
    #[allow(clippy::unnecessary_cast)]
    let is_file = mode & libc::S_IFMT as u32 == libc::S_IFREG as u32;
    (told && is_file).then_some(mode & 0o7777)
}

/// Which folder `dir` is: its device and inode.
pub fn id(dir: &OwnedFd) -> io::Result<(u64, u64)> {
    // SAFETY: plain data, for the call to fill.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: a descriptor held open.
    done(unsafe { libc::fstat(dir.as_raw_fd(), &mut st) })?;
    // (As `MetadataExt::{dev, ino}` read them.)
    #[allow(clippy::unnecessary_cast)]
    Ok((st.st_dev as u64, st.st_ino as u64))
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
    #[cfg(target_os = "android")]
    unsafe {
        *libc::__errno() = 0;
    }
    // SAFETY: as above.
    #[cfg(any(target_vendor = "apple", target_os = "freebsd"))]
    unsafe {
        *libc::__error() = 0;
    }
}

/// Whether nothing is in `dir`: an error where that cannot be told.
pub fn is_empty(dir: &OwnedFd) -> io::Result<bool> {
    // SAFETY: a NUL-terminated name relative to a descriptor held open.
    let read = opened(unsafe { libc::openat(dir.as_raw_fd(), c".".as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) })?;
    // SAFETY: a folder's descriptor, which the stream owns from here.
    let stream = unsafe { libc::fdopendir(read.as_raw_fd()) };
    if stream.is_null() {
        return Err(io::Error::last_os_error());
    }
    std::mem::forget(read);
    let empty = nothing_in(stream);
    // SAFETY: an open stream, closed once, and its descriptor with it.
    unsafe { libc::closedir(stream) };
    empty
}

/// Whether the folder `stream`, open and read by this alone, lists nothing.
fn nothing_in(stream: *mut libc::DIR) -> io::Result<bool> {
    loop {
        no_error();
        // SAFETY: an open stream, as its caller says.
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            // The end of it, or an error: only `errno` tells them apart.
            let e = io::Error::last_os_error();
            return if e.raw_os_error() == Some(0) { Ok(true) } else { Err(e) };
        }
        // SAFETY: an entry, NUL-terminated, good until the next is read.
        let name = unsafe { std::ffi::CStr::from_ptr((*entry).d_name.as_ptr()) };
        if name != c"." && name != c".." {
            return Ok(false);
        }
    }
}

/// Renames `from` in `dir` to `to` there, over a file that is.
pub fn rename(dir: &OwnedFd, from: &OsStr, to: &OsStr) -> io::Result<()> {
    let (from, to) = (one(from)?, one(to)?);
    // SAFETY: NUL-terminated names relative to a descriptor held open.
    done(unsafe { libc::renameat(dir.as_raw_fd(), from.as_ptr(), dir.as_raw_fd(), to.as_ptr()) })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_opened_by_its_full_path_alone() {
        assert!(folder(Path::new("/")).is_ok());
        for path in ["usr", "", ".", "usr/bin", "/usr/../usr"] {
            assert_eq!(folder(Path::new(path)).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{path:?}");
        }
    }

    /// A folder that cannot be read is not an empty one.
    #[test]
    fn a_folder_that_cannot_be_read_is_not_said_to_be_empty() {
        let at = std::env::temp_dir().join(format!("pill-git-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir(&at).unwrap();
        let held = folder(&at.canonicalize().unwrap()).unwrap();
        no_error();
        assert!(is_empty(&held).unwrap());
        // One left over from before is not this call's.
        assert!(File::open(at.join("none")).is_err());
        assert!(is_empty(&held).unwrap());

        let read = inner(&folder(&std::env::temp_dir().canonicalize().unwrap()).unwrap(), at.file_name().unwrap()).unwrap();
        std::fs::write(at.join("file"), "x").unwrap();
        assert!(!is_empty(&held).unwrap());
        let file = File::open(at.join("file")).unwrap();
        // SAFETY: a folder's descriptor, the stream's from here; then a
        // file's put in its place, which no folder can be read from.
        unsafe {
            let stream = libc::fdopendir(std::os::fd::IntoRawFd::into_raw_fd(read));
            assert!(!stream.is_null());
            assert!(libc::dup2(file.as_raw_fd(), libc::dirfd(stream)) >= 0);
            assert!(nothing_in(stream).is_err());
            libc::closedir(stream);
        }
        let _ = std::fs::remove_dir_all(at);
    }
}
