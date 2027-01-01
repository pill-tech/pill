//! The Windows sealed walker: every part opened with `NtCreateFile` relative
//! to the folder handle before it (`OBJECT_ATTRIBUTES.RootDirectory`), with
//! `FILE_OPEN_REPARSE_POINT`, so no reparse point is ever traversed; what
//! opened is then looked at (`FileAttributeTagInfo`) and refused when it is
//! a reparse point of any tag, unless the call only looks
//! ([`at::stat`] says [`Kind::Link`]). Names are checked first
//! ([`check_windows_name`]): Windows never sees `..`, a stream, a device or
//! a name it would trim.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::Path;

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FileRenameInformation, FileRenameInformationEx, NtCreateFile, NtSetInformationFile, FILE_CREATE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT,
    FILE_RENAME_IGNORE_READONLY_ATTRIBUTE, FILE_RENAME_INFORMATION, FILE_RENAME_POSIX_SEMANTICS, FILE_RENAME_REPLACE_IF_EXISTS, FILE_SYNCHRONOUS_IO_NONALERT, NTCREATEFILE_CREATE_DISPOSITION,
    NTCREATEFILE_CREATE_OPTIONS,
};
use windows_sys::Win32::Foundation::{
    RtlNtStatusToDosError, ERROR_ACCESS_DENIED, ERROR_DIRECTORY, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE, NTSTATUS,
    OBJ_CASE_INSENSITIVE, STATUS_INVALID_INFO_CLASS, STATUS_INVALID_PARAMETER, STATUS_NOT_SUPPORTED, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileAttributeTagInfo, FileBasicInfo, FileDispositionInfo, FileDispositionInfoEx, FileFullDirectoryInfo, FileFullDirectoryRestartInfo, FileIdInfo, FileStandardInfo, FlushFileBuffers,
    GetDriveTypeW, GetFileInformationByHandleEx, ReOpenFile, SetFileInformationByHandle, DELETE, FILE_ADD_FILE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_BASIC_INFO, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FULL_DIR_INFO, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_ID_INFO,
    FILE_INFO_BY_HANDLE_CLASS, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FILE_TRAVERSE, FILE_WRITE_ATTRIBUTES,
    FILE_WRITE_DATA, OPEN_EXISTING, SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use super::at::{Kind, OpenFile, Stat};
use super::{check_windows_name, link_refused, windows_absolute, FileIdentity};
use crate::storage::windows::long_path;

/// Every open shares as Unix does: another may read, write, rename or
/// take away what this one holds.
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
/// A folder opened only to go through it (`O_PATH`/`O_SEARCH`).
const DIR_PASS: u32 = FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE;
/// A folder opened to be listed and gone through (`O_RDONLY | O_DIRECTORY`).
const DIR_READ: u32 = FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE;
/// A name opened only to be looked at or taken away.
const LOOK: u32 = FILE_READ_ATTRIBUTES | SYNCHRONIZE;
/// `GetDriveTypeW`: a network drive (`DRIVE_REMOTE`), and no such drive.
const DRIVE_REMOTE: u32 = 4;
const DRIVE_NO_ROOT_DIR: u32 = 1;
/// 100 ns ticks from 1601 (a `FILETIME`) to 1970.
const TICKS_TO_UNIX: i64 = 116_444_736_000_000_000;

fn os_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

fn nt_error(status: NTSTATUS) -> io::Error {
    // SAFETY: a pure lookup of a status code.
    os_error(unsafe { RtlNtStatusToDosError(status) })
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// One name, as Windows would take it: checked ([`check_windows_name`]),
/// in UTF-16, no terminator.
fn one(name: &OsStr) -> io::Result<Vec<u16>> {
    let text = check_windows_name(name)?;
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() > 255 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{name:?} is longer than a name may be")));
    }
    Ok(units)
}

/// One name as a folder's own listing gave it, not checked: only to take away
/// what has it. A guest or a program that asks the system itself may have made one
/// Windows would trim or take for a device's.
fn listed(name: &OsStr) -> Vec<u16> {
    name.encode_wide().collect()
}

/// `name` (UTF-16, checked) in the folder held as `dir`, opened by
/// `NtCreateFile` relative to it: never by a path from the top. Every handle
/// it gives may be looked at (`FILE_READ_ATTRIBUTES`, which the walker's
/// reparse and identity checks need and `NtCreateFile`, unlike
/// `CreateFileW`, never adds) and waited on (`SYNCHRONIZE`).
fn nt_open(dir: RawHandle, name: &[u16], access: u32, disposition: NTCREATEFILE_CREATE_DISPOSITION, options: NTCREATEFILE_CREATE_OPTIONS) -> io::Result<OwnedHandle> {
    let bytes = u16::try_from(name.len() * 2).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a name too long"))?;
    let object = UNICODE_STRING { Length: bytes, MaximumLength: bytes, Buffer: name.as_ptr().cast_mut() };
    let attributes = OBJECT_ATTRIBUTES {
        Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: dir as HANDLE,
        ObjectName: &object,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: std::ptr::null(),
        SecurityQualityOfService: std::ptr::null(),
    };
    let mut handle: HANDLE = std::ptr::null_mut();
    // SAFETY: plain data, written by the call.
    let mut status_block: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: the name and attributes live across the call; the handle and
    // status block are written by it; no extended attributes are given.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            access | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            &attributes,
            &mut status_block,
            std::ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            SHARE_ALL,
            disposition,
            options | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null(),
            0,
        )
    };
    if status < 0 {
        return Err(nt_error(status));
    }
    // SAFETY: a handle the call just opened, owned by nothing else.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) })
}

