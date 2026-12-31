//! The shell's Windows side: owner-only files written whole, links refused
//! on open, and the watchdog's lifecycle (Ctrl+Break, its process checked by
//! its program's name before it is ever killed). Owner-only access lists and
//! atomic replace are `pill-platform`'s (no access-list code here).

use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, RawHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use pill_platform::storage::{OsStorage, PrivateStorage};
use windows_sys::Win32::Foundation::{CloseHandle, DuplicateHandle, GetLastError, DUPLICATE_SAME_ACCESS, ERROR_INVALID_FUNCTION, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_NAME_NORMALIZED,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows_sys::Win32::System::Console::{
    AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, GetConsoleProcessList, GetStdHandle, SetConsoleCtrlHandler, SetStdHandle, CTRL_BREAK_EVENT, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE,
    STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::console_peers;

/// `CREATE_NO_WINDOW`: a console program started with no window of its own
/// (a hidden console it and its children share).
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// `CREATE_NEW_PROCESS_GROUP`: the watchdog in a group of its own, so
/// Ctrl+Break reaches it alone ([`ctrl_break`]).
pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
/// `STILL_ACTIVE`: the exit code of a process that runs.
const STILL_ACTIVE: u32 = 259;
/// The watchdog's program: the only one ever killed here.
pub const WATCHDOG_PROGRAM: &str = "pill-watchdog.exe";

/// Writes `bytes` to `path` whole or not at all, owner-only: a new private
/// file beside it (`pill-platform`'s owner-only access list, set as it is
/// made), then put in place in one step (`FlushFileBuffers`, `ReplaceFileW`,
/// a private file never taking a looser list). A link at `path` is replaced
/// itself, never written through.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let tmp = path.with_file_name(format!(".{name}.{}.{nanos}.tmp", std::process::id()));
    // Only a temporary file this call made is ever removed: one that was
    // there already (another writer's) is left as it is.
    let mut made = false;
    let written = (|| {
        let mut file = OsStorage.create_file_private(&tmp)?;
        made = true;
        file.write_all(bytes)?;
        drop(file);
        OsStorage.replace_atomic(&tmp, path)
    })();
    if written.is_err() && made {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// `options` opening the name itself: a symbolic link or junction is
/// opened as the link (and refused by [`is_link_or_dir`]), never followed.
pub fn no_follow(options: &mut OpenOptions) -> &mut OpenOptions {
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
}

/// What a folder is, whatever it is called: its volume's serial number and
/// its index there. A link or junction is followed, and nothing in the folder
/// is read (it is opened for its attributes alone).
pub fn folder_id(dir: &Path) -> io::Result<(u64, u64)> {
    let held = OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir)?;
    // SAFETY: plain data, zeroed, filled by the call through a handle held open over it.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(held.as_raw_handle() as HANDLE, &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((u64::from(info.dwVolumeSerialNumber), (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)))
}

/// Whether this user may add files and folders to the folder `dir`: asked of
/// Windows by opening it for that, and nothing written. Taking a file away is
/// that file's own right (`DELETE`), which "Modify" on the folder gives for
/// what is in it; `FILE_DELETE_CHILD` on the folder is "Full control" alone,
/// and not asked for.
pub fn may_change(dir: &Path) -> bool {
    const FILE_ADD_FILE: u32 = 0x2;
    const FILE_ADD_SUBDIRECTORY: u32 = 0x4;
    OpenOptions::new().access_mode(FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir).is_ok_and(|held| held.metadata().is_ok_and(|meta| meta.is_dir()))
}

/// Where an open file is, with no link left in the path: its volume's name
/// for it, as other programs take one (`C:\...`, `\\server\...`).
pub fn path_of(file: &File) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: a handle held open for the call, and a buffer as long as is said.
    let length = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle() as HANDLE, buffer.as_mut_ptr(), buffer.len() as u32, FILE_NAME_NORMALIZED) } as usize;
    if length == 0 {
        return Err(io::Error::last_os_error());
    }
    let path = buffer.get(..length).ok_or(io::ErrorKind::InvalidData)?;
    Ok(plain_path(&PathBuf::from(OsString::from_wide(path))))
}

