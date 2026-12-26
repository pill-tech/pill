//! A folder held open: what is done in it is done in that one, wherever a link
//! put in its place, or on the way to it, leads. (Windows: told by its path
//! before each call, as nothing here is held open there.)

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use crate::at;

#[derive(Debug)]
pub struct Folder {
    path: PathBuf,
    #[cfg(unix)]
    fd: std::os::fd::OwnedFd,
}

#[cfg(unix)]
impl std::os::fd::AsFd for Folder {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

#[cfg(unix)]
impl Folder {
    /// The folder at `path`, a path as it really is (canonical): refused when
    /// a link is in its place, or on the way to it.
    pub fn open(path: &Path) -> io::Result<Folder> {
        Ok(Folder { path: path.to_path_buf(), fd: at::folder(path)? })
    }

    /// The folder `name` in it, never through a link.
    pub fn inner(&self, name: &OsStr) -> io::Result<Folder> {
        Ok(Folder { path: self.path.join(name), fd: at::through(&self.fd, name)? })
    }

    /// Makes the folder `name` in it, never one that is there.
    pub fn make(&self, name: &OsStr) -> io::Result<Folder> {
        at::make_folder(&self.fd, name)?;
        self.inner(name)
    }

    /// Which folder it is: its device and inode, where the system gives them.
    pub fn id(&self) -> Option<(u64, u64)> {
        at::id(&self.fd).ok()
    }

    pub fn is_empty(&self) -> io::Result<bool> {
        at::is_empty(&self.fd)
    }

    /// The same folder, held open by another descriptor.
    pub fn try_clone(&self) -> io::Result<Folder> {
        Ok(Folder { path: self.path.clone(), fd: self.fd.try_clone()? })
    }

    /// The file `name` in it, never where a link there leads: an error for
    /// one of more than `most` bytes, or anything but a file.
    pub fn read(&self, name: &OsStr, most: u64) -> io::Result<Vec<u8>> {
        let file = at::open_file(&self.fd, name)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        crate::read_all(file, most)
    }

    /// Makes the file `name` in it, to write: never one that is there.
    pub fn create(&self, name: &OsStr) -> io::Result<File> {
        at::make_file(&self.fd, name)
    }

    /// Renames the file `from` in it to `to`, over one that is there.
    pub fn rename(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        at::rename(&self.fd, from, to)
    }

    /// Takes away the file `name` in it, or a link itself.
    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        at::remove(&self.fd, name, false)
    }

    /// Takes away the folder `name` in it: only an empty one, never a link.
    pub fn remove_folder(&self, name: &OsStr) -> io::Result<()> {
        at::remove(&self.fd, name, true)
    }

    /// The file `name` in it is `bytes`: written as `beside` first, made
    /// anew, with the mode of the one it takes the place of.
    pub(crate) fn put(&self, beside: &OsStr, name: &OsStr, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let mut file = self.create(beside)?;
        let written = file.write_all(bytes);
        if let Some(mode) = at::file_mode(&self.fd, name) {
            let _ = file.set_permissions(std::fs::Permissions::from_mode(mode));
        }
        drop(file);
        let put = written.and_then(|()| self.rename(beside, name));
        if put.is_err() {
            let _ = self.remove(beside);
        }
        put
    }
}

#[cfg(not(unix))]
impl Folder {
    pub fn open(path: &Path) -> io::Result<Folder> {
        let is = path.symlink_metadata()?;
        if !is.is_dir() || path.canonicalize()? != path {
            return Err(io::Error::other("is a link, or no folder"));
        }
        Ok(Folder { path: path.to_path_buf() })
    }

    pub fn inner(&self, name: &OsStr) -> io::Result<Folder> {
        Folder::open(&self.path.join(name))
    }

    pub fn make(&self, name: &OsStr) -> io::Result<Folder> {
        std::fs::create_dir(self.path.join(name))?;
        self.inner(name)
    }

    pub fn id(&self) -> Option<(u64, u64)> {
        None
    }

    pub fn is_empty(&self) -> io::Result<bool> {
        Ok(std::fs::read_dir(&self.path)?.next().is_none())
    }

    pub fn try_clone(&self) -> io::Result<Folder> {
        Ok(Folder { path: self.path.clone() })
    }

    pub fn read(&self, name: &OsStr, most: u64) -> io::Result<Vec<u8>> {
        crate::small_file(&self.path.join(name), most)
    }

    pub fn create(&self, name: &OsStr) -> io::Result<File> {
        File::options().write(true).create_new(true).open(self.path.join(name))
    }

    pub fn rename(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        std::fs::rename(self.path.join(from), self.path.join(to))
    }

    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        std::fs::remove_file(self.path.join(name))
    }

    pub fn remove_folder(&self, name: &OsStr) -> io::Result<()> {
        std::fs::remove_dir(self.path.join(name))
    }

    pub(crate) fn put(&self, beside: &OsStr, name: &OsStr, bytes: &[u8]) -> io::Result<()> {
        crate::put(&self.path.join(beside), &self.path.join(name), bytes)
    }
}

impl Folder {
    /// Where it was as it was opened.
    pub fn path(&self) -> &Path {
        &self.path
    }
}
