//! A private temp root for one managed adapter run.
//!
//! Archive-installed adapters ship as PyInstaller one-file bundles. The bundle
//! bootloader unpacks its payload (the Antigravity adapter unpacks ~1 GB) into
//! a fresh `_MEI<random>` directory under the child's temp root on every
//! launch, and removes that directory only when the bootloader process exits
//! normally. Adapters are reaped through `TerminateJobObject`, which skips that
//! path entirely, so the unpack directory outlives the run and accumulates on
//! disk — one gigabyte per Antigravity session.
//!
//! Pointing the child's temp variables at a directory this process owns moves
//! the payload somewhere it can delete itself once the job is gone. Removal is
//! retried briefly: the guard drops after the job is terminated, but the killed
//! processes may still be closing handles on the way out.
//!
//! A process that is killed drops nothing, and a Claude run's directory holds
//! its settings, with a key or a token in them. So the first one a process
//! makes for Claude has those of dead processes swept ([`sweep_dead`]; Unix).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Temp variables the child reads to pick its unpack location. `TMPDIR` is the
/// Unix name PyInstaller honors; `TEMP`/`TMP` are the Windows pair.
const TEMP_VARS: [&str; 3] = ["TEMP", "TMP", "TMPDIR"];

/// How long to keep retrying a removal the child is still holding open.
const REMOVAL_ATTEMPTS: u32 = 10;
const REMOVAL_BACKOFF: Duration = Duration::from_millis(50);

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

/// Owns one child's temp root and removes it on drop.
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
    /// Create a uniquely named temp root for a single child process. The label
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
        loop {
            let path = std::env::temp_dir().join(format!(
                "zeron-{label}-{}-{}",
                std::process::id(),
                NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed)
            ));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => {
                    return Ok(Self {
                        #[cfg(unix)]
                        _in_use: lock(&path, libc::LOCK_SH).ok(),
                        path,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Route the child's temp files into this directory.
    pub(crate) fn apply(&self, command: &mut crate::process::Command) {
        for key in TEMP_VARS {
            command.env(key, self.path());
        }
    }
}

/// The directory at `path`, never through a link, held under the lock `kind`;
/// an error where another holds one it cannot share. Closed on exec, so no
/// child holds it on.
#[cfg(unix)]
fn lock(path: &Path, kind: libc::c_int) -> std::io::Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    // SAFETY: a descriptor open for as long as the call.
    if unsafe { libc::flock(dir.as_raw_fd(), kind | libc::LOCK_NB) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(dir)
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
/// gone and which nothing holds ([`ScratchDir`]). How many were removed. A
/// pid given to another process since keeps its directory until that ends.
#[cfg(unix)]
fn sweep_dead(temp: &Path) -> usize {
    use std::os::unix::fs::MetadataExt;
    let Ok(entries) = std::fs::read_dir(temp) else {
        return 0;
    };
    // SAFETY: always succeeds.
    let me = unsafe { libc::geteuid() };
    let dead = |entry: &std::fs::DirEntry| {
        entry
            .file_name()
            .to_str()
            .and_then(pid_in)
            .is_some_and(is_dead)
    };
    entries
        .flatten()
        .filter(dead)
        .filter(|entry| {
            let path = entry.path();
            // Held until it is gone; what was opened is what is looked at.
            let Ok(held) = lock(&path, libc::LOCK_EX) else {
                return false;
            };
            held.metadata()
                .is_ok_and(|meta| meta.is_dir() && meta.uid() == me)
                && std::fs::remove_dir_all(&path).is_ok()
        })
        .count()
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

/// Only what a dead process of this user's left for Claude goes: not a live
/// one's (this process's, or one that may not be signalled), not one still
/// held whatever its pid says, not another's of the same shape, and no link,
/// nor what it leads to.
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
    ];
    let kept = [
        made(format!("zeron-claude-settings-{}-0", std::process::id())),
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
    let held = made(format!("zeron-claude-settings-{gone}-1"));
    let holding = lock(&held, libc::LOCK_SH).unwrap();
    let link = temp.path().join(format!("zeron-claude-settings-{gone}-2"));
    std::os::unix::fs::symlink(temp.path().join("outside"), &link).unwrap();
    let file = temp.path().join(format!("zeron-claude-settings-{gone}-3"));
    std::fs::write(&file, "a file").unwrap();

    assert_eq!(sweep_dead(temp.path()), dead.len());
    assert!(dead.iter().all(|path| !path.exists()));
    for path in kept.iter().chain([&held]) {
        assert!(path.join("settings.json").exists(), "{}", path.display());
    }
    assert!(link.symlink_metadata().is_ok() && file.exists());
    drop(holding);
    assert_eq!(sweep_dead(temp.path()), 1, "once nothing holds it");
    assert!(!held.exists());
    assert_eq!(sweep_dead(&temp.path().join("nowhere")), 0);
}

/// A directory in use is held, and let go of when its guard drops.
#[cfg(all(test, unix))]
#[test]
fn a_scratch_dir_is_held_while_it_is_in_use() {
    let dir = ScratchDir::new("claude-held").unwrap();
    assert!(lock(dir.path(), libc::LOCK_EX).is_err());
    let path = dir.path().to_path_buf();
    drop(dir);
    assert!(!path.exists());
}
