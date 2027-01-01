//! On macOS, a node its hub starts answers for itself.
//!
//! macOS charges a privacy question (Calendars, Automation, Full Disk
//! Access) to the responsible process, which a child takes from whatever
//! started it. A hub that runs as a service starts the node as a plain
//! child (launchd, `pill-watchdog`, `pill-hub`, `pill-node`), so macOS asked
//! for `pill-watchdog`: a name the person has never seen, with none of
//! `PillNode.app`'s words on why, and an entry in System Settings that
//! [`crate::os_alerts::host_app`] does not name. The coalition's workers,
//! launchd jobs of their own, were charged to Pill Node all along, so one
//! machine kept its grants under two names.
//!
//! So a node started by its hub starts itself once more, first thing in
//! `main`, disclaiming its parent: the same process (`POSIX_SPAWN_SETEXEC`:
//! its pid, parent, arguments and lifeline are as they were), now its own
//! responsible process, and so what it starts is its too. It is done at every
//! start, a responsible node's included: a restart on a new binary
//! ([`crate::update::exec`]) is a plain `exec`, which keeps the file macOS
//! holds responsible, by then renamed `.prev`.
//!
//! Only for the program an app is named for (`PillNode.app`'s `pill-node`).
//! In `Pill.app` the node is a helper and Pill the app to be asked for, as
//! it is; a bare `pill-node` has no app, and no reason text, to be asked
//! with.
//!
//! The attribute is the system's own but in no header (LLDB and Chromium use
//! it), so it is looked up as the node runs: where it is missing, or the
//! start fails, the node goes on as it was.

use std::path::Path;

/// Set to the node's pid for its second start alone, which takes it out
/// again: neither what the node starts nor its next binary sees it.
#[cfg(target_os = "macos")]
const DISCLAIMED_VAR: &str = "PILL_NODE_DISCLAIMED";

/// Whether `exe` is the program its app is named for (`CFBundleExecutable`),
/// the one macOS reads that app's name and reasons for.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_apps_program(exe: &Path) -> bool {
    use pill_files::app_bundle::{app_of, plist_string};
    let Some(contents) = app_of(exe).map(|app| app.join("Contents")) else { return false };
    let Ok(plist) = std::fs::read_to_string(contents.join("Info.plist")) else { return false };
    plist_string(&plist, "CFBundleExecutable").is_some_and(|name| exe == contents.join("MacOS").join(name))
}

/// Whether this is the second start, by the `DISCLAIMED_VAR` it was given:
/// one that names another process was inherited, and says nothing.
#[cfg(any(target_os = "macos", test))]
fn is_second_start(said: Option<&str>, pid: u32) -> bool {
    said.and_then(|said| said.parse().ok()) == Some(pid)
}

/// Makes this node its own responsible process, on macOS, where it is an
/// app's own program. Returns in the process that is (or that stays as it
/// was, the reason on standard error).
///
/// # Safety
///
/// No other thread may exist: it changes the environment. Standard input
/// must still be the lifeline's pipe, not yet taken
/// ([`crate::lifeline::take`]), or the second start has none.
pub unsafe fn answer_for_itself() {
    #[cfg(target_os = "macos")]
    {
        let said = std::env::var(DISCLAIMED_VAR).ok();
        // SAFETY: the caller's: no other thread exists.
        unsafe { std::env::remove_var(DISCLAIMED_VAR) };
        if is_second_start(said.as_deref(), std::process::id()) {
            return;
        }
        let Ok(exe) = std::env::current_exe().and_then(|exe| exe.canonicalize()) else { return };
        if !is_apps_program(&exe) {
            return;
        }
        // SAFETY: as above.
        unsafe { std::env::set_var(DISCLAIMED_VAR, std::process::id().to_string()) };
        // SAFETY: as above.
        let err = unsafe { macos::start_again_disclaimed(&exe) };
        // SAFETY: as above.
        unsafe { std::env::remove_var(DISCLAIMED_VAR) };
        eprintln!("pill-node: macOS will name what started this node, not its app, when it asks for a permission: {err}");
    }
}

