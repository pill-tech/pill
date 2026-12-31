//! Where the bundled `cua-driver` is, the host app the node runs under, and
//! where the embedded daemon's private socket goes.
//!
//! The driver is first-party and found only in Pill's own private folders,
//! never on `PATH`: a computer-use driver someone put on the path (or the
//! person's own `cua-driver`) would be handed the desktop with every
//! approval bypassed.

use std::path::{Path, PathBuf};

/// A test's or a developer's driver: when set, the only one looked at.
pub const BIN_VAR: &str = "PILL_CUA_DRIVER_BIN";
/// The host bundle id, when the launcher knows it better than the node.
pub const HOST_BUNDLE_VAR: &str = "PILL_HOST_BUNDLE_ID";

/// A regular file there, never a link: a link could hand the desktop to
/// a driver outside Pill's folders (the person's own `cua-driver`, another
/// app's).
fn is_own_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

/// Where the driver is looked for, in order, given the environment and the
/// node's own program (its real path: [`find_driver`] resolves links):
/// 0. `PILL_CUA_DRIVER_BIN`, when set (then nothing else is looked at);
/// 1. `<exe_dir>/../Helpers/` — macOS `Pill.app` / `PillNode.app`;
/// 2. `<exe_dir>/../share/pill/cua/` — the CLI tarball, `install.sh`,
///    `install.ps1`;
/// 3. `<exe_dir>/../lib/pill/` — Linux packages (`/usr/bin/pill-node`,
///    `/usr/lib/pill/cua-driver`);
/// 4. `<exe_dir>/cua/` — a development or portable layout;
/// 5. `<exe_dir>/` — on Windows alone (the desktop app's private install
///    folder): elsewhere the node's folder is a shared one (`~/.local/bin`,
///    `/usr/bin`) where the person's own `cua-driver` may be.
///
/// Never `PATH`.
pub fn candidates(env: &dyn Fn(&str) -> Option<String>, exe: Option<&Path>, windows: bool) -> Vec<PathBuf> {
    if let Some(bin) = env(BIN_VAR).filter(|bin| !bin.trim().is_empty()) {
        return vec![PathBuf::from(bin.trim())];
    }
    let Some(dir) = exe.and_then(Path::parent) else { return Vec::new() };
    let name = if windows { "cua-driver.exe" } else { "cua-driver" };
    let mut out = Vec::new();
    if let Some(up) = dir.parent() {
        out.push(up.join("Helpers").join(name));
        out.push(up.join("share").join("pill").join("cua").join(name));
        out.push(up.join("lib").join("pill").join(name));
    }
    out.push(dir.join("cua").join(name));
    if windows {
        out.push(dir.join(name));
    }
    out
}

/// The first of [`candidates`] for the program at `exe` that is a regular
/// file of its own (no link followed).
pub fn find_driver_from(env: &dyn Fn(&str) -> Option<String>, exe: Option<&Path>, windows: bool) -> Option<PathBuf> {
    candidates(env, exe, windows).into_iter().find(|path| is_own_file(path))
}

/// The bundled driver, if there is one, beside the node's real program
/// (a link to it, `/usr/local/bin/pill-node`, is resolved first).
/// `PILL_CUA_DRIVER_BIN`, when set, is the only one looked at: a test or a
/// developer that names a driver gets that one or none.
pub fn find_driver() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok().map(|exe| std::fs::canonicalize(&exe).unwrap_or(exe));
    find_driver_from(&|name| std::env::var(name).ok(), exe.as_deref(), cfg!(windows))
}

/// The app a program is in and the name System Settings lists it under: read
/// in `pill-files`, which names it in a drive's or a folder's permission too.
pub use pill_files::app_bundle::{app_of, host_app_name, plist_string};

/// The bundle id in an app's `Info.plist` (the XML form).
pub fn bundle_id_in_plist(text: &str) -> Option<String> {
    plist_string(text, "CFBundleIdentifier")
}

