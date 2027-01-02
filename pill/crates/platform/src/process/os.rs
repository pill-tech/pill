//! What is done to a process no [`ProcessTree`](super::ProcessTree) holds:
//! one an earlier run of the node left behind, found by its mark. Asked or
//! made to end, looked for, its group and its start read.
//!
//! A pid read from the process table may be another's by the time it is
//! used; these act on what the caller found, and say nothing of whose it
//! is. Within a tree the node started, use the tree instead: it signals
//! only while its leader is unreaped, so never another's. Who holds only a
//! number, perhaps of one reaped since, notes its [`start_time`] while it is
//! sure of it, and asks [`now_anothers`] before it signals.
//!
//! - Unix: `kill`/`killpg` with `SIGTERM` or `SIGKILL`; process groups.
//! - Windows: `TerminateProcess` for either signal (a process that is not
//!   the node's console child has no gentler ask), no process groups.

use std::io;

/// What to tell a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Signal {
    /// Asked to end (`SIGTERM`). On Windows the same as [`Signal::Kill`].
    Terminate,
    /// Made to end (`SIGKILL`; `TerminateProcess`).
    Kill,
}

impl Signal {
    /// The Unix signal number.
    #[cfg(unix)]
    pub fn raw(self) -> libc::c_int {
        match self {
            Signal::Terminate => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
        }
    }
}

/// A pid fit to signal: never 0 (on Unix, the caller's own group) nor one
/// that does not fit the OS's type.
#[cfg(unix)]
fn unix_pid(pid: u32) -> io::Result<libc::pid_t> {
    match libc::pid_t::try_from(pid) {
        Ok(pid) if pid > 0 => Ok(pid),
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{pid} is not a process id to signal"))),
    }
}

/// Tells process `pid` `signal`. `Ok` when it was told, or is already gone
/// (on Unix `ESRCH`; on Windows a pid that names no process).
pub fn signal(pid: u32, signal: Signal) -> io::Result<()> {
    #[cfg(unix)]
    {
        let pid = unix_pid(pid)?;
        // SAFETY: a plain signal to a process id; touches no memory.
        if unsafe { libc::kill(pid, signal.raw()) } != 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::ESRCH) {
                return Err(err);
            }
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let _ = signal;
        windows::terminate(pid)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, signal);
        Err(io::Error::new(io::ErrorKind::Unsupported, "processes are signalled on Unix and Windows only"))
    }
}

/// Tells every process in group `group` `signal` (Unix `killpg`). `Ok` when
/// told or the group is gone. A group of 0 or 1 (the caller's own, init's)
/// is refused. Windows has no process groups: [`io::ErrorKind::Unsupported`].
pub fn signal_group(group: u32, signal: Signal) -> io::Result<()> {
    #[cfg(unix)]
    {
        let group = unix_pid(group)?;
        if group == 1 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "init's group is never signalled"));
        }
        // SAFETY: a plain signal to a process group; touches no memory.
        if unsafe { libc::killpg(group, signal.raw()) } != 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::ESRCH) {
                return Err(err);
            }
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (group, signal);
        Err(io::Error::new(io::ErrorKind::Unsupported, "Windows has no process groups"))
    }
}

/// Whether anything is in group `group` (zombies too, on Unix). Always
/// `false` on Windows.
pub fn group_exists(group: u32) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: signal 0 only asks whether the group has a member.
        unix_pid(group).is_ok_and(|group| group > 1 && unsafe { libc::killpg(group, 0) } == 0)
    }
    #[cfg(not(unix))]
    {
        let _ = group;
        false
    }
}

