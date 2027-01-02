//! Owner-only folders and files: Pill's records, keys, settings and grants
//! live in them, so no other user of the machine may read or swap them.
//!
//! - Unix (here): folders `0o700`, files `0o600` created new with
//!   `O_NOFOLLOW`, checked as owned by this user with no group or other
//!   bits and not a symbolic link; atomic replace syncs the new file, then
//!   `rename(2)`, then syncs the folder.
//! - Windows (here): a protected owner-only DACL (this user, full
//!   control, nothing inherited from above) given at create through the
//!   create call's security attributes (`CreateFileW`/`CreateDirectoryW`),
//!   so there is no moment the new file or folder is open to others; a
//!   folder's entry is inheritable, so what is made in it later is owner-only
//!   too. A new file is opened shared for delete alone. Checked through a
//!   handle opened on the name itself (`FILE_FLAG_OPEN_REPARSE_POINT`): a
//!   symbolic link or junction is refused, an owner other than this user,
//!   SYSTEM or the Administrators is refused, and so is any entry that lets
//!   another account in further than its attributes. Atomic replace is
//!   `FlushFileBuffers`, then `ReplaceFileW` with a short backoff while
//!   another handle (an indexer, a virus scanner) holds either file, or
//!   `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` when
//!   there is no file to replace yet (`ReplaceFileW` needs one) or the one
//!   there is a link. `ReplaceFileW` keeps the replaced file's DACL, so a
//!   private `from` first makes the file it replaces private, and the result
//!   is checked. The DACL code is the hub's (`keys/os_store.rs`), lifted
//!   here ([`windows`]) so the hub and the node share one tested seam.
//!
//! # Trusted parents
//!
//! A private file is private only inside a private folder: the checks look
//! at the file, not at the folders above it, so a folder another user can
//! write lets them rename or replace what is in it. Make the folder with
//! [`PrivateStorage::create_dir_private`] first and keep its files in it.
//! (Unix mode bits are what is checked: a macOS ACL added with `chmod +a`
//! does not show in them; Linux ACLs do, through the group bits' mask.)
//!
//! # Locks
//!
//! File locks are std's ([`File::lock`], [`File::try_lock`]): advisory
//! `flock` on Unix, `LockFileEx` on Windows, released when the file closes.
//! On Windows the lock is *mandatory* (a locked file refuses other handles'
//! reads and writes), so lock a dedicated lock file beside the data, never
//! the data file itself; do the same on Unix so both behave alike.

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;

use crate::PlatformCapability;

/// Owner-only folders and files.
pub trait PrivateStorage {
    /// This backend's capability (held under [`capability()`]).
    fn capability(&self) -> PlatformCapability;

    /// Makes `path` an owner-only folder (its parent must be there), or
    /// checks the one there is ([`PrivateStorage::check_private`]): a loose
    /// folder already there is refused, never silently tightened.
    fn create_dir_private(&self, path: &Path) -> io::Result<()>;

    /// Creates `path` as a new owner-only file, opened for writing. Fails
    /// when anything (a file, a link) is there already. Its folder must be a
    /// trusted one (see the [module](self)). When the new file fails its
    /// check it is removed again and the error returned.
    fn create_file_private(&self, path: &Path) -> io::Result<File>;

    /// `Ok` when `path` is this user's own, closed to everyone else, and not
    /// a link; else [`io::ErrorKind::PermissionDenied`].
    fn check_private(&self, path: &Path) -> io::Result<()>;

    /// Makes `path` and every missing folder on the way to it, each one
    /// owner-only as it is made. Folders already there are left as they are
    /// (as `create_dir_all`); check them where that matters.
    fn create_dir_all_private(&self, path: &Path) -> io::Result<()>;

    /// Makes `path` an owner-only folder (and the missing folders on the way,
    /// as [`PrivateStorage::create_dir_all_private`]), or makes the one there
    /// owner-only: a folder of this user's that others may enter (a `0755`
    /// one an older node made) is tightened in place, through a handle on the
    /// folder itself. A link or junction, a file, or a folder of another
    /// user's is refused, never changed. Then [`PrivateStorage::check_private`].
    fn ensure_dir_private(&self, path: &Path) -> io::Result<()>;

    /// Makes the file at `path` owner-only (`0600`; the owner-only DACL on
    /// Windows), whatever it was. Like `chmod`, a link at `path` is followed:
    /// check the path first where a link may be there.
    fn make_file_private(&self, path: &Path) -> io::Result<()>;

    /// Makes the folder at `path` owner-only (`0700`; the owner-only,
    /// inheritable DACL on Windows), whatever it was. Like `chmod`, a link at
    /// `path` is followed: check the path first where a link may be there.
    fn make_dir_private(&self, path: &Path) -> io::Result<()>;

    /// Puts `from` in place of `to` in one step, so a reader sees the old
    /// file or the new one, never part of either, and after a crash the
    /// same: `from`'s bytes are forced to disk before it takes `to`'s name,
    /// and the folder after. `to` need not exist yet. Both must be in the
    /// same folder (or at least on the same volume). A file system that
    /// cannot force a folder to disk (exFAT, a USB stick, a network share)
    /// is not an error once the rename is done.
    fn replace_atomic(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Waits for an exclusive lock on `file` (a dedicated lock file; see the
    /// [module](self)).
    fn lock_exclusive(&self, file: &File) -> io::Result<()> {
        file.lock()
    }

    /// Takes an exclusive lock on `file` if no one holds one: `Ok(false)`
    /// when someone does.
    fn try_lock_exclusive(&self, file: &File) -> io::Result<bool> {
        match file.try_lock() {
            Ok(()) => Ok(true),
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(err)) => Err(err),
        }
    }
}

/// This build's ceiling for private storage on this OS.
pub fn capability() -> PlatformCapability {
    #[cfg(unix)]
    {
        PlatformCapability::Available
    }
    #[cfg(windows)]
    {
        PlatformCapability::Available
    }
    #[cfg(not(any(unix, windows)))]
    {
        PlatformCapability::blocked("private storage is built for Unix and Windows only")
    }
}

/// Keeps `file` (open for writing) sparse: what is never written of it takes
/// no room on disk, whatever its length. Before its length is set: on Windows
/// a file is not sparse unless told so, and its length alone would be
/// allocated in full. On Unix a file system that has sparse files makes every
/// file one, and nothing is asked of it. An error where the disk cannot (FAT,
/// exFAT on Windows).
pub fn keep_sparse(file: &File) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows::set_sparse(file)
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        Ok(())
    }
}

/// The user this process acts as (Unix): who owns what it makes.
#[cfg(unix)]
pub fn effective_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