/// A full path opened by `CreateFileW`, as Windows resolves it: links
/// followed unless `no_follow`.
fn create_file(path: &Path, access: u32, flags: u32) -> io::Result<OwnedHandle> {
    let path = wide(path.as_os_str());
    // SAFETY: a NUL-terminated wide path; no security attributes or template.
    let handle = unsafe { CreateFileW(path.as_ptr(), access, SHARE_ALL, std::ptr::null(), OPEN_EXISTING, flags, std::ptr::null_mut()) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a handle just opened, owned by nothing else.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) })
}

/// `T`, read from the handle as the class `class` says.
fn info<T: Copy>(held: RawHandle, class: FILE_INFO_BY_HANDLE_CLASS) -> io::Result<T> {
    let mut out = std::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: a buffer of the class's own type and size; a handle held open.
    let ok = unsafe { GetFileInformationByHandleEx(held as HANDLE, class, out.as_mut_ptr().cast(), std::mem::size_of::<T>() as u32) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: filled by the call (and zeroed before it).
    Ok(unsafe { out.assume_init() })
}

fn set_info<T>(held: RawHandle, class: FILE_INFO_BY_HANDLE_CLASS, value: &T) -> io::Result<()> {
    // SAFETY: a value of the class's own type and size; a handle held open.
    let ok = unsafe { SetFileInformationByHandle(held as HANDLE, class, (value as *const T).cast(), std::mem::size_of::<T>() as u32) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn tag(held: RawHandle) -> io::Result<FILE_ATTRIBUTE_TAG_INFO> {
    info::<FILE_ATTRIBUTE_TAG_INFO>(held, FileAttributeTagInfo)
}

/// The handle, unless what it holds is a reparse point (any tag).
fn no_reparse(handle: OwnedHandle) -> io::Result<OwnedHandle> {
    if tag(handle.as_raw_handle())?.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(link_refused());
    }
    Ok(handle)
}

/// What `held` is, by `FileIdInfo`. Only NTFS and ReFS keep one; FAT,
/// FAT32 and exFAT answer `STATUS_INVALID_PARAMETER`, said here as
/// `Unsupported`: a sealed walk there fails closed, never with a weaker
/// identity.
fn identity_of(held: RawHandle) -> io::Result<FileIdentity> {
    let id = info::<FILE_ID_INFO>(held, FileIdInfo).map_err(|err| {
        if err.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            io::Error::new(io::ErrorKind::Unsupported, "this drive keeps no NTFS or ReFS file identity (FAT, FAT32 or exFAT): a sealed folder needs NTFS or ReFS")
        } else {
            err
        }
    })?;
    Ok(FileIdentity { volume: id.VolumeSerialNumber, file: u128::from_le_bytes(id.FileId.Identifier) })
}

pub(super) fn identity(file: &File) -> io::Result<FileIdentity> {
    identity_of(file.as_raw_handle())
}

/// How many names `file` has.
pub(super) fn links(file: &File) -> io::Result<u64> {
    links_of(file.as_raw_handle())
}

fn links_of(held: RawHandle) -> io::Result<u64> {
    Ok(u64::from(info::<FILE_STANDARD_INFO>(held, FileStandardInfo)?.NumberOfLinks))
}

/// How many names what `path` names has, a reparse point as itself. One past
/// `MAX_PATH` is reached as std reaches it: `CreateFileW` says of the bare
/// path that it is not there.
pub(super) fn links_at(path: &Path) -> io::Result<u64> {
    let held = create_file(&long_path(path), FILE_READ_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)?;
    links_of(held.as_raw_handle())
}

/// What `path` names (where it leads when `follow`), and whether it is
/// itself a reparse point.
pub(super) fn identity_of_path(path: &Path, follow: bool) -> io::Result<(FileIdentity, bool)> {
    let flags = FILE_FLAG_BACKUP_SEMANTICS | if follow { 0 } else { FILE_FLAG_OPEN_REPARSE_POINT };
    let held = create_file(path, FILE_READ_ATTRIBUTES, flags)?;
    let reparse = tag(held.as_raw_handle())?.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    Ok((identity_of(held.as_raw_handle())?, reparse))
}

pub(super) fn refuse_reparse(file: &File) -> io::Result<()> {
    if tag(file.as_raw_handle())?.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(link_refused());
    }
    Ok(())
}

