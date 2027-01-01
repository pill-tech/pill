//! A private directory for one harness run: an adapter's temp root on Windows,
//! and the files Claude and Pi runs are given on every platform.
//!
//! On Windows the Antigravity adapter ships as a PyInstaller one-file bundle.
//! Its bootloader unpacks the payload (~1 GB) into a fresh `_MEI<random>`
//! directory under the child's temp root on every launch, and removes that
//! directory only when the bootloader process exits normally. Adapters are
//! reaped through `TerminateJobObject`, which skips that path entirely, so the
//! unpack directory outlives the run and accumulates on disk — one gigabyte
//! per Antigravity session.
//!
//! Pointing the child's temp variables at a directory this process owns moves
//! the payload somewhere it can delete itself once the job is gone. Removal is
//! retried briefly: the guard drops after the job is terminated, but the killed
//! processes may still be closing handles on the way out.
//!
//! On Unix no adapter is such a bundle, so none has its temp variables moved
//! ([`MOVES_ADAPTER_TEMP`]). What an agent starts on purpose to outlive its turn
//! (in `screen`, `tmux` or `nohup`) inherits them, and a temp root removed with
//! the session would fail its next temp file.
//!
//! A process that is killed drops nothing, and a Claude run's directory holds
//! its settings, with a key or a token in them. So the first one a process
//! makes for Claude has those of dead processes swept ([`sweep_dead`]; Unix).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Whether an ACP adapter's temp variables are pointed at a [`ScratchDir`] of
/// its run's own: on Windows alone, where the adapters unpack themselves there
/// and are killed before they clean up.
pub(crate) const MOVES_ADAPTER_TEMP: bool = cfg!(windows);

/// Temp variables the child reads to pick its unpack location: `TEMP`/`TMP`
/// are the Windows pair, and PyInstaller honors `TMPDIR` too.
const TEMP_VARS: [&str; 3] = ["TEMP", "TMP", "TMPDIR"];

/// How long to keep retrying a removal the child is still holding open.
const REMOVAL_ATTEMPTS: u32 = 10;
const REMOVAL_BACKOFF: Duration = Duration::from_millis(50);

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

/// How many directories in a row may be a sweep's before one is held
/// ([`held`]). A process sweeps once, so more than one is rare already.
#[cfg(unix)]
const MOST_SWEPT: usize = 16;

/// Owns one run's directory and removes it on drop.
#[derive(Debug)]
pub(crate) struct ScratchDir {
    path: PathBuf,
    /// Held locked for as long as the directory is in use, so that a sweep
    /// by a process that cannot see this one's pid (another container over
    /// the same temp folder) leaves it. The system lets go of it with the
    /// process.
    #[cfg(unix)]
    _in_use: Option<std::fs::File>,
}

/// What the names of the directories swept begin with ([`sweep_dead`]).
#[cfg(unix)]
const SWEPT_PREFIX: &str = "zeron-claude-";