/// How many bytes `file` takes on disk, its holes left out.
pub fn allocated_bytes(file: &File) -> io::Result<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(file.metadata()?.blocks() * 512)
    }
    #[cfg(windows)]
    {
        windows::allocated(file)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = file;
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// This OS's private storage.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsStorage;

#[cfg(unix)]
impl PrivateStorage for OsStorage {
    fn capability(&self) -> PlatformCapability {
        capability()
    }

    fn create_dir_private(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        match std::fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        let meta = std::fs::symlink_metadata(path)?;
        if !meta.is_dir() {
            return Err(denied(path, "is not a folder"));
        }
        self.check_private(path)
    }

    fn create_file_private(&self, path: &Path) -> io::Result<File> {
        use std::os::unix::fs::OpenOptionsExt;
        // create_new is O_CREAT|O_EXCL, which never follows a link at the
        // last part; O_NOFOLLOW says so twice, for any platform's doubt.
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)?;
        // The file is the one O_EXCL just made, in a trusted folder: if it
        // fails its check (a mount that ignores modes or owners), take it
        // away again so the next try is not refused as already there.
        if let Err(err) = file.metadata().and_then(|meta| unix::check_meta(path, &meta)) {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(err);
        }
        Ok(file)
    }

    fn check_private(&self, path: &Path) -> io::Result<()> {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() {
            return Err(denied(path, "is a symbolic link"));
        }
        unix::check_meta(path, &meta)
    }

    fn create_dir_all_private(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
    }

    fn ensure_dir_private(&self, path: &Path) -> io::Result<()> {
        match self.create_dir_all_private(path) {
            Ok(()) => {}
            // Something not a folder is there: refused as such just below.
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        unix::tighten_own_dir(path)?;
        self.check_private(path)
    }

    fn make_file_private(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }

    fn make_dir_private(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }

    fn replace_atomic(&self, from: &Path, to: &Path) -> io::Result<()> {
        unix::replace_with(from, to, |dir| File::open(dir)?.sync_all())
    }
}

#[cfg(unix)]
mod unix {
    use std::fs::{File, Metadata};
    use std::io;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    pub(super) fn check_meta(path: &Path, meta: &Metadata) -> io::Result<()> {
        let me = super::effective_uid();
        if meta.uid() != me {
            return Err(super::denied(path, &format!("is owned by uid {}, not {me}", meta.uid())));
        }
        let loose = meta.mode() & 0o077;
        if loose != 0 {
            return Err(super::denied(path, &format!("is open to others (mode {:o})", meta.mode() & 0o7777)));
        }
        Ok(())
    }

    /// Makes the folder at `path` (never a link: `O_NOFOLLOW`) `0700` when it
    /// is this user's and open to others, through its own descriptor, so no
    /// swap between the look and the change reaches another folder. A link,
    /// a file, or a folder of another user's is refused.
    pub(super) fn tighten_own_dir(path: &Path) -> io::Result<()> {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::io::{AsRawFd, FromRawFd};
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| super::denied(path, "has a NUL in its name"))?;
        // SAFETY: `name` is NUL-ended and alive for the call; the descriptor
        // it gives is owned by the File below and closed with it.
        let fd = unsafe { libc::open(name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
        if fd < 0 {
            let err = io::Error::last_os_error();
            return Err(match err.raw_os_error() {
                Some(libc::ELOOP) => super::denied(path, "is a symbolic link"),
                Some(libc::ENOTDIR) => super::denied(path, "is not a folder"),
                _ => err,
            });
        }
        // SAFETY: `fd` was just opened here and is owned by nothing else.
        let dir = unsafe { File::from_raw_fd(fd) };
        let meta = dir.metadata()?;
        let me = super::effective_uid();
        if meta.uid() != me {
            return Err(super::denied(path, &format!("is owned by uid {}, not {me}", meta.uid())));
        }
        if meta.mode() & 0o077 != 0 {
            // SAFETY: the descriptor is the open folder's own, alive for the call.
            if unsafe { libc::fchmod(dir.as_raw_fd(), 0o700) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// Whether a sync failed only because the file system does not offer it:
    /// macOS's `F_FULLFSYNC` on a USB stick, a network share or exFAT, or a
    /// folder's `fsync` where folders cannot be synced (as the hub's
    /// `mobility.rs` `sync_unsupported`).
    pub(super) fn sync_unsupported(err: &io::Error) -> bool {
        err.kind() == io::ErrorKind::Unsupported
            || err.raw_os_error().is_some_and(|code| [libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP].contains(&code))
    }

    /// Forces `file` to disk: `sync_all` (`F_FULLFSYNC` on macOS), or a
    /// plain `fsync` where the file system does not take the full one.
    fn sync_file(file: &File) -> io::Result<()> {
        match file.sync_all() {
            Err(err) if sync_unsupported(&err) => {
                use std::os::unix::io::AsRawFd;
                // SAFETY: the descriptor is the open file's own, alive for
                // the call.
                if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
                    Ok(())
                } else {
                    Err(io::Error::last_os_error())
                }
            }
            done => done,
        }
    }

    /// `replace_atomic` with the folder's sync handed in, for a test to stand
    /// in a file system that refuses it.
    pub(super) fn replace_with(from: &Path, to: &Path, sync_dir: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
        sync_file(&File::open(from)?)?;
        std::fs::rename(from, to)?;
        let dir = match to.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        match sync_dir(dir) {
            Err(err) if sync_unsupported(&err) => Ok(()),
            done => done,
        }
    }
}

#[cfg(windows)]
impl PrivateStorage for OsStorage {
    fn capability(&self) -> PlatformCapability {
        capability()
    }

    fn create_dir_private(&self, path: &Path) -> io::Result<()> {
        match windows::create_dir(path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        // One handle on the name itself: a link or junction is refused
        // before anything is read through it.
        let meta = windows::check_private(path)?;
        if !meta.is_dir() {
            return Err(denied(path, "is not a folder"));
        }
        Ok(())
    }

    fn create_file_private(&self, path: &Path) -> io::Result<File> {
        let file = windows::create_file(path)?;
        // The DACL was the create call's own; checked on the handle made,
        // so a file system that drops it (FAT, a share) is caught.
        if let Err(err) = windows::check_handle(&file, path) {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(err);
        }
        Ok(file)
    }

    fn check_private(&self, path: &Path) -> io::Result<()> {
        windows::check_private(path).map(drop)
    }

    fn create_dir_all_private(&self, path: &Path) -> io::Result<()> {
        if path.as_os_str().is_empty() || path.is_dir() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            self.create_dir_all_private(parent)?;
        }
        match windows::create_dir(path) {
            Ok(()) => Ok(()),
            // Made meanwhile by another.
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn ensure_dir_private(&self, path: &Path) -> io::Result<()> {
        match self.create_dir_all_private(path) {
            Ok(()) => {}
            // Something not a folder is there: refused as such just below.
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        windows::tighten_own_dir(path)?;
        self.check_private(path)
    }

    fn make_file_private(&self, path: &Path) -> io::Result<()> {
        windows::protect(path)
    }

    fn make_dir_private(&self, path: &Path) -> io::Result<()> {
        windows::protect_dir(path)
    }

    fn replace_atomic(&self, from: &Path, to: &Path) -> io::Result<()> {
        windows::replace(from, to)
    }
}

#[cfg(windows)]
pub mod windows {
    //! Owner-only access lists on Windows: made at create, set on what is
    //! there, and checked (lifted from the hub's `keys/os_store.rs`, which
    //! uses these). "Owner-only" is what mode `0600`/`0700` is on Unix: one
    //! entry, this user with full control, protected from inheritance, so
    //! nothing granted on a folder above reaches in.

    use std::borrow::Cow;
    use std::ffi::{c_void, OsStr, OsString};
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::{Component, Path, PathBuf, Prefix};
    use std::ptr::{null, null_mut};
    use std::time::Duration;

    use windows_sys::core::PWSTR;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, ERROR_SUCCESS, ERROR_UNABLE_TO_MOVE_REPLACEMENT,
        ERROR_UNABLE_TO_REMOVE_REPLACED, GENERIC_WRITE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, GetSecurityInfo, SetEntriesInAclW, SetNamedSecurityInfoW, SetSecurityInfo, EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, SET_ACCESS, SE_FILE_OBJECT,
        TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        AclSizeInformation, EqualSid, GetAce, GetAclInformation, GetTokenInformation, InitializeSecurityDescriptor, IsWellKnownSid, SetSecurityDescriptorControl, SetSecurityDescriptorDacl, TokenOwner, TokenUser,
        WinBuiltinAdministratorsSid, WinLocalSystemSid, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, DACL_SECURITY_INFORMATION, NO_INHERITANCE, OWNER_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SE_DACL_PROTECTED, SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_INFORMATION_CLASS, TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateDirectoryW, CreateFileW, FileStandardInfo, GetFileInformationByHandleEx, MoveFileExW, ReOpenFile, ReplaceFileW, CREATE_NEW, FILE_ALL_ACCESS, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, READ_CONTROL, SYNCHRONIZE, WRITE_DAC,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows_sys::Win32::System::IO::DeviceIoControl;

    /// `SECURITY_DESCRIPTOR_REVISION` (winnt.h), the only revision there is.
    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

    /// The ACE types that let an entry in (ACCESS_ALLOWED_ACE_TYPE) and
    /// that only keep one out (the ACCESS_DENIED_* types). Any other kind in
    /// a private file's list is one this check cannot vouch for, and refused.
    const ACCESS_ALLOWED: u8 = 0;
    const ACCESS_DENIED: [u8; 4] = [1, 6, 10, 12];

    /// What an entry for someone else may grant and still leave the file
    /// the owner's alone: seeing it is there, never its bytes nor its list.
    const HARMLESS: u32 = FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE;

    /// What [`check_private`]'s refusals call what they refuse.
    const PRIVATE: &str = "a private file or folder";

    /// How often an atomic replace is tried while another handle (an
    /// indexer, a virus scanner, a reader) holds either file, the wait
    /// doubling from [`BUSY_FIRST_WAIT`]: about half a second in all.
    const BUSY_TRIES: u32 = 8;
    const BUSY_FIRST_WAIT: Duration = Duration::from_millis(2);

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// From this many UTF-16 units on, a path is handed to Win32 verbatim
    /// ([`long_path`]): `MAX_PATH` (260) less the 12 `CreateDirectoryW`
    /// keeps for an 8.3 name inside.
    pub(super) const LONG_PATH: usize = 260 - 12;

    /// `path` as the `W` calls here take it (NUL-ended, [`long_path`]).
    fn wide_path(path: &Path) -> Vec<u16> {
        wide(long_path(path).as_os_str())
    }

    /// An absolute drive path (`C:\…`) of [`LONG_PATH`] units or more, made
    /// verbatim (`\\?\C:\…`, its `.` and `..` resolved as Win32 would and
    /// `/` made `\`, as a verbatim path is taken as written) so the calls
    /// here reach it past `MAX_PATH`, as std's own do. Anything else is left
    /// as it is: a short path, a relative or drive-relative one, one that is
    /// verbatim already, a UNC share or a device path.
    pub(crate) fn long_path(path: &Path) -> Cow<'_, Path> {
        if path.as_os_str().encode_wide().count() < LONG_PATH {
            return Cow::Borrowed(path);
        }
        let mut parts = path.components();
        let Some(Component::Prefix(prefix)) = parts.next() else { return Cow::Borrowed(path) };
        if !matches!(prefix.kind(), Prefix::Disk(_)) || parts.next() != Some(Component::RootDir) {
            return Cow::Borrowed(path);
        }
        let mut names: Vec<&OsStr> = Vec::new();
        for part in parts {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    names.pop();
                }
                Component::Normal(name) => names.push(name),
                Component::Prefix(_) | Component::RootDir => return Cow::Borrowed(path),
            }
        }
        let mut verbatim = OsString::from(r"\\?\");
        verbatim.push(prefix.as_os_str());
        if names.is_empty() {
            verbatim.push(r"\");
        }
        for name in names {
            verbatim.push(r"\");
            verbatim.push(name);
        }
        Cow::Owned(PathBuf::from(verbatim))
    }

    /// A Windows error code as an `io::Error` of its own kind, in words.
    fn os_error(code: u32, message: String) -> io::Error {
        io::Error::new(io::Error::from_raw_os_error(code as i32).kind(), message)
    }

    fn last_error(what: &str) -> io::Error {
        // SAFETY: GetLastError only reads this thread's last error code.
        let code = unsafe { GetLastError() };
        os_error(code, format!("{what} failed (Windows error {code})"))
    }

    /// Frees what Windows allocated with `LocalAlloc` when it goes.
    pub(crate) struct Local(pub(crate) HLOCAL);

    impl Drop for Local {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the pointer came from a call that allocates with
                // LocalAlloc (SetEntriesInAclW, Get*SecurityInfo,
                // ConvertSidToStringSidW) and is freed here once.
                unsafe { LocalFree(self.0) };
            }
        }
    }

    /// The user this process runs as: its `TOKEN_USER`, the SID inside it.
    pub(crate) struct User(Vec<u64>);

    /// One class of this process's token information, in a buffer of u64s
    /// (so the structure's pointers are aligned).
    fn token_info(class: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
        // SAFETY: the token handle is written by OpenProcessToken and closed
        // on every path after it succeeds; the buffer is as long as the
        // length passed.
        unsafe {
            let mut token: HANDLE = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(last_error("OpenProcessToken"));
            }
            let mut len = 0u32;
            GetTokenInformation(token, class, null_mut(), 0, &mut len);
            let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
            let ok = GetTokenInformation(token, class, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut len);
            let error = last_error("GetTokenInformation");
            CloseHandle(token);
            if ok == 0 {
                return Err(error);
            }
            Ok(buf)
        }
    }

    impl User {
        pub(crate) fn current() -> io::Result<User> {
            token_info(TokenUser).map(User)
        }

        pub(crate) fn sid(&self) -> PSID {
            // SAFETY: the buffer holds the TOKEN_USER GetTokenInformation
            // wrote; its SID points inside the same buffer, which lives as
            // long as `self`.
            unsafe { (*(self.0.as_ptr() as *const TOKEN_USER)).User.Sid }
        }
    }

    /// A SID as `S-1-…`, for a command that names it.
    pub(crate) fn sid_text(sid: PSID) -> String {
        let mut text: PWSTR = null_mut();
        // SAFETY: `sid` is a valid SID for the length of the call; the string
        // it gives is LocalAlloc'd, NUL-ended, read up to its NUL and freed
        // by `Local`.
        unsafe {
            if ConvertSidToStringSidW(sid, &mut text) == 0 || text.is_null() {
                return "<SID>".into();
            }
            let _text = Local(text.cast());
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        }
    }

    /// Whether a SID is this user's, SYSTEM's or the Administrators'.
    fn trusted(sid: PSID, user: &User) -> bool {
        // SAFETY: both SIDs are valid for the length of these calls.
        unsafe { EqualSid(sid, user.sid()) != 0 || IsWellKnownSid(sid, WinLocalSystemSid) != 0 || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0 }
    }

    /// Whether `sid` owns what this process makes: this user, or the owner
    /// its token gives what it makes (the Administrators, for an elevated
    /// process). Unlike [`trusted`], never SYSTEM or the Administrators as
    /// such: as Unix's `uid == euid`, a folder of theirs is not this one's.
    fn own(sid: PSID, user: &User) -> io::Result<bool> {
        // SAFETY: both SIDs are valid for the length of the call.
        if unsafe { EqualSid(sid, user.sid()) } != 0 {
            return Ok(true);
        }
        let owner = token_info(TokenOwner)?;
        // SAFETY: the buffer holds the TOKEN_OWNER GetTokenInformation wrote;
        // its SID points inside the same buffer, alive for the call.
        Ok(unsafe { EqualSid(sid, (*(owner.as_ptr() as *const TOKEN_OWNER)).Owner) } != 0)
    }

    /// An access list with one entry, `user` with full control; inherited by
    /// what is made inside when `inherit` (a folder's). The SID is copied in.
    fn owner_only_acl(path: &Path, user: &User, inherit: bool) -> io::Result<Local> {
        let entry = EXPLICIT_ACCESS_W {
            // GENERIC_ALL as a file's own rights, so the entry needs no
            // mapping to mean what it says.
            grfAccessPermissions: FILE_ALL_ACCESS,
            grfAccessMode: SET_ACCESS,
            grfInheritance: if inherit { SUB_CONTAINERS_AND_OBJECTS_INHERIT } else { NO_INHERITANCE },
            Trustee: TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_USER,
                ptstrName: user.sid().cast(),
            },
        };
        let mut acl: *mut ACL = null_mut();
        // SAFETY: `entry` and the SID it points to (`user`) outlive the
        // call; the list it makes is LocalAlloc'd and freed by `Local`.
        let error = unsafe { SetEntriesInAclW(1, &entry, null(), &mut acl) };
        if error != ERROR_SUCCESS {
            return Err(os_error(error, format!("{}: its access list could not be made (Windows error {error})", path.display())));
        }
        Ok(Local(acl.cast()))
    }

    /// An owner-only access list in a security descriptor that keeps out
    /// what its folder would pass down: what a create call is handed, so the
    /// new file or folder is never open to others, not for a moment.
    pub(crate) struct OwnerOnly {
        /// The list the descriptor points at (an absolute descriptor holds a
        /// pointer, not a copy): kept as long as the descriptor.
        _acl: Local,
        descriptor: Box<SECURITY_DESCRIPTOR>,
    }

    impl OwnerOnly {
        pub(crate) fn new(path: &Path, inherit: bool) -> io::Result<OwnerOnly> {
            let acl = owner_only_acl(path, &User::current()?, inherit)?;
            let mut descriptor = Box::new(SECURITY_DESCRIPTOR::default());
            let at: PSECURITY_DESCRIPTOR = (&mut *descriptor as *mut SECURITY_DESCRIPTOR).cast();
            // SAFETY: `at` is the boxed descriptor, alive and not moved while
            // `OwnerOnly` is; the list it is given lives as long (`_acl`).
            unsafe {
                if InitializeSecurityDescriptor(at, SECURITY_DESCRIPTOR_REVISION) == 0 {
                    return Err(last_error("InitializeSecurityDescriptor"));
                }
                if SetSecurityDescriptorDacl(at, 1, acl.0 as *const ACL, 0) == 0 {
                    return Err(last_error("SetSecurityDescriptorDacl"));
                }
                if SetSecurityDescriptorControl(at, SE_DACL_PROTECTED, SE_DACL_PROTECTED) == 0 {
                    return Err(last_error("SetSecurityDescriptorControl"));
                }
            }
            Ok(OwnerOnly { _acl: acl, descriptor })
        }

        /// For a create call; valid while `self` is.
        pub(crate) fn attributes(&mut self) -> SECURITY_ATTRIBUTES {
            SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: (&mut *self.descriptor as *mut SECURITY_DESCRIPTOR).cast(),
                bInheritHandle: 0,
            }
        }
    }

    /// A new file at `path`, owner-only from its first moment, open for
    /// writing (and its attributes, so `metadata()` answers as on Unix) and
    /// shared for delete alone. Fails when anything is there,
    /// a link included (`CREATE_NEW` on the name itself).
    pub(super) fn create_file(path: &Path) -> io::Result<File> {
        let mut owner_only = OwnerOnly::new(path, false)?;
        let attributes = owner_only.attributes();
        let name = wide_path(path);
        // SAFETY: `name` is NUL-ended and `attributes` (and the descriptor
        // and list it points at) alive for the call; the handle it gives is
        // owned by the File below and closed with it.
        let handle = unsafe {
            CreateFileW(name.as_ptr(), GENERIC_WRITE | READ_CONTROL | FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, &attributes, CREATE_NEW, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, null_mut())
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a handle just opened here and owned by nothing else.
        Ok(unsafe { File::from_raw_handle(handle) })
    }

    /// A new folder at `path` (its parent must be there), owner-only from
    /// its first moment, what is made in it inheriting that.
    pub(super) fn create_dir(path: &Path) -> io::Result<()> {
        let mut owner_only = OwnerOnly::new(path, true)?;
        let attributes = owner_only.attributes();
        let name = wide_path(path);
        // SAFETY: `name` is NUL-ended and `attributes` alive for the call.
        if unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// A handle on the name itself (a link or junction is opened, never
    /// followed), shared with everyone, for `access` alone.
    fn open_itself(path: &Path, access: u32) -> io::Result<File> {
        std::fs::OpenOptions::new()
            .access_mode(access)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    }

    fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }

    /// [`super::PrivateStorage::check_private`], through one handle on the
    /// name: a link or junction is refused, then the owner and access list
    /// are checked ([`check_handle`]). Gives what the handle says of it.
    pub(super) fn check_private(path: &Path) -> io::Result<std::fs::Metadata> {
        let file = open_itself(path, READ_CONTROL | FILE_READ_ATTRIBUTES)?;
        let meta = file.metadata()?;
        if is_reparse_point(&meta) {
            return Err(super::denied(path, "is a symbolic link or junction"));
        }
        check_handle(&file, path)?;
        Ok(meta)
    }

    /// The owner and access list of what `file` is open on (with
    /// `READ_CONTROL`), checked as [`check_owner_only`] does.
    pub(super) fn check_handle(file: &File, path: &Path) -> io::Result<()> {
        let user = User::current()?;
        let mut owner: PSID = null_mut();
        let mut dacl: *mut ACL = null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: the handle is the open file's, alive for the call; `owner`
        // and `dacl` point into the descriptor it allocates, which `Local`
        // frees only after the last use of either below.
        let error = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut descriptor,
            )
        };
        if error != ERROR_SUCCESS {
            return Err(os_error(error, format!("{}: its access list could not be read (Windows error {error})", path.display())));
        }
        let _descriptor = Local(descriptor);
        check_descriptor(owner, dacl, &user, path, PRIVATE)
    }

    /// FSCTL_SET_SPARSE (winioctl.h), its one flag left out: set.
    const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;

    /// [`super::keep_sparse`].
    pub(super) fn set_sparse(file: &File) -> io::Result<()> {
        let mut returned = 0u32;
        // SAFETY: the handle is the open file's, alive for the call; no input
        // means "sparse", and nothing is written back but the count.
        if unsafe { DeviceIoControl(file.as_raw_handle(), FSCTL_SET_SPARSE, null(), 0, null_mut(), 0, &mut returned, null_mut()) } == 0 {
            return Err(last_error("FSCTL_SET_SPARSE"));
        }
        Ok(())
    }

    /// [`super::allocated_bytes`].
    pub(super) fn allocated(file: &File) -> io::Result<u64> {
        let mut info = FILE_STANDARD_INFO::default();
        // SAFETY: the open file's handle and a structure of the size given,
        // the one the class fills.
        if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileStandardInfo, (&mut info as *mut FILE_STANDARD_INFO).cast(), std::mem::size_of::<FILE_STANDARD_INFO>() as u32) } == 0 {
            return Err(last_error("GetFileInformationByHandleEx"));
        }
        Ok(info.AllocationSize.max(0) as u64)
    }

    /// Gives `path` an access list that lets this user alone in, with
    /// nothing inherited from its folder: what mode 0600 is on Unix. Its
    /// owner is left as it is; one this user made is this user's (or the
    /// Administrators', for an elevated process). A link at `path` is
    /// followed, as `chmod` follows one.
    pub fn protect(path: &Path) -> io::Result<()> {
        set_named(path, false)
    }

    /// [`protect`] for a folder: the entry is inherited by what is made in
    /// it, and passed down to what is there that inherits.
    pub fn protect_dir(path: &Path) -> io::Result<()> {
        set_named(path, true)
    }

    /// [`protect`] for the file `file` is open on, through its own handle:
    /// whatever is at `path` by now (named in an error alone), nothing else is
    /// touched. One that is this user's alone already is left as it is.
    /// `file` needs no more than to be open for reading or writing: what it
    /// may not do itself is asked for on a second handle to the same file.
    /// Not for a folder, whose handle cannot be opened again so.
    pub fn protect_open(file: &File, path: &Path) -> io::Result<()> {
        // SAFETY: the handle is the open file's, alive for the call; the
        // flags are among those ReOpenFile takes.
        let handle = unsafe { ReOpenFile(file.as_raw_handle(), READ_CONTROL | WRITE_DAC, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, FILE_FLAG_OPEN_REPARSE_POINT) };
        if handle == INVALID_HANDLE_VALUE {
            // SAFETY: GetLastError only reads this thread's last error code.
            let code = unsafe { GetLastError() };
            return Err(os_error(code, format!("{}: it could not be opened again for its access list (Windows error {code})", path.display())));
        }
        // SAFETY: the handle was just opened here and is owned by nothing else.
        let own = unsafe { File::from_raw_handle(handle) };
        if check_handle(&own, path).is_ok() {
            return Ok(());
        }
        let acl = owner_only_acl(path, &User::current()?, false)?;
        // SAFETY: the handle is the open file's, opened with WRITE_DAC; the
        // list is the one made above, alive for the call.
        let error = unsafe {
            SetSecurityInfo(own.as_raw_handle(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, null_mut(), null_mut(), acl.0 as *const ACL, null())
        };
        if error != ERROR_SUCCESS {
            return Err(os_error(error, format!("{}: its access list could not be set (Windows error {error})", path.display())));
        }
        Ok(())
    }

    fn set_named(path: &Path, inherit: bool) -> io::Result<()> {
        let acl = owner_only_acl(path, &User::current()?, inherit)?;
        let name = wide_path(path);
        // SAFETY: `name` is NUL-ended and the list is the one made above,
        // both alive for the call. It opens the file for WRITE_DAC alone,
        // which a handle shared with nobody does not stop.
        let error = unsafe {
            SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, null_mut(), null_mut(), acl.0 as *const ACL, null())
        };
        if error != ERROR_SUCCESS {
            return Err(os_error(error, format!("{}: its access list could not be set (Windows error {error})", path.display())));
        }
        Ok(())
    }

    /// Refuses a file owned by anyone but this user, SYSTEM or the
    /// Administrators (an owner may always change the access list), or that
    /// lets any other account read or change it: what `mode & 0o077` is on
    /// Unix. `what` names the file in the refusal ("a master key file"),
    /// which names the `icacls` command (the same in cmd and PowerShell) that
    /// puts it right. By name, as `stat` (a link at `path` is followed);
    /// [`super::PrivateStorage::check_private`] refuses a link instead.
    pub fn check_owner_only(path: &Path, what: &str) -> io::Result<()> {
        let user = User::current()?;
        let name = wide_path(path);
        let mut owner: PSID = null_mut();
        let mut dacl: *mut ACL = null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `name` is NUL-ended; `owner` and `dacl` point into the
        // descriptor it allocates, which `Local` frees only after the last
        // use of either below.
        let error = unsafe {
            GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut owner, null_mut(), &mut dacl, null_mut(), &mut descriptor)
        };
        if error != ERROR_SUCCESS {
            return Err(os_error(error, format!("{}: its access list could not be read (Windows error {error})", path.display())));
        }
        let _descriptor = Local(descriptor);
        check_descriptor(owner, dacl, &user, path, what)
    }

    /// The check itself, on an owner and a list read from a descriptor that
    /// the caller keeps alive.
    pub(crate) fn check_descriptor(owner: PSID, dacl: *mut ACL, user: &User, path: &Path, what: &str) -> io::Result<()> {
        let shown = path.display();
        let refuse = |why: String, fix: String| Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{shown}: {what} must be readable by its owner only ({why}); `{fix}` puts it right")));
        let mine = sid_text(user.sid());
        if owner.is_null() || !trusted(owner, user) {
            let who = if owner.is_null() { "nobody".to_owned() } else { sid_text(owner) };
            return refuse(format!("it is owned by {who}, who may let anyone in"), format!("icacls \"{shown}\" /setowner *{mine}"));
        }
        let only_mine = format!("icacls \"{shown}\" /inheritance:r /grant:r *{mine}:F");
        if dacl.is_null() {
            return refuse("it has no access list, so everyone may read it".into(), only_mine);
        }
        let mut info = ACL_SIZE_INFORMATION::default();
        // SAFETY: `dacl` is valid while the descriptor is; `info` is the
        // size the class asks for.
        if unsafe { GetAclInformation(dacl, (&mut info as *mut ACL_SIZE_INFORMATION).cast(), std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32, AclSizeInformation) } == 0 {
            return Err(last_error("GetAclInformation"));
        }
        for index in 0..info.AceCount {
            let mut ace: *mut c_void = null_mut();
            // SAFETY: `index` is below the count GetAclInformation gave.
            if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
                return Err(last_error("GetAce"));
            }
            // SAFETY: every ACE starts with an ACE_HEADER, and ACEs in a list
            // are 4-byte aligned.
            let kind = unsafe { (*(ace as *const ACE_HEADER)).AceType };
            if ACCESS_DENIED.contains(&kind) {
                continue;
            }
            if kind != ACCESS_ALLOWED {
                return refuse("its access list has an entry of a kind this check does not know".into(), only_mine);
            }
            let allowed = ace as *const ACCESS_ALLOWED_ACE;
            // SAFETY: an ACE of type ACCESS_ALLOWED is an ACCESS_ALLOWED_ACE.
            let mask = unsafe { (*allowed).Mask };
            if mask & !HARMLESS == 0 {
                continue;
            }
            // SAFETY: an ACCESS_ALLOWED_ACE's SID starts at SidStart, within
            // the ACE's own size.
            let sid: PSID = unsafe { std::ptr::addr_of!((*allowed).SidStart) as PSID };
            if !trusted(sid, user) {
                let them = sid_text(sid);
                return refuse(format!("{them} may open it"), format!("icacls \"{shown}\" /inheritance:r /remove:g *{them}"));
            }
        }
        Ok(())
    }

    /// Who owns the open `dir` when this process does not ([`own`]): a SID,
    /// or `nobody`. `None` for one of its own.
    fn owned_by_another(dir: &File, path: &Path, user: &User) -> io::Result<Option<String>> {
        let mut owner: PSID = null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: the handle is the open folder's; `owner` points into the
        // descriptor it allocates, freed by `Local` after its last use.
        let error = unsafe { GetSecurityInfo(dir.as_raw_handle(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut descriptor) };
        if error != ERROR_SUCCESS {
            return Err(os_error(error, format!("{}: its owner could not be read (Windows error {error})", path.display())));
        }
        let _descriptor = Local(descriptor);
        if owner.is_null() {
            return Ok(Some("nobody".into()));
        }
        Ok(if own(owner, user)? { None } else { Some(sid_text(owner)) })
    }

    /// Whether `path` is a folder itself (never a link or junction to one)
    /// that this process's own user made ([`own`]), as Unix's `uid == euid`:
    /// what to ask before deleting one from a folder all may write to
    /// (`C:\Windows\Temp`). Says nothing of who else may enter it
    /// ([`check_owner_only`] does).
    pub fn is_own_dir(path: &Path) -> io::Result<bool> {
        let dir = open_itself(path, READ_CONTROL | FILE_READ_ATTRIBUTES)?;
        let meta = dir.metadata()?;
        if is_reparse_point(&meta) || !meta.is_dir() {
            return Ok(false);
        }
        Ok(owned_by_another(&dir, path, &User::current()?)?.is_none())
    }

    /// [`super::PrivateStorage::ensure_dir_private`]'s change, through one
    /// handle on the folder itself (a link or junction is refused, never
    /// followed): a folder of this process's own ([`own`]) that others may
    /// enter is given the owner-only, inheritable list. One owned by anyone
    /// else (SYSTEM and the Administrators included, as Unix refuses root's)
    /// is refused, never rewritten. `SetSecurityInfo` on a handle does not
    /// pass the list down: what is in the folder already keeps its own lists
    /// (check those that matter); what is made in it from now on inherits
    /// the new one.
    pub(super) fn tighten_own_dir(path: &Path) -> io::Result<()> {
        let dir = open_itself(path, READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES)?;
        let meta = dir.metadata()?;
        if is_reparse_point(&meta) {
            return Err(super::denied(path, "is a symbolic link or junction"));
        }
        if !meta.is_dir() {
            return Err(super::denied(path, "is not a folder"));
        }
        let user = User::current()?;
        if let Some(who) = owned_by_another(&dir, path, &user)? {
            return Err(super::denied(path, &format!("is owned by {who}, not this user")));
        }
        if check_handle(&dir, path).is_ok() {
            return Ok(());
        }
        let acl = owner_only_acl(path, &user, true)?;
        // SAFETY: the handle is the open folder's, opened with WRITE_DAC; the
        // list is the one made above, alive for the call.
        let error = unsafe {
            SetSecurityInfo(dir.as_raw_handle(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, null_mut(), null_mut(), acl.0 as *const ACL, null())
        };
        if error != ERROR_SUCCESS {
            return Err(os_error(error, format!("{}: its access list could not be set (Windows error {error})", path.display())));
        }
        Ok(())
    }

    /// Whether a replace failed only because another handle holds one of the
    /// files for now (an indexer, a virus scanner, a reader): tried again.
    fn busy(err: &io::Error) -> bool {
        err.raw_os_error()
            .is_some_and(|code| [ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION, ERROR_ACCESS_DENIED, ERROR_UNABLE_TO_REMOVE_REPLACED, ERROR_UNABLE_TO_MOVE_REPLACEMENT].contains(&(code as u32)))
    }

    /// [`super::PrivateStorage::replace_atomic`]: `from`'s bytes flushed,
    /// then `ReplaceFileW` onto `to`, or `MoveFileExW` (replace existing,
    /// write through) where there is no `to` yet or `to` is a link (which is
    /// replaced itself, as `rename(2)` replaces one). `ReplaceFileW` keeps
    /// `to`'s access list, so when `from` is private `to` is made private
    /// first and checked after: a private file never takes a looser list.
    pub(super) fn replace(from: &Path, to: &Path) -> io::Result<()> {
        // FlushFileBuffers needs a handle that may write.
        std::fs::OpenOptions::new().write(true).open(from)?.sync_all()?;
        let private = check_private(from).is_ok();
        let mut replace = match std::fs::symlink_metadata(to) {
            Ok(meta) if !is_reparse_point(&meta) => {
                if private {
                    protect(to)?;
                }
                true
            }
            Ok(_) => false,
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => return Err(err),
        };
        let (from_name, to_name) = (wide_path(from), wide_path(to));
        let mut wait = BUSY_FIRST_WAIT;
        let mut tries = 0;
        loop {
            // SAFETY: both names are NUL-ended and alive for the call; no
            // backup name, no reserved pointers.
            let done = unsafe {
                if replace {
                    ReplaceFileW(to_name.as_ptr(), from_name.as_ptr(), null(), 0, null(), null())
                } else {
                    MoveFileExW(from_name.as_ptr(), to_name.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)
                }
            };
            if done != 0 {
                break;
            }
            let err = io::Error::last_os_error();
            if replace && err.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) && from.exists() {
                // `to` went (or a replace that could not move `from` in
                // took it away): `from` takes its name as a move.
                replace = false;
                continue;
            }
            if busy(&err) && tries < BUSY_TRIES {
                std::thread::sleep(wait);
                wait *= 2;
                tries += 1;
                continue;
            }
            return Err(err);
        }
        if private && check_private(to).is_err() {
            // In place but looser than `from` was (a list the file system
            // kept of the replaced file): made private once more, then
            // checked again; still loose is an error.
            protect(to)?;
            check_private(to)?;
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Giving a folder away takes a privilege a test has not, so who counts as
        /// its owner is asked of the SIDs themselves.
        #[test]
        fn only_this_user_and_the_owner_its_token_gives_own_what_it_makes() {
            /// A well-known SID of one sub-authority: `S-1-<authority>-<last>`.
            fn sid(authority: u8, last: u32) -> Vec<u32> {
                let mut bytes = vec![1, 1, 0, 0, 0, 0, 0, authority];
                bytes.extend(last.to_le_bytes());
                bytes.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect()
            }
            let user = User::current().unwrap();
            assert!(own(user.sid(), &user).unwrap());
            let owner = token_info(TokenOwner).unwrap();
            // SAFETY: the buffer holds the TOKEN_OWNER GetTokenInformation wrote.
            assert!(own(unsafe { (*(owner.as_ptr() as *const TOKEN_OWNER)).Owner }, &user).unwrap());
            let mine = sid_text(user.sid());
            for (authority, last, text) in [(1, 0, "S-1-1-0"), (5, 11, "S-1-5-11"), (5, 18, "S-1-5-18")] {
                let mut other = sid(authority, last);
                let other: PSID = other.as_mut_ptr().cast();
                assert_eq!(sid_text(other), text);
                assert_eq!(own(other, &user).unwrap(), mine == text, "{text}");
            }
        }
    }
}

/// Neither Unix nor Windows: nothing is made private, so every call is
/// denied, as [`crate::require`] says for a seam blocked by security policy.
#[cfg(not(any(unix, windows)))]
impl PrivateStorage for OsStorage {
    fn capability(&self) -> PlatformCapability {
        capability()
    }

    fn create_dir_private(&self, _path: &Path) -> io::Result<()> {
        Err(not_here())
    }

    fn create_file_private(&self, _path: &Path) -> io::Result<File> {
        Err(not_here())
    }

    fn check_private(&self, _path: &Path) -> io::Result<()> {
        Err(not_here())
    }

    fn create_dir_all_private(&self, _path: &Path) -> io::Result<()> {
        Err(not_here())
    }

    fn ensure_dir_private(&self, _path: &Path) -> io::Result<()> {
        Err(not_here())
    }

    fn make_file_private(&self, _path: &Path) -> io::Result<()> {
        Err(not_here())
    }

    fn make_dir_private(&self, _path: &Path) -> io::Result<()> {
        Err(not_here())
    }

    fn replace_atomic(&self, _from: &Path, _to: &Path) -> io::Result<()> {
        Err(not_here())
    }
}

#[cfg(not(any(unix, windows)))]
fn not_here() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "storage: blocked_by_security_policy: private storage is built for Unix and Windows only")
}