pub(super) fn open_no_reparse(options: &mut std::fs::OpenOptions, path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    let file = options.open(path)?;
    refuse_reparse(&file)?;
    Ok(file)
}

pub(super) fn sync_dir(path: &Path) -> io::Result<()> {
    let held = match create_file(path, FILE_GENERIC_WRITE, FILE_FLAG_BACKUP_SEMANTICS) {
        Ok(held) => held,
        Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => return Ok(()),
        Err(err) => return Err(err),
    };
    flush_dir(&held)
}

/// Flushes the folder `held`, open to write, where its file system does that for one.
fn flush_dir(held: &OwnedHandle) -> io::Result<()> {
    // SAFETY: a handle held open.
    if unsafe { FlushFileBuffers(held.as_raw_handle() as HANDLE) } == 0 {
        let err = io::Error::last_os_error();
        if matches!(err.raw_os_error(), Some(code) if code == ERROR_ACCESS_DENIED as i32 || code == ERROR_INVALID_FUNCTION as i32) {
            return Ok(());
        }
        return Err(err);
    }
    Ok(())
}

pub(super) fn may_write(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    let access = if meta.is_dir() { FILE_ADD_FILE } else { FILE_WRITE_DATA };
    create_file(path, access, FILE_FLAG_BACKUP_SEMANTICS).is_ok()
}