/// Whether process `pid` is there: running, or (on Unix) ended and not yet
/// reaped. On Unix one the caller may not signal is there too (`EPERM`).
/// On Windows, a process that has ended is not, though a handle holds it; one
/// that could not be looked at, for whatever reason, is taken to be there, so
/// nothing of a process still running is ever cleared away as left behind.
pub fn exists(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = unix_pid(pid) else { return false };
        // SAFETY: signal 0 only asks whether the process exists.
        unsafe { libc::kill(pid, 0) == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
    }
    #[cfg(windows)]
    {
        windows::running(pid)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

/// The group process `pid` is in (Unix `getpgid`); `None` when it is gone,
/// and always on Windows.
pub fn group_of(pid: u32) -> Option<u32> {
    #[cfg(unix)]
    {
        let pid = unix_pid(pid).ok()?;
        // SAFETY: a read-only syscall; a pid gone since gives -1.
        let group = unsafe { libc::getpgid(pid) };
        u32::try_from(group).ok().filter(|group| *group > 0)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        None
    }
}

/// This process's own group (Unix); `None` on Windows.
pub fn own_group() -> Option<u32> {
    #[cfg(unix)]
    {
        // SAFETY: getpgid(0) only reads this process's own group.
        u32::try_from(unsafe { libc::getpgid(0) }).ok().filter(|group| *group > 0)
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// When process `pid` started, as the system's process table says it: in
/// ticks since boot on Linux, in microseconds since 1970 on macOS. With its
/// number, what tells it from a later one given the same number. One that
/// has ended and is not yet reaped still says; `None` once it is reaped, for
/// one that cannot be read, and on every other system.
pub fn start_time(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let pid = unix_pid(pid).ok()?;
        start_in_stat(&std::fs::read(format!("/proc/{pid}/stat")).ok()?)
    }
    #[cfg(target_os = "macos")]
    {
        let pid = unix_pid(pid).ok()?;
        // SAFETY: a zeroed `proc_bsdinfo` is a valid value to fill, and the
        // call fills at most the size said. (Its `1`: one that has ended is
        // told of too.)
        let (info, whole) = unsafe {
            let mut info: libc::proc_bsdinfo = std::mem::zeroed();
            let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
            let len = libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 1, (&mut info as *mut libc::proc_bsdinfo).cast(), size);
            (info, len == size)
        };
        whole.then(|| info.pbi_start_tvsec.saturating_mul(1_000_000).saturating_add(info.pbi_start_tvusec))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// The start time in a `/proc/<pid>/stat`: field 22, counted from the third,
/// as the name before it, in brackets, may hold anything, a character cut in
/// two by its 15 bytes too.
#[cfg(target_os = "linux")]
fn start_in_stat(stat: &[u8]) -> Option<u64> {
    let after = stat.iter().rposition(|byte| *byte == b')')? + 1;
    std::str::from_utf8(&stat[after..]).ok()?.split_whitespace().nth(19)?.parse().ok()
}

/// Whether the number `pid` is another process's by now than the one that
/// had it when `start` was read ([`start_time`]).
///
/// What to ask before signalling the group that one led. A number is not
/// given out again while a process is left in the group it names: another
/// process there means that group is gone, and one of that number is not it.
/// No process there may still be a group whose leader alone was reaped, so
/// that is `false`, as is a start never known.
pub fn now_anothers(pid: u32, start: Option<u64>) -> bool {
    matches!((start, start_time(pid)), (Some(then), Some(now)) if then != now)
}

/// Raises this process's limit on open files as far as the system allows
/// (on macOS at most 10240, which it takes, however high the hard limit
/// reads). `(before, after)`; `None` where there is no such limit to raise
/// (Windows: handles have none) or it cannot be read.
#[allow(clippy::unnecessary_cast)] // rlim_t is u64 on Linux and macOS, not everywhere
pub fn raise_open_files() -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: `limit` is a valid rlimit for each call to read or write.
        unsafe {
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
                return None;
            }
            let before = limit.rlim_cur;
            // Some systems refuse the hard limit itself however high it reads.
            let mut want = limit.rlim_max;
            if cfg!(target_os = "macos") {
                want = want.min(10_240);
            }
            if limit.rlim_cur < want {
                limit.rlim_cur = want;
                if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
                    return Some((before as u64, before as u64));
                }
            }
            Some((before as u64, limit.rlim_cur as u64))
        }
    }
    #[cfg(not(unix))]
    {
        None
    }
}

