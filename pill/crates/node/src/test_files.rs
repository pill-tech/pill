//! Files the crate's own tests write and then run, files and folders whose
//! times they set, and the source files they read.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

/// Writes an executable (mode 755) through a child of its own, never
/// through a descriptor of this process. Tests run in parallel threads:
/// another test's child forked in the moment a file is open here for
/// writing holds that descriptor until it execs, and running the file
/// meanwhile fails with `ETXTBSY` ("Text file busy"). The child that
/// writes it forks nothing while it does.
pub(crate) fn write_executable(path: &Path, body: impl AsRef<[u8]>) {
    let mut writer = Command::new("/bin/sh").args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(path).stdin(Stdio::piped()).spawn().unwrap();
    writer.stdin.take().unwrap().write_all(body.as_ref()).unwrap();
    assert!(writer.wait().unwrap().success(), "{} was not written", path.display());
}

/// A file or folder of the source, by its path from this crate's folder: the
/// one `CARGO_MANIFEST_DIR` names as the test runs (cargo and nextest both set
/// it), else the one it was built in. A test built on one machine and run on
/// another, as a Windows one cross-built on Linux is, finds the source sent
/// along with it only by the first.
pub(crate) fn source(at: &str) -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from).join(at)
}

/// A program that every relative `PATH` entry leads to (it is in this
/// process's own folder, and in a folder there), and in one absolute folder
/// ([`Planted::good`]). All taken away when dropped.
pub(crate) struct Planted {
    /// What it is run as, a name of its own.
    pub(crate) command: String,
    /// Its file's name: the command, with `.exe` on Windows.
    pub(crate) file: String,
    here: PathBuf,
    folder: PathBuf,
    good: PathBuf,
}

impl Planted {
    pub(crate) fn new() -> Planted {
        let command = format!("pill-planted-{}", uuid::Uuid::new_v4().simple());
        let file = format!("{command}{}", std::env::consts::EXE_SUFFIX);
        let cwd = std::env::current_dir().unwrap();
        let planted = Planted { here: cwd.join(&file), folder: cwd.join(format!("{command}-bin")), good: std::env::temp_dir().join(format!("{command}-good")), command, file };
        std::fs::create_dir_all(&planted.folder).unwrap();
        std::fs::create_dir_all(&planted.good).unwrap();
        for at in [planted.here.clone(), planted.folder.join(&planted.file), planted.good.join(&planted.file)] {
            std::fs::write(&at, b"x").unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(&at, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        planted
    }

    /// The absolute folder it is in.
    pub(crate) fn good(&self) -> &Path {
        &self.good
    }

    /// A `PATH` of every kind of relative entry (empty, `.`, `folder`,
    /// `./folder`; on Windows `C:`, `C:folder` and `\folder` too), then `last`.
    pub(crate) fn path(&self, last: Option<&Path>) -> std::ffi::OsString {
        let name = Path::new(self.folder.file_name().unwrap());
        let mut entries = vec![PathBuf::new(), PathBuf::from("."), name.to_owned(), Path::new(".").join(name)];
        if cfg!(windows) {
            let drive = self.folder.components().next().unwrap().as_os_str();
            let mut in_folder = drive.to_owned();
            in_folder.push(name);
            entries.extend([PathBuf::from(drive), PathBuf::from(in_folder), self.folder.components().skip(1).collect()]);
        }
        for entry in &entries {
            assert!(!entry.is_absolute() && entry.join(&self.file).is_file(), "{entry:?}");
        }
        std::env::join_paths(entries.iter().map(PathBuf::as_path).chain(last)).unwrap()
    }
}

impl Drop for Planted {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.here);
        let _ = std::fs::remove_dir_all(&self.folder);
        let _ = std::fs::remove_dir_all(&self.good);
    }
}

/// Folders in one another in `top`, made with it, a file in the last: more than
/// a call for each could take away on [`on_a_workers_stack`]. Each is made in the
/// one before it held open, as no path is as long.
pub(crate) fn very_deep(top: &Path) {
    use pill_platform::sealed_root::at;
    std::fs::create_dir_all(top).unwrap();
    let mut here = at::open_path(top).unwrap();
    for _ in 0..12_500 {
        at::make_dir(&here, "d".as_ref(), 0o755).unwrap();
        here = at::open_dir(&here, "d".as_ref()).unwrap();
    }
    drop(at::open_file(&here, "leaf".as_ref(), at::OpenFile::create_new(0o600)).unwrap());
}

/// `work` on a stack as large as a worker thread's of the node.
pub(crate) fn on_a_workers_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(work).unwrap().join().unwrap()
}

/// Whether this process follows no junction an ordinary person made (error
/// 448, `ERROR_UNTRUSTED_MOUNT_POINT`): Windows' redirection guard, which
/// `sshd` turns on for all it starts. Git is run through such junctions
/// ([`pill_git_confine`]) and can read no repository then, so a test of what
/// it does there proves nothing, and says that it was skipped.
pub(crate) fn guarded() -> bool {
    #[cfg(windows)]
    {
        let dir = std::env::temp_dir().join(format!("pill-guard-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("to")).unwrap();
        let made = Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(dir.join("link")).arg(dir.join("to")).output().unwrap();
        assert!(made.status.success(), "mklink /J: {made:?}");
        let followed = std::fs::metadata(dir.join("link"));
        let _ = std::fs::remove_dir_all(&dir);
        match followed {
            Ok(_) => false,
            Err(err) if err.raw_os_error() == Some(448) => {
                let test = std::thread::current().name().unwrap_or("a test").to_owned();
                eprintln!("SKIPPED {test}: this process follows no junction (error 448): run it from the desktop or a scheduled task, not over SSH");
                true
            }
            Err(err) => panic!("a junction could not be followed: {err}"),
        }
    }
    #[cfg(not(windows))]
    false
}

/// Sets when a file was last changed. `File::open` alone cannot on
/// Windows: times are set only through a handle with
/// `FILE_WRITE_ATTRIBUTES`, which one opened to read lacks.
pub(crate) fn set_file_modified(file: &Path, at: SystemTime) {
    set_modified(file, at, 0);
}

/// Sets when a folder was last changed: as [`set_file_modified`], and on
/// Windows a folder opens only with `FILE_FLAG_BACKUP_SEMANTICS`.
pub(crate) fn set_dir_modified(dir: &Path, at: SystemTime) {
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    set_modified(dir, at, FILE_FLAG_BACKUP_SEMANTICS);
}

/// Sets the time of what is at `path`, opened on Windows with `flags`.
#[cfg_attr(not(windows), allow(unused_variables))]
fn set_modified(path: &Path, at: SystemTime, flags: u32) {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        options.access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(flags);
    }
    options.open(path).and_then(|open| open.set_modified(at)).unwrap_or_else(|err| panic!("{}'s time was not set: {err}", path.display()));
}

/// Whether a process is a zombie: ended, not yet reaped by its parent (or
/// being reaped).
#[cfg(unix)]
fn zombie(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with(['Z', 'X'])))
}

/// Whether a process ends within a few seconds: gone, or ended and
/// waiting to be reaped (an orphan's reaper may be slow, or none).
#[cfg(unix)]
pub(crate) fn ends(pid: i32) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        // SAFETY: signal 0 only asks whether the process is there.
        if unsafe { libc::kill(pid, 0) } != 0 || zombie(pid) {
            return true;
        }
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
