//! The watchdog's Windows side: what Unix does with signals, `getppid`,
//! `kill`, inherited descriptors and `stat`, done with Windows' own calls.
//!
//! - A stop comes as a console control event (Ctrl+C, Ctrl+Break, the
//!   console closed, the machine shutting down). The hub runs in a process
//!   group of its own, so the stop is passed to it as Ctrl+Break to that
//!   group ([`request_stop`]), the nearest thing to SIGTERM.
//! - The parent is watched through a handle to it ([`watch`]): the kernel
//!   object is that very process, so a process id used again is never
//!   taken for it.
//! - The gateway is told by its program's own name, `pill-gateway.exe`
//!   ([`is_gateway`]), and killed only after its name is read again on the
//!   handle that kills it ([`kill_gateway`]).
//! - The status pipe is an anonymous pipe whose write end alone is
//!   inherited ([`status_pipe`]).
//! - A file's identity is its volume serial number and file index, read on
//!   a handle to it ([`info_of_file`]).

use std::ffi::c_void;
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, SetHandleInformation, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, HANDLE_FLAG_INHERIT};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    FileBasicInfo, GetDiskFreeSpaceExW, GetFileInformationByHandle, GetFileInformationByHandleEx, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT, CTRL_SHUTDOWN_EVENT};
use windows_sys::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE};

use crate::FileInfo;

/// `CREATE_NEW_PROCESS_GROUP`: the hub in a group of its own, so a stop is
/// passed to it alone, as Ctrl+Break ([`request_stop`]).
pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
/// `SYNCHRONIZE`: enough to wait on a process.
const SYNCHRONIZE: u32 = 0x0010_0000;
/// `STILL_ACTIVE`: the exit code of a process that runs.
const STILL_ACTIVE: u32 = 259;
/// `ERROR_NOT_SAME_DEVICE`: a rename across volumes (Unix's `EXDEV`).
pub const ERROR_NOT_SAME_DEVICE: i32 = 17;
/// The gateway's program, as `pill-hub` starts it.
const GATEWAY_PROGRAM: &str = "pill-gateway.exe";
/// 100 ns ticks from 1601-01-01 (Windows' epoch) to 1970-01-01.
const EPOCH_TICKS: i64 = 116_444_736_000_000_000;
/// `ProcessCommandLineInformation`: a process's command line, as a
/// `UNICODE_STRING` (Windows 8.1 and later, with query-limited rights).
const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
/// `STATUS_INFO_LENGTH_MISMATCH`: the buffer was too small; the length
/// wanted is said.
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(process: HANDLE, class: u32, info: *mut c_void, length: u32, returned: *mut u32) -> i32;
}

/// `UNICODE_STRING`: a length in bytes and a pointer to UTF-16.
#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

/// Takes over the console's control events: each one that ends a console
/// program (Ctrl+C, Ctrl+Break, the console closed, the machine shutting
/// down) is a stop ([`crate::request_stop`]).
pub fn install_ctrl_handler() {
    // SAFETY: a handler of the right signature, for the life of the
    // process; it only touches atomics and asks the hub to stop.
    if unsafe { SetConsoleCtrlHandler(Some(on_ctrl), 1) } == 0 {
        eprintln!("pill-watchdog: console control events: {}", io::Error::last_os_error());
    }
}

/// Ctrl+C and Ctrl+Break: a stop, and the watchdog goes on to end it.
/// The console closed and a shutdown end the process as soon as the
/// handler returns: it waits until the watchdog's run is over (the hub
/// stopped, or killed at the end of its grace), within what Windows allows.
unsafe extern "system" fn on_ctrl(event: u32) -> i32 {
    match event {
        CTRL_C_EVENT | CTRL_BREAK_EVENT => {
            crate::request_stop();
            1
        }
        CTRL_CLOSE_EVENT | CTRL_SHUTDOWN_EVENT => {
            crate::request_stop();
            crate::wait_finished();
            1
        }
        _ => 0,
    }
}

/// Asks the hub (process `pid`, the leader of a group of its own) to stop:
/// Ctrl+Break to its group, which it takes as Unix's SIGTERM. Says whether
/// it was sent: with no console to share (a service), it is not, and the
/// stop's grace ends in a kill.
pub fn request_stop(pid: u32) -> bool {
    // SAFETY: an event to one process group, the hub's own.
    unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) != 0 }
}