#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
fn denied(path: &Path, why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("{} {why}", path.display()))
}

/// A fresh folder of a test's own, removed when dropped.
#[cfg(test)]
struct Scratch(std::path::PathBuf);

#[cfg(test)]
impl Scratch {
    fn new(name: &str) -> Self {
        let unique = format!(
            "pill-platform-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir(&path).unwrap();
        Scratch(path)
    }
}

#[cfg(test)]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::windows::is_own_dir;
    use super::*;
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;

    /// Lets everyone (`S-1-1-0`) read `path`, as a folder a user's tools
    /// made loose would; `icacls` is in every Windows.
    fn let_everyone_read(path: &Path) {
        let granted = std::process::Command::new("icacls").arg(path).args(["/grant", "*S-1-1-0:R"]).output().unwrap();
        assert!(granted.status.success(), "{granted:?}");
    }

    /// A junction (no privilege needed, unlike a symbolic link) at `link`
    /// to the folder `target`.
    fn junction(link: &Path, target: &Path) {
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
        assert!(made.status.success(), "{made:?}");
    }

    fn denied_kind(result: io::Result<()>) {
        let err = result.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
    }

    /// A long file kept sparse takes next to nothing until it is written, and
    /// then only what was; one not kept so is allocated whole.
    #[test]
    fn a_sparse_file_takes_only_what_is_written() {
        const LONG: u64 = 256 << 20;
        let scratch = Scratch::new("sparse");
        let mut file = OsStorage.create_file_private(&scratch.0.join("overlay")).unwrap();
        keep_sparse(&file).unwrap();
        file.set_len(LONG).unwrap();
        assert_eq!(file.metadata().unwrap().len(), LONG);
        assert!(allocated_bytes(&file).unwrap() < 1 << 20, "{} bytes", allocated_bytes(&file).unwrap());
        file.write_all(&[1u8; 128 << 10]).unwrap();
        file.sync_all().unwrap();
        let written = allocated_bytes(&file).unwrap();
        assert!((128 << 10..1 << 20).contains(&written), "{written} bytes");
        let plain = OsStorage.create_file_private(&scratch.0.join("plain")).unwrap();
        plain.set_len(8 << 20).unwrap();
        assert!(allocated_bytes(&plain).unwrap() >= 8 << 20, "the measure tells the two apart");
    }