/// `path` without the `\\?\` that turns Windows' reading of names off, where it
/// says the same without: NSIS, and much else, takes none that has it.
pub fn plain_path(path: &Path) -> PathBuf {
    let Some(Component::Prefix(prefix)) = path.components().next() else { return path.to_path_buf() };
    let start = match prefix.kind() {
        Prefix::VerbatimDisk(drive) => OsString::from(format!("{}:", char::from(drive))),
        Prefix::VerbatimUNC(server, share) => [OsStr::new(r"\\"), server, OsStr::new(r"\"), share].into_iter().collect(),
        _ => return path.to_path_buf(),
    };
    let mut plain = start;
    plain.push(path.components().skip(1).collect::<PathBuf>());
    plain.into()
}

/// Gives the process `to` (a handle to it with the right to be given one) a
/// handle of its own to what this process's `handle` is open on; its value
/// there.
pub fn duplicate_into(handle: RawHandle, to: RawHandle) -> io::Result<u64> {
    let mut given: HANDLE = std::ptr::null_mut();
    // SAFETY: two live handles, this process's own pseudo-handle, and a place for the new one, which is `to`'s to close.
    let done = unsafe { DuplicateHandle(GetCurrentProcess(), handle as HANDLE, to as HANDLE, &mut given, 0, 0, DUPLICATE_SAME_ACCESS) };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(given as usize as u64)
}

/// Opens `file` in its default app: the shell's own `open` verb on that one
/// file, no arguments, no folder and no program between. Says whether the
/// shell took it. For a thread that may wait (never the main one): COM is
/// set up on it for the shell's handlers and let go after.
pub fn shell_open(file: &str) -> bool {
    let wide = |text: &str| text.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    if file.contains('\0') {
        return false;
    }
    let (verb, file) = (wide("open"), wide(file));
    // SAFETY: two NUL-terminated strings alive for the call, null where the
    // call takes none; COM is let go only when this call set it up.
    unsafe {
        let com = CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        let said = ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
        if com >= 0 {
            CoUninitialize();
        }
        // Over 32 is taken; anything else is the shell's error.
        said as isize > 32
    }
}

/// Whether an open file is a link (a reparse point) or a folder, by its
/// handle's attributes.
pub fn is_link_or_dir(file: &File) -> bool {
    file.metadata().map_or(true, |meta| meta.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0)
}

/// Whether a name's own attributes (not followed) make it a reparse point:
/// a link, a junction, or anything else Windows redirects.
pub fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// The shell's handler while it sends Ctrl+Break: that event alone is
/// taken as dealt with (the shell's own copy of it, when the group it is
/// sent to reaches the console's every process); any other (Ctrl+C, a
/// console closing, logoff, shutdown) goes on to the next handler, as if
/// none were set. Each one taken is counted ([`await_own_copy`]).
unsafe extern "system" fn ignore_ctrl(event: u32) -> i32 {
    if event != CTRL_BREAK_EVENT {
        return 0;
    }
    OWN_COPIES.fetch_add(1, Ordering::SeqCst);
    1
}

/// How many Ctrl+Breaks [`ignore_ctrl`] has taken in this process. Not which
/// send each came from: Windows tells a handler the event and nothing more,
/// so there is nothing to tag one by ([`await_own_copy`] says what that
/// leaves open).
static OWN_COPIES: AtomicU32 = AtomicU32::new(0);

/// How long a send that may reach the shell too waits for the shell's own
/// copy before it leaves the console.
const OWN_COPY_FOR: Duration = Duration::from_millis(200);

/// Waits until this process has taken a Ctrl+Break since `before` was read
/// from [`OWN_COPIES`], or [`OWN_COPY_FOR`] is over (none is coming: the
/// shell is not in the group). Called on the joined console: leaving it
/// empties the list of handlers, and a copy that comes between that and the
/// handler's return ([`Joined`]) would end the shell. No order of the two
/// calls closes that gap, so the copy is taken first: a precaution, as no
/// test has caught a copy landing there.
///
/// Any copy ends the wait, whichever send it is of: one that comes later
/// than [`OWN_COPY_FOR`] can end the next send's wait early, and that
/// send's own copy is then not waited for. That takes [`ctrl_break_if`]
/// sent back to back, which the shell never does: it sends one to a
/// watchdog an earlier shell left running, then waits for its drain
/// (`hub.rs`). A caller that sent several in a row would need a pause
/// between them, longer than a copy can be late.
fn await_own_copy(before: u32) {
    let start = Instant::now();
    while OWN_COPIES.load(Ordering::SeqCst) == before && start.elapsed() < OWN_COPY_FOR {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The pauses between tries to join a console, 190 ms in all.
const JOIN_PAUSES: [Duration; 7] = [
    Duration::from_millis(2),
    Duration::from_millis(4),
    Duration::from_millis(8),
    Duration::from_millis(16),
    Duration::from_millis(32),
    Duration::from_millis(64),
    Duration::from_millis(64),
];

/// Joins a console by `join` (its Windows error when refused), trying again
/// after each of [`JOIN_PAUSES`] while the answer is
/// `ERROR_INVALID_FUNCTION`: what `AttachConsole` was seen to say (Windows
/// 11 26H2) when a send that reached this process too was followed at once
/// by another, as [`ctrl_break_if`] can. Never seen where the event does not
/// reach the shell ([`ctrl_break`], a normal quit). Any other error stands
/// at once: `ERROR_ACCESS_DENIED` (this process has a console of its own),
/// `ERROR_INVALID_PARAMETER` (no such process), `ERROR_INVALID_HANDLE` (it
/// has no console).
fn join_console(mut join: impl FnMut() -> Result<(), u32>, mut pause: impl FnMut(Duration)) -> bool {
    let mut pauses = JOIN_PAUSES.into_iter();
    loop {
        match join() {
            Ok(()) => return true,
            Err(ERROR_INVALID_FUNCTION) => match pauses.next() {
                Some(wait) => pause(wait),
                None => return false,
            },
            Err(_) => return false,
        }
    }
}

/// Adds [`ignore_ctrl`] to this process's console control handlers, and
/// says whether it was added. `AttachConsole`, `AllocConsole` and
/// `FreeConsole` each reset that list to its initial state (none of the
/// process's own), so one registration never lasts: it is added after the
/// shell joins a console ([`send_ctrl_break`]; the join emptied the list,
/// so it is on it once) and again after it leaves ([`Joined`]).
/// `GenerateConsoleCtrlEvent` returns before the event is delivered (on a
/// thread Windows starts in each process it goes to), so the shell's own
/// copy may come once it has left, when the default handler would end it
/// (one that is due is waited for before that: [`await_own_copy`]).
/// Never removed.
fn ignore_ctrl_break() -> bool {
    // SAFETY: adds a handler that only reads the event it is given.
    unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl), 1) != 0 }
}

/// The standard handles, in the order they are put back.
const STD_HANDLES: [STD_HANDLE; 3] = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];

/// While the shell is joined to another process's console: on drop, leaves
/// it (`FreeConsole`, which empties the list of console control handlers),
/// adds the handler that ignores Ctrl+Break again at once (a copy of the
/// send still on its way is ignored, [`ignore_ctrl_break`]), and puts this
/// process's own standard handles back (`AttachConsole` points them at
/// that console's), in that order, however the send went.
struct Joined {
    saved: [HANDLE; 3],
}