/// Watches the process `pid`: `gone` runs once it has ended, or at once
/// when there is no such process to watch. Waits on the process itself,
/// never polling its id, where it can.
/// A process that cannot be opened for another reason (another user's,
/// `ERROR_ACCESS_DENIED`: Unix's `EPERM`) is not taken for gone: it is said,
/// and its id asked after every [`PARENT_POLL`], as Unix asks with
/// `kill(pid, 0)`, until it is gone or can be waited on.
pub fn watch(pid: u32, gone: impl FnOnce() + Send + 'static) {
    match open_to_watch(pid) {
        Ok(Some(process)) => {
            std::thread::spawn(move || wait_then(process, gone));
        }
        Ok(None) => gone(),
        Err(error) => {
            eprintln!("pill-watchdog: the process that started it ({pid}) cannot be waited on ({error}); asking after it every {}s instead", PARENT_POLL.as_secs());
            std::thread::spawn(move || loop {
                std::thread::sleep(PARENT_POLL);
                match open_to_watch(pid) {
                    Ok(Some(process)) => return wait_then(process, gone),
                    Ok(None) => return gone(),
                    Err(_) => {}
                }
            });
        }
    }
}

/// How often the process that started the watchdog is asked after, when
/// it cannot be waited on.
const PARENT_POLL: std::time::Duration = std::time::Duration::from_secs(1);

/// A handle to wait on `pid` with; none where there is no such process
/// (`ERROR_INVALID_PARAMETER`); else why it could not be opened.
fn open_to_watch(pid: u32) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: a handle opened to wait on; GetLastError reads this thread's
    // own error right after.
    let (handle, error) = unsafe { (OpenProcess(SYNCHRONIZE, 0, pid), GetLastError()) };
    if handle.is_null() {
        return if error == ERROR_INVALID_PARAMETER { Ok(None) } else { Err(io::Error::from_raw_os_error(error as i32)) };
    }
    // SAFETY: a handle just opened here, owned by nothing else.
    Ok(Some(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

fn wait_then(process: OwnedHandle, gone: impl FnOnce()) {
    // SAFETY: a process handle alive for the wait.
    unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) };
    gone();
}

/// A process handle opened for `access`, closed when dropped.
struct Process(HANDLE);

impl Process {
    fn open(pid: u32, access: u32) -> Option<Process> {
        // SAFETY: a plain open; a null handle is no process.
        let handle = unsafe { OpenProcess(access, 0, pid) };
        (!handle.is_null()).then_some(Process(handle))
    }

    fn running(&self) -> bool {
        let mut code = 0u32;
        // SAFETY: a live handle opened with query rights, and a u32 to fill.
        unsafe { GetExitCodeProcess(self.0, &mut code) != 0 && code == STILL_ACTIVE }
    }