    #[test]
    fn dir_is_owner_only_and_idempotent() {
        let scratch = Scratch::new("dir");
        let dir = scratch.0.join("keys");
        OsStorage.create_dir_private(&dir).unwrap();
        OsStorage.check_private(&dir).unwrap();
        OsStorage.create_dir_private(&dir).unwrap();
        // What is made in it inherits its list.
        std::fs::write(dir.join("inside"), b"x").unwrap();
        OsStorage.check_private(&dir.join("inside")).unwrap();
    }

    #[test]
    fn dirs_on_the_way_are_owner_only() {
        let scratch = Scratch::new("dir-all");
        let deep = scratch.0.join("a").join("b").join("c");
        OsStorage.create_dir_all_private(&deep).unwrap();
        for dir in [scratch.0.join("a"), scratch.0.join("a").join("b"), deep.clone()] {
            OsStorage.check_private(&dir).unwrap();
        }
        OsStorage.create_dir_all_private(&deep).unwrap();
    }

    #[test]
    fn loose_dir_is_refused_then_tightened_when_ensured() {
        let scratch = Scratch::new("loose-dir");
        let dir = scratch.0.join("open");
        std::fs::create_dir(&dir).unwrap();
        let_everyone_read(&dir);
        denied_kind(OsStorage.check_private(&dir));
        denied_kind(OsStorage.create_dir_private(&dir));
        OsStorage.ensure_dir_private(&dir).unwrap();
        OsStorage.check_private(&dir).unwrap();
    }

