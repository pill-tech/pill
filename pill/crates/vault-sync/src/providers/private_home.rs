//! A folder of one call's own, for the files a manager's CLI keeps while it
//! runs (a vault copy, a session, a config with a token in it): made fresh,
//! read by this user alone, and deleted when the call ends or is dropped.
//! Bitwarden, Proton Pass and Dashlane each run in one.
//!
//! One left by a process that ended first (killed, or stopped while a delete
//! was still being tried again) is deleted by the next to start
//! ([`sweep_left_behind`]).

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

/// How often, and how many times, a folder that could not be deleted is
/// tried again: for 10 seconds.
const WIPE_AGAIN_EVERY: Duration = Duration::from_millis(100);
const WIPE_TRIES: u32 = 100;
/// How many folders that could not be deleted are named, at most.
const NOT_WIPED_NAMED: usize = 3;

/// What the adapters' folders start with, for the sweep: one not named here
/// is never swept.
const PREFIXES: [&str; 4] = ["pill-bw", "pill-bws", "pill-dcli", "pill-proton-pass"];
/// How many entries of the temporary folder a sweep looks at, at most.
const SWEEP_LOOKS: usize = 200_000;

/// The names of the folders this process made and has not let go of.
fn held_here() -> MutexGuard<'static, BTreeSet<String>> {
    static HELD: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The folder, `0700` on Unix and with an owner-only access list what is
/// made in it inherits on Windows, deleted with all in it when it goes.
pub(crate) struct PrivateHome {
    /// Whole: a CLI starts in another folder than this process's, so a
    /// relative one (`TMPDIR=tmp`) would be another place to it.
    pub(crate) path: PathBuf,
}

impl PrivateHome {
    /// A new folder in `root`, its name starting with `prefix`.
    pub(crate) fn new(root: &Path, prefix: &str) -> io::Result<PrivateHome> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::path::absolute(root)?;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        let mut tries = 8;
        loop {
            // Read back by [`maker_of`].
            let name = format!("{prefix}-{}-{nanos:x}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let path = root.join(&name);
            tries -= 1;
            // Before it is there, so a sweep never sees it unheld.
            held_here().insert(name.clone());
            let Err(err) = builder.create(&path) else {
                let home = PrivateHome { path };
                // Before anything is in it; where it cannot be had, there is
                // no home, and the folder goes.
                #[cfg(windows)]
                pill_platform::storage::windows::protect_dir(&home.path)?;
                return Ok(home);
            };
            held_here().remove(&name);
            // Never one already there.
            if err.kind() != io::ErrorKind::AlreadyExists || tries == 0 {
                return Err(err);
            }
        }
    }
}

impl Drop for PrivateHome {
    /// Windows deletes no file still open, and a CLI ended with a call that
    /// was dropped may hold one for a moment yet: tried again beside the
    /// caller, never holding it up.
    fn drop(&mut self) {
        if let Some(name) = self.path.file_name().and_then(|name| name.to_str()) {
            held_here().remove(name);
        }
        match wipe(&self.path) {
            Wipe::Gone => {}
            Wipe::Later => wipe_later(self.path.clone(), wipe, |wiping| std::thread::Builder::new().name("pill-home-wipe".into()).spawn(wiping).map(drop)),
            Wipe::Never => not_wiped(&[&self.path]),
        }
    }
}

/// How one try at deleting a folder went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wipe {
    Gone,
    /// Not yet: a file in it is still open, or still being written.
    Later,
    /// Refused, and trying again would not change that.
    Never,
}

/// Deletes `path` and all in it.
fn wipe(path: &Path) -> Wipe {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Wipe::Gone,
        Err(_) if matches!(path.try_exists(), Ok(false)) => Wipe::Gone,
        Err(err) if refused_for_good(err.kind()) => Wipe::Never,
        Err(_) => Wipe::Later,
    }
}

/// Whether a delete that failed so fails every time. Not a denial on Windows:
/// a program still ending, or a file already on its way out, answers one too.
fn refused_for_good(kind: io::ErrorKind) -> bool {
    kind == io::ErrorKind::ReadOnlyFilesystem || (cfg!(not(windows)) && kind == io::ErrorKind::PermissionDenied)
}