#[cfg(windows)]
mod windows {
    use std::io;

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, HANDLE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
    };

    /// `GetExitCodeProcess`'s word for one still running.
    const STILL_ACTIVE: u32 = 259;

    /// A process handle, closed when dropped.
    struct Process(HANDLE);

    impl Process {
        fn open(pid: u32, access: u32) -> io::Result<Process> {
            // SAFETY: no handle is inherited; the result is checked.
            let handle = unsafe { OpenProcess(access, 0, pid) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Process(handle))
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: a handle this owns, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Whether `OpenProcess` failed for there being no such process, the one
    /// failure that says so. Any other (not ours to look at, no memory or
    /// handles to be had just now) says nothing of whether it runs.
    fn none_such(err: &io::Error) -> bool {
        err.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32)
    }

    /// Gone only when Windows says so: no such process, or an exit code read.
    pub(super) fn running(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        let process = match Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION) {
            Ok(process) => process,
            Err(err) => return !none_such(&err),
        };
        let mut code = 0u32;
        // SAFETY: a live handle and a place for the code.
        let read = unsafe { GetExitCodeProcess(process.0, &mut code) } != 0;
        !read || code == STILL_ACTIVE
    }

    pub(super) fn terminate(pid: u32) -> io::Result<()> {
        if pid == 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "0 is not a process id to end"));
        }
        let process = match Process::open(pid, PROCESS_TERMINATE) {
            Ok(process) => process,
            // No such process (any more).
            Err(err) if none_such(&err) => return Ok(()),
            Err(err) => return Err(err),
        };
        // SAFETY: a live handle opened for termination.
        if unsafe { TerminateProcess(process.0, 1) } == 0 {
            let err = io::Error::last_os_error();
            // Already ending: access is denied to a process past its end.
            if running(pid) {
                return Err(err);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NO_SYSTEM_RESOURCES, ERROR_NOT_ENOUGH_MEMORY};

        #[test]
        fn only_no_such_process_is_one_gone() {
            assert!(none_such(&io::Error::from_raw_os_error(ERROR_INVALID_PARAMETER as i32)));
            for code in [ERROR_ACCESS_DENIED, ERROR_NOT_ENOUGH_MEMORY, ERROR_NO_SYSTEM_RESOURCES] {
                assert!(!none_such(&io::Error::from_raw_os_error(code as i32)), "{code}");
            }
            // The same kind without Windows' own code is not its word either.
            assert!(!none_such(&io::Error::from(io::ErrorKind::InvalidInput)));
        }

        #[test]
        fn a_process_is_running_until_its_exit_code_is_read() {
            assert!(running(std::process::id()));
            assert!(!running(0));
            let mut child = std::process::Command::new("cmd").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
            let pid = child.id();
            assert!(running(pid));
            terminate(pid).unwrap();
            child.wait().unwrap();
            assert!(!running(pid), "ended, though `child` still holds a handle on it");
            drop(child);
            // Ids are multiples of four: this is nobody's.
            assert!(!running(u32::MAX - 3));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn signals_end_a_process_and_a_gone_one_is_ok() {
        let mut child = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let pid = child.id();
        assert!(exists(pid));
        assert_eq!(group_of(pid), own_group(), "a plain child is in our group");
        signal(pid, Signal::Kill).unwrap();
        child.wait().unwrap();
        assert!(!exists(pid));
        signal(pid, Signal::Terminate).unwrap();
    }

    #[test]
    fn nothing_that_reaches_this_process_or_init_is_signalled() {
        assert_eq!(signal(0, Signal::Kill).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(signal_group(0, Signal::Kill).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(signal_group(1, Signal::Kill).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(signal(u32::MAX, Signal::Kill).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(!group_exists(0) && !group_exists(1));
        assert!(!exists(0));
    }

    #[test]
    fn a_group_is_signalled_whole() {
        use std::os::unix::process::CommandExt;
        let mut child = std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        let group = child.id();
        assert_eq!(group_of(group), Some(group));
        assert!(group_exists(group));
        signal_group(group, Signal::Kill).unwrap();
        child.wait().unwrap();
        assert!(!group_exists(group));
    }

    /// A process's start time is read whatever its name holds: a bracket, or
    /// half a character. No process has a pid of 0, or one past the OS's.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_start_time_is_read_past_any_name() {
        let me = std::process::id();
        let whole = std::fs::read(format!("/proc/{me}/stat")).unwrap();
        let after = whole.iter().rposition(|byte| *byte == b')').unwrap();
        let named = |name: &[u8]| [format!("{me} (").as_bytes(), name, &whole[after..]].concat();
        let start = start_time(me);
        assert!(start.is_some());
        for name in [&b"sleep"[..], b"a) S 1 (b", b"fourteen-chars\xc3", b"\xff\xfe"] {
            assert_eq!(start_in_stat(&named(name)), start, "{name:?}");
        }
        assert_eq!(start_in_stat(b"1 (cut"), None);
        assert_eq!((start_time(0), start_time(u32::MAX)), (None, None));
    }

    /// A process keeps its start until it is reaped. Its number is another's
    /// only where one with another start has it: not once no one has, nor
    /// where the start was never known.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_number_is_anothers_only_with_another_start() {
        let mut child = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let pid = child.id();
        let start = start_time(pid);
        assert!(start.is_some());
        assert!(!now_anothers(pid, start), "its own");
        assert!(now_anothers(pid, start.map(|at| at + 1)), "another's");
        assert!(!now_anothers(pid, None), "never known");
        signal(pid, Signal::Kill).unwrap();
        // Ended, and not yet reaped.
        // SAFETY: waitid fills `info`, which it is given; WNOWAIT reaps nothing.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            assert_eq!(libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT), 0);
        }
        assert_eq!(start_time(pid), start, "ended, not reaped");
        child.wait().unwrap();
        assert_eq!(start_time(pid), None, "reaped");
        assert!(!now_anothers(pid, start), "no one's");
    }

    #[test]
    fn the_open_files_limit_only_goes_up() {
        let (before, after) = raise_open_files().unwrap();
        assert!(after >= before);
    }
}