/// The read-only attribute of what `held` holds set to `read_only`,
/// through a handle reopened from it (never by its name); a folder's is
/// left as it is (Windows reads it as "customized", not "read-only").
pub(super) fn set_read_only(held: &impl AsRawHandle, read_only: bool) -> io::Result<()> {
    // A folder is left as it is, looked at through the handle held: a
    // folder's handle cannot be reopened (`ReOpenFile` opens files alone).
    if tag(held.as_raw_handle())?.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return Ok(());
    }
    // SAFETY: a handle held open; the flags are among those ReOpenFile takes.
    let reopened = unsafe { ReOpenFile(held.as_raw_handle() as HANDLE, FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES, SHARE_ALL, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT) };
    if reopened == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a handle just opened, owned by nothing else.
    let reopened = unsafe { OwnedHandle::from_raw_handle(reopened as RawHandle) };
    let mut basic = info::<FILE_BASIC_INFO>(reopened.as_raw_handle(), FileBasicInfo)?;
    if basic.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 || (basic.FileAttributes & FILE_ATTRIBUTE_READONLY != 0) == read_only {
        return Ok(());
    }
    let attributes = if read_only { basic.FileAttributes | FILE_ATTRIBUTE_READONLY } else { basic.FileAttributes & !FILE_ATTRIBUTE_READONLY };
    // Times of 0 are left as they are.
    basic = FILE_BASIC_INFO { CreationTime: 0, LastAccessTime: 0, LastWriteTime: 0, ChangeTime: 0, FileAttributes: if attributes == 0 { FILE_ATTRIBUTE_NORMAL } else { attributes } };
    set_info(reopened.as_raw_handle(), FileBasicInfo, &basic)
}

/// A `FILETIME` count as a time; none for 0 (never set).
fn filetime(ticks: i64) -> Option<std::time::SystemTime> {
    if ticks == 0 {
        return None;
    }
    let since = ticks.checked_sub(TICKS_TO_UNIX)?;
    let secs = since.div_euclid(10_000_000);
    let nanos = since.rem_euclid(10_000_000) * 100;
    super::at::time(secs, nanos)
}

fn stat_of(held: RawHandle) -> io::Result<Stat> {
    let basic = info::<FILE_BASIC_INFO>(held, FileBasicInfo)?;
    let standard = info::<FILE_STANDARD_INFO>(held, FileStandardInfo)?;
    let identity = identity_of(held)?;
    let attributes = basic.FileAttributes;
    let kind = if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        Kind::Link
    } else if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        Kind::Dir
    } else {
        Kind::File
    };
    let mode = match kind {
        Kind::Dir => 0o755,
        _ if attributes & FILE_ATTRIBUTE_READONLY != 0 => 0o444,
        _ => 0o644,
    };
    Ok(Stat {
        kind,
        len: u64::try_from(standard.EndOfFile).unwrap_or(0),
        mode,
        modified: filetime(basic.LastWriteTime),
        changed: filetime(basic.ChangeTime),
        id: identity.compact(),
        identity,
        links: u64::from(standard.NumberOfLinks),
    })
}

/// What `held` holds taken away when it is closed, as POSIX would (its name
/// gone at once), read-only or not; where the drive knows no such thing
/// (FAT), as Windows always did. A read-only file the system will not take
/// away so (access denied) has its read-only attribute cleared through a
/// handle reopened from `held`, then is taken away.
fn delete(held: &OwnedHandle) -> io::Result<()> {
    let ex = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE };
    let plain = || set_info(held.as_raw_handle(), FileDispositionInfo, &FILE_DISPOSITION_INFO { DeleteFile: true });
    match set_info(held.as_raw_handle(), FileDispositionInfoEx, &ex) {
        Err(err) if matches!(err.raw_os_error(), Some(code) if [ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, ERROR_INVALID_FUNCTION].iter().any(|c| *c as i32 == code)) => match plain() {
            Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) && read_only(held) => {
                set_read_only(held, false)?;
                plain()
            }
            done => done,
        },
        Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) && read_only(held) => {
            set_read_only(held, false)?;
            set_info(held.as_raw_handle(), FileDispositionInfoEx, &ex)
        }
        done => done,
    }
}

fn read_only(held: &OwnedHandle) -> bool {
    tag(held.as_raw_handle()).is_ok_and(|now| now.FileAttributes & FILE_ATTRIBUTE_READONLY != 0 && now.FileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0)
}

pub(crate) mod at {
    use super::*;

    /// A folder held open: its handle.
    pub type Dir = OwnedHandle;

