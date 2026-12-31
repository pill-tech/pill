//! Programs the tests write and then run, themselves among them.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::hub::Programs;

/// Writes a program at `path`, through a process of its own: this one never
/// has it open to write, so no program another test starts meanwhile holds
/// it open too and keeps it "busy" to run (`ETXTBSY`).
pub fn write_program(path: &Path, text: &str) {
    let mut writer = Command::new("/bin/sh").args(["-c", "cat >\"$1\" && chmod 755 \"$1\"", "sh"]).arg(path).stdin(Stdio::piped()).spawn().unwrap();
    writer.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    assert!(writer.wait().unwrap().success(), "{}", path.display());
}

/// A hub that never comes up, and drains for a moment when it is told to
/// stop: `run` is written with its process id as it starts, `drained` as it
/// ends, `made` as its `init`, which takes `init_s`, does.
pub fn slow_hub(name: &str, init_s: &str) -> (PathBuf, Programs) {
    let dir = std::env::temp_dir().join(format!("pill-desktop-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = r#"#!/bin/sh
cd '@DIR@' || exit 9
if [ "$1" = init ]; then : >making; sleep @INIT@; : >made; exit 0; fi
trap 'sleep 0.3; : >drained; exit 0' TERM
echo $$ >run.tmp && mv run.tmp run
while :; do sleep 0.05; done
"#;
    write_program(&dir.join("pill-hub"), &text.replace("@DIR@", &dir.display().to_string()).replace("@INIT@", init_s));
    let programs = Programs::in_dir(&dir);
    (dir, programs)
}

/// Sets the `quitting` of a start on another thread once dropped, by a panic
/// too: the scope that waits for that thread then ends at once, not after
/// [`crate::hub::START_FOR`].
pub struct QuitsOnDrop<'a>(pub &'a AtomicBool);

impl Drop for QuitsOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// What `path` says once it is there.
pub fn wait_for(path: &Path) -> String {
    let until = Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(Instant::now() < until, "no {}", path.display());
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::read_to_string(path).unwrap()
}

/// Whether a process still has `path` open to write, so that running it now is
/// refused (`ETXTBSY`): the kernel gives no lease to read a file that one has.
#[cfg(target_os = "linux")]
pub fn open_to_write(path: &Path) -> bool {
    use std::os::fd::AsRawFd;
    let file = std::fs::File::open(path).unwrap();
    // SAFETY: it only asks for a lease on a descriptor that is open here, or gives it up.
    let lease = |kind: libc::c_int| unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLEASE, kind) };
    if lease(libc::F_RDLCK) == 0 {
        // At once: a program started meanwhile shares it, and a file written under a lease is a signal to this process.
        assert_eq!(lease(libc::F_UNLCK), 0);
        return false;
    }
    let err = std::io::Error::last_os_error();
    assert_eq!(err.raw_os_error(), Some(libc::EAGAIN), "{}: {err}", path.display());
    true
}

/// A program planted at `path`: it notes that it was run, by its name in
/// `ran`, and is then the system's own of that name, so what started it goes on.
#[cfg(target_os = "linux")]
pub fn plant_program(path: &Path, ran: &Path) {
    let name = path.file_name().unwrap().to_str().unwrap();
    write_program(path, &format!("#!/bin/sh\n: >'{}/{name}'\nPATH=/usr/bin:/bin\nexec {name} \"$@\"\n", ran.display()));
}

/// Plants a C library in `folder` that nothing can start with, once it has shown
/// that a shell standing there does take it, by each way `LD_LIBRARY_PATH` has
/// to name the folder a program stands in.
#[cfg(target_os = "linux")]
pub fn plant_libc(folder: &Path) {
    std::fs::write(folder.join("libc.so.6"), "no library").unwrap();
    let beside = Path::new("..").join(folder.file_name().unwrap());
    for libraries in [Path::new("."), Path::new(":"), &beside] {
        let starts = |from: &Path| Command::new("/bin/sh").args(["-c", ":"]).env("LD_LIBRARY_PATH", libraries).current_dir(from).output().unwrap().status.success();
        assert!(!starts(folder) && starts(Path::new("/")), "what this is for: {libraries:?}");
    }
}

/// In a test [`again_in_mount`] runs: the person's own `LD_LIBRARY_PATH`, as
/// what Pill starts has it, with nothing of `mount`.
#[cfg(target_os = "linux")]
pub fn own_libraries(mount: &Path) -> String {
    let all = std::env::var("LD_LIBRARY_PATH").unwrap();
    all.strip_prefix(&format!("{}/usr/lib/:", mount.display())).unwrap_or(&all).to_owned()
}

/// In a test [`again_in_mount`] runs: the mount.
#[cfg(target_os = "linux")]
pub fn in_mount() -> Option<std::path::PathBuf> {
    std::env::var_os(MOUNT).map(Into::into)
}

#[cfg(target_os = "linux")]
const MOUNT: &str = "PILL_TEST_MOUNT";

/// Runs the test `name` of `module` (its `module_path!`) again, in a process of
/// its own that is as Pill in an AppImage mounted at `mount`: started from in
/// there, with what `AppRun` leaves and `vars` over it. So what it starts goes
/// by its real variables and its real `current_exe`.
#[cfg(target_os = "linux")]
pub fn again_in_mount(mount: &Path, module: &str, name: &str, vars: &[(&str, String)]) {
    let exe = mount.join("usr/bin/pill-desktop");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    // Put there by a program of its own, as in `write_program`.
    let put = "[ -e \"$2\" ] || ln \"$1\" \"$2\" 2>/dev/null || cp \"$1\" \"$2\"";
    assert!(Command::new("/bin/sh").args(["-c", put, "sh"]).args([&std::env::current_exe().unwrap(), &exe]).status().unwrap().success());
    let (_, module) = module.split_once("::").unwrap();
    let m = mount.display();
    let out = Command::new(&exe)
        .args(["--exact", &format!("{module}::{name}"), "--nocapture"])
        .env(MOUNT, mount)
        .env("APPDIR", mount)
        .env("APPIMAGE", "/home/a/Pill.AppImage")
        .env("ARGV0", "Pill.AppImage")
        .env("OWD", "/home/a")
        .env("PATH", format!("{m}/usr/bin/:{m}/usr/sbin/:/usr/local/bin:/usr/bin:/bin"))
        .env("LD_LIBRARY_PATH", format!("{m}/usr/lib/:{m}/usr/lib/x86_64-linux-gnu/:"))
        .envs(vars.iter().map(|(name, value)| (name, value)))
        .output()
        .unwrap();
    assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"), "{out:?}");
}