/// The macOS bundle the node runs under, to be named to the driver as its
/// host (`CUA_DRIVER_HOST_BUNDLE_ID`): `PILL_HOST_BUNDLE_ID`; else the app
/// the node's program is inside; else the bundle the system launched this
/// process tree for (`__CFBundleIdentifier`). Only a label for the driver's
/// reports: the OS's responsibility chain is what grants, not this.
pub fn host_bundle_id(env: &dyn Fn(&str) -> Option<String>, exe: Option<&Path>) -> Option<String> {
    let clean = |id: String| Some(id.trim().to_owned()).filter(|id| !id.is_empty());
    if let Some(id) = env(HOST_BUNDLE_VAR).and_then(clean) {
        return Some(id);
    }
    if let Some(app) = exe.and_then(app_of)
        && let Some(id) = std::fs::read_to_string(app.join("Contents").join("Info.plist")).ok().and_then(|text| bundle_id_in_plist(&text))
    {
        return Some(id);
    }
    env("__CFBundleIdentifier").and_then(clean)
}

/// Unix sockets carry at most this many bytes of path (macOS: 104, less
/// its terminator).
const SOCKET_PATH_MOST: usize = 100;

/// Where the embedded daemon's private socket goes: in the node's own
/// `run/` folder (made `0700`), or, when that path is too long for a unix
/// socket, in a folder of the node's own under the system's temporary one.
/// On Windows, a named pipe of the node's own.
pub fn socket_path(data: &Path) -> std::io::Result<PathBuf> {
    if cfg!(windows) {
        // Named per run, unguessable: no other process can sit on it first.
        return Ok(PathBuf::from(format!(r"\\.\pipe\pill-cua-{}-{}", short_hash(data), uuid::Uuid::new_v4().simple())));
    }
    let run = data.join("run");
    let socket = run.join("cua-driver.sock");
    let (dir, socket) = if socket.as_os_str().len() <= SOCKET_PATH_MOST {
        (run, socket)
    } else {
        let dir = std::env::temp_dir().join(format!("pill-cua-{}", short_hash(data)));
        let socket = dir.join("d.sock");
        (dir, socket)
    };
    private_dir(&dir)?;
    Ok(socket)
}

/// A folder only this user may enter: made if missing, refused when it is
/// a link or another user's (a folder someone else made first in a shared
/// place, `/tmp`, would let them reach the driver's socket). On Windows,
/// `pill-platform`'s owner-only access list, set on one this user owns and
/// refused through a junction or on another's.
///
/// On Windows, a folder this user may not take only because another
/// account owns it (an elevated run's: its owner is Administrators) is
/// made again when it is empty and a plain folder, never a junction:
/// nothing in it is lost, and the next non-elevated run starts.
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        match OsStorage.ensure_dir_private(dir) {
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied && remake_if_empty(dir) => OsStorage.ensure_dir_private(dir),
            done => done,
        }
    }
    #[cfg(not(windows))]
    {
        private_dir_elsewhere(dir)
    }
}

/// Removes `dir` when [`may_remake`] says so, for [`private_dir`] to make
/// it again; whether it did.
#[cfg(windows)]
fn remake_if_empty(dir: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return false };
    let empty = std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none());
    if !may_remake(meta.file_type().is_dir(), meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0, empty) {
        return false;
    }
    match std::fs::remove_dir(dir) {
        Ok(()) => {
            tracing::warn!(dir = %dir.display(), "computer use: an empty folder another account owned (an elevated run's) was made again");
            true
        }
        Err(err) => {
            tracing::warn!(dir = %dir.display(), error = %err, "computer use: a folder another account owns could not be made again");
            false
        }
    }
}

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// A refused folder may be removed and made again only when it is a real
/// folder (not a junction or link, which would be followed elsewhere) with
/// nothing in it.
#[cfg_attr(not(windows), allow(dead_code))]
fn may_remake(is_dir: bool, is_reparse_point: bool, empty: bool) -> bool {
    is_dir && !is_reparse_point && empty
}