impl Drop for Joined {
    fn drop(&mut self) {
        // SAFETY: console calls on this process; the handles put back are
        // the ones it had before it joined.
        unsafe {
            FreeConsole();
            ignore_ctrl_break();
            for (which, handle) in STD_HANDLES.iter().zip(self.saved) {
                SetStdHandle(*which, handle);
            }
        }
    }
}

/// Asks the process group led by `pid` (the watchdog this shell started in
/// `boot()`, with `CREATE_NEW_PROCESS_GROUP`) to stop: Ctrl+Break on the
/// console it runs in, which it takes as Unix's SIGTERM. The shell joins
/// that console for the moment it takes (its own Ctrl+Break ignored, its
/// standard handles put back after). One it cannot join (a shell that has a
/// console of its own, or a process that has none) is not sent anything:
/// false, and the caller goes straight to its kill. Says whether it was
/// sent.
///
/// The console's other processes are not checked: a child started in a
/// group of its own leads that group, so the send reaches it and what it
/// started alone, never every process on the console. An MCP server left
/// behind or a short-lived `git.exe` on that hidden console never turns a
/// drain into a kill. A watchdog this shell did not start goes through
/// [`ctrl_break_if`].
pub fn ctrl_break(pid: u32) -> bool {
    send_ctrl_break(pid, false)
}

/// How long [`send_ctrl_break`] waits before it reads the console again
/// once, when what it read first was not Pill's alone.
const RECHECK_AFTER: Duration = Duration::from_millis(50);

/// Ctrl+Break to the group `pid` leads, on its console, which the shell
/// joins for the send (one send at a time). With `verify_console_peers`,
/// only when the console holds Pill's own alone ([`only_pill_shares`]): a
/// `pid` that leads no group of its own makes the send reach every process
/// on the console. That is read again once, a moment later, before it is
/// refused: a short-lived child that exits between the two reads it takes
/// (the console's list, then the system's) is not counted, while a
/// terminal the watchdog was started from is still there and still
/// refused. Such a send may reach the shell itself (in the group too, or
/// `pid` leading none), so its own copy is waited for before it leaves; the
/// watchdog `boot()` started leads a group the shell is never in. Says
/// whether it was sent.
fn send_ctrl_break(pid: u32, verify_console_peers: bool) -> bool {
    static CONSOLE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one_at_a_time = CONSOLE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: console calls on this process; `Joined` leaves the console
    // and puts the standard handles back.
    unsafe {
        let saved = STD_HANDLES.map(|which| GetStdHandle(which));
        let join = || if AttachConsole(pid) != 0 { Ok(()) } else { Err(GetLastError()) };
        if !join_console(join, std::thread::sleep) {
            return false;
        }
        let _joined = Joined { saved };
        // Joining emptied the list of handlers: with none, the shell's own
        // copy of the send would end it. Not sent unless it is there.
        if !ignore_ctrl_break() {
            return false;
        }
        if verify_console_peers && !only_pill_shares(pid) {
            std::thread::sleep(RECHECK_AFTER);
            if !only_pill_shares(pid) {
                return false;
            }
        }
        let before = OWN_COPIES.load(Ordering::SeqCst);
        let sent = GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) != 0;
        if sent && verify_console_peers {
            await_own_copy(before);
        }
        sent
    }
}

/// Whether the console the shell has just joined (that of `pid`) holds only
/// Pill: `pill-*` programs and processes `pid` started
/// ([`console_peers::only_ours`]). Ctrl+Break to a `pid` that leads no
/// process group of its own (a watchdog started by hand from a terminal)
/// goes to every process on its console, and Windows has no call that reads
/// a process's group. Whatever cannot be read counts as not Pill's.
fn only_pill_shares(pid: u32) -> bool {
    let Some(on_console) = console_processes() else { return false };
    let Some(processes) = all_processes() else { return false };
    console_peers::only_ours(&on_console, std::process::id(), pid, &processes, created)
}

/// The processes attached to this process's console (it among them).
fn console_processes() -> Option<Vec<u32>> {
    let mut pids = vec![0u32; 64];
    loop {
        // SAFETY: the buffer holds as many ids as the count given.
        let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) } as usize;
        if count == 0 {
            return None;
        }
        if count <= pids.len() {
            pids.truncate(count);
            return Some(pids);
        }
        // More than fit: asked again with room for the count it gave.
        pids.resize(count + 16, 0);
    }
}

/// Every process on the system, by id: its recorded parent and program.
fn all_processes() -> Option<std::collections::HashMap<u32, console_peers::Process>> {
    // SAFETY: a snapshot handle, closed by `Process` on drop; each entry is
    // a zeroed `PROCESSENTRY32W` with its size set, as the calls require.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return None;
        }
        let snapshot = Process(snapshot);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut processes = std::collections::HashMap::new();
        let mut more = Process32FirstW(snapshot.0, &mut entry) != 0;
        while more {
            let len = entry.szExeFile.iter().position(|&unit| unit == 0).unwrap_or(entry.szExeFile.len());
            let program = String::from_utf16_lossy(&entry.szExeFile[..len]);
            processes.insert(entry.th32ProcessID, console_peers::Process { parent: entry.th32ParentProcessID, program });
            more = Process32NextW(snapshot.0, &mut entry) != 0;
        }
        Some(processes)
    }
}