    /// Its program's file name (no folder).
    fn program_name(&self) -> Option<String> {
        let mut buffer = vec![0u16; 32_768];
        let mut len = buffer.len() as u32;
        // SAFETY: a live handle opened with query rights; the buffer is as
        // long as `len` says, and is filled up to the length given back.
        if unsafe { QueryFullProcessImageNameW(self.0, 0, buffer.as_mut_ptr(), &mut len) } == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buffer[..len as usize]);
        Path::new(&path).file_name().map(|name| name.to_string_lossy().into_owned())
    }

    /// Its command line, as it was started.
    fn command_line(&self) -> Option<String> {
        let mut buffer = vec![0u64; 4096];
        loop {
            let mut returned = 0u32;
            // SAFETY: a live handle opened with query rights; the buffer is
            // as long as said, 8-byte aligned for the UNICODE_STRING the
            // call writes at its start, whose text it puts after it.
            let status = unsafe { NtQueryInformationProcess(self.0, PROCESS_COMMAND_LINE_INFORMATION, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32, &mut returned) };
            if status == STATUS_INFO_LENGTH_MISMATCH && (returned as usize) > buffer.len() * 8 {
                buffer = vec![0u64; (returned as usize).div_ceil(8)];
                continue;
            }
            if status < 0 {
                return None;
            }
            return text_at_start(&buffer, returned);
        }
    }

    /// Running `pill-gateway.exe`, started with the setup at `setup` (its
    /// command names it), as on Unix: a process the gateway's id was given
    /// to since, or another hub's gateway, is not this one.
    fn is_gateway(&self, setup: &str) -> bool {
        self.running()
            && self.program_name().is_some_and(|name| name.eq_ignore_ascii_case(GATEWAY_PROGRAM))
            && self.command_line().is_some_and(|command| crate::command_names(&command, setup))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: a handle this owns, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The text of the `UNICODE_STRING` at the start of `buffer`, of which the
/// call filled `returned` bytes: only where that text lies wholly within
/// them, after the string itself, and is aligned for UTF-16. What the
/// kernel says is checked, never taken on trust, before a slice is made.
fn text_at_start(buffer: &[u64], returned: u32) -> Option<String> {
    let head = std::mem::size_of::<UnicodeString>();
    let filled = (returned as usize).min(std::mem::size_of_val(buffer));
    if filled < head {
        return None;
    }
    // SAFETY: the buffer is 8-byte aligned and at least a UnicodeString
    // long; any bits are a UnicodeString (two u16 and a raw pointer).
    let text = unsafe { &*buffer.as_ptr().cast::<UnicodeString>() };
    let start = buffer.as_ptr() as usize;
    let at = text.buffer as usize;
    let len = usize::from(text.length);
    if text.buffer.is_null() || !at.is_multiple_of(2) || at < start + head || at.checked_add(len)? > start + filled {
        return None;
    }
    // SAFETY: `[at, at + len)` lies within the filled part of `buffer`, is
    // 2-aligned, and is only read while `buffer` is borrowed; the pointer is
    // made from `buffer` itself, so it carries `buffer`'s provenance.
    Some(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>().add(at - start).cast::<u16>(), len / 2) }))
}

/// Whether `pid` runs and is the hub's gateway: `pill-gateway.exe`, its
/// command naming the setup at `setup`.
pub fn is_gateway(pid: i32, setup: &Path) -> bool {
    u32::try_from(pid).ok().filter(|pid| *pid > 0).and_then(|pid| Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)).is_some_and(|process| process.is_gateway(&setup.to_string_lossy()))
}

/// Kills `pid` if it is still the gateway of `setup`, read again on the
/// very handle that kills it: an id the gateway's has been given to since
/// is left alone.
pub fn kill_gateway(pid: i32, setup: &Path) {
    let Some(process) = u32::try_from(pid).ok().filter(|pid| *pid > 0).and_then(|pid| Process::open(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION)) else { return };
    if process.is_gateway(&setup.to_string_lossy()) {
        // SAFETY: a live handle opened with terminate rights, to the gateway.
        unsafe { TerminateProcess(process.0, 1) };
    }
}

/// An anonymous pipe for the hub's status: the read end ours and never
/// inherited, the write end inheritable, for the hub to be handed
/// (`PILL_HUB_STATUS_HANDLE`) and ours closed once it is started.
pub fn status_pipe() -> io::Result<(File, OwnedHandle)> {
    let attributes = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: std::ptr::null_mut(), bInheritHandle: 1 };
    let (mut read, mut write): (HANDLE, HANDLE) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: two handles to fill, and attributes alive for the call.
    if unsafe { CreatePipe(&mut read, &mut write, &attributes, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both handles were just made here and are owned from here on.
    let (read, write) = unsafe { (OwnedHandle::from_raw_handle(read), OwnedHandle::from_raw_handle(write)) };
    // SAFETY: a handle this owns; only its inherit flag is cleared.
    if unsafe { SetHandleInformation(read.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((File::from(read), write))
}

/// How many bytes are on `pipe`, whose read end it is, to be read without a
/// wait. An error once it is empty and nothing holds its write end.
pub fn waiting_in(pipe: &impl AsRawHandle) -> io::Result<usize> {
    let mut waiting = 0u32;
    // SAFETY: a peek at a handle that is open here, reading nothing.
    let peeked = unsafe { PeekNamedPipe(pipe.as_raw_handle() as HANDLE, std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut waiting, std::ptr::null_mut()) };
    if peeked == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(waiting as usize)
}

/// The handle's value, as the hub is told it.
pub fn handle_value(handle: &OwnedHandle) -> usize {
    handle.as_raw_handle() as usize
}

fn unix_time(ticks: i64) -> (i64, i64) {
    let since = ticks - EPOCH_TICKS;
    (since.div_euclid(10_000_000), since.rem_euclid(10_000_000) * 100)
}

fn filetime_ticks(time: FILETIME) -> i64 {
    ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) as i64
}

/// What a handle says of its file: volume and index, names, length, kind
/// and times (the last change from its basic information, where it has
/// one; else its last write).
pub fn info_of_file(file: &File) -> io::Result<FileInfo> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: a live handle and a structure of the size the call fills.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let written = filetime_ticks(info.ftLastWriteTime);
    let mut basic = FILE_BASIC_INFO::default();
    // SAFETY: a live handle and a FILE_BASIC_INFO of the size said.
    let changed = if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileBasicInfo, (&mut basic as *mut FILE_BASIC_INFO).cast::<c_void>(), std::mem::size_of::<FILE_BASIC_INFO>() as u32) } != 0 {
        basic.ChangeTime
    } else {
        written
    };
    Ok(FileInfo {
        dev: u64::from(info.dwVolumeSerialNumber),
        ino: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        nlink: u64::from(info.nNumberOfLinks),
        len: (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow),
        is_file: info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == 0,
        mtime: unix_time(written),
        ctime: unix_time(changed),
    })
}