    /// The folder at `path`, held open: only for a path nothing else writes
    /// on the way to (the node's own folders). As Windows resolves it.
    pub fn open_path(path: &Path) -> io::Result<OwnedHandle> {
        let held = create_file(path, DIR_READ, FILE_FLAG_BACKUP_SEMANTICS)?;
        if tag(held.as_raw_handle())?.FileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(os_error(ERROR_DIRECTORY));
        }
        Ok(held)
    }

    /// The root folder of the drive `letter` (`X:\`), held open only to go
    /// through it. A network drive is refused: it is a UNC share by another
    /// name, and what a server says a file is cannot be held to.
    pub fn open_drive_root(letter: char) -> io::Result<OwnedHandle> {
        if !letter.is_ascii_alphabetic() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{letter:?} is no drive")));
        }
        let root = wide(OsStr::new(&format!("{}:\\", letter.to_ascii_uppercase())));
        // SAFETY: a NUL-terminated wide path.
        match unsafe { GetDriveTypeW(root.as_ptr()) } {
            DRIVE_REMOTE => return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{letter}: is a network drive: never walked as a sealed folder"))),
            DRIVE_NO_ROOT_DIR => return Err(io::Error::from(io::ErrorKind::NotFound)),
            _ => {}
        }
        let path = format!(r"\\?\{}:\", letter.to_ascii_uppercase());
        no_reparse(create_file(Path::new(&path), DIR_PASS, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)?)
    }

    /// The folder `name` in `dir`, opened only to go through it (search
    /// permission), never through a reparse point.
    pub fn pass_dir(dir: &OwnedHandle, name: &OsStr) -> io::Result<OwnedHandle> {
        no_reparse(nt_open(dir.as_raw_handle(), &one(name)?, DIR_PASS, FILE_OPEN, FILE_DIRECTORY_FILE)?)
    }

    /// The folder `name` in `dir`, never through a reparse point.
    pub fn open_dir(dir: &OwnedHandle, name: &OsStr) -> io::Result<OwnedHandle> {
        no_reparse(nt_open(dir.as_raw_handle(), &one(name)?, DIR_READ, FILE_OPEN, FILE_DIRECTORY_FILE)?)
    }

    /// As [`sync_dir`](crate::sealed_root::sync_dir), of the folder `name` in `dir`, never
    /// through a reparse point. (Opened anew to write: a folder's handle cannot be reopened.)
    pub fn sync_dir(dir: &OwnedHandle, name: &OsStr) -> io::Result<()> {
        // First: where it may not be opened to write, that it is a folder is known all the same.
        open_dir(dir, name)?;
        match nt_open(dir.as_raw_handle(), &one(name)?, FILE_GENERIC_WRITE, FILE_OPEN, FILE_DIRECTORY_FILE).and_then(no_reparse) {
            Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => Ok(()),
            held => flush_dir(&held?),
        }
    }

    /// A file `name` in `dir`, opened as `how` says, never through a
    /// reparse point. To read, a folder opens too (as on Unix), for the
    /// caller to look at; to write, only a file. `how.mode` is Unix's:
    /// nothing here (the folder's access list says who may read).
    pub fn open_file(dir: &OwnedHandle, name: &OsStr, how: OpenFile) -> io::Result<File> {
        let name = one(name)?;
        let (access, options) = if how.write { (FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES, FILE_NON_DIRECTORY_FILE) } else { (FILE_GENERIC_READ, 0) };
        let disposition = if how.create_new { FILE_CREATE } else { FILE_OPEN };
        let held = no_reparse(nt_open(dir.as_raw_handle(), &name, access, disposition, options)?)?;
        Ok(File::from(held))
    }

    /// What `name` in `dir` is: a reparse point itself ([`Kind::Link`]),
    /// never where it leads.
    pub fn stat(dir: &OwnedHandle, name: &OsStr) -> io::Result<Stat> {
        let held = nt_open(dir.as_raw_handle(), &one(name)?, LOOK, FILE_OPEN, 0)?;
        stat_of(held.as_raw_handle())
    }

    /// What the folder or file held open as `held` is.
    pub fn fstat(held: &impl crate::sealed_root::at::Held) -> io::Result<Stat> {
        stat_of(held.as_raw_handle())
    }

    /// The folder at the full `path` (`X:\…` or `\\?\X:\…`,
    /// [`windows_absolute`]), opened a part at a time from the drive's
    /// root, never through a reparse point.
    pub fn open_root(path: &Path) -> io::Result<OwnedHandle> {
        let (letter, parts) = windows_absolute(path)?;
        let mut here = open_drive_root(letter)?;
        let Some((last, up)) = parts.split_last() else {
            return no_reparse(create_file(Path::new(&format!(r"\\?\{letter}:\")), DIR_READ, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)?);
        };
        for part in up {
            here = pass_dir(&here, OsStr::new(part))?;
        }
        open_dir(&here, OsStr::new(last))
    }

    /// Windows reads no link here: none is made ([`symlink`]) or followed.
    pub fn read_link(dir: &OwnedHandle, name: &OsStr) -> io::Result<std::path::PathBuf> {
        let _ = (dir, one(name)?);
        Err(io::Error::new(io::ErrorKind::Unsupported, "links are never read in a sealed folder on Windows"))
    }

    /// Take away the name `name` in `dir`: a file or a reparse point (a
    /// link, a junction: itself), never a folder nor what a link leads to.
    pub fn remove_file(dir: &OwnedHandle, name: &OsStr) -> io::Result<()> {
        remove_file_at(dir, &one(name)?)
    }

    fn remove_file_at(dir: &OwnedHandle, name: &[u16]) -> io::Result<()> {
        let held = open_to_delete(dir, name, 0)?;
        let now = tag(held.as_raw_handle())?.FileAttributes;
        if now & FILE_ATTRIBUTE_DIRECTORY != 0 && now & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
            return Err(io::Error::new(io::ErrorKind::IsADirectory, format!("{:?} is a folder", OsString::from_wide(name))));
        }
        delete(&held)
    }

    /// `name` in `dir`, itself, to be taken away: with the right to change its
    /// attributes where it is given, so a read-only file goes at once
    /// (`IGNORE_READONLY_ATTRIBUTE` asks for it), never by clearing the
    /// attribute every hard link shares.
    fn open_to_delete(dir: &OwnedHandle, name: &[u16], options: NTCREATEFILE_CREATE_OPTIONS) -> io::Result<OwnedHandle> {
        match nt_open(dir.as_raw_handle(), name, DELETE | LOOK | FILE_WRITE_ATTRIBUTES, FILE_OPEN, options) {
            Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => nt_open(dir.as_raw_handle(), name, DELETE | LOOK, FILE_OPEN, options),
            opened => opened,
        }
    }

    /// The folder at `path`, opened only to take away what is in it: as the
    /// standard library opens one, so that its path may be as long as any.
    pub(in crate::sealed_root) fn open_parent(path: &Path) -> io::Result<OwnedHandle> {
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::OpenOptions::new().access_mode(DIR_PASS).share_mode(SHARE_ALL).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
        if tag(held.as_raw_handle())?.FileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(os_error(ERROR_DIRECTORY));
        }
        Ok(held.into())
    }

    /// The folder `name` in `dir` to be emptied; `None` for anything else, a
    /// junction or another reparse point among them.
    pub(in crate::sealed_root) fn open_to_empty(dir: &OwnedHandle, name: &OsStr) -> io::Result<Option<OwnedHandle>> {
        match nt_open(dir.as_raw_handle(), &listed(name), DIR_READ, FILE_OPEN, FILE_DIRECTORY_FILE).and_then(no_reparse) {
            Err(err) if crate::sealed_root::is_link_or_not_dir(&err) => Ok(None),
            opened => opened.map(Some),
        }
    }

    /// Take away `name` in `dir`: a file or a reparse point, a junction or a
    /// link to a folder among them (itself).
    pub(in crate::sealed_root) fn remove_any_file(dir: &OwnedHandle, name: &OsStr) -> io::Result<()> {
        remove_file_at(dir, &listed(name))
    }

    /// Take away the empty folder `name` in `dir`, read-only or not.
    pub(in crate::sealed_root) fn remove_emptied(dir: &OwnedHandle, name: &OsStr) -> io::Result<()> {
        let held = no_reparse(open_to_delete(dir, &listed(name), FILE_DIRECTORY_FILE)?)?;
        match delete(&held) {
            Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
                let now = tag(held.as_raw_handle())?.FileAttributes;
                if now & FILE_ATTRIBUTE_READONLY == 0 {
                    return Err(err);
                }
                // Times of 0 are left as they are.
                set_info(held.as_raw_handle(), FileBasicInfo, &FILE_BASIC_INFO { CreationTime: 0, LastAccessTime: 0, LastWriteTime: 0, ChangeTime: 0, FileAttributes: now & !FILE_ATTRIBUTE_READONLY })?;
                delete(&held)
            }
            done => done,
        }
    }

    /// Move the folder `from` in `from_dir` to `to` in `to_dir`.
    pub(in crate::sealed_root) fn move_dir(from_dir: &OwnedHandle, from: &OsStr, to_dir: &OwnedHandle, to: &OsStr) -> io::Result<()> {
        rename_at(from_dir, &listed(from), to_dir, &one(to)?)
    }

    /// Take away the empty folder `name` in `dir` (a reparse point there
    /// fails).
    pub fn remove_dir(dir: &OwnedHandle, name: &OsStr) -> io::Result<()> {
        let held = no_reparse(nt_open(dir.as_raw_handle(), &one(name)?, DELETE | LOOK, FILE_OPEN, FILE_DIRECTORY_FILE)?)?;
        delete(&held)
    }

    /// Windows keeps no Unix permissions: a file's read-only attribute
    /// follows the owner's write bit ([`super::set_read_only`]); a folder
    /// is left as it is.
    pub fn chmod(held: &impl crate::sealed_root::at::Held, mode: u32) -> io::Result<()> {
        set_read_only(held, mode & 0o200 == 0)
    }

    /// The folder `name` made in `dir` (`mode` is Unix's: nothing here).
    pub fn make_dir(dir: &OwnedHandle, name: &OsStr, mode: u32) -> io::Result<()> {
        let _ = mode;
        nt_open(dir.as_raw_handle(), &one(name)?, FILE_LIST_DIRECTORY | SYNCHRONIZE, FILE_CREATE, FILE_DIRECTORY_FILE).map(drop)
    }

    /// Refused: a sealed folder on Windows makes no links (they need a
    /// privilege, and none is ever followed).
    pub fn symlink(target: &Path, dir: &OwnedHandle, name: &OsStr) -> io::Result<()> {
        let _ = (target, dir, one(name)?);
        Err(io::Error::new(io::ErrorKind::Unsupported, "links are not made in a sealed folder on Windows"))
    }

    /// Move `from` in `from_dir` onto `to` in `to_dir`, each named in its own
    /// folder held open; a reparse point at `from` is moved itself, one at
    /// `to` replaced. POSIX semantics where the drive has them (NTFS): a
    /// file open elsewhere is replaced all the same.
    pub fn rename_between(from_dir: &OwnedHandle, from: &OsStr, to_dir: &OwnedHandle, to: &OsStr) -> io::Result<()> {
        rename_at(from_dir, &one(from)?, to_dir, &one(to)?)
    }

    fn rename_at(from_dir: &OwnedHandle, from: &[u16], to_dir: &OwnedHandle, to: &[u16]) -> io::Result<()> {
        let held = nt_open(from_dir.as_raw_handle(), from, DELETE | LOOK, FILE_OPEN, 0)?;
        let head = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
        let bytes = to.len() * 2;
        // Never less than the structure itself: a one-letter name would
        // otherwise be refused (`STATUS_INFO_LENGTH_MISMATCH`).
        let size = (head + bytes).max(std::mem::size_of::<FILE_RENAME_INFORMATION>());
        // u64s: aligned for the handle the structure holds.
        let mut buffer = vec![0u64; size.div_ceil(8) + 1];
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        let rename = |class, flags: u32| -> NTSTATUS {
            // SAFETY: the buffer holds the structure and the name after it;
            // it is written in place before the call reads it.
            unsafe {
                (*info).Anonymous.Flags = flags;
                (*info).RootDirectory = to_dir.as_raw_handle() as HANDLE;
                (*info).FileNameLength = bytes as u32;
                std::ptr::copy_nonoverlapping(to.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(), to.len());
                let mut status_block: IO_STATUS_BLOCK = std::mem::zeroed();
                NtSetInformationFile(held.as_raw_handle() as HANDLE, &mut status_block, info as *const std::ffi::c_void, size as u32, class)
            }
        };
        let mut status = rename(FileRenameInformationEx, FILE_RENAME_REPLACE_IF_EXISTS | FILE_RENAME_POSIX_SEMANTICS | FILE_RENAME_IGNORE_READONLY_ATTRIBUTE);
        if matches!(status, STATUS_INVALID_INFO_CLASS | STATUS_NOT_SUPPORTED | STATUS_INVALID_PARAMETER) {
            // An older Windows, or a drive with no POSIX renames: the plain
            // one, replacing (`ReplaceIfExists`, the union's first byte).
            status = rename(FileRenameInformation, 1);
        }
        if status < 0 {
            return Err(nt_error(status));
        }
        Ok(())
    }

    /// The names in `dir`, `.` and `..` aside: at most
    /// [`crate::sealed_root::at::MAX_NAMES`]. Listed through a handle of
    /// its own, reopened from `dir`, so no other listing moves it on.
    pub fn names(dir: &OwnedHandle) -> io::Result<Vec<OsString>> {
        crate::sealed_root::at::every_name(some_names(dir, crate::sealed_root::at::MAX_NAMES)?)
    }

    /// The first `most` names in `dir`, and whether it has more.
    pub(in crate::sealed_root) fn some_names(dir: &OwnedHandle, most: usize) -> io::Result<(Vec<OsString>, bool)> {
        // The folder itself, opened again relative to its own handle (an
        // empty name): a listing cursor of its own. `ReOpenFile` opens no
        // folder (it asks for a file alone).
        let own = no_reparse(nt_open(dir.as_raw_handle(), &[], FILE_LIST_DIRECTORY | SYNCHRONIZE, FILE_OPEN, FILE_DIRECTORY_FILE)?)?;
        let mut out = Vec::new();
        let mut buffer = vec![0u64; 64 * 1024 / 8];
        let mut class = FileFullDirectoryRestartInfo;
        loop {
            // SAFETY: a buffer as long as said; a handle held open.
            let ok = unsafe { GetFileInformationByHandleEx(own.as_raw_handle() as HANDLE, class, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32) };
            if ok == 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                    return Ok((out, false));
                }
                return Err(err);
            }
            class = FileFullDirectoryInfo;
            let base = buffer.as_ptr().cast::<u8>();
            let mut offset = 0usize;
            loop {
                // SAFETY: each entry lies in the buffer, at an offset the
                // last one gave (8-byte aligned, as the system writes them);
                // read through a raw pointer, whose provenance is the whole
                // buffer, since the name runs past the structure.
                let entry = unsafe { base.add(offset).cast::<FILE_FULL_DIR_INFO>() };
                // SAFETY: as above.
                let (length, next) = unsafe { ((*entry).FileNameLength as usize / 2, (*entry).NextEntryOffset) };
                // SAFETY: the name's units follow the entry, as long as it says.
                let name = unsafe { std::slice::from_raw_parts(std::ptr::addr_of!((*entry).FileName).cast::<u16>(), length) };
                if name != [b'.' as u16] && name != [b'.' as u16, b'.' as u16] {
                    if out.len() >= most {
                        return Ok((out, true));
                    }
                    out.push(OsString::from_wide(name));
                }
                if next == 0 {
                    break;
                }
                offset += next as usize;
            }
        }
    }

    /// Never on Windows here (block cloning is ReFS's alone): the caller
    /// copies.
    pub fn clone_file(source: &File, dir: &OwnedHandle, name: &OsStr) -> bool {
        let _ = (source, dir, name);
        false
    }
}