/// For the tests alone: a stand-in hub made responsible for itself, as
/// launchd makes the service a real one runs in.
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub use macos::start_again_disclaimed;

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{CString, c_char, c_int};
    use std::io::{Error, ErrorKind};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;

    type SetDisclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, c_int) -> c_int;

    /// `posix_spawn`'s calls give their error, not `errno`.
    fn done(code: c_int) -> Result<(), Error> {
        if code == 0 { Ok(()) } else { Err(Error::from_raw_os_error(code)) }
    }

    /// Runs `exe` in this process's place, with its arguments, environment
    /// and open files, responsible for itself. Returns only if it could not.
    ///
    /// # Safety
    ///
    /// As [`super::answer_for_itself`]'s: no other thread may exist, or none
    /// that changes the environment. The system is handed the raw `environ`,
    /// which `std::env`'s own lock does not guard.
    pub unsafe fn start_again_disclaimed(exe: &Path) -> Error {
        // SAFETY: the caller's.
        match unsafe { start(exe) } {
            Ok(()) => Error::other("the system started it beside this process, not in its place"),
            Err(err) => err,
        }
    }

    /// # Safety
    ///
    /// As [`start_again_disclaimed`]'s.
    unsafe fn start(exe: &Path) -> Result<(), Error> {
        // SAFETY: looks a name up among the libraries already loaded.
        let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_spawnattrs_setdisclaim".as_ptr()) };
        if found.is_null() {
            return Err(Error::new(ErrorKind::Unsupported, "this macOS has no way to disclaim"));
        }
        // SAFETY: that name's function, as the system's own callers declare it.
        let set_disclaim = unsafe { std::mem::transmute::<*mut libc::c_void, SetDisclaim>(found) };
        let exe = CString::new(exe.as_os_str().as_bytes())?;
        let args = std::env::args_os().map(|arg| CString::new(arg.into_vec())).collect::<Result<Vec<_>, _>>()?;
        let mut argv: Vec<*mut c_char> = args.iter().map(|arg| arg.as_ptr().cast_mut()).collect();
        argv.push(std::ptr::null_mut());
        let mut attr: libc::posix_spawnattr_t = std::ptr::null_mut();
        // SAFETY: `attr` is made before it is used and ended after; every
        // pointer outlives the call, and `argv` ends with a null. Nothing
        // changes `environ` meanwhile: the caller's.
        unsafe {
            done(libc::posix_spawnattr_init(&mut attr))?;
            let started = done(libc::posix_spawnattr_setflags(&mut attr, libc::POSIX_SPAWN_SETEXEC as libc::c_short))
                .and_then(|()| done(set_disclaim(&mut attr, 1)))
                .and_then(|()| done(libc::posix_spawn(std::ptr::null_mut(), exe.as_ptr(), std::ptr::null(), &attr, argv.as_ptr(), *libc::_NSGetEnviron())));
            libc::posix_spawnattr_destroy(&mut attr);
            started
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_program_an_app_is_named_for_answers_for_itself() {
        let root = std::env::temp_dir().join(format!("pill-responsible-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let node_in = |app: &str, plist: Option<&str>| {
            let contents = root.join(app).join("Contents");
            std::fs::create_dir_all(contents.join("MacOS")).unwrap();
            if let Some(plist) = plist {
                std::fs::write(contents.join("Info.plist"), plist).unwrap();
            }
            contents.join("MacOS/pill-node")
        };
        let ours = include_str!("../../../packaging/macos-node/Info.plist");
        let node = node_in("PillNode.app", Some(ours));
        assert!(is_apps_program(&node), "PillNode.app is the node's own");
        assert!(!is_apps_program(&node.with_file_name("pill-shim")), "a helper in it is not its program");
        let desktop = "<dict><key>CFBundleExecutable</key><string>Pill</string><key>CFBundleName</key><string>Pill</string></dict>";
        assert!(!is_apps_program(&node_in("Pill.app", Some(desktop))), "in Pill.app the node is a helper: Pill is asked for");
        assert!(!is_apps_program(&node_in("Bare.app", None)), "an app that names no program");
        assert!(!is_apps_program(Path::new("/Users/ana/.local/bin/pill-node")), "a program in no app");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_second_start_is_known_by_its_own_pid() {
        assert!(is_second_start(Some("412"), 412));
        assert!(!is_second_start(None, 412), "a first start");
        assert!(!is_second_start(Some("411"), 412), "another process's, inherited");
        assert!(!is_second_start(Some(""), 412));
    }
}