/// [`info_of_file`] of what `path` names: the link itself when `follow` is
/// false (a symbolic link or junction is then a reparse point, never a
/// file), opened for its attributes alone, shared with everyone.
pub fn info_of_path(path: &Path, follow: bool) -> io::Result<FileInfo> {
    let flags = FILE_FLAG_BACKUP_SEMANTICS | if follow { 0 } else { FILE_FLAG_OPEN_REPARSE_POINT };
    let file = fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).custom_flags(flags).open(path)?;
    info_of_file(&file)
}

/// Opens `path` without following a link at it (`FILE_FLAG_OPEN_REPARSE_POINT`):
/// what is opened is the name itself, refused afterwards by its handle when
/// it is not a file of its own.
pub fn open_no_follow(path: &Path, write: bool) -> io::Result<File> {
    fs::OpenOptions::new().read(true).write(write).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)
}

/// Whether this process may make and remove entries in the folder `dir`:
/// a file of its own made there and removed again. Windows' access lists
/// say what the read-only bit does not.
pub fn may_write(dir: &Path) -> bool {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let probe = dir.join(format!(".pill-watchdog-probe-{}-{nanos}", std::process::id()));
    match fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(file) => {
            drop(file);
            fs::remove_file(&probe).is_ok()
        }
        Err(_) => false,
    }
}

/// The bytes free to this user on the volume that holds the folder `dir`.
pub fn free_bytes(dir: &Path) -> Option<u64> {
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: a NUL-ended path that outlives the call and a number to fill;
    // the two left out may be null.
    let read = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (read != 0).then_some(free)
}

/// A symbolic link at `to` to `target`, a folder's or a file's as the link
/// `from` (the one copied) is itself: never by following it. Taking one
/// needs Developer Mode or the privilege: without, it fails, and nothing is
/// put in its place.
pub fn symlink_like(from: &Path, target: &Path, to: &Path) -> io::Result<()> {
    if is_dir_link(from) {
        std::os::windows::fs::symlink_dir(target, to)
    } else {
        std::os::windows::fs::symlink_file(target, to)
    }
}