fn not_wiped(paths: &[impl AsRef<Path>]) {
    if let Some(said) = not_wiped_said(paths) {
        eprintln!("{said}");
    }
}

/// One line for all of `paths`, naming the first [`NOT_WIPED_NAMED`].
fn not_wiped_said(paths: &[impl AsRef<Path>]) -> Option<String> {
    let named: Vec<String> = paths.iter().take(NOT_WIPED_NAMED).map(|path| path.as_ref().display().to_string()).collect();
    let more = match paths.len().checked_sub(named.len())? {
        0 => String::new(),
        more => format!(" (+{more} more)"),
    };
    (!named.is_empty()).then(|| format!("pill: private folders of password manager CLIs could not be deleted: {}{more}", named.join(", ")))
}

/// Tries `wipe` on `path` again until it is gone or refused for good, on the
/// thread `start` starts. With no thread to be had, a task of the caller's runtime does it:
/// a drop runs on one of its workers, which must never sleep.
fn wipe_later(path: PathBuf, wipe: fn(&Path) -> Wipe, start: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>) {
    let on_thread = path.clone();
    let started = start(Box::new(move || {
        for _ in 0..WIPE_TRIES {
            std::thread::sleep(WIPE_AGAIN_EVERY);
            match wipe(&on_thread) {
                Wipe::Gone => return,
                Wipe::Later => {}
                Wipe::Never => break,
            }
        }
        not_wiped(&[&on_thread]);
    }));
    if started.is_ok() {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return not_wiped(&[&path]) };
    runtime.spawn(async move {
        for _ in 0..WIPE_TRIES {
            tokio::time::sleep(WIPE_AGAIN_EVERY).await;
            match wipe(&path) {
                Wipe::Gone => return,
                Wipe::Later => {}
                Wipe::Never => break,
            }
        }
        not_wiped(&[&path]);
    });
}

/// Deletes, once per process and on a thread of its own, the folders in the
/// temporary folder whose process has ended: for a hub or node to call as it
/// starts, which it never holds up.
pub fn sweep_left_behind() {
    static SWEPT: Once = Once::new();
    SWEPT.call_once(|| {
        let sweeping = || {
            let swept = sweep(&std::env::temp_dir(), pill_platform::process::os::exists, wipe);
            if swept > 0 {
                eprintln!("pill: deleted {swept} private folder(s) password manager CLIs of an earlier run left");
            }
        };
        if let Err(err) = std::thread::Builder::new().name("pill-home-sweep".into()).spawn(sweeping) {
            eprintln!("pill: private folders an earlier run left were not looked for: {err}");
        }
    });
}

/// The process that made the folder `name`, as [`PrivateHome::new`] named it;
/// none for any other name.
fn maker_of(name: &str) -> Option<u32> {
    let rest = PREFIXES.iter().find_map(|prefix| name.strip_prefix(prefix)?.strip_prefix('-'))?;
    let mut parts = rest.split('-');
    let (pid, nanos, n) = (parts.next()?, parts.next()?, parts.next()?);
    // As `{}` and `{:x}` write a number: never with a zero before it.
    let plain = |text: &str| text == "0" || (!text.is_empty() && !text.starts_with('0'));
    let number = |text: &str| plain(text) && text.bytes().all(|b| b.is_ascii_digit());
    let hex = plain(nanos) && nanos.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if parts.next().is_some() || !number(pid) || !number(n) || !hex {
        return None;
    }
    // One no system gives would read as ended.
    pid.parse::<i32>().ok().filter(|pid| *pid > 0).map(i32::unsigned_abs)
}

/// Whether `entry` is a folder itself (never a link or junction to one) that
/// this user made: in a `/tmp` or `C:\Windows\Temp` all share, another user's
/// is theirs to sweep. On Unix by its owner and mode ([`made_by`]); on Windows
/// by its owner alone, since [`PrivateHome::new`] sets the access list only
/// once the folder is there, and one left in between is this user's too.
fn is_private_folder(entry: &std::fs::DirEntry) -> bool {
    // Of the entry, not of what it links to.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        entry.metadata().is_ok_and(|meta| meta.is_dir() && made_by(pill_platform::storage::effective_uid(), meta.uid(), meta.mode()))
    }
    #[cfg(windows)]
    {
        pill_platform::storage::windows::is_own_dir(&entry.path()).unwrap_or(false)
    }
    #[cfg(not(any(unix, windows)))]
    {
        entry.metadata().is_ok_and(|meta| meta.is_dir())
    }
}

