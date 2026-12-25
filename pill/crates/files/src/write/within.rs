//! A folder held open while what is in it is looked at, read, made, moved or
//! removed: a file saved is reached by its name in the folder that was
//! checked, never by a path walked again.
//!
//! A path checked and then used is two walks of it: between them a folder
//! on the way may be swapped for a link, and the second one ends in another
//! folder (`~/.ssh`, Pill's own data). On Unix a folder is opened once, a
//! part at a time from `/` and never through a link
//! ([`at::open_root_through`]), and each call after is relative to its
//! descriptor (`openat`, `fstatat`, `linkat`, `renameat`, `unlinkat`). Its
//! name may come to mean another folder meanwhile: what is done is done in
//! this one.
//!
//! Elsewhere each call is by path, as it was: never through a reparse point
//! at its end, the folder looked at again just before.

use std::ffi::OsStr;
use std::fs::File;
use std::path::Path;

#[cfg(unix)]
use pill_platform::sealed_root::at;

use super::{EntryKind, Fingerprint};
use crate::{Kept, Walls};

/// What a name in a folder is, itself: never where a link leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Entry(EntryKind),
    Link,
    Other,
}

/// What is under a name, as it is now.
#[derive(Clone, Copy, Debug)]
pub(super) struct Looked {
    pub kind: Kind,
    pub len: u64,
    pub readonly: bool,
    /// Its permissions (`0o777`), where the system has them.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub mode: u32,
}

pub(super) struct Within {
    #[cfg(not(unix))]
    path: std::path::PathBuf,
    #[cfg(unix)]
    dir: at::Dir,
}

impl Within {
    /// The folder at `path`, a path as it really is (resolved): a link put on
    /// the way since is refused ([`pill_platform::sealed_root::is_link_or_not_dir`]).
    pub fn open(path: &Path) -> std::io::Result<Within> {
        Ok(Within {
            #[cfg(not(unix))]
            path: path.to_path_buf(),
            #[cfg(unix)]
            dir: at::open_root_through(path)?,
        })
    }

    /// Whether the file at `name` now is one `walls` keep, by what it really is
    /// ([`Walls::keeps`]).
    pub fn kept(&self, name: &OsStr, walls: &Walls) -> std::io::Result<Option<Kept>> {
        #[cfg(unix)]
        {
            match at::stat(&self.dir, name) {
                Ok(now) if now.kind == at::Kind::File => Ok(walls.keeps_identity((now.id[0], now.id[1]), now.links)),
                Ok(_) => Ok(None),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(err) => Err(err),
            }
        }
        #[cfg(not(unix))]
        {
            match self.read(name) {
                Ok(file) => Ok(walls.keeps(&file)),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(err) => Err(err),
            }
        }
    }
}

#[cfg(unix)]
impl Within {
    pub fn look(&self, name: &OsStr) -> std::io::Result<Looked> {
        let now = at::stat(&self.dir, name)?;
        let kind = match now.kind {
            at::Kind::File => Kind::Entry(EntryKind::File),
            at::Kind::Dir => Kind::Entry(EntryKind::Folder),
            at::Kind::Link => Kind::Link,
            at::Kind::Other => Kind::Other,
        };
        Ok(Looked { kind, len: now.len, readonly: now.mode & 0o222 == 0, mode: now.mode })
    }

    /// The plain file at `name` now, told apart from any other; none when
    /// there is none.
    pub fn seen(&self, name: &OsStr) -> Option<Fingerprint> {
        at::stat(&self.dir, name).ok().filter(|now| now.kind == at::Kind::File).map(|now| Fingerprint::of_stat(&now))
    }

    /// Opened to read, never through a link and never waiting (what is no
    /// file opens at once, to be refused).
    pub fn read(&self, name: &OsStr) -> std::io::Result<File> {
        at::open_file(&self.dir, name, at::OpenFile::read().nonblocking())
    }

    /// Opened to write, nothing cut; as [`Within::read`].
    pub fn write(&self, name: &OsStr) -> std::io::Result<File> {
        at::open_file(&self.dir, name, at::OpenFile::write().nonblocking())
    }

    /// Made anew, only the node's user may read it.
    pub fn create_private(&self, name: &OsStr) -> std::io::Result<File> {
        at::open_file(&self.dir, name, at::OpenFile::create_new(0o600))
    }

    /// Another name for the file `from`, `to` in `there`: never over what is
    /// there.
    pub fn link(&self, from: &OsStr, there: &Within, to: &OsStr) -> std::io::Result<()> {
        at::link_between(&self.dir, from, &there.dir, to)
    }

    pub fn rename(&self, from: &OsStr, there: &Within, to: &OsStr) -> std::io::Result<()> {
        at::rename_between(&self.dir, from, &there.dir, to)
    }

    /// [`Within::rename`] at once and only while nothing is at `to`; none
    /// where this system has no such call.
    pub fn rename_new(&self, from: &OsStr, there: &Within, to: &OsStr) -> Option<std::io::Result<()>> {
        at::rename_new_between(&self.dir, from, &there.dir, to)
    }

    pub fn remove_file(&self, name: &OsStr) -> std::io::Result<()> {
        at::remove_file(&self.dir, name)
    }

    pub fn remove_dir(&self, name: &OsStr) -> std::io::Result<()> {
        at::remove_dir(&self.dir, name)
    }

    pub fn make_dir(&self, name: &OsStr) -> std::io::Result<()> {
        at::make_dir(&self.dir, name, 0o777)
    }
}

#[cfg(not(unix))]
impl Within {
    pub fn look(&self, name: &OsStr) -> std::io::Result<Looked> {
        let now = std::fs::symlink_metadata(self.path.join(name))?;
        let kind = match now.file_type() {
            is if is.is_symlink() => Kind::Link,
            is if is.is_file() => Kind::Entry(EntryKind::File),
            is if is.is_dir() => Kind::Entry(EntryKind::Folder),
            _ => Kind::Other,
        };
        Ok(Looked { kind, len: now.len(), readonly: now.permissions().readonly(), mode: 0 })
    }

    pub fn seen(&self, name: &OsStr) -> Option<Fingerprint> {
        Fingerprint::at(&self.path.join(name))
    }

    pub fn read(&self, name: &OsStr) -> std::io::Result<File> {
        super::open_read(&self.path.join(name))
    }

    pub fn write(&self, name: &OsStr) -> std::io::Result<File> {
        pill_platform::sealed_root::open_no_follow(std::fs::OpenOptions::new().write(true), &self.path.join(name), false)
    }

    pub fn create_private(&self, name: &OsStr) -> std::io::Result<File> {
        super::create_private(&self.path.join(name))
    }

    pub fn link(&self, from: &OsStr, there: &Within, to: &OsStr) -> std::io::Result<()> {
        std::fs::hard_link(self.path.join(from), there.path.join(to))
    }

    pub fn rename(&self, from: &OsStr, there: &Within, to: &OsStr) -> std::io::Result<()> {
        std::fs::rename(self.path.join(from), there.path.join(to))
    }

    pub fn rename_new(&self, _from: &OsStr, _there: &Within, _to: &OsStr) -> Option<std::io::Result<()>> {
        None
    }

    pub fn remove_file(&self, name: &OsStr) -> std::io::Result<()> {
        std::fs::remove_file(self.path.join(name))
    }

    pub fn remove_dir(&self, name: &OsStr) -> std::io::Result<()> {
        std::fs::remove_dir(self.path.join(name))
    }

    pub fn make_dir(&self, name: &OsStr) -> std::io::Result<()> {
        std::fs::create_dir(self.path.join(name))
    }
}