/// Whether `path` is itself a folder's link (a directory symbolic link or a
/// junction): one removed with `remove_dir`, never `remove_file`, and never
/// followed.
pub fn is_dir_link(path: &Path) -> bool {
    use std::os::windows::fs::FileTypeExt;
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// The FFI read for real: this test binary's own command line names it.
    #[test]
    fn the_command_line_of_this_process_names_its_program() {
        let process = Process::open(std::process::id(), PROCESS_QUERY_LIMITED_INFORMATION).expect("open self");
        let command = process.command_line().expect("command line");
        let exe = std::env::current_exe().unwrap();
        let stem = exe.file_stem().unwrap().to_string_lossy().to_ascii_lowercase();
        assert!(command.to_ascii_lowercase().contains(&stem), "{command:?} names {stem:?}");
        assert!(process.running());
        assert!(!process.is_gateway(&exe.to_string_lossy()), "a test binary is no gateway");
    }

    /// A buffer laid out as the kernel lays it: the string, then its text.
    fn laid_out(text: &str) -> (Vec<u64>, u32) {
        laid_out_at(text, 0)
    }

    /// The same, with `gap` bytes (even) left between the two.
    fn laid_out_at(text: &str, gap: usize) -> (Vec<u64>, u32) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let head = std::mem::size_of::<UnicodeString>() + gap;
        let mut buffer = vec![0u64; 16];
        assert!(gap.is_multiple_of(2) && head + wide.len() * 2 <= std::mem::size_of_val(&buffer[..]));
        let base = buffer.as_mut_ptr().cast::<u8>();
        // SAFETY: all writes land inside the 128-byte buffer.
        unsafe {
            let at = base.add(head).cast::<u16>();
            std::ptr::copy_nonoverlapping(wide.as_ptr(), at, wide.len());
            base.cast::<UnicodeString>().write(UnicodeString { length: (wide.len() * 2) as u16, maximum_length: (wide.len() * 2) as u16, buffer: at });
        }
        (buffer, (head + wide.len() * 2) as u32)
    }

    fn set(buffer: &mut [u64], length: u16, at: *const u16) {
        // SAFETY: the buffer is 8-aligned and longer than a UnicodeString.
        unsafe { buffer.as_mut_ptr().cast::<UnicodeString>().write(UnicodeString { length, maximum_length: length, buffer: at }) };
    }

    #[test]
    fn a_command_line_is_read_only_from_within_what_was_filled() {
        let (buffer, returned) = laid_out("pill-gateway.exe a");
        assert_eq!(text_at_start(&buffer, returned).as_deref(), Some("pill-gateway.exe a"));
        // Fewer bytes filled than the text says: refused.
        assert_eq!(text_at_start(&buffer, returned - 2), None);
        assert_eq!(text_at_start(&buffer, 4), None);
        // Text further in is read from where it is said to start, and held
        // to what was filled from there.
        let (further, filled) = laid_out_at("pill-gateway.exe a", 8);
        assert_eq!(filled, returned + 8);
        assert_eq!(text_at_start(&further, filled).as_deref(), Some("pill-gateway.exe a"));
        assert_eq!(text_at_start(&further, filled - 2), None);

        let head = std::mem::size_of::<UnicodeString>();
        let base = buffer.as_ptr().cast::<u8>();
        // Text said to start inside the string itself, before the buffer,
        // past it, or at an odd address: refused.
        for at in [base, base.wrapping_sub(16), base.wrapping_add(4096), base.wrapping_add(head + 1)] {
            let mut bad = buffer.clone();
            let offset = at as isize - base as isize;
            let to = bad.as_ptr().cast::<u8>().wrapping_offset(offset).cast();
            set(&mut bad, 4, to);
            assert_eq!(text_at_start(&bad, returned), None, "text at {offset}");
        }
        // A null pointer: refused. Too long a length: refused.
        let mut bad = buffer.clone();
        set(&mut bad, 4, std::ptr::null());
        assert_eq!(text_at_start(&bad, returned), None);
        let mut bad = buffer.clone();
        let at = bad.as_ptr().cast::<u8>().wrapping_add(head).cast();
        set(&mut bad, u16::MAX, at);
        assert_eq!(text_at_start(&bad, returned), None);
    }

    #[test]
    fn a_process_that_has_ended_is_gone_at_once() {
        let mut child = std::process::Command::new("cmd").args(["/c", "exit 0"]).spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        drop(child);
        let (tx, rx) = mpsc::channel();
        watch(pid, move || tx.send(()).unwrap());
        rx.recv_timeout(Duration::from_secs(10)).expect("an ended process is gone");
    }

    #[test]
    fn a_running_process_is_gone_once_it_ends() {
        let mut child = std::process::Command::new("cmd").args(["/c", "ping -n 3 127.0.0.1 >NUL"]).spawn().unwrap();
        let (tx, rx) = mpsc::channel();
        watch(child.id(), move || tx.send(()).unwrap());
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "not gone while it runs");
        child.wait().unwrap();
        rx.recv_timeout(Duration::from_secs(10)).expect("gone once it ended");
    }

    #[test]
    fn no_such_process_is_gone_and_one_that_runs_is_not() {
        // The System process: opened or refused, but there.
        assert!(!matches!(open_to_watch(4), Ok(None)), "the System process is never taken for gone");
        // Far above any index of the table process ids are given from (a
        // multiple of 4 all the same; the low 2 bits are ignored on lookup):
        // never given.
        assert!(matches!(open_to_watch(0x7FFF_FFFC), Ok(None)));
    }
}