#[cfg(not(windows))]
fn private_dir_elsewhere(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let meta = std::fs::symlink_metadata(dir)?;
        if !meta.file_type().is_dir() {
            return Err(std::io::Error::other(format!("{} is not a folder of its own", dir.display())));
        }
        // SAFETY: no arguments; it only reads this process's user.
        let me = unsafe { libc::geteuid() };
        if meta.uid() != me {
            return Err(std::io::Error::other(format!("{} belongs to another user", dir.display())));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn short_hash(path: &Path) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(path.to_string_lossy().as_bytes());
    digest.iter().take(6).map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_of(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let vars: HashMap<String, String> = vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        move |name| vars.get(name).cloned()
    }

    #[test]
    fn pills_own_folders_in_the_locked_order_and_never_path() {
        let at = |exe: &str, windows: bool| candidates(&env_of(&[("PATH", "/usr/local/bin:/usr/bin")]), Some(Path::new(exe)), windows);
        assert_eq!(
            at("/Applications/Pill.app/Contents/MacOS/pill-node", false),
            [
                PathBuf::from("/Applications/Pill.app/Contents/Helpers/cua-driver"),
                PathBuf::from("/Applications/Pill.app/Contents/share/pill/cua/cua-driver"),
                PathBuf::from("/Applications/Pill.app/Contents/lib/pill/cua-driver"),
                PathBuf::from("/Applications/Pill.app/Contents/MacOS/cua/cua-driver"),
            ],
            "the node's own folder only on Windows"
        );
        assert_eq!(at("/home/me/.pill/bin/pill-node", false)[1], PathBuf::from("/home/me/.pill/share/pill/cua/cua-driver"), "the CLI tarball");
        assert_eq!(at("/usr/bin/pill-node", false)[2], PathBuf::from("/usr/lib/pill/cua-driver"), "a Linux package");
        assert!(!at("/usr/bin/pill-node", false).contains(&PathBuf::from("/usr/bin/cua-driver")));
        let windows = at("C:/Program Files/Pill/pill-node.exe", true);
        assert_eq!(windows.last().unwrap(), &PathBuf::from("C:/Program Files/Pill/cua-driver.exe"), "Windows' desktop install folder, last");
        assert_eq!(candidates(&env_of(&[(BIN_VAR, " /tmp/mock-driver ")]), Some(Path::new("/usr/bin/pill-node")), false), [PathBuf::from("/tmp/mock-driver")], "the override alone");
        assert!(candidates(&env_of(&[]), None, false).is_empty());
    }

    /// A driver beside a node in a shared folder (the person's own, in
    /// `~/.local/bin` or `/usr/bin`) is never taken, nor one Pill's folder
    /// only links to; Pill's own is.
    #[cfg(unix)]
    #[test]
    fn a_decoy_driver_beside_the_node_or_a_link_is_never_taken() {
        let root = std::env::temp_dir().join(format!("pill-cua-decoy-{}", uuid::Uuid::new_v4().simple()));
        let plant = |path: &Path| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"#!/bin/sh\n").unwrap();
        };
        let none = env_of(&[]);
        for bin in ["home/me/.local/bin", "usr/bin"] {
            let node = root.join(bin).join("pill-node");
            plant(&node);
            plant(&root.join(bin).join("cua-driver"));
            assert_eq!(find_driver_from(&none, Some(&node), false), None, "{bin}: the decoy beside the node");
        }
        // Pill's own folder holds only a link to the person's driver: refused.
        let node = root.join("home/me/.local/bin/pill-node");
        let shared = root.join("home/me/.local/share/pill/cua/cua-driver");
        std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(root.join("home/me/.local/bin/cua-driver"), &shared).unwrap();
        assert_eq!(find_driver_from(&none, Some(&node), false), None, "a link is never followed");
        std::fs::remove_file(&shared).unwrap();
        plant(&shared);
        assert_eq!(find_driver_from(&none, Some(&node), false), Some(shared), "Pill's own file is");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_private_folder_is_never_a_link() {
        let root = std::env::temp_dir().join(format!("pill-cua-private-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join("real")).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
        assert!(private_dir(&root.join("link")).is_err(), "a link is refused");
        assert!(private_dir(&root.join("own")).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Only an empty, real folder another account owns is made again; a
    /// junction or a folder with anything in it is left, and refused.
    #[test]
    fn only_an_empty_real_folder_is_made_again() {
        assert!(may_remake(true, false, true));
        assert!(!may_remake(true, true, true), "a junction is never removed");
        assert!(!may_remake(true, false, false), "nothing in it is ever lost");
        assert!(!may_remake(false, false, true), "a file is not a folder");
    }

    /// On Windows itself: an empty folder is made again, one with anything
    /// in it or a junction (whose target is left as it was) is not.
    #[cfg(windows)]
    #[test]
    fn an_empty_folder_is_made_again_on_windows() {
        let root = std::env::temp_dir().join(format!("pill-cua-remake-{}", uuid::Uuid::new_v4().simple()));
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(remake_if_empty(&empty));
        assert!(!empty.exists(), "removed, for private_dir to make again");
        private_dir(&empty).unwrap();
        assert!(empty.is_dir());
        let full = root.join("full");
        std::fs::create_dir_all(&full).unwrap();
        std::fs::write(full.join("keep"), b"1").unwrap();
        assert!(!remake_if_empty(&full));
        assert!(full.join("keep").exists());
        let target = root.join("target");
        std::fs::create_dir_all(&target).unwrap();
        let junction = root.join("junction");
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&junction).arg(&target).output().unwrap();
        assert!(made.status.success(), "{made:?}");
        assert!(!remake_if_empty(&junction), "a junction is never removed");
        assert!(std::fs::symlink_metadata(&junction).is_ok(), "the junction itself is left");
        assert!(target.is_dir(), "its target is left");
        assert!(private_dir(&junction).is_err(), "and still refused");
        let _ = std::fs::remove_dir(&junction);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_host_bundle_from_the_override_the_app_or_the_launch() {
        let plist = "<?xml version=\"1.0\"?><plist><dict><key>CFBundleExecutable</key><string>Pill</string>\n<key>CFBundleIdentifier</key>\n  <string>dev.pill.app</string></dict></plist>";
        assert_eq!(bundle_id_in_plist(plist).as_deref(), Some("dev.pill.app"));
        assert_eq!(bundle_id_in_plist("<dict></dict>"), None);
        assert_eq!(bundle_id_in_plist("<key>CFBundleIdentifier</key><integer>1</integer><string>dev.wrong</string>"), None, "only the key's own value");
        let dir = std::env::temp_dir().join(format!("pill-cua-test-{}", std::process::id()));
        let app = dir.join("PillNode.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), plist.replace("dev.pill.app", "dev.pill.node")).unwrap();
        let exe = app.join("Contents/MacOS/pill-node");
        assert_eq!(app_of(&exe), Some(app.clone()));
        assert_eq!(host_bundle_id(&env_of(&[]), Some(&exe)).as_deref(), Some("dev.pill.node"));
        assert_eq!(host_bundle_id(&env_of(&[(HOST_BUNDLE_VAR, "dev.pill.override")]), Some(&exe)).as_deref(), Some("dev.pill.override"));
        assert_eq!(host_bundle_id(&env_of(&[("__CFBundleIdentifier", "dev.pill.launched")]), Some(Path::new("/usr/bin/pill-node"))).as_deref(), Some("dev.pill.launched"));
        assert_eq!(host_bundle_id(&env_of(&[]), Some(Path::new("/usr/bin/pill-node"))), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_socket_is_private_and_short_enough() {
        use std::os::unix::fs::PermissionsExt;
        let data = std::env::temp_dir().join(format!("pill-cua-sock-{}", std::process::id()));
        let socket = socket_path(&data).unwrap();
        assert_eq!(socket, data.join("run/cua-driver.sock"));
        assert_eq!(std::fs::metadata(data.join("run")).unwrap().permissions().mode() & 0o777, 0o700);
        let deep = data.join("a".repeat(120));
        let short = socket_path(&deep).unwrap();
        assert!(short.as_os_str().len() <= SOCKET_PATH_MOST + 20, "{short:?}");
        assert_eq!(std::fs::metadata(short.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(short.parent().unwrap());
    }
}