    #[test]
    fn a_file_where_a_dir_goes_is_refused() {
        let scratch = Scratch::new("file-not-dir");
        let path = scratch.0.join("x");
        drop(OsStorage.create_file_private(&path).unwrap());
        denied_kind(OsStorage.create_dir_private(&path));
        assert!(OsStorage.ensure_dir_private(&path).is_err());
    }

    #[test]
    fn a_folder_is_an_own_one_by_its_owner_alone() {
        let scratch = Scratch::new("own-dir");
        let dir = scratch.0.join("made");
        std::fs::create_dir(&dir).unwrap();
        assert!(is_own_dir(&dir).unwrap());
        // Who may enter it is another question.
        let_everyone_read(&dir);
        assert!(is_own_dir(&dir).unwrap());
        let file = scratch.0.join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(!is_own_dir(&file).unwrap(), "a file is no folder");
        assert_eq!(is_own_dir(&scratch.0.join("missing")).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_junction_to_an_own_folder_is_not_one() {
        let scratch = Scratch::new("own-junction");
        let (real, link) = (scratch.0.join("real"), scratch.0.join("link"));
        std::fs::create_dir(&real).unwrap();
        junction(&link, &real);
        assert!(is_own_dir(&real).unwrap() && !is_own_dir(&link).unwrap());
    }

    #[test]
    fn a_junction_to_a_private_dir_is_refused() {
        let scratch = Scratch::new("junction");
        let real = scratch.0.join("real");
        OsStorage.create_dir_private(&real).unwrap();
        let link = scratch.0.join("link");
        junction(&link, &real);
        denied_kind(OsStorage.check_private(&link));
        denied_kind(OsStorage.create_dir_private(&link));
        denied_kind(OsStorage.ensure_dir_private(&link));
        assert!(OsStorage.create_file_private(&link).is_err());
    }

    #[test]
    fn file_is_owner_only_new_and_shared_for_delete_alone() {
        let scratch = Scratch::new("file");
        let path = scratch.0.join("secret");
        {
            let mut file = OsStorage.create_file_private(&path).unwrap();
            // Nobody else reads or writes it while it is being made.
            assert!(File::open(&path).is_err());
            file.write_all(b"x").unwrap();
        }
        OsStorage.check_private(&path).unwrap();
        let err = OsStorage.create_file_private(&path).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists, "{err}");
    }

    #[test]
    fn loose_file_is_refused_then_made_private() {
        let scratch = Scratch::new("loose-file");
        let path = scratch.0.join("open");
        std::fs::write(&path, b"x").unwrap();
        let_everyone_read(&path);
        let err = OsStorage.check_private(&path).unwrap_err();
        assert!(err.to_string().contains("S-1-1-0"), "{err}");
        OsStorage.make_file_private(&path).unwrap();
        OsStorage.check_private(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"x");
    }

    fn private_tmp(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        OsStorage.create_file_private(&path).unwrap().write_all(bytes).unwrap();
        path
    }

    #[test]
    fn replace_is_atomic_and_never_takes_a_looser_list() {
        let scratch = Scratch::new("replace");
        let to = scratch.0.join("settings.json");
        std::fs::write(&to, b"old").unwrap();
        let_everyone_read(&to);
        let from = private_tmp(&scratch.0, "settings.json.tmp", b"new");
        OsStorage.replace_atomic(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        assert!(!from.exists());
        OsStorage.check_private(&to).unwrap();
    }

    #[test]
    fn replace_onto_nothing_creates_it() {
        let scratch = Scratch::new("replace-missing");
        let to = scratch.0.join("grants.json");
        let from = private_tmp(&scratch.0, "grants.json.tmp", b"first");
        OsStorage.replace_atomic(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"first");
        assert!(!from.exists());
        OsStorage.check_private(&to).unwrap();
    }

    #[test]
    fn replace_waits_out_a_reader() {
        let scratch = Scratch::new("replace-busy");
        let to = scratch.0.join("a");
        std::fs::write(&to, b"old").unwrap();
        let from = private_tmp(&scratch.0, "a.tmp", b"new");
        // A reader that does not share delete holds `to` for a moment.
        let held = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ_ONLY).open(&to).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            drop(held);
        });
        OsStorage.replace_atomic(&from, &to).unwrap();
        release.join().unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
    }

    /// `FILE_SHARE_READ`: shares reading, never deleting or renaming.
    const FILE_SHARE_READ_ONLY: u32 = 1;

    #[test]
    fn replace_needs_a_from() {
        let scratch = Scratch::new("replace-nofrom");
        let err = OsStorage.replace_atomic(&scratch.0.join("absent"), &scratch.0.join("to")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(!scratch.0.join("to").exists());
    }

    #[test]
    fn locks_exclude_each_other() {
        let scratch = Scratch::new("lock");
        let path = scratch.0.join("lock");
        let open = || std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).unwrap();
        let (first, second) = (open(), open());
        OsStorage.lock_exclusive(&first).unwrap();
        assert!(!OsStorage.try_lock_exclusive(&second).unwrap());
        first.unlock().unwrap();
        assert!(OsStorage.try_lock_exclusive(&second).unwrap());
    }

    #[test]
    fn capability_is_available() {
        assert_eq!(OsStorage.capability(), capability());
        assert!(capability().is_available());
        crate::require(crate::Seam::Storage, &capability()).unwrap();
    }

    #[test]
    fn a_long_drive_path_is_made_verbatim_and_nothing_else_is() {
        use std::borrow::Cow;
        let long = "x".repeat(windows::LONG_PATH);
        let shown = |path: &str| windows::long_path(Path::new(path)).into_owned().into_os_string().into_string().unwrap();
        // Short, relative, drive-relative, verbatim, UNC: as they are.
        assert!(matches!(windows::long_path(Path::new(r"C:\Users\me\data")), Cow::Borrowed(_)));
        for kept in [long.clone(), format!(r"C:{long}"), format!(r"\\?\C:\{long}"), format!(r"\\server\share\{long}"), format!(r"\\.\pipe\{long}")] {
            assert_eq!(shown(&kept), kept);
        }
        // Long and absolute: verbatim, `.`/`..` resolved, `/` made `\`.
        assert_eq!(shown(&format!(r"C:\a\.\b\..\{long}")), format!(r"\\?\C:\a\{long}"));
        assert_eq!(shown(&format!("C:/a/{long}")), format!(r"\\?\C:\a\{long}"));
    }

    #[test]
    fn past_max_path_everything_still_works() {
        let scratch = Scratch::new("long");
        let mut deep = std::path::absolute(&scratch.0).unwrap();
        while deep.as_os_str().len() < 300 {
            deep.push("a-folder-name-of-some-length");
        }
        OsStorage.create_dir_all_private(&deep).unwrap();
        OsStorage.ensure_dir_private(&deep).unwrap();
        OsStorage.check_private(&deep).unwrap();
        let to = deep.join("settings.json");
        std::fs::write(&to, b"old").unwrap();
        let from = private_tmp(&deep, "settings.json.tmp", b"new");
        OsStorage.replace_atomic(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        OsStorage.check_private(&to).unwrap();
        OsStorage.make_file_private(&to).unwrap();
        windows::check_owner_only(&to, "a long one").unwrap();
    }

    #[test]
    fn the_hubs_named_check_says_what_it_checks() {
        let scratch = Scratch::new("named");
        let path = scratch.0.join("local.key");
        std::fs::write(&path, b"x").unwrap();
        let_everyone_read(&path);
        let err = windows::check_owner_only(&path, "a master key file").unwrap_err();
        assert!(err.to_string().contains("a master key file must be readable by its owner only"), "{err}");
        windows::protect(&path).unwrap();
        windows::check_owner_only(&path, "a master key file").unwrap();
    }

    /// By its handle: the file opened is made its owner's alone though another
    /// took its name meanwhile, and that one is left as it is.
    #[test]
    fn a_file_is_protected_by_its_handle_whatever_is_at_its_name() {
        let scratch = Scratch::new("by-handle");
        let (path, moved) = (scratch.0.join("lock"), scratch.0.join("moved"));
        std::fs::write(&path, b"ours").unwrap();
        let_everyone_read(&path);
        let file = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
        std::fs::rename(&path, &moved).unwrap();
        std::fs::write(&path, b"another").unwrap();
        let_everyone_read(&path);
        windows::protect_open(&file, &path).unwrap();
        windows::check_owner_only(&moved, "the lock").unwrap();
        windows::check_owner_only(&path, "the lock").unwrap_err();
        // Once it is, again changes nothing.
        windows::protect_open(&file, &moved).unwrap();
        windows::check_owner_only(&moved, "the lock").unwrap();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn mode(path: &Path) -> u32 {
        std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn dir_is_owner_only_and_idempotent() {
        let scratch = Scratch::new("dir");
        let dir = scratch.0.join("keys");
        OsStorage.create_dir_private(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
        OsStorage.create_dir_private(&dir).unwrap();
        OsStorage.check_private(&dir).unwrap();
    }

    #[test]
    fn loose_dir_is_refused() {
        let scratch = Scratch::new("loose-dir");
        let dir = scratch.0.join("open");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let err = OsStorage.create_dir_private(&dir).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
    }

    #[test]
    fn dirs_on_the_way_are_owner_only() {
        let scratch = Scratch::new("dir-all");
        let deep = scratch.0.join("a/b/c");
        OsStorage.create_dir_all_private(&deep).unwrap();
        for dir in [scratch.0.join("a"), scratch.0.join("a/b"), deep.clone()] {
            assert_eq!(mode(&dir), 0o700, "{}", dir.display());
        }
        OsStorage.create_dir_all_private(&deep).unwrap();
    }

    #[test]
    fn an_own_loose_dir_is_tightened_when_ensured() {
        let scratch = Scratch::new("ensure");
        let dir = scratch.0.join("older-node");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        OsStorage.ensure_dir_private(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
        // And one not there is made, with those on the way.
        let fresh = scratch.0.join("x/y");
        OsStorage.ensure_dir_private(&fresh).unwrap();
        assert_eq!(mode(&fresh), 0o700);
        assert_eq!(mode(&scratch.0.join("x")), 0o700);
    }

    #[test]
    fn ensure_never_goes_through_a_link_or_onto_a_file() {
        let scratch = Scratch::new("ensure-link");
        let real = scratch.0.join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = scratch.0.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = OsStorage.ensure_dir_private(&link).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert_eq!(mode(&real), 0o755, "never changed through the link");
        let file = scratch.0.join("file");
        std::fs::write(&file, b"x").unwrap();
        let err = OsStorage.ensure_dir_private(&file).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
    }

    #[test]
    fn made_private_whatever_it_was() {
        let scratch = Scratch::new("make");
        let file = scratch.0.join("token");
        std::fs::write(&file, b"x").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        OsStorage.make_file_private(&file).unwrap();
        assert_eq!(mode(&file), 0o600);
        let dir = scratch.0.join("home");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        OsStorage.make_dir_private(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
    }

    #[test]
    fn a_file_where_a_dir_goes_is_refused() {
        let scratch = Scratch::new("file-not-dir");
        let path = scratch.0.join("x");
        OsStorage.create_file_private(&path).unwrap();
        let err = OsStorage.create_dir_private(&path).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
    }

    #[test]
    fn a_link_to_a_private_dir_is_refused() {
        let scratch = Scratch::new("link-dir");
        let real = scratch.0.join("real");
        OsStorage.create_dir_private(&real).unwrap();
        let link = scratch.0.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = OsStorage.create_dir_private(&link).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert_eq!(OsStorage.check_private(&link).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn file_is_owner_only_and_new() {
        let scratch = Scratch::new("file");
        let path = scratch.0.join("secret");
        let mut file = OsStorage.create_file_private(&path).unwrap();
        file.write_all(b"x").unwrap();
        assert_eq!(mode(&path), 0o600);
        OsStorage.check_private(&path).unwrap();
        let err = OsStorage.create_file_private(&path).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists, "{err}");
    }

    #[test]
    fn links_are_refused() {
        let scratch = Scratch::new("link");
        let target = scratch.0.join("target");
        OsStorage.create_file_private(&target).unwrap();
        let link = scratch.0.join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(OsStorage.check_private(&link).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(OsStorage.create_file_private(&link).is_err());
        // A dangling link is not followed to make its target either.
        let dangling = scratch.0.join("dangling");
        std::os::unix::fs::symlink(scratch.0.join("nowhere"), &dangling).unwrap();
        assert!(OsStorage.create_file_private(&dangling).is_err());
        assert!(!scratch.0.join("nowhere").exists());
    }

    #[test]
    fn loose_file_is_refused() {
        let scratch = Scratch::new("loose-file");
        let path = scratch.0.join("open");
        std::fs::write(&path, b"x").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(OsStorage.check_private(&path).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }

    fn private_tmp(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        OsStorage.create_file_private(&path).unwrap().write_all(bytes).unwrap();
        path
    }

    #[test]
    fn replace_is_atomic_and_keeps_privacy() {
        let scratch = Scratch::new("replace");
        let to = scratch.0.join("settings.json");
        std::fs::write(&to, b"old").unwrap();
        let from = private_tmp(&scratch.0, "settings.json.tmp", b"new");
        OsStorage.replace_atomic(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        assert!(!from.exists());
        OsStorage.check_private(&to).unwrap();
    }

    #[test]
    fn replace_onto_nothing_creates_it() {
        let scratch = Scratch::new("replace-missing");
        let to = scratch.0.join("grants.json");
        let from = private_tmp(&scratch.0, "grants.json.tmp", b"first");
        OsStorage.replace_atomic(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"first");
        assert!(!from.exists());
        OsStorage.check_private(&to).unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_synced_is_no_failure() {
        let scratch = Scratch::new("replace-nosync");
        let to = scratch.0.join("a");
        for (n, refused) in [
            io::Error::from_raw_os_error(libc::ENOTSUP),
            io::Error::from_raw_os_error(libc::EINVAL),
            io::Error::from(io::ErrorKind::Unsupported),
        ]
        .into_iter()
        .enumerate()
        {
            let from = private_tmp(&scratch.0, &format!("a.tmp{n}"), format!("v{n}").as_bytes());
            unix::replace_with(&from, &to, |_| Err(refused)).unwrap();
            assert_eq!(std::fs::read(&to).unwrap(), format!("v{n}").as_bytes());
        }
        // A real failure still says so (the file is replaced; its folder's
        // entry may not be on disk).
        let from = private_tmp(&scratch.0, "a.tmp-eio", b"eio");
        let err = unix::replace_with(&from, &to, |_| Err(io::Error::from_raw_os_error(libc::EIO))).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EIO));
        assert_eq!(std::fs::read(&to).unwrap(), b"eio");
    }

    #[test]
    fn replace_needs_a_from() {
        let scratch = Scratch::new("replace-nofrom");
        let err = OsStorage.replace_atomic(&scratch.0.join("absent"), &scratch.0.join("to")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(!scratch.0.join("to").exists());
    }

    #[test]
    fn locks_exclude_each_other() {
        let scratch = Scratch::new("lock");
        let path = scratch.0.join("lock");
        let first = OsStorage.create_file_private(&path).unwrap();
        let second = File::open(&path).unwrap();
        OsStorage.lock_exclusive(&first).unwrap();
        assert!(!OsStorage.try_lock_exclusive(&second).unwrap());
        first.unlock().unwrap();
        assert!(OsStorage.try_lock_exclusive(&second).unwrap());
    }

    #[test]
    fn capability_matches_ceiling() {
        assert_eq!(OsStorage.capability(), capability());
        assert!(capability().is_available());
    }
}