/// When process `pid` was created (100 ns since 1601), if it can be read.
fn created(pid: u32) -> Option<u64> {
    let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).filter(|_| pid > 0)?;
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: a live handle opened with query rights, and four times to fill.
    if unsafe { GetProcessTimes(process.0, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return None;
    }
    Some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

/// Ctrl+Break to a watchdog this shell did not start (the one
/// `watchdog.json` names): only while `pid` runs `program`, read first on a
/// handle held across the send, so the id cannot be given to another
/// process meanwhile (a recycled id never reaches an unrelated program's
/// console); and only while its console holds Pill's own alone
/// ([`send_ctrl_break`]), as one started by hand from a terminal leads no
/// group of its own and the send would reach that terminal too.
pub fn ctrl_break_if(pid: u32, program: &str) -> bool {
    let Some(process) = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).filter(|_| pid > 0) else { return false };
    if !(process.running() && process.program_name().is_some_and(|name| is_program(&name, program))) {
        return false;
    }
    let sent = send_ctrl_break(pid, true);
    drop(process);
    sent
}

/// A process handle, closed when dropped.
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
        // long as `len` says, and filled up to the length given back.
        if unsafe { QueryFullProcessImageNameW(self.0, 0, buffer.as_mut_ptr(), &mut len) } == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buffer[..len as usize]);
        Path::new(&path).file_name().map(|name| name.to_string_lossy().into_owned())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: a handle this owns, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Whether process `pid` runs.
pub fn alive(pid: u32) -> bool {
    pid > 0 && Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).is_some_and(|process| process.running())
}

/// Whether a program's file name is `program` (Windows' names: any case).
pub fn is_program(name: &str, program: &str) -> bool {
    name.eq_ignore_ascii_case(program)
}

/// Kills `pid` only if it still runs `program`, read on the very handle that
/// kills it: a process the id was given to since is left alone. Says
/// whether it was killed.
pub fn terminate_if(pid: u32, program: &str) -> bool {
    let Some(process) = Process::open(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION).filter(|_| pid > 0) else { return false };
    if !(process.running() && process.program_name().is_some_and(|name| is_program(&name, program))) {
        return false;
    }
    // SAFETY: a live handle opened with terminate rights, to that program.
    unsafe { TerminateProcess(process.0, 1) != 0 }
}

/// Makes `link` a directory junction to `target` (`mklink /J`, which needs
/// no administrator), for the tests that check a junction is refused.
#[cfg(test)]
pub fn make_junction(link: &Path, target: &Path) {
    use std::os::windows::process::CommandExt;
    let status = std::process::Command::new("cmd.exe")
        .raw_arg(format!("/c mklink /J \"{}\" \"{}\"", link.display(), target.display()))
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "mklink /J {} {}", link.display(), target.display());
}

