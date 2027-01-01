//! A process's own standard output and error, kept bounded when they are
//! files.
//!
//! What starts a long-running process often points its standard output and
//! error at a file and never looks at it again: launchd's `StandardOutPath`
//! / `StandardErrorPath` (the node's `~/.pill/node.log`, the hub's
//! `logs/pill-hub.out.log` and `logs/pill-hub.err.log`), the hub's own node
//! (`local-node/node.log`), an agent-managed node (`pill-node.log`). Nothing
//! moved those aside, and they grew for as long as the process ran (458 MB
//! seen).
//!
//! So the process moves it aside itself: past [`LIMIT`] the file goes to
//! `.old`, the one before that to `.old.2`, the oldest goes, and a fresh
//! file is opened at the same path and put in place of the old one under
//! the same descriptors (`dup2`): nothing written is lost, and whoever reads
//! the path reads the newest lines. Only a regular file is touched, and
//! only one still at the path it was first seen at (one someone else moved
//! is theirs). A pipe, a terminal or `/dev/null` is left alone.
//!
//! A process started before the move, holding the descriptor it was given,
//! writes on into `.old` until it ends, unless it [follows](Watch::follow)
//! the path: one that starts others again and again (pill-watchdog, the
//! hub's parent) does, before each start, so what it starts is handed the
//! fresh file and not the one moved aside.
//!
//! Nothing here logs: what there is to say comes back as [`Said`], for the
//! caller to say its own way (the node through its logging, the hub and the
//! watchdog on standard error).

use std::path::{Path, PathBuf};
use std::time::Duration;

/// How large the file grows before it moves to `.old`: as the engine's own
/// log does.
pub const LIMIT: u64 = 64 * MIB;
/// Earlier files kept: `.old`, then `.old.2`.
pub const KEEP: usize = 2;
/// How often the size is looked at: one `fstat` per stream.
pub const EVERY: Duration = Duration::from_secs(60);
/// A mebibyte: the unit the limit's variable is given in.
pub const MIB: u64 = 1024 * 1024;

/// One file moved aside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rotated {
    /// Where it was, and where the fresh one now is.
    pub path: PathBuf,
    /// Its size when it moved.
    pub bytes: u64,
    /// The descriptors that now write to the fresh one.
    pub fds: Vec<i32>,
}

/// What keeping the files bounded has to say.
#[derive(Debug, PartialEq, Eq)]
pub enum Said {
    /// The limit's variable is `0`: nothing is ever moved.
    Off { var: String },
    /// A file passed its limit and moved.
    Moved(Rotated),
    /// A file could not be moved: said on the 1st, 2nd, 4th, .. failure in
    /// a row ([`warn_due`]).
    Failing { path: PathBuf, error: String, failures: u32 },
    /// A file moves again after `failures` that did not.
    Recovered { path: PathBuf, failures: u32 },
    /// No thread could be started to look again: only the look at start
    /// was made.
    NoThread { error: String },
}

impl Said {
    /// Whether it is something wrong, rather than news.
    pub fn is_warning(&self) -> bool {
        matches!(self, Said::Failing { .. } | Said::NoThread { .. })
    }
}

impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Said::Off { var } => write!(f, "standard output and error are never moved aside ({var}=0)"),
            Said::Moved(moved) => write!(f, "{} passed its limit at {} bytes: moved to .old, a fresh one opened in its place", moved.path.display(), moved.bytes),
            Said::Failing { path, error, failures } => {
                write!(f, "{} could not be moved aside ({failures} in a row; said again less often while it keeps failing): {error}", path.display())
            }
            Said::Recovered { path, failures } => write!(f, "{} moves aside again, after {failures} that did not", path.display()),
            Said::NoThread { error } => write!(f, "standard output and error are not kept bounded: no thread for it: {error}"),
        }
    }
}

/// [`LIMIT`], or what `get(var)` says in MiB; none when that is `0` (off).
/// Something unreadable is the default.
pub fn limit_from(var: &str, get: impl Fn(&str) -> Option<String>) -> Option<u64> {
    match get(var).and_then(|value| value.trim().parse::<u64>().ok()) {
        Some(0) => None,
        Some(mib) => Some(mib.saturating_mul(MIB)),
        None => Some(LIMIT),
    }
}