/// Whether a folder owned by `owner` with `mode` is one [`PrivateHome::new`]
/// made as the user `me`: owned by them, whoever they are (root too), and
/// closed to all others.
#[cfg(unix)]
fn made_by(me: u32, owner: u32, mode: u32) -> bool {
    owner == me && mode & 0o077 == 0
}

/// Deletes the folders in `root` whose maker is not `running`: how many went.
/// A name is never used twice, so once its maker has ended nobody comes back
/// to it, whoever has that process id later.
fn sweep(root: &Path, running: impl Fn(u32) -> bool, wipe: impl Fn(&Path) -> Wipe) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else { return 0 };
    let mut left = Vec::new();
    for entry in entries.take(SWEEP_LOOKS).filter_map(Result::ok) {
        let name = entry.file_name();
        let Some((name, maker)) = name.to_str().and_then(|name| Some((name, maker_of(name)?))) else { continue };
        // Its own id says nothing by itself: a hub in a container is the
        // same process id at every start.
        let in_use = if maker == std::process::id() { held_here().contains(name) } else { running(maker) };
        if !in_use && is_private_folder(&entry) {
            left.push(entry.path());
        }
    }
    let found = left.len();
    let mut refused = Vec::new();
    for again in 0..=WIPE_TRIES {
        if again > 0 {
            std::thread::sleep(WIPE_AGAIN_EVERY);
        }
        left.retain(|path| match wipe(path) {
            Wipe::Gone => false,
            Wipe::Later => true,
            Wipe::Never => {
                refused.push(path.clone());
                false
            }
        });
        if left.is_empty() {
            break;
        }
    }
    refused.append(&mut left);
    not_wiped(&refused);
    found - refused.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn home() -> PrivateHome {
        PrivateHome::new(&std::env::temp_dir(), "pill-home-test").unwrap()
    }

    /// [`wipe`], put off while the folder holds a file named `held`: a file
    /// still open on Windows, on every OS.
    fn wiped_once_let_go(path: &Path) -> Wipe {
        if path.join("held").exists() {
            return Wipe::Later;
        }
        wipe(path)
    }

    /// A folder for [`wiped_once_let_go`], which nothing else deletes.
    fn held() -> PathBuf {
        let home = home();
        std::fs::write(home.path.join("held"), b"x").unwrap();
        let path = home.path.clone();
        std::mem::forget(home);
        path
    }

    fn no_thread(_: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        Err(io::ErrorKind::WouldBlock.into())
    }

    #[test]
    fn a_home_is_private_its_own_and_goes_with_all_in_it() {
        let (one, other) = (home(), home());
        assert_ne!(one.path, other.path);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&one.path).unwrap().permissions().mode() & 0o777, 0o700);
        }
        std::fs::create_dir(one.path.join("state")).unwrap();
        std::fs::write(one.path.join("state").join("vault.db"), b"x").unwrap();
        #[cfg(windows)]
        for inside in [one.path.clone(), one.path.join("state").join("vault.db")] {
            pill_platform::storage::windows::check_owner_only(&inside, "a private folder").unwrap();
        }
        let path = one.path.clone();
        drop(one);
        assert!(!path.exists() && other.path.is_dir());
        assert!(PrivateHome::new(&other.path.join("missing"), "pill-home-test").is_err());
    }

    #[test]
    fn a_home_in_a_relative_folder_is_named_whole() {
        let _alone = crate::cli::WORKING_FOLDER.blocking_lock();
        let home = PrivateHome::new(Path::new("."), "pill-home-test-relative").unwrap();
        assert!(home.path.is_absolute() && home.path.is_dir(), "{:?}", home.path);
    }

    /// One whose vault copy is still open as its call ends (a CLI on its way
    /// out) is deleted once it is let go, its caller not held up.
    #[cfg(windows)]
    #[test]
    fn a_home_still_open_is_deleted_once_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let home = home();
        let path = home.path.clone();
        std::fs::create_dir(path.join("dashlane-cli")).unwrap();
        // Shared with nobody, as a database being written is.
        let open = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(path.join("dashlane-cli").join("userdata.db")).unwrap();
        let began = Instant::now();
        drop(home);
        assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
        assert!(path.exists(), "still open: not deleted yet");
        drop(open);
        while path.exists() {
            assert!(began.elapsed() < Duration::from_secs(8), "never deleted");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// `program`, started in a folder no test deletes: this process's own may
    /// be another test's for a moment, and Windows deletes none in use.
    fn beside(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
        let mut command = std::process::Command::new(program);
        command.current_dir(std::env::temp_dir());
        command
    }

    /// The id of a process that has ended.
    fn ended() -> u32 {
        let mut child = beside(std::env::current_exe().unwrap()).arg("--list").stdout(std::process::Stdio::null()).spawn().unwrap();
        child.wait().unwrap();
        child.id()
    }

    fn make(path: &Path) {
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(path).unwrap();
        std::fs::write(path.join("vault.db"), b"x").unwrap();
    }

    #[test]
    fn a_folder_is_known_by_the_whole_of_its_name() {
        for prefix in PREFIXES {
            let home = PrivateHome::new(&std::env::temp_dir(), prefix).unwrap();
            assert_eq!(maker_of(home.path.file_name().unwrap().to_str().unwrap()), Some(std::process::id()), "{prefix}");
        }
        assert_eq!(maker_of("pill-bws-41-18c3f0-7"), Some(41));
        for other in [
            "pill-bw", "pill-bw-", "pill-bw-41", "pill-bw-41-18c3f0", "pill-bw-41-18c3f0-7-1", "pill-bw-41-18c3f0-7.bak", "pill-bw-41-18C3F0-7", "pill-bw-41-xyz-7", "pill-bw--41-18c3f0-7", "pill-bw-+41-18c3f0-7", "pill-bw-0-18c3f0-7",
            "pill-bw-4294967295-18c3f0-7", "pill-bw-test-urls-41", "pill-home-test-41-18c3f0-7", "pill-dcli41-18c3f0-7", "my-pill-bw-41-18c3f0-7", "bw-41-18c3f0-7",
            "pill-bw-041-18c3f0-7", "pill-bw-41-018c3f0-7", "pill-bw-41-18c3f0-07", "pill-bw-41-18c3f0-00",
        ] {
            assert_eq!(maker_of(other), None, "{other}");
        }
    }

    /// Of all that is in the temporary folder, a sweep deletes the folders
    /// whose process has ended, whole, and nothing else.
    #[test]
    fn a_sweep_deletes_only_what_an_ended_process_left() {
        let root = home();
        let (gone, here) = (ended(), std::process::id());
        let mut parent = beside(if cfg!(windows) { "cmd" } else { "cat" }).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        // This process's own id from an earlier start (a container's), and
        // each adapter's folder of one that has ended.
        let mut left: Vec<PathBuf> = PREFIXES.iter().map(|prefix| root.path.join(format!("{prefix}-{gone}-18c3f0-0"))).collect();
        left.push(root.path.join(format!("pill-bw-{here}-1-0")));
        let mut kept = vec![root.path.join(format!("pill-bw-{}-18c3f0-0", parent.id())), root.path.join(format!("pill-bw-test-{gone}")), root.path.join(format!("other-{gone}-18c3f0-0"))];
        for path in left.iter().chain(&kept) {
            make(path);
        }
        let live = PrivateHome::new(&root.path, "pill-dcli").unwrap();
        kept.push(live.path.clone());
        // A file by such a name; on Unix a link to a folder, and a folder
        // others may read, which none was made as.
        let file = root.path.join(format!("pill-bw-{gone}-18c3f0-1"));
        std::fs::write(&file, b"x").unwrap();
        kept.push(file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let elsewhere = root.path.join("elsewhere");
            make(&elsewhere);
            let link = root.path.join(format!("pill-bw-{gone}-18c3f0-2"));
            std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
            // And one inside a folder that goes: never followed.
            std::os::unix::fs::symlink(&elsewhere, left[0].join("link")).unwrap();
            let open = root.path.join(format!("pill-bw-{gone}-18c3f0-3"));
            make(&open);
            std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
            kept.extend([elsewhere.join("vault.db"), link, open]);
        }
        let swept = sweep(&root.path, pill_platform::process::os::exists, wipe);
        parent.kill().unwrap();
        parent.wait().unwrap();
        assert_eq!(swept, left.len());
        for path in &left {
            assert!(!path.exists(), "left: {path:?}");
        }
        for path in &kept {
            assert!(path.symlink_metadata().is_ok(), "deleted: {path:?}");
        }
        drop(live);
        assert_eq!(sweep(&root.path.join("missing"), |_| false, wipe), 0);
    }

    /// `link` made a junction to the folder `target` (no privilege needed,
    /// unlike a symbolic link); whether it was. Wine makes none before 10.
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) -> bool {
        let made = beside("cmd").args(["/D", "/C", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
        let there = made.status.success() && std::fs::symlink_metadata(link).is_ok_and(|meta| meta.file_type().is_symlink());
        // Wine tells what it runs so in its environment.
        let wine = std::env::vars_os().any(|(name, _)| name.to_string_lossy().starts_with("WINE"));
        assert!(there || wine, "Windows makes junctions: {made:?}");
        there
    }

    /// A junction by such a name is not a folder of ours, and one inside a
    /// folder that goes is taken away itself: what either leads to stays.
    #[cfg(windows)]
    #[test]
    fn a_sweep_never_follows_a_junction() {
        let root = home();
        let gone = ended();
        let (elsewhere, left) = (root.path.join("elsewhere"), root.path.join(format!("pill-bw-{gone}-18c3f0-0")));
        make(&elsewhere);
        make(&left);
        let link = root.path.join(format!("pill-bw-{gone}-18c3f0-1"));
        if !junction(&link, &elsewhere) || !junction(&left.join("link"), &elsewhere) {
            eprintln!("skipped: this Wine makes no junction");
            return;
        }
        assert_eq!(sweep(&root.path, |_| false, wipe), 1);
        assert!(!left.exists());
        assert!(link.symlink_metadata().is_ok(), "the junction is not ours to delete");
        assert_eq!(std::fs::read(elsewhere.join("vault.db")).unwrap(), b"x");
    }

    /// Another user's folder is never this one's to delete, root's sweep
    /// included, nor is one of its own that others may enter.
    #[cfg(unix)]
    #[test]
    fn a_folder_of_another_user_is_never_swept() {
        assert!(made_by(501, 501, 0o40700) && made_by(0, 0, 0o40700));
        for (me, owner, mode) in [(501, 502, 0o40700), (0, 501, 0o40700), (501, 0, 0o40700), (501, 501, 0o40750), (501, 501, 0o40701), (0, 501, 0o40755)] {
            assert!(!made_by(me, owner, mode), "{me}, {owner}, {mode:o}");
        }
        // As read from the disk; given away, as only root may.
        let root = home();
        let path = root.path.join(format!("pill-bw-{}-18c3f0-0", ended()));
        make(&path);
        let taken = || is_private_folder(&std::fs::read_dir(&root.path).unwrap().next().unwrap().unwrap());
        assert!(taken());
        let me = pill_platform::storage::effective_uid();
        if me == 0 {
            std::os::unix::fs::chown(&path, Some(501), None).unwrap();
            assert!(!taken());
            assert_eq!(sweep(&root.path, |_| false, wipe), 0);
            assert!(path.is_dir());
        }
    }

    #[test]
    fn only_a_refusal_that_lasts_is_for_good() {
        use io::ErrorKind::*;
        assert!(refused_for_good(ReadOnlyFilesystem));
        assert_eq!(refused_for_good(PermissionDenied), cfg!(not(windows)), "Windows denies what is only still ending");
        for passing in [DirectoryNotEmpty, ResourceBusy, Interrupted, NotFound, Other] {
            assert!(!refused_for_good(passing), "{passing:?}");
        }
    }

    /// A sweep tries what is refused for good once, and does not wait for
    /// it; what is only in use it tries again.
    #[test]
    fn a_sweep_gives_up_at_once_on_what_is_refused_for_good() {
        let root = home();
        let gone = ended();
        let [refused, busy, plain] = [0, 1, 2].map(|n| root.path.join(format!("pill-bws-{gone}-18c3f0-{n}")));
        for path in [&refused, &busy, &plain] {
            make(path);
        }
        let tries = std::cell::RefCell::new(Vec::new());
        let count = |path: &Path| tries.borrow().iter().filter(|tried| *tried == path).count();
        let swept = sweep(&root.path, |_| false, |path| {
            tries.borrow_mut().push(path.to_owned());
            if path == refused {
                Wipe::Never
            } else if path == busy && count(path) < 3 {
                Wipe::Later
            } else {
                wipe(path)
            }
        });
        assert_eq!((swept, count(&refused), count(&busy), count(&plain)), (2, 1, 3, 1));
        assert!(refused.is_dir() && !busy.exists() && !plain.exists());
        // Nothing but refusals: no wait at all.
        let began = Instant::now();
        assert_eq!(sweep(&root.path, |_| false, |_| Wipe::Never), 0);
        assert!(began.elapsed() < WIPE_AGAIN_EVERY, "{:?}", began.elapsed());
    }

    #[test]
    fn a_delete_refused_for_good_is_not_tried_again() {
        static TRIES: AtomicU64 = AtomicU64::new(0);
        fn never(_: &Path) -> Wipe {
            TRIES.fetch_add(1, Ordering::Relaxed);
            Wipe::Never
        }
        // Its thread's work done here, so it is over once this returns.
        wipe_later("refused".into(), never, |wiping| {
            wiping();
            Ok(())
        });
        assert_eq!(TRIES.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn what_could_not_be_deleted_is_told_in_one_line() {
        let paths: Vec<PathBuf> = (0..5).map(|n| format!("pill-bw-{n}").into()).collect();
        assert_eq!(not_wiped_said(&paths[..0]), None);
        let three = not_wiped_said(&paths[..3]).unwrap();
        assert!(three.ends_with(": pill-bw-0, pill-bw-1, pill-bw-2"), "{three}");
        let five = not_wiped_said(&paths).unwrap();
        assert!(five.ends_with(": pill-bw-0, pill-bw-1, pill-bw-2 (+2 more)") && !five.contains('\n'), "{five}");
    }

    #[test]
    fn a_thread_tries_again_until_it_is_let_go() {
        let path = held();
        wipe_later(path.clone(), wiped_once_let_go, |wiping| std::thread::Builder::new().spawn(wiping).map(drop));
        std::thread::sleep(WIPE_AGAIN_EVERY * 3);
        assert!(path.exists(), "still held");
        std::fs::remove_file(path.join("held")).unwrap();
        let began = Instant::now();
        while path.exists() {
            assert!(began.elapsed() < Duration::from_secs(8), "never deleted");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// With no thread to be had, the runtime's one worker is not slept on:
    /// this test runs on it, and goes on at once.
    #[tokio::test]
    async fn with_no_thread_the_runtime_tries_again_and_its_worker_never_sleeps() {
        let path = held();
        let began = Instant::now();
        wipe_later(path.clone(), wiped_once_let_go, no_thread);
        assert!(began.elapsed() < WIPE_AGAIN_EVERY, "{:?}", began.elapsed());
        tokio::time::sleep(WIPE_AGAIN_EVERY * 3).await;
        assert!(path.exists(), "still held");
        std::fs::remove_file(path.join("held")).unwrap();
        while path.exists() {
            assert!(began.elapsed() < Duration::from_secs(8), "never deleted");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[test]
    fn with_no_thread_and_no_runtime_the_caller_is_still_not_held_up() {
        let path = held();
        let began = Instant::now();
        wipe_later(path.clone(), wiped_once_let_go, no_thread);
        assert!(began.elapsed() < WIPE_AGAIN_EVERY, "{:?}", began.elapsed());
        std::fs::remove_dir_all(&path).unwrap();
    }
}