/// Whether this run must be on a real Windows (`windows-smoke.yml` says so):
/// what a stand-in (Wine) or a person's own machine may lack is then a
/// failure, never a skip.
#[cfg(test)]
pub fn needs_real_windows() -> bool {
    std::env::var_os("PILL_REQUIRE_REAL_WINDOWS").is_some_and(|said| said == "1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER};
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME};

    /// What a process stopped by Ctrl+Break (its default handler) exits with.
    const STATUS_CONTROL_C_EXIT: u32 = 0xC000_013A;
    /// `DETACHED_PROCESS`: started with no console at all, as the shell's
    /// release build runs.
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    /// Where a child says it is ready ([`Ready`]).
    const READY_ENV: &str = "PILL_TEST_READY";
    /// The helper below, by its full test name.
    const HELPER: &str = "win_os::tests::child_helper";
    /// `child_helper`'s answers as the shell: sent, or not sent.
    const SENT: i32 = 10;
    const NOT_SENT: i32 = 11;
    /// Sends in a row, each joining the console right after the one before
    /// left it. With no second try, one was refused in most runs where the
    /// event reached the sending shell too, and in none where it did not.
    const IN_A_ROW: usize = 8;

    /// The processes on this test's own console. A run from a terminal has
    /// one, and so does a step on GitHub's runner; one with none (a service)
    /// gives no list, and what is checked on it is skipped.
    fn this_console() -> Option<Vec<u32>> {
        let on_console = console_processes();
        if on_console.is_none() {
            assert!(!needs_real_windows(), "this test has no console");
            eprintln!("skipped: this test has no console");
        }
        on_console
    }

    #[test]
    fn a_console_that_refuses_for_a_moment_is_tried_again() {
        // Refused twice, then joined.
        let (mut tries, mut waited) = (0, Vec::new());
        let joined = join_console(
            || {
                tries += 1;
                if tries > 2 { Ok(()) } else { Err(ERROR_INVALID_FUNCTION) }
            },
            |wait| waited.push(wait),
        );
        assert!(joined);
        assert_eq!((tries, waited.as_slice()), (3, &JOIN_PAUSES[..2]));
        // Refused for good: given up, within a fifth of a second.
        let (mut tries, mut waited) = (0, Duration::ZERO);
        assert!(!join_console(|| { tries += 1; Err(ERROR_INVALID_FUNCTION) }, |wait| waited += wait));
        assert_eq!(tries, JOIN_PAUSES.len() + 1);
        assert!(waited <= Duration::from_millis(200));
        // A console of its own, no such process, no console there: at once.
        for error in [ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_INVALID_HANDLE] {
            let mut tries = 0;
            assert!(!join_console(|| { tries += 1; Err(error) }, |_| panic!("no second try after error {error}")));
            assert_eq!(tries, 1);
        }
    }

    #[test]
    fn only_the_watchdogs_program_is_ever_killed() {
        assert!(is_program("pill-watchdog.exe", WATCHDOG_PROGRAM));
        assert!(is_program("PILL-WATCHDOG.EXE", WATCHDOG_PROGRAM));
        assert!(!is_program("pill-hub.exe", WATCHDOG_PROGRAM));
        assert!(!is_program("notepad.exe", WATCHDOG_PROGRAM));
        // This test's own process runs, and is not the watchdog: never killed.
        assert!(alive(std::process::id()));
        assert!(!terminate_if(std::process::id(), WATCHDOG_PROGRAM));
        assert!(!alive(0));
        // Nor sent Ctrl+Break: its console is never joined or touched.
        assert!(!ctrl_break_if(std::process::id(), WATCHDOG_PROGRAM));
        assert!(!ctrl_break_if(0, WATCHDOG_PROGRAM));
    }

    #[test]
    fn the_process_list_and_snapshot_are_read() {
        let me = std::process::id();
        let processes = all_processes().unwrap();
        let mine = processes.get(&me).unwrap();
        assert!(mine.program.to_ascii_lowercase().ends_with(".exe"));
        // This process's own creation time, and none for pid 0.
        assert!(created(me).is_some());
        assert!(created(0).is_none());
        if let Some(on_console) = this_console() {
            assert!(on_console.contains(&me));
        }
    }

    #[test]
    fn a_child_on_this_console_is_ours_and_this_terminal_is_not() {
        let me = std::process::id();
        let Some(on_console) = this_console() else { return };
        let processes = all_processes().unwrap();
        // A child this test starts, sharing its console: started by it.
        let mut child = std::process::Command::new("cmd.exe").args(["/c", "ping", "-n", "3", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let with_child = all_processes().unwrap();
        // It joins the console as it starts up, a moment after it is made.
        let start = Instant::now();
        while !console_processes().unwrap().contains(&child.id()) {
            assert!(start.elapsed() < Duration::from_secs(10), "the child joins this console");
            assert!(child.try_wait().unwrap().is_none(), "the child ended before it joined this console");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(console_peers::only_ours(&[me, child.id()], 0, me, &with_child, created));
        let _ = child.kill();
        let _ = child.wait();
        // The terminal (or harness) this test runs under, when it shares the
        // console, is its parent, not its child: never counted as ours.
        let parent = processes.get(&me).unwrap().parent;
        if on_console.contains(&parent) && !console_peers::is_ours(&processes.get(&parent).unwrap().program) {
            assert!(!console_peers::only_ours(&on_console, 0, me, &processes, created));
        }
    }

    /// Not a test: what the tests below start as a child, by its
    /// `PILL_TEST_ROLE`. `watchdog`: waits a minute (Ctrl+Break stops it,
    /// with no handler of its own). `launcher`: on its own console,
    /// ignoring Ctrl+Break, starts `PILL_TEST_WATCHDOG` as a `watchdog` on
    /// that console and in its own process group (no group of the
    /// watchdog's own), and exits with the code the watchdog exits with.
    /// `sturdy` (started leading a process group of its own, as a copy
    /// named `pill-watchdog.exe`): on its own console, ignoring Ctrl+Break,
    /// starts a `shell` in its group sending [`ctrl_break_if`] to itself
    /// [`IN_A_ROW`] times, and exits with the code the shell exits with.
    /// `deaf`: ignoring Ctrl+Break, waits a minute.
    /// `shell`: with no console of its own, sends Ctrl+Break to each of
    /// `PILL_TEST_PIDS` (comma-separated) in turn as `PILL_TEST_SEND` says
    /// (`owned`: [`ctrl_break`], for the child `boot()` started; `if`:
    /// [`ctrl_break_if`], for one `watchdog.json` names), checks its
    /// standard handles came back as they were after each, waits a moment
    /// for a copy of a send still on its way to itself, and exits `SENT`
    /// (every one sent) or `NOT_SENT`.
    ///
    /// `watchdog` and `deaf` make the file `PILL_TEST_READY` names, if any,
    /// once they are as described ([`Ready`]); a `launcher`'s is made by the
    /// watchdog it starts, after its own handler is there.
    #[test]
    #[ignore = "a child the Windows tests below start"]
    fn child_helper() {
        match std::env::var("PILL_TEST_ROLE").as_deref() {
            Ok("watchdog") => {
                say_ready();
                std::thread::sleep(Duration::from_secs(60));
            }
            Ok("launcher") => {
                // SAFETY: a handler that only reads the event, on this
                // process's own console.
                unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl), 1) };
                let status = Command::new(std::env::var_os("PILL_TEST_WATCHDOG").unwrap())
                    .args(["--ignored", "--exact", HELPER])
                    .env("PILL_TEST_ROLE", "watchdog")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .unwrap();
                std::process::exit(status.code().unwrap());
            }
            Ok("sturdy") => {
                // SAFETY: a handler that only reads the event, on this
                // process's own console.
                unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl), 1) };
                let me = std::process::id();
                std::process::exit(shell_sends_to_each(&[me; IN_A_ROW], Sender::If));
            }
            Ok("deaf") => {
                // SAFETY: as above.
                assert!(unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl), 1) } != 0);
                say_ready();
                std::thread::sleep(Duration::from_secs(60));
            }
            Ok("shell") => {
                let pids: Vec<u32> = std::env::var("PILL_TEST_PIDS").unwrap().split(',').map(|pid| pid.parse().unwrap()).collect();
                let mut sent = true;
                for pid in pids {
                    // SAFETY: reads of this process's standard handles.
                    let before = STD_HANDLES.map(|which| unsafe { GetStdHandle(which) });
                    sent &= match std::env::var("PILL_TEST_SEND").as_deref() {
                        Ok("owned") => ctrl_break(pid),
                        Ok("if") => ctrl_break_if(pid, WATCHDOG_PROGRAM),
                        other => panic!("PILL_TEST_SEND: {other:?}"),
                    };
                    // SAFETY: as above.
                    let after = STD_HANDLES.map(|which| unsafe { GetStdHandle(which) });
                    assert_eq!(before, after, "the standard handles are put back");
                }
                // A copy of a send delivered to this process after it left
                // that console, were it not ignored, ends it here.
                std::thread::sleep(Duration::from_millis(200));
                std::process::exit(if sent { SENT } else { NOT_SENT });
            }
            _ => {}
        }
    }

    /// The helper's side of [`Ready`].
    fn say_ready() {
        if let Some(path) = std::env::var_os(READY_ENV) {
            std::fs::write(path, b"").unwrap();
        }
    }

    /// A file a child makes once it is set up ([`child_helper`]), waited for
    /// rather than a fixed time slept.
    struct Ready(PathBuf);

    impl Ready {
        /// A name in `dir` no other child of this test run has.
        fn new(dir: &Path) -> Ready {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            Ready(dir.join(format!("ready-{}", NEXT.fetch_add(1, Ordering::SeqCst))))
        }

        /// Waits until `child` (or the one it starts) has made it.
        fn wait(&self, child: &mut Running) {
            let start = Instant::now();
            while !self.0.exists() {
                if let Some(status) = child.0.try_wait().unwrap() {
                    panic!("the child ended before it was ready: {status}");
                }
                assert!(start.elapsed() < Duration::from_secs(30), "the child is ready");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// A folder of a test's own in the temporary folder, removed however the
    /// test ends. Made before the children that run from it, so that it is
    /// dropped after them.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-desktop-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // Windows keeps a program's file for a moment after its process ends.
            for _ in 0..40 {
                match std::fs::remove_dir_all(&self.0) {
                    Err(err) if err.kind() != io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(50)),
                    _ => return,
                }
            }
            eprintln!("{} is left behind", self.0.display());
        }
    }

    /// A job object that ends every process in it when its handle is closed,
    /// this process ending included.
    struct Job(Process);

    impl Job {
        fn new() -> Job {
            // SAFETY: makes a job with no name, its handle not inherited and
            // closed by `Process`; the limits are a structure of integers,
            // all-zero a valid value, read by the call.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                assert!(!handle.is_null(), "CreateJobObjectW: {}", io::Error::last_os_error());
                let job = Job(Process(handle));
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(handle, JobObjectExtendedLimitInformation, (&raw const limits).cast(), std::mem::size_of_val(&limits) as u32);
                assert!(set != 0, "SetInformationJobObject: {}", io::Error::last_os_error());
                job
            }
        }

        /// How many processes in it have not ended.
        fn active(&self) -> Option<u32> {
            // SAFETY: a structure of integers, all-zero a valid value,
            // filled by the call.
            unsafe {
                let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
                let read = QueryInformationJobObject(self.0.0, JobObjectBasicAccountingInformation, (&raw mut info).cast(), std::mem::size_of_val(&info) as u32, std::ptr::null_mut());
                (read != 0).then_some(info.ActiveProcesses)
            }
        }
    }

    /// A child a test started, ended with everything it started however the
    /// test ends, whether or not the test ever saw those: all are in its
    /// job.
    struct Running(std::process::Child, Job);

    impl Running {
        /// Starts `command` with `flags`, in a job of its own from before it
        /// runs: nothing it starts is ever outside.
        fn start(command: &mut Command, flags: u32) -> Running {
            let job = Job::new();
            let child = Running(command.creation_flags(flags | CREATE_SUSPENDED).spawn().unwrap(), job);
            // SAFETY: two live handles this process owns.
            let assigned = unsafe { AssignProcessToJobObject(child.1.0.0, child.0.as_raw_handle()) };
            assert!(assigned != 0, "AssignProcessToJobObject: {}", io::Error::last_os_error());
            resume(child.0.id());
            child
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            // SAFETY: a live job handle this owns.
            unsafe { TerminateJobObject(self.1.0.0, 1) };
            // One that never got into its job.
            let _ = self.0.kill();
            let _ = self.0.wait();
            let start = Instant::now();
            while self.1.active().is_some_and(|active| active > 0) && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// Lets process `pid`, started suspended, run: its one thread.
    fn resume(pid: u32) {
        // SAFETY: a snapshot and a thread handle, each closed by `Process`;
        // each entry is a zeroed `THREADENTRY32` with its size set, as the
        // calls require.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            assert!(snapshot != INVALID_HANDLE_VALUE, "CreateToolhelp32Snapshot: {}", io::Error::last_os_error());
            let snapshot = Process(snapshot);
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            let mut more = Thread32First(snapshot.0, &mut entry) != 0;
            while more && entry.th32OwnerProcessID != pid {
                more = Thread32Next(snapshot.0, &mut entry) != 0;
            }
            assert!(more, "{pid} has a thread");
            let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
            assert!(!thread.is_null(), "OpenThread: {}", io::Error::last_os_error());
            let thread = Process(thread);
            assert_eq!(ResumeThread(thread.0), 1, "it was suspended once");
        }
    }

    /// A copy of this test program named `pill-watchdog.exe`, to stand in
    /// for the watchdog.
    fn fake_watchdog(dir: &Path) -> std::path::PathBuf {
        let fake = dir.join(WATCHDOG_PROGRAM);
        std::fs::copy(std::env::current_exe().unwrap(), &fake).unwrap();
        fake
    }

    /// And one named `pill-launcher.exe`, to start it.
    fn fake_launcher(dir: &Path) -> PathBuf {
        let fake = dir.join("pill-launcher.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &fake).unwrap();
        fake
    }

    /// `launcher` started on a hidden console of its own, starting
    /// `watchdog` there, which makes `ready`.
    fn launched(launcher: &Path, watchdog: &Path, ready: &Ready) -> Running {
        Running::start(
            Command::new(launcher)
                .args(["--ignored", "--exact", HELPER])
                .env("PILL_TEST_ROLE", "launcher")
                .env("PILL_TEST_WATCHDOG", watchdog)
                .env(READY_ENV, &ready.0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
            CREATE_NO_WINDOW,
        )
    }

    /// How the shell's side sends: [`ctrl_break`] to its own child, or
    /// [`ctrl_break_if`] to a watchdog it did not start.
    #[derive(Clone, Copy)]
    enum Sender {
        Owned,
        If,
    }

    /// Runs the shell's side in a child with no console (as a release build
    /// runs) and gives its answer.
    fn shell_sends_to(pid: u32, send: Sender) -> i32 {
        shell_sends_to_each(&[pid], send)
    }

    /// [`shell_sends_to`] each of `pids` in turn, from one shell process.
    fn shell_sends_to_each(pids: &[u32], send: Sender) -> i32 {
        let pids: Vec<String> = pids.iter().map(u32::to_string).collect();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", HELPER])
            .env("PILL_TEST_ROLE", "shell")
            .env("PILL_TEST_PIDS", pids.join(","))
            .env("PILL_TEST_SEND", match send {
                Sender::Owned => "owned",
                Sender::If => "if",
            })
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS)
            .status()
            .unwrap();
        status.code().unwrap()
    }

    /// The `pill-watchdog.exe` that process `parent` started, once it runs.
    fn watchdog_under(parent: u32) -> u32 {
        let start = Instant::now();
        loop {
            let found = all_processes()
                .unwrap()
                .into_iter()
                .find(|(_, process)| process.parent == parent && is_program(&process.program, WATCHDOG_PROGRAM))
                .map(|(pid, _)| pid);
            if let Some(pid) = found {
                return pid;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "the watchdog under {parent} starts");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn exited_within(child: &mut Running, limit: Duration) -> Option<std::process::ExitStatus> {
        let start = Instant::now();
        while start.elapsed() < limit {
            if let Some(status) = child.0.try_wait().unwrap() {
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    /// `program` started as boot() starts the watchdog: a hidden console
    /// and a process group of its own, waiting to be stopped. `dir` holds
    /// the file that says it is ready.
    fn started_as_boot_does(program: &Path, dir: &Path) -> Running {
        started_as_boot_does_in(program, "watchdog", dir)
    }

    /// [`started_as_boot_does`], as the helper's `role`.
    fn started_as_boot_does_in(program: &Path, role: &str, dir: &Path) -> Running {
        let ready = Ready::new(dir);
        let mut child = Running::start(
            Command::new(program)
                .args(["--ignored", "--exact", HELPER])
                .env("PILL_TEST_ROLE", role)
                .env(READY_ENV, &ready.0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
            CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
        );
        ready.wait(&mut child);
        child
    }

    #[test]
    fn what_a_child_started_ends_with_it_and_its_folder_goes() {
        let scratch = Scratch::new("guard");
        let dir = scratch.0.clone();
        let ready = Ready::new(&dir);
        let mut launcher = launched(&fake_launcher(&dir), &fake_watchdog(&dir), &ready);
        ready.wait(&mut launcher);
        // Held only to be asked after: its id may be another's by then.
        let watchdog = Process::open(watchdog_under(launcher.0.id()), PROCESS_QUERY_LIMITED_INFORMATION).expect("it runs");
        assert!(watchdog.running());
        drop(launcher);
        assert!(!watchdog.running(), "ended with the launcher that started it");
        drop(watchdog);
        drop(scratch);
        assert!(!dir.exists(), "nothing runs from it any more");
    }

    #[test]
    fn ctrl_break_stops_a_watchdog_in_a_group_of_its_own() {
        let scratch = Scratch::new("ctrl-break");
        let dir = &scratch.0;
        let fake = fake_watchdog(dir);
        // The shell's own child (stop_child): sent with no check of the
        // console's other processes; the handles put back (the helper
        // asserts it).
        let mut watchdog = started_as_boot_does(&fake, dir);
        assert_eq!(shell_sends_to(watchdog.0.id(), Sender::Owned), SENT);
        let status = exited_within(&mut watchdog, Duration::from_secs(10)).expect("Ctrl+Break stops it");
        assert_eq!(status.code().map(|code| code as u32), Some(STATUS_CONTROL_C_EXIT));
        // Once it has gone, nothing is sent to its id.
        assert_eq!(shell_sends_to(watchdog.0.id(), Sender::Owned), NOT_SENT);
    }

    #[test]
    fn ctrl_break_if_reaches_the_watchdogs_program_alone() {
        let scratch = Scratch::new("ctrl-break-if");
        let dir = &scratch.0;
        // Another program at that id (this test program, not named
        // pill-watchdog.exe): never sent anything, and still running.
        let mut other = started_as_boot_does(&std::env::current_exe().unwrap(), dir);
        assert_eq!(shell_sends_to(other.0.id(), Sender::If), NOT_SENT);
        assert!(exited_within(&mut other, Duration::from_millis(500)).is_none(), "the other program untouched");
        drop(other);
        // A watchdog started as boot() starts one: its console holds Pill's
        // alone, so it is sent, and stops.
        let mut watchdog = started_as_boot_does(&fake_watchdog(dir), dir);
        assert_eq!(shell_sends_to(watchdog.0.id(), Sender::If), SENT);
        let status = exited_within(&mut watchdog, Duration::from_secs(10)).expect("Ctrl+Break stops it");
        assert_eq!(status.code().map(|code| code as u32), Some(STATUS_CONTROL_C_EXIT));
        assert_eq!(shell_sends_to(watchdog.0.id(), Sender::If), NOT_SENT);
    }

    #[test]
    fn ctrl_break_never_reaches_a_terminal_a_watchdog_was_started_from() {
        let scratch = Scratch::new("ctrl-break-terminal");
        let dir = &scratch.0;
        let fake = fake_watchdog(dir);
        // By hand from a terminal: cmd shares its console, and it leads no
        // group of its own, so Ctrl+Break would reach cmd too.
        let ready = Ready::new(dir);
        let mut terminal = Running::start(
            Command::new("cmd.exe")
                .raw_arg(format!("/c \"\"{}\" --ignored --exact {HELPER}\"", fake.display()))
                .env("PILL_TEST_ROLE", "watchdog")
                .env(READY_ENV, &ready.0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
            CREATE_NO_WINDOW,
        );
        let pid = watchdog_under(terminal.0.id());
        ready.wait(&mut terminal);
        assert_eq!(shell_sends_to(pid, Sender::If), NOT_SENT);
        assert!(alive(pid), "not sent anything: still running");
        assert!(exited_within(&mut terminal, Duration::from_millis(500)).is_none(), "the terminal untouched");
        assert!(terminate_if(pid, WATCHDOG_PROGRAM));
        let _ = exited_within(&mut terminal, Duration::from_secs(10));
    }

    #[test]
    fn one_shell_sends_again_and_again_with_no_wait_between() {
        // The shell's own child (stop_child), leading a group the shell is
        // not in, and ignoring the event so that it is there for every one:
        // nothing slows the shell between leaving its console and joining
        // it again. A refusal there would be a kill with no drain; none has
        // been seen, with or without the second try (join_console).
        let scratch = Scratch::new("ctrl-break-deaf");
        let mut deaf = started_as_boot_does_in(&std::env::current_exe().unwrap(), "deaf", &scratch.0);
        let answer = shell_sends_to_each(&[deaf.0.id(); IN_A_ROW], Sender::Owned);
        let still_there = deaf.0.try_wait().unwrap().is_none();
        assert_eq!(answer, SENT, "every one is sent");
        assert!(still_there, "the child took every one and runs on");
    }

    #[test]
    fn one_shell_outlives_sends_that_reach_it_too() {
        let scratch = Scratch::new("ctrl-break-sturdy");
        let dir = &scratch.0;
        // A watchdog leading group W, which starts the shell with no
        // console and no group of its own: the shell is in W. Each
        // ctrl_break_if(W) passes the console check (W and the shell
        // alone) and goes to every process on that console in W, the
        // shell that joined it among them, on every send. With no handler
        // the first send would end the shell; with one set only once per
        // process (the table AttachConsole and FreeConsole reset), the
        // second; and with its own copy not waited for, any whose copy
        // comes as it leaves: STATUS_CONTROL_C_EXIT, not SENT.
        let mut sturdy = Running::start(
            Command::new(fake_watchdog(dir))
                .args(["--ignored", "--exact", HELPER])
                .env("PILL_TEST_ROLE", "sturdy")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
            CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
        );
        let status = exited_within(&mut sturdy, Duration::from_secs(30)).expect("the shell finishes its sends");
        assert_eq!(status.code(), Some(SENT), "the shell outlives every copy sent to it");
    }

    #[test]
    fn ctrl_break_if_stops_watchdogs_that_lead_no_group() {
        let scratch = Scratch::new("ctrl-break-twice");
        let dir = &scratch.0;
        let watchdog = fake_watchdog(dir);
        let launcher = fake_launcher(dir);
        // Two hidden consoles holding Pill's alone (pill-launcher.exe and
        // the pill-watchdog.exe it started), each watchdog leading no group
        // of its own: launcher, watchdog and shell are all in the test
        // runner's group. The send passes the console check, but no process
        // there leads the watchdog's id as a group: conhost matches none at
        // once and keeps the event pending, then sends it to every process
        // on the console at its next unlock, most likely the shell's own
        // leaving (its record already gone). So this checks that a watchdog
        // leading no group is still stopped, not delivery to the shell
        // (one_shell_outlives_sends_that_reach_it_too does that).
        let readies = [Ready::new(dir), Ready::new(dir)];
        let mut launchers: Vec<Running> = readies.iter().map(|ready| launched(&launcher, &watchdog, ready)).collect();
        let pids: Vec<u32> = launchers.iter().map(|launcher| watchdog_under(launcher.0.id())).collect();
        for (ready, launcher) in readies.iter().zip(&mut launchers) {
            ready.wait(launcher);
        }
        // One shell process, both sends, both sent.
        assert_eq!(shell_sends_to_each(&pids, Sender::If), SENT);
        // Each watchdog stopped by its Ctrl+Break: its launcher exits with
        // the watchdog's code.
        for launcher in &mut launchers {
            let status = exited_within(launcher, Duration::from_secs(10)).expect("the watchdog stops");
            assert_eq!(status.code().map(|code| code as u32), Some(STATUS_CONTROL_C_EXIT));
        }
    }

    #[test]
    fn a_junction_is_opened_as_itself_and_refused() {
        let scratch = Scratch::new("junction");
        let dir = &scratch.0;
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("file"), b"x").unwrap();
        let link = dir.join("link");
        make_junction(&link, &real);
        assert!(is_reparse_point(&std::fs::symlink_metadata(&link).unwrap()));
        assert!(!is_reparse_point(&std::fs::symlink_metadata(&real).unwrap()));
        // Opened as the link (never followed), as the callers open: a link
        // is refused, or the open itself fails; never read through.
        if let Ok(file) = no_follow(OpenOptions::new().read(true)).open(&link) {
            assert!(is_link_or_dir(&file));
        }
    }

    #[test]
    fn a_private_file_is_written_whole() {
        let scratch = Scratch::new("win-os");
        let dir = scratch.0.join("private");
        OsStorage.ensure_dir_private(&dir).unwrap();
        let path = dir.join("device-token");
        write_private_atomic(&path, b"first").unwrap();
        write_private_atomic(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        OsStorage.check_private(&path).unwrap();
        let file = no_follow(OpenOptions::new().read(true)).open(&path).unwrap();
        assert!(!is_link_or_dir(&file));
    }
}