impl ScratchDir {
    /// Create a uniquely named directory for a single child process. The label
    /// only aids debugging; the pid and a process-local counter keep concurrent
    /// runs of the same adapter apart.
    pub(crate) fn new(label: &str) -> std::io::Result<Self> {
        let label: String = label
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        // Not in this crate's own tests, which look at what they leave.
        #[cfg(all(unix, not(test)))]
        if label.starts_with("claude-") {
            static SWEEP: std::sync::Once = std::sync::Once::new();
            SWEEP.call_once(|| {
                // Beside the run, which waits for none of it.
                let _ = std::thread::Builder::new()
                    .name("claude-scratch-sweep".into())
                    .spawn(|| match sweep_dead(&std::env::temp_dir()) {
                        0 => {}
                        swept => tracing::info!(
                            swept,
                            "removed Claude scratch directories of dead processes"
                        ),
                    });
            });
        }
        #[cfg(unix)]
        let (path, _in_use) = held(|| make(&label), hold)?;
        #[cfg(not(unix))]
        let path = make(&label)?;
        Ok(Self {
            path,
            #[cfg(unix)]
            _in_use,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Route the child's temp files into this directory, which goes with the
    /// run: only where [`MOVES_ADAPTER_TEMP`].
    pub(crate) fn apply(&self, command: &mut crate::process::Command) {
        for key in TEMP_VARS {
            command.env(key, self.path());
        }
    }
}

/// Makes a directory of this process's own for `label`, by a name no other
/// has.
fn make(label: &str) -> std::io::Result<PathBuf> {
    loop {
        let path = std::env::temp_dir().join(format!(
            "zeron-{label}-{}-{}",
            std::process::id(),
            NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed)
        ));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

/// A directory `make` made that `hold` holds, and the hold: another where a
/// sweep had one first, but not for ever ([`MOST_SWEPT`]).
#[cfg(unix)]
fn held(
    make: impl Fn() -> std::io::Result<PathBuf>,
    hold: impl Fn(&Path) -> std::io::Result<Hold>,
) -> std::io::Result<(PathBuf, Option<std::fs::File>)> {
    for _ in 0..MOST_SWEPT {
        let path = make()?;
        match hold(&path) {
            Ok(Hold::Held(dir)) => return Ok((path, Some(dir))),
            Ok(Hold::NoLocks) => return Ok((path, None)),
            // A sweep's, which removes it: the next is ours.
            Ok(Hold::Swept) => {}
            Err(error) => {
                let _ = std::fs::remove_dir(&path);
                return Err(error);
            }
        }
    }
    Err(std::io::Error::other(format!(
        "{MOST_SWEPT} scratch directories in {} were gone or replaced before they were held",
        std::env::temp_dir().display()
    )))
}

/// The directory at `path`, never through a link. Closed on exec, so no
/// child holds a lock of it on.
#[cfg(unix)]
fn open_dir(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

/// Holds `dir` under the lock `kind`; `WouldBlock` where another holds one it
/// cannot share.
#[cfg(unix)]
fn lock(dir: &std::fs::File, kind: libc::c_int) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    uninterrupted(|| {
        // SAFETY: a descriptor open for as long as the call.
        match unsafe { libc::flock(dir.as_raw_fd(), kind | libc::LOCK_NB) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        }
    })
}

/// Makes `call` again for as long as a signal interrupts it.
#[cfg(unix)]
fn uninterrupted(mut call: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    loop {
        match call() {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            done => return done,
        }
    }
}

/// Whether `dir`, held open, is what is at `path` now: not where it is gone,
/// or another was made there since.
#[cfg(unix)]
fn is_at(dir: &std::fs::File, path: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let opened = dir.metadata()?;
    match std::fs::symlink_metadata(path) {
        Ok(there) => Ok((there.dev(), there.ino()) == (opened.dev(), opened.ino())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether a directory just made is held ([`hold`]).
#[cfg(unix)]
#[derive(Debug)]
enum Hold {
    Held(std::fs::File),
    /// A sweep had it before it was held.
    Swept,
    /// Its file system locks nothing, so no sweep can hold it either, and
    /// one removes only what it holds.
    NoLocks,
}

/// Holds the directory this process just made at `path` for as long as it is
/// in use. Between the two a sweep in another container, to which this pid is
/// a dead one's, may have taken it: it is held only if it is still there once
/// the lock is had, and no sweep takes it after that.
#[cfg(unix)]
fn hold(path: &Path) -> std::io::Result<Hold> {
    use std::io::ErrorKind;
    let dir = match open_dir(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Hold::Swept),
        opened => opened?,
    };
    if let Err(error) = lock(&dir, libc::LOCK_SH) {
        if error.kind() == ErrorKind::WouldBlock {
            return Ok(Hold::Swept);
        }
        tracing::warn!(path = %path.display(), %error, "could not lock a scratch directory: its file system may have no locks");
        return Ok(Hold::NoLocks);
    }
    Ok(if is_at(&dir, path)? { Hold::Held(dir) } else { Hold::Swept })
}

/// The pid in `name`, a swept directory's (`zeron-claude-<what>-<pid>-<seq>`).
#[cfg(unix)]
fn pid_in(name: &str) -> Option<i32> {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let mut parts = name.strip_prefix(SWEPT_PREFIX)?.rsplitn(3, '-');
    let (seq, pid, what) = (parts.next()?, parts.next()?, parts.next()?);
    if !number(seq) || !number(pid) || what.is_empty() {
        return None;
    }
    pid.parse().ok().filter(|pid| *pid > 0)
}

/// Whether no process has `pid`: one that may not be signalled is there.
#[cfg(unix)]
fn is_dead(pid: i32) -> bool {
    // SAFETY: signal 0 is sent to nothing; it asks whether the pid is there.
    unsafe {
        libc::kill(pid, 0) != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
    }
}

/// Removes what killed processes left in `temp` for Claude: directories by
/// their name ([`pid_in`]), this user's own, never a link, whose process is
/// gone and which nothing holds ([`ScratchDir`]). How many were removed.
///
/// One with this process's own pid is a dead one's too where nothing holds
/// it: a container started again gives its processes the pids they had, and
/// this process holds each of its own from when it is made ([`hold`]). A pid
/// given to any other process since keeps its directory until that ends.
#[cfg(unix)]
fn sweep_dead(temp: &Path) -> usize {
    use std::os::unix::fs::MetadataExt;
    let Ok(entries) = std::fs::read_dir(temp) else {
        return 0;
    };
    // SAFETY: always succeeds.
    let me = unsafe { libc::geteuid() };
    let ours = i32::try_from(std::process::id()).ok();
    let dead = |entry: &std::fs::DirEntry| {
        entry
            .file_name()
            .to_str()
            .and_then(pid_in)
            .is_some_and(|pid| Some(pid) == ours || is_dead(pid))
    };
    entries
        .flatten()
        .filter(dead)
        .filter(|entry| {
            let path = entry.path();
            // What was opened is what is looked at: another's is not even
            // locked. Held until it is gone.
            let Ok(dir) = open_dir(&path) else {
                return false;
            };
            dir.metadata()
                .is_ok_and(|meta| meta.is_dir() && meta.uid() == me)
                && sweep(&dir, &path)
        })
        .count()
}

/// Removes `dir`, opened at `path`, where nothing holds it; whether it did.
/// By its path, so only if it is still what is there once it is locked:
/// another sweep may have removed it since it was opened, and a process made
/// one of its own by the same name.
#[cfg(unix)]
fn sweep(dir: &std::fs::File, path: &Path) -> bool {
    lock(dir, libc::LOCK_EX).is_ok()
        && is_at(dir, path).unwrap_or(false)
        && std::fs::remove_dir_all(path).is_ok()
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        for attempt in 1..=REMOVAL_ATTEMPTS {
            match std::fs::remove_dir_all(&self.path) {
                Ok(()) => return,
                // Already gone: nothing to clean up and nothing to report.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
                Err(error) => {
                    if attempt == REMOVAL_ATTEMPTS {
                        tracing::warn!(
                            path = %self.path.display(),
                            %error,
                            "could not remove adapter scratch directory"
                        );
                    } else {
                        std::thread::sleep(REMOVAL_BACKOFF);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The guard's real job: a terminated adapter leaves its `_MEI*` unpack
    /// directory behind, and the whole tree must go when the guard drops.
    #[test]
    fn drop_removes_the_unpack_tree_a_killed_child_leaves_behind() {
        let root = {
            let dir = ScratchDir::new("unit").unwrap();
            let unpack = dir.path().join("_MEI00001234");
            std::fs::create_dir_all(&unpack).unwrap();
            std::fs::write(unpack.join("payload.bin"), [0u8; 4096]).unwrap();
            assert!(unpack.join("payload.bin").is_file());
            dir.path().to_path_buf()
        };
        assert!(!root.exists(), "scratch directory survived the guard");
    }

    #[test]
    fn concurrent_scratch_dirs_do_not_collide() {
        let first = ScratchDir::new("unit").unwrap();
        let second = ScratchDir::new("unit").unwrap();
        assert_ne!(first.path(), second.path());
        assert!(first.path().is_dir() && second.path().is_dir());
    }

    /// `apply` is the half that decides *where* the child unpacks. Read the
    /// environment the command would hand the child instead of trusting it.
    #[test]
    fn apply_points_every_temp_variable_at_the_scratch_dir() {
        let dir = ScratchDir::new("unit").unwrap();
        let mut command = crate::process::Command::new("probe");
        dir.apply(&mut command);
        let envs: Vec<(String, Option<std::ffi::OsString>)> = command
            .as_std_mut()
            .get_envs()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().to_ascii_uppercase(),
                    value.map(|v| v.to_os_string()),
                )
            })
            .collect();
        for key in TEMP_VARS {
            let found = envs
                .iter()
                .find(|(name, _)| name == key)
                .and_then(|(_, value)| value.as_deref());
            assert_eq!(
                found,
                Some(dir.path().as_os_str()),
                "{key} should point at the scratch dir"
            );
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn scratch_is_private_to_its_owner() {
    use std::os::unix::fs::PermissionsExt;
    let dir = ScratchDir::new("private").unwrap();
    assert_eq!(
        std::fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777,
        0o700
    );
}

/// Only what a dead process of this user's left for Claude goes, one that had
/// this process's pid among them: not a live one's (one that may not be
/// signalled), not one still held whatever its pid says, not another's of the
/// same shape, and no link, nor what it leads to.
#[cfg(all(test, unix))]
#[test]
fn a_sweep_takes_only_what_dead_processes_left() {
    let temp = tempfile::tempdir().unwrap();
    let gone = {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        child.wait().unwrap();
        child.id()
    };
    let made = |name: String| {
        let path = temp.path().join(name);
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("settings.json"), "key").unwrap();
        path
    };
    let dead = [
        made(format!("zeron-claude-settings-{gone}-0")),
        made(format!("zeron-claude-system-prompt-{gone}-12")),
        made(format!("zeron-claude-settings-{}-0", std::process::id())),
    ];
    let kept = [
        made("zeron-claude-settings-1-0".into()),
        made(format!("zeron-pi-mcp-{gone}-0")),
        made(format!("zeron-claude-{gone}-0")),
        made(format!("zeron-claude-settings-{gone}")),
        made(format!("zeron-claude-settings-{gone}-0x")),
        made("zeron-claude-settings-0-0".into()),
        made("zeron-claude-settings--1-0".into()),
        made("zeron-claude-settings-99999999999-0".into()),
        made("outside".into()),
    ];
    let held = [gone, std::process::id()].map(|pid| made(format!("zeron-claude-settings-{pid}-1")));
    let holding = held.each_ref().map(|path| match hold(path).unwrap() {
        Hold::Held(dir) => dir,
        other => panic!("{other:?}"),
    });
    let link = temp.path().join(format!("zeron-claude-settings-{gone}-2"));
    std::os::unix::fs::symlink(temp.path().join("outside"), &link).unwrap();
    let file = temp.path().join(format!("zeron-claude-settings-{gone}-3"));
    std::fs::write(&file, "a file").unwrap();

    assert_eq!(sweep_dead(temp.path()), dead.len());
    assert!(dead.iter().all(|path| !path.exists()));
    for path in kept.iter().chain(&held) {
        assert!(path.join("settings.json").exists(), "{}", path.display());
    }
    assert!(link.symlink_metadata().is_ok() && file.exists());
    drop(holding);
    assert_eq!(sweep_dead(temp.path()), 2, "once nothing holds them");
    assert!(held.iter().all(|path| !path.exists()));
    assert_eq!(sweep_dead(&temp.path().join("nowhere")), 0);
}

/// A directory in use is held, and let go of when its guard drops.
#[cfg(all(test, unix))]
#[test]
fn a_scratch_dir_is_held_while_it_is_in_use() {
    let dir = ScratchDir::new("claude-held").unwrap();
    let sweeps = open_dir(dir.path()).unwrap();
    assert_eq!(lock(&sweeps, libc::LOCK_EX).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    let path = dir.path().to_path_buf();
    drop(dir);
    assert!(!path.exists());
}

/// A directory a sweep had between its making and its holding is not taken
/// for held: while the sweep has it, once it is gone, and where another is
/// at its path since.
#[cfg(all(test, unix))]
#[test]
fn a_directory_a_sweep_had_first_is_not_held() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("zeron-claude-settings-1-0");
    std::fs::create_dir(&path).unwrap();
    let sweeps = open_dir(&path).unwrap();
    lock(&sweeps, libc::LOCK_EX).unwrap();
    assert!(matches!(hold(&path).unwrap(), Hold::Swept), "a sweep holds it");
    std::fs::remove_dir(&path).unwrap();
    drop(sweeps);
    assert!(matches!(hold(&path).unwrap(), Hold::Swept), "it is gone");
    std::fs::create_dir(&path).unwrap();
    assert!(matches!(hold(&path).unwrap(), Hold::Held(_)));
    // Never through a link, and that is an error, not a sweep's doing.
    let link = temp.path().join("link");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(hold(&link).is_err());
}

/// Sweeps that take every directory not yet held, as one in another container
/// would, never take one from under its guard.
#[cfg(all(test, unix))]
#[test]
fn no_sweep_takes_a_directory_from_under_its_guard() {
    use std::sync::atomic::AtomicBool;
    static DONE: AtomicBool = AtomicBool::new(false);
    let label = "claude-raced";
    let prefix = format!("zeron-{label}-{}-", std::process::id());
    let sweeper = std::thread::spawn(move || {
        let mut swept = 0;
        while !DONE.load(Ordering::Relaxed) {
            for entry in std::fs::read_dir(std::env::temp_dir()).unwrap().flatten() {
                if entry.file_name().to_str().is_some_and(|name| name.starts_with(&prefix))
                    && let Ok(dir) = open_dir(&entry.path())
                    && sweep(&dir, &entry.path())
                {
                    swept += 1;
                }
            }
        }
        swept
    });
    for _ in 0..500 {
        let dir = ScratchDir::new(label).unwrap();
        std::fs::write(dir.path().join("settings.json"), "key").unwrap();
        std::thread::yield_now();
        assert!(dir.path().join("settings.json").exists());
    }
    DONE.store(true, Ordering::Relaxed);
    let swept: usize = sweeper.join().unwrap();
    println!("{swept} taken before they were held");
}

/// A sweep that opened a directory another removed takes nothing that was
/// made by its name since, held or not.
#[cfg(all(test, unix))]
#[test]
fn a_sweep_never_takes_what_was_made_by_the_name_since() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("zeron-claude-settings-1-0");
    std::fs::create_dir(&path).unwrap();
    // One sweep opens it; another removes it.
    let late = open_dir(&path).unwrap();
    assert!(sweep(&open_dir(&path).unwrap(), &path));
    assert!(!sweep(&late, &path), "nothing is there");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("settings.json"), "key").unwrap();
    let held = hold(&path).unwrap();
    assert!(matches!(held, Hold::Held(_)));
    assert!(!sweep(&late, &path) && path.join("settings.json").exists());
    drop(held);
    assert!(!sweep(&late, &path) && path.join("settings.json").exists());
    assert!(sweep(&open_dir(&path).unwrap(), &path), "one that opened it itself");
}

/// Another directory is made where a sweep had one, but not for ever; and a
/// signal is no reason to go without a lock.
#[cfg(all(test, unix))]
#[test]
fn directories_swept_first_are_made_again_up_to_a_limit() {
    use std::cell::Cell;
    let temp = tempfile::tempdir().unwrap();
    let made = Cell::new(0);
    let make = || {
        made.set(made.get() + 1);
        let path = temp.path().join(made.get().to_string());
        std::fs::create_dir(&path).map(|()| path)
    };
    let (path, dir) = held(make, |path| if made.get() < 3 { Ok(Hold::Swept) } else { hold(path) }).unwrap();
    assert!(path.ends_with("3") && dir.is_some());

    made.set(100);
    assert!(held(make, |_| Ok(Hold::Swept)).is_err());
    assert_eq!(made.get(), 100 + MOST_SWEPT);

    made.set(200);
    assert!(held(make, |_| Err(std::io::ErrorKind::PermissionDenied.into())).is_err());
    assert!(made.get() == 201 && !temp.path().join("201").exists(), "what could not be held is not left");

    let calls = Cell::new(0);
    let interrupted = |then: fn() -> std::io::Result<()>| {
        calls.set(0);
        uninterrupted(|| {
            calls.set(calls.get() + 1);
            if calls.get() < 3 { Err(std::io::ErrorKind::Interrupted.into()) } else { then() }
        })
    };
    assert!(interrupted(|| Ok(())).is_ok() && calls.get() == 3);
    assert_eq!(interrupted(|| Err(std::io::ErrorKind::WouldBlock.into())).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}