/// Moves this process's standard output and error aside whenever they pass
/// the limit `var` sets: once now, then every [`EVERY`], on a thread of its
/// own (`stdio-log`). `who` heads the line that begins each fresh file
/// (`pill-hub: …`); `say` is told what there is to say, from that thread.
/// Nothing but [`Said::Off`] when the limit is off.
///
/// Start it once the process may have a second thread.
#[cfg(unix)]
pub fn keep_bounded(who: &'static str, var: &str, say: impl Fn(Said) + Send + Sync + 'static) {
    let Some(limit) = limit_from(var, |name| std::env::var(name).ok()) else {
        say(Said::Off { var: var.to_owned() });
        return;
    };
    let mut watch = Watch::new(who, &[libc::STDOUT_FILENO, libc::STDERR_FILENO]);
    look(&mut watch, limit, &say);
    // Shared with the thread: a failure to start it is said here.
    let say = std::sync::Arc::new(say);
    let on_thread = std::sync::Arc::clone(&say);
    let spawned = std::thread::Builder::new().name("stdio-log".into()).spawn(move || {
        loop {
            std::thread::sleep(EVERY);
            look(&mut watch, limit, &*on_thread);
        }
    });
    if let Err(err) = spawned {
        say(Said::NoThread { error: err.to_string() });
    }
}

/// One look: what moved, and what failed or recovered, said.
#[cfg(unix)]
fn look(watch: &mut Watch, limit: u64, say: &dyn Fn(Said)) {
    for moved in watch.rotate_over(limit, KEEP) {
        say(Said::Moved(moved));
    }
    for said in watch.take_said() {
        say(said);
    }
}

#[cfg(not(unix))]
pub fn keep_bounded(_who: &'static str, _var: &str, _say: impl Fn(Said) + Send + Sync + 'static) {}

/// Moves this process's standard output and error aside once, now, if
/// they are past the limit `var` sets: no thread, nothing left running. For
/// a process that must stay single-threaded (a coalition worker forks
/// agents) and whose output nothing else bounds. What fails is said on
/// standard error, once, headed `who`.
#[cfg(unix)]
pub fn rotate_once(who: &'static str, var: &str) -> Vec<Rotated> {
    let Some(limit) = limit_from(var, |name| std::env::var(name).ok()) else {
        return Vec::new();
    };
    let mut watch = Watch::new(who, &[libc::STDOUT_FILENO, libc::STDERR_FILENO]);
    let rotated = watch.rotate_over(limit, KEEP);
    for said in watch.take_said() {
        // `writeln!`, not `eprintln!`: a full disk or a broken stderr must
        // not panic the process that only meant to keep it bounded.
        if said.is_warning() {
            use std::io::Write as _;
            let _ = writeln!(std::io::stderr(), "{who}: {said}");
        }
    }
    rotated
}

#[cfg(not(unix))]
pub fn rotate_once(_who: &'static str, _var: &str) -> Vec<Rotated> {
    Vec::new()
}

/// Whether a run of `failures` failed moves of one file says the last one:
/// the 1st, 2nd, 4th, .. 64th, then every 64th (about hourly, at one look
/// a minute); a folder that never lets the file move does not fill it with
/// the same line every minute.
pub fn warn_due(failures: u32) -> bool {
    const EVERY: u32 = 64;
    failures > 0 && if failures <= EVERY { failures.is_power_of_two() } else { failures.is_multiple_of(EVERY) }
}

/// Whether `path` is an earlier file ([`previous`]): `.old`, `.old.N`. A
/// descriptor found writing to one (its file moved aside by another process
/// sharing it, between that process's open and this one's look) is not
/// moved again.
#[cfg(unix)]
fn is_previous(path: &Path) -> bool {
    let name = path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
    name.ends_with(".old")
        || name.rsplit_once(".old.").is_some_and(|(_, generation)| !generation.is_empty() && generation.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `moved` is one of `path`'s earlier files: where a move made
/// here (by this process or another sharing the file) put it.
#[cfg(unix)]
fn is_previous_of(moved: &Path, path: &Path) -> bool {
    let first = previous(path, 1);
    if moved == first {
        return true;
    }
    let (moved, first) = (moved.as_os_str().to_string_lossy(), first.as_os_str().to_string_lossy());
    moved
        .strip_prefix(&*first)
        .and_then(|rest| rest.strip_prefix('.'))
        .is_some_and(|generation| !generation.is_empty() && generation.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether the file `key` (device and inode), first seen at `path`, was
/// moved aside by a move made here: it is one of `path`'s earlier files,
/// by device and inode (`.old` .. `.old.KEEP`), or dropped off the end of
/// them (`gone`: no name left), or, for more kept than [`KEEP`], the system
/// names it as one (`now`, asked only then). Device and inode first: what
/// the system says a descriptor's path is after another process renamed
/// its file is not to be relied on everywhere (macOS's `F_GETPATH` may give
/// the name it was opened at).
#[cfg(unix)]
fn moved_aside_here(path: &Path, key: (u64, u64), gone: bool, now: impl FnOnce() -> Option<PathBuf>) -> bool {
    gone || (1..=KEEP).any(|generation| at_path(&previous(path, generation)) == Some(key)) || now().is_some_and(|now| is_previous_of(&now, path))
}

/// Descriptors on one file: its device and inode, its size, its mode, and
/// the descriptors.
#[cfg(unix)]
type Group = ((u64, u64), u64, u32, Vec<i32>);

/// Descriptors kept bounded, and the path each was first seen at.
#[cfg(unix)]
pub struct Watch {
    who: &'static str,
    fds: Vec<i32>,
    paths: std::collections::HashMap<i32, PathBuf>,
    /// Each path whose moves have failed since its last that worked: how
    /// many, and the last error ([`warn_due`]).
    failures: std::collections::HashMap<PathBuf, (u32, String)>,
    /// What there is to say, not yet taken ([`Watch::take_said`]).
    said: Vec<Said>,
}

#[cfg(unix)]
impl Watch {
    /// `who` heads the line that begins each fresh file.
    pub fn new(who: &'static str, fds: &[i32]) -> Watch {
        let mut watch = Watch {
            who,
            fds: fds.to_vec(),
            paths: std::collections::HashMap::new(),
            failures: std::collections::HashMap::new(),
            said: Vec::new(),
        };
        watch.note_paths();
        watch
    }

    /// The path of each descriptor on a regular file, the first time it is
    /// seen on one. The system names a descriptor's file where it is now:
    /// one that has since moved names elsewhere, and is not this process's
    /// to move again.
    fn note_paths(&mut self) {
        for &fd in &self.fds {
            if !self.paths.contains_key(&fd)
                && fstat(fd).is_some_and(|stat| stat.st_mode & libc::S_IFMT == libc::S_IFREG)
                && let Some(path) = fd_path(fd)
                && !is_previous(&path)
            {
                self.paths.insert(fd, path);
            }
        }
    }

    /// The descriptors on regular files, grouped by file.
    fn groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        for &fd in &self.fds {
            let Some(stat) = fstat(fd) else { continue };
            if stat.st_mode & libc::S_IFMT != libc::S_IFREG {
                continue;
            }
            // The field types differ by platform (macOS's `st_dev` is an
            // `i32`, its `st_mode` a `u16`): cast on every one.
            #[allow(clippy::unnecessary_cast)]
            let key = (stat.st_dev as u64, stat.st_ino as u64);
            match groups.iter_mut().find(|group| group.0 == key) {
                Some(group) => group.3.push(fd),
                #[allow(clippy::unnecessary_cast)]
                None => groups.push((key, stat.st_size as u64, (stat.st_mode & 0o7777) as u32, vec![fd])),
            }
        }
        groups
    }

    /// Each descriptor that writes to a regular file of `limit` bytes or
    /// more, still at the path it was first seen at: the file moved to
    /// `.old` (the earlier ones back one place, at most `keep` of them), a
    /// fresh one at its path put in its place. Descriptors on one file move
    /// together, once. Failures and recoveries are kept to be said
    /// ([`Watch::take_said`]).
    pub fn rotate_over(&mut self, limit: u64, keep: usize) -> Vec<Rotated> {
        self.note_paths();
        flush_std();
        let mut rotated = Vec::new();
        for (key, bytes, mode, fds) in self.groups() {
            if bytes < limit {
                continue;
            }
            let Some(path) = self.paths.get(&fds[0]).cloned() else { continue };
            // Still where it was first seen, by the system's word and the
            // path's: one moved by someone else is left to them.
            if fd_path(fds[0]).as_deref() != Some(path.as_path()) || at_path(&path) != Some(key) {
                continue;
            }
            match rotate(self.who, &path, &fds, mode, bytes, keep) {
                Ok(()) => {
                    if let Some((failures, _)) = self.failures.remove(&path) {
                        self.said.push(Said::Recovered { path: path.clone(), failures });
                    }
                    rotated.push(Rotated { path, bytes, fds });
                }
                Err(err) => {
                    let (failures, last) = self.failures.entry(path.clone()).or_insert((0, String::new()));
                    *failures = failures.saturating_add(1);
                    *last = err.to_string();
                    if warn_due(*failures) {
                        self.said.push(Said::Failing { path, error: err.to_string(), failures: *failures });
                    }
                }
            }
        }
        rotated
    }

    /// Each descriptor whose file was moved aside to one of its earlier
    /// files (`.old`, `.old.N`, or gone from them) by another process
    /// sharing it, while a fresh one is at the path it was first seen at:
    /// put on that fresh one, as the process that moved it put its own. For
    /// a process that writes little and starts the one that writes much: what
    /// it starts next is handed the fresh file. A file moved anywhere else is
    /// someone else's, and left alone. Says, for each file it tried, where it
    /// is and whether that worked.
    pub fn follow(&mut self) -> Vec<(PathBuf, std::io::Result<Vec<i32>>)> {
        self.note_paths();
        let mut followed = Vec::new();
        let mut flushed = false;
        for (key, _, _, fds) in self.groups() {
            let Some(path) = self.paths.get(&fds[0]).cloned() else { continue };
            let Some(fresh) = at_path(&path) else { continue };
            if fresh == key {
                continue;
            }
            let gone = fstat(fds[0]).is_some_and(|stat| stat.st_nlink == 0);
            if !moved_aside_here(&path, key, gone, || fd_path(fds[0])) {
                continue;
            }
            if !flushed {
                flush_std();
                flushed = true;
            }
            followed.push((path.clone(), reopen(&path, &fds).map(|()| fds)));
        }
        followed
    }

    /// How many moves of `path` have failed since its last that worked.
    pub fn failures(&self, path: &Path) -> u32 {
        self.failures.get(path).map_or(0, |(failures, _)| *failures)
    }

    /// What there is to say since it was last taken.
    pub fn take_said(&mut self) -> Vec<Said> {
        std::mem::take(&mut self.said)
    }
}

/// What is buffered goes to the file it was written for.
#[cfg(unix)]
fn flush_std() {
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
}

/// The device and inode of the regular file at `path`, if there is one.
#[cfg(unix)]
fn at_path(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().filter(|meta| meta.is_file()).map(|meta| (meta.dev(), meta.ino()))
}

#[cfg(unix)]
fn rotate(who: &str, path: &Path, fds: &[i32], mode: u32, bytes: u64, keep: usize) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    shift(path, keep)?;
    let mut fresh = std::fs::OpenOptions::new().create(true).append(true).mode(mode).open(path)?;
    // Whatever the umask took off: as the file it replaces.
    let _ = fresh.set_permissions(std::fs::Permissions::from_mode(mode));
    let _ = writeln!(fresh, "{who}: {} moved to {} at {bytes} bytes; this file goes on from there", path.display(), previous(path, 1).display());
    put_in_place(&fresh, fds)
}

/// The file at `path`, as it is, put in place under `fds`. Never made: one
/// that is not there is not followed.
#[cfg(unix)]
fn reopen(path: &Path, fds: &[i32]) -> std::io::Result<()> {
    let fresh = std::fs::OpenOptions::new().append(true).open(path)?;
    put_in_place(&fresh, fds)
}

#[cfg(unix)]
fn put_in_place(fresh: &std::fs::File, fds: &[i32]) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd as _;
    for &fd in fds {
        // SAFETY: both descriptors are open; `dup2` closes `fd` and makes it
        // a copy of `fresh`'s in one step, so no write lands in between.
        if unsafe { libc::dup2(fresh.as_raw_fd(), fd) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// The earlier file `generation` moves back: 1 is `.old`, then `.old.2`.
pub fn previous(path: &Path, generation: usize) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".old");
    if generation > 1 {
        name.push(format!(".{generation}"));
    }
    name.into()
}

/// The earlier files back one place, the oldest gone, then `path` to
/// `.old`. With `keep` 0, `path` itself goes.
#[cfg(unix)]
fn shift(path: &Path, keep: usize) -> std::io::Result<()> {
    if keep == 0 {
        return std::fs::remove_file(path);
    }
    let _ = std::fs::remove_file(previous(path, keep));
    for generation in (1..keep).rev() {
        let _ = std::fs::rename(previous(path, generation), previous(path, generation + 1));
    }
    std::fs::rename(path, previous(path, 1))
}

#[cfg(unix)]
fn fstat(fd: i32) -> Option<libc::stat> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `fstat` writes a whole `stat` on success and nothing else.
    if unsafe { libc::fstat(fd, stat.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: filled in above.
    Some(unsafe { stat.assume_init() })
}

/// The path a descriptor was opened at, when the system can say and the
/// file is still there.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn fd_path(fd: i32) -> Option<PathBuf> {
    let path = std::fs::read_link(format!("/proc/self/fd/{fd}")).ok()?;
    if !path.is_absolute() || path.to_string_lossy().ends_with(" (deleted)") {
        return None;
    }
    Some(path)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn fd_path(fd: i32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt as _;
    let mut buf = vec![0u8; libc::PATH_MAX as usize + 1];
    // SAFETY: `F_GETPATH` writes at most `MAXPATHLEN` (`PATH_MAX`) bytes,
    // nul-ended, into the buffer, which is larger.
    if unsafe { libc::fcntl(fd, libc::F_GETPATH, buf.as_mut_ptr()) } < 0 {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0)?;
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..len]));
    path.is_absolute().then_some(path)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios"))))]
fn fd_path(_: i32) -> Option<PathBuf> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::os::unix::io::AsRawFd as _;

    const WHO: &str = "pill-test";

    fn dir(name: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("pill-stdio-log-{name}-{}-{at}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // The path the system gives back for a descriptor is the real one.
        dir.canonicalize().unwrap()
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    fn append(path: &Path) -> std::fs::File {
        std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap()
    }

    /// A second descriptor on the same open file, as a child is handed its
    /// parent's.
    fn inherited(file: &std::fs::File) -> std::fs::File {
        // SAFETY: a copy of an open descriptor, owned by the file made of it.
        let fd = unsafe { libc::dup(file.as_raw_fd()) };
        assert!(fd >= 0);
        // SAFETY: `fd` is open and this file owns it from here.
        unsafe { <std::fs::File as std::os::unix::io::FromRawFd>::from_raw_fd(fd) }
    }

    #[test]
    fn the_limit_comes_from_its_variable_and_zero_turns_it_off() {
        for var in ["PILL_NODE_STDIO_LOG_MAX_MB", "PILL_HUB_STDIO_LOG_MAX_MB"] {
            let given = |value: &'static str| move |name: &str| (name == var).then(|| value.to_owned());
            assert_eq!(limit_from(var, |_| None), Some(LIMIT));
            assert_eq!(limit_from(var, given("8")), Some(8 * MIB));
            assert_eq!(limit_from(var, given(" 0 ")), None);
            assert_eq!(limit_from(var, given("lots")), Some(LIMIT), "unreadable: the default");
        }
        assert_eq!(limit_from("PILL_HUB_STDIO_LOG_MAX_MB", |name| (name == "PILL_NODE_STDIO_LOG_MAX_MB").then(|| "0".into())), Some(LIMIT), "only its own variable");
        assert_eq!(LIMIT, 64 * MIB);
    }

    #[test]
    fn a_file_past_its_limit_moves_to_old_and_writing_goes_on_in_a_fresh_one() {
        let dir = dir("moves");
        let log = dir.join("pill-hub.err.log");
        let mut out = append(&log);
        let fd = out.as_raw_fd();
        out.write_all(&[b'a'; 100]).unwrap();
        assert!(Watch::new(WHO, &[fd]).rotate_over(101, KEEP).is_empty(), "under its limit: left alone");
        assert_eq!(read(&log).len(), 100);

        let mut watch = Watch::new(WHO, &[fd]);
        let moved = watch.rotate_over(100, KEEP);
        assert_eq!(moved, [Rotated { path: log.clone(), bytes: 100, fds: vec![fd] }]);
        assert_eq!(read(&previous(&log, 1)), "a".repeat(100));
        out.write_all(b"after\n").unwrap();
        let fresh = read(&log);
        assert!(fresh.starts_with("pill-test: ") && fresh.contains("moved to") && fresh.ends_with("after\n"), "{fresh}");
        assert!(!read(&previous(&log, 1)).contains("after"), "nothing written after the move lands in .old");

        // Twice more: .old to .old.2, and the oldest gone.
        out.write_all(&[b'b'; 200]).unwrap();
        assert_eq!(watch.rotate_over(100, KEEP).len(), 1);
        out.write_all(&[b'c'; 200]).unwrap();
        assert_eq!(watch.rotate_over(100, KEEP).len(), 1);
        assert!(read(&previous(&log, 1)).ends_with(&"c".repeat(200)));
        assert!(read(&previous(&log, 2)).ends_with(&"b".repeat(200)));
        assert!(!previous(&log, 3).exists(), "no more than two kept");
        assert!(!read(&previous(&log, 2)).contains("aaaa"), "the oldest gone");
        assert!(watch.take_said().is_empty(), "nothing failed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn output_and_error_on_one_file_move_once_together() {
        let dir = dir("together");
        let log = dir.join("node.log");
        let mut out = append(&log);
        let mut err = inherited(&out);
        out.write_all(&[b'x'; 64]).unwrap();
        let moved = Watch::new(WHO, &[out.as_raw_fd(), err.as_raw_fd()]).rotate_over(10, KEEP);
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert_eq!(moved[0].fds, [out.as_raw_fd(), err.as_raw_fd()]);
        out.write_all(b"out\n").unwrap();
        err.write_all(b"err\n").unwrap();
        let fresh = read(&log);
        assert!(fresh.contains("out\n") && fresh.contains("err\n"), "{fresh}");
        assert!(!previous(&log, 2).exists(), "moved once, not twice");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn separate_files_each_move_on_their_own() {
        let dir = dir("apart");
        let (out_path, err_path) = (dir.join("pill-hub.out.log"), dir.join("pill-hub.err.log"));
        let mut out = append(&out_path);
        let mut err = append(&err_path);
        out.write_all(&[b'o'; 50]).unwrap();
        err.write_all(&[b'e'; 5]).unwrap();
        let moved = Watch::new(WHO, &[out.as_raw_fd(), err.as_raw_fd()]).rotate_over(10, KEEP);
        assert_eq!(moved.iter().map(|moved| moved.path.clone()).collect::<Vec<_>>(), std::slice::from_ref(&out_path), "only the one past its limit");
        assert_eq!(read(&err_path), "eeeee");
        err.write_all(b"!").unwrap();
        assert_eq!(read(&err_path), "eeeee!");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failing_move_is_said_less_often_the_longer_it_keeps_failing() {
        let said: Vec<u32> = (1..=200).filter(|&failures| warn_due(failures)).collect();
        assert_eq!(said, [1, 2, 4, 8, 16, 32, 64, 128, 192]);
        assert!(!warn_due(0));
        assert!(warn_due(64 * 1000), "never silent for good");
    }

    #[test]
    fn failed_moves_are_counted_and_said_less_often_until_one_works() {
        let dir = dir("fails");
        let log = dir.join("node.log");
        let mut out = append(&log);
        out.write_all(&[b'f'; 50]).unwrap();
        // `.old` a folder with something in it: the file cannot be renamed
        // onto it, whoever runs this (root included).
        std::fs::create_dir_all(previous(&log, 1).join("in")).unwrap();
        let mut watch = Watch::new(WHO, &[out.as_raw_fd()]);
        let mut said_at = Vec::new();
        for n in 1..=5 {
            assert!(watch.rotate_over(10, 1).is_empty());
            assert_eq!(watch.failures(&log), n);
            for said in watch.take_said() {
                assert!(said.is_warning(), "{said}");
                assert!(matches!(&said, Said::Failing { path, failures, .. } if *path == log && *failures == n), "{said:?}");
                said_at.push(n);
            }
        }
        assert_eq!(said_at, [1, 2, 4], "said on the 1st, 2nd and 4th failure only");
        assert_eq!(read(&log).len(), 50, "nothing lost");
        // The folder gone: it moves, the count starts over, and that is said.
        std::fs::remove_dir_all(previous(&log, 1)).unwrap();
        assert_eq!(watch.rotate_over(10, 1).len(), 1);
        assert_eq!(watch.failures(&log), 0);
        assert_eq!(watch.take_said(), [Said::Recovered { path: log.clone(), failures: 5 }]);
        assert_eq!(read(&previous(&log, 1)), "f".repeat(50));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_earlier_file_is_never_moved_again() {
        assert!(is_previous(Path::new("/x/coalition.log.old")));
        assert!(is_previous(Path::new("/x/coalition.log.old.2")));
        assert!(!is_previous(Path::new("/x/coalition.log")));
        assert!(!is_previous(Path::new("/x/coalition.log.old.")));
        assert!(!is_previous(Path::new("/x/old.log")));
        // A descriptor still writing to the file another process moved to
        // `.old` (its own open came before that move) leaves it there.
        let dir = dir("earlier");
        let log = dir.join("coalition.log");
        let mut out = append(&log);
        out.write_all(&[b'w'; 50]).unwrap();
        std::fs::rename(&log, previous(&log, 1)).unwrap();
        assert!(Watch::new(WHO, &[out.as_raw_fd()]).rotate_over(10, KEEP).is_empty());
        assert!(previous(&log, 1).exists() && !previous(&log, 2).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pipe_or_a_file_moved_by_someone_else_is_left_alone() {
        let mut fds = [0i32; 2];
        // SAFETY: `pipe` fills both.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let mut piped = Watch::new(WHO, &[fds[1]]);
        assert!(piped.rotate_over(0, KEEP).is_empty());
        assert!(piped.follow().is_empty());
        // SAFETY: both ours.
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }

        let dir = dir("moved");
        let log = dir.join("node.log");
        let mut out = append(&log);
        let mut watch = Watch::new(WHO, &[out.as_raw_fd()]);
        out.write_all(&[b'z'; 50]).unwrap();
        // Someone else's rotation: the descriptor's file is no longer at the
        // path it names.
        std::fs::rename(&log, dir.join("node.log.1")).unwrap();
        std::fs::write(&log, b"theirs").unwrap();
        assert!(watch.rotate_over(10, KEEP).is_empty());
        assert!(watch.follow().is_empty(), "moved by someone else, not followed");
        out.write_all(b"mine").unwrap();
        assert_eq!(read(&log), "theirs");
        assert!(read(&dir.join("node.log.1")).ends_with("mine"));
        assert!(!previous(&log, 1).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The watchdog and the hub it starts: launchd hands the watchdog the
    /// file, the hub inherits it. The hub moves it aside; the watchdog, on
    /// `.old` since, follows the path before it starts the next hub, which
    /// is handed the fresh file. Without that, the next hub would be handed
    /// `.old`, which no one moves again, and it would grow with no end.
    #[test]
    fn a_process_sharing_the_file_follows_the_path_after_a_move_made_here() {
        let dir = dir("follow");
        let log = dir.join("pill-hub.err.log");
        let mut parent = append(&log);
        let mut child = inherited(&parent);
        let mut following = Watch::new("pill-watchdog", &[parent.as_raw_fd()]);
        assert!(following.follow().is_empty(), "nothing moved: nothing to follow");

        child.write_all(&[b'h'; 50]).unwrap();
        assert_eq!(Watch::new("pill-hub", &[child.as_raw_fd()]).rotate_over(10, KEEP).len(), 1);
        parent.write_all(b"before\n").unwrap();
        assert!(read(&previous(&log, 1)).ends_with("before\n"), "on .old until it follows");

        let followed = following.follow();
        assert_eq!(followed.len(), 1, "{followed:?}");
        assert_eq!(followed[0].0, log);
        assert_eq!(followed[0].1.as_ref().unwrap(), &[parent.as_raw_fd()]);
        parent.write_all(b"after\n").unwrap();
        child.write_all(b"child\n").unwrap();
        let fresh = read(&log);
        assert!(fresh.starts_with("pill-hub: ") && fresh.contains("after\n") && fresh.ends_with("child\n"), "{fresh}");
        assert!(!read(&previous(&log, 1)).contains("after"));
        assert!(following.follow().is_empty(), "on the fresh one: once is enough");

        // What it starts next is handed the fresh file, and moves it again.
        let mut next = inherited(&parent);
        next.write_all(&[b'n'; 50]).unwrap();
        assert_eq!(Watch::new("pill-hub", &[next.as_raw_fd()]).rotate_over(10, KEEP).len(), 1, "the next hub's file moves too");
        assert!(read(&previous(&log, 1)).contains("after\n"));
        let oldest = read(&previous(&log, 2));
        assert!(oldest.contains(&"h".repeat(50)) && oldest.ends_with("before\n"), "the first .old, one back: {oldest}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two moves while the follower waited: its file went to `.old.2`, or
    /// off the end altogether. Either way it follows to the fresh one.
    #[test]
    fn a_follower_left_behind_by_several_moves_still_follows() {
        let dir = dir("behind");
        let log = dir.join("pill-hub.out.log");
        let mut parent = append(&log);
        let mut child = inherited(&parent);
        let mut following = Watch::new("pill-watchdog", &[parent.as_raw_fd()]);
        let mut mover = Watch::new("pill-hub", &[child.as_raw_fd()]);
        child.write_all(&[b'1'; 20]).unwrap();
        assert_eq!(mover.rotate_over(10, KEEP).len(), 1);
        child.write_all(&[b'2'; 20]).unwrap();
        assert_eq!(mover.rotate_over(10, KEEP).len(), 1);
        // The follower's file is `.old.2` now.
        assert!(read(&previous(&log, 2)).ends_with(&"1".repeat(20)));
        assert_eq!(following.follow().len(), 1);
        parent.write_all(b"here\n").unwrap();
        assert!(read(&log).ends_with("here\n"));

        // And dropped off the end: kept with no earlier files at all.
        let mut left = inherited(&child);
        let mut behind = Watch::new("pill-watchdog", &[left.as_raw_fd()]);
        child.write_all(&[b'3'; 20]).unwrap();
        assert_eq!(mover.rotate_over(10, 0).len(), 1, "with none kept, the file itself goes");
        let followed = behind.follow();
        assert_eq!(followed.len(), 1, "{followed:?}");
        assert!(followed[0].1.is_ok());
        left.write_all(b"found\n").unwrap();
        assert!(read(&log).ends_with("found\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether the file moved aside here is told by its device and inode,
    /// whatever the system says its path is now: none, or still the name it
    /// was opened at (as macOS's `F_GETPATH` may say after another process
    /// renamed it).
    #[test]
    fn a_move_made_here_is_known_by_device_and_inode_not_by_the_path_the_system_gives() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = dir("by-inode");
        let log = dir.join("pill-hub.err.log");
        std::fs::write(&log, b"x").unwrap();
        let meta = std::fs::metadata(&log).unwrap();
        let key = (meta.dev(), meta.ino());
        let stale = || Some(log.clone());
        assert!(!moved_aside_here(&log, key, false, || None), "still at its path: not moved");
        std::fs::rename(&log, previous(&log, 1)).unwrap();
        assert!(moved_aside_here(&log, key, false, || None), ".old, with no path from the system");
        assert!(moved_aside_here(&log, key, false, stale), ".old, with the system naming the old path");
        std::fs::rename(previous(&log, 1), previous(&log, 2)).unwrap();
        assert!(moved_aside_here(&log, key, false, || None), ".old.2");
        assert!(moved_aside_here(&log, key, false, stale), ".old.2, the system naming the old path");
        std::fs::rename(previous(&log, 2), dir.join("pill-hub.err.log.1")).unwrap();
        assert!(!moved_aside_here(&log, key, false, || None), "renamed by someone else: not followed");
        assert!(!moved_aside_here(&log, key, false, stale), "nor when the system names the old path");
        assert!(moved_aside_here(&log, key, true, || None), "no name left at all: dropped off the end");
        assert!(moved_aside_here(&log, key, false, || Some(PathBuf::from(format!("{}.old.5", log.display())))), "more kept than KEEP: by the system's word");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_files_own_earlier_files_are_followed_from() {
        let log = Path::new("/x/pill-hub.err.log");
        assert!(is_previous_of(Path::new("/x/pill-hub.err.log.old"), log));
        assert!(is_previous_of(Path::new("/x/pill-hub.err.log.old.2"), log));
        assert!(!is_previous_of(Path::new("/x/pill-hub.err.log.old."), log));
        assert!(!is_previous_of(Path::new("/x/pill-hub.err.log.1"), log));
        assert!(!is_previous_of(Path::new("/x/pill-hub.out.log.old"), log));
        assert!(!is_previous_of(Path::new("/y/pill-hub.err.log.old"), log));
    }

    #[test]
    fn what_is_said_reads_as_a_line() {
        let moved = Said::Moved(Rotated { path: "/d/logs/pill-hub.err.log".into(), bytes: 67_108_864, fds: vec![2] });
        assert_eq!(moved.to_string(), "/d/logs/pill-hub.err.log passed its limit at 67108864 bytes: moved to .old, a fresh one opened in its place");
        assert!(!moved.is_warning());
        let off = Said::Off { var: "PILL_HUB_STDIO_LOG_MAX_MB".into() };
        assert_eq!(off.to_string(), "standard output and error are never moved aside (PILL_HUB_STDIO_LOG_MAX_MB=0)");
        assert!(Said::NoThread { error: "x".into() }.is_warning());
    }
}
